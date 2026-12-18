//! CoinOps export (docs/SPEC.md "Launchers"): for each launcher preset a
//! front-end logo PNG ([`crate::launcher_logo`]) and a 30-second MP4 of the
//! preset playing a song on autoplay, with the song's audio.
//!
//! The video is rendered offscreen with a headless renderer (no window) at a
//! fixed time step: the audio engine's song clock is stepped by hand
//! ([`stepcraft_audio::AudioEngine::set_manual_clock`]), so every frame is
//! exactly `1 / fps` of song time apart however fast or slow the machine
//! draws. Each frame is read back and piped as raw RGBA to an FFmpeg process
//! (separate program, never linked; found like the pack optimizer finds it)
//! that encodes H.264 / yuv420p and muxes in the song's music from the same
//! song time. The capture starts at the song's preview point (`#SAMPLESTART`)
//! after a short unrecorded pre-roll, so the field is already busy on the
//! first frame.
//!
//! Files are named after the preset, `STEPcraft <preset>.png` and
//! `STEPcraft <preset>.mp4`, for a front-end entry of the same name (the
//! launcher runs `stepcraft --profile <preset>`).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use stepcraft_audio::AudioEngine;
use stepcraft_config::{ConfigStore, Launcher, PlayMode};
use stepcraft_gameplay::{pick_chart, ChartStyle};
use stepcraft_render::{Color, RenderConfig, Renderer};

use crate::app::{Ctx, Session};
use crate::cli::PlayArgs;
use crate::library::{SongLibrary, SongMeta};
use crate::screens::{GameplayScreen, Next, PlayRequest};

/// The canvas everything is drawn on (and the largest output size).
pub const CANVAS: [u32; 2] = [1920, 1080];

/// Unrecorded seconds played before the capture starts.
pub const PREROLL: f64 = 2.0;

/// H.264 encoders, best first: x264 (GPL builds), then the hardware and
/// OS encoders an LGPL build has (NVIDIA, Intel, AMD, Windows Media
/// Foundation, macOS), then Cisco's OpenH264.
pub const H264_ENCODERS: [&str; 7] = [
    "libx264",
    "h264_nvenc",
    "h264_qsv",
    "h264_amf",
    "h264_mf",
    "h264_videotoolbox",
    "libopenh264",
];

/// What to export.
#[derive(Debug, Clone)]
pub struct Options {
    /// Output folder (created if needed).
    pub out: PathBuf,
    /// Presets by name; empty = every preset, in menu order.
    pub profiles: Vec<String>,
    /// Video length in seconds.
    pub seconds: f64,
    /// Frames per second (30 or 60).
    pub fps: u32,
    /// Output video size (16:9; at most [`CANVAS`]).
    pub size: [u32; 2],
    /// Play this song (a song id like `Pack/Song`, or part of a title)
    /// instead of one picked per preset.
    pub song: Option<String>,
    /// Write the logos only.
    pub logos_only: bool,
    /// Extra song folders (scanned after the configured ones).
    pub song_dirs: Vec<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            out: PathBuf::from("CoinOps"),
            profiles: Vec::new(),
            seconds: 30.0,
            fps: 30,
            size: CANVAS,
            song: None,
            logos_only: false,
            song_dirs: Vec::new(),
        }
    }
}

/// One preset's files.
#[derive(Debug, Clone, Serialize)]
pub struct Exported {
    pub preset: String,
    pub logo: PathBuf,
    /// `None` with `logos_only`.
    pub video: Option<PathBuf>,
    /// The song played (id) and its chart.
    pub song: Option<String>,
    pub chart: Option<String>,
    /// Song time the video starts at.
    pub start: Option<f64>,
}

/// Parses `WIDTHxHEIGHT` (e.g. `1280x720`).
pub fn parse_size(s: &str) -> Result<[u32; 2]> {
    let (w, h) = s
        .trim()
        .split_once(['x', 'X'])
        .ok_or_else(|| anyhow!("size {s:?}: use WIDTHxHEIGHT, e.g. 1920x1080"))?;
    let (w, h): (u32, u32) = (
        w.trim().parse().context("width")?,
        h.trim().parse().context("height")?,
    );
    if w < 16 || h < 16 || w > CANVAS[0] || h > CANVAS[1] || w % 2 == 1 || h % 2 == 1 {
        bail!("size {w}x{h}: even numbers up to 1920x1080, please");
    }
    if w * 9 != h * 16 {
        bail!("size {w}x{h}: use a 16:9 size such as 1920x1080 or 1280x720");
    }
    Ok([w, h])
}

