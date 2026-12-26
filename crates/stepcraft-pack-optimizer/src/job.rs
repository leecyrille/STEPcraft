//! Background optimisation jobs for the game's Settings screen and the MCP
//! server: one job at a time on a worker thread, with live progress,
//! cancel, and a non-destructive finish.
//!
//! A job writes its copy next to the pack, in a hidden folder that song
//! scans skip:
//!
//! ```text
//! Songs/My Pack                                   the original, untouched
//! Songs/.stepcraft-optimizer/My Pack              the optimised copy
//! Songs/.stepcraft-optimizer/My Pack.running      heartbeat while encoding
//! ```
//!
//! When it finishes the user picks one of:
//! - **Use the optimised copy** ([`Manager::apply`]): the original moves to
//!   `Songs/.stepcraft-originals/<date>/My Pack` (kept as a backup) and the
//!   copy takes its place. Both are renames on the same drive, so this is
//!   instant, and a failure puts the original back.
//! - **Discard** ([`Manager::discard`]): the copy is deleted.
//!
//! A finished copy survives a restart: [`pending`] finds it and
//! [`Manager::adopt`] picks it up again. A copy without a report (the run
//! was interrupted) is deleted by the next run on that pack.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;

use crate::{
    ffmpeg, optimize_with_cancel, AudioMode, Event, Ffmpeg, ImageMode, Kind, Options, Profile,
    Report, Totals, VideoMode,
};

/// Hidden folder (beside the pack) holding optimised copies.
pub const STAGING_DIR: &str = ".stepcraft-optimizer";
/// Hidden folder (beside the pack) holding originals replaced by a copy.
pub const ORIGINALS_DIR: &str = ".stepcraft-originals";
/// The report the optimiser writes into its output.
pub const REPORT_FILE: &str = "stepcraft-optimize-report.json";
const HEARTBEAT_EVERY: Duration = Duration::from_secs(5);
/// A heartbeat older than this means its process is gone.
const HEARTBEAT_STALE: Duration = Duration::from_secs(30);

/// What the user picks: the few choices the Settings screen offers. The
/// rest comes from the low-end profile (the PC profile for AV1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Choices {
    /// Keep, strip (a still image instead), H.264 or AV1.
    pub video: VideoMode,
    /// Images to WebP.
    pub images: bool,
    /// Audio to Opus (with `#OFFSET` correction).
    pub audio: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Choices {
            video: VideoMode::H264,
            images: true,
            audio: true,
        }
    }
}

impl Choices {
    /// Full optimiser options for these choices.
    pub fn options(&self) -> Options {
        let profile = if self.video == VideoMode::Av1 {
            Profile::Pc
        } else {
            Profile::LowEnd
        };
        let mut o = Options::for_profile(profile);
        o.video = self.video;
        o.images = if self.images {
            ImageMode::Webp
        } else {
            ImageMode::Keep
        };
        o.audio = if self.audio {
            AudioMode::Opus
        } else {
            AudioMode::Keep
        };
        o
    }

    /// True if nothing would change.
    pub fn is_noop(&self) -> bool {
        self.video == VideoMode::Keep && !self.images && !self.audio
    }
}

/// Where a job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Encoding.
    Running,
    /// Cancel asked; FFmpeg is being stopped and the copy deleted.
    Cancelling,
    /// Done: the copy is ready and waits for apply or discard.
    Finished,
    /// Stopped by an error; the copy was deleted.
    Failed,
    /// Stopped by the user; the copy was deleted.
    Cancelled,
    /// The copy replaced the original (kept as a backup).
    Applied,
    /// The copy was deleted.
    Discarded,
}

impl Phase {
    /// Encoding or stopping: the worker thread is still busy.
    pub fn is_active(self) -> bool {
        matches!(self, Phase::Running | Phase::Cancelling)
    }

    /// Over, nothing left to decide.
    pub fn is_done(self) -> bool {
        matches!(
            self,
            Phase::Failed | Phase::Cancelled | Phase::Applied | Phase::Discarded
        )
    }
}

/// Bytes so far for one song folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SongProgress {
    /// Song folder relative to the pack ("" for files at the top).
    pub song: String,
    /// Media files done in it.
    pub files: usize,
    pub bytes_before: u64,
    pub bytes_after: u64,
}

/// The result of a finished run.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Outcome {
    /// The whole pack before.
    pub bytes_before: u64,
    /// The whole copy.
    pub bytes_after: u64,
    pub warnings: Vec<String>,
    /// Media files that could not be converted (the original was copied).
    pub failed: usize,
}

impl Outcome {
    pub fn saved(&self) -> u64 {
        self.bytes_before.saturating_sub(self.bytes_after)
    }

    /// From the optimiser's report.
    pub fn from_report(r: &Report) -> Self {
        Outcome {
            bytes_before: r.bytes_before,
            bytes_after: r.bytes_after,
            warnings: r.warnings.clone(),
            failed: r.media.iter().filter(|m| m.action == "failed").count(),
        }
    }

