//! Song background videos (docs/SPEC.md "Backgrounds and visualizer").
//!
//! A song's video is the first `#BGCHANGES` entry naming a video file in its
//! folder, else a `#BACKGROUND` that is a video, else the first video file in
//! the folder (StepMania keeps `song.avi` / `bg.mp4` beside the simfile).
//!
//! FFmpeg decodes it as a separate process (never linked; found like the
//! pack optimizer finds it, see [`stepcraft_pack_optimizer::ffmpeg`]) into
//! raw RGBA frames at [`FRAME_SIZE`] and [`FPS`], already cropped to cover a
//! 16:9 screen and looping for ever. A worker thread reads the frames,
//! darkens them with the background tone map (the same curve as background
//! images, through look-up tables so it is cheap per pixel) and hands them
//! over through a small bounded queue. Each frame the gameplay screen asks
//! for the frame that belongs to the song clock: older frames are dropped,
//! a frame from the future is held back, so the video never drifts from the
//! music. Leaving the screen kills and reaps the process.
//!
//! Missing FFmpeg or a video that won't decode falls back to the song
//! background setting's other choice (image or visualizer), logged once.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result};
use stepcraft_chart::{Song, TimingData};
use stepcraft_render::{Image, Renderer, TextureId};

use crate::background::{linear_to_srgb, srgb_to_linear, ToneMap};

/// Video file extensions StepMania songs use.
pub const VIDEO_EXTS: [&str; 12] = [
    "mp4", "m4v", "avi", "mpg", "mpeg", "mkv", "webm", "mov", "wmv", "flv", "ogv", "f4v",
];

/// Decoded frame size: the High tier's 16:9 background (the 1920x1080
/// canvas scales it up; videos in song packs are rarely sharper).
pub const FRAME_SIZE: [u32; 2] = [1280, 720];

/// Decoded frames per second.
pub const FPS: f64 = 30.0;

/// Frames decoded ahead of the song clock.
const QUEUE: usize = 3;

/// A video starting within this many seconds of the music's start (or of
/// the first frame on screen, when that is later) shows its first frame
/// through the lead-in instead of the fallback for a moment, then a pop.
const HOLD_FIRST: f64 = 1.0;

/// How long a capture waits for a frame before going on without it.
const CAPTURE_WAIT: Duration = Duration::from_secs(5);

/// True if `p` has a video extension.
pub fn is_video(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// A song's background video and where it sits on the song clock.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoSource {
    pub path: PathBuf,
    /// Song time (seconds) of the video's first frame.
    pub start: f64,
    /// Playback rate (`#BGCHANGES`' rate; 1 = normal).
    pub rate: f64,
}

/// The song's background video, if it has one (see the module docs).
/// `timing` places `#BGCHANGES` beats (the song's own timing).
pub fn find_video(dir: &Path, song: &Song, timing: &TimingData) -> Option<VideoSource> {
    let in_dir = |name: &str| -> Option<PathBuf> {
        let name = name.trim();
        if name.is_empty() || name.contains("..") {
            return None;
        }
        let p = dir.join(name);
        p.is_file()
            .then_some(p)
            .or_else(|| crate::library::find_ci(dir, name))
            .filter(|p| is_video(p))
    };
    if let Some((c, path)) = song
        .bg_changes
        .iter()
        .find_map(|c| in_dir(&c.file).map(|p| (c, p)))
    {
        return Some(VideoSource {
            path,
            start: timing.time_at_beat(c.beat),
            rate: c.rate,
        });
    }
    let source = |path| VideoSource {
        path,
        start: 0.0,
        rate: 1.0,
    };
    if let Some(p) = song.background.as_deref().and_then(in_dir) {
        return Some(source(p));
    }
    let mut videos: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_video(p))
        .collect();
    videos.sort();
    videos.into_iter().next().map(source)
}

/// Maps the song clock to decoded frame numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoClock {
    /// Song time of decoded frame 0.
    pub begin: f64,
    /// Song time from which the video is shown (earlier: the fallback).
    pub visible_from: f64,
    pub fps: f64,
}

