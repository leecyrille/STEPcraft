//! Song pack optimizer: writes a smaller copy of a StepMania-style song
//! folder (one pack, or a whole Songs folder of packs).
//!
//! - Audio becomes Opus (or Vorbis), and every chart's `#OFFSET` is corrected
//!   by the measured shift so songs stay in sync.
//! - Videos are stripped (leaving a still image in their place) or re-encoded
//!   to H.264 for low-end devices or AV1 for PCs.
//! - Images become WebP.
//! - `.sm` and `.ssc` files are rewritten to point at the new files.
//!
//! The input is never modified: everything goes to a new output folder.
//! FFmpeg does the encoding as an external program (see [`ffmpeg`]).

pub mod ffmpeg;
pub mod job;
pub mod simfile;
pub mod sync;

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{bail, Context, Result};
use serde::Serialize;

pub use ffmpeg::Ffmpeg;
pub use sync::Mp3Reference;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum AudioMode {
    /// Opus: the smallest for its quality. Needs an Opus-capable engine
    /// (StepStream); StepMania 5 cannot play it.
    Opus,
    /// Ogg Vorbis: larger than Opus but plays in StepMania 5 and ITGmania.
    Vorbis,
    /// Leave audio as it is.
    Keep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum VideoMode {
    /// Leave videos as they are.
    Keep,
    /// Delete videos and keep only the audio. Each video is replaced by a
    /// still image taken from it.
    Strip,
    /// H.264: hardware-decoded by the Raspberry Pi 4, Fire TV sticks and
    /// any PC.
    H264,
    /// AV1: the smallest, but only newer PCs decode it in hardware.
    Av1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum ImageMode {
    /// WebP: small, quick to decode, supports transparency.
    Webp,
    /// Leave images as they are.
    Keep,
}

/// Starting points for the settings, by the device the pack is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Profile {
    /// Gaming or recent PC: AV1 video up to 1080p.
    Pc,
    /// Raspberry Pi 4, Fire TV / Android TV sticks, older PCs: H.264 up to
    /// 720p, images up to 1920 px.
    LowEnd,
    /// Smallest possible: no videos (stills only), images up to 1280 px.
    Static,
    /// StepMania 5 / ITGmania compatible: Vorbis audio, H.264 video, and
    /// images left as PNG/JPEG.
    Stepmania,
}

#[derive(Debug, Clone, Serialize)]
pub struct Options {
    pub audio: AudioMode,
    /// Opus bitrate in kbit/s (Vorbis uses an equivalent quality level).
    pub audio_kbps: u32,
    pub video: VideoMode,
    /// Videos taller than this are scaled down.
    pub video_max_height: u32,
    /// Constant-quality value; lower is better and larger. `None` picks a
    /// sensible value for the codec.
    pub video_crf: Option<u32>,
    pub images: ImageMode,
    /// WebP quality, 0 to 100.
    pub image_quality: u32,
    /// Lossless WebP (larger, exact pixels).
    pub image_lossless: bool,
    /// Images wider or taller than this are scaled down.
    pub image_max_dim: Option<u32>,
    /// Correct `#OFFSET` after converting audio.
    pub fix_sync: bool,
    pub mp3_reference: Mp3Reference,
    /// Keep the original image, video or lossy audio when the new file is
    /// not smaller.
    pub keep_if_larger: bool,
    /// Encodes to run at once.
    pub jobs: usize,
}

impl Options {
    pub fn for_profile(p: Profile) -> Self {
        let jobs = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).max(1))
            .unwrap_or(2);
        let base = Options {
            audio: AudioMode::Opus,
            audio_kbps: 128,
            video: VideoMode::H264,
            video_max_height: 720,
            video_crf: None,
            images: ImageMode::Webp,
            image_quality: 85,
            image_lossless: false,
            image_max_dim: Some(1920),
            fix_sync: true,
            mp3_reference: Mp3Reference::Stepmania,
            keep_if_larger: true,
            jobs,
        };
        match p {
            Profile::Pc => Options {
                video: VideoMode::Av1,
                video_max_height: 1080,
                image_max_dim: None,
                ..base
            },
            Profile::LowEnd => base,
            Profile::Static => Options {
                video: VideoMode::Strip,
                audio_kbps: 112,
                image_max_dim: Some(1280),
                ..base
            },
            Profile::Stepmania => Options {
                audio: AudioMode::Vorbis,
                images: ImageMode::Keep,
                ..base
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Audio,
    Video,
    Image,
    Simfile,
    Other,
}

pub fn classify(path: &Path) -> Kind {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mp3" | "ogg" | "oga" | "opus" | "wav" | "flac" | "m4a" | "aac" | "wma" => Kind::Audio,
        "avi" | "mp4" | "m4v" | "mpg" | "mpeg" | "mkv" | "webm" | "wmv" | "flv" | "mov" | "f4v"
        | "ogv" => Kind::Video,
        "png" | "jpg" | "jpeg" | "bmp" | "tga" => Kind::Image,
        "sm" | "ssc" => Kind::Simfile,
        _ => Kind::Other,
    }
}

/// What happened to one media file.
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    /// Path relative to the input folder, with `/` separators.
    pub source: String,
    pub kind: Kind,
    /// `converted`, `stripped`, `kept` or `failed`.
    pub action: &'static str,
    /// Path of the new file relative to the output folder, if renamed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    pub bytes_before: u64,
    pub bytes_after: u64,
    /// Measured audio shift in milliseconds (positive: the new file plays later).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift_confidence: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SimfileItem {
    pub source: String,
    #[serde(flatten)]
    pub stats: simfile::RewriteStats,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset_change_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Totals {
    pub files: usize,
    pub bytes_before: u64,
    pub bytes_after: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub input: PathBuf,
    pub output: PathBuf,
    pub options: Options,
    pub totals: HashMap<Kind, Totals>,
    pub bytes_before: u64,
    pub bytes_after: u64,
    pub media: Vec<Item>,
    pub simfiles: Vec<SimfileItem>,
    pub warnings: Vec<String>,
}

/// Progress events, for a GUI or `--json` output.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum Event<'a> {
    Started {
        media_files: usize,
        other_files: usize,
        bytes: u64,
    },
    Media {
        done: usize,
        total: usize,
        item: &'a Item,
    },
    Simfile {
        item: &'a SimfileItem,
    },
    Finished {
        report: &'a Report,
    },
}

