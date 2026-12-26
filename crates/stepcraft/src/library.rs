//! The song library: scanning song roots with an on-disk cache so later boots
//! open the wheel instantly.
//!
//! Layout is StepMania's (see [`song_dirs`]): `<root>/<Pack>/<Song>/`, or
//! `<root>/Songs/<Pack>/<Song>/` when the root is a game folder. A song's id
//! is `<Pack>/<Song>` (folder names with `/`), the same whichever way the
//! root was given; the profile uses these ids. The cache (`song-cache.json` in the config dir) keeps a small
//! [`SongMeta`] per simfile keyed by path, size and mtime; only changed or new
//! simfiles are parsed again. Full charts are loaded when a song is played.
//!
//! Several song roots may hold the same song (a local folder plus a Dropbox
//! or Google Drive copy, or a pack copied twice). Such duplicates are shown
//! once, the copy from the earliest root winning: two simfiles are the same
//! song when their content hashes match ([`simfile_hash`]: SHA-256 with CRLF
//! turned into LF, cached), or else when pack, title, artist and every
//! chart's style, difficulty and meter match.
//!
//! Music: `#MUSIC` is looked up in the song folder (any letter case); when
//! it is missing or names a file that isn't there, the first audio file in
//! the folder is used, as StepMania does. That is checked on every scan
//! (cached songs too), so adding or removing an audio file is noticed.
//! Songs with no playable audio are counted, logged once per scan and, with
//! [`ScanOptions::hide_without_audio`] (`library.hide_songs_without_audio`),
//! left off the wheel.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use stepcraft_chart::{find_simfile, load_song_file, DisplayBpm, Song};
use stepcraft_config::Profile;
use stepcraft_gameplay::{Collection, Library, SongSummary};

use crate::songart::{self, StepStats};

/// Bump when [`SongMeta`] changes shape.
const CACHE_VERSION: u32 = 6;
/// Cache file name inside the config directory.
pub const CACHE_FILE: &str = "song-cache.json";

/// What the wheel needs about a song, without its note data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongMeta {
    pub summary: SongSummary,
    pub subtitle: String,
    /// Absolute song folder.
    pub dir: PathBuf,
    /// Absolute simfile path.
    pub file: PathBuf,
    /// Absolute music path: the simfile's `#MUSIC`, else the first audio
    /// file in the folder; `None` if the song has no playable audio.
    pub music: Option<PathBuf>,
    /// The simfile's `#MUSIC` as written (to look again on later scans).
    #[serde(default)]
    pub music_name: Option<String>,
    pub background: Option<PathBuf>,
    /// The simfile's `#BANNER`, else an image named or shaped like a banner
    /// (ZIv downloads name it after the song and often leave `#BANNER`
    /// empty).
    pub banner: Option<PathBuf>,
    /// Square cover art (an image named like "jacket"): the wheel's last
    /// stand-in for a banner, after the background.
    #[serde(default)]
    pub jacket: Option<PathBuf>,
    /// Wheel row colour: average of the banner's left edge (sRGB).
    pub row_color: Option<[u8; 3]>,
    /// Title colour on that row, picked for WCAG AA contrast.
    pub text_color: Option<[u8; 3]>,
    /// Whether the music has words in it (`Song::lyrics`); `None`: unknown.
    #[serde(default)]
    pub lyrics: Option<bool>,
    pub sample_start: f64,
    pub sample_length: f64,
    /// Display BPM range (min, max).
    pub bpm: (f64, f64),
    /// Seconds from the song start to the last note of the longest chart.
    pub length: f64,
    /// Step counts per simfile chart (indexed like `Song::charts`).
    pub stats: Vec<StepStats>,
    /// Steps hash per simfile chart ([`stepcraft_chart::ChartHashes::steps`]):
    /// which bests are of the steps as they are now. A cache from before it
    /// was kept has none; the next scan reads those simfiles again.
    #[serde(default)]
    pub steps: Vec<String>,
    /// [`simfile_hash`] of the simfile (finds duplicates across song roots).
    #[serde(default)]
    pub hash: String,
    /// [`stepcraft_chart::rating::ALGORITHM_VERSION`] the charts' ratings
    /// were made with; a different one re-reads the simfile on the next scan
    /// (the wheel keeps the old ratings until then).
    #[serde(default)]
    pub rating_version: u32,
}

/// Which songs the game may play in the menus when it picks one itself
/// (docs/SPEC.md "Lyrics and menu music").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuPick {
    /// Only songs marked as having no lyrics.
    Instrumental,
    /// Songs nobody has marked, too.
    Unmarked,
}

impl MenuPick {
    /// For a pick out of `lyrics` ([`SongMeta::lyrics`] of the playable songs
    /// there are to choose from): songs without lyrics when there are any.
    pub fn among(lyrics: impl IntoIterator<Item = Option<bool>>) -> Self {
        if lyrics.into_iter().any(|l| l == Some(false)) {
            Self::Instrumental
        } else {
            Self::Unmarked
        }
    }

    /// Never a song marked as having lyrics.
    pub fn allows(self, lyrics: Option<bool>) -> bool {
        match self {
            Self::Instrumental => lyrics == Some(false),
            Self::Unmarked => lyrics != Some(true),
        }
    }
}

