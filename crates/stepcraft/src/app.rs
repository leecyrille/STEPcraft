//! The running game: SDL3 window and input, wgpu renderer, audio engine,
//! config hot-reload and the screen state machine.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::Keycode;
use sdl3::mouse::{MouseButton, MouseWheelDirection};
use stepcraft_audio::{AudioConfig, AudioEngine};
use stepcraft_config::bindings::{Control, DeviceKey};
use stepcraft_config::{
    preset_order, ConfigFile, ConfigStore, Launcher, MenuStyle, PlayMode, SpeedMod,
};
use stepcraft_gameplay::DifficultyRange;

use crate::screens::wheel::preset_range;
use stepcraft_input::backend::sdl::SdlBackend;
use stepcraft_input::{
    control_name, footer_hint, spin_rows, ActionEvent, DeviceInfo, InputBackend, InputPipeline,
    MouseInfo, MouseMotion, RawEvent, Spinner, Stamp, Timestamp, WheelAccel,
};
use stepcraft_render::{Color, RenderConfig, Renderer};

use crate::assets;
use crate::cli::{open_store, PlayArgs};
use crate::library::{ScanOptions, SongLibrary, CACHE_FILE};
use crate::screens::{Next, Screen};
use crate::theme::Fonts;

/// One resolved input, with its time on the SDL clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Input {
    pub player: u8,
    pub side: u8,
    pub action: stepcraft_config::bindings::Action,
    pub pressed: bool,
    /// Event time, seconds on the app clock (SDL ticks).
    pub time: f64,
    /// How long before the start of this frame it happened, seconds.
    pub age: f64,
}

/// Where the wheel was, so it comes back to the same song, range and filter.
#[derive(Debug, Clone, Default)]
pub struct WheelMemory {
    pub song_id: Option<String>,
    /// The filter range (the lowest player's, after any range shifts).
    pub range: Option<DifficultyRange>,
    /// Range filter off ("show all songs").
    pub show_all: bool,
    /// The group last open (None: start on the group list).
    pub group: Option<stepcraft_gameplay::GroupKind>,
}

/// Who is playing: the play mode picked on the menu tile and one preset per
/// player (P1 first).
///
/// The traditional menu (`settings.launcher.menu_style = "traditional"`)
/// builds a session too, from each player's options for this run (see
/// [`PlayerOptions`]): its presets are made up on the spot ("Player 1", ...,
/// meters 1-99 around the player's last difficulty) and never saved.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub mode: PlayMode,
    pub presets: Vec<Launcher>,
    /// Built by the traditional menu (presets aren't from launchers.toml).
    pub traditional: bool,
    /// Per-player note skin picked in the traditional player options
    /// (`None` = the player's skin from Settings). Empty otherwise.
    pub noteskins: Vec<Option<String>>,
}

impl Session {
    /// `presets` is padded with P1's preset (or cut) to the mode's player count.
    pub fn new(mode: PlayMode, mut presets: Vec<Launcher>) -> Self {
        let n = usize::from(mode.players());
        let first = presets
            .first()
            .cloned()
            .unwrap_or_else(stepcraft_config::Launchers::fallback_default);
        presets.truncate(n);
        while presets.len() < n {
            presets.push(first.clone());
        }
        Session {
            mode,
            presets,
            traditional: false,
            noteskins: Vec::new(),
        }
    }

    /// Player `p`'s (0-based) note skin override, if any.
    pub fn noteskin(&self, p: usize) -> Option<&str> {
        self.noteskins.get(p).and_then(|n| n.as_deref())
    }

    pub fn players(&self) -> usize {
        self.presets.len()
    }

    /// Player 1's preset (drives the wheel and saves scores).
    pub fn p1(&self) -> &Launcher {
        &self.presets[0]
    }

    /// Somebody plays as Guest: every song shows.
    pub fn has_guest(&self) -> bool {
        self.presets.iter().any(Launcher::guest)
    }

    /// Nobody here has a level that is known.
    pub fn all_guests(&self) -> bool {
        self.presets.iter().all(Launcher::guest)
    }

    /// The levels the wheel shows: the easiest player's, or all of them with
    /// a Guest.
    pub fn wheel_range(&self) -> DifficultyRange {
        let easiest = preset_range(&self.presets[self.lowest()]);
        if self.has_guest() {
            DifficultyRange::new(1, easiest.nominal(), 99).unwrap_or(easiest)
        } else {
            easiest
        }
    }

    /// The player with the easiest preset (by the menu's preset order); the
    /// wheel filters by their range so everyone has something to play.
    pub fn lowest(&self) -> usize {
        (0..self.presets.len())
            .min_by(|&a, &b| preset_order(&self.presets[a], &self.presets[b]))
            .unwrap_or(0)
    }
}

/// Traditional menu: one player's options, picked after a double-tap of
/// Start on the wheel. They last until the game restarts (never saved).
/// `None` fields mean "not changed this run".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerOptions {
    /// `None` = `settings.launcher.default_speed_pN`.
    pub speed: Option<SpeedMod>,
    /// `None` = the player's note skin from Settings.
    pub noteskin: Option<String>,
    /// When you fail (`None` = the default, drop a level).
    pub fail: Option<stepcraft_config::FailSetting>,
    /// FAST / SLOW on each step (`None` = as in Settings).
    pub fast_slow: Option<bool>,
    /// Background brightness 0-1 (`None` = the preset default, 50%).
    pub brightness: Option<f32>,
    /// The meter the player last picked with Up/Down: later songs start on
    /// the chart closest to it (`None` = 4, like the 1X preset).
    pub nominal: Option<u8>,
    /// Modifiers picked on the Modifiers screen.
    pub mods: stepcraft_config::Modifiers,
    /// What the player's last song was played on.
    pub side: stepcraft_config::PlayStyle,
}

/// Mouse state for one frame, in canvas pixels (see docs/SPEC.md "Mouse").
#[derive(Debug, Clone, Default)]
pub struct Pointer {
    /// Where the pointer is; `None` while the cursor is hidden (idle, in a
    /// song) or outside the window.
    pub pos: Option<[f32; 2]>,
    /// It moved this frame (screens move their focus to what is under it).
    pub moved: bool,
    /// Left button pressed this frame, at this position.
    pub click: Option<[f32; 2]>,
    /// The press was a double click.
    pub double: bool,
    /// Left button released this frame.
    pub release: Option<[f32; 2]>,
    /// Left button is down.
    pub down: bool,
    /// The left button has been held long enough to repeat its click, at
    /// this position (see [`ClickRepeat`]). Only steppers, arrows and
    /// list rows that move the selection take it, never buttons that open
    /// or confirm something.
    pub repeat: Option<[f32; 2]>,
    /// Right button pressed this frame (acts as Back).
    pub right_click: bool,
    /// Vertical scroll in rows, accelerated (positive = down the list).
    pub wheel_rows: i32,
    /// Horizontal scroll / tilt in notches (positive = right).
    pub wheel_x: i32,
    /// Rows from a mapped spinner (trackball) this frame.
    pub spin_rows: i32,
}

impl Pointer {
    /// Takes this frame's click (so only one widget handles it).
    pub fn take_click(&mut self) -> Option<[f32; 2]> {
        self.click.take()
    }

    /// Takes this frame's click, or else a held button's repeat: the
    /// position and whether it is a repeat.
    pub fn take_press(&mut self) -> Option<([f32; 2], bool)> {
        match self.click.take() {
            Some(c) => {
                self.repeat = None;
                Some((c, false))
            }
            None => self.repeat.take().map(|c| (c, true)),
        }
    }

    /// Takes this frame's right click.
    pub fn take_right_click(&mut self) -> bool {
        std::mem::take(&mut self.right_click)
    }

    /// Scroll rows from the wheel and a spinner together.
    pub fn take_scroll(&mut self) -> i32 {
        std::mem::take(&mut self.wheel_rows) + std::mem::take(&mut self.spin_rows)
    }
}

/// Click-and-hold repeat: after [`ClickRepeat::DELAY`] the held click
/// repeats, starting every [`ClickRepeat::FIRST_GAP`] and speeding up to
/// every [`ClickRepeat::MIN_GAP`], like a held key on a stepper.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClickRepeat {
    next: Option<f64>,
    gap: f64,
}

impl ClickRepeat {
    pub const DELAY: f64 = 0.4;
    pub const FIRST_GAP: f64 = 0.15;
    pub const SPEEDUP: f64 = 0.85;
    pub const MIN_GAP: f64 = 0.03;

    pub fn press(&mut self, now: f64) {
        self.next = Some(now + Self::DELAY);
        self.gap = Self::FIRST_GAP;
    }

    pub fn release(&mut self) {
        self.next = None;
    }

    /// Whether the held click repeats this frame (at most once a frame).
    pub fn tick(&mut self, now: f64) -> bool {
        match self.next {
            Some(n) if now >= n => {
                // Fallen far behind (a slow frame): don't burst to catch up.
                self.next = Some(if now - n > self.gap { now } else { n } + self.gap);
                self.gap = (self.gap * Self::SPEEDUP).max(Self::MIN_GAP);
                true
            }
            _ => false,
        }
    }
}

/// A key typed while a screen is editing text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextKey {
    Char(String),
    Backspace,
    Delete,
    Enter,
    Escape,
    Tab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
}

/// A raw button/key press this frame, ready to be saved as a binding.
#[derive(Debug, Clone, PartialEq)]
pub struct RawPress {
    /// The key to bind (the registry's binding key for the device).
    pub device: DeviceKey,
    pub control: Control,
    /// Friendly name, e.g. "Keyboard  Left" or "L-TEK Dance Pad PRO  Start".
    pub label: String,
    /// How its time was taken.
    pub stamp: Stamp,
    /// The players (1-4) it does something for.
    pub players: Vec<u8>,
}

/// Something a screen needs the app loop to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Fullscreen(bool),
    Vsync(bool),
    Resolution(u32, u32),
    /// Audio device or buffer changed.
    ReopenAudio,
    /// Offsets changed.
    ApplyAudio,
    /// Song folders changed.
    Rescan,
    /// Bindings changed through the config store.
    Bindings,
    /// Run the visualizer benchmark (Settings > Display).
    VisualizerBench,
    /// Start / stop SDL text input (keyboard goes to [`Ctx::text`] only).
    TextInput(bool),
    /// Put a text on the clipboard.
    Clipboard(String),
}

/// Recent motion from one mouse (Settings' live meter).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouseActivity {
    pub backend_id: u64,
    /// Counts moved in the last event.
    pub amount: f32,
    pub at: f64,
}

/// The "Tune the visualizer for this PC?" offer.
#[derive(Debug, Clone, PartialEq)]
pub struct VisOffer {
    pub gpu: String,
    pub largest: crate::visualizer::quality::Res,
    /// 0: run it now, 1: later.
    pub focus: usize,
}