/// The base file name for a preset: `STEPcraft <name>`, with characters
/// Windows doesn't allow in file names replaced by `_`.
pub fn file_stem(preset: &str) -> String {
    let clean: String = preset
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        "STEPcraft".into()
    } else {
        format!("STEPcraft {clean}")
    }
}

/// Song time the recording starts at: the song's preview point when it has
/// one, moved earlier so `seconds` fit before the last note, never before
/// the music starts.
pub fn capture_start(sample_start: f64, length: f64, seconds: f64) -> f64 {
    let latest = (length - seconds).max(0.0);
    sample_start.clamp(0.0, latest)
}

/// Frame timing of a capture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    /// Song time of the first recorded frame.
    pub start: f64,
    pub fps: u32,
    pub seconds: f64,
}

impl Timing {
    /// Unrecorded frames before `start`.
    pub fn preroll_frames(&self) -> u32 {
        (PREROLL * f64::from(self.fps)).round() as u32
    }

    /// Recorded frames.
    pub fn recorded_frames(&self) -> u32 {
        (self.seconds * f64::from(self.fps)).round() as u32
    }

    /// Every frame, pre-roll included.
    pub fn total_frames(&self) -> u32 {
        self.preroll_frames() + self.recorded_frames()
    }

    /// Song time of frame `i` (0 = the first pre-roll frame).
    pub fn song_time(&self, i: u32) -> f64 {
        self.start + (f64::from(i) - f64::from(self.preroll_frames())) / f64::from(self.fps)
    }

    /// Frame `i` goes into the video.
    pub fn recorded(&self, i: u32) -> bool {
        i >= self.preroll_frames()
    }
}

/// FFmpeg's arguments to encode raw RGBA [`CANVAS`] frames from stdin.
#[derive(Debug, Clone, PartialEq)]
pub struct Encode {
    pub encoder: String,
    pub fps: u32,
    pub seconds: f64,
    pub size: [u32; 2],
    /// The song's music and the song time to start it at.
    pub audio: Option<(PathBuf, f64)>,
    pub out: PathBuf,
}

impl Encode {
    pub fn args(&self) -> Vec<String> {
        let [cw, ch] = CANVAS;
        let mut a: Vec<String> = [
            "-hide_banner",
            "-v",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-video_size",
        ]
        .map(String::from)
        .to_vec();
        a.push(format!("{cw}x{ch}"));
        a.extend(["-framerate".into(), self.fps.to_string()]);
        a.extend(["-i".into(), "pipe:0".into()]);
        let secs = format!("{:.3}", self.seconds);
        if let Some((music, start)) = &self.audio {
            if *start > 0.0 {
                a.extend(["-ss".into(), format!("{start:.3}")]);
            }
            a.extend(["-t".into(), secs.clone(), "-i".into()]);
            a.push(music.to_string_lossy().into_owned());
        }
        a.extend(["-map".into(), "0:v:0".into()]);
        if self.audio.is_some() {
            a.extend(["-map".into(), "1:a:0?".into()]);
        }
        let [w, h] = self.size;
        let mut vf = Vec::new();
        if self.size != CANVAS {
            vf.push(format!("scale={w}:{h}:flags=lanczos"));
        }
        vf.push("format=yuv420p".into());
        a.extend(["-vf".into(), vf.join(",")]);
        a.extend(["-c:v".into(), self.encoder.clone()]);
        match self.encoder.as_str() {
            "libx264" => a.extend(
                ["-preset", "medium", "-crf", "20", "-profile:v", "high"].map(String::from),
            ),
            _ => {
                // Hardware / OS encoders: a bitrate that keeps arrows sharp.
                let mbps = if h > 720 { 10 } else { 6 } * if self.fps > 30 { 2 } else { 1 };
                a.extend(["-b:v".into(), format!("{mbps}M")]);
            }
        }
        a.extend(["-pix_fmt".into(), "yuv420p".into()]);
        if self.audio.is_some() {
            let fade_out = (self.seconds - 1.5).max(0.0);
            a.extend(["-c:a", "aac", "-b:a", "192k", "-af"].map(String::from));
            a.push(format!(
                "afade=t=in:st=0:d=0.5,afade=t=out:st={fade_out:.3}:d=1.5"
            ));
        }
        a.extend(["-t".into(), secs, "-movflags".into(), "+faststart".into()]);
        a.push(self.out.to_string_lossy().into_owned());
        a
    }
}