impl VideoClock {
    /// The clock for `source` when the screen starts at song time
    /// `play_from`, and where FFmpeg must seek to (seconds into the file).
    pub fn plan(source: &VideoSource, play_from: f64, fps: f64) -> (VideoClock, f64) {
        let begin = source.start.max(play_from);
        let seek = ((begin - source.start) * source.rate).max(0.0);
        let visible_from = if source.start <= play_from.max(0.0) + HOLD_FIRST {
            f64::NEG_INFINITY
        } else {
            begin
        };
        (
            VideoClock {
                begin,
                visible_from,
                fps,
            },
            seek,
        )
    }

    /// The frame to show at song time `t` (`None` = not yet).
    pub fn frame_at(&self, t: f64) -> Option<u64> {
        if t < self.visible_from {
            return None;
        }
        // A hair of slack so exact frame times don't round down.
        Some(((t - self.begin).max(0.0) * self.fps + 1e-6).floor() as u64)
    }
}

/// FFmpeg's arguments to decode `source` from `seek` seconds as looping raw
/// RGBA frames of `size`, at `fps`, cropped to cover the frame.
pub fn decode_args(source: &VideoSource, seek: f64, size: [u32; 2], fps: f64) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-v", "error"]
        .map(String::from)
        .to_vec();
    if seek > 0.0 {
        a.extend(["-ss".into(), format!("{seek:.3}")]);
    }
    a.extend(["-stream_loop".into(), "-1".into(), "-i".into()]);
    a.push(source.path.to_string_lossy().into_owned());
    let [w, h] = size;
    let mut vf = Vec::new();
    if (source.rate - 1.0).abs() > 1e-6 {
        vf.push(format!("setpts=PTS/{}", source.rate));
    }
    vf.push(format!("fps={fps}"));
    vf.push(format!(
        "scale={w}:{h}:force_original_aspect_ratio=increase:flags=bilinear"
    ));
    vf.push(format!("crop={w}:{h}"));
    a.extend(
        [
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &vf.join(","),
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ]
        .map(String::from),
    );
    a
}

/// [`ToneMap`] through look-up tables, for whole video frames: the same
/// curve as background images to within a step of 8-bit rounding.
pub struct FastToneMap {
    identity: bool,
    /// sRGB byte -> crushed linear value.
    decode: [f32; 256],
    saturation: f32,
    exposure: f32,
    /// sqrt(linear) in 4096 steps -> sRGB byte (fine steps in the shadows).
    encode: Vec<u8>,
}

impl FastToneMap {
    const STEPS: usize = 4096;

    pub fn new(tm: ToneMap) -> Self {
        let mut decode = [0.0f32; 256];
        for (i, d) in decode.iter_mut().enumerate() {
            let c = srgb_to_linear(i as f32 / 255.0);
            *d = ((c - tm.black).max(0.0) / (1.0 - tm.black)).powf(tm.gamma);
        }
        let encode = (0..Self::STEPS)
            .map(|i| {
                let s = i as f32 / (Self::STEPS - 1) as f32;
                (linear_to_srgb(s * s) * 255.0 + 0.5) as u8
            })
            .collect();
        FastToneMap {
            identity: tm.exposure >= 1.0 && tm.black == 0.0,
            decode,
            saturation: tm.saturation,
            exposure: tm.exposure,
            encode,
        }
    }

    /// For a preset's background brightness (0-1).
    pub fn for_brightness(b: f32) -> Self {
        Self::new(ToneMap::for_brightness(b))
    }

    /// Maps 8-bit sRGB RGBA pixels in place (alpha untouched).
    pub fn apply(&self, data: &mut [u8]) {
        if self.identity {
            return;
        }
        let top = (Self::STEPS - 1) as f32;
        for px in data.chunks_exact_mut(4) {
            let c = [
                self.decode[px[0] as usize],
                self.decode[px[1] as usize],
                self.decode[px[2] as usize],
            ];
            let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            for k in 0..3 {
                let v = ((l + (c[k] - l) * self.saturation).max(0.0) * self.exposure).min(1.0);
                px[k] = self.encode[(v.sqrt() * top + 0.5) as usize];
            }
        }
    }
}