    /// From a report file written by an earlier run.
    fn from_report_json(v: &serde_json::Value) -> Self {
        let n = |k: &str| v[k].as_u64().unwrap_or(0);
        Outcome {
            bytes_before: n("bytes_before"),
            bytes_after: n("bytes_after"),
            warnings: v["warnings"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|w| w.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default(),
            failed: v["media"]
                .as_array()
                .map_or(0, |a| a.iter().filter(|m| m["action"] == "failed").count()),
        }
    }
}

/// A snapshot of the current job.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub id: u64,
    pub phase: Phase,
    /// The pack being optimised.
    pub input: PathBuf,
    /// Where the copy is written.
    pub staging: PathBuf,
    pub choices: Choices,
    /// Media files to convert, and done so far.
    pub files_total: usize,
    pub files_done: usize,
    /// Size of the whole pack.
    pub bytes_total: u64,
    /// Converted media so far: before and after.
    pub media_before: u64,
    pub media_after: u64,
    /// Per song folder, in the order work finished.
    pub songs: Vec<SongProgress>,
    /// The file finished last.
    pub last_file: Option<String>,
    pub elapsed_s: f64,
    pub outcome: Option<Outcome>,
    pub error: Option<String>,
    /// Where the original went after [`Manager::apply`].
    pub backup: Option<PathBuf>,
}

impl Status {
    /// 0..1 by files converted.
    pub fn fraction(&self) -> f32 {
        if self.files_total == 0 {
            return if self.phase == Phase::Running {
                0.0
            } else {
                1.0
            };
        }
        (self.files_done as f32 / self.files_total as f32).clamp(0.0, 1.0)
    }
}

/// What a runner gets: the pack, where to write, the options, the cancel
/// flag and the progress callback.
pub struct RunContext<'a> {
    pub input: &'a Path,
    pub staging: &'a Path,
    pub options: &'a Options,
    pub cancel: &'a Arc<AtomicBool>,
    pub progress: &'a (dyn Fn(&Event) + Sync),
}

/// Does the work of a job. [`ffmpeg_runner`] is the real one; tests pass
/// their own.
pub type Runner = Box<dyn FnOnce(RunContext<'_>) -> Result<Outcome> + Send>;

/// Runs the optimiser with FFmpeg (`ffmpeg`, or found as
/// [`Ffmpeg::locate`] finds it).
pub fn ffmpeg_runner(ffmpeg: Option<PathBuf>) -> Runner {
    Box::new(move |c: RunContext<'_>| {
        let ff = Ffmpeg::locate(ffmpeg.as_deref())?;
        let report = optimize_with_cancel(
            &ff, c.input, c.staging, c.options, true, c.progress, c.cancel,
        )?;
        Ok(Outcome::from_report(&report))
    })
}

/// Where the copy of `input` goes.
pub fn staging_for(input: &Path) -> Result<PathBuf> {
    let (parent, name) = split(input)?;
    Ok(parent.join(STAGING_DIR).join(name))
}

fn heartbeat_for(input: &Path) -> Result<PathBuf> {
    let (parent, name) = split(input)?;
    Ok(parent
        .join(STAGING_DIR)
        .join(format!("{}.running", name.to_string_lossy())))
}

fn split(input: &Path) -> Result<(&Path, &std::ffi::OsStr)> {
    match (input.parent(), input.file_name()) {
        (Some(p), Some(n)) if !p.as_os_str().is_empty() => Ok((p, n)),
        _ => bail!("{} has no parent folder to work in", input.display()),
    }
}

/// True if another run (in this or another process) is writing a copy of
/// `input` right now.
pub fn busy(input: &Path) -> bool {
    heartbeat_for(input)
        .ok()
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| m.modified().ok())
        .and_then(|t| {
            SystemTime::now()
                .duration_since(t)
                .ok()
                .or(Some(Duration::ZERO))
        })
        .is_some_and(|age| age < HEARTBEAT_STALE)
}

/// A finished copy of `input` from an earlier run, waiting for a decision.
pub fn pending(input: &Path) -> Option<(PathBuf, Outcome)> {
    let staging = staging_for(input).ok()?;
    if busy(input) {
        return None;
    }
    let text = std::fs::read(staging.join(REPORT_FILE)).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&text).ok()?;
    Some((staging, Outcome::from_report_json(&v)))
}

/// Replaces `input` with `staging`: the original moves to a dated folder in
/// [`ORIGINALS_DIR`] beside it. Returns where the original went. On failure
/// nothing has changed.
pub fn swap(input: &Path, staging: &Path) -> Result<PathBuf> {
    if !staging.join(REPORT_FILE).is_file() {
        bail!("{} is not a finished optimized copy", staging.display());
    }
    if !input.is_dir() {
        bail!("{} is gone", input.display());
    }
    let (parent, name) = split(input)?;
    let dated = parent.join(ORIGINALS_DIR).join(stamp(SystemTime::now()));
    let mut backup_dir = dated.clone();
    let mut n = 2;
    while backup_dir.join(name).exists() {
        backup_dir = PathBuf::from(format!("{}-{n}", dated.display()));
        n += 1;
    }
    std::fs::create_dir_all(&backup_dir)
        .with_context(|| format!("creating {}", backup_dir.display()))?;
    let backup = backup_dir.join(name);
    std::fs::rename(input, &backup).with_context(|| {
        format!(
            "moving {} aside (is a file in it open in another program?)",
            input.display()
        )
    })?;
    if let Err(e) = std::fs::rename(staging, input) {
        let undo = std::fs::rename(&backup, input);
        let _ = std::fs::remove_dir(&backup_dir);
        return Err(match undo {
            Ok(()) => anyhow!("putting the optimized copy in place: {e}"),
            Err(u) => anyhow!(
                "putting the optimized copy in place: {e}; the original is at {} ({u})",
                backup.display()
            ),
        });
    }
    // The report describes the swap; keep it with the backup, not the pack.
    let _ = std::fs::rename(
        input.join(REPORT_FILE),
        backup_dir.join(format!("{}.{REPORT_FILE}", name.to_string_lossy())),
    );
    let _ = std::fs::remove_dir(parent.join(STAGING_DIR));
    Ok(backup)
}