impl SongMeta {
    /// Builds the metadata for a parsed song.
    pub fn from_song(id: &str, pack: &str, dir: &Path, file: &Path, song: &Song) -> Self {
        let asset = |name: &Option<String>| -> Option<PathBuf> {
            let n = name.as_deref()?.trim();
            if n.is_empty() {
                return None;
            }
            let p = dir.join(n);
            p.is_file().then_some(p).or_else(|| find_ci(dir, n))
        };
        let banner = asset(&song.banner).or_else(|| songart::find_banner(dir));
        // A video named by #BACKGROUND plays in gameplay (see `video`); the
        // image fallback still looks for a picture.
        let background = asset(&song.background)
            .filter(|p| !crate::video::is_video(p))
            .or_else(|| songart::find_background(dir, banner.as_deref()));
        let colors = banner.as_deref().and_then(songart::banner_colors);
        let length = song
            .charts
            .iter()
            .filter_map(|c| {
                let last = c
                    .notes
                    .iter()
                    .map(|n| n.end_beat().unwrap_or(n.beat()))
                    .fold(None, |m: Option<f64>, b| Some(m.map_or(b, |m| m.max(b))))?;
                Some(c.timing(song).time_at_beat(last))
            })
            .fold(0.0_f64, f64::max);
        let (lo, hi) = song.timing.bpm_range();
        let bpm = match song.display_bpm {
            DisplayBpm::Single(a) => (a, a),
            DisplayBpm::Range(a, b) => (a.min(b), a.max(b)),
            DisplayBpm::Actual | DisplayBpm::Random => (lo, hi),
        };
        let jacket = songart::find_jacket(dir);
        SongMeta {
            jacket,
            summary: SongSummary::from_song(id, pack, song, false),
            subtitle: song.subtitle.clone(),
            dir: dir.to_path_buf(),
            file: file.to_path_buf(),
            music: resolve_music(dir, song.music.as_deref()),
            music_name: song.music.clone(),
            background,
            banner,
            row_color: colors.map(|c| c.0),
            text_color: colors.map(|c| c.1),
            lyrics: song.lyrics,
            sample_start: song.sample_start,
            sample_length: song.sample_length,
            bpm,
            length,
            stats: song
                .charts
                .iter()
                .map(|c| StepStats::from_notes(&c.notes))
                .collect(),
            steps: stepcraft_chart::hash_song_file(file)
                .unwrap_or_default()
                .into_iter()
                .map(|h| h.steps)
                .collect(),
            hash: simfile_hash(file).unwrap_or_default(),
            rating_version: stepcraft_chart::rating::ALGORITHM_VERSION,
        }
    }

    /// The fallback duplicate key: pack, title and artist (case and outer
    /// spaces ignored) plus every chart's style, difficulty and meter.
    fn fingerprint(&self) -> String {
        let s = &self.summary;
        let norm = |t: &str| t.trim().to_lowercase();
        let mut charts: Vec<String> = s
            .charts
            .iter()
            .map(|c| format!("{:?}/{}/{}", c.style, c.difficulty.as_str(), c.meter))
            .collect();
        charts.sort();
        format!(
            "{}\n{}\n{}\n{}",
            norm(&s.pack),
            norm(&s.title),
            norm(&s.artist),
            charts.join(",")
        )
    }

    /// Step counts of a simfile chart.
    pub fn chart_stats(&self, chart: usize) -> StepStats {
        self.stats.get(chart).copied().unwrap_or_default()
    }

    /// The steps hash of a simfile chart; empty when unknown.
    pub fn chart_steps(&self, chart: usize) -> &str {
        self.steps.get(chart).map_or("", String::as_str)
    }

    /// The steps hashes of the charts a best is saved under by style and
    /// difficulty (a song can have several Edits).
    pub fn steps_on<'a>(
        &'a self,
        style: &'a str,
        difficulty: &'a str,
    ) -> impl Iterator<Item = &'a str> {
        let on = move |c: &&stepcraft_gameplay::ChartSummary| {
            crate::screens::wheel::style_name(c.style) == style
                && c.difficulty.as_str() == difficulty
        };
        let charts = self.summary.charts.iter().filter(on);
        charts
            .map(|c| self.chart_steps(c.index))
            .filter(|s| !s.is_empty())
    }

    /// "1:42" (minutes:seconds), or "-" when unknown.
    pub fn length_label(&self) -> String {
        if self.length <= 0.0 {
            return "-".into();
        }
        let s = self.length.round() as u64;
        format!("{}:{:02}", s / 60, s % 60)
    }

    /// "150" or "120-150".
    pub fn bpm_label(&self) -> String {
        bpm_text(self.bpm)
    }

    /// The BPM as heard at song speed `speed`, after the song's own:
    /// "150 → 120" (just "150" at normal speed).
    pub fn bpm_label_at(&self, speed: f64) -> String {
        let own = self.bpm_label();
        if crate::speed::is_normal(speed) {
            return own;
        }
        let heard = bpm_text((self.bpm.0 * speed, self.bpm.1 * speed));
        format!("{own} \u{2192} {heard}")
    }
}

/// "150" or "120-150".
fn bpm_text((a, b): (f64, f64)) -> String {
    if (a - b).abs() < 0.5 {
        format!("{a:.0}")
    } else {
        format!("{a:.0}-{b:.0}")
    }
}

/// SHA-256 (hex) of a simfile's bytes with CRLF line endings turned into
/// LF, so a copy that only differs in line endings (a Windows sync client, a
/// zip made on another OS) hashes the same.
pub fn simfile_hash(file: &Path) -> std::io::Result<String> {
    let bytes = fs::read(file)?;
    let mut h = Sha256::new();
    let mut rest: &[u8] = &bytes;
    while let Some(i) = rest.windows(2).position(|w| w == b"\r\n") {
        h.update(&rest[..i]);
        rest = &rest[i + 1..]; // keep the '\n'
    }
    h.update(rest);
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Audio file extensions a song's music can have (what the audio engine
/// decodes), for the "first audio file in the folder" fallback.
pub const AUDIO_EXTS: [&str; 10] = [
    "ogg", "oga", "opus", "mp3", "wav", "flac", "m4a", "aac", "aif", "aiff",
];

/// Whether `p` has one of [`AUDIO_EXTS`] (any letter case).
pub fn is_audio_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTS.iter().any(|a| a.eq_ignore_ascii_case(e)))
}

/// A song's music file in `dir`: `name` (the simfile's `#MUSIC`, any letter
/// case), else the first audio file in the folder by name, as StepMania
/// does when `#MUSIC` is missing or wrong. `None`: no playable audio.
pub fn resolve_music(dir: &Path, name: Option<&str>) -> Option<PathBuf> {
    if let Some(n) = name.map(str::trim).filter(|n| !n.is_empty()) {
        let p = dir.join(n);
        if p.is_file() && is_audio_file(&p) {
            return Some(p);
        }
        if let Some(p) = find_ci(dir, n).filter(|p| is_audio_file(p)) {
            return Some(p);
        }
    }
    let mut audio: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_audio_file(p))
        .collect();
    audio.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    audio.into_iter().next()
}

/// Case-insensitive file lookup in `dir` (simfiles from Windows often get
/// the case of their asset names wrong).
/// `name` in `dir`, matched case-insensitively (exact name first).
pub(crate) fn find_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let want = name.to_lowercase();
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_lowercase() == want)
        })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CacheEntry {
    file: PathBuf,
    size: u64,
    mtime_ns: u128,
    meta: SongMeta,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    entries: Vec<CacheEntry>,
}

