//! `--record PATH` (hidden): the game window to an H.264 video at 30 fps
//! (or `--record-fps 60`), for showcase captures. Frames are read back from
//! the renderer and piped to FFmpeg (a separate program, found like the pack
//! optimizer finds it). A frame that takes longer than one video frame is
//! repeated, so the video keeps real time.
//!
//! The game's own sound (the mix before the master volume: songs, wheel
//! previews, menu sounds) is written to a WAV beside the video from the
//! first frame on, moved later by the output latency so it lines up with
//! what was on screen, and muxed in as AAC when the recording ends (Lee,
//! Dec 21: the trailer should play the songs).

use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use stepcraft_audio::PcmTap;
use stepcraft_render::Image;

/// The game's mixed output for the recording.
pub struct AudioSource {
    pub tap: PcmTap,
    pub sample_rate: u32,
}

struct AudioWriter {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<std::io::Result<u64>>,
    path: PathBuf,
}

pub struct Recorder {
    path: PathBuf,
    fps: u32,
    child: Option<(Child, ChildStdin)>,
    start: Option<f64>,
    size: [u32; 2],
    written: u64,
    failed: bool,
    audio: Option<AudioSource>,
    writer: Option<AudioWriter>,
}

impl Recorder {
    pub fn new(path: PathBuf, fps: u32, audio: Option<AudioSource>) -> Self {
        Recorder {
            path,
            fps,
            child: None,
            start: None,
            size: [0, 0],
            written: 0,
            failed: false,
            audio,
            writer: None,
        }
    }

    /// `<video>.wav`.
    fn wav_path(&self) -> PathBuf {
        let mut p = self.path.clone().into_os_string();
        p.push(".wav");
        PathBuf::from(p)
    }

    fn start_audio(&mut self) {
        let Some(src) = self.audio.take() else {
            return;
        };
        let path = self.wav_path();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let file = path.clone();
        let thread = std::thread::Builder::new()
            .name("record-audio".into())
            .spawn(move || write_wav(&file, src.tap, src.sample_rate, &flag))
            .ok();
        match thread {
            Some(thread) => self.writer = Some(AudioWriter { stop, thread, path }),
            None => log::warn!("record: no audio thread"),
        }
    }

    /// Frames the video needs by `now` (the first frame counts as 1).
    fn due(&self, now: f64) -> u64 {
        self.start.map_or(1, |s| {
            ((now - s).max(0.0) * f64::from(self.fps)).floor() as u64 + 1
        })
    }

    /// Whether this frame should be read back for the video.
    pub fn wants(&self, now: f64) -> bool {
        !self.failed && self.due(now) > self.written
    }

    /// Adds the frame read back at `now`, repeated as often as the video
    /// needs to catch up.
    pub fn push(&mut self, img: &Image, now: f64) {
        if self.failed {
            return;
        }
        if self.child.is_none() {
            match self.spawn([img.width, img.height]) {
                Ok(c) => {
                    self.child = Some(c);
                    self.start = Some(now);
                    self.size = [img.width, img.height];
                    self.start_audio();
                }
                Err(e) => {
                    log::warn!("record: {e:#}");
                    self.failed = true;
                    return;
                }
            }
        }
        if [img.width, img.height] != self.size {
            return; // the window was resized: keep the first size
        }
        let due = self.due(now);
        let Some((_, stdin)) = self.child.as_mut() else {
            return;
        };
        while self.written < due {
            if let Err(e) = stdin.write_all(&img.data) {
                log::warn!("record: {e}");
                self.failed = true;
                return;
            }
            self.written += 1;
        }
    }