/// Deletes an optimised copy (only a folder inside [`STAGING_DIR`]).
pub fn remove_staging(staging: &Path) -> Result<()> {
    let root = staging
        .parent()
        .filter(|p| p.file_name().is_some_and(|n| n == STAGING_DIR))
        .ok_or_else(|| anyhow!("{} is not an optimizer copy", staging.display()))?;
    if staging.exists() {
        std::fs::remove_dir_all(staging)
            .with_context(|| format!("deleting {}", staging.display()))?;
    }
    let _ = std::fs::remove_dir(root);
    Ok(())
}

/// `2026-12-18_153012` (UTC) for the originals folder.
fn stamp(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}_{:02}{:02}{:02}",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// A rough guess of a pack's size after optimising, from [`crate::scan`]
/// totals. Real results vary a lot with the source files.
pub fn estimate(totals: &HashMap<Kind, Totals>, choices: &Choices) -> u64 {
    let get = |k: Kind| totals.get(&k).cloned().unwrap_or_default();
    let scale = |b: u64, f: f64| (b as f64 * f) as u64;
    let audio = get(Kind::Audio);
    let video = get(Kind::Video);
    let images = get(Kind::Image);
    let rest = get(Kind::Simfile).bytes_before + get(Kind::Other).bytes_before;
    let a = if choices.audio {
        scale(audio.bytes_before, 0.6)
    } else {
        audio.bytes_before
    };
    let v = match choices.video {
        VideoMode::Keep => video.bytes_before,
        VideoMode::Strip => (video.files as u64 * 150_000).min(video.bytes_before),
        VideoMode::H264 => scale(video.bytes_before, 0.6),
        VideoMode::Av1 => scale(video.bytes_before, 0.35),
    };
    let i = if choices.images {
        scale(images.bytes_before, 0.4)
    } else {
        images.bytes_before
    };
    a + v + i + rest
}

/// A pack under a song root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pack {
    /// The song root it was found in.
    pub root: PathBuf,
    /// The pack folder.
    pub path: PathBuf,
    pub name: String,
    /// Song folders in it.
    pub songs: usize,
}

fn is_simfile(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("sm") || e.eq_ignore_ascii_case("ssc"))
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .filter(|p| {
                    !p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with('.'))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn has_simfile(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().any(|e| is_simfile(&e.path())))
        .unwrap_or(false)
}

/// Packs in song roots, laid out as StepMania's `Songs/<Pack>/<Song>/` (a
/// root may hold `Songs/` and `AdditionalSongs/`, be a `Songs` folder, or be
/// one pack itself), like the game's song scan.
pub fn list_packs(roots: &[PathBuf]) -> Vec<Pack> {
    let mut out: Vec<Pack> = Vec::new();
    for root in roots {
        let songs = root.join("Songs");
        let pack_roots = if songs.is_dir() {
            let mut v = vec![songs];
            let extra = root.join("AdditionalSongs");
            if extra.is_dir() {
                v.push(extra);
            }
            v
        } else {
            vec![root.clone()]
        };
        for packs in pack_roots {
            let dirs = subdirs(&packs);
            let direct = dirs.iter().filter(|d| has_simfile(d)).count();
            let found: Vec<(PathBuf, usize)> = if direct > 0 {
                vec![(packs.clone(), direct)]
            } else {
                dirs.into_iter()
                    .map(|p| {
                        let n = subdirs(&p).iter().filter(|d| has_simfile(d)).count();
                        (p, n)
                    })
                    .filter(|(_, n)| *n > 0)
                    .collect()
            };
            for (path, n) in found {
                if out.iter().any(|p| p.path == path) {
                    continue;
                }
                out.push(Pack {
                    root: root.clone(),
                    name: path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    path,
                    songs: n,
                });
            }
        }
    }
    out
}

