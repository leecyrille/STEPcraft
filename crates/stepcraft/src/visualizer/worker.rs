//! The projectM render thread.
//!
//! projectM draws with OpenGL; StepStream's renderer is wgpu (DX12 / Vulkan).
//! The bridge: a hidden SDL OpenGL 3.3 core window and context are created
//! on the main thread and handed to this thread, which renders projectM
//! into the window's back buffer at the quality plan's size, reads the pixels back
//! asynchronously (pixel buffer objects + fences, so neither thread waits
//! on the GPU) and writes each finished frame into a
//! [`stepcraft_render::FrameStream`]; the main thread only has the GPU copy
//! the newest one into a wgpu texture. Preset loads
//! (shader compiles) happen here too, so they never stall a song.

use std::ffi::{c_char, c_void, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use glow::HasContext;
use sdl3::sys::video as sv;
use stepcraft_audio::PcmTap;
use stepcraft_config::VisualizerPresets;
use stepcraft_render::FrameStream;

use super::presets::{self, Energy, Picks, Rotation};
use super::projectm::{self, Api};
use super::quality::{self, CostModel, Measured, Plan, Res, Treatment};
use super::tint::{Sampler, Tint};
/// projectM frames per second.
const FPS: u32 = 60;
/// Pixel buffers in flight.
const PBOS: usize = 3;
/// Seconds of nothing but black frames after which projectM is given up.
const BLACK_LIMIT: u32 = 15;
/// How often an empty preset folder is scanned again.
const RESCAN_EMPTY: Duration = Duration::from_secs(10);

/// Worker state, for the main thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Starting = 0,
    Running = 1,
    /// Running, but no preset could be found or loaded.
    NoPresets = 2,
    Failed = 3,
    Stopped = 4,
}

impl Status {
    fn from_u8(v: u8) -> Self {
        match v {
            0 => Status::Starting,
            1 => Status::Running,
            2 => Status::NoPresets,
            3 => Status::Failed,
            _ => Status::Stopped,
        }
    }
}

/// Settings the worker follows.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub dirs: Vec<PathBuf>,
    pub mode: VisualizerPresets,
    pub shuffle: bool,
    pub preset_seconds: u32,
    pub target: stepcraft_config::TargetFps,
    pub resolution: stepcraft_config::VisualizerResolution,
    pub heavy: stepcraft_config::HeavyPresets,
    /// The game display's refresh rate (for a "display" target).
    pub display_hz: Option<f32>,
    /// The game window's height in pixels.
    pub max_height: u32,
    /// The config folder (visualizer-costs.json).
    pub data_dir: PathBuf,
    /// Show only this preset (path below the preset folder), no rotation
    /// (the standalone visualizer's preset menu).
    pub lock: Option<String>,
    /// Show these instead, changing only when told to ([`Msg::NextOf`]).
    pub picks: Option<Arc<Picks>>,
    /// Show this one while it is set (a song's `#STEPSTREAMPRESETS`, see
    /// [`presets::named`]), then rotate on. Unknown names change nothing.
    pub cue: Option<String>,
    /// Share of the frame period projectM may use (see `quality`).
    pub budget_share: f32,
}

impl Config {
    fn target_fps(&self) -> f32 {
        self.target.fps(self.display_hz)
    }

    fn budget_ms(&self) -> f32 {
        1000.0 / self.target_fps().max(1.0) * self.budget_share
    }

    /// The size of the hidden window: the largest render size the game
    /// window has the pixels for, or a bigger one picked by hand.
    pub(super) fn window_res(&self) -> Res {
        let screen = Res::largest_for(self.max_height);
        Res::pinned(self.resolution).map_or(screen, |r| r.min(screen))
    }

    /// Changes that need a new quality plan.
    fn plan_inputs(
        &self,
    ) -> (
        u32,
        stepcraft_config::VisualizerResolution,
        stepcraft_config::HeavyPresets,
        u32,
    ) {
        (
            (self.budget_ms() * 100.0).round() as u32,
            self.resolution,
            self.heavy,
            self.max_height,
        )
    }
}