/// Normalises a relative path for case-insensitive lookups.
fn key(rel: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for c in rel.components() {
        match c {
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(s) => parts.push(s.to_string_lossy().to_lowercase()),
            _ => {}
        }
    }
    parts.join("/")
}

fn rel_string(rel: &Path) -> String {
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let ft = e.file_type()?;
        if ft.is_dir() {
            if e.file_name() == ".git" {
                continue;
            }
            walk(root, &path, out)?;
        } else if ft.is_file() {
            out.push(
                path.strip_prefix(root)
                    .expect("walked under root")
                    .to_path_buf(),
            );
        }
    }
    Ok(())
}

/// Text files scanned for media names. `.sm`/`.ssc` are rewritten instead,
/// and readme/licence text is ignored.
fn is_scanned_text(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    classify(path) == Kind::Other && !matches!(ext.as_str(), "txt" | "md" | "pdf" | "url" | "nfo")
}

/// For each media file that some other text file in its song folder names
/// (by file stem followed by a dot, so `kick.wav` also protects `kick.ogg`,
/// which BMS players substitute), returns that text file's name.
fn find_mentioned(input: &Path, files: &[PathBuf]) -> HashMap<PathBuf, String> {
    let simfile_dirs: Vec<&Path> = files
        .iter()
        .filter(|f| classify(f) == Kind::Simfile)
        .filter_map(|f| f.parent())
        .collect();
    // A song folder is the nearest folder holding a simfile; anything else
    // uses its own folder.
    let context = |f: &Path| -> (PathBuf, bool) {
        let parent = f.parent().unwrap_or(Path::new(""));
        match simfile_dirs
            .iter()
            .filter(|d| f.starts_with(d))
            .max_by_key(|d| d.components().count())
        {
            Some(d) => (d.to_path_buf(), true),
            None => (parent.to_path_buf(), false),
        }
    };
    let mut corpora: HashMap<PathBuf, Vec<(String, String)>> = HashMap::new();
    let mut out = HashMap::new();
    for f in files {
        if !matches!(classify(f), Kind::Audio | Kind::Video | Kind::Image) {
            continue;
        }
        let (dir, recursive) = context(f);
        let corpus = corpora.entry(dir.clone()).or_insert_with(|| {
            files
                .iter()
                .filter(|t| is_scanned_text(t))
                .filter(|t| {
                    if recursive {
                        t.starts_with(&dir)
                    } else {
                        t.parent() == Some(dir.as_path())
                    }
                })
                .filter(|t| std::fs::metadata(input.join(t)).is_ok_and(|m| m.len() < 8 << 20))
                .filter_map(|t| {
                    let text = std::fs::read(input.join(t)).ok()?;
                    let name = t.file_name()?.to_string_lossy().into_owned();
                    Some((name, String::from_utf8_lossy(&text).to_lowercase()))
                })
                .collect()
        });
        let stem = f
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let needle = format!("{stem}.");
        if let Some((name, _)) = corpus.iter().find(|(_, text)| text.contains(&needle)) {
            out.insert(f.clone(), name.clone());
        }
    }
    out
}