/// Scan statistics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanStats {
    /// Songs taken from the cache unchanged.
    pub cached: usize,
    /// Simfiles parsed this time.
    pub parsed: usize,
    /// Simfiles that failed to parse.
    pub failed: usize,
    /// Songs hidden because an earlier root (or folder) has the same song.
    pub duplicates: usize,
    /// Songs with no playable audio (hidden or not, see [`ScanOptions`]).
    pub missing_audio: usize,
}

/// How [`SongLibrary::scan_with`] treats what it finds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanOptions {
    /// Leave songs with no playable audio off the wheel
    /// (`library.hide_songs_without_audio`). They still count in
    /// [`ScanStats::missing_audio`] and are kept in
    /// [`SongLibrary::no_audio`]. A copy with audio in a later root is then
    /// shown instead of a silent duplicate.
    pub hide_without_audio: bool,
}

/// What a scan found in one song root (for Settings > Song folders).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RootInfo {
    /// The root as scanned.
    pub path: PathBuf,
    /// False if the folder is missing (unplugged drive, not synced yet).
    pub found: bool,
    /// Songs shown from this root.
    pub songs: usize,
    /// Songs in this root hidden as duplicates of an earlier copy.
    pub duplicates: usize,
    /// Songs in this root with no playable audio.
    pub missing_audio: usize,
}

/// All songs found, in root / path order, duplicates removed.
#[derive(Debug, Clone, Default)]
pub struct SongLibrary {
    pub songs: Vec<SongMeta>,
    pub stats: ScanStats,
    /// One entry per root given to [`SongLibrary::scan`], in order.
    pub roots: Vec<RootInfo>,
    /// Songs left off the wheel because they have no playable audio.
    pub no_audio: Vec<SongMeta>,
}

fn stamp(path: &Path) -> Option<(u64, u128)> {
    let m = fs::metadata(path).ok()?;
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Some((m.len(), mtime))
}

fn sorted_subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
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
    matches!(find_simfile(dir), Ok(Some(_)))
}

fn dir_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A song folder found under a song root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongDir {
    /// The folder holding the pack when packs sit in a group folder of
    /// their own, else empty.
    pub parent: String,
    pub pack: String,
    pub dir: PathBuf,
}

/// Song folders under a song root, in the StepMania / ITGmania / OutFox
/// layout `Songs/<Pack>/<Song>/`. A root may be the game folder (holding
/// `Songs/`, and `AdditionalSongs/` if present) or a `Songs` folder itself
/// (an AdditionalSongFolders-style extra root). A root that is a single
/// pack (song folders directly inside) works too. A folder in place of a
/// pack whose subfolders are packs (`<root>/<Group>/<Pack>/<Song>/`, no
/// songs directly inside) is a group: its packs become subgroups on the
/// wheel (one level deep).
pub fn song_dirs(root: &Path) -> Vec<SongDir> {
    let mut pack_roots: Vec<PathBuf> = Vec::new();
    let songs = root.join("Songs");
    if songs.is_dir() {
        pack_roots.push(songs);
        let extra = root.join("AdditionalSongs");
        if extra.is_dir() {
            pack_roots.push(extra);
        }
    } else {
        pack_roots.push(root.to_path_buf());
    }
    let mut out = Vec::new();
    let songs_in = |out: &mut Vec<SongDir>, parent: &str, pack_dir: &Path| {
        let pack = dir_name(pack_dir);
        for dir in sorted_subdirs(pack_dir) {
            out.push(SongDir {
                parent: parent.to_string(),
                pack: pack.clone(),
                dir,
            });
        }
    };
    for packs in pack_roots {
        let subdirs = sorted_subdirs(&packs);
        // A pack given directly as a root: its subfolders are songs.
        if subdirs.iter().any(|d| has_simfile(d)) {
            let pack = dir_name(&packs);
            out.extend(
                subdirs
                    .into_iter()
                    .filter(|d| has_simfile(d))
                    .map(|dir| SongDir {
                        parent: String::new(),
                        pack: pack.clone(),
                        dir,
                    }),
            );
            continue;
        }
        for pack_dir in subdirs {
            let inner = sorted_subdirs(&pack_dir);
            let is_group = !inner.iter().any(|d| has_simfile(d))
                && inner
                    .iter()
                    .any(|d| sorted_subdirs(d).iter().any(|s| has_simfile(s)));
            if is_group {
                let parent = dir_name(&pack_dir);
                for sub in inner {
                    songs_in(&mut out, &parent, &sub);
                }
            } else {
                songs_in(&mut out, "", &pack_dir);
            }
        }
    }
    out
}

/// Shared with a scan running on another thread: pause / cancel it and read
/// its progress (the "Scanning songs" indicator).
#[derive(Debug, Default)]
pub struct ScanControl {
    /// Hold the scan between songs (set while a song is being played so the
    /// scan can't cause stutter).
    pub paused: AtomicBool,
    /// Stop early; the scan then returns `None`.
    pub cancel: AtomicBool,
    /// Song folders found so far.
    pub found: AtomicUsize,
    /// Simfiles to parse (new or changed since the cache was written).
    pub to_parse: AtomicUsize,
    /// Simfiles parsed so far.
    pub parsed: AtomicUsize,
}

impl ScanControl {
    /// Waits while paused. False if the scan was cancelled.
    fn proceed(&self) -> bool {
        while self.paused.load(Ordering::Relaxed) && !self.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        !self.cancel.load(Ordering::Relaxed)
    }
}

/// How often a running scan reports the songs found so far.
const PARTIAL_EVERY: std::time::Duration = std::time::Duration::from_millis(400);

fn read_cache(cache_path: Option<&Path>) -> Vec<CacheEntry> {
    cache_path
        .and_then(|p| fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<CacheFile>(&b).ok())
        .filter(|c| c.version == CACHE_VERSION)
        .map(|c| c.entries)
        .unwrap_or_default()
}