/// Reference preset costs shipped with the game
/// (`assets/visualizer/preset-costs.csv`).
pub(super) fn reference_costs() -> std::collections::HashMap<String, f32> {
    crate::assets::asset_dirs()
        .into_iter()
        .map(|d| d.join("visualizer").join("preset-costs.csv"))
        .find(|p| p.is_file())
        .map(|p| quality::read_reference(&p))
        .unwrap_or_default()
}

/// Timer queries in flight (GPU time per projectM frame, read a few frames
/// later so the thread never waits on the GPU).
struct GpuTimer {
    queries: Vec<(glow::Query, Option<usize>)>,
    head: usize,
}

impl GpuTimer {
    fn new(gl: &glow::Context) -> Option<Self> {
        let mut queries = Vec::new();
        for _ in 0..4 {
            // SAFETY: plain GL call on the current context.
            queries.push((unsafe { gl.create_query() }.ok()?, None));
        }
        Some(GpuTimer { queries, head: 0 })
    }

    /// Times the GL work until [`GpuTimer::end`] for preset `preset`, if a
    /// query is free.
    fn begin(&mut self, gl: &glow::Context, preset: usize) -> bool {
        let (q, busy) = &mut self.queries[self.head];
        if busy.is_some() {
            return false;
        }
        // SAFETY: plain GL calls on the current context.
        unsafe { gl.begin_query(glow::TIME_ELAPSED, *q) };
        *busy = Some(preset);
        true
    }

    fn end(&mut self, gl: &glow::Context) {
        // SAFETY: as above.
        unsafe { gl.end_query(glow::TIME_ELAPSED) };
        self.head = (self.head + 1) % self.queries.len();
    }

    /// Finished measurements: (preset, ms).
    fn collect(&mut self, gl: &glow::Context, out: &mut Vec<(usize, f32)>) {
        for (q, busy) in &mut self.queries {
            let Some(preset) = *busy else { continue };
            // SAFETY: plain GL queries; the result is read only once ready.
            unsafe {
                if gl.get_query_parameter_u32(*q, glow::QUERY_RESULT_AVAILABLE) != 0 {
                    let ns = gl.get_query_parameter_u32(*q, glow::QUERY_RESULT);
                    out.push((preset, ns as f32 / 1.0e6));
                    *busy = None;
                }
            }
        }
    }

    fn free(&mut self, gl: &glow::Context) {
        for (q, _) in self.queries.drain(..) {
            // SAFETY: plain GL call.
            unsafe { gl.delete_query(q) };
        }
    }
}

/// The current preset's live GPU cost.
#[derive(Default)]
struct Sampling {
    preset: Option<usize>,
    res: Option<Res>,
    sum: f32,
    n: u32,
}

/// Frames measured before a preset's live cost counts.
const MIN_SAMPLES: u32 = 30;
/// A preset this far over budget while showing is replanned at once.
const OVERRUN: f32 = 1.5;
/// Seconds one preset takes to blend into the next, and into or out of the
/// one a song asks for on a beat.
const BLEND_S: f64 = 2.5;
const CUE_BLEND_S: f64 = 1.0;
/// How often live costs are saved.
const SAVE_EVERY: Duration = Duration::from_secs(30);

pub enum Msg {
    Config(Config),
    Audio(PcmTap),
    /// Switch to the next preset now (a combo milestone).
    Next,
    /// The same, to a preset picked for this much going on.
    NextOf(Energy),
}

/// Shared between the threads.
pub struct Shared {
    pub status: AtomicU8,
    /// Why it failed (for the log).
    pub error: Mutex<String>,
    /// Render frames (else sleep).
    pub active: AtomicBool,
    pub stop: AtomicBool,
    /// The OpenGL renderer string (the GPU), once known.
    pub gpu: Mutex<String>,
    /// The preset showing (path below the preset folder).
    pub current: Mutex<String>,
    /// The colours of the frames showing.
    pub tint: Mutex<Tint>,
}

