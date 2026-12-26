//! The music visualizer behind the song wheel and songs (docs/SPEC.md
//! "Backgrounds and visualizer").
//!
//! On the High tier, with `settings.video.visualizer = "projectm"`, the
//! projectM library installed next to the executable and MilkDrop presets
//! installed, projectM renders on its own thread ([`worker`]) and its
//! frames are uploaded into a texture here. Anything missing or failing
//! (Low tier, no library, no presets, the renderer itself on OpenGL, a
//! driver error) leaves [`Visualizer::texture`] at `None` and the screens
//! draw the built-in line backdrop instead; each reason is logged once.
//!
//! Either way the backdrop goes through the renderer's tone layer
//! ([`stepcraft_render::Frame::begin_tone_layer`]): computed darkening
//! driven by the preset's background brightness.

pub mod bench;
pub mod offer;
pub mod presets;
mod projectm;
pub mod quality;
pub mod tint;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::JoinHandle;

use sdl3::sys::video as sv;
use stepcraft_audio::PcmTap;
use stepcraft_config::{ConfigStore, Quality, VisualizerKind};
use stepcraft_render::{
    Color, Frame, FrameStream, LogoTint, Renderer, Sprite, TextureId, ToneMap, UvRect,
};

use crate::pace::Detail;
use worker::{Config, GlTarget, Msg, Shared, Status};

/// Frames older than this count as stale (the visualizer was paused).
const FRESH_S: f64 = 0.5;
/// Seconds the interface takes to pick up the visualizer's colours when it
/// starts, and to drop them when it stops.
const TINT_FADE_S: f64 = 0.4;
/// How often a missing preset folder or library is looked for again.
const RETRY_S: f64 = 10.0;
/// projectM frames are darkened more than song backgrounds.
const PROJECTM_GAIN: f32 = 0.7;
/// Background brightness at which the stand-in lines show as designed.
const STAND_IN_NOMINAL: f32 = 0.5;

/// The folder holding the executable.
pub fn exe_dir() -> Option<PathBuf> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        std::env::current_exe()
            .ok()?
            .parent()
            .map(Path::to_path_buf)
    })
    .clone()
}

/// What the settings ask of the visualizer.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub quality: Quality,
    pub kind: VisualizerKind,
    config: Config,
    /// Start even without presets of the player's own: the song asks for some,
    /// and a few come with the game.
    cued: bool,
}

impl Want {
    /// For the standalone visualizer: projectM on, with most of the frame.
    pub fn standalone(store: &ConfigStore) -> Self {
        let mut w = Want::from_store(store);
        w.quality = Quality::High;
        w.kind = VisualizerKind::Projectm;
        w.config.shuffle = true;
        w.config.budget_share = quality::STANDALONE_SHARE;
        w
    }
}

impl Want {
    pub fn from_store(store: &ConfigStore) -> Self {
        let v = &store.settings().video;
        Want {
            quality: store.machine().video.quality,
            kind: v.visualizer,
            config: Config {
                dirs: presets::preset_dirs(store.dir()),
                mode: v.visualizer_presets,
                shuffle: v.visualizer_shuffle,
                preset_seconds: v.visualizer_preset_seconds,
                target: v.target_fps,
                resolution: v.visualizer_resolution,
                heavy: v.visualizer_heavy,
                display_hz: None,
                max_height: 1080,
                data_dir: store.dir().to_path_buf(),
                lock: None,
                picks: None,
                cue: None,
                budget_share: quality::BUDGET_SHARE,
            },
            cued: false,
        }
    }

    /// Less of it, where the machine can't hold the frame rate.
    pub fn at(mut self, detail: Detail) -> Self {
        if detail == Detail::Still {
            self.quality = Quality::Low;
        }
        self.config.budget_share *= detail.budget();
        self
    }

    /// Shows `picks` (whatever the rotation settings are), changing when
    /// [`Visualizer::next_of`] says so. Without any of them installed the
    /// usual presets show.
    pub fn picked(mut self, picks: Arc<presets::Picks>) -> Self {
        self.config.picks = Some(picks);
        self
    }

