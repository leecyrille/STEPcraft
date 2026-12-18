//! The song library: scanning song roots with an on-disk cache so later boots
//! open the wheel instantly.
//!
//! Layout follows [`stepcraft_chart::scan_library`]: `<root>/<Pack>/<Song>/`
//! (or `<root>/Songs/<Pack>/<Song>/`). A song's id is its folder relative to
//! its root with `/` separators (the profile and `.stepcraft` bundles use the
//! same ids). The cache (`song-cache.json` in the config dir) keeps a small
//! [`SongMeta`] per simfile keyed by path, size and mtime; only changed or new
//! simfiles are parsed again. Full charts are loaded when a song is played.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use stepcraft_chart::{find_simfile, load_song_file, DisplayBpm, Song};
use stepcraft_config::Profile;
use stepcraft_gameplay::{Collection, Library, SongSummary};

/// Bump when [`SongMeta`] changes shape.
const CACHE_VERSION: u32 = 1;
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
    /// Absolute music path, if the simfile names one that exists.
    pub music: Option<PathBuf>,
    pub background: Option<PathBuf>,
    pub banner: Option<PathBuf>,
    pub sample_start: f64,
    pub sample_length: f64,
    /// Display BPM range (min, max).
    pub bpm: (f64, f64),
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
        let (lo, hi) = song.timing.bpm_range();
        let bpm = match song.display_bpm {
            DisplayBpm::Single(a) => (a, a),
            DisplayBpm::Range(a, b) => (a.min(b), a.max(b)),
            DisplayBpm::Actual | DisplayBpm::Random => (lo, hi),
        };
        SongMeta {
            summary: SongSummary::from_song(id, pack, song, false),
            subtitle: song.subtitle.clone(),
            dir: dir.to_path_buf(),
            file: file.to_path_buf(),
            music: asset(&song.music),
            background: asset(&song.background),
            banner: asset(&song.banner),
            sample_start: song.sample_start,
            sample_length: song.sample_length,
            bpm,
        }
    }

    /// "150" or "120-150".
    pub fn bpm_label(&self) -> String {
        let (a, b) = self.bpm;
        if (a - b).abs() < 0.5 {
            format!("{a:.0}")
        } else {
            format!("{a:.0}-{b:.0}")
        }
    }
}

/// Case-insensitive file lookup in `dir` (simfiles from Windows often get
/// the case of their asset names wrong).
fn find_ci(dir: &Path, name: &str) -> Option<PathBuf> {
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
}

/// All songs found, in root / path order.
#[derive(Debug, Clone, Default)]
pub struct SongLibrary {
    pub songs: Vec<SongMeta>,
    pub stats: ScanStats,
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

fn rel_slash(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

impl SongLibrary {
    /// Scans `roots`, reusing `cache_path` entries whose simfile size and
    /// mtime are unchanged, then rewrites the cache. Missing roots are skipped.
    pub fn scan(roots: &[PathBuf], cache_path: Option<&Path>) -> Self {
        let mut old: HashMap<PathBuf, CacheEntry> = cache_path
            .and_then(|p| fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<CacheFile>(&b).ok())
            .filter(|c| c.version == CACHE_VERSION)
            .map(|c| c.entries.into_iter().map(|e| (e.file.clone(), e)).collect())
            .unwrap_or_default();
        let mut stats = ScanStats::default();
        let mut entries: Vec<CacheEntry> = Vec::new();
        let mut seen_dirs = std::collections::HashSet::new();
        for root in roots {
            let Ok(root) = root.canonicalize() else {
                log::info!("song folder {} not found, skipping", root.display());
                continue;
            };
            let songs_dir = root.join("Songs");
            let packs_dir = if songs_dir.is_dir() {
                songs_dir
            } else {
                root.clone()
            };
            for pack_dir in sorted_subdirs(&packs_dir) {
                let pack = pack_dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                for song_dir in sorted_subdirs(&pack_dir) {
                    if !seen_dirs.insert(song_dir.clone()) {
                        continue; // same folder given twice
                    }
                    let Ok(Some(file)) = find_simfile(&song_dir) else {
                        continue;
                    };
                    let Some((size, mtime_ns)) = stamp(&file) else {
                        continue;
                    };
                    if let Some(e) = old.remove(&file) {
                        if e.size == size && e.mtime_ns == mtime_ns {
                            stats.cached += 1;
                            entries.push(e);
                            continue;
                        }
                    }
                    let id = rel_slash(&root, &song_dir);
                    match load_song_file(&file) {
                        Ok(song) => {
                            stats.parsed += 1;
                            let meta = SongMeta::from_song(&id, &pack, &song_dir, &file, &song);
                            entries.push(CacheEntry {
                                file,
                                size,
                                mtime_ns,
                                meta,
                            });
                        }
                        Err(e) => {
                            stats.failed += 1;
                            log::warn!("skipping {}: {e}", file.display());
                        }
                    }
                }
            }
        }
        if let Some(p) = cache_path {
            let cache = CacheFile {
                version: CACHE_VERSION,
                entries: entries.clone(),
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
        SongLibrary {
            songs: entries.into_iter().map(|e| e.meta).collect(),
            stats,
        }
    }

    /// The wheel's view: songs plus favorites, play counts, recent plays and
    /// collections from the profile.
    pub fn wheel_library(&self, profile: &Profile) -> Library {
        let mut recent: Vec<(&String, u64)> = profile
            .songs
            .iter()
            .filter(|(_, s)| s.last_played > 0)
            .map(|(id, s)| (id, s.last_played))
            .collect();
        recent.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        Library {
            songs: self.songs.iter().map(|m| m.summary.clone()).collect(),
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
        assert_eq!(m.bpm_label(), "120-150");

        let b = SongLibrary::scan(&roots, Some(&cache));
        assert_eq!(
            b.stats,
            ScanStats {
                cached: 1,
                parsed: 0,
                failed: 0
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

    #[test]
    fn wheel_library_from_profile() {
        let lib = SongLibrary::default();
        let mut p = Profile::default();
        p.record_play("A", 10);
        p.record_play("B", 20);
        p.record_play("A", 5);
        p.favorites.insert("B".into());
        let w = lib.wheel_library(&p);
        assert_eq!(w.recently_played, vec!["B".to_string(), "A".to_string()]);
        assert_eq!(w.play_counts["A"], 2);
        assert!(w.favorites.contains("B"));
    }
}