impl Shared {
    pub fn new() -> Self {
        Shared {
            status: AtomicU8::new(Status::Starting as u8),
            error: Mutex::new(String::new()),
            active: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            gpu: Mutex::new(String::new()),
            current: Mutex::new(String::new()),
            tint: Mutex::new(Tint::default()),
        }
    }

    pub fn status(&self) -> Status {
        Status::from_u8(self.status.load(Ordering::Acquire))
    }

    fn set_status(&self, s: Status) {
        self.status.store(s as u8, Ordering::Release);
    }

    fn fail(&self, why: String) {
        if let Ok(mut e) = self.error.lock() {
            *e = why;
        }
        self.set_status(Status::Failed);
    }
}

/// The hidden GL window's handles, moved to the worker.
pub struct GlTarget {
    pub window: *mut sv::SDL_Window,
    pub context: sv::SDL_GLContext,
}

// SAFETY: the window and context are only used by the worker thread
// (made current there) until it has finished; the main thread destroys
// them after joining it.
unsafe impl Send for GlTarget {}

/// Collects preset load failures reported by projectM's callback.
#[derive(Default)]
struct Failures {
    failed: Mutex<Vec<String>>,
}

unsafe extern "C" fn on_preset_failed(file: *const c_char, msg: *const c_char, user: *mut c_void) {
    if user.is_null() {
        return;
    }
    // SAFETY: `user` points at the worker's `Failures`, which outlives the
    // projectM instance; projectM passes NUL-terminated strings.
    let f = unsafe { &*(user as *const Failures) };
    let text = |p: *const c_char| {
        if p.is_null() {
            String::new()
        } else {
            // SAFETY: see above.
            unsafe { std::ffi::CStr::from_ptr(p) }
                .to_string_lossy()
                .into_owned()
        }
    };
    let line = format!("{}: {}", text(file), text(msg));
    if let Ok(mut v) = f.failed.lock() {
        v.push(line);
    }
}

/// Body of the render thread. Never panics out: failures end in
/// [`Status::Failed`] and the main thread falls back to the stand-in.
pub fn run(
    lib: PathBuf,
    target: GlTarget,
    shared: Arc<Shared>,
    out: FrameStream,
    rx: Receiver<Msg>,
    config: Config,
    tap: PcmTap,
) {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_inner(&lib, &target, &shared, &out, &rx, config, tap)
    }));
    match res {
        Ok(Ok(())) => shared.set_status(Status::Stopped),
        Ok(Err(e)) => shared.fail(e),
        Err(_) => shared.fail("the visualizer thread panicked".into()),
    }
    // SAFETY: release the context on this thread so the main thread can
    // destroy it.
    unsafe {
        sv::SDL_GL_MakeCurrent(target.window, std::ptr::null_mut());
    }
}

fn sdl_error() -> String {
    sdl3::get_error().to_string()
}