    /// For a song that asks for presets: the one it wants now, if any.
    pub fn cue(mut self, preset: Option<&str>) -> Self {
        self.cued = true;
        self.config.cue = preset.map(str::to_string);
        self
    }

    /// projectM is asked for (High tier, "projectm").
    pub fn projectm(&self) -> bool {
        self.quality == Quality::High && self.kind == VisualizerKind::Projectm
    }
}

/// A running projectM thread and its hidden OpenGL window.
struct Live {
    shared: Arc<Shared>,
    tx: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
    context: sv::SDL_GLContext,
    config: Config,
    /// The largest size its hidden window can render.
    largest: quality::Res,
    /// Its frames.
    stream: FrameStream,
    tap: PcmTap,
    // Dropped after the context (fields drop after `Drop::drop`).
    _window: sdl3::video::Window,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.shared
            .stop
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
        // SAFETY: the worker released the context before exiting.
        unsafe { sv::SDL_GL_DestroyContext(self.context) };
    }
}

enum State {
    /// Not started (or waiting to look for the library / presets again).
    Idle {
        retry_at: f64,
    },
    /// Given up for this run.
    Off,
    Live(Box<Live>),
}

/// The visualizer (one per game, in [`crate::app::Ctx`]).
pub struct Visualizer {
    video: Option<sdl3::VideoSubsystem>,
    /// The game window's display refresh rate and height in pixels (for
    /// the target frame rate and the largest useful render size).
    display: (Option<f32>, u32),
    /// A preset to hold (see [`Visualizer::lock_preset`]).
    lock: Option<String>,
    state: State,
    texture: Option<(TextureId, [u32; 2])>,
    last_frame: f64,
    /// The frames' colours, and how much of them shows (0..1).
    tint: tint::Tint,
    tint_mix: f32,
    tint_at: f64,
    wanted: bool,
    /// The last [`Want`] was for a song that asks for presets.
    cued: bool,
    logged: Vec<&'static str>,
}

impl Visualizer {
    /// `video` is None where no window exists (tests): only the stand-in.
    pub fn new(video: Option<sdl3::VideoSubsystem>) -> Self {
        Visualizer {
            video,
            display: (None, 1080),
            lock: None,
            state: State::Idle { retry_at: 0.0 },
            texture: None,
            last_frame: f64::NEG_INFINITY,
            tint: tint::Tint::default(),
            tint_mix: 0.0,
            tint_at: 0.0,
            wanted: false,
            cued: false,
            logged: Vec::new(),
        }
    }

    fn log_once(&mut self, key: &'static str, msg: impl FnOnce() -> String) {
        if !self.logged.contains(&key) {
            self.logged.push(key);
            log::info!("visualizer: {}", msg());
        }
    }

    /// The game window's display refresh rate (None: unknown) and height
    /// in pixels.
    pub fn set_display(&mut self, refresh_hz: Option<f32>, height: u32) {
        self.display = (refresh_hz, height);
    }

    /// The GPU projectM runs on (its OpenGL renderer string), once started.
    pub fn gpu(&self) -> Option<String> {
        let State::Live(live) = &self.state else {
            return None;
        };
        let g = live.shared.gpu.lock().ok()?.clone();
        (!g.is_empty()).then_some(g)
    }

    /// Shows only `rel` (a path below the preset folder, as
    /// [`presets::scan`] lists it), or rotates again with None.
    pub fn lock_preset(&mut self, rel: Option<String>) {
        self.lock = rel;
    }

    /// Moves on to the next preset now (a combo milestone); nothing when
    /// projectM isn't running.
    pub fn next_preset(&self) {
        if let State::Live(live) = &self.state {
            let _ = live.tx.send(Msg::Next);
        }
    }

    /// Moves on to the next of the picks ([`Want::picked`]) with this much
    /// going on.
    pub fn next_of(&self, energy: presets::Energy) {
        if let State::Live(live) = &self.state {
            let _ = live.tx.send(Msg::NextOf(energy));
        }
    }

    /// The preset showing now, if projectM runs.
    pub fn current_preset(&self) -> Option<String> {
        let State::Live(live) = &self.state else {
            return None;
        };
        let c = live.shared.current.lock().ok()?.clone();
        (!c.is_empty()).then_some(c)
    }

