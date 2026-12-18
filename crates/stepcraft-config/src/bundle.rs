//! Portable `.stepcraft` bundles: one zip with settings, launchers, bindings,
//! profile data and optionally song folders.
//!
//! Layout:
//! ```text
//! manifest.json            BundleManifest
//! config/settings.toml     (all platforms' per-machine values included)
//! config/launchers.toml
//! config/bindings.toml
//! config/profile.toml
//! songs/<Pack>/<Song>/...  optional, paths relative to the song root
//! ```
//!
//! Import merge rules:
//! - Shared settings (video, gameplay, MCP) come from the bundle.
//! - Per-machine values: other platforms' blocks in the bundle are stored as-is
//!   (so they round-trip back to that machine); this platform's block is kept
//!   unless [`ImportOptions::override_machine`] is set (or there is none yet).
//! - Launchers: bundle presets replace same-named ones and new ones are
//!   appended; local-only presets are kept. The 1X preset keeps its locked values.
//! - Bindings: for every device that has bindings in the bundle, the bundle's
//!   bindings replace the local ones; devices only bound locally (including
//!   devices not plugged in right now) are kept.
//! - Profile: play counts / last played take the max, favorites and
//!   collections are unioned, the better score wins.
//! - Songs: skipped when a local song has the same content hash; never
//!   overwrites an existing folder of the same name (reported as a conflict).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

use crate::bindings::{BindingTable, DeviceKey};
use crate::launchers::{Launchers, PROTECTED_LAUNCHER};
use crate::profile::Profile;
use crate::settings::Settings;
use crate::store::ConfigFile;
use crate::{ConfigError, ConfigStore, Result};

/// Bundle format written by this version. Newer bundles are refused.
pub const FORMAT_VERSION: u32 = 1;
/// Chart file extensions that mark a folder as a song.
pub const CHART_EXTENSIONS: [&str; 2] = ["sm", "ssc"];

/// `manifest.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BundleManifest {
    pub format_version: u32,
    /// STEPcraft version that wrote the bundle.
    pub app_version: String,
    /// RFC 3339 UTC creation time.
    pub created: String,
    /// Platform key of the machine that wrote the bundle.
    pub platform: String,
    /// Config files in the bundle.
    pub files: Vec<BundleFile>,
    /// Songs in the bundle (empty if exported without songs).
    #[serde(default)]
    pub songs: Vec<BundleSong>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BundleFile {
    /// Path inside the zip, e.g. `config/settings.toml`.
    pub path: String,
    /// Hex SHA-256 of the contents.
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BundleSong {
    /// Song folder relative to the song root, `/` separated, e.g. `Pack/Song`.
    pub path: String,
    /// Content hash, see [`song_hash`].
    pub sha256: String,
    /// Number of files in the song folder.
    pub files: u32,
    /// Total bytes.
    pub size: u64,
}

/// Options for [`ConfigStore::export_bundle`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ExportOptions {
    /// Include song folders from this machine's song roots.
    pub include_songs: bool,
}

/// Options for [`ConfigStore::import_bundle`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ImportOptions {
    /// Overwrite this platform's per-machine values (offsets, resolution,
    /// quality, audio device, song folders) with the bundle's.
    pub override_machine: bool,
    /// Copy songs from the bundle into the first song root.
    pub import_songs: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        ImportOptions {
            override_machine: false,
            import_songs: true,
        }
    }
}

/// What an import changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ImportReport {
    /// Platform the bundle was written on.
    pub source_platform: String,
    pub settings_imported: bool,
    /// True if this platform's per-machine values were replaced.
    pub machine_overridden: bool,
    pub launchers_added: Vec<String>,
    pub launchers_updated: Vec<String>,
    /// Bindings in the merged table that came from the bundle.
    pub bindings_imported: usize,
    pub profile_merged: bool,
    pub songs_imported: Vec<String>,
    /// Songs already present (same content hash).
    pub songs_skipped: Vec<String>,
    /// Songs not imported because a different folder with that name exists.
    pub songs_conflicting: Vec<String>,
    pub warnings: Vec<String>,
}

fn bundle_err(e: impl std::fmt::Display) -> ConfigError {
    ConfigError::Bundle(e.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Is `dir` a song folder (contains a .sm or .ssc file)?
pub fn is_song_dir(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|rd| rd.flatten().any(|e| is_chart_file(&e.path())))
        .unwrap_or(false)
}

fn is_chart_file(p: &Path) -> bool {
    p.is_file()
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| CHART_EXTENSIONS.iter().any(|c| c.eq_ignore_ascii_case(e)))
}

