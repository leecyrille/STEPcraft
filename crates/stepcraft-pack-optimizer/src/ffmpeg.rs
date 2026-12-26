//! Finding and running the external FFmpeg and FFprobe programs.
//!
//! FFmpeg is run as a separate process and never linked, so StepStream stays
//! MIT-licensed whichever FFmpeg build ships next to it.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};

/// Paths to FFmpeg and FFprobe plus the encoders that build offers.
#[derive(Debug, Clone)]
pub struct Ffmpeg {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    encoders: HashSet<String>,
    /// When set, running FFmpeg processes are killed and new ones refused.
    cancel: Option<Arc<AtomicBool>>,
}

/// The error text of a run stopped by [`Ffmpeg::with_cancel`]'s flag.
pub const CANCELLED: &str = "cancelled";

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(exe(name)))
        .find(|p| p.is_file())
}

/// Builds a command that does not flash a console window on Windows.
pub fn command(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Finds the FFmpeg program in this order: the explicit path,
/// `STEPCRAFT_FFMPEG`, next to the running program (where StepStream bundles
/// it, also in an `ffmpeg` subfolder), then `PATH`. Only looks for the file:
/// nothing is run. The game uses this for video backgrounds and the CoinOps
/// export, the optimizer through [`Ffmpeg::locate`].
pub fn find_ffmpeg(explicit: Option<&Path>) -> Result<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = explicit {
        candidates.push(p.to_path_buf());
    }
    if let Some(p) = std::env::var_os("STEPCRAFT_FFMPEG") {
        candidates.push(PathBuf::from(p));
    }
    if let Ok(me) = std::env::current_exe() {
        if let Some(dir) = me.parent() {
            candidates.push(dir.join(exe("ffmpeg")));
            candidates.push(dir.join("ffmpeg").join(exe("ffmpeg")));
        }
    }
    if let Some(p) = on_path("ffmpeg") {
        candidates.push(p);
    }
    candidates.into_iter().find(|p| p.is_file()).ok_or_else(|| {
        anyhow!(
            "FFmpeg was not found. Put ffmpeg next to StepStream, add it to PATH \
             or set STEPCRAFT_FFMPEG (the optimizer also takes --ffmpeg)"
        )
    })
}

/// The encoders an FFmpeg build offers (`ffmpeg -encoders`), by name.
pub fn list_encoders(ffmpeg: &Path) -> Result<HashSet<String>> {
    let out = command(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("running {}", ffmpeg.display()))?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            let flags = parts.next()?;
            let name = parts.next()?;
            (flags.len() == 6 && !flags.contains('=')).then(|| name.to_string())
        })
        .collect())
}

impl Ffmpeg {
    /// Finds FFmpeg (see [`find_ffmpeg`]) and FFprobe: beside whichever
    /// FFmpeg was found, then on `PATH`.
    pub fn locate(explicit: Option<&Path>) -> Result<Self> {
        let ffmpeg = find_ffmpeg(explicit)?;
        let beside = ffmpeg.with_file_name(exe("ffprobe"));
        let ffprobe = if beside.is_file() {
            beside
        } else {
            on_path("ffprobe")
                .ok_or_else(|| anyhow!("FFprobe was not found next to {}", ffmpeg.display()))?
        };
        let encoders = list_encoders(&ffmpeg)?;
        Ok(Ffmpeg {
            ffmpeg,
            ffprobe,
            encoders,
            cancel: None,
        })
    }

    /// Makes every later run stop (killing FFmpeg) once `flag` is set.
    pub fn with_cancel(mut self, flag: Arc<AtomicBool>) -> Self {
        self.cancel = Some(flag);
        self
    }

    /// True once the cancel flag (if any) is set.
    pub fn cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
    }

    pub fn has_encoder(&self, name: &str) -> bool {
        self.encoders.contains(name)
    }

    /// Picks the first available encoder from a preference list.
    pub fn pick_encoder<'a>(&self, prefs: &[&'a str]) -> Option<&'a str> {
        prefs.iter().copied().find(|e| self.has_encoder(e))
    }

    /// Runs FFmpeg with the given arguments and fails with its error text.
    pub fn run<I, S>(&self, args: I) -> Result<Output>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut cmd = command(&self.ffmpeg);
        cmd.args(["-hide_banner", "-nostdin", "-v", "error", "-y"])
            .args(args)
            .stdin(Stdio::null());
        let out = match &self.cancel {
            None => cmd.output().context("running ffmpeg")?,
            Some(flag) => output_cancellable(cmd, flag)?,
        };
        if !out.status.success() {
            bail!(
                "ffmpeg failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(out)
    }

    /// Describes the first stream of a kind (`a` or `v`) in a file.
    pub fn probe_stream(&self, file: &Path, kind: &str) -> Result<Option<StreamInfo>> {
        if self.cancelled() {
            bail!(CANCELLED);
        }
        let out = command(&self.ffprobe)
            .args(["-v", "error", "-select_streams"])
            .arg(format!("{kind}:0"))
            .args([
                "-show_entries",
                "stream=codec_name,width,height,r_frame_rate,bit_rate:format=duration,bit_rate",
                "-of",
                "json",
            ])
            .arg(file)
            .stdin(Stdio::null())
            .output()
            .context("running ffprobe")?;
        if !out.status.success() {
            bail!(
                "ffprobe failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
        let Some(s) = v["streams"].get(0) else {
            return Ok(None);
        };
        let num = |x: &serde_json::Value| -> Option<f64> {
            x.as_f64()
                .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
        };
        let fps = s["r_frame_rate"].as_str().and_then(|r| {
            let (a, b) = r.split_once('/')?;
            let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
            (b > 0.0).then(|| a / b)
        });
        Ok(Some(StreamInfo {
            codec: s["codec_name"].as_str().unwrap_or("").to_string(),
            width: s["width"].as_u64().map(|w| w as u32),
            height: s["height"].as_u64().map(|h| h as u32),
            fps,
            duration: num(&v["format"]["duration"]),
        }))
    }
}

/// Like [`Command::output`], but polls `flag` and kills the process when it
/// is set. Output pipes are drained on their own threads so a chatty process
/// never blocks.
fn output_cancellable(mut cmd: Command, flag: &AtomicBool) -> Result<Output> {
    if flag.load(Ordering::Relaxed) {
        bail!(CANCELLED);
    }
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running ffmpeg")?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out_t = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err_t = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let status = loop {
        if let Some(s) = child.try_wait().context("waiting for ffmpeg")? {
            break s;
        }
        if flag.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = out_t.join();
            let _ = err_t.join();
            bail!(CANCELLED);
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    Ok(Output {
        status,
        stdout: out_t.join().unwrap_or_default(),
        stderr: err_t.join().unwrap_or_default(),
    })
}

#[derive(Debug, Clone)]
pub struct StreamInfo {
    pub codec: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub duration: Option<f64>,
}