    /// The largest render size the game window has the pixels for.
    pub fn largest_res(&self) -> quality::Res {
        quality::Res::largest_for(self.display.1)
    }

    /// Stops projectM and frees its GPU memory until [`Visualizer::resume`]
    /// (the benchmark runs in another process and needs the GPU to itself).
    pub fn suspend(&mut self, renderer: &mut Renderer) {
        self.state = State::Idle {
            retry_at: f64::INFINITY,
        };
        if let Some((t, _)) = self.texture.take() {
            renderer.free_texture(t);
        }
    }

    /// Starts projectM again after [`Visualizer::suspend`] (it reloads the
    /// measured costs).
    pub fn resume(&mut self) {
        if matches!(self.state, State::Idle { .. }) {
            self.state = State::Idle { retry_at: 0.0 };
        }
    }

    /// Call every frame a screen shows the visualizer: starts projectM when
    /// it can and uploads its newest frame.
    pub fn update(&mut self, want: &Want, renderer: &mut Renderer, audio: &PcmTap, now: f64) {
        self.wanted = true;
        self.follow_tint(now);
        let mut want = want.clone();
        want.config.display_hz = self.display.0;
        want.config.max_height = self.display.1;
        want.config.lock.clone_from(&self.lock);
        let want = &want;
        if !want.projectm() {
            self.set_active(false);
            return;
        }
        // The window grew past what the hidden one can render (it went full
        // screen after the start, or a bigger size was picked): start again.
        if matches!(&self.state, State::Live(l) if want.config.window_res() < l.largest) {
            self.state = State::Idle { retry_at: now };
        }
        // Such a song can start it where nothing else could: don't wait.
        if want.cued && !self.cued {
            if let State::Idle { retry_at } = &mut self.state {
                if retry_at.is_finite() {
                    *retry_at = retry_at.min(now);
                }
            }
        }
        self.cued = want.cued;
        match &self.state {
            State::Off => return,
            State::Idle { retry_at } => {
                if now < *retry_at {
                    return;
                }
                self.state = match self.start(want, renderer, audio) {
                    Ok(live) => State::Live(Box::new(live)),
                    Err(Some(why)) => {
                        log::warn!(
                            "visualizer: projectM unavailable, using the built-in one: {why}"
                        );
                        State::Off
                    }
                    Err(None) => State::Idle {
                        retry_at: now + RETRY_S,
                    },
                };
            }
            State::Live(_) => {}
        }
        let State::Live(live) = &mut self.state else {
            return;
        };
        match live.shared.status() {
            Status::Failed | Status::Stopped => {
                let why = live
                    .shared
                    .error
                    .lock()
                    .map(|e| e.clone())
                    .unwrap_or_default();
                log::warn!("visualizer: projectM stopped, using the built-in one: {why}");
                self.state = State::Off;
                if let Some((t, _)) = self.texture.take() {
                    renderer.free_texture(t);
                }
                return;
            }
            Status::NoPresets => {
                let dirs = live.config.dirs.clone();
                self.log_once("no-presets", || {
                    format!(
                        "no usable MilkDrop presets; put .milk files in {}",
                        dirs.iter()
                            .map(|d| d.display().to_string())
                            .collect::<Vec<_>>()
                            .join(" or ")
                    )
                });
                // The stand-in again, without a moment of the last frame.
                self.last_frame = f64::NEG_INFINITY;
            }
            Status::Starting | Status::Running => {}
        }
        let State::Live(live) = &mut self.state else {
            return;
        };
        live.shared
            .active
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(t) = &live.thread {
            t.thread().unpark();
        }
        if live.config != want.config {
            live.config = want.config.clone();
            let _ = live.tx.send(Msg::Config(want.config.clone()));
        }
        if !audio.same_engine(&live.tap) {
            let tap = audio.clone();
            live.tap = tap.clone();
            let _ = live.tx.send(Msg::Audio(tap));
        }
        if live.shared.status() != Status::Running {
            return;
        }
        let mut id = self.texture.map(|(t, _)| t);
        let Some(size) = renderer.update_from_stream(&live.stream, &mut id) else {
            return;
        };
        self.texture = id.map(|t| (t, size));
        self.last_frame = now;
    }