/// A message shown over the song wheel for a few seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    /// Headline, e.g. "Couldn't play this song's audio".
    pub title: String,
    /// The song and what went wrong.
    pub detail: String,
    /// Shown until this time on [`Ctx::now`]'s clock.
    pub until: f64,
}

impl Notice {
    /// How long a notice stays up, seconds.
    pub const SECONDS: f64 = 6.0;
}

/// State shared by all screens.
pub struct Ctx {
    pub store: ConfigStore,
    pub audio: AudioEngine,
    pub library: SongLibrary,
    /// The song roots `library` was scanned from (a change from MCP or by
    /// hand triggers a rescan).
    pub scanned_roots: Vec<PathBuf>,
    /// The options `library` was scanned with (a settings change rescans).
    pub scanned_options: ScanOptions,
    /// The song scan running in the background (None once it finished).
    /// Its results replace `library` only on screens that can take a new
    /// song list (see [`Screen::takes_library`]).
    pub scan: Option<crate::scan::BackgroundScan>,
    /// Bumped whenever `library` is replaced or a song is removed: screens
    /// holding song indices rebuild when it changes.
    pub library_gen: u64,
    /// The display's refresh rate (None: unknown).
    pub display_hz: Option<f32>,
    /// Frame rate and the low frame rate warning.
    pub fps: crate::fps::FpsMeter,
    /// What gives way to hold the frame rate.
    pub pace: crate::pace::Pace,
    /// The visualizer benchmark running in a child process.
    pub vis_bench: Option<crate::visualizer::offer::Job>,
    /// The benchmark offer on screen (first run on a GPU / new size).
    pub vis_offer: Option<VisOffer>,
    /// The GPU and size the offer was last checked for.
    vis_offer_checked: Option<(String, crate::visualizer::quality::Res)>,
    /// The GPU and size the running benchmark is for.
    vis_bench_for: Option<(String, crate::visualizer::quality::Res)>,
    /// A short line in the corner after the benchmark: text, is an error,
    /// shown until.
    pub vis_tag: Option<(String, bool, f64)>,
    pub fonts: Fonts,
    pub args: PlayArgs,
    /// Mode and presets in use (None before the main menu picked one).
    pub session: Option<Session>,
    pub wheel_memory: WheelMemory,
    /// Song ids played since the players were picked (Up Next skips them).
    pub played: Vec<String>,
    /// The Nonstop run in progress, if any (ends when the wheel opens).
    pub nonstop: Option<crate::nonstop::Run>,
    /// Songs finished since the game started (the results screen's stage).
    pub stage: u32,
    /// Footer quit hint built from live bindings.
    pub footer: String,
    /// Frame start on the app clock (seconds).
    pub now: f64,
    /// Seconds since the previous frame.
    pub dt: f64,
    /// The game window lost the keyboard focus: a playing song pauses and
    /// everything is muted until it is back.
    pub unfocused: bool,
    /// A run that drives itself (autoplay, injected input, timed
    /// screenshots...): songs never pause on their own.
    pub scripted: bool,
    /// Presets changed on disk since the last frame (hot reload).
    pub launchers_changed: bool,
    /// The StepStream logo (brand/out/StepStream-logo.png), if found.
    pub logo: Option<crate::logo::Logo>,
    /// The PactoTech logo for the launcher's "Brought to you by" note, if found.
    pub sponsor_logo: Option<crate::logo::Logo>,
    /// Snooze / Comfy / Solid / Spicy / Long Shot faces, in `Fit::ALL`
    /// order (empty if they couldn't be decoded).
    pub fit_faces: Vec<crate::logo::Logo>,
    /// Unlocked launcher (`--unlocked`): new / edit / delete presets and
    /// Settings. Locked (the default) only picks presets.
    pub unlocked: bool,
    /// Public cabinet (`--kiosk`, see [`crate::kiosk`]).
    pub kiosk: bool,
    /// The launcher is part of this run (no `--profile`): Back on the wheel
    /// returns to it instead of quitting.
    pub has_launcher: bool,
    pub pointer: Pointer,
    /// Keys typed this frame while text input is on.
    pub text: Vec<TextKey>,
    /// Text input is on: the keyboard types instead of driving actions.
    pub text_active: bool,
    /// Raw presses this frame (for press-to-bind).
    pub raw: Vec<RawPress>,
    /// The side each player's last press spoke for ([`crate::sides`]).
    pub hands: [Option<stepcraft_config::PlayStyle>; 4],
    /// Profiles whose side was chosen by hand: it stays until their next song.
    pub chosen_sides: std::collections::HashSet<String>,
    /// Connected button devices (keyboard, pads, gamepads).
    pub devices: Vec<DeviceInfo>,
    /// Connected mice with VID/PID.
    pub mice: Vec<MouseInfo>,
    /// Last motion per mouse (any mouse, mapped or not).
    pub mouse_activity: Vec<MouseActivity>,
    /// Requests for the app loop, handled after the screen's update.
    pub requests: Vec<Request>,
    /// Preset the launcher should select when it opens (after an edit).
    pub menu_focus: Option<String>,
    /// Where the player left the pickers, to come back to.
    pub menu_memory: Option<crate::screens::menu::Memory>,
    /// The picker has offered to join two profiles in this run.
    pub join_offered: bool,
    /// Note skins by name (textured ones baked in the background).
    pub skins: crate::skins::Skins,
    /// Cabinet / pad lights output (`settings.lights`).
    pub lights: stepcraft_lights::Lights,
    /// A message for the song wheel (a song that couldn't be played).
    pub notice: Option<Notice>,
    /// Songs (ids) whose audio failed this run: autoplay skips them.
    pub broken_audio: std::collections::HashSet<String>,
    /// Menu click / select / back sounds.
    pub ui_sounds: crate::uisound::UiSounds,
    /// How fast songs play (1.0 = normal), picked on the Modifiers screen or
    /// the pause card, the same for everyone. Never saved: back to normal
    /// when players are picked again or the game restarts (Lee, Dec 25).
    pub song_speed: f64,
    /// Practice claps on every arrow (its card's row). Off when the game
    /// starts, then as last set.
    pub practice_clap: bool,
    /// Traditional menu: each player slot's options for this run.
    pub player_options: [PlayerOptions; 4],
    /// Guest as each player (P1 first) last set it, for as long as the game
    /// runs. Every start is back at [`Launcher::guest_default`].
    pub guests: [Launcher; 4],
    /// What training knows of the Guest playing now ([`Self::new_players`]).
    pub guest_training: crate::screens::GuestTraining,
    /// Song pack optimizer jobs (Settings > Optimize packs), running on a
    /// worker thread.
    pub optimizer: stepcraft_pack_optimizer::job::Manager,
    /// Song timing check: results, corrections and the running check
    /// (Settings > Song timing).
    pub timing: stepcraft_sync::Checker,
    /// The projectM visualizer (or None from `texture()`: the stand-in).
    pub visualizer: crate::visualizer::Visualizer,
    /// Automatic updates (checks and downloads in the background).
    pub updater: crate::update::Updater,
    /// Online rankings, and results and settings on the player's other PCs.
    pub online: crate::online::Online,
    /// The last update status seen, to say once when a download is ready.
    update_seen: crate::update::Status,
    seed: u64,
}

impl Ctx {
    /// Shared state for a run: the screens start from it. `library` must
    /// have been scanned from [`song_roots`] with [`scan_options`] (see
    /// [`load_library`]); the footer hint starts empty.
    pub(crate) fn new(
        store: ConfigStore,
        audio: AudioEngine,
        library: SongLibrary,
        fonts: Fonts,
        args: PlayArgs,
        session: Option<Session>,
    ) -> Self {
        let show_all = args.show_all;
        let sounds_dir = store.dir().join("Sounds");
        let scanned_roots = song_roots(&store, &args.songs);
        let scanned_options = scan_options(&store);
        let timing = crate::timing::open(store.dir());
        let song_speed = args.mods.as_ref().map_or(crate::speed::NORMAL, |m| {
            crate::speed::tidy(f64::from(m.music_rate))
        });
        let kiosk = args.kiosk;
        Ctx {
            kiosk,
            store,
            audio,
            library,
            scanned_roots,
            scanned_options,
            scan: None,
            library_gen: 0,
            display_hz: None,
            vis_bench: None,
            vis_offer: None,
            vis_offer_checked: None,
            vis_bench_for: None,
            vis_tag: None,
            fps: Default::default(),
            pace: Default::default(),
            fonts,
            args,
            session,
            stage: 0,
            wheel_memory: WheelMemory {
                show_all,
                ..WheelMemory::default()
            },
            played: Vec::new(),
            nonstop: None,
            footer: String::new(),
            now: 0.0,
            dt: 0.0,
            unfocused: false,
            scripted: false,
            launchers_changed: false,
            logo: None,
            sponsor_logo: None,
            fit_faces: Vec::new(),
            unlocked: false,
            has_launcher: false,
            pointer: Pointer::default(),
            text: Vec::new(),
            text_active: false,
            raw: Vec::new(),
            hands: [None; 4],
            chosen_sides: Default::default(),
            devices: Vec::new(),
            mice: Vec::new(),
            mouse_activity: Vec::new(),
            requests: Vec::new(),
            menu_focus: None,
            menu_memory: None,
            join_offered: false,
            notice: None,
            broken_audio: Default::default(),
            ui_sounds: crate::uisound::UiSounds::empty(Some(sounds_dir)),
            song_speed,
            practice_clap: false,
            player_options: Default::default(),
            guests: std::array::from_fn(|_| Launcher::guest_default()),
            guest_training: Default::default(),
            optimizer: stepcraft_pack_optimizer::job::Manager::new(),
            timing,
            visualizer: crate::visualizer::Visualizer::new(None),
            updater: crate::update::Updater::disabled(),
            online: crate::online::Online::disabled(),
            update_seen: crate::update::Status::Idle,
            skins: crate::skins::Skins::default(),
            lights: stepcraft_lights::Lights::new(),
            seed: 0x2545_F491_4F6C_DD1D
                ^ std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(1, |d| d.as_nanos() as u64)
                ^ u64::from(std::process::id()),
        }
    }

    /// Plays a menu sound at the configured volume.
    pub fn ui_sound(&mut self, sound: crate::uisound::UiSound) {
        let vol = self.store.machine().audio.menu_sound_volume;
        self.ui_sounds.play(&self.audio, sound, vol, self.now);
    }

    /// Keeps the visualizer running this frame and uploads its newest
    /// frame (screens that show it call this from their update).
    pub fn update_visualizer(&mut self, renderer: &mut Renderer) {
        let want = crate::visualizer::Want::from_store(&self.store).at(self.pace.detail());
        self.visualizer
            .update(&want, renderer, &self.audio.pcm_tap(), self.now);
    }

    /// The same in a song that asks for presets, with the one it wants now.
    pub fn update_visualizer_cued(&mut self, renderer: &mut Renderer, cue: Option<&str>) {
        let want = crate::visualizer::Want::from_store(&self.store)
            .at(self.pace.detail())
            .cue(cue);
        self.visualizer
            .update(&want, renderer, &self.audio.pcm_tap(), self.now);
    }