/// Sprite sheets like `explosion 4x4.png` must keep their pixel size.
fn is_sprite_sheet(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    stem.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
        w.split_once('x').is_some_and(|(a, b)| {
            !a.is_empty()
                && !b.is_empty()
                && a.bytes().all(|c| c.is_ascii_digit())
                && b.bytes().all(|c| c.is_ascii_digit())
        })
    })
}

#[derive(Debug)]
struct Job {
    rel: PathBuf,
    kind: Kind,
    /// Output name for a converted file (same folder).
    target: Option<String>,
    /// Output name for the still image of a stripped video.
    still: Option<String>,
    /// Set when the file must be copied unchanged.
    keep_reason: Option<&'static str>,
    /// The song's music, whose sync shift is measured.
    is_music: bool,
}

/// Finds each simfile's music: its `#MUSIC`, or else the only audio file in
/// its folder (which is what StepMania falls back to).
fn find_music(input: &Path, files: &[PathBuf]) -> HashMap<PathBuf, String> {
    let mut music = HashMap::new();
    for f in files.iter().filter(|f| classify(f) == Kind::Simfile) {
        let dir = f.parent().unwrap_or(Path::new(""));
        let Ok(data) = std::fs::read(input.join(f)) else {
            continue;
        };
        let mut found = false;
        for t in simfile::tags(&data) {
            if data[t.name.clone()].eq_ignore_ascii_case(b"MUSIC") {
                let v = String::from_utf8_lossy(&data[t.value.clone()])
                    .trim()
                    .replace('\\', "/");
                if !v.is_empty() {
                    music.insert(f.clone(), key(&dir.join(v)));
                    found = true;
                    break;
                }
            }
        }
        if !found {
            let audio: Vec<&PathBuf> = files
                .iter()
                .filter(|a| classify(a) == Kind::Audio && a.parent() == Some(dir))
                .collect();
            if audio.len() == 1 {
                music.insert(f.clone(), key(audio[0]));
            }
        }
    }
    music
}

/// Plans an output name that does not collide with anything else in its folder.
fn claim(
    claimed: &mut HashMap<String, ()>,
    dir: &Path,
    stem: &str,
    src_ext: &str,
    ext: &str,
) -> String {
    let mut name = format!("{stem}.{ext}");
    if claimed.contains_key(&key(&dir.join(&name))) {
        name = format!("{stem}-{src_ext}.{ext}");
        let mut n = 2;
        while claimed.contains_key(&key(&dir.join(&name))) {
            name = format!("{stem}-{src_ext}{n}.{ext}");
            n += 1;
        }
    }
    claimed.insert(key(&dir.join(&name)), ());
    name
}

/// Optimises `input` into `output`, calling `progress` as work completes.
pub fn optimize(
    ff: &Ffmpeg,
    input: &Path,
    output: &Path,
    opts: &Options,
    overwrite: bool,
    progress: &(dyn Fn(&Event) + Sync),
) -> Result<Report> {
    let never = Arc::new(AtomicBool::new(false));
    optimize_with_cancel(ff, input, output, opts, overwrite, progress, &never)
}