/// Builds the library from scanned entries (in library order, each with its
/// root index): hides duplicates and, with the option, songs without audio.
/// `quiet` skips the per-song warnings (snapshots taken mid-scan).
fn assemble(
    entries: Vec<(CacheEntry, usize)>,
    mut infos: Vec<RootInfo>,
    mut stats: ScanStats,
    opts: ScanOptions,
    quiet: bool,
) -> SongLibrary {
    // Hide duplicates: the first copy (earliest root, then path order) wins.
    let mut hashes = std::collections::HashSet::new();
    let mut prints = std::collections::HashSet::new();
    let mut songs = Vec::with_capacity(entries.len());
    let mut no_audio = Vec::new();
    for (e, ri) in entries {
        if e.meta.music.is_none() {
            stats.missing_audio += 1;
            infos[ri].missing_audio += 1;
            if !quiet {
                log::warn!(
                    "no playable audio for {} (#MUSIC:{}; no audio file in {}){}",
                    e.meta.file.display(),
                    e.meta.music_name.as_deref().unwrap_or(""),
                    e.meta.dir.display(),
                    if opts.hide_without_audio {
                        ": hidden from the song wheel"
                    } else {
                        ""
                    }
                );
            }
            if opts.hide_without_audio {
                no_audio.push(e.meta);
                continue;
            }
        }
        let new_hash = e.meta.hash.is_empty() || hashes.insert(e.meta.hash.clone());
        let new_print = prints.insert(e.meta.fingerprint());
        if new_hash && new_print {
            infos[ri].songs += 1;
            songs.push(e.meta);
        } else {
            if !quiet {
                log::debug!("duplicate song hidden: {}", e.meta.file.display());
            }
            stats.duplicates += 1;
            infos[ri].duplicates += 1;
        }
    }
    SongLibrary {
        songs,
        stats,
        roots: infos,
        no_audio,
    }
}

impl SongLibrary {
    /// Scans `roots`, reusing `cache_path` entries whose simfile size and
    /// mtime are unchanged, then rewrites the cache. Missing roots are skipped.
    /// Songs without audio stay listed (see [`SongLibrary::scan_with`]).
    pub fn scan(roots: &[PathBuf], cache_path: Option<&Path>) -> Self {
        Self::scan_with(roots, cache_path, ScanOptions::default())
    }

    /// [`SongLibrary::scan`] with options.
    pub fn scan_with(roots: &[PathBuf], cache_path: Option<&Path>, opts: ScanOptions) -> Self {
        Self::scan_progress(
            roots,
            cache_path,
            opts,
            &ScanControl::default(),
            &mut |_| {},
        )
        .unwrap_or_default()
    }

    /// The library as the cache file last saw it, without touching the song
    /// folders (no directory listing, no simfile reads): what the wheel shows
    /// at once while [`SongLibrary::scan_progress`] runs in the background.
    /// Only entries under one of `roots` are kept, in cache order. `None`
    /// when there is no usable cache.
    pub fn from_cache(
        roots: &[PathBuf],
        cache_path: Option<&Path>,
        opts: ScanOptions,
    ) -> Option<Self> {
        let cached = read_cache(cache_path);
        if cached.is_empty() {
            return None;
        }
        let mut infos: Vec<RootInfo> = Vec::new();
        let mut canon: Vec<Option<PathBuf>> = Vec::new();
        for given in roots {
            let c = given.canonicalize().ok();
            infos.push(RootInfo {
                path: given.clone(),
                found: c.is_some(),
                ..RootInfo::default()
            });
            canon.push(c);
        }
        let mut stats = ScanStats::default();
        let entries: Vec<(CacheEntry, usize)> = cached
            .into_iter()
            .filter_map(|e| {
                let ri = canon
                    .iter()
                    .position(|c| c.as_deref().is_some_and(|c| e.file.starts_with(c)))?;
                Some((e, ri))
            })
            .collect();
        stats.cached = entries.len();
        Some(assemble(entries, infos, stats, opts, true))
    }

    /// Takes song `index` off the library (its folder was deleted after the
    /// last scan). Its root's count drops too; the cache is fixed by the
    /// next scan.
    pub fn remove_song(&mut self, index: usize) -> Option<SongMeta> {
        if index >= self.songs.len() {
            return None;
        }
        let meta = self.songs.remove(index);
        if let Some(r) = self.roots.iter_mut().filter(|r| r.songs > 0).find(|r| {
            r.path
                .canonicalize()
                .is_ok_and(|p| meta.file.starts_with(p))
        }) {
            r.songs -= 1;
        }
        Some(meta)
    }