    fn follow_tint(&mut self, now: f64) {
        let step = ((now - self.tint_at) / TINT_FADE_S).clamp(0.0, 0.25) as f32;
        self.tint_at = now;
        let shows = self.texture(now).is_some();
        self.tint_mix = (self.tint_mix + if shows { step } else { -step }).clamp(0.0, 1.0);
        if let State::Live(live) = &self.state {
            if let Ok(t) = live.shared.tint.lock() {
                self.tint = *t;
            }
        }
    }

    /// The theme's `[left, middle, right]` colours turned to the
    /// visualizer's (see [`tint`]); unchanged with the stand-in. `logo`: what
    /// the screen recolours the visualizer with, if anything.
    pub fn tinted(&self, theme: [Color; 3], logo: Option<&LogoTint>) -> [Color; 3] {
        match logo {
            Some(l) => self.tint.recolored(l).over(theme, self.tint_mix),
            None => self.tint.over(theme, self.tint_mix),
        }
    }

    /// Call once per frame after the screen's update: pauses projectM when
    /// no screen asked for it this frame.
    pub fn after_frame(&mut self) {
        if !std::mem::take(&mut self.wanted) {
            self.set_active(false);
        }
    }

    fn set_active(&mut self, on: bool) {
        if let State::Live(live) = &self.state {
            live.shared
                .active
                .store(on, std::sync::atomic::Ordering::Release);
        }
    }

    /// The newest projectM frame (bottom row first: draw it with
    /// [`draw_frame`]), or None for the stand-in.
    pub fn texture(&self, now: f64) -> Option<(TextureId, [u32; 2])> {
        if !matches!(self.state, State::Live(_)) || now - self.last_frame > FRESH_S {
            return None;
        }
        self.texture
    }

    /// Opens the hidden OpenGL window and starts the projectM thread.
    /// `Err(None)`: not installed yet (look again later);
    /// `Err(Some(why))`: won't work this run.
    fn start(
        &mut self,
        want: &Want,
        renderer: &Renderer,
        audio: &PcmTap,
    ) -> Result<Live, Option<String>> {
        let backend = renderer.adapter_info().backend;
        if backend == stepcraft_render::wgpu::Backend::Gl {
            return Err(Some(
                "the renderer itself runs on OpenGL; projectM needs DX12, Vulkan or Metal beside it"
                    .into(),
            ));
        }
        let Some(lib) = projectm::find_library() else {
            self.log_once("no-lib", || {
                format!(
                    "projectM is not installed ({}); using the built-in visualizer",
                    projectm::search_description()
                )
            });
            return Err(None);
        };
        if !want.cued && !want.config.dirs.iter().any(|d| d.is_dir()) {
            let dirs = want.config.dirs.clone();
            self.log_once("no-preset-dir", || {
                format!(
                    "no preset folder; put MilkDrop .milk presets in {}",
                    dirs.iter()
                        .map(|d| d.display().to_string())
                        .collect::<Vec<_>>()
                        .join(" or ")
                )
            });
            return Err(None);
        }
        let Some(video) = &self.video else {
            return Err(Some("no video subsystem".into()));
        };
        // Big enough for the largest render size; projectM draws into the
        // bottom-left corner at the size the quality plan picks.
        let largest = want.config.window_res();
        let size = largest.size();
        // SAFETY: plain SDL calls on the main thread. The attributes are
        // reset once the context exists, so nothing else is affected.
        let window = unsafe {
            use sv::SDL_GLAttr as A;
            sv::SDL_GL_ResetAttributes();
            sv::SDL_GL_SetAttribute(A::CONTEXT_MAJOR_VERSION, 3);
            sv::SDL_GL_SetAttribute(A::CONTEXT_MINOR_VERSION, 3);
            sv::SDL_GL_SetAttribute(A::CONTEXT_PROFILE_MASK, sv::SDL_GL_CONTEXT_PROFILE_CORE.0);
            sv::SDL_GL_SetAttribute(A::DOUBLEBUFFER, 1);
            sv::SDL_GL_SetAttribute(A::ALPHA_SIZE, 8);
            let w = video
                .window("StepStream visualizer", size[0], size[1])
                .opengl()
                .hidden()
                .build();
            if w.is_err() {
                sv::SDL_GL_ResetAttributes();
            }
            w.map_err(|e| Some(format!("hidden OpenGL window: {e}")))?
        };
        // SAFETY: valid window; on success the context is current here and
        // is released right away for the worker thread.
        let context = unsafe {
            let c = sv::SDL_GL_CreateContext(window.raw());
            sv::SDL_GL_ResetAttributes();
            c
        };
        if context.is_null() {
            return Err(Some(format!(
                "OpenGL 3.3 core context: {}",
                sdl3::get_error()
            )));
        }
        // SAFETY: as above.
        unsafe { sv::SDL_GL_MakeCurrent(window.raw(), std::ptr::null_mut()) };

        let shared = Arc::new(Shared::new());
        let (tx, rx) = std::sync::mpsc::channel();
        let target = GlTarget {
            window: window.raw(),
            context,
        };
        let tap = audio.clone();
        let stream = renderer.frame_stream();
        let out = stream.clone();
        let (s2, c2, t2) = (shared.clone(), want.config.clone(), tap.clone());
        let thread = std::thread::Builder::new()
            .name("projectM".into())
            .spawn(move || worker::run(lib, target, s2, out, rx, c2, t2));
        let thread = match thread {
            Ok(t) => t,
            Err(e) => {
                // SAFETY: nothing uses the context.
                unsafe { sv::SDL_GL_DestroyContext(context) };
                return Err(Some(format!("starting the thread: {e}")));
            }
        };
        Ok(Live {
            shared,
            tx,
            thread: Some(thread),
            context,
            config: want.config.clone(),
            largest,
            stream,
            tap,
            _window: window,
        })
    }
}