/// [`optimize`] that stops early once `cancel` is set: running FFmpeg
/// processes are killed and the call fails with [`ffmpeg::CANCELLED`]. The
/// half-written `output` is left for the caller to delete.
pub fn optimize_with_cancel(
    ff: &Ffmpeg,
    input: &Path,
    output: &Path,
    opts: &Options,
    overwrite: bool,
    progress: &(dyn Fn(&Event) + Sync),
    cancel: &Arc<AtomicBool>,
) -> Result<Report> {
    let ff = &ff.clone().with_cancel(cancel.clone());
    let stop = || -> Result<()> {
        if cancel.load(Ordering::Relaxed) {
            bail!(ffmpeg::CANCELLED);
        }
        Ok(())
    };
    let input = input
        .canonicalize()
        .with_context(|| format!("input folder {}", input.display()))?;
    if output.exists() {
        let output_c = output.canonicalize()?;
        if output_c.starts_with(&input) || input.starts_with(&output_c) {
            bail!("the output folder must be outside the input folder");
        }
        if !overwrite && std::fs::read_dir(output)?.next().is_some() {
            bail!(
                "output folder {} is not empty (use --overwrite)",
                output.display()
            );
        }
    } else if let Some(parent) = output.parent() {
        if let Ok(p) = parent.canonicalize() {
            if p.starts_with(&input) {
                bail!("the output folder must be outside the input folder");
            }
        }
    }
    std::fs::create_dir_all(output)?;
    let output = output.canonicalize()?;

    let mut files = Vec::new();
    walk(&input, &input, &mut files)?;

    // Files named by anything other than a .sm/.ssc (Lua, XML, BMS and
    // other chart formats) cannot be renamed safely, so they are kept.
    let protected = find_mentioned(&input, &files);
    let music = find_music(&input, &files);

    // Every file name in the output is claimed up front so conversions never
    // overwrite a file that is being copied.
    let mut claimed: HashMap<String, ()> = HashMap::new();
    let mut jobs = Vec::new();
    let mut others = Vec::new();
    for f in &files {
        let kind = classify(f);
        let converting = match kind {
            Kind::Audio => opts.audio != AudioMode::Keep,
            Kind::Video => opts.video != VideoMode::Keep,
            Kind::Image => opts.images != ImageMode::Keep,
            _ => false,
        };
        let mention = if converting {
            protected.get(f).cloned()
        } else {
            None
        };
        if converting && mention.is_none() {
            jobs.push(f.clone());
        } else {
            claimed.insert(key(f), ());
            others.push((f.clone(), kind, mention));
        }
    }
    let mut planned = Vec::new();
    for rel in jobs {
        let kind = classify(&rel);
        let dir = rel.parent().unwrap_or(Path::new("")).to_path_buf();
        let stem = rel
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let src_ext = rel
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let (target, still) = match kind {
            Kind::Audio => {
                let ext = if opts.audio == AudioMode::Opus {
                    "opus"
                } else {
                    "ogg"
                };
                (Some(claim(&mut claimed, &dir, &stem, &src_ext, ext)), None)
            }
            Kind::Video if opts.video == VideoMode::Strip => (
                None,
                Some(claim(&mut claimed, &dir, &stem, &src_ext, "webp")),
            ),
            Kind::Video => (
                Some(claim(&mut claimed, &dir, &stem, &src_ext, "mp4")),
                None,
            ),
            Kind::Image => (
                Some(claim(&mut claimed, &dir, &stem, &src_ext, "webp")),
                None,
            ),
            _ => unreachable!(),
        };
        let is_music = music.values().any(|m| *m == key(&rel));
        planned.push(Job {
            rel,
            kind,
            target,
            still,
            keep_reason: None,
            is_music,
        });
    }
    // A file kept after all needs its own name too; reserve original names of
    // every job's source so a fallback copy is always possible.
    for j in &planned {
        claimed.insert(key(&j.rel), ());
    }
    // Longest work first keeps all workers busy to the end.
    planned.sort_by_key(|j| match j.kind {
        Kind::Video => 0,
        Kind::Audio => 1,
        _ => 2,
    });

    let size = |rel: &Path| {
        std::fs::metadata(input.join(rel))
            .map(|m| m.len())
            .unwrap_or(0)
    };
    let total_bytes: u64 = files.iter().map(|f| size(f)).sum();
    progress(&Event::Started {
        media_files: planned.len(),
        other_files: others.len(),
        bytes: total_bytes,
    });

    // Copy everything that is not being converted.
    let mut items: Vec<Item> = Vec::new();
    let mut simfiles_to_write = Vec::new();
    for (rel, kind, mention) in &others {
        stop()?;
        if *kind == Kind::Simfile {
            simfiles_to_write.push(rel.clone());
            continue;
        }
        let dst = output.join(rel);
        std::fs::create_dir_all(dst.parent().expect("file has a parent"))?;
        std::fs::copy(input.join(rel), &dst)
            .with_context(|| format!("copying {}", rel.display()))?;
        if matches!(kind, Kind::Audio | Kind::Video | Kind::Image) {
            let b = size(rel);
            items.push(Item {
                source: rel_string(rel),
                kind: *kind,
                action: "kept",
                output: None,
                bytes_before: b,
                bytes_after: b,
                shift_ms: None,
                shift_confidence: None,
                note: mention
                    .as_ref()
                    .map(|m| format!("named in {m}, so it keeps its name")),
            });
        }
    }

    // Encode in parallel.
    let total = planned.len();
    let queue = Mutex::new(planned.into_iter());
    let results: Mutex<Vec<(Job, Item, Option<sync::Shift>)>> = Mutex::new(Vec::new());
    let done = Mutex::new(0usize);
    std::thread::scope(|s| {
        for _ in 0..opts.jobs.max(1) {
            s.spawn(|| loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Some(mut job) = queue.lock().unwrap().next() else {
                    break;
                };
                let (item, shift) = run_job(ff, &input, &output, opts, &mut job);
                let mut d = done.lock().unwrap();
                *d += 1;
                progress(&Event::Media {
                    done: *d,
                    total,
                    item: &item,
                });
                drop(d);
                results.lock().unwrap().push((job, item, shift));
            });
        }
    });
    stop()?;
    let results = results.into_inner().unwrap();

    // Map every source path to what became of it.
    let mut changes: HashMap<String, (simfile::Change, Option<sync::Shift>)> = HashMap::new();
    for (job, item, shift) in &results {
        let change = match item.action {
            "converted" => {
                simfile::Change::Renamed(job.target.clone().expect("converted has target"))
            }
            "stripped" => simfile::Change::Removed {
                still: item.output.as_ref().and(job.still.clone()),
            },
            _ => continue,
        };
        changes.insert(key(&job.rel), (change, *shift));
    }
    items.extend(results.into_iter().map(|r| r.1));
    items.sort_by(|a, b| a.source.cmp(&b.source));

    // Rewrite simfiles.
    let mut warnings = Vec::new();
    let mut simfile_items = Vec::new();
    for rel in simfiles_to_write {
        stop()?;
        let dir = rel.parent().unwrap_or(Path::new("")).to_path_buf();
        let data = std::fs::read(input.join(&rel))?;
        let resolve = |r: &str| key(&dir.join(r.replace('\\', "/")));
        let mut warning = None;
        let lag = match music.get(&rel).and_then(|m| changes.get(m)) {
            Some((_, Some(shift))) if opts.fix_sync => {
                if shift.confidence < 0.6 {
                    warning = Some(format!(
                        "sync not adjusted: measured {:+.1} ms but the match was weak ({:.2}); check this song with the offset tester",
                        shift.lag_s * 1000.0,
                        shift.confidence
                    ));
                    None
                } else if shift.lag_s.abs() < 0.0005 {
                    None
                } else {
                    Some(shift.lag_s)
                }
            }
            _ => None,
        };
        let lookup = |r: &str| changes.get(&resolve(r)).map(|c| c.0.clone());
        let (new, stats) = simfile::rewrite(&data, &lookup, lag);
        let dst = output.join(&rel);
        std::fs::create_dir_all(dst.parent().expect("file has a parent"))?;
        std::fs::write(&dst, &new)?;
        if let Some(w) = &warning {
            warnings.push(format!("{}: {w}", rel_string(&rel)));
        }
        let item = SimfileItem {
            source: rel_string(&rel),
            stats,
            offset_change_ms: lag.map(|l| -l * 1000.0),
            warning,
        };
        progress(&Event::Simfile { item: &item });
        simfile_items.push(item);
    }

    for i in &items {
        if i.action == "failed" {
            warnings.push(format!(
                "{}: {}",
                i.source,
                i.note.clone().unwrap_or_default()
            ));
        }
    }

    let mut totals: HashMap<Kind, Totals> = HashMap::new();
    for i in &items {
        let t = totals.entry(i.kind).or_default();
        t.files += 1;
        t.bytes_before += i.bytes_before;
        t.bytes_after += i.bytes_after;
    }
    let bytes_after = dir_size(&output)?;
    let report = Report {
        input: input.clone(),
        output: output.clone(),
        options: opts.clone(),
        totals,
        bytes_before: total_bytes,
        bytes_after,
        media: items,
        simfiles: simfile_items,
        warnings,
    };
    std::fs::write(
        output.join("stepcraft-optimize-report.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    progress(&Event::Finished { report: &report });
    Ok(report)
}

fn dir_size(dir: &Path) -> Result<u64> {
    let mut files = Vec::new();
    walk(dir, dir, &mut files)?;
    Ok(files
        .iter()
        .filter(|f| {
            f.file_name()
                .is_some_and(|n| n != "stepcraft-optimize-report.json")
        })
        .map(|f| std::fs::metadata(dir.join(f)).map(|m| m.len()).unwrap_or(0))
        .sum())
}

/// Runs one conversion. On any failure the original is copied instead, so
/// the output pack is always complete.
fn run_job(
    ff: &Ffmpeg,
    input: &Path,
    output: &Path,
    opts: &Options,
    job: &mut Job,
) -> (Item, Option<sync::Shift>) {
    let src = input.join(&job.rel);
    let before = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
    let out_dir = output.join(job.rel.parent().unwrap_or(Path::new("")));
    let mut item = Item {
        source: rel_string(&job.rel),
        kind: job.kind,
        action: "converted",
        output: None,
        bytes_before: before,
        bytes_after: before,
        shift_ms: None,
        shift_confidence: None,
        note: None,
    };
    let result = (|| -> Result<Option<sync::Shift>> {
        std::fs::create_dir_all(&out_dir)?;
        match job.kind {
            Kind::Audio => convert_audio(ff, &src, &out_dir, opts, job),
            Kind::Video => convert_video(ff, &src, &out_dir, opts, job).map(|_| None),
            Kind::Image => convert_image(ff, &src, &out_dir, opts, job).map(|_| None),
            _ => unreachable!(),
        }
    })();
    let keep = |item: &mut Item, note: String| -> Option<sync::Shift> {
        if let Err(e) = std::fs::copy(&src, out_dir.join(job.rel.file_name().expect("file"))) {
            item.note = Some(format!("{note}; copying the original also failed: {e}"));
            item.action = "failed";
            item.bytes_after = 0;
        } else {
            item.note = Some(note);
        }
        None
    };
    match result {
        Ok(shift) => {
            if let Some(reason) = job.keep_reason {
                item.action = "kept";
                keep(&mut item, reason.to_string());
                return (item, None);
            }
            let dir_rel = job.rel.parent().unwrap_or(Path::new(""));
            if job.kind == Kind::Video && opts.video == VideoMode::Strip {
                item.action = "stripped";
                item.bytes_after = 0;
                if let Some(still) = &job.still {
                    let p = out_dir.join(still);
                    if p.exists() {
                        item.bytes_after = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                        item.output = Some(rel_string(&dir_rel.join(still)));
                    }
                }
            } else {
                let name = job.target.as_ref().expect("target");
                item.bytes_after = std::fs::metadata(out_dir.join(name))
                    .map(|m| m.len())
                    .unwrap_or(0);
                item.output = Some(rel_string(&dir_rel.join(name)));
            }
            if let Some(s) = shift {
                item.shift_ms = Some((s.lag_s * 1e5).round() / 100.0);
                item.shift_confidence = Some((s.confidence * 1000.0).round() / 1000.0);
            }
            (item, shift)
        }
        Err(e) => {
            item.action = "kept";
            let shift = keep(
                &mut item,
                format!("conversion failed, original kept: {e:#}"),
            );
            if item.action != "failed" {
                item.action = "failed";
            }
            (item, shift)
        }
    }
}

/// Encodes to a temporary name, then renames, so a cancelled run never
/// leaves a truncated file under the final name.
fn encode(ff: &Ffmpeg, args: Vec<std::ffi::OsString>, out: &Path) -> Result<()> {
    let ext = out.extension().unwrap_or_default().to_string_lossy();
    let tmp = out.with_extension(format!("partial.{ext}"));
    let mut a = args;
    a.push(tmp.clone().into_os_string());
    let r = ff.run(a);
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, out)?;
    Ok(())
}