    /// [`SongLibrary::scan_with`], controllable from another thread:
    /// `partial` gets a snapshot of the songs found so far every
    /// [`PARTIAL_EVERY`] while new simfiles are parsed (so a big first scan
    /// fills the wheel as it goes), and `ctl` pauses or cancels it (`None`
    /// when cancelled; the cache is then left as it was).
    pub fn scan_progress(
        roots: &[PathBuf],
        cache_path: Option<&Path>,
        opts: ScanOptions,
        ctl: &ScanControl,
        partial: &mut dyn FnMut(SongLibrary),
    ) -> Option<Self> {
        let mut old: HashMap<PathBuf, CacheEntry> = read_cache(cache_path)
            .into_iter()
            .map(|e| (e.file.clone(), e))
            .collect();
        let mut stats = ScanStats::default();
        let mut seen_dirs = std::collections::HashSet::new();
        // Slots in library order: cached entries now, the rest parsed below.
        let mut slots: Vec<Option<CacheEntry>> = Vec::new();
        // Root index of each slot.
        let mut slot_root: Vec<usize> = Vec::new();
        let mut infos: Vec<RootInfo> = Vec::new();
        // (slot, id, (parent, pack), song folder, simfile, size, mtime)
        #[allow(clippy::type_complexity)]
        let mut todo: Vec<(usize, String, (String, String), PathBuf, PathBuf, u64, u128)> =
            Vec::new();
        for (ri, given) in roots.iter().enumerate() {
            infos.push(RootInfo {
                path: given.clone(),
                ..RootInfo::default()
            });
            if !ctl.proceed() {
                return None;
            }
            let Ok(root) = given.canonicalize() else {
                log::info!("song folder {} not found, skipping", given.display());
                continue;
            };
            infos[ri].found = true;
            for SongDir {
                parent,
                pack,
                dir: song_dir,
            } in song_dirs(&root)
            {
                if !seen_dirs.insert(song_dir.clone()) {
                    continue; // same folder given twice
                }
                if !ctl.proceed() {
                    return None;
                }
                let Ok(Some(file)) = find_simfile(&song_dir) else {
                    continue;
                };
                let Some((size, mtime_ns)) = stamp(&file) else {
                    continue;
                };
                ctl.found.fetch_add(1, Ordering::Relaxed);
                slot_root.push(ri);
                if let Some(mut e) = old.remove(&file) {
                    if e.size == size
                        && e.mtime_ns == mtime_ns
                        && !e.meta.hash.is_empty()
                        && e.meta.steps.len() == e.meta.stats.len()
                        && e.meta.rating_version == stepcraft_chart::rating::ALGORITHM_VERSION
                    {
                        stats.cached += 1;
                        e.meta.summary.parent = parent.clone();
                        // Audio may have been added or removed since the
                        // cache was written (the simfile didn't change):
                        // look again.
                        if !e.meta.music.as_deref().is_some_and(Path::is_file) {
                            e.meta.music = resolve_music(&e.meta.dir, e.meta.music_name.as_deref());
                        }
                        slots.push(Some(e));
                        continue;
                    }
                }
                let id = format!("{pack}/{}", dir_name(&song_dir));
                todo.push((
                    slots.len(),
                    id,
                    (parent, pack),
                    song_dir,
                    file,
                    size,
                    mtime_ns,
                ));
                slots.push(None);
            }
        }
        ctl.to_parse.store(todo.len(), Ordering::Relaxed);
        let snapshot = |slots: &[Option<CacheEntry>], stats: ScanStats, quiet: bool| {
            let entries = slots
                .iter()
                .zip(&slot_root)
                .filter_map(|(e, &ri)| e.clone().map(|e| (e, ri)))
                .collect();
            assemble(entries, infos.clone(), stats, opts, quiet)
        };
        // Parse new and changed simfiles (and read their banners) in
        // parallel, a song at a time per worker so a pause takes effect at
        // once.
        if !todo.is_empty() {
            let threads = std::thread::available_parallelism()
                .map_or(2, |n| n.get())
                .clamp(1, 8)
                .min(todo.len());
            let next = AtomicUsize::new(0);
            let (tx, rx) = std::sync::mpsc::channel::<(usize, Result<CacheEntry, String>)>();
            let mut last_partial = std::time::Instant::now();
            let mut fresh = false;
            let finished = std::thread::scope(|sc| {
                for _ in 0..threads {
                    let tx = tx.clone();
                    let (todo, next) = (&todo, &next);
                    sc.spawn(move || {
                        while ctl.proceed() {
                            let Some((slot, id, (parent, pack), dir, file, size, mtime_ns)) =
                                todo.get(next.fetch_add(1, Ordering::Relaxed))
                            else {
                                break;
                            };
                            let r = load_song_file(file)
                                .map(|song| CacheEntry {
                                    file: file.clone(),
                                    size: *size,
                                    mtime_ns: *mtime_ns,
                                    meta: {
                                        let mut m = SongMeta::from_song(id, pack, dir, file, &song);
                                        m.summary.parent = parent.clone();
                                        m
                                    },
                                })
                                .map_err(|e| format!("skipping {}: {e}", file.display()));
                            if tx.send((*slot, r)).is_err() {
                                break;
                            }
                        }
                    });
                }
                drop(tx);
                loop {
                    match rx.recv_timeout(PARTIAL_EVERY) {
                        Ok((slot, r)) => {
                            ctl.parsed.fetch_add(1, Ordering::Relaxed);
                            match r {
                                Ok(e) => {
                                    stats.parsed += 1;
                                    slots[slot] = Some(e);
                                    fresh = true;
                                }
                                Err(msg) => {
                                    stats.failed += 1;
                                    log::warn!("{msg}");
                                }
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                    if fresh && last_partial.elapsed() >= PARTIAL_EVERY {
                        partial(snapshot(&slots, stats, true));
                        last_partial = std::time::Instant::now();
                        fresh = false;
                    }
                }
                !ctl.cancel.load(Ordering::Relaxed)
            });
            if !finished {
                return None;
            }
        }
        let entries: Vec<CacheEntry> = slots.iter().flatten().cloned().collect();
        if let Some(p) = cache_path {
            let cache = CacheFile {
                version: CACHE_VERSION,
                entries,
            };
            match serde_json::to_vec(&cache) {
                Ok(bytes) => {
                    if let Err(e) = stepcraft_config::atomic_write(p, &bytes) {
                        log::warn!("cannot write song cache {}: {e}", p.display());
                    }
                }
                Err(e) => log::warn!("cannot encode song cache: {e}"),
            }
        }
        Some(snapshot(&slots, stats, false))
    }

    /// Every song's summary, in order, with the charts rated at song speed
    /// `speed` ([`crate::skill::chart_at`]): what the wheel, Up Next and
    /// Nonstop pick from, so 120% is a harder library and 80% an easier one.
    pub fn summaries_at(&self, speed: f64) -> Vec<SongSummary> {
        let mut songs: Vec<SongSummary> = self.songs.iter().map(|m| m.summary.clone()).collect();
        if !crate::speed::is_normal(speed) {
            for c in songs.iter_mut().flat_map(|s| s.charts.iter_mut()) {
                *c = crate::skill::chart_at(c, speed);
            }
        }
        songs
    }

    /// The wheel's view: songs plus favorites, play counts, recent plays and
    /// collections from the profile.
    pub fn wheel_library(&self, profile: &Profile, speed: f64) -> Library {
        let mut recent: Vec<(&String, u64)> = profile
            .songs
            .iter()
            .filter(|(_, s)| s.last_played > 0)
            .map(|(id, s)| (id, s.last_played))
            .collect();
        recent.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        Library {
            songs: self.summaries_at(speed),
            favorites: profile.favorites.iter().cloned().collect(),
            play_counts: profile
                .songs
                .iter()
                .map(|(id, s)| (id.clone(), s.play_count))
                .collect(),
            recently_played: recent.into_iter().map(|(id, _)| id.clone()).collect(),
            collections: profile
                .collections
                .iter()
                .map(|(name, songs)| Collection {
                    name: name.clone(),
                    songs: songs.clone(),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_snapshot_then_background_scan() {
        let dir = tempfile::tempdir().unwrap();
        let songs = dir.path().join("songs");
        crate::testsong::write_test_songs(&songs).unwrap();
        let cache = dir.path().join(CACHE_FILE);
        let roots = vec![songs.clone()];
        let opts = ScanOptions::default();
        // No cache yet: nothing to show at once.
        assert!(SongLibrary::from_cache(&roots, Some(&cache), opts).is_none());
        // A cancelled scan returns nothing and writes no cache.
        let ctl = ScanControl::default();
        ctl.cancel.store(true, Ordering::Relaxed);
        assert!(
            SongLibrary::scan_progress(&roots, Some(&cache), opts, &ctl, &mut |_| {}).is_none()
        );
        assert!(!cache.exists());
        // A full scan counts its progress and fills the cache.
        let ctl = ScanControl::default();
        let full =
            SongLibrary::scan_progress(&roots, Some(&cache), opts, &ctl, &mut |_| {}).unwrap();
        assert!(full.songs.len() >= 2, "{}", full.songs.len());
        assert_eq!(ctl.found.load(Ordering::Relaxed), full.songs.len());
        assert_eq!(ctl.parsed.load(Ordering::Relaxed), full.songs.len());
        // Next start: the cached list matches without reading the folders.
        let quick = SongLibrary::from_cache(&roots, Some(&cache), opts).unwrap();
        let ids = |l: &SongLibrary| {
            l.songs
                .iter()
                .map(|m| m.summary.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&quick), ids(&full));
        // Roots not asked for are left out.
        let other = vec![dir.path().join("elsewhere")];
        assert!(SongLibrary::from_cache(&other, Some(&cache), opts)
            .unwrap()
            .songs
            .is_empty());
        // A song deleted since: removed by hand, then gone after the rescan.
        let mut lib = quick;
        let gone = lib.songs[0].dir.clone();
        std::fs::remove_dir_all(&gone).unwrap();
        let removed = lib.remove_song(0).unwrap();
        assert_eq!(removed.dir, gone);
        assert_eq!(lib.roots[0].songs, full.songs.len() - 1);
        let again = SongLibrary::scan(&roots, Some(&cache));
        assert_eq!(ids(&again), ids(&lib));
    }

    #[test]
    fn scan_uses_cache_and_notices_changes() {
        let dir = tempfile::tempdir().unwrap();
        let songs = dir.path().join("songs");
        crate::testsong::write_test_song(&songs).unwrap();
        let cache = dir.path().join(CACHE_FILE);
        let roots = vec![songs.clone()];

        let a = SongLibrary::scan(&roots, Some(&cache));
        assert_eq!(a.songs.len(), 1);
        assert_eq!(a.stats.parsed, 1);
        let m = &a.songs[0];
        assert_eq!(m.summary.id, "Test/Stepcraft Test");
        assert_eq!(m.summary.pack, "Test");
        assert!(m.music.as_ref().unwrap().is_file());
        assert!(m.background.is_some());
        assert!(m.banner.is_some());
        assert!(m.row_color.is_some() && m.text_color.is_some());
        assert!(m.length > 15.0, "{}", m.length);
        assert!(m.chart_stats(0).taps > 10);
        assert_eq!(m.bpm_label(), "120-150");
        assert_eq!(m.bpm_label_at(1.0), "120-150");
        assert_eq!(m.bpm_label_at(0.8), "120-150 \u{2192} 96-120");

        let b = SongLibrary::scan(&roots, Some(&cache));
        assert_eq!(
            b.stats,
            ScanStats {
                cached: 1,
                parsed: 0,
                failed: 0,
                duplicates: 0,
                missing_audio: 0,
            }
        );
        assert_eq!(b.songs, a.songs);

        // Edit the simfile: parsed again.
        let sm = m.file.clone();
        let text = fs::read_to_string(&sm).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&sm, text.replace("#TITLE:", "#TITLE:New ")).unwrap();
        let c = SongLibrary::scan(&roots, Some(&cache));
        assert_eq!(c.stats.parsed, 1);
        assert!(c.songs[0].summary.title.starts_with("New "));
    }

    /// A folder of packs is a group: its packs keep their names and ids,
    /// and remember the group as their parent.
    #[test]
    fn a_folder_of_packs_is_a_group() {
        let dir = tempfile::tempdir().unwrap();
        let mk = |p: &Path| {
            fs::create_dir_all(p).unwrap();
            let title = p.file_name().unwrap().to_string_lossy();
            fs::write(
                p.join("x.ssc"),
                format!("#TITLE:{title};\n#NOTES:dance-single::Easy:3::1000;"),
            )
            .unwrap();
        };
        let root = dir.path().join("Songs");
        mk(&root.join("Plain").join("Song 1"));
        mk(&root.join("Contests").join("Contest 2019").join("Song 2"));
        mk(&root.join("Contests").join("Contest 2020").join("Song 3"));
        fs::create_dir_all(root.join("Contests").join("Empty 2021")).unwrap();
        let got: Vec<(String, String, String)> = song_dirs(&root)
            .into_iter()
            .map(|d| {
                let name = d.dir.file_name().unwrap().to_string_lossy().into_owned();
                (d.parent, d.pack, name)
            })
            .collect();
        let t = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        assert_eq!(
            got,
            [
                t("Contests", "Contest 2019", "Song 2"),
                t("Contests", "Contest 2020", "Song 3"),
                t("", "Plain", "Song 1"),
            ]
        );
        let lib = SongLibrary::scan(&[root], None);
        let s3 = lib
            .songs
            .iter()
            .find(|m| m.summary.title == "Song 3")
            .unwrap();
        assert_eq!(s3.summary.id, "Contest 2020/Song 3");
        assert_eq!(s3.summary.parent, "Contests");
    }

    /// StepMania / ITGmania / OutFox layouts all give the same `Pack/Song` ids.
    #[test]
    fn stepmania_folder_layouts() {
        let dir = tempfile::tempdir().unwrap();
        // Distinct titles, or they'd be hidden as duplicates of each other.
        let mk = |p: &Path| {
            fs::create_dir_all(p).unwrap();
            let title = p.file_name().unwrap().to_string_lossy();
            fs::write(
                p.join("x.ssc"),
                format!("#TITLE:{title};\n#NOTES:dance-single::Easy:3::1000;"),
            )
            .unwrap();
        };
        // Game folder: Songs/ and AdditionalSongs/ inside it.
        let game = dir.path().join("ITGmania");
        mk(&game.join("Songs").join("Pack A").join("Song 1"));
        mk(&game.join("AdditionalSongs").join("Pack B").join("Song 2"));
        fs::create_dir_all(game.join("Themes").join("Simply Love")).unwrap();
        // A bare Songs folder elsewhere (AdditionalSongFolders style).
        let extra = dir.path().join("More Songs");
        mk(&extra.join("Pack C").join("Song 3"));
        // A single pack given as a root.
        let pack = dir.path().join("Pack D");
        mk(&pack.join("Song 4"));

        let pairs = |r: &Path| -> Vec<(String, String)> {
            song_dirs(r)
                .into_iter()
                .map(|d| {
                    (
                        d.pack,
                        d.dir.file_name().unwrap().to_string_lossy().into_owned(),
                    )
                })
                .collect()
        };
        let s = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(pairs(&game), [s("Pack A", "Song 1"), s("Pack B", "Song 2")]);
        assert_eq!(pairs(&game.join("Songs")), [s("Pack A", "Song 1")]);
        assert_eq!(pairs(&extra), [s("Pack C", "Song 3")]);
        assert_eq!(pairs(&pack), [s("Pack D", "Song 4")]);

        let lib = SongLibrary::scan(&[game.clone(), game.join("Songs"), extra, pack], None);
        let ids: Vec<&str> = lib.songs.iter().map(|m| m.summary.id.as_str()).collect();
        // The game folder and its Songs folder overlap: Song 1 is listed once.
        assert_eq!(
            ids,
            [
                "Pack A/Song 1",
                "Pack B/Song 2",
                "Pack C/Song 3",
                "Pack D/Song 4"
            ]
        );
    }

    #[test]
    fn songs_with_lyrics_stay_out_of_menu_picks() {
        let dir = tempfile::tempdir().unwrap();
        let mk = |name: &str, tag: &str| {
            let p = dir.path().join("Pack").join(name);
            fs::create_dir_all(&p).unwrap();
            fs::write(
                p.join("song.ssc"),
                format!("#TITLE:{name};\n{tag}#NOTES:dance-single::Easy:3::1000;"),
            )
            .unwrap();
            fs::write(p.join("song.ogg"), b"").unwrap();
        };
        mk("A", "#STEPSTREAMLYRICS:NO;\n");
        mk("B", "#STEPSTREAMLYRICS:YES;\n");
        mk("C", "");
        let cache = dir.path().join(CACHE_FILE);
        let roots = [dir.path().to_path_buf()];
        // The second scan reads the cache.
        for _ in 0..2 {
            let lib = SongLibrary::scan(&roots, Some(&cache));
            let lyrics: Vec<_> = lib.songs.iter().map(|m| m.lyrics).collect();
            assert_eq!(lyrics, [Some(false), Some(true), None]);
            // Songs known to have none, when there are any.
            let pick = MenuPick::among(lyrics.iter().copied());
            let picked: Vec<_> = lyrics.iter().map(|&l| pick.allows(l)).collect();
            assert_eq!(picked, [true, false, false]);
        }
        // Otherwise unmarked ones, never one with lyrics.
        let pick = MenuPick::among([Some(true), None]);
        assert!(pick.allows(None) && !pick.allows(Some(true)));
    }

    /// The same song in several roots (or twice in one) is listed once, from
    /// the earliest root; CRLF copies and same-title/meter copies count too.
    #[test]
    fn duplicates_across_roots_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let sm = |title: &str, extra: &str| {
            format!(
                "#TITLE:{title};\n#ARTIST:Someone;\n{extra}#NOTES:dance-single::Easy:3::1000;\n#NOTES:dance-single::Hard:9::1000;"
            )
        };
        let mk = |p: &Path, text: &str| {
            fs::create_dir_all(p).unwrap();
            fs::write(p.join("song.ssc"), text).unwrap();
        };
        let local = dir.path().join("Local");
        let dropbox = dir.path().join("Dropbox");
        let drive = dir.path().join("Drive");
        mk(&local.join("Pack").join("Alpha"), &sm("Alpha", ""));
        mk(&local.join("Pack").join("Beta"), &sm("Beta", ""));
        // Byte-identical copy in a second root, under another pack name.
        mk(&dropbox.join("Synced").join("Alpha"), &sm("Alpha", ""));
        // The same file with CRLF line endings.
        mk(
            &drive.join("Pack").join("Beta"),
            &sm("Beta", "").replace('\n', "\r\n"),
        );
        // Different bytes (an extra tag) but same pack / title / artist / meters.
        mk(
            &drive.join("Pack").join("Beta Copy"),
            &sm("Beta", "#CREDIT:someone else;\n"),
        );
        // Twice in one root: the same simfile in two packs.
        mk(&dropbox.join("Other").join("Alpha Again"), &sm("Alpha", ""));
        // A genuinely different song.
        mk(&drive.join("Pack").join("Gamma"), &sm("Gamma", ""));

        let cache = dir.path().join(CACHE_FILE);
        let roots = vec![local.clone(), dropbox.clone(), drive.clone()];
        let lib = SongLibrary::scan(&roots, Some(&cache));
        let ids: Vec<&str> = lib.songs.iter().map(|m| m.summary.id.as_str()).collect();
        assert_eq!(ids, ["Pack/Alpha", "Pack/Beta", "Pack/Gamma"]);
        // The kept copies are the local ones.
        assert!(lib.songs[0].file.starts_with(local.canonicalize().unwrap()));
        assert!(lib.songs[1].file.starts_with(local.canonicalize().unwrap()));
        assert_eq!(lib.stats.duplicates, 4);
        let per_root: Vec<(usize, usize)> =
            lib.roots.iter().map(|r| (r.songs, r.duplicates)).collect();
        assert_eq!(per_root, [(2, 0), (0, 2), (1, 2)]);
        assert!(lib.roots.iter().all(|r| r.found));

        // CRLF and LF copies hash the same; the hash is cached.
        let a = simfile_hash(&local.join("Pack/Beta/song.ssc")).unwrap();
        let b = simfile_hash(&drive.join("Pack/Beta/song.ssc")).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
        let cached = fs::read_to_string(&cache).unwrap();
        assert!(cached.contains(&a));
        let again = SongLibrary::scan(&roots, Some(&cache));
        assert_eq!(again.stats.parsed, 0);
        assert_eq!(again.stats.duplicates, 4);
        assert_eq!(again.songs, lib.songs);

        // Root order decides which copy is kept.
        let swapped = SongLibrary::scan(&[dropbox.clone(), local.clone()], None);
        assert!(swapped.songs[0]
            .file
            .starts_with(dropbox.canonicalize().unwrap()));
        // (within a root, packs go in name order: "Other" before "Synced")
        assert_eq!(swapped.songs[0].summary.id, "Other/Alpha Again");

        // A missing root is reported, not fatal.
        let gone = SongLibrary::scan(&[dir.path().join("Unplugged"), local], None);
        assert!(!gone.roots[0].found);
        assert_eq!(gone.roots[1].songs, 2);
    }

    /// `#MUSIC` any letter case, else the first audio file; songs with no
    /// audio are counted, and hidden with the option (a later copy with
    /// audio wins over a silent duplicate); adding the file is noticed even
    /// though the simfile (and so its cache entry) didn't change.
    #[test]
    fn music_fallback_and_songs_without_audio() {
        let dir = tempfile::tempdir().unwrap();
        let mk = |p: &Path, title: &str, music: &str, files: &[&str]| {
            fs::create_dir_all(p).unwrap();
            fs::write(
                p.join("song.ssc"),
                format!("#TITLE:{title};\n#MUSIC:{music};\n#NOTES:dance-single::Easy:3::1000;"),
            )
            .unwrap();
            for f in files {
                fs::write(p.join(f), b"x").unwrap();
            }
        };
        let root = dir.path().join("Songs");
        let other = dir.path().join("Other");
        mk(&root.join("P/Case"), "Case", "Song.OGG", &["song.ogg"]);
        mk(
            &root.join("P/Fallback"),
            "Fallback",
            "missing.opus",
            &["b.mp3", "A.wav", "cover.png"],
        );
        mk(&root.join("P/Empty"), "Empty", "", &["c.MP3"]);
        mk(
            &root.join("P/Silent"),
            "Silent",
            "gone.opus",
            &["banner.png"],
        );
        // The same song as Silent, with its audio, in a later root.
        mk(
            &other.join("P/Silent"),
            "Silent",
            "gone.opus",
            &["gone.opus"],
        );
        let silent_dir = root.join("P/Silent");

        assert_eq!(
            resolve_music(&root.join("P/Fallback"), Some("missing.opus"))
                .unwrap()
                .file_name()
                .unwrap(),
            "A.wav"
        );
        assert!(resolve_music(&silent_dir, Some("banner.png")).is_none());

        let cache = dir.path().join(CACHE_FILE);
        let roots = vec![root.clone(), other.clone()];
        let shown = SongLibrary::scan(&roots, Some(&cache));
        let music = |lib: &SongLibrary, title: &str| {
            lib.songs
                .iter()
                .find(|m| m.summary.title == title)
                .and_then(|m| m.music.as_ref())
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        };
        assert_eq!(music(&shown, "Case").as_deref(), Some("song.ogg"));
        assert_eq!(music(&shown, "Fallback").as_deref(), Some("A.wav"));
        assert_eq!(music(&shown, "Empty").as_deref(), Some("c.MP3"));
        // Not hidden: the silent copy is listed (and wins the duplicate).
        assert_eq!(shown.songs.len(), 4);
        assert_eq!(music(&shown, "Silent"), None);
        assert_eq!(shown.stats.missing_audio, 1);
        assert_eq!(shown.roots[0].missing_audio, 1);
        assert_eq!(shown.stats.duplicates, 1);

        let hide = ScanOptions {
            hide_without_audio: true,
        };
        let hidden = SongLibrary::scan_with(&roots, Some(&cache), hide);
        assert_eq!(hidden.stats.parsed, 0, "from the cache");
        assert_eq!(hidden.songs.len(), 4);
        assert_eq!(hidden.stats.missing_audio, 1);
        assert_eq!(hidden.stats.duplicates, 0);
        assert_eq!(hidden.no_audio.len(), 1);
        assert!(hidden.no_audio[0].dir.ends_with("Songs/P/Silent"));
        // The copy with audio from the second root is shown instead.
        let silent = hidden
            .songs
            .iter()
            .find(|m| m.summary.title == "Silent")
            .unwrap();
        assert!(silent.dir.starts_with(other.canonicalize().unwrap()));
        assert_eq!(hidden.roots[0].songs, 3);
        assert_eq!(hidden.roots[1].songs, 1);

        // Only one root: the song is gone until its audio shows up.
        let alone = SongLibrary::scan_with(&roots[..1], Some(&cache), hide);
        assert_eq!(alone.songs.len(), 3);
        fs::write(silent_dir.join("GONE.opus"), b"x").unwrap();
        let back = SongLibrary::scan_with(&roots[..1], Some(&cache), hide);
        assert_eq!(back.stats.parsed, 0, "simfile unchanged");
        assert_eq!(back.songs.len(), 4);
        assert_eq!(back.stats.missing_audio, 0);
        assert_eq!(music(&back, "Silent").as_deref(), Some("GONE.opus"));
    }

    #[test]
    fn wheel_library_from_profile() {
        let lib = SongLibrary::default();
        let mut p = Profile::default();
        p.record_play("A", 10);
        p.record_play("B", 20);
        p.record_play("A", 5);
        p.favorites.insert("B".into());
        let w = lib.wheel_library(&p, 1.0);
        assert_eq!(w.recently_played, vec!["B".to_string(), "A".to_string()]);
        assert_eq!(w.play_counts["A"], 2);
        assert!(w.favorites.contains("B"));
    }

    #[test]
    fn a_faster_song_is_a_harder_one() {
        let dir = tempfile::tempdir().unwrap();
        crate::testsong::write_test_songs(dir.path()).unwrap();
        let lib = SongLibrary::scan(&[dir.path().to_path_buf()], None);
        let ratings = |speed: f64| -> Vec<i32> {
            let w = lib.wheel_library(&Profile::default(), speed);
            let charts = w.songs.iter().flat_map(|s| &s.charts);
            charts.filter_map(|c| c.rating_x10).collect()
        };
        let normal = ratings(1.0);
        assert!(!normal.is_empty());
        for (n, (fast, slow)) in normal.iter().zip(ratings(1.2).iter().zip(ratings(0.8))) {
            // 6 levels per doubling: +1.6 at 120%, -1.9 at 80%.
            assert_eq!((fast - n, slow - n), (16, -19));
        }
        // The pack's own numbers never move.
        let meters = |speed: f64| -> Vec<i32> {
            let songs = lib.summaries_at(speed);
            let charts = songs.iter().flat_map(|s| &s.charts);
            charts.map(|c| c.meter).collect()
        };
        assert_eq!(meters(1.0), meters(1.2));
    }
}
