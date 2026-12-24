//! `stepcraft visualizer-bench`: how much each MilkDrop preset costs.
//!
//! Renders every preset (or a sample) with projectM into a hidden OpenGL
//! window at a given size, fed with a synthetic beat, and writes one CSV row
//! per preset: load time, CPU time of projectM's render call (preset
//! equations run on the CPU) and GPU time (OpenGL timer queries), means and
//! 95th percentiles over the measured frames.

use std::ffi::{c_void, CString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{anyhow, bail, Context, Result};
use glow::HasContext;
use sdl3::sys::video as sv;
use stepcraft_config::VisualizerPresets;

use super::presets;
use super::projectm::{self, Api};
use super::quality::{self, Res};

/// What to measure.
#[derive(Debug, Clone)]
pub struct Options {
    /// Preset folders.
    pub dirs: Vec<PathBuf>,
    pub mode: VisualizerPresets,
    /// Render size in pixels.
    pub size: [u32; 2],
    /// Frames rendered before measuring (shader compiles, first-frame work).
    pub warmup: u32,
    /// Frames measured per preset.
    pub frames: u32,
    /// Measure only this many presets, spread evenly over the list (0: all).
    pub limit: usize,
    /// CSV output.
    pub out: PathBuf,
}

/// One preset's numbers (milliseconds).
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub rel: String,
    pub load_ms: f64,
    pub cpu_mean: f64,
    pub cpu_p95: f64,
    pub gpu_mean: f64,
    pub gpu_p95: f64,
    pub failed: bool,
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}

