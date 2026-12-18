//! The running game: SDL3 window and input, wgpu renderer, audio engine,
//! config hot-reload and the screen state machine.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::Keycode;
use stepcraft_audio::{AudioConfig, AudioEngine};
use stepcraft_config::{preset_order, ConfigFile, ConfigStore, Launcher, PlayMode};
use stepcraft_gameplay::DifficultyRange;
use stepcraft_input::backend::sdl::SdlBackend;
use stepcraft_input::{footer_hint, ActionEvent, InputBackend, InputPipeline, Timestamp};
use stepcraft_render::{Color, RenderConfig, Renderer};

use crate::assets;
use crate::cli::{open_store, PlayArgs};
use crate::library::{SongLibrary, CACHE_FILE};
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
    /// The filter range (the lowest player's, after any double-tap shifts).
    pub range: Option<DifficultyRange>,
    /// Range filter off ("show all songs").
    pub show_all: bool,
}

/// Who is playing: the play mode picked on the menu tile and one preset per
/// player (P1 first).
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub mode: PlayMode,
    pub presets: Vec<Launcher>,
}

impl Session {
    /// `presets` is padded with P1's preset (or cut) to the mode's player count.
    pub fn new(mode: PlayMode, mut presets: Vec<Launcher>) -> Self {
        let n = usize::from(mode.players());
        let first = presets
            .first()
            .cloned()
            .unwrap_or_else(stepcraft_config::Launchers::protected_default);
        presets.truncate(n);
        while presets.len() < n {
            presets.push(first.clone());
        }
        Session { mode, presets }
    }

    pub fn players(&self) -> usize {
        self.presets.len()
    }

    /// Player 1's preset (drives the wheel and saves scores).
    pub fn p1(&self) -> &Launcher {
        &self.presets[0]
    }

    /// The player with the easiest preset (by the menu's preset order); the
    /// wheel filters by their range so everyone has something to play.
    pub fn lowest(&self) -> usize {
        (0..self.presets.len())
            .min_by(|&a, &b| preset_order(&self.presets[a], &self.presets[b]))
            .unwrap_or(0)
    }
}

/// State shared by all screens.
pub struct Ctx {
    pub store: ConfigStore,
    pub audio: AudioEngine,
    pub library: SongLibrary,
    pub fonts: Fonts,
    pub args: PlayArgs,
    /// Mode and presets in use (None before the main menu picked one).
    pub session: Option<Session>,
    pub wheel_memory: WheelMemory,
    /// Footer quit hint built from live bindings.
    pub footer: String,
    /// Frame start on the app clock (seconds).
    pub now: f64,
    /// Seconds since the previous frame.
    pub dt: f64,
    /// Presets changed on disk since the last frame (hot reload).
    pub launchers_changed: bool,
    seed: u64,
}

impl Ctx {
    /// A pseudo-random number (wheel Random entry).
    pub fn random(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }

    /// Re-reads the presets by name after a config change.
    fn refresh_preset(&mut self) {
        let Some(s) = &mut self.session else { return };
        let mut changed = false;
        for p in &mut s.presets {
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
fn sdl_seconds() -> f64 {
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

fn apply_audio_settings(store: &ConfigStore, audio: &AudioEngine) {
    // Config: positive global offset = notes later. The engine adds its
    // offset to the song time, which makes notes earlier, hence the minus.
    audio.set_global_offset(-store.machine().audio.global_offset_ms / 1000.0);
}

fn load_fonts(r: &mut Renderer) -> Result<Fonts> {
    let heading_path = assets::find_font(assets::HEADING_FONT).ok_or_else(|| {
        anyhow!(
            "font {} not found (looked in {:?})",
            assets::HEADING_FONT,
            assets::font_dirs()
        )
    })?;
    let heading = r
        .load_font(&heading_path)
        .with_context(|| format!("loading {}", heading_path.display()))?;
    let body = assets::system_body_font()
        .and_then(|p| r.load_font(&p).ok())
        .unwrap_or(heading);
    Ok(Fonts { heading, body })
}

/// Song roots: configured ones then `--songs`.
fn song_roots(store: &ConfigStore, extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = store.song_roots();
    roots.extend(extra.iter().cloned());
    roots
}

/// Runs the game until quit.
pub fn run(args: PlayArgs) -> Result<()> {
    let store = open_store(args.config_dir.as_ref())?;
    log::info!("config in {}", store.dir().display());

    // Validate --profile / --mode early.
    let mut presets = Vec::new();
    for name in &args.profile {
        presets.push(store.launchers().get(name).cloned().ok_or_else(|| {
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

    let t_scan = Instant::now();
    let roots = song_roots(&store, &args.songs);
    let library = SongLibrary::scan(&roots, Some(&store.dir().join(CACHE_FILE)));
    log::info!(
        "{} songs ({} cached, {} parsed, {} failed) in {:.0} ms",
        library.songs.len(),
        library.stats.cached,
        library.stats.parsed,
        library.stats.failed,
        t_scan.elapsed().as_secs_f64() * 1000.0
    );

    let sdl = sdl3::init().map_err(|e| anyhow!("SDL init: {e}"))?;
    let video = sdl.video().map_err(|e| anyhow!("SDL video: {e}"))?;
    let mut input = SdlBackend::new(&sdl).map_err(|e| anyhow!("SDL input: {e}"))?;
    let machine = store.machine();
    let res = machine.video.resolution;
    let fullscreen = store.settings().video.fullscreen && !args.windowed;
    let mut window = video
        .window("STEPcraft", res.width, res.height)
        .position_centered()
        .resizable()
        .high_pixel_density()
        .build()
        .context("creating window")?;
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
    let fonts = load_fonts(&mut renderer)?;
    let audio = open_audio(&store);
    apply_audio_settings(&store, &audio);

    let mode = session.as_ref().map_or(PlayMode::Solo, |s| s.mode);
    let mut pipeline = InputPipeline::new(store.bindings().clone(), mode);
    pipeline.debouncer = stepcraft_input::Debouncer::new(Duration::from_millis(u64::from(
        store.settings().gameplay.debounce_release_ms,
    )));
    let footer = footer_hint(store.bindings(), mode, input.devices());

    let show_all = args.show_all;
    let mut ctx = Ctx {
        store,
        audio,
        library,
        fonts,
        args,
        session,
        wheel_memory: WheelMemory {
            show_all,
            ..WheelMemory::default()
        },
        footer,
        now: 0.0,
        dt: 0.0,
        launchers_changed: false,
        seed: 0x2545_F491_4F6C_DD1D
            ^ std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64)
            ^ u64::from(std::process::id()),
    };

    ctx.now = sdl_seconds();
    let mut screen = match &ctx.session {
        Some(_) => Screen::wheel(&mut ctx),
        None => Screen::menu(&mut ctx),
    };
    pipeline.resolver.set_layer(screen.layer());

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
    // Synthetic presses and releases: (time after start, player, action, pressed).
    let mut injected: Vec<(f64, u8, stepcraft_config::bindings::Action, bool)> = Vec::new();
    for spec in &ctx.args.inject {
        let (t, p, a, hold) = parse_inject(spec)?;
        injected.push((t, p, a, true));
        injected.push((t + hold.max(0.0), p, a, false));
    }
    injected.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut last_reload = 0.0;
    let mut last_frame = sdl_seconds();
    let mut actions: Vec<ActionEvent> = Vec::new();
    let mut inputs: Vec<Input> = Vec::new();
    let mut fps_frames = 0u32;
    let mut fps_since = last_frame;

    'main: loop {
        // ---- events -------------------------------------------------------------
        for event in events.poll_iter() {
            match &event {
                Event::Quit { .. } => break 'main,
                Event::Window {
                    win_event: WindowEvent::PixelSizeChanged(w, h),
                    ..
                } => renderer.resize((*w).max(0) as u32, (*h).max(0) as u32),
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
                _ => {}
            }
            input.handle_event(&event);
        }
        let frame_start = sdl_seconds();
        ctx.dt = (frame_start - last_frame).clamp(0.0, 0.25);
        last_frame = frame_start;
        ctx.now = frame_start;
        let elapsed = frame_start - t0;

        // ---- input --------------------------------------------------------------
        actions.clear();
        pipeline.update(&mut input, SdlBackend::now(), &mut actions);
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
                                apply_audio_settings(&ctx.store, &ctx.audio);
                                renderer.set_vsync(ctx.store.settings().video.vsync);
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
        }

        // ---- update ---------------------------------------------------------------
        let next = screen.update(&mut ctx, &inputs, &mut renderer);
        match next {
            Next::Stay => {}
            Next::Quit => break 'main,
            other => {
                screen.leave(&mut ctx, &mut renderer);
                screen = Screen::enter(other, &mut ctx, &mut renderer);
                pipeline.resolver.set_layer(screen.layer());
            }
        }
        // The menu switches routing when players pick presets; other screens
        // use the session's mode.
        let mode = screen.input_mode(&ctx);
        if mode != pipeline.resolver.mode() {
            pipeline.resolver.set_mode(mode);
            ctx.footer = footer_hint(ctx.store.bindings(), mode, input.devices());
        }

        // ---- draw -----------------------------------------------------------------
        if shot_pending.is_none() && shots.first().is_some_and(|(t, _)| elapsed >= *t) {
            shot_pending = Some(shots.remove(0).1);
            renderer.request_screenshot();
        }
        {
            let mut frame = renderer.begin_frame();
            screen.draw(&ctx, &mut frame);
            if let Err(e) = frame.end() {
                log::warn!("frame: {e}");
            }
        }
        if let Some(img) = renderer.take_screenshot() {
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
            log::debug!(
                "{:.1} fps",
                f64::from(fps_frames) / (frame_start - fps_since)
            );
            fps_frames = 0;
            fps_since = frame_start;
        }
        if ctx.args.quit_after.is_some_and(|q| elapsed >= q) && shot_pending.is_none() {
            break;
        }
    }
    screen.leave(&mut ctx, &mut renderer);
    ctx.audio.stop();
    drop(renderer);
    drop(window);
    Ok(())
}