/// A stable small hash (FNV-1a) so each preset gets the same song every
/// export.
fn name_hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The song and chart a preset plays: `query` (a song id, or part of an id
/// or title) if given, else one of the songs with a chart in the preset's
/// range, picked by the preset's name. Songs without audio are skipped.
pub fn pick_song(lib: &SongLibrary, preset: &Launcher, query: Option<&str>) -> Option<PlayRequest> {
    let range = crate::screens::wheel::preset_range(preset);
    let style = ChartStyle::Single;
    let playable = |m: &SongMeta| m.music.is_some() && m.summary.has_style(style);
    let chart = |m: &SongMeta| {
        pick_chart(&m.summary.charts, style, range)
            .or_else(|| {
                stepcraft_gameplay::nearest_chart(&m.summary.charts, style, range.nominal())
            })
            .map(|c| c.index)
    };
    if let Some(q) = query {
        let q = q.to_lowercase();
        let found = lib
            .songs
            .iter()
            .position(|m| playable(m) && m.summary.id.to_lowercase() == q)
            .or_else(|| {
                lib.songs.iter().position(|m| {
                    playable(m)
                        && (m.summary.id.to_lowercase().contains(&q)
                            || m.summary.title.to_lowercase().contains(&q))
                })
            })?;
        return Some(PlayRequest {
            song: found,
            charts: vec![chart(&lib.songs[found])?],
        });
    }
    let mut eligible: Vec<usize> = (0..lib.songs.len())
        .filter(|&i| {
            let m = &lib.songs[i];
            playable(m) && pick_chart(&m.summary.charts, style, range).is_some()
        })
        .collect();
    if eligible.is_empty() {
        eligible = (0..lib.songs.len())
            .filter(|&i| playable(&lib.songs[i]))
            .collect();
    }
    eligible.sort_by(|&a, &b| lib.songs[a].summary.id.cmp(&lib.songs[b].summary.id));
    let song = *eligible.get((name_hash(&preset.name) % eligible.len().max(1) as u64) as usize)?;
    Some(PlayRequest {
        song,
        charts: vec![chart(&lib.songs[song])?],
    })
}

/// The presets to export: by name (in the order given) or all in menu
/// order.
fn presets(store: &ConfigStore, names: &[String]) -> Result<Vec<Launcher>> {
    let all = store.launchers();
    if names.is_empty() {
        return Ok(all.sorted().into_iter().cloned().collect());
    }
    names
        .iter()
        .map(|n| {
            all.get(n).cloned().ok_or_else(|| {
                let have: Vec<&str> = all.launchers.iter().map(|l| l.name.as_str()).collect();
                anyhow!("no launcher preset {n:?}; have {}", have.join(", "))
            })
        })
        .collect()
}

/// Runs the export; `progress` gets a line per step.
pub fn export(
    store: ConfigStore,
    opts: &Options,
    mut progress: impl FnMut(&str),
) -> Result<Vec<Exported>> {
    if opts.fps == 0 || opts.fps > 120 {
        bail!("fps {}: use 30 or 60", opts.fps);
    }
    if !(1.0..=600.0).contains(&opts.seconds) {
        bail!("seconds {}: use 1 to 600", opts.seconds);
    }
    let list = presets(&store, &opts.profiles)?;
    std::fs::create_dir_all(&opts.out)
        .with_context(|| format!("creating {}", opts.out.display()))?;
    let mut done = Vec::new();
    for l in &list {
        let logo = opts.out.join(format!("{}.png", file_stem(&l.name)));
        crate::launcher_logo::for_preset(l)?
            .save(&logo)
            .with_context(|| format!("writing {}", logo.display()))?;
        progress(&format!("wrote {}", logo.display()));
        done.push(Exported {
            preset: l.name.clone(),
            logo,
            video: None,
            song: None,
            chart: None,
            start: None,
        });
    }
    if opts.logos_only {
        return Ok(done);
    }

    let ffmpeg = stepcraft_pack_optimizer::ffmpeg::find_ffmpeg(None)?;
    let encoders = stepcraft_pack_optimizer::ffmpeg::list_encoders(&ffmpeg)?;
    let encoder = H264_ENCODERS
        .iter()
        .find(|e| encoders.contains(**e))
        .ok_or_else(|| {
            anyhow!(
                "{} has no H.264 encoder (looked for {})",
                ffmpeg.display(),
                H264_ENCODERS.join(", ")
            )
        })?
        .to_string();

    let mut capture = Capture::open(store, opts)?;
    for (l, item) in list.iter().zip(done.iter_mut()) {
        let Some(req) = pick_song(&capture.ctx.library, l, opts.song.as_deref()) else {
            bail!(
                "no playable song for {}{}",
                l.name,
                opts.song
                    .as_deref()
                    .map(|q| format!(" matching {q:?}"))
                    .unwrap_or_default()
            );
        };
        let video = opts.out.join(format!("{}.mp4", file_stem(&l.name)));
        let meta = capture.ctx.library.songs[req.song].clone();
        progress(&format!(
            "recording {} playing {} ({:.0} s at {} fps, {}) ...",
            l.name, meta.summary.title, opts.seconds, opts.fps, encoder
        ));
        let (start, chart) = capture.record(&ffmpeg, &encoder, l, req, &video)?;
        progress(&format!("wrote {}", video.display()));
        item.video = Some(video);
        item.song = Some(meta.summary.id.clone());
        item.chart = Some(chart);
        item.start = Some(start);
    }
    Ok(done)
}

/// An export started from Settings: `stepcraft coinops` in its own process
/// (it has its own offscreen renderer, so the game keeps running), writing
/// into `<config>/CoinOps` with a log beside the files.
pub struct Background {
    child: std::process::Child,
    pub out: PathBuf,
}

impl Background {
    /// Starts exporting every preset with the running game's config and
    /// extra song folders.
    pub fn spawn(config_dir: &Path, song_dirs: &[PathBuf]) -> Result<Self> {
        let out = config_dir.join("CoinOps");
        std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
        let log = std::fs::File::create(out.join("export.log")).context("export.log")?;
        let exe = std::env::current_exe().context("finding the game program")?;
        let mut cmd = stepcraft_pack_optimizer::ffmpeg::command(&exe);
        cmd.arg("--config-dir")
            .arg(config_dir)
            .arg("coinops")
            .arg("--out")
            .arg(&out);
        for d in song_dirs {
            cmd.arg("--songs").arg(d);
        }
        let child = cmd
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()
            .context("starting the export")?;
        Ok(Background { child, out })
    }

    /// `Some(Ok)` once it finished, `Some(Err)` if it failed (see the log).
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(s)) if s.success() => Some(Ok(())),
            Ok(Some(_)) => Some(Err(format!(
                "CoinOps export failed: see {}",
                self.out.join("export.log").display()
            ))),
            Err(e) => Some(Err(e.to_string())),
        }
    }
}