    /// The same with presets picked for the screen, which says when the next
    /// one comes ([`crate::visualizer::Visualizer::next_of`]).
    pub fn update_visualizer_picked(
        &mut self,
        renderer: &mut Renderer,
        picks: std::sync::Arc<crate::visualizer::presets::Picks>,
    ) {
        let want = crate::visualizer::Want::from_store(&self.store).picked(picks);
        self.visualizer
            .update(&want, renderer, &self.audio.pcm_tap(), self.now);
    }

    /// Starts the visualizer benchmark (projectM in the game pauses until
    /// it's done, so the two don't share the GPU).
    pub fn start_vis_bench(&mut self, renderer: &mut Renderer) {
        if self.vis_bench.is_some() {
            return;
        }
        let presets = self.store.settings().video.visualizer_presets;
        let largest = self.visualizer.largest_res();
        match crate::visualizer::offer::Job::spawn(self.store.dir(), presets, largest) {
            Ok(job) => {
                self.vis_bench_for = self.visualizer.gpu().map(|g| (g, largest));
                self.visualizer.suspend(renderer);
                self.vis_bench = Some(job);
                self.vis_tag = None;
            }
            Err(e) => {
                log::warn!("visualizer benchmark: {e:#}");
                self.vis_tag = Some((format!("{e:#}"), true, self.now + 6.0));
            }
        }
    }

    /// Follows the updater (call once a frame): keeps it on
    /// `settings.update.mode` and says in the corner, once, when a new
    /// version has downloaded.
    fn follow_updates(&mut self) {
        self.updater.set_mode(self.store.settings().update.mode);
        let status = self.updater.status();
        if status != self.update_seen {
            if let crate::update::Status::Ready(v) = &status {
                self.vis_tag = Some((
                    format!("StepStream {v} downloaded: it installs at the next start"),
                    false,
                    self.now + 8.0,
                ));
            }
            self.update_seen = status;
        }
    }

    /// Follows the benchmark and decides when to offer it (call once a
    /// frame; `menu` is true on screens that can show the offer).
    fn update_vis_bench(&mut self, menu: bool, scripted: bool) {
        if let Some(job) = self.vis_bench.as_mut() {
            if let Some(done) = job.poll() {
                self.vis_bench = None;
                self.visualizer.resume();
                let (text, err) = match done {
                    Ok(()) => {
                        // Answered for this GPU and size: no offer next time.
                        if let Some((gpu, largest)) = &self.vis_bench_for {
                            crate::visualizer::offer::answer(
                                self.store.dir(),
                                gpu,
                                *largest,
                                false,
                            );
                        }
                        ("Visualizer tuned for this PC".to_string(), false)
                    }
                    Err(e) => (e, true),
                };
                log::info!("visualizer benchmark: {text}");
                self.vis_tag = Some((text, err, self.now + 5.0));
            }
            return;
        }
        if !menu || scripted || self.vis_offer.is_some() {
            return;
        }
        let Some(gpu) = self.visualizer.gpu() else {
            return;
        };
        let key = (gpu, self.visualizer.largest_res());
        if self.vis_offer_checked.as_ref() == Some(&key) {
            return;
        }
        let due = crate::visualizer::offer::due(self.store.dir(), &key.0, key.1);
        if due {
            self.vis_offer = Some(VisOffer {
                gpu: key.0.clone(),
                largest: key.1,
                focus: 0,
            });
        }
        self.vis_offer_checked = Some(key);
    }

    /// Handles input for the benchmark offer; true when it took the input
    /// (the screen underneath gets none).
    fn vis_offer_input(&mut self, inputs: &[Input], renderer: &mut Renderer) -> bool {
        let Some(offer) = self.vis_offer.as_mut() else {
            return false;
        };
        let mut answer = None;
        for i in inputs.iter().filter(|i| i.pressed) {
            match i.action {
                stepcraft_config::bindings::Action::Left
                | stepcraft_config::bindings::Action::Up => offer.focus = 0,
                stepcraft_config::bindings::Action::Right
                | stepcraft_config::bindings::Action::Down => offer.focus = 1,
                stepcraft_config::bindings::Action::Start => answer = Some(offer.focus == 0),
                stepcraft_config::bindings::Action::Back => answer = Some(false),
                _ => {}
            }
        }
        if let Some(p) = self.pointer.take_click() {
            let (run, later) = crate::visualizer::offer::buttons(crate::theme::W, crate::theme::H);
            if crate::ui::hit(Some(p), run) {
                answer = Some(true);
            } else if crate::ui::hit(Some(p), later) {
                answer = Some(false);
            }
        }
        if let Some(run) = answer {
            let offer = self.vis_offer.take().expect("offer");
            crate::visualizer::offer::answer(self.store.dir(), &offer.gpu, offer.largest, !run);
            if run {
                self.start_vis_bench(renderer);
            }
        }
        true
    }

    /// The frame rate the game aims for (Settings > Display).
    pub fn target_fps(&self) -> f32 {
        self.store.settings().video.target_fps.fps(self.display_hz)
    }

    /// The frame rate it can hold: with vsync never more than the display's.
    fn paced_fps(&self) -> f32 {
        let target = self.target_fps();
        match self.display_hz {
            Some(hz) if self.store.settings().video.vsync => target.min(hz),
            _ => target,
        }
    }

    /// The quality tier in effect: Low where the machine turned out too slow
    /// for more (see [`crate::pace`]).
    pub fn quality(&self) -> stepcraft_config::Quality {
        match self.pace.detail() {
            crate::pace::Detail::Still => stepcraft_config::Quality::Low,
            _ => self.store.machine().video.quality,
        }
    }

    /// Replaces the song library (screens rebuild from it next frame).
    pub fn set_library(&mut self, library: SongLibrary) {
        self.library = library;
        self.library_gen += 1;
    }

    /// Takes the background scan's newest song list, if it sent one.
    pub fn poll_scan(&mut self) {
        let Some(scan) = self.scan.as_mut() else {
            return;
        };
        let (lib, done) = scan.poll();
        if let Some(lib) = lib {
            self.set_library(lib);
        }
        if done {
            self.scan = None;
            crate::rescore::stamp_steps(&mut self.store, &self.library);
        }
    }

    /// Song `index` is gone from disk (deleted or moved since the last
    /// scan): drops it from the library and says so over the wheel.
    pub fn remove_missing_song(&mut self, index: usize) {
        let Some(meta) = self.library.remove_song(index) else {
            return;
        };
        self.library_gen += 1;
        log::warn!(
            "song removed from the wheel, its simfile is gone: {}",
            meta.file.display()
        );
        self.notice = Some(Notice {
            title: "Song removed".into(),
            detail: format!("{}: its folder was deleted or moved", meta.summary.title),
            until: self.now + Notice::SECONDS,
        });
    }

    /// A pseudo-random number (wheel Random entry).
    pub fn random(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }

    /// The play modes to choose from: what the pads can play (`--pads`),
    /// minus those hidden in Settings (which a kiosk ignores).
    pub fn play_modes(&self) -> Vec<PlayMode> {
        let pads = self.args.pads;
        if self.kiosk {
            return pads.modes().to_vec();
        }
        pads.of(&self.store.settings().launcher.visible_modes())
    }

    /// A kiosk with one play mode: it starts on the song wheel.
    pub fn kiosk_wheel_start(&self) -> bool {
        self.kiosk && self.play_modes().len() == 1
    }

    /// The menu style from Settings.
    pub fn traditional_menu(&self) -> bool {
        !self.kiosk && self.store.settings().launcher.menu_style == MenuStyle::Traditional
    }

    /// Traditional menu: player `p`'s (0-based) made-up preset from their
    /// options for this run and the default speed in Settings.
    pub fn traditional_preset(&self, p: usize) -> Launcher {
        let o = &self.player_options[p.min(3)];
        let speed = o.speed.unwrap_or_else(|| {
            self.store
                .settings()
                .launcher
                .default_speed(p.min(3) as u8 + 1)
        });
        let nominal = o
            .nominal
            .unwrap_or(stepcraft_config::Launchers::fallback_default().nominal)
            .clamp(1, 99);
        let mut l = Launcher::new(&format!("Player {}", p + 1), speed, 1, nominal, 99);
        l.fail = o.fail.unwrap_or_default();
        l.fast_slow = o.fast_slow;
        l.mods = o.mods.clone();
        l.play_style = o.side;
        if let Some(b) = o.brightness {
            l.background_brightness = b.clamp(0.0, 1.0);
        }
        l
    }

    /// Traditional menu: a session for `mode` from the players' options.
    pub fn traditional_session(&self, mode: PlayMode) -> Session {
        let n = usize::from(mode.players());
        Session {
            mode,
            presets: (0..n).map(|p| self.traditional_preset(p)).collect(),
            traditional: true,
            noteskins: (0..n)
                .map(|p| self.player_options[p.min(3)].noteskin.clone())
                .collect(),
        }
    }

    /// Traditional menu: rebuilds the session after a settings change (the
    /// default speeds). Returns whether it changed.
    fn refresh_traditional(&mut self) -> bool {
        let Some(mode) = self
            .session
            .as_ref()
            .filter(|s| s.traditional)
            .map(|s| s.mode)
        else {
            return false;
        };
        let fresh = self.traditional_session(mode);
        if self.session.as_ref() == Some(&fresh) {
            return false;
        }
        self.session = Some(fresh);
        true
    }

    /// Puts player `p`'s (0-based) picks for the session where they last: a
    /// Guest's until the game closes. Returns false for a saved profile,
    /// which the caller saves.
    pub fn keep_guest(&mut self, p: usize) -> bool {
        let played = self.session.as_ref().and_then(|s| s.presets.get(p));
        let Some(l) = played.filter(|l| l.guest()) else {
            return false;
        };
        // Whoever comes next starts on the easiest charts again.
        let nominal = Launcher::guest_default().nominal;
        self.guests[p.min(3)] = Launcher {
            nominal,
            ..l.clone()
        };
        true
    }

    /// Every player slot's Guest as it comes with the game (kiosk: the next
    /// players). Call it after the old screen's `leave`.
    pub fn fresh_guests(&mut self) {
        self.guests = std::array::from_fn(|_| Launcher::guest_default());
    }

    /// The players are being picked: whoever plays as Guest next isn't who
    /// trained before.
    pub fn new_players(&mut self) {
        self.guest_training = Default::default();
    }

    /// Re-reads the presets by name after a config change.
    fn refresh_preset(&mut self) {
        if self.session.as_ref().is_some_and(|s| s.traditional) {
            return; // made-up presets, not from launchers.toml
        }
        let Some(s) = &mut self.session else { return };
        let mut changed = false;
        for p in s.presets.iter_mut().filter(|p| !p.guest()) {
            if let Some(newer) = self.store.launchers().get(&p.name) {
                if newer != p {
                    *p = newer.clone();
                    changed = true;
                }
            }
        }
        if changed {
            self.wheel_memory.range = None;
        }
    }