fn os(v: &[&str]) -> Vec<std::ffi::OsString> {
    v.iter().map(Into::into).collect()
}

fn convert_audio(
    ff: &Ffmpeg,
    src: &Path,
    out_dir: &Path,
    opts: &Options,
    job: &mut Job,
) -> Result<Option<sync::Shift>> {
    let info = ff.probe_stream(src, "a")?.context("no audio stream")?;
    let target_codec = if opts.audio == AudioMode::Opus {
        "opus"
    } else {
        "vorbis"
    };
    if info.codec == target_codec || (opts.audio == AudioMode::Vorbis && info.codec == "opus") {
        job.keep_reason = Some("already in the target format");
        return Ok(None);
    }
    let out = out_dir.join(job.target.as_ref().expect("target"));
    let mut args = os(&["-i"]);
    args.push(src.into());
    args.extend(os(&["-map", "0:a:0", "-vn", "-sn", "-map_metadata", "0"]));
    match opts.audio {
        AudioMode::Opus => {
            let enc = ff
                .pick_encoder(&["libopus"])
                .context("this FFmpeg has no libopus")?;
            args.extend(os(&["-c:a", enc, "-ar", "48000", "-vbr", "on"]));
            args.push("-b:a".into());
            args.push(format!("{}k", opts.audio_kbps).into());
        }
        AudioMode::Vorbis => {
            let enc = ff
                .pick_encoder(&["libvorbis"])
                .context("this FFmpeg has no libvorbis")?;
            // Roughly matches the Opus bitrate in perceived quality.
            let q = ((opts.audio_kbps as f64 - 64.0) / 32.0 + 2.0).clamp(0.0, 10.0);
            args.extend(os(&["-c:a", enc, "-q:a"]));
            args.push(format!("{q:.1}").into());
        }
        AudioMode::Keep => unreachable!(),
    }
    encode(ff, args, &out)?;
    let lossless = matches!(info.codec.as_str(), "flac" | "alac") || info.codec.starts_with("pcm_");
    let new_size = std::fs::metadata(&out)?.len();
    if opts.keep_if_larger && !lossless && new_size >= std::fs::metadata(src)?.len() {
        std::fs::remove_file(&out)?;
        job.keep_reason = Some("the converted file was not smaller");
        return Ok(None);
    }
    if !opts.fix_sync || !job.is_music {
        return Ok(None);
    }
    sync::measure(ff, src, &out, info.duration, opts.mp3_reference).map(Some)
}

