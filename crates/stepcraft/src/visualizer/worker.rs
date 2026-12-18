//! The projectM render thread.
//!
//! projectM draws with OpenGL; STEPcraft's renderer is wgpu (DX12 / Vulkan).
//! The bridge: a hidden SDL OpenGL 3.3 core window and context are created
//! on the main thread and handed to this thread, which renders projectM
//! into the window's back buffer at a modest size, reads the pixels back
//! asynchronously (pixel buffer objects + fences, so neither thread waits
//! on the GPU) and publishes each finished frame in a [`FrameSlot`]; the
//! main thread uploads the newest one into a wgpu texture. Preset loads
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

use super::presets::{self, Rotation};
use super::projectm::{self, Api};

/// Size projectM renders at (upscaled and darkened as a backdrop, so a
/// modest size looks the same and keeps the readback cheap).
pub const RENDER_SIZE: [u32; 2] = [960, 540];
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

/// The newest frame (RGBA8, bottom row first, opaque).
#[derive(Default)]
pub struct FrameSlot {
    pub data: Vec<u8>,
    pub size: [u32; 2],
    /// Frames published so far.
    pub seq: u64,
}

/// Settings the worker follows.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub dirs: Vec<PathBuf>,
    pub mode: VisualizerPresets,
    pub shuffle: bool,
    pub preset_seconds: u32,
}

pub enum Msg {
    Config(Config),
    Audio(PcmTap),
}

/// Shared between the threads.
pub struct Shared {
    pub status: AtomicU8,
    /// Why it failed (for the log).
    pub error: Mutex<String>,
    /// Render frames (else sleep).
    pub active: AtomicBool,
    pub stop: AtomicBool,
    pub frame: Mutex<FrameSlot>,
}

impl Shared {
    pub fn new() -> Self {
        Shared {
            status: AtomicU8::new(Status::Starting as u8),
            error: Mutex::new(String::new()),
            active: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            frame: Mutex::new(FrameSlot::default()),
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
    rx: Receiver<Msg>,
    config: Config,
    tap: PcmTap,
) {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_inner(&lib, &target, &shared, &rx, config, tap)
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
    let v = gl.version();
    if (v.major, v.minor) < (3, 3) || v.is_embedded {
        return Err(format!("projectM needs OpenGL 3.3 core; got {gl_version}"));
    }
    let _glew = projectm::init_glew(lib)?;

    // Render at RENDER_SIZE, or the drawable if the driver made it smaller.
    let (mut pw, mut ph) = (0, 0);
    // SAFETY: valid window.
    unsafe { sdl3::sys::video::SDL_GetWindowSizeInPixels(target.window, &mut pw, &mut ph) };
    let size = [
        (pw.max(16) as u32).min(RENDER_SIZE[0]),
        (ph.max(16) as u32).min(RENDER_SIZE[1]),
    ];

    let pm = projectm::Instance::new(&api, size, FPS as i32)
        .ok_or_else(|| "projectm_create failed".to_string())?;
    let failures = Box::new(Failures::default());
    pm.set_failed_callback(
        on_preset_failed,
        &*failures as *const Failures as *mut c_void,
    );

    let mut readback = Readback::new(&gl, size)?;
    let mut list: Vec<presets::Preset> = Vec::new();
    let mut rotation = Rotation::new(0, true, 1);
    let mut current: Option<usize> = None;
    let mut next_switch = Instant::now();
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

    while !shared.stop.load(Ordering::Acquire) {
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Config(c) => {
                    if c.dirs != config.dirs || c.mode != config.mode || c.shuffle != config.shuffle
                    {
                        rescan = true;
                    } else if c.preset_seconds != config.preset_seconds {
                        next_switch = Instant::now()
                            + Duration::from_secs(u64::from(c.preset_seconds.max(1)));
                    }
                    config = c;
                }
                Msg::Audio(t) => tap = t,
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
        if empty_since.is_some_and(|t| started.duration_since(t) >= RESCAN_EMPTY) {
            rescan = true;
        }
        if rescan {
            rescan = false;
            list = presets::scan(&config.dirs, config.mode);
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(7, |d| d.as_nanos() as u64)
                ^ (u64::from(std::process::id()) << 20);
            rotation = Rotation::new(list.len(), config.shuffle, seed);
            pm.set_texture_paths(&presets::texture_dirs(&config.dirs));
            current = None;
            log::info!(
                "visualizer: {} presets ({:?}) in {}",
                list.len(),
                config.mode,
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
        if list.is_empty() {
            // Nothing to show: don't render projectM's idle screen.
            std::thread::park_timeout(Duration::from_millis(250));
            continue;
        }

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
            }
            next_switch = started;
        }
        if !list.is_empty() && (current.is_none() || started >= next_switch) {
            match rotation.next_preset() {
                Some(i) => {
                    log::debug!("visualizer: preset {}", list[i].rel);
                    pm.load_preset(&list[i].path, current.is_some() && was_active);
                    current = Some(i);
                    next_switch =
                        started + Duration::from_secs(u64::from(config.preset_seconds.max(1)));
                    shared.set_status(Status::Running);
                }
                None => {
                    log::warn!("visualizer: none of the presets could be loaded");
                    shared.set_status(Status::NoPresets);
                    list.clear();
                    continue;
                }
            }
        }
        was_active = true;

        pcm.clear();
        tap.read(&mut pcm);
        pm.add_pcm(&pcm);
        pm.render();
        readback.capture(&gl);
        if let Some(px) = readback.collect(&gl) {
            if !lit {
                lit = px.chunks_exact(4).step_by(97).any(|p| p[..3] != [0, 0, 0]);
                black_frames += 1;
                if !lit && black_frames > BLACK_LIMIT * FPS {
                    return Err(format!(
                        "projectM drew only black for {BLACK_LIMIT} s (the OpenGL driver may not \
                         render into hidden windows)"
                    ));
                }
            }
            // Publish once something shows (black until then is the
            // stand-in's job).
            if let Some(mut slot) = shared.frame.lock().ok().filter(|_| lit) {
                slot.data.clear();
                slot.data.extend_from_slice(px);
                slot.size = size;
                slot.seq += 1;
            }
        }

        let spent = started.elapsed();
        if spent < frame_time {
            std::thread::sleep(frame_time - spent);
        }
    }
    readback.free(&gl);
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
    copy: Vec<u8>,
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
            copy: Vec::new(),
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

    /// The oldest read, once finished (bottom row first).
    fn collect(&mut self, gl: &glow::Context) -> Option<&[u8]> {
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
        let i = ready?;
        let bytes = (self.size[0] * self.size[1] * 4) as usize;
        // SAFETY: the fence says the read finished; the mapping covers the
        // whole buffer and is copied out before unmapping.
        unsafe {
            if let Some(f) = self.fences[i].take() {
                gl.delete_sync(f);
            }
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(self.pbos[i]));
            let p =
                gl.map_buffer_range(glow::PIXEL_PACK_BUFFER, 0, bytes as i32, glow::MAP_READ_BIT);
            if p.is_null() {
                gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
                return None;
            }
            self.copy.clear();
            self.copy
                .extend_from_slice(std::slice::from_raw_parts(p, bytes));
            gl.unmap_buffer(glow::PIXEL_PACK_BUFFER);
            gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
        }
        Some(&self.copy)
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
