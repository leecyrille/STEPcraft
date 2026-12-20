//! `--record PATH` (hidden): the game window to an H.264 video at 30 fps,
//! for showcase captures. Frames are read back from the renderer and piped
//! to FFmpeg (a separate program, found like the pack optimizer finds it).
//! A frame that takes longer than 1/30 s is repeated, so the video keeps
//! real time.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};

use stepcraft_render::Image;

const FPS: f64 = 30.0;

pub struct Recorder {
    path: PathBuf,
    child: Option<(Child, ChildStdin)>,
    start: Option<f64>,
    size: [u32; 2],
    written: u64,
    failed: bool,
}

impl Recorder {
    pub fn new(path: PathBuf) -> Self {
        Recorder {
            path,
            child: None,
            start: None,
            size: [0, 0],
            written: 0,
            failed: false,
        }
    }

    /// Frames the video needs by `now` (the first frame counts as 1).
    fn due(&self, now: f64) -> u64 {
        self.start
            .map_or(1, |s| ((now - s).max(0.0) * FPS).floor() as u64 + 1)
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
            .args(["-framerate", "30", "-i", "-", "-an"])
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

    /// Closes the video.
    pub fn finish(self) {
        if let Some((mut child, stdin)) = self.child {
            drop(stdin);
            match child.wait() {
                Ok(s) if s.success() => log::info!(
                    "recorded {} frames to {}",
                    self.written,
                    self.path.display()
                ),
                Ok(s) => log::warn!("record: ffmpeg exited with {s}"),
                Err(e) => log::warn!("record: {e}"),
            }
        }
    }
}