/// Draws a projectM frame covering the canvas (cropped to its aspect,
/// flipped: OpenGL rows run bottom-up).
pub fn draw_frame(frame: &mut Frame<'_>, tex: TextureId, size: [u32; 2], alpha: f32) {
    let canvas = frame.canvas_size();
    let mut s = Sprite::new(tex, [canvas[0] * 0.5, canvas[1] * 0.5], canvas);
    let uv = UvRect::cover(size, canvas);
    s.uv = UvRect {
        v0: uv.v1,
        v1: uv.v0,
        ..uv
    };
    s.color = Color::WHITE.with_alpha(alpha);
    frame.sprite(&s);
}

/// The tone map for a projectM frame at background brightness `b`
/// (MilkDrop presets run brighter and more saturated than song art).
pub fn projectm_tone(b: f32) -> ToneMap {
    ToneMap::for_brightness(PROJECTM_GAIN * b)
}

/// The tone map for the built-in line backdrop: as designed at the default
/// background brightness and above, darker below it.
pub fn stand_in_tone(b: f32) -> ToneMap {
    ToneMap::for_brightness((b / STAND_IN_NOMINAL).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_in_is_untouched_at_default_brightness() {
        assert!(stand_in_tone(0.5).is_identity());
        assert!(stand_in_tone(1.0).is_identity());
        assert!(!stand_in_tone(0.2).is_identity());
        assert!(projectm_tone(0.5).exposure < 1.0);
    }

    #[test]
    fn without_a_window_the_visualizer_is_the_stand_in() {
        let v = Visualizer::new(None);
        assert_eq!(v.texture(0.0), None);
        let theme = [Color::BLACK, Color::WHITE, Color::BLACK];
        assert_eq!(v.tinted(theme, None), theme);
    }

    #[test]
    fn want_follows_settings() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConfigStore::open(dir.path()).unwrap();
        let w = Want::from_store(&store);
        assert!(w.projectm(), "default: projectM on the High tier");
        assert_eq!(w.config.dirs[0], dir.path().join(presets::DIR_NAME));
        store
            .set("settings.video.visualizer", serde_json::json!("built_in"))
            .unwrap();
        assert!(!Want::from_store(&store).projectm());
        store
            .set("settings.video.visualizer", serde_json::json!("projectm"))
            .unwrap();
        store
            .set("settings.video.quality", serde_json::json!("low"))
            .unwrap();
        assert!(!Want::from_store(&store).projectm());
    }
}