/// Logged once per run: FFmpeg missing.
static NO_FFMPEG_LOGGED: AtomicBool = AtomicBool::new(false);

/// FFmpeg, looked up once per run.
fn ffmpeg_path() -> Option<PathBuf> {
    static FOUND: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| stepcraft_pack_optimizer::ffmpeg::find_ffmpeg(None).ok())
        .clone()
}

enum Msg {
    Frame(u64, Vec<u8>),
    /// The stream ended (FFmpeg exited or the pipe broke) with its error text.
    End(String),
}

/// A playing background video (see the module docs).
pub struct VideoPlayer {
    child: Option<Child>,
    rx: Option<Receiver<Msg>>,
    recycle: Sender<Vec<u8>>,
    thread: Option<JoinHandle<()>>,
    wanted: Arc<AtomicU64>,
    clock: VideoClock,
    /// A decoded frame for later than now.
    pending: Option<(u64, Vec<u8>)>,
    shown: Option<u64>,
    texture: Option<TextureId>,
    visible: bool,
    failed: bool,
    /// Block for the wanted frame (offline captures).
    wait: bool,
    name: String,
}

impl VideoPlayer {
    /// Starts decoding `source` for a screen starting at song time
    /// `play_from`, darkened for `brightness`. `wait` makes [`update`]
    /// block until the frame for the clock arrives (offline captures, whose
    /// clock doesn't follow real time). Fails without FFmpeg (logged once
    /// per run) or when FFmpeg can't start.
    ///
    /// [`update`]: Self::update
    pub fn start(
        source: &VideoSource,
        play_from: f64,
        brightness: f32,
        wait: bool,
    ) -> Result<Self> {
        let Some(ffmpeg) = ffmpeg_path() else {
            if !NO_FFMPEG_LOGGED.swap(true, Ordering::Relaxed) {
                log::warn!(
                    "video backgrounds: FFmpeg not found (put ffmpeg next to StepStream, on \
                     PATH, or set STEPCRAFT_FFMPEG); showing the fallback background"
                );
            }
            anyhow::bail!("FFmpeg not found");
        };
        let (clock, seek) = VideoClock::plan(source, play_from, FPS);
        let args = decode_args(source, seek, FRAME_SIZE, FPS);
        let mut child = stepcraft_pack_optimizer::ffmpeg::command(&ffmpeg)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("starting {}", ffmpeg.display()))?;
        let mut stdout = child.stdout.take().context("ffmpeg stdout")?;
        let mut stderr = child.stderr.take().context("ffmpeg stderr")?;
        // Keep the tail of FFmpeg's messages without ever letting the pipe
        // fill up (a full pipe would stall the decoder).
        let errors = Arc::new(Mutex::new(String::new()));
        {
            let errors = Arc::clone(&errors);
            std::thread::Builder::new()
                .name("stepcraft-video-log".into())
                .spawn(move || {
                    let mut buf = [0u8; 1024];
                    while let Ok(n) = stderr.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        let mut e = errors.lock().unwrap();
                        e.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if e.len() > 2000 {
                            let cut = e.len() - 1000;
                            let cut = (cut..e.len()).find(|&i| e.is_char_boundary(i)).unwrap_or(0);
                            e.drain(..cut);
                        }
                    }
                })
                .context("video log thread")?;
        }
        let (tx, rx): (SyncSender<Msg>, Receiver<Msg>) = mpsc::sync_channel(QUEUE);
        let (recycle, recycled) = mpsc::channel::<Vec<u8>>();
        let wanted = Arc::new(AtomicU64::new(0));
        let tone = FastToneMap::for_brightness(brightness);
        let frame_bytes = (FRAME_SIZE[0] * FRAME_SIZE[1] * 4) as usize;
        let thread = {
            let wanted = Arc::clone(&wanted);
            std::thread::Builder::new()
                .name("stepcraft-video".into())
                .spawn(move || {
                    let mut index = 0u64;
                    let mut skipped = false;
                    loop {
                        let mut buf = recycled
                            .try_recv()
                            .unwrap_or_else(|_| vec![0u8; frame_bytes]);
                        buf.resize(frame_bytes, 0);
                        if stdout.read_exact(&mut buf).is_err() {
                            // Give the log thread a moment to collect the error.
                            std::thread::sleep(Duration::from_millis(50));
                            let e = errors.lock().unwrap().trim().to_string();
                            let _ = tx.send(Msg::End(e));
                            return;
                        }
                        let i = index;
                        index += 1;
                        // Behind the clock: drop every other frame (no tone
                        // map) so a slow machine catches up instead of lagging.
                        if !wait && i + 1 < wanted.load(Ordering::Relaxed) && !skipped {
                            skipped = true;
                            continue;
                        }
                        skipped = false;
                        tone.apply(&mut buf);
                        if tx.send(Msg::Frame(i, buf)).is_err() {
                            return; // the player is gone
                        }
                    }
                })
                .context("video thread")?
        };
        let name = source
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        log::info!("video background {name} from {:.2} s", clock.begin);
        Ok(VideoPlayer {
            child: Some(child),
            rx: Some(rx),
            recycle,
            thread: Some(thread),
            wanted,
            clock,
            pending: None,
            shown: None,
            texture: None,
            visible: false,
            failed: false,
            wait,
            name,
        })
    }

    /// Brings the texture up to song time `t`: drops late frames, holds
    /// early ones, uploads the newest one due.
    pub fn update(&mut self, t: f64, renderer: &mut Renderer) {
        let Some(want) = self.clock.frame_at(t) else {
            self.visible = false;
            return;
        };
        self.wanted.store(want, Ordering::Relaxed);
        let mut latest: Option<(u64, Vec<u8>)> = None;
        loop {
            let next = match self.pending.take() {
                Some(f) => Some(f),
                None => self.receive(want, latest.as_ref().map(|l| l.0)),
            };
            let Some((i, buf)) = next else { break };
            if i > want {
                self.pending = Some((i, buf));
                break;
            }
            if let Some((_, old)) = latest.replace((i, buf)) {
                let _ = self.recycle.send(old);
            }
        }
        if let Some((i, buf)) = latest {
            match self.texture {
                Some(tex) => {
                    renderer.write_texture_pixels(tex, &buf);
                }
                None => {
                    self.texture = Some(renderer.create_texture(&Image {
                        width: FRAME_SIZE[0],
                        height: FRAME_SIZE[1],
                        data: buf.clone(),
                    }));
                }
            }
            self.shown = Some(i);
            let _ = self.recycle.send(buf);
        }
        self.visible = self.shown.is_some();
    }

    /// The next decoded frame, if one is ready (or, when capturing, once
    /// it is, while the newest frame so far is older than `want`).
    fn receive(&mut self, want: u64, newest: Option<u64>) -> Option<(u64, Vec<u8>)> {
        let rx = self.rx.as_ref()?;
        let have = newest.or(self.shown).is_some_and(|n| n >= want);
        let msg = if self.wait && !have {
            match rx.recv_timeout(CAPTURE_WAIT) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => return None,
                Err(RecvTimeoutError::Disconnected) => {
                    self.end(String::new());
                    return None;
                }
            }
        } else {
            match rx.try_recv() {
                Ok(m) => m,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    self.end(String::new());
                    return None;
                }
            }
        };
        match msg {
            Msg::Frame(i, buf) => Some((i, buf)),
            Msg::End(e) => {
                self.end(e);
                None
            }
        }
    }

    fn end(&mut self, error: String) {
        self.rx = None;
        if self.shown.is_none() {
            self.failed = true;
            let why = if error.is_empty() {
                "FFmpeg produced no frames".to_string()
            } else {
                error
            };
            log::warn!(
                "video background {}: can't decode ({why}); showing the fallback",
                self.name
            );
        } else {
            // Looping input never ends by itself: the last frame stays.
            log::warn!("video background {} stopped early: {error}", self.name);
        }
    }

    /// The video can't be shown at all (use the fallback for good).
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// The frame to draw now, if the video is on screen.
    pub fn texture(&self) -> Option<TextureId> {
        self.texture.filter(|_| self.visible)
    }

    /// Stops FFmpeg, reaps it and frees the texture.
    pub fn stop(mut self, renderer: &mut Renderer) {
        if let Some(t) = self.texture.take() {
            renderer.free_texture(t);
        }
        self.shutdown();
    }

    fn shutdown(&mut self) {
        // Unblock the reader first (a full queue), then end the process so
        // its pipe closes, then reap both.
        self.rx = None;
        self.pending = None;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(start: f64, rate: f64) -> VideoSource {
        VideoSource {
            path: PathBuf::from("bg.mp4"),
            start,
            rate,
        }
    }

    #[test]
    fn video_extensions() {
        assert!(is_video(Path::new("a/Song.AVI")));
        assert!(is_video(Path::new("x.mp4")));
        assert!(!is_video(Path::new("bg.png")));
        assert!(!is_video(Path::new("noext")));
    }

    #[test]
    fn clock_maps_song_time_to_frames() {
        // Video at song time 0, screen starting at the -2 s lead-in: frame 0
        // is held through the lead-in, then 30 frames a second.
        let (c, seek) = VideoClock::plan(&src(0.0, 1.0), -2.0, 30.0);
        assert_eq!(seek, 0.0);
        assert_eq!(c.frame_at(-2.0), Some(0));
        assert_eq!(c.frame_at(0.0), Some(0));
        assert_eq!(c.frame_at(1.0 / 30.0), Some(1));
        assert_eq!(c.frame_at(0.999), Some(29));
        assert_eq!(c.frame_at(10.0), Some(300));
        // A #BGCHANGES video at 20 s: the fallback until then.
        let (c, seek) = VideoClock::plan(&src(20.0, 1.0), -2.0, 30.0);
        assert_eq!(seek, 0.0);
        assert_eq!(c.frame_at(19.9), None);
        assert_eq!(c.frame_at(20.0), Some(0));
        assert_eq!(c.frame_at(21.0), Some(30));
        // Starting mid-video (a capture from 40 s): seek into the file.
        let (c, seek) = VideoClock::plan(&src(1.5, 1.0), 40.0, 30.0);
        assert!((seek - 38.5).abs() < 1e-9);
        assert_eq!(c.frame_at(40.0), Some(0));
        assert_eq!(c.frame_at(41.0), Some(30));
        // Half rate: the file advances half as fast as the song.
        let (_, seek) = VideoClock::plan(&src(0.0, 0.5), 10.0, 30.0);
        assert!((seek - 5.0).abs() < 1e-9);
    }

    #[test]
    fn decode_arguments() {
        let a = decode_args(&src(0.0, 1.0), 0.0, [1280, 720], 30.0);
        let s = a.join(" ");
        assert!(!s.contains("-ss"), "{s}");
        assert!(s.contains("-stream_loop -1 -i bg.mp4"), "{s}");
        assert!(s.contains(
            "fps=30,scale=1280:720:force_original_aspect_ratio=increase:flags=bilinear,crop=1280:720"
        ));
        assert!(s.ends_with("-pix_fmt rgba -f rawvideo pipe:1"), "{s}");
        let a = decode_args(&src(0.0, 2.0), 12.5, [640, 360], 30.0);
        let s = a.join(" ");
        assert!(s.contains("-ss 12.500 -stream_loop -1"), "{s}");
        assert!(s.contains("-vf setpts=PTS/2,fps=30,scale=640:360"), "{s}");
    }

    #[test]
    fn fast_tone_map_matches_the_image_curve() {
        for b in [0.0, 0.2, 0.5, 0.8, 1.0] {
            let mut px: Vec<u8> = (0..=255u8)
                .flat_map(|v| [v, v / 2, 255 - v, 255, v, v, v, 200, 30, v, 90, 255])
                .collect();
            let mut slow = px.clone();
            ToneMap::for_brightness(b).apply_rgba8(&mut slow);
            FastToneMap::for_brightness(b).apply(&mut px);
            for (i, (a, s)) in px.iter().zip(&slow).enumerate() {
                assert!(
                    (i32::from(*a) - i32::from(*s)).abs() <= 2,
                    "brightness {b} byte {i}: {a} vs {s}"
                );
            }
        }
    }

    #[test]
    fn finds_the_song_video() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::write(d.join("bg.png"), b"x").unwrap();
        std::fs::write(d.join("Intro.AVI"), b"x").unwrap();
        std::fs::write(d.join("zz.mp4"), b"x").unwrap();
        let mut song = stepcraft_chart::parse_sm("#TITLE:t;\n#BPMS:0=120;\n#OFFSET:0;\n").unwrap();
        let timing = song.timing.clone();
        // A folder video only.
        let v = find_video(d, &song, &timing).unwrap();
        assert_eq!(v.path.file_name().unwrap(), "Intro.AVI");
        assert_eq!((v.start, v.rate), (0.0, 1.0));
        // #BACKGROUND naming a video (any case) wins over the folder scan.
        song.background = Some("ZZ.mp4".into());
        assert_eq!(
            find_video(d, &song, &timing)
                .unwrap()
                .path
                .file_name()
                .unwrap(),
            "zz.mp4"
        );
        // An image background isn't a video.
        song.background = Some("bg.png".into());
        assert_eq!(
            find_video(d, &song, &timing)
                .unwrap()
                .path
                .file_name()
                .unwrap(),
            "Intro.AVI"
        );
        // #BGCHANGES: the first entry that is a video file, at its beat.
        song.bg_changes =
            stepcraft_chart::parse_bg_changes("0=missing.mp4=1,8=-nosongbg-=1,16=zz.mp4=1.5");
        let v = find_video(d, &song, &timing).unwrap();
        assert_eq!(v.path.file_name().unwrap(), "zz.mp4");
        assert!((v.start - 8.0).abs() < 1e-9, "beat 16 at 120 BPM");
        assert_eq!(v.rate, 1.5);
        // No video at all.
        let empty = tempfile::tempdir().unwrap();
        song.bg_changes.clear();
        assert_eq!(find_video(empty.path(), &song, &timing), None);
    }

    /// Decodes a real clip with FFmpeg (skipped without FFmpeg or a GPU
    /// adapter): frames follow the clock, a broken file fails cleanly.
    #[test]
    fn plays_and_fails_with_ffmpeg() {
        let Some(ffmpeg) = ffmpeg_path() else {
            eprintln!("skipping: no ffmpeg");
            return;
        };
        let mut r = match Renderer::new_headless(stepcraft_render::RenderConfig {
            canvas: [64, 36],
            ..Default::default()
        }) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skipping: {e}");
                return;
            }
        };
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mp4");
        let ok = stepcraft_pack_optimizer::ffmpeg::command(&ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("color=c=red:s=160x90:d=1:r=30")
            .args(["-pix_fmt", "yuv420p"])
            .arg(&clip)
            .status()
            .unwrap()
            .success();
        assert!(ok, "making the test clip");
        let source = VideoSource {
            path: clip,
            start: 0.0,
            rate: 1.0,
        };
        let mut v = VideoPlayer::start(&source, -2.0, 1.0, true).unwrap();
        assert_eq!(v.texture(), None);
        v.update(-1.0, &mut r);
        assert!(v.texture().is_some(), "first frame held in the lead-in");
        // Looping past the clip's 1 s end.
        v.update(2.5, &mut r);
        assert_eq!(v.shown, Some(75), "2.5 s at 30 fps");
        assert!(!v.failed());
        v.stop(&mut r);

        let bad = dir.path().join("bad.mp4");
        std::fs::write(&bad, b"not a video").unwrap();
        let source = VideoSource {
            path: bad,
            start: 0.0,
            rate: 1.0,
        };
        let mut v = VideoPlayer::start(&source, 0.0, 0.5, true).unwrap();
        v.update(0.0, &mut r);
        assert!(v.failed());
        assert_eq!(v.texture(), None);
        v.stop(&mut r);
    }
}