fn convert_video(
    ff: &Ffmpeg,
    src: &Path,
    out_dir: &Path,
    opts: &Options,
    job: &mut Job,
) -> Result<()> {
    let info = ff.probe_stream(src, "v")?.context("no video stream")?;
    if opts.video == VideoMode::Strip {
        // Take a frame a quarter of the way in (capped at 10 s) as the still.
        if let Some(still) = &job.still {
            let at = info.duration.map(|d| (d * 0.25).min(10.0)).unwrap_or(0.0);
            let mut args = os(&["-ss"]);
            args.push(format!("{at:.2}").into());
            args.extend(os(&["-i"]));
            args.push(src.into());
            args.extend(os(&["-frames:v", "1", "-an"]));
            args.extend(image_args(ff, opts, false)?);
            if encode(ff, args, &out_dir.join(still)).is_err() {
                job.still = None;
            }
        }
        return Ok(());
    }
    let (codec, encoder_prefs): (&str, &[&str]) = match opts.video {
        VideoMode::H264 => ("h264", &["libx264", "h264_nvenc", "h264_qsv"]),
        VideoMode::Av1 => ("av1", &["libsvtav1", "libaom-av1", "librav1e"]),
        _ => unreachable!(),
    };
    let max_h = opts.video_max_height;
    if info.codec == codec && info.height.is_some_and(|h| h <= max_h) {
        job.keep_reason = Some("already in the target format and size");
        return Ok(());
    }
    let enc = ff
        .pick_encoder(encoder_prefs)
        .with_context(|| format!("this FFmpeg has no {codec} encoder"))?;
    let mut args = os(&["-i"]);
    args.push(src.into());
    args.extend(os(&[
        "-map", "0:v:0", "-an", "-sn", "-dn", "-pix_fmt", "yuv420p",
    ]));
    let mut filters = vec![format!("scale=-2:'trunc(min(ih,{max_h})/2)*2'")];
    if info.fps.is_some_and(|f| f > 60.5) {
        filters.push("fps=60".into());
    }
    args.push("-vf".into());
    args.push(filters.join(",").into());
    args.extend(os(&["-c:v", enc]));
    let crf = |default: u32| opts.video_crf.unwrap_or(default).to_string();
    match enc {
        "libx264" => {
            args.extend(os(&["-preset", "slow", "-profile:v", "high", "-crf"]));
            args.push(crf(24).into());
        }
        "libsvtav1" => {
            args.extend(os(&["-preset", "7", "-crf"]));
            args.push(crf(36).into());
        }
        "libaom-av1" => {
            args.extend(os(&["-cpu-used", "6", "-row-mt", "1", "-b:v", "0", "-crf"]));
            args.push(crf(34).into());
        }
        "librav1e" => {
            args.extend(os(&["-speed", "6", "-qp"]));
            args.push(crf(100).into());
        }
        _ => {
            args.extend(os(&["-b:v", "2500k"]));
        }
    }
    args.extend(os(&["-movflags", "+faststart"]));
    let out = out_dir.join(job.target.as_ref().expect("target"));
    encode(ff, args, &out)?;
    if opts.keep_if_larger && std::fs::metadata(&out)?.len() >= std::fs::metadata(src)?.len() {
        std::fs::remove_file(&out)?;
        job.keep_reason = Some("the re-encoded video was not smaller");
    }
    Ok(())
}