fn p95(v: &[f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s[((s.len() as f64 * 0.95).ceil() as usize).clamp(1, s.len()) - 1]
}

/// A synthetic beat at 128 BPM (kick, bass and hats), interleaved stereo,
/// `frames` samples from sample `t0` at 44.1 kHz.
fn beat(t0: u64, frames: usize, out: &mut Vec<f32>) {
    out.clear();
    let sr = 44_100.0_f32;
    for i in 0..frames as u64 {
        let t = (t0 + i) as f32 / sr;
        let beat_t = t % (60.0 / 128.0);
        let kick = (-beat_t * 18.0).exp()
            * (std::f32::consts::TAU * (50.0 + 90.0 * (-beat_t * 30.0).exp()) * beat_t).sin();
        let bass = 0.3 * (std::f32::consts::TAU * 55.0 * t).sin();
        let hat_t = (t + 30.0 / 128.0) % (60.0 / 128.0);
        let noise = (((t0 + i).wrapping_mul(2_654_435_761) >> 7) & 0xffff) as f32 / 32_768.0 - 1.0;
        let hat = 0.15 * (-hat_t * 60.0).exp() * noise;
        let l = 0.8 * kick + bass + hat;
        out.push(l);
        out.push(l * 0.9 + hat * 0.2);
    }
}

/// A hidden OpenGL 3.3 window with its context current on this thread.
struct Gl {
    window: sdl3::video::Window,
    context: sv::SDL_GLContext,
    gl: glow::Context,
    renderer: String,
    drawable: [u32; 2],
}

impl Gl {
    fn open(video: &sdl3::VideoSubsystem, size: [u32; 2]) -> Result<Self> {
        // SAFETY: plain SDL calls on this (the main) thread; attributes are
        // reset once the context exists.
        let window = unsafe {
            use sv::SDL_GLAttr as A;
            sv::SDL_GL_ResetAttributes();
            sv::SDL_GL_SetAttribute(A::CONTEXT_MAJOR_VERSION, 3);
            sv::SDL_GL_SetAttribute(A::CONTEXT_MINOR_VERSION, 3);
            sv::SDL_GL_SetAttribute(A::CONTEXT_PROFILE_MASK, sv::SDL_GL_CONTEXT_PROFILE_CORE.0);
            sv::SDL_GL_SetAttribute(A::DOUBLEBUFFER, 1);
            sv::SDL_GL_SetAttribute(A::ALPHA_SIZE, 8);
            video
                .window("STEPcraft visualizer benchmark", size[0], size[1])
                .opengl()
                .hidden()
                .build()
                .context("hidden OpenGL window")?
        };
        // SAFETY: valid window; the context stays current on this thread.
        let context = unsafe {
            let c = sv::SDL_GL_CreateContext(window.raw());
            sv::SDL_GL_ResetAttributes();
            c
        };
        if context.is_null() {
            bail!("OpenGL 3.3 core context: {}", sdl3::get_error());
        }
        // SAFETY: the context is current.
        let gl = unsafe {
            glow::Context::from_loader_function(|name| {
                let Ok(c) = CString::new(name) else {
                    return std::ptr::null();
                };
                sv::SDL_GL_GetProcAddress(c.as_ptr())
                    .map_or(std::ptr::null(), |f| f as *const c_void)
            })
        };
        // SAFETY: plain GL query.
        let renderer = unsafe { gl.get_parameter_string(glow::RENDERER) };
        let (mut pw, mut ph) = (0, 0);
        // SAFETY: valid window.
        unsafe { sv::SDL_GetWindowSizeInPixels(window.raw(), &mut pw, &mut ph) };
        Ok(Gl {
            window,
            context,
            gl,
            renderer,
            drawable: [pw.max(16) as u32, ph.max(16) as u32],
        })
    }

    /// `size` capped to the window's drawable.
    fn fit(&self, size: [u32; 2]) -> [u32; 2] {
        [size[0].min(self.drawable[0]), size[1].min(self.drawable[1])]
    }
}

impl Drop for Gl {
    fn drop(&mut self) {
        // SAFETY: nothing else uses the context.
        unsafe {
            sv::SDL_GL_MakeCurrent(self.window.raw(), std::ptr::null_mut());
            sv::SDL_GL_DestroyContext(self.context);
        }
    }
}

/// Loads `path` and renders `warmup + frames` frames fed with the synthetic
/// beat: (load ms, CPU ms per measured frame, GPU ms per measured frame).
fn measure(
    gl: &glow::Context,
    pm: &projectm::Instance<'_>,
    query: glow::Query,
    path: &Path,
    warmup: u32,
    frames: u32,
    t_audio: &mut u64,
) -> (f64, Vec<f64>, Vec<f64>) {
    let t = Instant::now();
    pm.load_preset(path, false);
    let mut load_ms = 0.0;
    let mut cpu = Vec::new();
    let mut gpu = Vec::new();
    let mut pcm = Vec::new();
    for f in 0..warmup + frames {
        beat(*t_audio, 735, &mut pcm);
        *t_audio += 735;
        pm.add_pcm(&pcm);
        let measured = f >= warmup;
        // SAFETY: plain GL calls; QUERY_RESULT waits for the GPU.
        unsafe {
            if measured {
                gl.begin_query(glow::TIME_ELAPSED, query);
            }
            let c = Instant::now();
            pm.render();
            let c = c.elapsed().as_secs_f64() * 1000.0;
            if measured {
                gl.end_query(glow::TIME_ELAPSED);
                let ns = gl.get_query_parameter_u32(query, glow::QUERY_RESULT);
                cpu.push(c);
                gpu.push(f64::from(ns) / 1.0e6);
            } else if f == 0 {
                gl.finish();
                load_ms = t.elapsed().as_secs_f64() * 1000.0;
            }
        }
    }
    (load_ms, cpu, gpu)
}

fn load_api() -> Result<(PathBuf, Api)> {
    let lib = projectm::find_library().ok_or_else(|| {
        anyhow!(
            "projectM is not installed ({})",
            projectm::search_description()
        )
    })?;
    let api = Api::load(&lib).map_err(|e| anyhow!(e))?;
    Ok((lib, api))
}

/// Runs the benchmark; returns the rows written.
pub fn run(
    video: &sdl3::VideoSubsystem,
    opts: &Options,
    mut progress: impl FnMut(usize, usize, &Row),
) -> Result<Vec<Row>> {
    let (lib, api) = load_api()?;
    let mut list = presets::scan(&opts.dirs, opts.mode);
    if list.is_empty() {
        bail!("no presets in {:?}", opts.dirs);
    }
    if opts.limit > 0 && opts.limit < list.len() {
        let step = list.len() as f64 / opts.limit as f64;
        list = (0..opts.limit)
            .map(|i| list[(i as f64 * step) as usize].clone())
            .collect();
    }
    let g = Gl::open(video, opts.size)?;
    let _glew = projectm::init_glew(&lib).map_err(|e| anyhow!(e))?;
    let size = g.fit(opts.size);
    log::info!(
        "visualizer bench: projectM {} on {}, {}x{} ({} presets, {} + {} frames each)",
        api.version(),
        g.renderer,
        size[0],
        size[1],
        list.len(),
        opts.warmup,
        opts.frames
    );
    let pm =
        projectm::Instance::new(&api, size, 60).ok_or_else(|| anyhow!("projectm_create failed"))?;
    pm.set_texture_paths(&presets::texture_dirs(&opts.dirs));

    let mut out = std::io::BufWriter::new(
        std::fs::File::create(&opts.out)
            .with_context(|| format!("creating {}", opts.out.display()))?,
    );
    writeln!(
        out,
        "preset,load_ms,cpu_mean_ms,cpu_p95_ms,gpu_mean_ms,gpu_p95_ms,width,height"
    )?;
    // SAFETY: plain GL call on the current context.
    let query = unsafe { g.gl.create_query() }.map_err(|e| anyhow!(e))?;
    let mut t_audio = 0u64;
    let mut rows = Vec::new();
    for (n, p) in list.iter().enumerate() {
        let (load_ms, cpu, gpu) = measure(
            &g.gl,
            &pm,
            query,
            &p.path,
            opts.warmup,
            opts.frames,
            &mut t_audio,
        );
        let row = Row {
            rel: p.rel.clone(),
            load_ms,
            cpu_mean: mean(&cpu),
            cpu_p95: p95(&cpu),
            gpu_mean: mean(&gpu),
            gpu_p95: p95(&gpu),
            failed: false,
        };
        writeln!(
            out,
            "\"{}\",{:.2},{:.3},{:.3},{:.3},{:.3},{},{}",
            row.rel.replace('"', "\"\""),
            row.load_ms,
            row.cpu_mean,
            row.cpu_p95,
            row.gpu_mean,
            row.gpu_p95,
            size[0],
            size[1]
        )?;
        progress(n + 1, list.len(), &row);
        rows.push(row);
    }
    out.flush()?;
    // SAFETY: plain GL call.
    unsafe { g.gl.delete_query(query) };
    drop(pm);
    Ok(rows)
}

/// Presets measured by [`calibrate`] at each size.
pub const CALIBRATION_PRESETS: usize = 24;

/// The quick benchmark offered on the first run (and from Settings > Display
/// "Benchmark visualizer"): a spread of presets from cheap to heavy (by the
/// reference table) at every size from `largest` (the display's) down to
/// 540p, and how long frames of each size take to copy out. Saves this machine's factors
/// (measured / reference) and the measured presets in
/// `<config>/visualizer-costs.json`, so the quality plan predicts every
/// preset's cost here. Under a minute on a desktop GPU.
pub fn calibrate(
    video: &sdl3::VideoSubsystem,
    dirs: &[PathBuf],
    mode: VisualizerPresets,
    config_dir: &Path,
    largest: Res,
    mut progress: impl FnMut(usize, usize),
) -> Result<quality::Measured> {
    let (lib, api) = load_api()?;
    let reference = super::worker::reference_costs();
    let installed = presets::scan(dirs, mode);
    if installed.is_empty() {
        bail!("no presets in {dirs:?}");
    }
    // Presets in the reference table, cheapest first; else any.
    let mut known: Vec<(&presets::Preset, f32)> = installed
        .iter()
        .filter_map(|p| reference.get(&p.rel.to_lowercase()).map(|c| (p, *c)))
        .collect();
    known.sort_by(|a, b| a.1.total_cmp(&b.1));
    let picks: Vec<&presets::Preset> = if known.len() >= CALIBRATION_PRESETS {
        (0..CALIBRATION_PRESETS)
            .map(|i| known[i * (known.len() - 1) / (CALIBRATION_PRESETS - 1)].0)
            .collect()
    } else {
        let step = (installed.len() / CALIBRATION_PRESETS).max(1);
        installed
            .iter()
            .step_by(step)
            .take(CALIBRATION_PRESETS)
            .collect()
    };
    let path = config_dir.join("visualizer-costs.json");
    // One window and instance, resized per size, as the game's own worker
    // does. Sizes are measured back to back for each preset so a GPU that
    // is still changing clocks skews every size alike (measured one size
    // after another, Lee's RTX 2080 Ti read 540p dearer than 1080p).
    let g = Gl::open(video, largest.size())?;
    let _glew = projectm::init_glew(&lib).map_err(|e| anyhow!(e))?;
    let mut measured = quality::Measured::load(&path, &g.renderer);
    let pm = projectm::Instance::new(&api, g.fit(largest.size()), 60)
        .ok_or_else(|| anyhow!("projectm_create failed"))?;
    pm.set_texture_paths(&presets::texture_dirs(dirs));
    // SAFETY: plain GL call on the current context.
    let query = unsafe { g.gl.create_query() }.map_err(|e| anyhow!(e))?;
    let mut t_audio = 0u64;
    warm_up(&g, &pm, &picks, &mut t_audio);
    // Sizes the hidden window really got (a driver may cap it).
    let sizes: Vec<Res> = largest
        .and_smaller()
        .filter(|r| *r >= Res::P1080 || g.fit(r.size()) == r.size())
        .collect();
    let total = sizes.len() * picks.len();
    let mut done = 0;
    let mut ratios: Vec<Vec<f32>> = vec![Vec::new(); sizes.len()];
    for p in &picks {
        for (k, res) in sizes.iter().enumerate() {
            pm.set_size(g.fit(res.size()));
            let (_, _, gpu) = measure(&g.gl, &pm, query, &p.path, 10, 30, &mut t_audio);
            let ms = mean(&gpu) as f32;
            measured.record(&p.rel, *res, ms);
            if let Some(r) = reference.get(&p.rel.to_lowercase()).filter(|r| **r > 0.05) {
                ratios[k].push(ms / r);
            }
            done += 1;
            progress(done, total);
        }
    }
    measured.transfer.clear();
    for res in &sizes {
        measured
            .transfer
            .insert(*res, copy_out_ms(&g.gl, g.fit(res.size()))?);
    }
    for (res, mut r) in sizes.into_iter().zip(ratios) {
        if r.len() >= 5 {
            r.sort_by(f32::total_cmp);
            measured.factor.insert(res, r[r.len() / 2]);
        }
    }
    // SAFETY: plain GL call.
    unsafe { g.gl.delete_query(query) };
    drop(pm);
    measured.save(&path);
    log::info!(
        "visualizer calibration on {}: factors {:?}, ms to copy a frame out {:?}",
        g.renderer,
        measured.factor,
        measured.transfer
    );
    Ok(measured)
}

/// Median ms to copy a frame of `size` from the back buffer into main
/// memory, as the game's worker does.
fn copy_out_ms(gl: &glow::Context, size: [u32; 2]) -> Result<f32> {
    let [w, h] = size.map(|v| v as i32);
    let mut ms = Vec::new();
    // SAFETY: plain GL calls on the current context; the buffer is as big as
    // the read and nothing maps it.
    unsafe {
        let b = gl.create_buffer().map_err(|e| anyhow!(e))?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.read_buffer(glow::BACK);
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
        gl.bind_buffer(glow::PIXEL_PACK_BUFFER, Some(b));
        gl.buffer_data_size(glow::PIXEL_PACK_BUFFER, w * h * 4, glow::STREAM_READ);
        for _ in 0..16 {
            gl.finish();
            let t = Instant::now();
            let to = glow::PixelPackData::BufferOffset(0);
            gl.read_pixels(0, 0, w, h, glow::RGBA, glow::UNSIGNED_BYTE, to);
            gl.finish();
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        gl.bind_buffer(glow::PIXEL_PACK_BUFFER, None);
        gl.delete_buffer(b);
    }
    ms.sort_by(f64::total_cmp);
    Ok(ms[ms.len() / 2] as f32)
}

/// How long [`calibrate`] renders flat out before measuring.
const WARM_UP_S: f64 = 4.0;

/// Render the dearest calibration presets at full size flat out (no waiting on
/// timer queries) for [`WARM_UP_S`], so the GPU leaves its idle clocks
/// before anything is measured. In a song the card is busy anyway.
fn warm_up(g: &Gl, pm: &projectm::Instance<'_>, picks: &[&presets::Preset], t_audio: &mut u64) {
    pm.set_size(g.drawable);
    let mut pcm = Vec::new();
    let t = Instant::now();
    for p in picks.iter().rev().take(4).cycle() {
        pm.load_preset(&p.path, false);
        for _ in 0..20 {
            beat(*t_audio, 735, &mut pcm);
            *t_audio += 735;
            pm.add_pcm(&pcm);
            pm.render();
        }
        // SAFETY: plain GL call on the current context.
        unsafe { g.gl.finish() };
        if t.elapsed().as_secs_f64() >= WARM_UP_S {
            break;
        }
    }
}

/// Default output file name.
pub fn default_out(dir: &Path) -> PathBuf {
    dir.join("visualizer-bench.csv")
}