fn run_inner(
    lib: &std::path::Path,
    target: &GlTarget,
    shared: &Shared,
    out: &FrameStream,
    rx: &Receiver<Msg>,
    mut config: Config,
    mut tap: PcmTap,
) -> Result<(), String> {
    let api = Api::load(lib)?;
    log::info!(
        "visualizer: projectM {} from {}",
        api.version(),
        lib.display()
    );

    // SAFETY: the main thread released the context for this thread.
    if !unsafe { sv::SDL_GL_MakeCurrent(target.window, target.context) } {
        return Err(format!(
            "making the OpenGL context current: {}",
            sdl_error()
        ));
    }
    // SAFETY: the context is current on this thread.
    let gl = unsafe {
        glow::Context::from_loader_function(|name| {
            let Ok(c) = CString::new(name) else {
                return std::ptr::null();
            };
            sv::SDL_GL_GetProcAddress(c.as_ptr()).map_or(std::ptr::null(), |f| f as *const c_void)
        })
    };
    // SAFETY: plain GL queries on the current context.
    let (gl_version, renderer) = unsafe {
        (
            gl.get_parameter_string(glow::VERSION),
            gl.get_parameter_string(glow::RENDERER),
        )
    };
    log::info!("visualizer: OpenGL {gl_version} on {renderer}");
    if let Ok(mut g) = shared.gpu.lock() {
        g.clone_from(&renderer);
    }
    let v = gl.version();
    if (v.major, v.minor) < (3, 3) || v.is_embedded {
        return Err(format!("projectM needs OpenGL 3.3 core; got {gl_version}"));
    }
    let _glew = projectm::init_glew()?;

    // The largest size the hidden window's drawable allows (render sizes
    // above it are capped).
    let (mut pw, mut ph) = (0, 0);
    // SAFETY: valid window.
    unsafe { sdl3::sys::video::SDL_GetWindowSizeInPixels(target.window, &mut pw, &mut ph) };
    let drawable = [pw.max(16) as u32, ph.max(16) as u32];
    let fit = |res: Res| {
        let [w, h] = res.size();
        [w.min(drawable[0]), h.min(drawable[1])]
    };
    let mut size = fit(Res::P540);

    let pm = projectm::Instance::new(&api, size, FPS as i32)
        .ok_or_else(|| "projectm_create failed".to_string())?;

    // Quality: costs measured here before, the shipped reference table and
    // this machine's factors (see `quality` for the rules).
    let costs_path = config.data_dir.join("visualizer-costs.json");
    let mut measured = Measured::load(&costs_path, &renderer);
    let mut model = CostModel {
        reference: reference_costs(),
        ..CostModel::default()
    };
    let mut plan: Option<Plan> = None;
    let mut plan_inputs = None;
    let mut timer = GpuTimer::new(&gl);
    let mut samples: Vec<(usize, f32)> = Vec::new();
    let mut sampling = Sampling::default();
    let mut last_save = Instant::now();
    let mut dirty = false;
    let mut frame_no: u64 = 0;
    let failures = Box::new(Failures::default());
    pm.set_failed_callback(
        on_preset_failed,
        &*failures as *const Failures as *mut c_void,
    );

    let mut readback = Readback::new(&gl, size)?;
    let mut installed: Vec<presets::Preset> = Vec::new();
    let mut list: Vec<presets::Preset> = Vec::new();
    let shipped = presets::shipped();
    // The song's preset looked up last, and where it is in `list` (behind
    // the ones that rotate, if it isn't one of them).
    let mut cue: Option<(String, Option<usize>)> = None;
    let mut cue_showing = false;
    // Each preset's energy, when `list` is a screen's picks.
    let mut energies: Vec<Energy> = Vec::new();
    let mut energy = Energy::Calm;
    // The list has to be made again, from the same files.
    let mut relist = false;
    // A preset has been loaded, so the next one can blend in.
    let mut showing = false;
    let mut rotation = Rotation::new(0, true, 1);
    let mut current: Option<usize> = None;
    let mut next_switch = Instant::now();
    let mut skip_now = false;
    let mut rescan = true;
    // When the last scan found nothing: look again now and then.
    let mut empty_since: Option<Instant> = None;
    let mut pcm = Vec::with_capacity(stepcraft_audio::PCM_RING);
    let frame_time = Duration::from_secs_f64(1.0 / f64::from(FPS));
    let mut was_active = false;
    // Seconds rendered without one lit pixel (a driver that won't draw
    // into a hidden window gives only black).
    let mut lit = false;
    let mut black_frames = 0u32;
    let mut sampler = Sampler::default();
    let mut sampled = Instant::now();

    while !shared.stop.load(Ordering::Acquire) {
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Config(c) => {
                    // A new list, or a new quality plan (presets skipped
                    // under the old one may be back).
                    if c.dirs != config.dirs
                        || c.mode != config.mode
                        || c.shuffle != config.shuffle
                        || c.plan_inputs() != config.plan_inputs()
                    {
                        rescan = true;
                    } else if c.preset_seconds != config.preset_seconds {
                        next_switch = Instant::now()
                            + Duration::from_secs(u64::from(c.preset_seconds.max(1)));
                    }
                    if c.picks != config.picks {
                        relist = true;
                        energy = Energy::Calm;
                    }
                    config = c;
                }
                Msg::Audio(t) => tap = t,
                Msg::Next => skip_now = true,
                Msg::NextOf(e) => {
                    energy = e;
                    skip_now = true;
                }
            }
        }
        let active = shared.active.load(Ordering::Acquire);
        if !active {
            was_active = false;
            pcm.clear();
            tap.read(&mut pcm); // drop what played meanwhile
            std::thread::park_timeout(Duration::from_millis(100));
            continue;
        }
        let started = Instant::now();
        if !cue_showing && empty_since.is_some_and(|t| started.duration_since(t) >= RESCAN_EMPTY) {
            rescan = true;
        }
        if rescan {
            rescan = false;
            relist = true;
            installed = presets::installed(&config.dirs);
            pm.set_texture_paths(&presets::texture_dirs(&config.dirs));
        }
        if relist {
            relist = false;
            (list, energies) = presets::line_up(
                &installed,
                &config.dirs,
                config.mode,
                config.picks.as_deref(),
            );
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(7, |d| d.as_nanos() as u64)
                ^ (u64::from(std::process::id()) << 20);
            let shuffle = match config.picks.as_deref() {
                Some(p) if !energies.is_empty() => p.shuffle,
                _ => config.shuffle,
            };
            rotation = Rotation::new(list.len(), shuffle, seed);
            current = None;
            cue = None;
            plan_inputs = None; // plan again for the new list
            log::info!(
                "visualizer: {} presets ({}) in {}",
                list.len(),
                if energies.is_empty() {
                    format!("{:?}", config.mode)
                } else {
                    "picked for this screen".into()
                },
                config
                    .dirs
                    .iter()
                    .map(|d| d.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if list.is_empty() {
                shared.set_status(Status::NoPresets);
                empty_since = Some(started);
            } else {
                empty_since = None;
            }
        }
        // The preset the song asks for now.
        let asked = config.cue.as_ref().filter(|_| config.lock.is_none());
        if cue.as_ref().map(|(name, _)| name) != asked {
            cue = asked.map(|name| {
                let at = presets::named(name, &installed, &shipped).map(|p| {
                    list.iter()
                        .position(|q| q.path == p.path)
                        .unwrap_or_else(|| {
                            list.push(p.clone());
                            plan_inputs = None; // it needs a place in the plan
                            list.len() - 1
                        })
                });
                if at.is_none() {
                    log::info!("visualizer: the song's preset {name:?} isn't installed");
                }
                (name.clone(), at)
            });
        }
        if list.is_empty() {
            // Nothing to show: don't render projectM's idle screen.
            std::thread::park_timeout(Duration::from_millis(250));
            continue;
        }

        // The quality plan: render size and heavy presets (again when the
        // settings, the list or the measured costs change).
        if plan_inputs != Some(config.plan_inputs()) {
            plan_inputs = Some(config.plan_inputs());
            model.live = measured.live();
            model.factor = measured.factor.clone();
            model.transfer = measured.transfer.clone();
            for res in Res::ALL {
                if !model.factor.contains_key(&res) {
                    if let Some(f) = quality::live_factor(&measured, &model.reference, res) {
                        model.factor.insert(res, f);
                    }
                }
            }
            let rels: Vec<&str> = list.iter().map(|p| p.rel.as_str()).collect();
            let p = quality::plan(
                &rels,
                &model,
                config.budget_ms(),
                config.resolution,
                config.heavy,
                config.max_height.min(drawable[1]),
            );
            log::info!(
                "visualizer: {} at {:.0} fps target: budget {:.1} ms per frame, {:.0}% of {} presets heavy; {} full, {} lite, {} skipped",
                p.res.label(),
                config.target_fps(),
                p.budget_ms,
                p.heavy_share * 100.0,
                list.len(),
                p.count(Treatment::Full),
                p.count(Treatment::Lite),
                p.count(Treatment::Skip)
            );
            for (i, t) in p.treatment.iter().enumerate() {
                if *t == Treatment::Skip {
                    rotation.mark_bad(i);
                }
            }
            if current.is_some_and(|i| p.treatment.get(i) == Some(&Treatment::Skip)) {
                next_switch = started;
            }
            plan = Some(p);
        }
        let treatment_of = |plan: &Option<Plan>, i: usize| {
            plan.as_ref()
                .and_then(|p| p.treatment.get(i).copied())
                .unwrap_or(Treatment::Full)
        };
        let plan_res = plan.as_ref().map_or(Res::P540, |p| p.res);

        // Presets: switch on time; skip ones projectM rejects.
        let failed: Vec<String> = failures
            .failed
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default();
        if !failed.is_empty() {
            for f in &failed {
                log::warn!("visualizer: preset failed: {f}");
            }
            if let Some(i) = current.take() {
                rotation.mark_bad(i);
                if let Some((_, at)) = cue.as_mut().filter(|(_, at)| *at == Some(i)) {
                    *at = None;
                }
            }
            next_switch = started;
        }
        // A locked preset (the standalone visualizer's menu) stays up, and so
        // does the song's.
        let cued = cue.as_ref().and_then(|(_, at)| *at);
        let held = match config.lock.as_deref() {
            Some(want) => list.iter().position(|p| p.rel == want),
            None => cued,
        };
        if cued.is_some() != cue_showing {
            pm.set_blend(CUE_BLEND_S);
        }
        if let Some(i) = held.filter(|_| held != current) {
            sampling = Sampling::default();
            pm.load_preset(&list[i].path, showing && was_active);
            current = Some(i);
            showing = true;
            if let Ok(mut c) = shared.current.lock() {
                c.clone_from(&list[i].rel);
            }
            shared.set_status(Status::Running);
        }
        let holds = config.lock.is_some() || cued.is_some();
        if holds {
            next_switch = started + Duration::from_secs(3600);
        } else if cue_showing {
            next_switch = started;
        }
        let cue_over = cue_showing && cued.is_none();
        cue_showing = cued.is_some();
        // Neither ever skips.
        let skip = std::mem::take(&mut skip_now) && !holds;
        if !list.is_empty() && (current.is_none() || started >= next_switch || skip) {
            let next = if energies.is_empty() {
                rotation.next_preset()
            } else {
                rotation.next_where(|i| energies.get(i) == Some(&energy))
            };
            match next {
                Some(i) => {
                    log::debug!("visualizer: preset {}", list[i].rel);
                    // What the last one cost here, for next time.
                    if let (Some(p), Some(res)) = (sampling.preset.take(), sampling.res) {
                        if sampling.n >= MIN_SAMPLES {
                            measured.record(&list[p].rel, res, sampling.sum / sampling.n as f32);
                            dirty = true;
                        }
                    }
                    sampling = Sampling::default();
                    pm.load_preset(&list[i].path, showing && was_active);
                    current = Some(i);
                    showing = true;
                    if let Ok(mut c) = shared.current.lock() {
                        c.clone_from(&list[i].rel);
                    }
                    // Picks wait for the screen to ask for the next one.
                    let stays = if energies.is_empty() {
                        u64::from(config.preset_seconds.max(1))
                    } else {
                        24 * 3600
                    };
                    next_switch = started + Duration::from_secs(stays);
                    shared.set_status(Status::Running);
                }
                None => {
                    // Without presets of the player's own there may only
                    // have been the song's.
                    if !cue_over {
                        log::warn!("visualizer: none of the presets could be loaded");
                    }
                    shared.set_status(Status::NoPresets);
                    list.clear();
                    current = None;
                    cue = None;
                    continue;
                }
            }
        }
        if cue_over {
            pm.set_blend(BLEND_S);
        }
        was_active = true;

        pcm.clear();
        tap.read(&mut pcm);
        pm.add_pcm(&pcm);
        frame_no += 1;
        let treatment = match current.map_or(Treatment::Full, |i| treatment_of(&plan, i)) {
            // Too heavy to rotate, but the song asks for it.
            Treatment::Skip if cue_showing => Treatment::Lite,
            t => t,
        };
        let res = if treatment == Treatment::Lite {
            plan_res.smaller()
        } else {
            plan_res
        };
        let want_size = fit(res);
        if want_size != size {
            size = want_size;
            pm.set_size(size);
            readback.free(&gl);
            readback = Readback::new(&gl, size)?;
        }
        // Lite presets draw every other frame (30 fps).
        if treatment == Treatment::Lite && frame_no % 2 == 1 {
            let spent = started.elapsed();
            if spent < frame_time {
                std::thread::sleep(frame_time - spent);
            }
            continue;
        }
        let timed = match (timer.as_mut(), current) {
            (Some(t), Some(i)) => t.begin(&gl, i),
            _ => false,
        };
        pm.render();
        if timed {
            if let Some(t) = timer.as_mut() {
                t.end(&gl);
            }
        }
        // Live cost of the preset on screen; one far over budget is
        // replanned at once (lite, or skipped) unless heavy presets are kept.
        if let Some(t) = timer.as_mut() {
            samples.clear();
            t.collect(&gl, &mut samples);
            for &(p, ms) in &samples {
                if Some(p) == current {
                    if sampling.preset != Some(p) || sampling.res != Some(res) {
                        sampling = Sampling {
                            preset: Some(p),
                            res: Some(res),
                            ..Sampling::default()
                        };
                    }
                    sampling.sum += ms;
                    sampling.n += 1;
                }
            }
            if let (Some(p), Some(plan)) = (sampling.preset, plan.as_mut()) {
                let avg = sampling.sum / sampling.n.max(1) as f32;
                let t = plan.treatment.get(p).copied().unwrap_or(Treatment::Full);
                if sampling.n >= MIN_SAMPLES
                    && avg > plan.budget_ms * OVERRUN
                    && config.heavy != stepcraft_config::HeavyPresets::Keep
                    && t != Treatment::Skip
                {
                    let next = if t == Treatment::Full
                        && config.heavy == stepcraft_config::HeavyPresets::Auto
                    {
                        Treatment::Lite
                    } else {
                        Treatment::Skip
                    };
                    log::info!(
                        "visualizer: {} takes {avg:.1} ms per frame at {} (budget {:.1}): {}",
                        list[p].rel,
                        res.label(),
                        plan.budget_ms,
                        if next == Treatment::Lite {
                            "lightened"
                        } else {
                            "skipped"
                        }
                    );
                    measured.record(&list[p].rel, res, avg);
                    dirty = true;
                    if let Some(x) = plan.treatment.get_mut(p) {
                        *x = next;
                    }
                    sampling = Sampling::default();
                    if next == Treatment::Skip {
                        rotation.mark_bad(p);
                        next_switch = started;
                    }
                }
            }
        }
        if dirty && last_save.elapsed() >= SAVE_EVERY {
            measured.save_live(&costs_path);
            dirty = false;
            last_save = Instant::now();
        }
        readback.capture(&gl);
        let mut shown = lit;
        let got = readback.collect(&gl, |px| {
            shown = shown || px.chunks_exact(4).step_by(97).any(|p| p[..3] != [0, 0, 0]);
            // Publish once something shows (black until then is the
            // stand-in's job).
            if shown {
                out.push(size, px);
                // After a pause, carry on as if there was none.
                let dt = sampled.elapsed().as_secs_f32().min(0.1);
                sampled = Instant::now();
                let tint = sampler.frame(size, px, dt);
                if let Ok(mut t) = shared.tint.lock() {
                    *t = tint;
                }
            }
        });
        if got && !lit {
            lit = shown;
            black_frames += 1;
            if !lit && black_frames > BLACK_LIMIT * FPS {
                return Err(format!(
                    "projectM drew only black for {BLACK_LIMIT} s (the OpenGL driver may not \
                     render into hidden windows)"
                ));
            }
        }

        let spent = started.elapsed();
        if spent < frame_time {
            std::thread::sleep(frame_time - spent);
        }
    }
    readback.free(&gl);
    if let Some(t) = timer.as_mut() {
        t.free(&gl);
    }
    if dirty {
        measured.save_live(&costs_path);
    }
    drop(pm);
    drop(failures);
    Ok(())
}