/// The offscreen game used for recording.
struct Capture {
    ctx: Ctx,
    renderer: Renderer,
    opts: Options,
}

impl Capture {
    fn open(store: ConfigStore, opts: &Options) -> Result<Self> {
        let mut renderer = Renderer::new_headless(RenderConfig {
            canvas: CANVAS,
            vsync: false,
            clear_color: Color::BLACK,
            ..RenderConfig::default()
        })
        .context("starting the offscreen renderer (needs a GPU or a software Vulkan / GL)")?;
        let fonts =
            crate::app::load_fonts(&mut renderer, store.dir(), &store.settings().theme.fonts)?;
        crate::theme::apply(&store.settings().theme);
        let library = crate::app::load_library(&store, &opts.song_dirs);
        log::info!("coinops: {} songs", library.songs.len());
        let audio = AudioEngine::null(48_000);
        audio.set_manual_clock(true);
        audio.set_global_offset(0.0);
        let args = PlayArgs {
            autoplay: true,
            capture: true,
            songs: opts.song_dirs.clone(),
            ..PlayArgs::default()
        };
        let ctx = Ctx::new(store, audio, library, fonts, args, None);
        Ok(Capture {
            ctx,
            renderer,
            opts: opts.clone(),
        })
    }

    /// Records one preset; returns the start time and the chart played.
    fn record(
        &mut self,
        ffmpeg: &Path,
        encoder: &str,
        preset: &Launcher,
        req: PlayRequest,
        out: &Path,
    ) -> Result<(f64, String)> {
        let ctx = &mut self.ctx;
        let r = &mut self.renderer;
        ctx.session = Some(Session::new(PlayMode::Solo, vec![preset.clone()]));
        // Textured note skins bake on worker threads: wait for them.
        let skin = ctx.store.settings().gameplay.noteskin_for(1).to_string();
        let t = Instant::now();
        loop {
            ctx.skins.update(&ctx.store, &[], r);
            let loading = matches!(
                ctx.skins.status(&skin),
                crate::skins::SkinStatus::Loading | crate::skins::SkinStatus::Unknown
            );
            if !loading || t.elapsed() > Duration::from_secs(60) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let meta = ctx.library.songs[req.song].clone();
        let chart = req.charts[0];
        let mut screen = GameplayScreen::new(ctx, r, req)?;
        screen.clear_visual_offset();
        // Decode the song.
        let t = Instant::now();
        while !screen.started() {
            if !matches!(screen.update(ctx, &[], r), Next::Stay) {
                screen.leave(ctx, r);
                bail!(
                    "{}: {}",
                    meta.summary.title,
                    ctx.notice
                        .as_ref()
                        .map_or("the song can't be played".to_string(), |n| n.detail.clone())
                );
            }
            if t.elapsed() > Duration::from_secs(120) {
                bail!("{}: the song took too long to load", meta.summary.title);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let timing = Timing {
            start: capture_start(meta.sample_start, meta.length, self.opts.seconds),
            fps: self.opts.fps,
            seconds: self.opts.seconds,
        };
        screen.capture_from(ctx, timing.song_time(0), r);

        let enc = Encode {
            encoder: encoder.to_string(),
            fps: timing.fps,
            seconds: timing.seconds,
            size: self.opts.size,
            audio: meta.music.clone().map(|m| (m, timing.start)),
            out: out.to_path_buf(),
        };
        let mut child = stepcraft_pack_optimizer::ffmpeg::command(ffmpeg)
            .args(enc.args())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("starting {}", ffmpeg.display()))?;
        let mut stdin = child.stdin.take().context("ffmpeg stdin")?;
        let dt = 1.0 / f64::from(timing.fps);
        let mut write_error = None;
        let t = Instant::now();
        for i in 0..timing.total_frames() {
            ctx.dt = dt;
            ctx.now += dt;
            if !matches!(screen.update(ctx, &[], r), Next::Stay) {
                break; // the song ended before the video's end
            }
            let keep = timing.recorded(i);
            if keep {
                r.request_screenshot();
            }
            {
                let mut frame = r.begin_frame();
                screen.draw(ctx, &mut frame);
                frame.end().context("drawing a frame")?;
            }
            if keep {
                let img = r.take_screenshot().context("reading a frame back")?;
                if let Err(e) = stdin.write_all(&img.data) {
                    write_error = Some(e);
                    break;
                }
            }
            ctx.audio.advance(dt);
        }
        drop(stdin);
        screen.leave(ctx, r);
        let res = child.wait_with_output().context("waiting for ffmpeg")?;
        if !res.status.success() || write_error.is_some() {
            bail!(
                "ffmpeg failed encoding {}: {}{}",
                out.display(),
                String::from_utf8_lossy(&res.stderr).trim(),
                write_error.map(|e| format!(" ({e})")).unwrap_or_default()
            );
        }
        log::info!(
            "coinops: {} frames in {:.1} s",
            timing.total_frames(),
            t.elapsed().as_secs_f64()
        );
        let label = meta
            .summary
            .charts
            .iter()
            .find(|c| c.index == chart)
            .map(|c| format!("{} {}", c.difficulty.as_str(), c.meter))
            .unwrap_or_default();
        Ok((timing.start, label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(parse_size("1280x720").unwrap(), [1280, 720]);
        assert_eq!(parse_size(" 1920X1080 ").unwrap(), [1920, 1080]);
        assert_eq!(parse_size("640x360").unwrap(), [640, 360]);
        assert!(parse_size("1281x720").is_err(), "odd");
        assert!(parse_size("1280x1080").is_err(), "not 16:9");
        assert!(parse_size("3840x2160").is_err(), "bigger than the canvas");
        assert!(parse_size("720p").is_err());
    }

    #[test]
    fn file_names() {
        assert_eq!(file_stem("C450"), "STEPcraft C450");
        assert_eq!(file_stem("Lee: 1/2"), "STEPcraft Lee_ 1_2");
        assert_eq!(file_stem("dots..."), "STEPcraft dots");
        assert_eq!(file_stem(" "), "STEPcraft");
    }

    #[test]
    fn start_point() {
        assert_eq!(capture_start(45.0, 120.0, 30.0), 45.0);
        assert_eq!(capture_start(100.0, 120.0, 30.0), 90.0, "room for 30 s");
        assert_eq!(capture_start(0.0, 120.0, 30.0), 0.0);
        assert_eq!(capture_start(10.0, 20.0, 30.0), 0.0, "short song");
        assert_eq!(capture_start(-3.0, 120.0, 30.0), 0.0);
    }

    #[test]
    fn frame_timing() {
        let t = Timing {
            start: 40.0,
            fps: 30,
            seconds: 30.0,
        };
        assert_eq!(t.preroll_frames(), 60);
        assert_eq!(t.recorded_frames(), 900);
        assert_eq!(t.total_frames(), 960);
        assert_eq!(t.song_time(0), 38.0);
        assert!(!t.recorded(59));
        assert!(t.recorded(60));
        assert_eq!(t.song_time(60), 40.0);
        assert!((t.song_time(959) - (40.0 + 899.0 / 30.0)).abs() < 1e-9);
        let t60 = Timing { fps: 60, ..t };
        assert_eq!(t60.recorded_frames(), 1800);
        assert!((t60.song_time(121) - (40.0 + 1.0 / 60.0)).abs() < 1e-9);
    }

    #[test]
    fn encode_arguments() {
        let e = Encode {
            encoder: "libx264".into(),
            fps: 30,
            seconds: 30.0,
            size: [1920, 1080],
            audio: Some((PathBuf::from("song.ogg"), 42.5)),
            out: PathBuf::from("out/STEPcraft C450.mp4"),
        };
        let a = e.args().join(" ");
        assert!(
            a.contains("-f rawvideo -pix_fmt rgba -video_size 1920x1080 -framerate 30 -i pipe:0"),
            "{a}"
        );
        assert!(a.contains("-ss 42.500 -t 30.000 -i song.ogg"), "{a}");
        assert!(a.contains("-map 0:v:0 -map 1:a:0?"), "{a}");
        assert!(
            a.contains("-vf format=yuv420p -c:v libx264 -preset medium -crf 20"),
            "{a}"
        );
        assert!(a.contains("-c:a aac"), "{a}");
        assert!(a.contains("afade=t=out:st=28.500:d=1.5"), "{a}");
        assert!(
            a.ends_with("-t 30.000 -movflags +faststart out/STEPcraft C450.mp4"),
            "{a}"
        );

        let e = Encode {
            encoder: "h264_mf".into(),
            fps: 60,
            size: [1280, 720],
            audio: None,
            ..e
        };
        let a = e.args().join(" ");
        assert!(
            !a.contains("-ss") && !a.contains("aac") && !a.contains("1:a"),
            "{a}"
        );
        assert!(
            a.contains("-vf scale=1280:720:flags=lanczos,format=yuv420p"),
            "{a}"
        );
        assert!(a.contains("-c:v h264_mf -b:v 12M"), "{a}");
    }

    #[test]
    fn song_pick_is_stable_and_in_range() {
        let dir = tempfile::tempdir().unwrap();
        crate::testsong::write_test_songs(dir.path()).unwrap();
        let lib = SongLibrary::scan_with(
            &[dir.path().to_path_buf()],
            None,
            crate::library::ScanOptions::default(),
        );
        assert!(!lib.songs.is_empty());
        let l = Launcher::new("C450", stepcraft_config::SpeedMod::C(450), 1, 2, 99);
        let a = pick_song(&lib, &l, None).unwrap();
        assert_eq!(
            pick_song(&lib, &l, None).unwrap(),
            a,
            "same pick every time"
        );
        let m = &lib.songs[a.song];
        let c = m
            .summary
            .charts
            .iter()
            .find(|c| c.index == a.charts[0])
            .unwrap();
        assert!((1..=99).contains(&c.meter));
        // By id or title.
        let id = m.summary.id.clone();
        assert_eq!(pick_song(&lib, &l, Some(&id)).unwrap().song, a.song);
        assert!(pick_song(&lib, &l, Some("no such song at all")).is_none());
    }
}