fn image_args(ff: &Ffmpeg, opts: &Options, sprite: bool) -> Result<Vec<std::ffi::OsString>> {
    let enc = ff
        .pick_encoder(&["libwebp"])
        .context("this FFmpeg has no libwebp")?;
    let mut args = Vec::new();
    if let (Some(m), false) = (opts.image_max_dim, sprite) {
        args.push("-vf".into());
        args.push(
            format!("scale='min(iw,{m})':'min(ih,{m})':force_original_aspect_ratio=decrease")
                .into(),
        );
    }
    args.extend(os(&["-c:v", enc, "-compression_level", "6"]));
    if opts.image_lossless {
        args.extend(os(&["-lossless", "1", "-quality", "100"]));
    } else {
        args.push("-quality".into());
        args.push(opts.image_quality.to_string().into());
    }
    Ok(args)
}

fn convert_image(
    ff: &Ffmpeg,
    src: &Path,
    out_dir: &Path,
    opts: &Options,
    job: &mut Job,
) -> Result<()> {
    let mut args = os(&["-i"]);
    args.push(src.into());
    args.extend(os(&["-frames:v", "1"]));
    args.extend(image_args(ff, opts, is_sprite_sheet(src))?);
    let out = out_dir.join(job.target.as_ref().expect("target"));
    encode(ff, args, &out)?;
    if opts.keep_if_larger && std::fs::metadata(&out)?.len() >= std::fs::metadata(src)?.len() {
        std::fs::remove_file(&out)?;
        job.keep_reason = Some("the WebP was not smaller");
    }
    Ok(())
}