struct Job {
    status: Status,
    started: Instant,
    ended: Option<Instant>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Inner {
    next_id: u64,
    job: Option<Job>,
}

impl Inner {
    fn job_mut(&mut self, id: u64) -> Option<&mut Job> {
        self.job.as_mut().filter(|j| j.status.id == id)
    }
}

/// Makes the runner for [`Manager::start`].
pub type RunnerFactory = Arc<dyn Fn() -> Runner + Send + Sync>;

/// Runs one optimisation at a time in the background. Cheap to clone; all
/// clones share the job.
#[derive(Clone, Default)]
pub struct Manager {
    inner: Arc<Mutex<Inner>>,
    /// Runner for [`Manager::start`]; FFmpeg when unset.
    runner: Option<RunnerFactory>,
}

fn lock(m: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn on_event(inner: &Mutex<Inner>, id: u64, e: &Event) {
    let mut g = lock(inner);
    let Some(job) = g.job_mut(id) else { return };
    let s = &mut job.status;
    match e {
        Event::Started {
            media_files, bytes, ..
        } => {
            s.files_total = *media_files;
            s.bytes_total = *bytes;
        }
        Event::Media { done, total, item } => {
            s.files_done = *done;
            s.files_total = *total;
            s.media_before += item.bytes_before;
            s.media_after += item.bytes_after;
            let song = item
                .source
                .rsplit_once('/')
                .map_or(String::new(), |(d, _)| d.to_string());
            match s.songs.iter_mut().find(|p| p.song == song) {
                Some(p) => {
                    p.files += 1;
                    p.bytes_before += item.bytes_before;
                    p.bytes_after += item.bytes_after;
                }
                None => s.songs.push(SongProgress {
                    song,
                    files: 1,
                    bytes_before: item.bytes_before,
                    bytes_after: item.bytes_after,
                }),
            }
            s.last_file = Some(item.source.clone());
        }
        Event::Simfile { item } => s.last_file = Some(item.source.clone()),
        Event::Finished { .. } => {}
    }
}

fn new_status(id: u64, input: PathBuf, staging: PathBuf, choices: Choices, phase: Phase) -> Status {
    Status {
        id,
        phase,
        input,
        staging,
        choices,
        files_total: 0,
        files_done: 0,
        bytes_total: 0,
        media_before: 0,
        media_after: 0,
        songs: Vec::new(),
        last_file: None,
        elapsed_s: 0.0,
        outcome: None,
        error: None,
        backup: None,
    }
}

impl Manager {
    pub fn new() -> Self {
        Self::default()
    }

    /// The current (or last) job, if any.
    pub fn status(&self) -> Option<Status> {
        let g = lock(&self.inner);
        let j = g.job.as_ref()?;
        let mut s = j.status.clone();
        s.elapsed_s = j
            .ended
            .unwrap_or_else(Instant::now)
            .duration_since(j.started)
            .as_secs_f64();
        Some(s)
    }

    /// A manager whose [`start`](Self::start) uses `factory`'s runners
    /// instead of FFmpeg (tests, or a custom FFmpeg path).
    pub fn with_runner(factory: impl Fn() -> Runner + Send + Sync + 'static) -> Self {
        Manager {
            inner: Arc::default(),
            runner: Some(Arc::new(factory)),
        }
    }

    /// Starts optimising `input` with FFmpeg (or this manager's runner).
    pub fn start(&self, input: &Path, choices: Choices) -> Result<Status> {
        let runner = match &self.runner {
            Some(f) => f(),
            None => ffmpeg_runner(None),
        };
        self.start_with(input, choices, runner)
    }

    /// Starts optimising `input` with `runner` doing the work.
    pub fn start_with(&self, input: &Path, choices: Choices, runner: Runner) -> Result<Status> {
        if choices.is_noop() {
            bail!("nothing to do: turn on audio, images or a video option");
        }
        let input = input
            .canonicalize()
            .with_context(|| format!("song folder {}", input.display()))?;
        if !input.is_dir() {
            bail!("{} is not a folder", input.display());
        }
        let staging = staging_for(&input)?;
        let heartbeat = heartbeat_for(&input)?;
        let mut g = lock(&self.inner);
        if let Some(j) = &g.job {
            match j.status.phase {
                p if p.is_active() => bail!(
                    "{} is being optimized; cancel it first",
                    j.status.input.display()
                ),
                Phase::Finished => bail!(
                    "the optimized copy of {} is waiting: use it or discard it first",
                    j.status.input.display()
                ),
                _ => {}
            }
        }
        if busy(&input) {
            bail!(
                "another StepStream is optimizing {} right now",
                input.display()
            );
        }
        if pending(&input).is_some() {
            bail!(
                "a finished optimized copy of {} is waiting at {}: use it or discard it first",
                input.display(),
                staging.display()
            );
        }
        g.next_id += 1;
        let id = g.next_id;
        let cancel = Arc::new(AtomicBool::new(false));
        let status = new_status(id, input.clone(), staging.clone(), choices, Phase::Running);
        let inner = self.inner.clone();
        let flag = cancel.clone();
        let options = choices.options();
        let thread = std::thread::Builder::new()
            .name("pack-optimizer".into())
            .spawn(move || {
                run_job(
                    &inner, id, &input, &staging, &heartbeat, &options, &flag, runner,
                )
            })
            .context("starting the optimizer thread")?;
        g.job = Some(Job {
            status: status.clone(),
            started: Instant::now(),
            ended: None,
            cancel,
            thread: Some(thread),
        });
        Ok(status)
    }

    /// Asks a running job to stop. FFmpeg is killed and the copy deleted;
    /// the phase becomes `cancelled` shortly after.
    pub fn cancel(&self) -> Result<Status> {
        {
            let mut g = lock(&self.inner);
            let j = g
                .job
                .as_mut()
                .ok_or_else(|| anyhow!("no optimization running"))?;
            match j.status.phase {
                Phase::Running => {
                    j.cancel.store(true, Ordering::Relaxed);
                    j.status.phase = Phase::Cancelling;
                }
                Phase::Cancelling => {}
                _ => bail!("no optimization running"),
            }
        }
        self.status().ok_or_else(|| anyhow!("no job"))
    }

    /// Picks up a finished copy of `input` left by an earlier run (or
    /// another process), so it can be applied or discarded.
    pub fn adopt(&self, input: &Path) -> Result<Status> {
        let input = input
            .canonicalize()
            .with_context(|| format!("song folder {}", input.display()))?;
        let (staging, outcome) = pending(&input)
            .ok_or_else(|| anyhow!("no finished optimized copy of {}", input.display()))?;
        let mut g = lock(&self.inner);
        if let Some(j) = &g.job {
            if j.status.phase.is_active() || j.status.phase == Phase::Finished {
                if j.status.input == input && j.status.phase == Phase::Finished {
                    drop(g);
                    return self.status().ok_or_else(|| anyhow!("no job"));
                }
                bail!(
                    "finish with {} first (it is {:?})",
                    j.status.input.display(),
                    j.status.phase
                );
            }
        }
        g.next_id += 1;
        let id = g.next_id;
        let mut status = new_status(id, input, staging, Choices::default(), Phase::Finished);
        status.outcome = Some(outcome);
        let now = Instant::now();
        g.job = Some(Job {
            status,
            started: now,
            ended: Some(now),
            cancel: Arc::new(AtomicBool::new(false)),
            thread: None,
        });
        drop(g);
        self.status().ok_or_else(|| anyhow!("no job"))
    }

    /// Uses the finished copy: the original moves to a dated backup folder
    /// and the copy takes its place.
    pub fn apply(&self) -> Result<Status> {
        let mut g = lock(&self.inner);
        let j = g
            .job
            .as_mut()
            .ok_or_else(|| anyhow!("no optimized copy to use"))?;
        if j.status.phase != Phase::Finished {
            bail!("no finished optimized copy to use");
        }
        let backup = swap(&j.status.input, &j.status.staging)?;
        j.status.backup = Some(backup);
        j.status.phase = Phase::Applied;
        drop(g);
        self.status().ok_or_else(|| anyhow!("no job"))
    }

    /// Deletes the finished copy; the original stays as it was.
    pub fn discard(&self) -> Result<Status> {
        let mut g = lock(&self.inner);
        let j = g
            .job
            .as_mut()
            .ok_or_else(|| anyhow!("no optimized copy to discard"))?;
        if j.status.phase != Phase::Finished {
            bail!("no finished optimized copy to discard");
        }
        remove_staging(&j.status.staging)?;
        j.status.phase = Phase::Discarded;
        drop(g);
        self.status().ok_or_else(|| anyhow!("no job"))
    }

    /// Forgets a job that is over (failed, cancelled, applied, discarded).
    pub fn clear(&self) {
        let mut g = lock(&self.inner);
        if g.job.as_ref().is_some_and(|j| j.status.phase.is_done()) {
            g.job = None;
        }
    }

    /// Waits up to `timeout` for the worker to stop. True if it has.
    pub fn wait(&self, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        loop {
            let active = {
                let mut g = lock(&self.inner);
                match g.job.as_mut() {
                    Some(j) if j.status.phase.is_active() => true,
                    Some(j) => {
                        if let Some(t) = j.thread.take() {
                            let _ = t.join();
                        }
                        false
                    }
                    None => false,
                }
            };
            if !active {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Cancels a running job and waits a little for it (on quit). A
    /// finished copy is kept for next time.
    pub fn shutdown(&self, timeout: Duration) {
        let _ = self.cancel();
        self.wait(timeout);
    }
}

#[allow(clippy::too_many_arguments)]
fn run_job(
    inner: &Arc<Mutex<Inner>>,
    id: u64,
    input: &Path,
    staging: &Path,
    heartbeat: &Path,
    options: &Options,
    cancel: &Arc<AtomicBool>,
    runner: Runner,
) {
    let alive = Arc::new(AtomicBool::new(true));
    let mut beat: Option<JoinHandle<()>> = None;
    let result = (|| -> Result<Outcome> {
        if let Some(root) = staging.parent() {
            std::fs::create_dir_all(root)
                .with_context(|| format!("creating {}", root.display()))?;
        }
        std::fs::write(heartbeat, std::process::id().to_string())
            .with_context(|| format!("writing {}", heartbeat.display()))?;
        let hb = heartbeat.to_path_buf();
        let a = alive.clone();
        beat = Some(std::thread::spawn(move || {
            let mut last = Instant::now();
            while a.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
                if last.elapsed() >= HEARTBEAT_EVERY {
                    last = Instant::now();
                    let _ = std::fs::write(&hb, std::process::id().to_string());
                }
            }
        }));
        // A copy without a report is an interrupted run: start over.
        if staging.exists() {
            std::fs::remove_dir_all(staging)
                .with_context(|| format!("deleting the old copy {}", staging.display()))?;
        }
        std::fs::create_dir_all(staging)
            .with_context(|| format!("creating {}", staging.display()))?;
        let progress = |e: &Event| on_event(inner, id, e);
        runner(RunContext {
            input,
            staging,
            options,
            cancel,
            progress: &progress,
        })
    })();
    alive.store(false, Ordering::Relaxed);
    if let Some(b) = beat {
        let _ = b.join();
    }
    let cancelled = cancel.load(Ordering::Relaxed);
    let (phase, outcome, error) = match result {
        Ok(o) if !cancelled => (Phase::Finished, Some(o), None),
        Ok(_) => (Phase::Cancelled, None, None),
        Err(_) if cancelled => (Phase::Cancelled, None, None),
        Err(e) => (Phase::Failed, None, Some(format!("{e:#}"))),
    };
    let mut error = error;
    if phase != Phase::Finished {
        if let Err(e) = remove_staging(staging) {
            error.get_or_insert_with(|| format!("{e:#}"));
        }
    }
    let _ = std::fs::remove_file(heartbeat);
    if phase != Phase::Finished {
        if let Some(root) = staging.parent() {
            let _ = std::fs::remove_dir(root);
        }
    }
    let mut g = lock(inner);
    if let Some(j) = g.job_mut(id) {
        j.status.phase = phase;
        j.status.outcome = outcome;
        j.status.error = error;
        j.ended = Some(Instant::now());
    }
}

/// True if `err` is a cancel rather than a failure.
pub fn is_cancelled(err: &anyhow::Error) -> bool {
    err.to_string() == ffmpeg::CANCELLED
}

/// A stand-in runner for tests (no FFmpeg): copies every file of the pack,
/// turning `.mp3` into a `.opus` of 40 % the size, reports each one, and
/// writes the report. Sleeps `per_file` after each file so tests can watch
/// progress or cancel.
#[doc(hidden)]
pub fn test_runner(per_file: Duration) -> Runner {
    Box::new(move |c: RunContext<'_>| {
        let mut files = Vec::new();
        crate::walk(c.input, c.input, &mut files)?;
        let media: Vec<&PathBuf> = files
            .iter()
            .filter(|f| crate::classify(f) == Kind::Audio)
            .collect();
        let size = |f: &Path| std::fs::metadata(c.input.join(f)).map_or(0, |m| m.len());
        let total: u64 = files.iter().map(|f| size(f)).sum();
        (c.progress)(&Event::Started {
            media_files: media.len(),
            other_files: files.len() - media.len(),
            bytes: total,
        });
        let mut after = 0;
        let mut done = 0;
        for f in &files {
            if c.cancel.load(Ordering::Relaxed) {
                bail!(ffmpeg::CANCELLED);
            }
            let src = c.input.join(f);
            let dst = c.staging.join(f);
            std::fs::create_dir_all(dst.parent().expect("parent"))?;
            if crate::classify(f) == Kind::Audio {
                let before = size(f);
                let out = (before as f64 * 0.4) as u64;
                std::fs::write(dst.with_extension("opus"), vec![0u8; out as usize])?;
                after += out;
                done += 1;
                let item = crate::Item {
                    source: crate::rel_string(f),
                    kind: Kind::Audio,
                    action: "converted",
                    output: None,
                    bytes_before: before,
                    bytes_after: out,
                    shift_ms: None,
                    shift_confidence: None,
                    note: None,
                };
                (c.progress)(&Event::Media {
                    done,
                    total: media.len(),
                    item: &item,
                });
                std::thread::sleep(per_file);
            } else {
                std::fs::copy(&src, &dst)?;
                after += size(f);
            }
        }
        let outcome = Outcome {
            bytes_before: total,
            bytes_after: after,
            warnings: Vec::new(),
            failed: 0,
        };
        std::fs::write(
            c.staging.join(REPORT_FILE),
            serde_json::to_vec(&serde_json::json!({
                "bytes_before": total, "bytes_after": after, "warnings": [], "media": []
            }))?,
        )?;
        Ok(outcome)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Item;

    fn pack(root: &Path) -> PathBuf {
        let p = root.join("Songs").join("My Pack");
        for s in ["Song A", "Song B"] {
            let d = p.join(s);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("song.sm"), "#TITLE:x;\n#MUSIC:song.mp3;\n").unwrap();
            std::fs::write(d.join("song.mp3"), vec![1u8; 10_000]).unwrap();
            std::fs::write(d.join("bn.png"), vec![2u8; 4_000]).unwrap();
        }
        p
    }

    /// Copies the pack, "converting" .mp3 to a smaller .opus, and reports
    /// each one. With `gate`, waits for it (or a cancel) after the first file.
    fn fake(gate: Option<Arc<AtomicBool>>) -> Runner {
        Box::new(move |c: RunContext<'_>| {
            let mut files = Vec::new();
            for song in ["Song A", "Song B"] {
                files.push(format!("{song}/song.mp3"));
            }
            (c.progress)(&Event::Started {
                media_files: files.len(),
                other_files: 4,
                bytes: 28_000,
            });
            for (k, f) in files.iter().enumerate() {
                let dst = c.staging.join(f).with_extension("opus");
                std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
                std::fs::write(&dst, vec![3u8; 4_000]).unwrap();
                let item = Item {
                    source: f.clone(),
                    kind: Kind::Audio,
                    action: "converted",
                    output: None,
                    bytes_before: 10_000,
                    bytes_after: 4_000,
                    shift_ms: None,
                    shift_confidence: None,
                    note: None,
                };
                (c.progress)(&Event::Media {
                    done: k + 1,
                    total: files.len(),
                    item: &item,
                });
                if let Some(g) = &gate {
                    while !g.load(Ordering::Relaxed) {
                        if c.cancel.load(Ordering::Relaxed) {
                            bail!(ffmpeg::CANCELLED);
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
            std::fs::write(
                c.staging.join(REPORT_FILE),
                r#"{"bytes_before":28000,"bytes_after":16000,"warnings":["w"],"media":[]}"#,
            )
            .unwrap();
            Ok(Outcome {
                bytes_before: 28_000,
                bytes_after: 16_000,
                warnings: vec!["w".into()],
                failed: 0,
            })
        })
    }

    fn wait_for(m: &Manager, phase: Phase) -> Status {
        assert!(m.wait(Duration::from_secs(10)));
        let s = m.status().unwrap();
        assert_eq!(s.phase, phase, "{s:?}");
        s
    }

    #[test]
    fn finish_then_apply_keeps_a_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let input = pack(tmp.path()).canonicalize().unwrap();
        let m = Manager::new();
        let s = m
            .start_with(&input, Choices::default(), fake(None))
            .unwrap();
        assert_eq!(s.phase, Phase::Running);
        assert_eq!(
            s.staging,
            input.parent().unwrap().join(STAGING_DIR).join("My Pack")
        );
        let s = wait_for(&m, Phase::Finished);
        assert_eq!(s.files_done, 2);
        assert_eq!(s.files_total, 2);
        assert_eq!((s.media_before, s.media_after), (20_000, 8_000));
        assert_eq!(s.songs.len(), 2);
        assert_eq!(s.songs[0].song, "Song A");
        assert_eq!(s.outcome.as_ref().unwrap().saved(), 12_000);
        // The original is untouched until apply; no heartbeat left behind.
        assert!(input.join("Song A/song.mp3").is_file());
        assert!(!busy(&input));
        // Starting another job now is refused.
        assert!(m
            .start_with(&input, Choices::default(), fake(None))
            .is_err());

        let s = m.apply().unwrap();
        assert_eq!(s.phase, Phase::Applied);
        let backup = s.backup.unwrap();
        assert!(backup.join("Song A/song.mp3").is_file());
        assert!(backup.starts_with(input.parent().unwrap().join(ORIGINALS_DIR)));
        assert!(input.join("Song A/song.opus").is_file());
        assert!(!input.join("Song A/song.mp3").exists());
        assert!(!input.join(REPORT_FILE).exists());
        assert!(backup
            .parent()
            .unwrap()
            .join(format!("My Pack.{REPORT_FILE}"))
            .is_file());
        assert!(!input.parent().unwrap().join(STAGING_DIR).exists());
        // Applied twice is refused; clear forgets it.
        assert!(m.apply().is_err());
        m.clear();
        assert!(m.status().is_none());
    }

    #[test]
    fn discard_deletes_only_the_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let input = pack(tmp.path());
        let m = Manager::new();
        m.start_with(&input, Choices::default(), fake(None))
            .unwrap();
        let s = wait_for(&m, Phase::Finished);
        assert!(s.staging.join("Song B/song.opus").is_file());
        let s = m.discard().unwrap();
        assert_eq!(s.phase, Phase::Discarded);
        assert!(!s.staging.exists());
        assert!(!input.parent().unwrap().join(STAGING_DIR).exists());
        assert!(input.join("Song B/song.mp3").is_file());
        assert!(m.discard().is_err());
        // A new job can start.
        m.start_with(&input, Choices::default(), fake(None))
            .unwrap();
        wait_for(&m, Phase::Finished);
    }

    #[test]
    fn cancel_stops_and_cleans_up() {
        let tmp = tempfile::tempdir().unwrap();
        let input = pack(tmp.path());
        let m = Manager::new();
        let gate = Arc::new(AtomicBool::new(false));
        m.start_with(&input, Choices::default(), fake(Some(gate)))
            .unwrap();
        // Wait for the first file.
        let t = Instant::now();
        while m.status().unwrap().files_done == 0 {
            assert!(t.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(busy(&input), "heartbeat while running");
        let s = m.status().unwrap();
        assert!(s.fraction() > 0.4 && s.fraction() < 0.6);
        assert_eq!(m.cancel().unwrap().phase, Phase::Cancelling);
        let s = wait_for(&m, Phase::Cancelled);
        assert!(!s.staging.exists());
        assert!(!busy(&input));
        assert!(input.join("Song A/song.mp3").is_file());
        assert!(m.cancel().is_err());
        assert!(m.apply().is_err());
    }

    #[test]
    fn failure_is_reported_and_cleaned_up() {
        let tmp = tempfile::tempdir().unwrap();
        let input = pack(tmp.path());
        let m = Manager::new();
        m.start_with(
            &input,
            Choices::default(),
            Box::new(|c: RunContext<'_>| {
                std::fs::write(c.staging.join("half"), b"x").unwrap();
                bail!("FFmpeg was not found")
            }),
        )
        .unwrap();
        let s = wait_for(&m, Phase::Failed);
        assert!(s.error.unwrap().contains("FFmpeg was not found"));
        assert!(!s.staging.exists());
    }

    #[test]
    fn finished_copy_survives_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let input = pack(tmp.path());
        let first = Manager::new();
        first
            .start_with(&input, Choices::default(), fake(None))
            .unwrap();
        wait_for(&first, Phase::Finished);
        drop(first);
        // A new process: the copy is found and can be used.
        let (staging, outcome) = pending(&input).unwrap();
        assert_eq!(outcome.saved(), 12_000);
        assert_eq!(outcome.warnings, vec!["w".to_string()]);
        let m = Manager::new();
        assert!(m
            .start_with(&input, Choices::default(), fake(None))
            .is_err());
        let s = m.adopt(&input).unwrap();
        assert_eq!(s.phase, Phase::Finished);
        assert_eq!(s.staging, staging.canonicalize().unwrap());
        m.apply().unwrap();
        assert!(input.join("Song A/song.opus").is_file());
        assert!(pending(&input).is_none());
    }

    #[test]
    fn interrupted_copy_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let input = pack(tmp.path());
        let staging = staging_for(&input).unwrap();
        std::fs::create_dir_all(staging.join("junk")).unwrap();
        assert!(pending(&input).is_none());
        let m = Manager::new();
        m.start_with(&input, Choices::default(), fake(None))
            .unwrap();
        let s = wait_for(&m, Phase::Finished);
        assert!(!s.staging.join("junk").exists());
    }

    #[test]
    fn swap_refuses_unfinished_copies_and_rolls_back() {
        let tmp = tempfile::tempdir().unwrap();
        let input = pack(tmp.path());
        let staging = staging_for(&input).unwrap();
        std::fs::create_dir_all(&staging).unwrap();
        assert!(swap(&input, &staging).is_err(), "no report");
        assert!(input.join("Song A/song.mp3").is_file());
        // remove_staging only deletes inside the optimizer folder.
        assert!(remove_staging(&input).is_err());
        assert!(input.is_dir());
        remove_staging(&staging).unwrap();
        assert!(!staging.exists());
    }

    #[test]
    fn manager_runner_factory() {
        let tmp = tempfile::tempdir().unwrap();
        let input = pack(tmp.path());
        let m = Manager::with_runner(|| test_runner(Duration::ZERO));
        m.start(&input, Choices::default()).unwrap();
        let s = wait_for(&m, Phase::Finished);
        assert_eq!(s.files_total, 2);
        assert_eq!(s.media_before, 20_000);
        assert_eq!(s.media_after, 8_000);
        assert!(s.staging.join("Song A/song.opus").is_file());
        assert!(s.staging.join("Song A/bn.png").is_file());
    }

    #[test]
    fn noop_choices_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let input = pack(tmp.path());
        let none = Choices {
            video: VideoMode::Keep,
            images: false,
            audio: false,
        };
        assert!(Manager::new().start_with(&input, none, fake(None)).is_err());
    }

    #[test]
    fn choices_to_options() {
        let o = Choices::default().options();
        assert_eq!(o.video, VideoMode::H264);
        assert_eq!(o.audio, AudioMode::Opus);
        assert_eq!(o.images, ImageMode::Webp);
        let o = Choices {
            video: VideoMode::Av1,
            images: false,
            audio: false,
        }
        .options();
        assert_eq!(o.video_max_height, 1080);
        assert_eq!(o.images, ImageMode::Keep);
        assert_eq!(o.audio, AudioMode::Keep);
    }

    #[test]
    fn stamps_are_dates() {
        assert_eq!(stamp(UNIX_EPOCH), "1970-01-01_000000");
        let t = UNIX_EPOCH + Duration::from_secs(1_798_200_012);
        assert_eq!(stamp(t), "2026-12-25_120012");
    }

    #[test]
    fn packs_and_estimates() {
        let tmp = tempfile::tempdir().unwrap();
        let input = pack(tmp.path());
        // A hidden folder is not a pack.
        std::fs::create_dir_all(input.parent().unwrap().join(".stepcraft-originals/x/P/S"))
            .unwrap();
        let packs = list_packs(&[tmp.path().to_path_buf()]);
        assert_eq!(packs.len(), 1);
        assert_eq!(packs[0].name, "My Pack");
        assert_eq!(packs[0].songs, 2);
        // A root that is one pack.
        let packs = list_packs(std::slice::from_ref(&input));
        assert_eq!(packs.len(), 1);
        assert_eq!(packs[0].path, input);

        let totals = crate::scan(&input).unwrap();
        let all = estimate(&totals, &Choices::default());
        let none = estimate(
            &totals,
            &Choices {
                video: VideoMode::Keep,
                images: false,
                audio: false,
            },
        );
        assert_eq!(none, 28_000 + totals[&Kind::Simfile].bytes_before);
        assert!(all < none);
    }
}