    fn spawn(&self, size: [u32; 2]) -> anyhow::Result<(Child, ChildStdin)> {
        let ffmpeg = stepcraft_pack_optimizer::ffmpeg::find_ffmpeg(None)?;
        let mut child = stepcraft_pack_optimizer::ffmpeg::command(&ffmpeg)
            .args([
                "-y",
                "-loglevel",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
            ])
            .args(["-s", &format!("{}x{}", size[0], size[1])])
            .args(["-framerate", &self.fps.to_string(), "-i", "-", "-an"])
            .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "18"])
            .args(["-pix_fmt", "yuv420p"])
            .arg(&self.path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("no stdin"))?;
        log::info!(
            "recording {}x{} to {}",
            size[0],
            size[1],
            self.path.display()
        );
        Ok((child, stdin))
    }

    /// Closes the video, then muxes the sound into it, `latency` seconds
    /// later (the output latency: the mix reaches the speakers, and the
    /// song clock the picture follows, that much after the tap sees it).
    pub fn finish(self, latency: f64) {
        let audio = self.writer.map(|w| {
            w.stop.store(true, Ordering::Release);
            let r = w.thread.join();
            (w.path, r)
        });
        let mut video_ok = false;
        if let Some((mut child, stdin)) = self.child {
            drop(stdin);
            match child.wait() {
                Ok(s) if s.success() => {
                    video_ok = true;
                    log::info!(
                        "recorded {} frames to {}",
                        self.written,
                        self.path.display()
                    )
                }
                Ok(s) => log::warn!("record: ffmpeg exited with {s}"),
                Err(e) => log::warn!("record: {e}"),
            }
        }
        let Some((wav, result)) = audio else {
            return;
        };
        match result {
            Ok(Ok(frames)) if video_ok && frames > 0 => {
                if let Err(e) = mux(&self.path, &wav, latency) {
                    log::warn!("record: adding sound: {e:#}");
                } else {
                    let _ = std::fs::remove_file(&wav);
                    log::info!("record: sound added ({frames} frames)");
                }
            }
            Ok(Ok(_)) => {}
            Ok(Err(e)) => log::warn!("record: sound: {e}"),
            Err(_) => log::warn!("record: sound thread panicked"),
        }
    }
}

/// Writes the tap to a 32-bit float stereo WAV until `stop`; returns the
/// frames written.
fn write_wav(
    path: &Path,
    mut tap: PcmTap,
    sample_rate: u32,
    stop: &AtomicBool,
) -> std::io::Result<u64> {
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(&wav_header(sample_rate, 0))?;
    let mut buf = Vec::new();
    let mut samples: u64 = 0;
    loop {
        let done = stop.load(Ordering::Acquire);
        buf.clear();
        let n = tap.read(&mut buf) & !1;
        let mut bytes = Vec::with_capacity(n * 4);
        for s in &buf[..n] {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        f.write_all(&bytes)?;
        samples += n as u64;
        if done {
            break;
        }
        // The tap holds ~170 ms; read well inside that.
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut f = f.into_inner().map_err(|e| e.into_error())?;
    f.seek(SeekFrom::Start(0))?;
    f.write_all(&wav_header(sample_rate, samples * 4))?;
    Ok(samples / 2)
}

/// A 44-byte WAV header for IEEE float stereo.
fn wav_header(sample_rate: u32, data_bytes: u64) -> Vec<u8> {
    let data = data_bytes.min(u64::from(u32::MAX - 36)) as u32;
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&sample_rate.to_le_bytes());
    h.extend_from_slice(&(sample_rate * 8).to_le_bytes());
    h.extend_from_slice(&8u16.to_le_bytes());
    h.extend_from_slice(&32u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    h
}

/// Puts `wav` into `video` (AAC), delayed by `latency` seconds.
fn mux(video: &Path, wav: &Path, latency: f64) -> anyhow::Result<()> {
    let ffmpeg = stepcraft_pack_optimizer::ffmpeg::find_ffmpeg(None)?;
    let mut tmp = video.as_os_str().to_owned();
    tmp.push(".mux.mp4");
    let tmp = PathBuf::from(tmp);
    let status = stepcraft_pack_optimizer::ffmpeg::command(&ffmpeg)
        .args(["-y", "-loglevel", "error", "-i"])
        .arg(video)
        .args(["-itsoffset", &format!("{:.3}", latency.clamp(0.0, 0.5))])
        .arg("-i")
        .arg(wav)
        .args(["-map", "0:v", "-map", "1:a", "-c:v", "copy"])
        .args(["-c:a", "aac", "-b:a", "192k", "-shortest"])
        .arg(&tmp)
        .stdout(Stdio::null())
        .status()?;
    anyhow::ensure!(status.success(), "ffmpeg exited with {status}");
    std::fs::rename(&tmp, video)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_is_float_stereo() {
        let h = wav_header(48_000, 800);
        assert_eq!(h.len(), 44);
        assert_eq!(&h[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(h[4..8].try_into().unwrap()), 836);
        assert_eq!(u16::from_le_bytes(h[20..22].try_into().unwrap()), 3);
        assert_eq!(u32::from_le_bytes(h[40..44].try_into().unwrap()), 800);
    }
}