/// Asynchronous glReadPixels through a ring of pixel buffer objects.
struct Readback {
    size: [u32; 2],
    pbos: Vec<glow::Buffer>,
    fences: Vec<Option<glow::Fence>>,
    /// Next PBO to write.
    head: usize,
}

impl Readback {
    fn new(gl: &glow::Context, size: [u32; 2]) -> Result<Self, String> {
        let bytes = (size[0] * size[1] * 4) as i32;
        let mut pbos = Vec::new();
        for _ in 0..PBOS {
            // SAFETY: plain GL calls on the current context.
            unsafe {
                let b = gl.create_buffer()?;
                gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(b));
                gl.buffer_data_size(glow::PIXEL_PACK_BUFFER, bytes, glow::STREAM_READ);
                pbos.push(b);
            }
        }
        // SAFETY: as above.
        unsafe { gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None) };
        Ok(Readback {
            size,
            pbos,
            fences: vec![None; PBOS],
            head: 0,
        })
    }

    /// Queues a read of the back buffer into the next free PBO.
    fn capture(&mut self, gl: &glow::Context) {
        let i = self.head;
        if self.fences[i].is_some() {
            return; // all in flight: skip this frame's readback
        }
        let [w, h] = self.size;
        // SAFETY: plain GL calls on the current context.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            // Opaque alpha whatever the preset left there.
            gl.color_mask(false, false, false, true);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.color_mask(true, true, true, true);
            gl.read_buffer(glow::BACK);
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(self.pbos[i]));
            gl.read_pixels(
                0,
                0,
                w as i32,
                h as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::BufferOffset(0),
            );
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
            self.fences[i] = gl.fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0).ok();
            gl.flush();
        }
        self.head = (i + 1) % PBOS;
    }

    /// Gives `to` the oldest read, once finished (RGBA8, bottom row first,
    /// opaque), straight from the driver's memory. False if none is.
    fn collect(&mut self, gl: &glow::Context, to: impl FnOnce(&[u8])) -> bool {
        // Oldest in flight: the one after head, going round.
        let mut ready = None;
        for k in 0..PBOS {
            let i = (self.head + k) % PBOS;
            if let Some(f) = self.fences[i] {
                // SAFETY: plain GL call; zero timeout never blocks.
                let r = unsafe { gl.client_wait_sync(f, 0, 0) };
                if r == glow::ALREADY_SIGNALED || r == glow::CONDITION_SATISFIED {
                    ready = Some(i);
                }
                break;
            }
        }
        let Some(i) = ready else {
            return false;
        };
        let bytes = (self.size[0] * self.size[1] * 4) as usize;
        // SAFETY: the fence says the read finished; the mapping covers the
        // whole buffer and `to` is done with it before unmapping.
        unsafe {
            if let Some(f) = self.fences[i].take() {
                gl.delete_sync(f);
            }
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(self.pbos[i]));
            let p =
                gl.map_buffer_range(glow::PIXEL_PACK_BUFFER, 0, bytes as i32, glow::MAP_READ_BIT);
            if p.is_null() {
                gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
                return false;
            }
            to(std::slice::from_raw_parts(p, bytes));
            gl.unmap_buffer(glow::PIXEL_PACK_BUFFER);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
        }
        true
    }

    fn free(&mut self, gl: &glow::Context) {
        // SAFETY: plain GL calls on the current context.
        unsafe {
            for f in self.fences.iter_mut().filter_map(Option::take) {
                gl.delete_sync(f);
            }
            for b in self.pbos.drain(..) {
                gl.delete_buffer(b);
            }
        }
    }
}