    /// The play mode in use (SOLO before one is picked).
    pub fn mode(&self) -> PlayMode {
        self.session.as_ref().map_or(PlayMode::Solo, |s| s.mode)
    }

    /// Turns text input on or off (the app starts/stops SDL text input).
    pub fn set_text_input(&mut self, on: bool) {
        if on != self.text_active {
            self.text_active = on;
            self.requests.push(Request::TextInput(on));
        }
    }
}

/// One synthetic pointer or keyboard step from `--pointer` (captures and
/// tests): `SECS:move:X:Y`, `SECS:click:X:Y`, `SECS:down:X:Y` and
/// `SECS:up:X:Y` (a drag, with moves between), `SECS:right`, `SECS:wheel:N`,
/// `SECS:hwheel:N`, `SECS:spin:N`, `SECS:type:TEXT`, `SECS:key:enter|backspace|escape`.
#[derive(Debug, Clone, PartialEq)]
enum PointerOp {
    Move([f32; 2]),
    Click([f32; 2]),
    Down([f32; 2]),
    Up([f32; 2]),
    Right,
    Wheel(i32),
    HWheel(i32),
    Spin(i32),
    Type(String),
    Key(TextKey),
}

impl PointerOp {
    fn parse(spec: &str) -> Result<(f64, PointerOp)> {
        let parts: Vec<&str> = spec.splitn(4, ':').collect();
        let bad = || anyhow!("bad --pointer {spec:?}");
        let t: f64 = parts.first().and_then(|t| t.parse().ok()).ok_or_else(bad)?;
        let num =
            |i: usize| -> Result<f32> { parts.get(i).and_then(|v| v.parse().ok()).ok_or_else(bad) };
        let op = match parts.get(1).copied().unwrap_or("") {
            "move" => PointerOp::Move([num(2)?, num(3)?]),
            "click" => PointerOp::Click([num(2)?, num(3)?]),
            "down" => PointerOp::Down([num(2)?, num(3)?]),
            "up" => PointerOp::Up([num(2)?, num(3)?]),
            "right" => PointerOp::Right,
            "wheel" => PointerOp::Wheel(num(2)? as i32),
            "hwheel" => PointerOp::HWheel(num(2)? as i32),
            "spin" => PointerOp::Spin(num(2)? as i32),
            "type" => PointerOp::Type(parts[2..].join(":")),
            "key" => PointerOp::Key(match parts.get(2).copied().unwrap_or("") {
                "enter" => TextKey::Enter,
                "backspace" => TextKey::Backspace,
                "escape" => TextKey::Escape,
                "tab" => TextKey::Tab,
                _ => return Err(bad()),
            }),
            _ => return Err(bad()),
        };
        Ok((t, op))
    }

    fn apply(&self, p: &mut Pointer, text: &mut Vec<TextKey>, pos: &mut Option<[f32; 2]>) {
        match self {
            PointerOp::Move(at) => {
                *pos = Some(*at);
                p.pos = Some(*at);
                p.moved = true;
            }
            PointerOp::Click(at) => {
                *pos = Some(*at);
                p.pos = Some(*at);
                p.moved = true;
                p.click = Some(*at);
                p.release = Some(*at);
            }
            PointerOp::Down(at) => {
                *pos = Some(*at);
                p.pos = Some(*at);
                p.click = Some(*at);
                p.down = true;
            }
            PointerOp::Up(at) => {
                *pos = Some(*at);
                p.release = Some(*at);
                p.down = false;
            }
            PointerOp::Right => p.right_click = true,
            PointerOp::Wheel(n) => p.wheel_rows += n,
            PointerOp::HWheel(n) => p.wheel_x += n,
            PointerOp::Spin(n) => p.spin_rows += n,
            PointerOp::Type(t) => text.push(TextKey::Char(t.clone())),
            PointerOp::Key(k) => text.push(k.clone()),
        }
    }
}

/// One synthetic press from `--inject`: (seconds after start, player,
/// action, hold seconds).
type Injected = (f64, u8, stepcraft_config::bindings::Action, f64);

/// Parses `SECS:ACTION[:PLAYER[:HOLD]]`.
fn parse_inject(spec: &str) -> Result<Injected> {
    let parts: Vec<&str> = spec.split(':').collect();
    let bad = || anyhow!("bad --inject {spec:?}: use SECS:ACTION[:PLAYER[:HOLD]]");
    let t: f64 = parts.first().and_then(|t| t.parse().ok()).ok_or_else(bad)?;
    let action: stepcraft_config::bindings::Action = parts
        .get(1)
        .and_then(|a| serde_json::from_value(serde_json::json!(a.to_ascii_lowercase())).ok())
        .ok_or_else(bad)?;
    let player: u8 = match parts.get(2) {
        Some(p) => p
            .parse()
            .ok()
            .filter(|p| (1..=4).contains(p))
            .ok_or_else(bad)?,
        None => 1,
    };
    let hold: f64 = match parts.get(3) {
        Some(h) => h.parse().map_err(|_| bad())?,
        None => 0.06,
    };
    Ok((t, player, action, hold))
}

/// Seconds on the SDL tick clock (the clock input timestamps use).
pub(crate) fn sdl_seconds() -> f64 {
    SdlBackend::now().as_micros() as f64 / 1e6
}

fn ts_seconds(t: Timestamp) -> f64 {
    t.as_micros() as f64 / 1e6
}

fn open_audio(store: &ConfigStore) -> AudioEngine {
    let m = store.machine();
    let cfg = AudioConfig {
        device: m.audio.device.clone(),
        buffer_frames: (m.audio.buffer_size > 0).then_some(m.audio.buffer_size),
        sample_rate: None,
    };
    match AudioEngine::open(&cfg) {
        Ok(a) => {
            log::info!("audio: {} at {} Hz", a.device_name(), a.sample_rate());
            a
        }
        Err(e) => {
            log::warn!("no audio device ({e}); running silent");
            AudioEngine::null(48_000)
        }
    }
}

/// Menu sounds for this frame's input: one per kind, at most (a pad press
/// and a mouse click in the same frame make one sound). Back beats select
/// beats move.
fn menu_sounds(ctx: &mut Ctx, inputs: &[Input]) {
    use crate::uisound::{menu_sound_for, UiSound};
    let mut best: Option<UiSound> = None;
    let mut offer = |s: UiSound| {
        let rank = |s: UiSound| match s {
            UiSound::Move => 0,
            UiSound::Select => 1,
            UiSound::Back | UiSound::Mine => 2,
        };
        if best.is_none_or(|b| rank(s) > rank(b)) {
            best = Some(s);
        }
    };
    for i in inputs.iter().filter(|i| i.pressed) {
        if let Some(s) = menu_sound_for(i.action) {
            offer(s);
        }
    }
    let p = &ctx.pointer;
    if p.right_click {
        offer(UiSound::Back);
    }
    if p.click.is_some() {
        offer(UiSound::Select);
    }
    if p.wheel_rows != 0 || p.wheel_x != 0 || p.spin_rows != 0 {
        offer(UiSound::Move);
    }
    if let Some(s) = best {
        ctx.ui_sound(s);
    }
}

fn apply_audio_settings(store: &ConfigStore, audio: &AudioEngine) {
    // Config: positive global offset = notes later. The engine adds its
    // offset to the song time, which makes notes earlier, hence the minus.
    audio.set_global_offset(-store.machine().audio.global_offset_ms / 1000.0);
}

/// Mutes everything while the window is out of focus.
fn apply_audio_focus(ctx: &Ctx) {
    ctx.audio.set_volumes(stepcraft_audio::Volumes {
        master: if ctx.unfocused { 0.0 } else { 1.0 },
        ..Default::default()
    });
}

/// Load the fonts: the shipped OFL fonts, with any of the bold weights,
/// regular weights or the display face replaced by a font from
/// `<config>/Fonts` (`settings.theme.fonts`).
pub(crate) fn load_fonts(
    r: &mut Renderer,
    config_dir: &std::path::Path,
    user: &stepcraft_config::ThemeFonts,
) -> Result<Fonts> {
    let mut shipped = |name: &str| -> Result<stepcraft_render::FontId> {
        let path = assets::find_font(name).ok_or_else(|| {
            anyhow!(
                "font {name} not found (looked in {:?})",
                assets::font_dirs()
            )
        })?;
        r.load_font(&path)
            .with_context(|| format!("loading {}", path.display()))
    };
    let heading = shipped(assets::HEADING_FONT)?;
    // Inter in six weights; a missing weight falls back to the nearest
    // loaded one, then to the system sans, then to Titan One.
    let mut ui: [Option<stepcraft_render::FontId>; 6] = [None; 6];
    for (i, name) in assets::UI_FONTS.iter().enumerate() {
        match shipped(name) {
            Ok(f) => ui[i] = Some(f),
            Err(e) => log::warn!("{e:#}"),
        }
    }
    let shipped_display = assets::find_font(assets::DISPLAY_FONT)
        .ok_or_else(|| anyhow!("font {} not found", assets::DISPLAY_FONT))
        .and_then(|p| Ok(r.load_display_font(p, 640.0)?));
    let fallback = assets::system_body_font()
        .and_then(|p| r.load_font(&p).ok())
        .unwrap_or(heading);
    let pick = |want: usize| -> stepcraft_render::FontId {
        (0..6)
            .flat_map(|d| [want + d, want.wrapping_sub(d)])
            .filter_map(|i| ui.get(i).copied().flatten())
            .next()
            .unwrap_or(fallback)
    };
    let display = shipped_display.unwrap_or_else(|e| {
        log::warn!("{e:#}");
        pick(5)
    });
    r.set_fallback_fonts(assets::script_fallbacks());
    let mut fonts = Fonts {
        heading,
        body: pick(0),
        medium: pick(1),
        semi: pick(2),
        bold: pick(3),
        xbold: pick(4),
        heavy: pick(5),
        display,
    };
    let mut custom = |name: &Option<String>| -> Option<stepcraft_render::FontId> {
        let name = name.as_deref()?;
        let path = stepcraft_config::assets::user_dir(config_dir, "Fonts").join(name);
        match r.load_font(&path) {
            Ok(f) => Some(f),
            Err(e) => {
                log::warn!("font {}: {e}; using the stock font", path.display());
                None
            }
        }
    };
    if let Some(f) = custom(&user.numbers) {
        fonts.heading = f;
    }
    if let Some(f) = custom(&user.body) {
        fonts.body = f;
        fonts.medium = f;
        fonts.semi = f;
    }
    if let Some(f) = custom(&user.heading) {
        fonts.bold = f;
        fonts.xbold = f;
        fonts.heavy = f;
    }
    Ok(fonts)
}