/// Sizes by kind, for showing what a pack is made of before optimising.
pub fn scan(input: &Path) -> Result<HashMap<Kind, Totals>> {
    let mut files = Vec::new();
    walk(input, input, &mut files)?;
    let mut totals: HashMap<Kind, Totals> = HashMap::new();
    for f in files {
        let t = totals.entry(classify(&f)).or_default();
        t.files += 1;
        t.bytes_before += std::fs::metadata(input.join(&f))?.len();
    }
    Ok(totals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprite_sheets() {
        assert!(is_sprite_sheet(Path::new("explosion 4x4.png")));
        assert!(is_sprite_sheet(Path::new("a (res 64x64).png")));
        assert!(!is_sprite_sheet(Path::new("max-bn.png")));
        assert!(!is_sprite_sheet(Path::new("box.png")));
    }

    #[test]
    fn keys_ignore_case_and_dotdot() {
        assert_eq!(
            key(Path::new("Pack/Song/../Movies/BG.avi")),
            "pack/movies/bg.avi"
        );
    }

    #[test]
    fn claims_avoid_collisions() {
        let mut c = HashMap::new();
        let d = Path::new("p/s");
        assert_eq!(claim(&mut c, d, "bn", "png", "webp"), "bn.webp");
        assert_eq!(claim(&mut c, d, "bn", "jpg", "webp"), "bn-jpg.webp");
        assert_eq!(claim(&mut c, d, "BN", "jpg", "webp"), "BN-jpg2.webp");
    }
}