/// Song folders under `root`, as (relative path with `/`, absolute path),
/// sorted. Hidden folders are skipped; song folders are not searched further.
pub fn find_songs(root: &Path) -> Vec<(String, PathBuf)> {
    fn walk(root: &Path, dir: &Path, depth: u32, out: &mut Vec<(String, PathBuf)>) {
        if depth > 0 && is_song_dir(dir) {
            if let Some(rel) = rel_slash(root, dir) {
                out.push((rel, dir.to_path_buf()));
            }
            return;
        }
        if depth >= 6 {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut dirs: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_dir()
                    && !p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with('.'))
            })
            .collect();
        dirs.sort();
        for d in dirs {
            walk(root, &d, depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(root, root, 0, &mut out);
    out
}

fn rel_slash(root: &Path, p: &Path) -> Option<String> {
    let rel = p.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    Some(parts?.join("/"))
}

/// Every file under `dir` as (relative `/` path, absolute path), sorted by relative path.
fn files_in(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
        for e in fs::read_dir(dir)? {
            let p = e?.path();
            if p.is_dir() {
                walk(root, &p, out)?;
            } else if let Some(rel) = rel_slash(root, &p) {
                out.push((rel, p));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out).map_err(|e| ConfigError::io(dir, e))?;
    out.sort();
    Ok(out)
}

/// Content hash of a song folder: SHA-256 over every file's relative path,
/// size and bytes, in sorted path order. Independent of where the folder lives.
pub fn song_hash(dir: &Path) -> Result<(String, u32, u64)> {
    let mut h = Sha256::new();
    let mut size = 0u64;
    let files = files_in(dir)?;
    for (rel, abs) in &files {
        let bytes = fs::read(abs).map_err(|e| ConfigError::io(abs, e))?;
        h.update(rel.as_bytes());
        h.update([0]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(&bytes);
        size += bytes.len() as u64;
    }
    Ok((hex(&h.finalize()), files.len() as u32, size))
}

/// Read just the manifest of a bundle.
pub fn read_manifest(path: &Path) -> Result<BundleManifest> {
    let f = fs::File::open(path).map_err(|e| ConfigError::io(path, e))?;
    let mut zip = zip::ZipArchive::new(f).map_err(bundle_err)?;
    manifest_of(&mut zip)
}

fn manifest_of<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>) -> Result<BundleManifest> {
    let text = read_entry(zip, "manifest.json")?
        .ok_or_else(|| bundle_err("not a .stepcraft bundle: manifest.json missing"))?;
    let m: BundleManifest =
        serde_json::from_slice(&text).map_err(|e| bundle_err(format!("manifest.json: {e}")))?;
    if m.format_version > FORMAT_VERSION {
        return Err(bundle_err(format!(
            "bundle format {} is newer than this STEPcraft supports ({FORMAT_VERSION}); update STEPcraft",
            m.format_version
        )));
    }
    Ok(m)
}

fn read_entry<R: Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
) -> Result<Option<Vec<u8>>> {
    match zip.by_name(name) {
        Ok(mut f) => {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).map_err(bundle_err)?;
            Ok(Some(buf))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(e) => Err(bundle_err(e)),
    }
}

fn parse_entry<T: serde::de::DeserializeOwned>(
    bytes: Option<Vec<u8>>,
    name: &str,
) -> Result<Option<T>> {
    bytes
        .map(|b| {
            let text =
                String::from_utf8(b).map_err(|_| bundle_err(format!("{name}: not UTF-8")))?;
            toml::from_str(&text).map_err(|e| bundle_err(format!("{name}: {e}")))
        })
        .transpose()
}

impl ConfigStore {
    /// Write a `.stepcraft` bundle to `path` (atomically). Returns its manifest.
    pub fn export_bundle(&self, path: &Path, opts: &ExportOptions) -> Result<BundleManifest> {
        let tmp = path.with_extension(format!("stepcraft.{}.tmp", std::process::id()));
        let result = self.write_bundle(&tmp, opts);
        match result {
            Ok(m) => {
                fs::rename(&tmp, path).map_err(|e| ConfigError::io(path, e))?;
                Ok(m)
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                Err(e)
            }
        }
    }

    fn write_bundle(&self, path: &Path, opts: &ExportOptions) -> Result<BundleManifest> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(|e| ConfigError::io(dir, e))?;
        }
        let file = fs::File::create(path).map_err(|e| ConfigError::io(path, e))?;
        let mut zip = zip::ZipWriter::new(file);
        let deflate = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let stored = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(true);

        let mut files = Vec::new();
        for f in ConfigFile::ALL {
            let text = self.to_toml(f)?;
            let name = format!("config/{}", f.file_name());
            zip.start_file(name.as_str(), deflate).map_err(bundle_err)?;
            zip.write_all(text.as_bytes()).map_err(bundle_err)?;
            files.push(BundleFile {
                path: name,
                sha256: sha256(text.as_bytes()),
                size: text.len() as u64,
            });
        }

        let mut songs = Vec::new();
        if opts.include_songs {
            let mut seen = HashSet::new();
            for root in self.song_roots() {
                for (rel, dir) in find_songs(&root) {
                    if !seen.insert(rel.clone()) {
                        continue;
                    }
                    let mut h = Sha256::new();
                    let mut size = 0u64;
                    let entries = files_in(&dir)?;
                    for (frel, abs) in &entries {
                        let bytes = fs::read(abs).map_err(|e| ConfigError::io(abs, e))?;
                        h.update(frel.as_bytes());
                        h.update([0]);
                        h.update((bytes.len() as u64).to_le_bytes());
                        h.update(&bytes);
                        size += bytes.len() as u64;
                        zip.start_file(format!("songs/{rel}/{frel}"), stored)
                            .map_err(bundle_err)?;
                        zip.write_all(&bytes).map_err(bundle_err)?;
                    }
                    songs.push(BundleSong {
                        path: rel,
                        sha256: hex(&h.finalize()),
                        files: entries.len() as u32,
                        size,
                    });
                }
            }
        }

        let manifest = BundleManifest {
            format_version: FORMAT_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            created: crate::rfc3339(crate::now_unix()),
            platform: self.platform().to_string(),
            files,
            songs,
        };
        zip.start_file("manifest.json", deflate)
            .map_err(bundle_err)?;
        let json = serde_json::to_vec_pretty(&manifest).map_err(bundle_err)?;
        zip.write_all(&json).map_err(bundle_err)?;
        let file = zip.finish().map_err(bundle_err)?;
        file.sync_all().map_err(|e| ConfigError::io(path, e))?;
        Ok(manifest)
    }

    /// Import a `.stepcraft` bundle with the merge rules in the module docs.
    pub fn import_bundle(&mut self, path: &Path, opts: &ImportOptions) -> Result<ImportReport> {
        let f = fs::File::open(path).map_err(|e| ConfigError::io(path, e))?;
        let mut zip = zip::ZipArchive::new(f).map_err(bundle_err)?;
        let manifest = manifest_of(&mut zip)?;
        let mut report = ImportReport {
            source_platform: manifest.platform.clone(),
            ..Default::default()
        };

        let b_settings: Option<Settings> = parse_entry(
            read_entry(&mut zip, "config/settings.toml")?,
            "settings.toml",
        )?;
        let b_launchers: Option<Launchers> = parse_entry(
            read_entry(&mut zip, "config/launchers.toml")?,
            "launchers.toml",
        )?;
        let b_bindings: Option<BindingTable> = parse_entry(
            read_entry(&mut zip, "config/bindings.toml")?,
            "bindings.toml",
        )?;
        let b_profile: Option<Profile> =
            parse_entry(read_entry(&mut zip, "config/profile.toml")?, "profile.toml")?;

        // Settings.
        let mut settings = self.settings.clone();
        if let Some(b) = b_settings {
            let local_machine = std::mem::take(&mut settings.machine);
            settings = b;
            let bundle_machine = std::mem::replace(&mut settings.machine, local_machine);
            for (p, m) in bundle_machine {
                let is_here = p == self.platform();
                if is_here && !opts.override_machine && settings.machine.contains_key(&p) {
                    continue;
                }
                report.machine_overridden |= is_here;
                settings.machine.insert(p, m);
            }
            settings.machine_mut(self.platform());
            report.settings_imported = true;
        }

        // Launchers.
        let mut launchers = self.launchers.clone();
        if let Some(b) = b_launchers {
            for mut l in b.launchers {
                if l.name.eq_ignore_ascii_case(PROTECTED_LAUNCHER) {
                    let d = Launchers::protected_default();
                    (l.name, l.speed_mod, l.band_center, l.band_width) =
                        (d.name, d.speed_mod, d.band_center, d.band_width);
                }
                if let Err(m) = l.validate() {
                    report
                        .warnings
                        .push(format!("skipped launcher {:?}: {m}", l.name));
                    continue;
                }
                match launchers
                    .launchers
                    .iter_mut()
                    .find(|x| x.name.eq_ignore_ascii_case(&l.name))
                {
                    Some(x) => {
                        if *x != l {
                            report.launchers_updated.push(l.name.clone());
                            *x = l;
                        }
                    }
                    None => {
                        report.launchers_added.push(l.name.clone());
                        launchers.launchers.push(l);
                    }
                }
            }
        }

        // Bindings.
        let mut bindings = self.bindings.clone();
        if let Some(b) = b_bindings {
            let b: Vec<_> = b
                .bindings
                .into_iter()
                .filter(|x| (1..=4).contains(&x.player))
                .collect();
            let devices: HashSet<&DeviceKey> = b.iter().map(|x| &x.binding.device).collect();
            bindings
                .bindings
                .retain(|x| !devices.contains(&x.binding.device));
            report.bindings_imported = b.len();
            for x in b.iter().cloned() {
                bindings.add(x.player, x.layer, x.action, x.binding);
            }
        }

        // Profile.
        let mut profile = self.profile.clone();
        if let Some(b) = b_profile {
            profile.merge(&b);
            report.profile_merged = true;
        }

        // Songs (written before config so a failure leaves config untouched).
        if opts.import_songs && !manifest.songs.is_empty() {
            self.import_songs(&mut zip, &manifest, &mut report)?;
        }

        self.replace_all(settings, launchers, bindings, profile)?;
        Ok(report)
    }

    fn import_songs<R: Read + std::io::Seek>(
        &self,
        zip: &mut zip::ZipArchive<R>,
        manifest: &BundleManifest,
        report: &mut ImportReport,
    ) -> Result<()> {
        let roots = self.song_roots();
        let Some(dest_root) = roots.first() else {
            report
                .warnings
                .push("no song folder configured; songs not imported".into());
            return Ok(());
        };
        let mut local: HashMap<String, String> = HashMap::new();
        for root in &roots {
            for (rel, dir) in find_songs(root) {
                if let Ok((h, _, _)) = song_hash(&dir) {
                    local.insert(h, rel);
                }
            }
        }
        // Zip entries grouped by song folder.
        let mut by_song: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        let names: Vec<String> = (0..zip.len())
            .map(|i| zip.name_for_index(i).unwrap_or_default().to_string())
            .collect();
        for song in &manifest.songs {
            let prefix = format!("songs/{}/", song.path);
            let idx: Vec<usize> = names
                .iter()
                .enumerate()
                .filter(|(_, n)| n.starts_with(&prefix))
                .map(|(i, _)| i)
                .collect();
            by_song.insert(song.path.as_str(), idx);
        }
        for song in &manifest.songs {
            if local.contains_key(&song.sha256) {
                report.songs_skipped.push(song.path.clone());
                continue;
            }
            let safe = !song.path.is_empty()
                && song
                    .path
                    .split('/')
                    .all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains(['\\', ':']));
            if !safe {
                report
                    .warnings
                    .push(format!("skipped song with unsafe path {:?}", song.path));
                continue;
            }
            let dest = dest_root.join(&song.path);
            if dest.exists() {
                report.songs_conflicting.push(song.path.clone());
                continue;
            }
            let prefix = format!("songs/{}/", song.path);
            for &i in &by_song[song.path.as_str()] {
                let mut entry = zip.by_index(i).map_err(bundle_err)?;
                if entry.is_dir() {
                    continue;
                }
                let name = entry.name().to_string();
                let rel = &name[prefix.len()..];
                let rel_ok = entry.enclosed_name().is_some()
                    && rel.split('/').all(|p| {
                        !p.is_empty() && p != "." && p != ".." && !p.contains(['\\', ':'])
                    });
                if !rel_ok {
                    report
                        .warnings
                        .push(format!("skipped unsafe entry {name:?}"));
                    continue;
                }
                let out = dest.join(rel);
                if let Some(parent) = out.parent() {
                    fs::create_dir_all(parent).map_err(|e| ConfigError::io(parent, e))?;
                }
                let mut w = fs::File::create(&out).map_err(|e| ConfigError::io(&out, e))?;
                std::io::copy(&mut entry, &mut w).map_err(|e| ConfigError::io(&out, e))?;
            }
            match song_hash(&dest) {
                Ok((h, _, _)) if h == song.sha256 => {}
                _ => report.warnings.push(format!(
                    "song {:?} content hash differs from the manifest",
                    song.path
                )),
            }
            report.songs_imported.push(song.path.clone());
        }
        Ok(())
    }
}