/// Sets the window icon to the app icon (`brand/out/icons`), at 256 px.
///
/// A Windows exe that carries the icon resource (`build.rs`) keeps that:
/// SDL registers its window class with the exe's first icon group and
/// Windows picks the hand-made 16-48 px sizes for the title bar and taskbar,
/// sharper than a scaled PNG.
pub(crate) fn set_window_icon(window: &mut sdl3::video::Window) {
    if cfg!(stepcraft_exe_icon) {
        return;
    }
    let Some(mut icon) = crate::logo::find_icon(256) else {
        return;
    };
    let (w, h) = icon.dimensions();
    match sdl3::surface::Surface::from_data(
        &mut icon,
        w,
        h,
        w * 4,
        sdl3::pixels::PixelFormat::RGBA32,
    ) {
        Ok(surface) => {
            if !window.set_icon(&surface) {
                log::warn!("window icon: {}", sdl3::get_error());
            }
        }
        Err(e) => log::warn!("window icon: {e}"),
    };
}

/// Turns the Windows raw HID reader on or off (`settings.input.raw_hid`).
fn set_raw_hid(input: &mut SdlBackend, on: bool) {
    #[cfg(feature = "rawhid")]
    match input.set_raw_hid(on) {
        Ok(()) if on => log::info!("raw HID input on"),
        Ok(()) => {}
        Err(e) => log::warn!("raw HID input: {e}"),
    }
    #[cfg(not(feature = "rawhid"))]
    {
        let _ = input;
        if on {
            log::warn!("raw HID input: this build has no `rawhid` feature");
        }
    }
}

/// Seconds after the last press or mouse movement the menus still count as
/// in use (the processor is kept awake for them).
const IN_USE_S: f64 = 20.0;

/// How long the pointer stays visible without moving.
const CURSOR_IDLE_HIDE: f64 = 2.0;
/// SDL motion this soon after spinner motion is taken to be the spinner
/// moving the OS pointer: the game's pointer stays put.
const SPIN_POINTER_GUARD: f64 = 0.15;
/// How often the mouse list is refreshed.
const MICE_REFRESH: f64 = 1.0;

/// Mouse bookkeeping kept by the loop between frames.
struct MouseTracker {
    /// Last pointer position in window coordinates (points) and canvas.
    window_pos: Option<[f32; 2]>,
    canvas_pos: Option<[f32; 2]>,
    last_motion: f64,
    left_down: bool,
    repeat: ClickRepeat,
    wheel: WheelAccel,
    spinner: Spinner,
    last_spin: f64,
    cursor_shown: bool,
    last_mice_refresh: f64,
}

impl MouseTracker {
    fn new() -> Self {
        MouseTracker {
            window_pos: None,
            canvas_pos: None,
            last_motion: f64::NEG_INFINITY,
            left_down: false,
            repeat: ClickRepeat::default(),
            wheel: WheelAccel::default(),
            spinner: Spinner::default(),
            last_spin: f64::NEG_INFINITY,
            cursor_shown: true,
            last_mice_refresh: f64::NEG_INFINITY,
        }
    }
}

/// Window coordinates (points) to canvas pixels.
pub(crate) fn to_canvas(
    window: &sdl3::video::Window,
    renderer: &Renderer,
    x: f32,
    y: f32,
) -> [f32; 2] {
    let (w, _) = window.size();
    let (pw, _) = window.size_in_pixels();
    let scale = if w > 0 { pw as f32 / w as f32 } else { 1.0 };
    renderer
        .letterbox()
        .window_to_canvas([x * scale, y * scale])
}

/// Library rescan with the configured roots plus `--songs`, in the
/// background (a scan already running is cancelled).
fn rescan(ctx: &mut Ctx) {
    let roots = song_roots(&ctx.store, &ctx.args.songs);
    let opts = scan_options(&ctx.store);
    log::info!("rescan started");
    ctx.scan = Some(crate::scan::BackgroundScan::start(
        roots.clone(),
        ctx.store.dir().join(CACHE_FILE),
        opts,
    ));
    ctx.scanned_roots = roots;
    ctx.scanned_options = opts;
}

/// Scans the configured song folders plus `extra` (with the song cache).
pub(crate) fn load_library(store: &ConfigStore, extra: &[PathBuf]) -> SongLibrary {
    SongLibrary::scan_with(
        &song_roots(store, extra),
        Some(&store.dir().join(CACHE_FILE)),
        scan_options(store),
    )
}

/// Library scan options from the settings.
fn scan_options(store: &ConfigStore) -> ScanOptions {
    ScanOptions {
        hide_without_audio: store.machine().library.hide_songs_without_audio,
    }
}

/// Song roots: configured ones, then `--songs`, then the songs that came with
/// the game. Those are last so that a player's own copy of a song wins.
fn song_roots(store: &ConfigStore, extra: &[PathBuf]) -> Vec<PathBuf> {
    with_included(
        store.song_roots(),
        extra,
        crate::assets::included_songs().as_deref(),
    )
}

fn with_included(
    mut roots: Vec<PathBuf>,
    extra: &[PathBuf],
    included: Option<&Path>,
) -> Vec<PathBuf> {
    roots.extend(extra.iter().cloned());
    if let Some(dir) = included.filter(|d| !roots.iter().any(|r| r == d)) {
        roots.push(dir.to_path_buf());
    }
    roots
}

/// The display's refresh rate and the window's height, for the target
/// frame rate and the visualizer's largest useful render size.
fn update_display(window: &sdl3::video::Window, ctx: &mut Ctx) {
    let hz = window
        .get_display()
        .ok()
        .and_then(|d| d.get_mode().ok())
        .map(|m| m.refresh_rate)
        .filter(|r| *r > 0.0);
    let (_, ph) = window.size_in_pixels();
    ctx.display_hz = hz;
    ctx.visualizer.set_display(hz, ph);
}

/// The size a full-screen window draws at. Normally the display's own. On
/// Linux the Low tier and a Raspberry Pi 4 on any tier use the machine's resolution setting on
/// a bigger display: SDL switches the display's mode, or on Wayland has the
/// compositor stretch the picture. Takes effect the next time the window
/// goes full screen, or at once if it is.
fn set_fullscreen_size(
    window: &mut sdl3::video::Window,
    machine: &stepcraft_config::MachineSettings,
) {
    if !cfg!(target_os = "linux") {
        return;
    }
    let mode = low_tier_mode(window, machine);
    if let Some(m) = &mode {
        log::info!("full screen at {}x{}", m.w, m.h);
    }
    if let Err(e) = window.set_display_mode(mode) {
        log::warn!("full-screen size: {e}");
    }
}

/// The smaller display mode for [`set_fullscreen_size`]; `None`: the
/// display's own size.
fn low_tier_mode(
    window: &sdl3::video::Window,
    machine: &stepcraft_config::MachineSettings,
) -> Option<sdl3::video::DisplayMode> {
    if machine.video.quality != stepcraft_config::Quality::Low
        && !stepcraft_config::on_small_board()
    {
        return None;
    }
    let display = window.get_display().ok()?;
    let mut want = display.get_mode().ok()?;
    let res = machine.video.resolution;
    let (w, h) = (
        i32::try_from(res.width).ok()?,
        i32::try_from(res.height).ok()?,
    );
    if want.w <= w && want.h <= h {
        return None;
    }
    (want.w, want.h) = (w, h);
    match display.get_closest_display_mode(&want, false) {
        Ok(m) => Some(m),
        Err(e) => {
            log::warn!("no {w}x{h} display mode ({e}); using the display's own size");
            None
        }
    }
}

/// Start-up timing in the log (debug level: `RUST_LOG=stepcraft::app=debug`).
fn startup_mark(step: &str) {
    log::debug!(
        "startup: {step} done at {:.0} ms",
        crate::console::uptime() * 1000.0
    );
}

/// Runs the game until quit.
pub fn run(args: PlayArgs) -> Result<()> {
    let mut store = open_store(args.config_dir.as_ref())?;
    log::info!("config in {}", store.dir().display());
    crate::moments::measure_saved(&mut store);
    crate::rescore::fill_saved(&mut store);

    // Validate --profile / --mode early.
    let mut presets = Vec::new();
    for name in &args.profile {
        presets.push(store.launchers().find(name).cloned().ok_or_else(|| {
            let names: Vec<&str> = store
                .launchers()
                .launchers
                .iter()
                .map(|l| l.name.as_str())
                .collect();
            anyhow!("no launcher preset {name:?}; have {}", names.join(", "))
        })?);
    }
    let mode = match &args.mode {
        Some(m) => PlayMode::parse(m).ok_or_else(|| {
            anyhow!("unknown mode {m:?}; use SOLO, DOUBLES, 2P, 3P, 4P or \"2P DOUBLE\"")
        })?,
        None => store.settings().launcher.default_mode,
    };
    let session = (!presets.is_empty()).then(|| Session::new(mode, presets));

    // Songs: the cached list now, the folders scanned in the background
    // while the window, GPU and audio start up. Scripted runs (autoplay,
    // recordings, injected input) scan first so they see every song.
    let t_scan = Instant::now();
    let roots = song_roots(&store, &args.songs);
    let scanned_options = scan_options(&store);
    let cache = store.dir().join(CACHE_FILE);
    let scripted = args.autoplay
        || args.record.is_some()
        || !args.inject.is_empty()
        || !args.pointer.is_empty();
    // Runs that drive themselves never stop for the benchmark offer.
    let no_offer = scripted || !args.screenshot_after.is_empty() || args.quit_after.is_some();
    let (library, scan) = if scripted {
        let library = SongLibrary::scan_with(&roots, Some(&cache), scanned_options);
        log::info!(
            "{} songs ({} cached, {} parsed, {} failed, {} without audio) in {:.0} ms",
            library.songs.len(),
            library.stats.cached,
            library.stats.parsed,
            library.stats.failed,
            library.stats.missing_audio,
            t_scan.elapsed().as_secs_f64() * 1000.0
        );
        (library, None)
    } else {
        let library =
            SongLibrary::from_cache(&roots, Some(&cache), scanned_options).unwrap_or_default();
        log::info!(
            "{} songs from the song cache in {:.0} ms; scanning the song folders in the background",
            library.songs.len(),
            t_scan.elapsed().as_secs_f64() * 1000.0
        );
        let scan = crate::scan::BackgroundScan::start(roots.clone(), cache, scanned_options);
        (library, Some(scan))
    };
    if scan.is_none() {
        crate::rescore::stamp_steps(&mut store, &library);
    }

    let sdl = sdl3::init().map_err(|e| anyhow!("SDL init: {e}"))?;
    let video = sdl.video().map_err(|e| anyhow!("SDL video: {e}"))?;
    let mut input = SdlBackend::new(&sdl).map_err(|e| anyhow!("SDL input: {e}"))?;
    startup_mark("SDL and input");
    let machine = store.machine();
    let res = machine.video.resolution;
    let fullscreen = (args.kiosk || store.settings().video.fullscreen) && !args.windowed;
    let mut window = video
        .window("StepStream", res.width, res.height)
        .position_centered()
        .resizable()
        .high_pixel_density()
        .build()
        .context("creating window")?;
    startup_mark("window");
    set_window_icon(&mut window);
    let logo_image = crate::logo::find();
    set_fullscreen_size(&mut window, &machine);
    if fullscreen {
        if let Err(e) = window.set_fullscreen(true) {
            log::warn!("fullscreen: {e}");
        }
    }
    let (pw, ph) = window.size_in_pixels();
    let rcfg = RenderConfig {
        vsync: store.settings().video.vsync,
        clear_color: Color::BLACK,
        ..RenderConfig::default()
    };
    // SAFETY: `window` (and the SDL video subsystem behind it) is declared
    // before `renderer` in this function and so outlives it; the renderer is
    // dropped explicitly before the window below.
    let mut renderer =
        unsafe { Renderer::new_from_raw(&window, [pw, ph], rcfg) }.context("creating renderer")?;
    startup_mark("renderer");
    let fonts = load_fonts(&mut renderer, store.dir(), &store.settings().theme.fonts)?;
    startup_mark("fonts");
    let mut loaded_fonts = store.settings().theme.fonts.clone();
    let audio = open_audio(&store);
    apply_audio_settings(&store, &audio);
    startup_mark("audio");

    let mode = session.as_ref().map_or(PlayMode::Solo, |s| s.mode);
    let mut pipeline = InputPipeline::new(store.bindings().clone(), mode);
    pipeline.debouncer = stepcraft_input::Debouncer::new(Duration::from_millis(u64::from(
        store.settings().gameplay.debounce_release_ms,
    )));
    let footer = footer_hint(store.bindings(), mode, input.devices());

    crate::theme::apply(&store.settings().theme);
    let mut ctx = Ctx::new(store, audio, library, fonts, args, session);
    ctx.scan = scan;
    ctx.pace = crate::pace::Pace::new(ctx.store.dir(), stepcraft_config::on_small_board());
    ctx.ui_sounds.preload(&ctx.audio);
    ctx.footer = footer;
    ctx.visualizer = crate::visualizer::Visualizer::new(Some(video.clone()));
    if !no_offer {
        let config = ctx.store.dir().to_path_buf();
        if let Some(from) = crate::update::take_updated_from(&config) {
            ctx.vis_tag = Some((
                format!(
                    "Updated to StepStream {} (was {from})",
                    stepcraft_config::version_label()
                ),
                false,
                10.0,
            ));
        }
        ctx.updater = crate::update::Updater::start(config, ctx.store.settings().update.mode);
    }
    // Scripted runs stay offline, but for tests that name their own server.
    if !no_offer || std::env::var_os(crate::online::SERVER_ENV).is_some() {
        ctx.online = crate::online::Online::start(ctx.store.dir());
    }
    update_display(&window, &mut ctx);
    startup_mark("menu sounds and visualizer");

    ctx.scripted = no_offer;
    ctx.unlocked = ctx.args.unlocked;
    ctx.has_launcher = ctx.session.is_none();
    log::info!(
        "launcher: {}",
        match (ctx.kiosk, ctx.unlocked) {
            (true, _) => "kiosk (Alt+F4 closes the game)",
            (_, true) => "unlocked",
            _ => "locked",
        }
    );
    ctx.logo = logo_image.map(|l| crate::logo::upload(&mut renderer, &l));
    ctx.sponsor_logo = crate::assets::find_image(crate::assets::PACTO_LOGO)
        .and_then(|p| crate::logo::read(&p).map_err(|e| log::warn!("{e:#}")).ok())
        .map(|l| crate::logo::upload(&mut renderer, &l));
    ctx.fit_faces = crate::assets::FIT_FACES
        .iter()
        .filter_map(|b| image::load_from_memory(b).ok())
        .map(|i| crate::logo::upload(&mut renderer, &i.to_rgba8()))
        .collect();
    if ctx.fit_faces.len() != 5 {
        ctx.fit_faces.clear();
    }
    let mut mice_source = stepcraft_input::open_mouse_source();
    let mut mouse = MouseTracker::new();
    let mouse_util = sdl.mouse();
    let text_util = video.text_input();
    let mut motions: Vec<MouseMotion> = Vec::new();
    let mut raw_events: Vec<RawEvent> = Vec::new();
    let mut pointer_script: Vec<(f64, PointerOp)> = ctx
        .args
        .pointer
        .iter()
        .map(|s| PointerOp::parse(s))
        .collect::<Result<_>>()?;
    pointer_script.sort_by(|a, b| a.0.total_cmp(&b.0));

    ctx.now = sdl_seconds();
    let mut screen = match &ctx.session {
        Some(_) => Screen::wheel(&mut ctx),
        None => Screen::menu(&mut ctx),
    };
    pipeline.resolver.set_layer(screen.layer());
    startup_mark("first screen");

    let mut events = sdl.event_pump().map_err(|e| anyhow!("SDL events: {e}"))?;
    let t0 = sdl_seconds();
    let mut shots: Vec<(f64, PathBuf)> = ctx
        .args
        .screenshot_after
        .iter()
        .copied()
        .zip(ctx.args.screenshot_path.iter().cloned())
        .collect();
    shots.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut shot_pending: Option<PathBuf> = None;
    let mut recorder = ctx.args.record.clone().map(|path| {
        let audio = crate::record::AudioSource {
            tap: ctx.audio.pcm_tap(),
            sample_rate: ctx.audio.sample_rate(),
        };
        crate::record::Recorder::new(path, Some(audio))
    });
    let mut first_frame_logged = false;
    // Synthetic presses and releases: (time after start, player, action, pressed).
    let mut injected: Vec<(f64, u8, stepcraft_config::bindings::Action, bool)> = Vec::new();
    for spec in &ctx.args.inject {
        let (t, p, a, hold) = parse_inject(spec)?;
        injected.push((t, p, a, true));
        injected.push((t + hold.max(0.0), p, a, false));
    }
    injected.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut last_reload = 0.0;
    // A rescan asked for by another process (MCP after the pack optimizer
    // replaced a pack).
    let mut rescan_seen = ctx.store.rescan_requested();
    // `settings.input.raw_hid` as last applied (checked every frame, so the
    // Settings screen and MCP both take effect at once).
    let mut raw_hid_applied: Option<bool> = None;
    // The same for `settings.input.own_thread`.
    let mut own_thread_applied = false;
    let mut last_frame = sdl_seconds();
    let mut actions: Vec<ActionEvent> = Vec::new();
    let mut inputs: Vec<Input> = Vec::new();
    let mut fps_frames = 0u32;
    let mut late = crate::pace::LateFrames::default();
    let gpu = renderer.adapter_info().name;
    let mut last_used = last_frame;
    let mut held = crate::lights::Held::default();
    let mut lights_cfg = crate::lights::Configured::default();
    let mut signals = crate::lights::Signals::default();
    let mut fps_since = last_frame;
    let mut kiosk_watch = crate::kiosk::Watch::start(last_frame);
    let mut kiosk_idle = crate::kiosk::Idle::Here;

    'main: loop {
        // ---- events -------------------------------------------------------------
        let now_s = sdl_seconds();
        let mut ptr = Pointer::default();
        let mut wheel_y = 0.0f32;
        let mut wheel_x = 0.0f32;
        ctx.text.clear();
        // Spinner motion first, so SDL motion it caused can be ignored.
        motions.clear();
        mice_source.poll(&mut motions);
        for m in &motions {
            ctx.mouse_activity.retain(|a| a.backend_id != m.backend_id);
            ctx.mouse_activity.push(MouseActivity {
                backend_id: m.backend_id,
                amount: m.dx.abs() + m.dy.abs(),
                at: now_s,
            });
            let spin = input
                .devices()
                .mouse(m.backend_id)
                .filter(|i| i.has_ids())
                .and_then(|i| ctx.store.settings().input.spin_device(i.vid, i.pid));
            if let Some(dev) = spin {
                mouse.spinner.motion(spin_rows(m, dev), now_s);
                mouse.last_spin = now_s;
            }
        }
        let spin_guard = now_s - mouse.last_spin < SPIN_POINTER_GUARD;
        let mut warp_back = false;
        for event in events.poll_iter() {
            match &event {
                Event::Quit { .. } => break 'main,
                // The owner's way out of a kiosk, also where no window
                // manager handles it (Batocera).
                Event::KeyDown {
                    keycode: Some(Keycode::F4),
                    keymod,
                    ..
                } if ctx.kiosk
                    && keymod.intersects(
                        sdl3::keyboard::Mod::LALTMOD | sdl3::keyboard::Mod::RALTMOD,
                    ) =>
                {
                    break 'main
                }
                // Only the game window's own events: the hidden projectM
                // window reports its size too, and must not resize the
                // game's surface (it shrank the picture into a corner).
                Event::Window { window_id, .. } if *window_id != window.id() => {}
                Event::Window {
                    win_event: WindowEvent::PixelSizeChanged(w, h),
                    ..
                } => renderer.resize((*w).max(0) as u32, (*h).max(0) as u32),
                // Only a window that had the focus can lose it, so a game
                // started behind other windows (or with no window manager)
                // plays on. Scripted runs never pause or mute.
                Event::Window {
                    win_event: WindowEvent::FocusLost,
                    ..
                } if !no_offer => {
                    ctx.unfocused = true;
                    apply_audio_focus(&ctx);
                }
                Event::Window {
                    win_event: WindowEvent::FocusGained,
                    ..
                } => {
                    ctx.unfocused = false;
                    apply_audio_focus(&ctx);
                }
                Event::Window {
                    win_event: WindowEvent::MouseLeave,
                    ..
                } => {
                    mouse.window_pos = None;
                    mouse.canvas_pos = None;
                }
                Event::KeyDown {
                    keycode: Some(Keycode::F11),
                    repeat: false,
                    ..
                } => {
                    let fs = !matches!(window.fullscreen_state(), sdl3::video::FullscreenType::Off);
                    if let Err(e) = window.set_fullscreen(!fs) {
                        log::warn!("fullscreen toggle: {e}");
                    }
                }
                Event::MouseMotion { x, y, .. } => {
                    if spin_guard {
                        warp_back = true;
                    } else {
                        mouse.window_pos = Some([*x, *y]);
                        mouse.canvas_pos = Some(to_canvas(&window, &renderer, *x, *y));
                        mouse.last_motion = now_s;
                        ptr.moved = true;
                    }
                }
                Event::MouseButtonDown {
                    mouse_btn,
                    clicks,
                    x,
                    y,
                    ..
                } => {
                    let p = to_canvas(&window, &renderer, *x, *y);
                    mouse.window_pos = Some([*x, *y]);
                    mouse.canvas_pos = Some(p);
                    mouse.last_motion = now_s;
                    match mouse_btn {
                        MouseButton::Left => {
                            ptr.click = Some(p);
                            ptr.double = *clicks >= 2;
                            mouse.left_down = true;
                            mouse.repeat.press(now_s);
                        }
                        MouseButton::Right => ptr.right_click = true,
                        _ => {}
                    }
                }
                Event::MouseButtonUp {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } => {
                    ptr.release = Some(to_canvas(&window, &renderer, *x, *y));
                    mouse.left_down = false;
                    mouse.repeat.release();
                }
                Event::MouseWheel {
                    x, y, direction, ..
                } => {
                    let sign = if matches!(direction, MouseWheelDirection::Flipped) {
                        -1.0
                    } else {
                        1.0
                    };
                    wheel_y += y * sign;
                    wheel_x += x * sign;
                    mouse.last_motion = now_s;
                }
                Event::TextInput { text, .. } if ctx.text_active => {
                    ctx.text.push(TextKey::Char(text.clone()));
                }
                Event::KeyDown {
                    keycode: Some(k), ..
                } if ctx.text_active => {
                    let t = match *k {
                        Keycode::Backspace => Some(TextKey::Backspace),
                        Keycode::Delete => Some(TextKey::Delete),
                        Keycode::Return | Keycode::KpEnter => Some(TextKey::Enter),
                        Keycode::Escape => Some(TextKey::Escape),
                        Keycode::Tab => Some(TextKey::Tab),
                        Keycode::Up => Some(TextKey::Up),
                        Keycode::Down => Some(TextKey::Down),
                        Keycode::Left => Some(TextKey::Left),
                        Keycode::Right => Some(TextKey::Right),
                        Keycode::Home => Some(TextKey::Home),
                        Keycode::End => Some(TextKey::End),
                        _ => None,
                    };
                    ctx.text.extend(t);
                    // Typing never drives game actions.
                    continue;
                }
                _ => {}
            }
            input.handle_event(&event);
        }
        if warp_back {
            // The spinner moved the OS pointer: put it back where the
            // player left it.
            if let Some([x, y]) = mouse.window_pos {
                mouse_util.warp_mouse_in_window(&window, x, y);
            }
        }
        let frame_start = sdl_seconds();
        ctx.dt = (frame_start - last_frame).clamp(0.0, 0.25);
        last_frame = frame_start;
        ctx.now = frame_start;
        let elapsed = frame_start - t0;

        // ---- mouse ----------------------------------------------------------------
        ptr.wheel_rows = mouse.wheel.notches(-wheel_y, frame_start);
        ptr.wheel_x = wheel_x.round() as i32;
        ptr.spin_rows = mouse.spinner.update(frame_start, ctx.dt);
        ptr.down = mouse.left_down;
        ptr.repeat = None;
        if mouse.left_down && ptr.click.is_none() && mouse.repeat.tick(frame_start) {
            ptr.repeat = mouse.canvas_pos;
        }
        while pointer_script.first().is_some_and(|(t, _)| elapsed >= *t) {
            let (_, op) = pointer_script.remove(0);
            op.apply(&mut ptr, &mut ctx.text, &mut mouse.canvas_pos);
            mouse.left_down = ptr.down;
            mouse.last_motion = frame_start;
        }
        let playing = matches!(screen, Screen::Gameplay(_));
        if playing {
            let target = ctx.target_fps();
            ctx.fps.frame(frame_start, target);
        } else {
            ctx.fps.reset();
        }
        let paced = ctx.paced_fps();
        late.frame(ctx.dt, paced);
        let (pw, ph) = window.size_in_pixels();
        ctx.pace.set_machine(&gpu, [pw, ph], paced);
        ctx.pace.frame(crate::pace::Now {
            time: frame_start,
            in_song: playing,
            playing: matches!(&screen, Screen::Gameplay(g) if g.moving()),
            video: matches!(&screen, Screen::Gameplay(g) if g.plays_video()),
            in_use: frame_start - last_used < IN_USE_S,
            target: paced,
            // A recording costs frames itself.
            auto: ctx.store.settings().video.auto_detail && ctx.args.record.is_none(),
        });
        renderer.set_layer_detail(ctx.pace.detail().layer());
        // In a song there is no mouse, but setting up a practice has one.
        let no_mouse = matches!(&screen, Screen::Gameplay(g) if !g.takes_mouse());
        let show = !no_mouse && frame_start - mouse.last_motion < CURSOR_IDLE_HIDE;
        if show != mouse.cursor_shown {
            mouse_util.show_cursor(show);
            mouse.cursor_shown = show;
        }
        ptr.pos = if show { mouse.canvas_pos } else { None };
        if no_mouse {
            ptr.click = None;
            ptr.repeat = None;
            ptr.right_click = false;
        }
        ctx.pointer = ptr;
        if frame_start - mouse.last_mice_refresh >= MICE_REFRESH {
            mouse.last_mice_refresh = frame_start;
            let names = SdlBackend::sdl_mice();
            if input.registry_mut().set_mice(mice_source.devices(), &names) {
                ctx.mice = input.devices().mice().to_vec();
                for m in &ctx.mice {
                    log::info!("mouse: {m}");
                }
            }
            ctx.devices = input.devices().devices().cloned().collect();
        }

        // ---- input --------------------------------------------------------------
        let want_raw_hid = ctx.store.settings().input.raw_hid;
        if raw_hid_applied != Some(want_raw_hid) {
            raw_hid_applied = Some(want_raw_hid);
            set_raw_hid(&mut input, want_raw_hid);
        }
        let want_own_thread = cfg!(windows) && ctx.store.settings().input.own_thread;
        if own_thread_applied != want_own_thread {
            own_thread_applied = want_own_thread;
            match input.set_own_thread(want_own_thread) {
                Ok(()) => log::info!("input on its own thread: {want_own_thread}"),
                Err(e) => log::warn!("input on its own thread: {e}"),
            }
        }
        actions.clear();
        raw_events.clear();
        if input
            .registry_mut()
            .set_rules(&ctx.store.settings().input.devices)
        {
            ctx.devices = input.devices().devices().cloned().collect();
        }
        input.poll(&mut raw_events);
        pipeline
            .resolver
            .set_gamepad_slots(&input.devices().gamepad_slots());
        ctx.raw.clear();
        for ev in raw_events.iter().filter(|e| e.pressed) {
            let key = input.devices().binding_key(&ev.device);
            let label = format!(
                "{}  {}",
                input.devices().describe(&key),
                control_name(&key, &ev.control)
            );
            let targets = pipeline.resolver.targets(&ev.device, &ev.control);
            let mut players: Vec<u8> = targets.iter().map(|t| t.player).collect();
            players.sort_unstable();
            players.dedup();
            ctx.raw.push(RawPress {
                device: key,
                control: ev.control.clone(),
                label,
                stamp: input.stamp(&ev.device),
                players,
            });
        }
        ctx.note_presses();
        pipeline.push(&raw_events, &mut actions);
        pipeline.poll(SdlBackend::now(), &mut actions);
        inputs.clear();
        inputs.extend(actions.iter().map(|a| {
            let t = ts_seconds(a.timestamp);
            Input {
                player: a.player,
                side: a.side,
                action: a.action,
                pressed: a.pressed,
                time: t,
                age: (frame_start - t).max(0.0),
            }
        }));

        if !inputs.is_empty() || mouse.last_motion > last_used {
            last_used = frame_start;
        }
        while injected.first().is_some_and(|(t, ..)| elapsed >= *t) {
            let (t, player, action, pressed) = injected.remove(0);
            inputs.push(Input {
                player,
                side: 0,
                action,
                pressed,
                time: t0 + t,
                age: (elapsed - t).max(0.0),
            });
        }

        // ---- config hot reload --------------------------------------------------
        ctx.launchers_changed = false;
        if frame_start - last_reload >= 1.0 {
            last_reload = frame_start;
            update_display(&window, &mut ctx);
            match ctx.store.reload_if_changed() {
                Ok(changed) if !changed.is_empty() => {
                    log::info!("config reloaded: {changed:?}");
                    for f in changed {
                        match f {
                            ConfigFile::Bindings => {
                                pipeline.resolver.set_table(ctx.store.bindings().clone());
                            }
                            ConfigFile::Launchers => {
                                ctx.refresh_preset();
                                ctx.launchers_changed = true;
                            }
                            ConfigFile::Settings => {
                                if ctx.refresh_traditional() {
                                    ctx.launchers_changed = true;
                                }
                                apply_audio_settings(&ctx.store, &ctx.audio);
                                renderer.set_vsync(ctx.store.settings().video.vsync);
                                if song_roots(&ctx.store, &ctx.args.songs) != ctx.scanned_roots
                                    || scan_options(&ctx.store) != ctx.scanned_options
                                {
                                    rescan(&mut ctx);
                                }
                            }
                            _ => {}
                        }
                    }
                    let mode = screen.input_mode(&ctx);
                    pipeline.resolver.set_mode(mode);
                    ctx.footer = footer_hint(ctx.store.bindings(), mode, input.devices());
                }
                Ok(_) => {}
                Err(e) => log::warn!("config reload failed (keeping old values): {e}"),
            }
            let asked = ctx.store.rescan_requested();
            if asked != rescan_seen {
                rescan_seen = asked;
                log::info!("rescan requested");
                rescan(&mut ctx);
            }
        }

        // ---- online --------------------------------------------------------------
        // Not while a result may still move to the profile's other side.
        let wait = playing || matches!(&screen, Screen::Results(r) if r.asking().is_some());
        ctx.online.update(&mut ctx.store, ctx.now, wait);
        if ctx.online.changed {
            // Settings or results from the player's other PC.
            ctx.refresh_preset();
            ctx.launchers_changed = true;
            crate::theme::apply(&ctx.store.settings().theme);
        }

        // ---- kiosk: is anybody there? -------------------------------------------
        if ctx.kiosk {
            let p = &ctx.pointer;
            let pressed = inputs.iter().any(|i| i.pressed)
                || !ctx.text.is_empty()
                // Opening the window moves the pointer too.
                || (p.moved && !kiosk_watch.fresh())
                || p.down
                || p.right_click
                || p.wheel_rows != 0
                || p.wheel_x != 0
                || p.spin_rows != 0;
            let after = f64::from(ctx.store.settings().launcher.kiosk_idle_seconds);
            // On the start screen there is nothing to go back from.
            let busy = screen.playing() && !ctx.args.autoplay;
            let warned = matches!(kiosk_idle, crate::kiosk::Idle::Warning(_));
            kiosk_idle = match screen {
                Screen::Menu(_) => {
                    // Whoever leaves it is there.
                    kiosk_watch = crate::kiosk::Watch::new(frame_start);
                    crate::kiosk::Idle::Here
                }
                _ => kiosk_watch.update(frame_start, pressed, busy, after),
            };
            // The press that answers the countdown does nothing else.
            if warned && pressed {
                inputs.retain(|i| !i.pressed);
                ctx.text.clear();
                ctx.pointer = Pointer {
                    pos: ctx.pointer.pos,
                    ..Pointer::default()
                };
            }
        }

        // ---- update ---------------------------------------------------------------
        if screen.menu_sounds() && !ctx.text_active {
            menu_sounds(&mut ctx, &inputs);
        }
        // The background song scan: held while a song plays, its results
        // taken on screens that can show a new song list.
        if let Some(scan) = &ctx.scan {
            scan.set_paused(playing);
        }
        ctx.timing.set_paused(playing);
        if screen.takes_library() {
            ctx.poll_scan();
        }
        // The visualizer benchmark: offered on menus (never mid-song), and
        // the offer takes the input while it's up.
        let offer_screen = screen.takes_library() && !matches!(screen, Screen::Settings(_));
        ctx.update_vis_bench(offer_screen && !ctx.text_active, no_offer || ctx.kiosk);
        ctx.follow_updates();
        let none: Vec<Input> = Vec::new();
        let shown = if offer_screen && ctx.vis_offer_input(&inputs, &mut renderer) {
            &none
        } else {
            &inputs
        };
        // The wheel opens again on the side a player steps on.
        if matches!(screen, Screen::Wheel(_)) && !ctx.text_active && ctx.follow_presses() {
            screen.leave(&mut ctx, &mut renderer);
            // On that side's levels.
            ctx.wheel_memory.range = None;
            screen = Screen::enter(Next::Wheel, &mut ctx, &mut renderer);
        }
        let next = screen.update(&mut ctx, shown, &mut renderer);
        ctx.visualizer.after_frame();
        // In a kiosk nothing the players press closes the game: it starts
        // over instead, as it does when they are gone.
        let gone = kiosk_idle == crate::kiosk::Idle::Gone;
        let next = match next {
            _ if gone => {
                log::info!("kiosk: nobody there, starting over");
                kiosk_idle = crate::kiosk::Idle::Here;
                Next::Menu
            }
            Next::Quit if ctx.kiosk && matches!(screen, Screen::Menu(_)) => Next::Stay,
            Next::Quit if ctx.kiosk => Next::Menu,
            n => n,
        };
        match next {
            Next::Stay => {}
            Next::Quit => break 'main,
            other => {
                if matches!(other, Next::Menu) {
                    kiosk_watch = crate::kiosk::Watch::start(frame_start);
                }
                screen.leave(&mut ctx, &mut renderer);
                ctx.set_text_input(false);
                ctx.skins.preview = None;
                mouse.spinner.stop();
                screen = Screen::enter(other, &mut ctx, &mut renderer);
            }
        }
        // Training goes from its menu to playing without a change of screen.
        pipeline.resolver.set_layer(screen.layer());
        for req in std::mem::take(&mut ctx.requests) {
            match req {
                Request::Fullscreen(on) => {
                    if !(on && ctx.args.windowed) {
                        if let Err(e) = window.set_fullscreen(on) {
                            log::warn!("fullscreen: {e}");
                        }
                    }
                }
                Request::Vsync(on) => renderer.set_vsync(on),
                Request::Resolution(w, h) => {
                    set_fullscreen_size(&mut window, &ctx.store.machine());
                    if matches!(window.fullscreen_state(), sdl3::video::FullscreenType::Off) {
                        if let Err(e) = window.set_size(w, h) {
                            log::warn!("resolution: {e}");
                        }
                    }
                }
                Request::ReopenAudio => {
                    ctx.audio.stop();
                    ctx.audio = open_audio(&ctx.store);
                    apply_audio_settings(&ctx.store, &ctx.audio);
                    apply_audio_focus(&ctx);
                }
                Request::ApplyAudio => apply_audio_settings(&ctx.store, &ctx.audio),
                Request::Rescan => rescan(&mut ctx),
                Request::VisualizerBench => ctx.start_vis_bench(&mut renderer),
                Request::Bindings => {
                    pipeline.resolver.set_table(ctx.store.bindings().clone());
                    ctx.footer = footer_hint(
                        ctx.store.bindings(),
                        pipeline.resolver.mode(),
                        input.devices(),
                    );
                }
                Request::Clipboard(text) => {
                    if let Err(e) = video.clipboard().set_clipboard_text(&text) {
                        log::warn!("clipboard: {e}");
                    }
                }
                Request::TextInput(on) => {
                    if on {
                        text_util.start(&window);
                    } else {
                        text_util.stop(&window);
                    }
                    // Keys held when typing started or stopped must not stick.
                    let mut released = Vec::new();
                    pipeline.release_all(SdlBackend::now(), &mut released);
                }
            }
        }

        // The menu switches routing when players pick presets; other screens
        // use the session's mode.
        let mode = screen.input_mode(&ctx);
        if mode != pipeline.resolver.mode() {
            pipeline.resolver.set_mode(mode);
            ctx.footer = footer_hint(ctx.store.bindings(), mode, input.devices());
        }

        // Fonts from <config>/Fonts follow the config too.
        if ctx.store.settings().theme.fonts != loaded_fonts {
            loaded_fonts = ctx.store.settings().theme.fonts.clone();
            match load_fonts(&mut renderer, ctx.store.dir(), &loaded_fonts) {
                Ok(f) => ctx.fonts = f,
                Err(e) => log::warn!("fonts: {e:#}"),
            }
        }
        // Lights: the screen's own (gameplay notes, or the menu chase) plus
        // whatever is held.
        lights_cfg.sync(
            &ctx.lights,
            ctx.store.machine().lights,
            &ctx.store.settings().theme,
            ctx.store.dir(),
        );
        {
            let mode = screen.input_mode(&ctx);
            if ctx.text_active {
                held.clear();
            } else {
                held.apply(mode, &inputs);
            }
            let base = screen
                .lights(&ctx)
                .unwrap_or_else(|| crate::lights::menu_state(ctx.now, mode));
            let state = base.union(&held.state());
            ctx.lights.set(state);
            signals.update(&mut ctx, &screen, &held, &inputs);
        }
        // Note skins bake on worker threads (about a second each); the flat
        // skin stands in until they are ready.
        let session_skins = ctx
            .session
            .as_ref()
            .map(|s| s.noteskins.clone())
            .unwrap_or_default();
        ctx.skins.update(&ctx.store, &session_skins, &mut renderer);
        // Theme colours follow the config (Settings screen, MCP, hand edits).
        if crate::theme::apply(&ctx.store.settings().theme) {
            log::info!("theme colours updated");
        }

        // ---- draw -----------------------------------------------------------------
        if shot_pending.is_none() && shots.first().is_some_and(|(t, _)| elapsed >= *t) {
            shot_pending = Some(shots.remove(0).1);
            renderer.request_screen_screenshot();
        }
        if recorder.as_ref().is_some_and(|r| r.wants(frame_start)) {
            renderer.request_screenshot();
        }
        {
            let mut frame = renderer.begin_frame();
            screen.draw(&ctx, &mut frame);
            if let Some(scan) = ctx.scan.as_ref().filter(|_| screen.takes_library()) {
                crate::scan::draw_indicator(scan, &ctx.fonts, ctx.now, &mut frame);
            }
            let in_song = matches!(screen, Screen::Gameplay(_));
            if let Some(job) = ctx.vis_bench.as_ref().filter(|_| !in_song) {
                crate::visualizer::offer::draw_tag(
                    &job.status(),
                    crate::theme::pal().accent,
                    &ctx.fonts,
                    &mut frame,
                );
            } else if let Some((text, err, _)) = ctx
                .vis_tag
                .as_ref()
                .filter(|t| t.2 > ctx.now && !in_song && !ctx.kiosk)
            {
                let color = if *err {
                    crate::theme::pal().judgment_miss
                } else {
                    crate::theme::pal().judgment_great
                };
                crate::visualizer::offer::draw_tag(text, color, &ctx.fonts, &mut frame);
            }
            if let Some(offer) = ctx
                .vis_offer
                .as_ref()
                .filter(|_| screen.takes_library() && !matches!(screen, Screen::Settings(_)))
            {
                crate::visualizer::offer::draw_offer(
                    &ctx.fonts,
                    ctx.pointer.pos,
                    offer.focus,
                    crate::theme::W,
                    crate::theme::H,
                    &mut frame,
                );
            }
            // Never in a showcase recording (capturing costs frames itself).
            if matches!(screen, Screen::Gameplay(_))
                && ctx.store.settings().video.fps_warning
                && ctx.args.record.is_none()
            {
                crate::fps::draw_warning(&ctx.fps, ctx.target_fps(), &ctx.fonts, &mut frame);
            }
            if let crate::kiosk::Idle::Warning(left) = kiosk_idle {
                crate::kiosk::draw_warning(&mut frame, &ctx.fonts, left);
            }
            if let Err(e) = frame.end() {
                log::warn!("frame: {e}");
            }
        }
        if !first_frame_logged {
            first_frame_logged = true;
            log::info!(
                "first frame {:.0} ms after start ({} songs on the wheel so far)",
                crate::console::uptime() * 1000.0,
                ctx.library.songs.len()
            );
        }
        if let Some(img) = renderer.take_screenshot() {
            if let Some(rec) = recorder.as_mut() {
                rec.push(&img, frame_start);
            }
            if let Some(path) = shot_pending.take() {
                if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                    let _ = std::fs::create_dir_all(dir);
                }
                match img.save_png(&path) {
                    Ok(()) => log::info!("screenshot saved to {}", path.display()),
                    Err(e) => log::warn!("screenshot {}: {e}", path.display()),
                }
            }
        }

        fps_frames += 1;
        if frame_start - fps_since >= 5.0 {
            let (n_late, longest) = late.take();
            log::debug!(
                "{:.1} fps, {n_late} late, longest {longest:.1} ms",
                f64::from(fps_frames) / (frame_start - fps_since)
            );
            fps_frames = 0;
            fps_since = frame_start;
        }
        if ctx.args.quit_after.is_some_and(|q| elapsed >= q) && shot_pending.is_none() {
            break;
        }
    }
    if let Some(rec) = recorder {
        rec.finish(ctx.audio.output_latency());
    }
    screen.leave(&mut ctx, &mut renderer);
    ctx.audio.stop();
    // Stop FFmpeg; a finished optimized copy stays for next time.
    ctx.optimizer.shutdown(Duration::from_secs(5));
    // The songs checked so far are kept.
    ctx.timing.cancel();
    drop(renderer);
    drop(window);
    // The window is gone: nobody waits for this.
    ctx.online.finish(&ctx.store);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game's own songs come after every other folder, once.
    #[test]
    fn included_songs_are_the_last_root() {
        let p = |s: &str| PathBuf::from(s);
        let got = with_included(vec![p("mine")], &[p("extra")], Some(Path::new("game")));
        assert_eq!(got, [p("mine"), p("extra"), p("game")]);
        let got = with_included(vec![p("game")], &[], Some(Path::new("game")));
        assert_eq!(got, [p("game")]);
        assert_eq!(with_included(vec![p("mine")], &[], None), [p("mine")]);
    }
}
