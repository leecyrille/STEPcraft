//! [`ConfigStore`]: the one config API.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::SystemTime;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::bindings::{BindingTable, PlayMode, PlayerBinding};
use crate::catalog::{self, Desc, SettingInfo};
use crate::launchers::{self, Launcher, Launchers, FALLBACK_LAUNCHER};
use crate::profile::{Profile, Score, ScoreKey, ScoreOutcome};
use crate::settings::{JudgeTiming, MachineSettings, Settings};
use crate::{atomic_write, current_platform, default_config_dir, ConfigError, Result};

/// The config files in a config directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigFile {
    Settings,
    Launchers,
    Bindings,
    Profile,
}

impl ConfigFile {
    pub const ALL: [ConfigFile; 4] = [
        ConfigFile::Settings,
        ConfigFile::Launchers,
        ConfigFile::Bindings,
        ConfigFile::Profile,
    ];

    /// File name inside the config directory.
    pub fn file_name(self) -> &'static str {
        match self {
            ConfigFile::Settings => "settings.toml",
            ConfigFile::Launchers => "launchers.toml",
            ConfigFile::Bindings => "bindings.toml",
            ConfigFile::Profile => "profile.toml",
        }
    }

    /// Root segment of this file's config paths.
    pub fn root(self) -> &'static str {
        match self {
            ConfigFile::Settings => "settings",
            ConfigFile::Launchers => "launchers",
            ConfigFile::Bindings => "bindings",
            ConfigFile::Profile => "profile",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// A change notification. A running game reloads the affected part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigChange {
    pub file: ConfigFile,
    /// The path that changed (e.g. `settings.audio.global_offset_ms`,
    /// `launchers.C450`), or `None` when the whole file was replaced
    /// (reload from disk, import).
    pub path: Option<String>,
}

type Listener = Box<dyn FnMut(&ConfigChange) + Send>;

/// File identity used to notice edits made by another process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let m = fs::metadata(path).ok()?;
    Some(Stamp {
        modified: m.modified().ok(),
        len: m.len(),
    })
}

/// The config API: owns the loaded config, writes every change atomically to
/// disk and notifies listeners.
///
/// Mutating methods validate first and leave memory and disk untouched on error.
pub struct ConfigStore {
    dir: PathBuf,
    platform: String,
    pub(crate) settings: Settings,
    pub(crate) launchers: Launchers,
    pub(crate) bindings: BindingTable,
    pub(crate) profile: Profile,
    stamps: [Option<Stamp>; 4],
    listeners: Vec<Listener>,
    senders: Vec<mpsc::Sender<ConfigChange>>,
}

/// Preset fields that don't follow a player: what it is and was called here,
/// and which side is in use (one PC may have the dance pad, the other only a
/// keyboard).
const PRESET_STAYS: &[&str] = &["name", "session_only", "joined", "play_style", "other_side"];
/// Gameplay settings about the pad, not the player.
const GAMEPLAY_STAYS: &[&str] = &["debounce_release_ms"];

/// `mine` with the fields of `other` that fit it, but for those in `stays`.
fn merged<T: Clone + serde::Serialize + serde::de::DeserializeOwned>(
    mine: &T,
    other: &Value,
    stays: &[&str],
) -> T {
    let mut out = mine.clone();
    for (k, v) in other.as_object().into_iter().flatten() {
        if stays.contains(&k.as_str()) {
            continue;
        }
        let mut with = to_json(&out);
        if let Some(o) = with.as_object_mut() {
            o.insert(k.clone(), v.clone());
        }
        if let Ok(t) = serde_json::from_value(with) {
            out = t;
        }
    }
    out
}

/// `3.0` as `3`: a level is a whole number, and JSON from elsewhere may not
/// say so.
fn whole(v: &Value) -> Value {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 1e15 => (f as i64).into(),
            _ => v.clone(),
        },
        Value::Array(a) => a.iter().map(whole).collect(),
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), whole(v))).collect(),
        v => v.clone(),
    }
}

impl std::fmt::Debug for ConfigStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigStore")
            .field("dir", &self.dir)
            .field("platform", &self.platform)
            .finish_non_exhaustive()
    }
}

impl ConfigStore {
    /// Open the default config dir (`$STEPCRAFT_HOME` or the OS config dir).
    pub fn open_default() -> Result<Self> {
        Self::open(default_config_dir()?)
    }

    /// Open (creating if needed) the config in `dir` for the current platform.
    /// Missing files are written with defaults; existing files that fail to
    /// parse or validate are reported and left untouched.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        Self::open_with_platform(dir, current_platform())
    }

    /// Like [`open`](Self::open) but storing per-machine values under `platform`.
    pub fn open_with_platform(dir: impl Into<PathBuf>, platform: &str) -> Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir).map_err(|e| ConfigError::io(&dir, e))?;
        let mut settings = Settings::default();
        settings.machine_mut(platform);
        let mut store = ConfigStore {
            dir,
            platform: platform.to_string(),
            settings,
            launchers: Launchers::default(),
            bindings: BindingTable::defaults(),
            profile: Profile::default(),
            stamps: [None; 4],
            listeners: Vec::new(),
            senders: Vec::new(),
        };
        for file in ConfigFile::ALL {
            if store.path(file).exists() {
                store.load_file(file)?;
            } else {
                store.save(file)?;
            }
        }
        Ok(store)
    }

    /// The config directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The platform key per-machine values are read from and written to.
    pub fn platform(&self) -> &str {
        &self.platform
    }

    /// Full path of a config file.
    pub fn path(&self, file: ConfigFile) -> PathBuf {
        self.dir.join(file.file_name())
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// This platform's per-machine settings.
    pub fn machine(&self) -> MachineSettings {
        self.settings.machine(&self.platform)
    }

    pub fn launchers(&self) -> &Launchers {
        &self.launchers
    }

    /// Presets easiest first (the main-menu launcher shows them bottom-up),
    /// without Guest where it is hidden.
    pub fn launchers_sorted(&self) -> Vec<&Launcher> {
        let mut v = self.launchers.sorted();
        v.retain(|l| self.offered(l));
        v
    }

    /// Whether the menus show this preset: all but a hidden Guest.
    fn offered(&self, l: &Launcher) -> bool {
        self.settings.launcher.show_guest || !l.guest()
    }

    /// The preset the main menu starts on: `settings.launcher.default_preset`
    /// if it names an existing preset, else 1X, else the first preset.
    pub fn default_launcher(&self) -> &Launcher {
        self.settings
            .launcher
            .default_preset
            .as_deref()
            .and_then(|n| self.launchers.find(n))
            .filter(|l| self.offered(l))
            .or_else(|| self.launchers.get(FALLBACK_LAUNCHER))
            .or_else(|| self.launchers.own().next())
            .expect("there is always at least one preset")
    }

    pub fn bindings(&self) -> &BindingTable {
        &self.bindings
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// This machine's song folders with relative entries resolved against the config dir.
    pub fn song_roots(&self) -> Vec<PathBuf> {
        self.machine()
            .library
            .song_roots
            .iter()
            .map(|r| self.dir.join(r))
            .collect()
    }

    /// Asks a running game (another process) to rescan its song folders,
    /// e.g. after the pack optimizer replaced a pack from MCP. The game
    /// watches [`rescan_requested`](Self::rescan_requested).
    pub fn request_rescan(&self) -> Result<()> {
        let path = self.dir.join(RESCAN_REQUEST);
        std::fs::write(&path, crate::now_unix().to_string()).map_err(|e| ConfigError::io(&path, e))
    }

    /// When a rescan was last requested with
    /// [`request_rescan`](Self::request_rescan), if ever.
    pub fn rescan_requested(&self) -> Option<std::time::SystemTime> {
        std::fs::metadata(self.dir.join(RESCAN_REQUEST))
            .and_then(|m| m.modified())
            .ok()
    }

    // ----- change notification -------------------------------------------------

    /// Receive every change on a channel. Dropped receivers are cleaned up.
    pub fn subscribe(&mut self) -> mpsc::Receiver<ConfigChange> {
        let (tx, rx) = mpsc::channel();
        self.senders.push(tx);
        rx
    }

    /// Call `f` on every change.
    pub fn on_change(&mut self, f: impl FnMut(&ConfigChange) + Send + 'static) {
        self.listeners.push(Box::new(f));
    }

    pub(crate) fn notify(&mut self, file: ConfigFile, path: Option<String>) {
        let change = ConfigChange { file, path };
        for l in &mut self.listeners {
            l(&change);
        }
        self.senders.retain(|tx| tx.send(change.clone()).is_ok());
    }

    // ----- load / save ---------------------------------------------------------

    fn load_file(&mut self, file: ConfigFile) -> Result<()> {
        let path = self.path(file);
        let st = stamp(&path);
        let text = fs::read_to_string(&path).map_err(|e| ConfigError::io(&path, e))?;
        let parse_err = |message: String| ConfigError::Parse {
            path: path.clone(),
            message,
        };
        let mut dirty = false;
        match file {
            ConfigFile::Settings => {
                let mut s: Settings = parse_toml(&text).map_err(parse_err)?;
                dirty |= s.theme.players.update_old_stock();
                self.settings = s;
                if !self.settings.machine.contains_key(&self.platform) {
                    self.settings.machine_mut(&self.platform.clone());
                    dirty = true;
                }
            }
            ConfigFile::Launchers => {
                let mut l: Launchers = parse_toml(&text).map_err(parse_err)?;
                l.validate().map_err(parse_err)?;
                dirty = l.add_guest();
                dirty |= l.ensure_not_empty();
                self.launchers = l;
            }
            ConfigFile::Bindings => {
                let mut b: BindingTable = parse_toml(&text).map_err(parse_err)?;
                // Tables saved before an action existed get its defaults.
                dirty = b.add_missing_defaults(crate::bindings::Action::ToggleFilter);
                dirty |= b.migrate_range_actions();
                dirty |= b.add_missing_defaults(crate::bindings::Action::Search);
                dirty |= b.add_missing_defaults(crate::bindings::Action::Favorite);
                if let Some(bad) = b.bindings.iter().find(|b| !(1..=4).contains(&b.player)) {
                    return Err(parse_err(format!(
                        "binding player must be 1-4, got {}",
                        bad.player
                    )));
                }
                self.bindings = b;
            }
            ConfigFile::Profile => {
                let mut p: Profile = parse_toml(&text).map_err(parse_err)?;
                dirty = p.fill_speed_tiers();
                crate::moments::attach(&self.dir, &mut p);
                p.training = crate::Training::load(&self.dir);
                p.sides = crate::SideAnswers::load(&self.dir);
                p.timed = crate::TimedScores::load(&self.dir);
                if p.sort_sides(&self.launchers) {
                    self.backup("sides")?;
                    p.timed.save(&self.dir)?;
                    dirty = true;
                }
                self.profile = p;
            }
        }
        self.profile.timing = self.settings.gameplay.timing;
        self.stamps[file.index()] = st;
        if dirty {
            self.save(file)?;
        }
        Ok(())
    }

    /// Serialize one file's in-memory state to TOML.
    pub fn to_toml(&self, file: ConfigFile) -> Result<String> {
        let r = match file {
            ConfigFile::Settings => toml::to_string_pretty(&self.settings),
            ConfigFile::Launchers => toml::to_string_pretty(&self.launchers.saved()),
            ConfigFile::Bindings => {
                toml::to_string_pretty(&self.bindings).map(|t| crate::bindings::file_header() + &t)
            }
            ConfigFile::Profile => toml::to_string_pretty(&self.profile),
        };
        r.map_err(|e| ConfigError::Parse {
            path: self.path(file),
            message: e.to_string(),
        })
    }

    /// Write one file atomically.
    pub fn save(&mut self, file: ConfigFile) -> Result<()> {
        let path = self.path(file);
        let text = self.to_toml(file)?;
        atomic_write(&path, text.as_bytes())?;
        self.stamps[file.index()] = stamp(&path);
        Ok(())
    }

    /// Write every file.
    pub fn save_all(&mut self) -> Result<()> {
        ConfigFile::ALL.into_iter().try_for_each(|f| self.save(f))
    }

    /// Re-read every file from disk and notify for each.
    pub fn reload(&mut self) -> Result<()> {
        for file in ConfigFile::ALL {
            self.reload_file(file)?;
        }
        Ok(())
    }

    fn reload_file(&mut self, file: ConfigFile) -> Result<()> {
        if self.path(file).exists() {
            self.load_file(file)?;
        } else {
            self.save(file)?;
        }
        self.notify(file, None);
        Ok(())
    }

    /// Reload files changed on disk by another process (the MCP server, the
    /// launcher GUI, a text editor) since this store last read or wrote them.
    /// Cheap enough to poll about once a second. Returns the reloaded files.
    /// A file that fails to parse is reported and the in-memory copy kept.
    pub fn reload_if_changed(&mut self) -> Result<Vec<ConfigFile>> {
        let mut changed = Vec::new();
        for file in ConfigFile::ALL {
            if stamp(&self.path(file)) != self.stamps[file.index()] {
                self.reload_file(file)?;
                changed.push(file);
            }
        }
        Ok(changed)
    }

    // ----- path API ------------------------------------------------------------

    /// The settings as seen through the short paths: the current platform's
    /// per-machine values are overlaid onto `video`, `audio` and `library`.
    fn settings_view(&self) -> Value {
        let mut v = to_json(&self.settings);
        let m = to_json(&self.machine());
        if let (Some(obj), Value::Object(m)) = (v.as_object_mut(), m) {
            for (section, fields) in m {
                let slot = obj
                    .entry(section)
                    .or_insert_with(|| Value::Object(Map::new()));
                if let (Some(slot), Value::Object(fields)) = (slot.as_object_mut(), fields) {
                    slot.extend(fields);
                }
            }
        }
        v
    }

    fn launcher_json(&self) -> Value {
        Value::Array(self.launchers.launchers.iter().map(launcher_view).collect())
    }

    /// Read any value by dotted path, e.g. `settings`, `settings.audio.global_offset_ms`,
    /// `settings.machine.android.video.quality`, `launchers`, `launchers.C450.max`,
    /// `bindings`, `profile.favorites`.
    pub fn get(&self, path: &str) -> Result<Value> {
        let segs: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
        let unknown = || ConfigError::UnknownPath(path.to_string());
        let (root, rest) = segs.split_first().ok_or_else(unknown)?;
        match *root {
            // Unset optional leaves (e.g. judge window overrides) read as null.
            "settings" => navigate(self.settings_view(), rest)
                .or_else(|| is_setting_leaf(rest).then_some(Value::Null))
                .ok_or_else(unknown),
            "launchers" => match rest.split_first() {
                None => Ok(self.launcher_json()),
                Some((name, rest)) => {
                    let l = self
                        .launchers
                        .get(name)
                        .ok_or_else(|| ConfigError::NotFound(format!("launcher {name:?}")))?;
                    navigate(launcher_view(l), rest).ok_or_else(unknown)
                }
            },
            "bindings" => navigate(to_json(&self.bindings), rest).ok_or_else(unknown),
            "profile" => navigate(to_json(&self.profile), rest).ok_or_else(unknown),
            _ => Err(unknown()),
        }
    }

    /// Set one value by path, validated against [`list`](Self::list), saved
    /// atomically and announced. Returns the stored value.
    ///
    /// Settable paths: `settings.*` leaves (short paths act on this platform's
    /// per-machine values; `settings.machine.<platform>.*` on any platform) and
    /// `launchers.<name>.<field>`. Bindings and profile data have their own methods.
    pub fn set(&mut self, path: &str, value: Value) -> Result<Value> {
        let segs: Vec<&str> = path.split('.').collect();
        match segs.as_slice() {
            ["settings", rest @ ..] if !rest.is_empty() => self.set_setting(path, rest, value),
            ["launchers", name, field] => {
                let mut patch = Map::new();
                patch.insert((*field).to_string(), value);
                let l = self.launcher_update(name, &patch)?;
                let name = l.name.clone();
                self.get(&format!("launchers.{name}.{field}"))
            }
            ["bindings", ..] => Err(ConfigError::invalid(
                path,
                "use binding_add / binding_remove to change bindings",
            )),
            ["profile", ..] => Err(ConfigError::invalid(
                path,
                "use the favorite/collection/score operations to change profile data",
            )),
            _ => Err(ConfigError::UnknownPath(path.to_string())),
        }
    }

    fn set_setting(&mut self, path: &str, rest: &[&str], value: Value) -> Result<Value> {
        let (platform, rel, desc): (Option<String>, String, &Desc) =
            if rest.len() > 2 && rest[0] == "machine" {
                let rel = rest[2..].join(".");
                let desc = catalog::find(catalog::MACHINE, &rel)
                    .ok_or_else(|| ConfigError::UnknownPath(path.into()))?;
                (Some(rest[1].to_string()), rel, desc)
            } else {
                let rel = rest.join(".");
                if let Some(d) = catalog::find_shared(&rel) {
                    (None, rel, d)
                } else {
                    let d = catalog::find(catalog::MACHINE, &rel)
                        .ok_or_else(|| ConfigError::UnknownPath(path.into()))?;
                    (Some(self.platform.clone()), rel, d)
                }
            };
        let value = normalize_setting(&rel, value);
        (desc.kind)()
            .check(&value)
            .map_err(|m| ConfigError::invalid(path, m))?;
        let value = self
            .check_named_asset(&rel, value)
            .map_err(|m| ConfigError::invalid(path, m))?;

        let mut root = to_json(&self.settings);
        let mut pointer: Vec<String> = Vec::new();
        if let Some(p) = &platform {
            let machine = root
                .as_object_mut()
                .expect("settings serialize to an object")
                .entry("machine")
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(m) = machine.as_object_mut() {
                m.entry(p.clone())
                    .or_insert_with(|| to_json(&MachineSettings::default_here(p)));
            }
            pointer.extend(["machine".to_string(), p.clone()]);
        }
        pointer.extend(rel.split('.').map(String::from));
        set_at(&mut root, &pointer, value).map_err(|m| ConfigError::invalid(path, m))?;
        let new: Settings =
            serde_json::from_value(root).map_err(|e| ConfigError::invalid(path, e.to_string()))?;
        let old = std::mem::replace(&mut self.settings, new);
        if let Err(e) = self.save(ConfigFile::Settings) {
            self.settings = old;
            return Err(e);
        }
        self.profile.timing = self.settings.gameplay.timing;
        self.notify(ConfigFile::Settings, Some(path.to_string()));
        self.get(path)
    }

    /// Note skins, judgment sheets and fonts are set by name: the name must
    /// exist (it is stored as listed, e.g. "Metal" for "metal").
    fn check_named_asset(&self, rel: &str, value: Value) -> std::result::Result<Value, String> {
        let Some(name) = value.as_str() else {
            return Ok(value);
        };
        if rel.starts_with("gameplay.noteskin") {
            let extra = self.machine().library.noteskin_dirs;
            return crate::assets::find_skin(&self.dir, &extra, name)
                .map(|s| Value::from(s.name))
                .ok_or_else(|| {
                    let names: Vec<String> = crate::assets::list_skins(&self.dir, &extra)
                        .into_iter()
                        .map(|s| s.name)
                        .collect();
                    format!(
                        "no note skin named {name:?}; available: {}",
                        names.join(", ")
                    )
                });
        }
        if rel == "theme.judgment" {
            let list = crate::assets::list_judgments(&self.dir);
            return list
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(n, _)| Value::from(n.clone()))
                .ok_or_else(|| {
                    format!(
                        "no judgment sheet {name:?} in {}",
                        crate::assets::user_dir(&self.dir, "Judgments").display()
                    )
                });
        }
        if rel.starts_with("theme.fonts.") {
            let list = crate::assets::list_fonts(&self.dir);
            return list
                .iter()
                .find(|f| f.eq_ignore_ascii_case(name))
                .map(|f| Value::from(f.clone()))
                .ok_or_else(|| {
                    format!(
                        "no font {name:?} in {}",
                        crate::assets::user_dir(&self.dir, "Fonts").display()
                    )
                });
        }
        Ok(value)
    }

    /// Every note skin that can be picked (see [`crate::assets::list_skins`]).
    pub fn noteskins(&self) -> Vec<crate::assets::SkinInfo> {
        crate::assets::list_skins(&self.dir, &self.machine().library.noteskin_dirs)
    }

    /// Every settable path with its type, allowed values, current value and help.
    pub fn list(&self) -> Vec<SettingInfo> {
        let view = self.settings_view();
        let mut out = Vec::new();
        let info = |path: String, d: &Desc, value: Option<Value>, per_machine: bool| SettingInfo {
            path,
            kind: (d.kind)(),
            value: value.unwrap_or(Value::Null),
            description: d.description.to_string(),
            per_machine,
        };
        for d in catalog::shared() {
            out.push(info(
                format!("settings.{}", d.rel),
                d,
                lookup(&view, d.rel),
                false,
            ));
        }
        for d in catalog::MACHINE {
            out.push(info(
                format!("settings.{}", d.rel),
                d,
                lookup(&view, d.rel),
                true,
            ));
        }
        for (p, m) in &self.settings.machine {
            let mv = to_json(m);
            for d in catalog::MACHINE {
                out.push(info(
                    format!("settings.machine.{p}.{}", d.rel),
                    d,
                    lookup(&mv, d.rel),
                    true,
                ));
            }
        }
        for l in self.launchers.own() {
            let lv = launcher_view(l);
            for d in catalog::LAUNCHER {
                out.push(info(
                    format!("launchers.{}.{}", l.name, d.rel),
                    d,
                    lookup(&lv, d.rel),
                    false,
                ));
            }
        }
        out
    }

    // ----- launchers -----------------------------------------------------------

    pub(crate) fn save_launchers(&mut self, new: Launchers, path: Option<String>) -> Result<()> {
        new.validate()
            .map_err(|m| ConfigError::invalid("launchers", m))?;
        let old = std::mem::replace(&mut self.launchers, new);
        if let Err(e) = self.save(ConfigFile::Launchers) {
            self.launchers = old;
            return Err(e);
        }
        self.notify(ConfigFile::Launchers, path);
        Ok(())
    }

    /// Add a new preset (appended). Fails if the name is taken (case-insensitive).
    pub fn launcher_create(&mut self, launcher: Launcher) -> Result<()> {
        launcher
            .validate()
            .map_err(|m| ConfigError::invalid(format!("launchers.{}", launcher.name), m))?;
        if self.launchers.name_taken(&launcher.name, None) {
            return Err(ConfigError::AlreadyExists(format!(
                "launcher {:?}",
                launcher.name
            )));
        }
        let mut new = self.launchers.clone();
        let path = format!("launchers.{}", launcher.name);
        new.add(launcher);
        self.save_launchers(new, Some(path))
    }

    /// Change some fields of a preset. `patch` maps field names (see
    /// [`Launcher`]) to new values.
    pub fn launcher_update(&mut self, name: &str, patch: &Map<String, Value>) -> Result<Launcher> {
        let idx = self
            .launchers
            .index_of(name)
            .ok_or_else(|| ConfigError::NotFound(format!("launcher {name:?}")))?;
        if self.launchers.launchers[idx].guest() {
            return Err(guest_protected());
        }
        // The side first: the other fields are the ones of the side in use.
        let mut l = self.launchers.launchers[idx].clone();
        let side = patch.get("play_style").cloned();
        if let Some(side) = side.and_then(|s| serde_json::from_value(s).ok()) {
            l = l.on(side);
        }
        let mut v = to_json(&l);
        let obj = v.as_object_mut().expect("launcher serializes to an object");
        for (field, value) in patch {
            let path = format!("launchers.{name}.{field}");
            let desc = catalog::find(catalog::LAUNCHER, field)
                .ok_or_else(|| ConfigError::UnknownPath(path.clone()))?;
            let value = normalize_launcher_field(field, value.clone());
            (desc.kind)()
                .check(&value)
                .map_err(|m| ConfigError::invalid(&path, m))?;
            let value = if field == "mods" {
                // A list of menu names in, the stored table out.
                let list: Vec<&str> = value
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let m = crate::Modifiers::parse_list(&list.join(","))
                    .map_err(|m| ConfigError::invalid(&path, m))?;
                to_json(&m)
            } else {
                value
            };
            obj.insert(field.clone(), value);
        }
        let updated: Launcher = serde_json::from_value(v)
            .map_err(|e| ConfigError::invalid(format!("launchers.{name}"), e.to_string()))?;
        updated
            .validate()
            .map_err(|m| ConfigError::invalid(format!("launchers.{name}"), m))?;
        if self.launchers.name_taken(&updated.name, Some(idx)) {
            return Err(ConfigError::AlreadyExists(format!(
                "launcher {:?}",
                updated.name
            )));
        }
        let mut new = self.launchers.clone();
        new.launchers[idx] = updated.clone();
        self.save_launchers(new, Some(format!("launchers.{}", updated.name)))?;
        Ok(updated)
    }

    /// Delete a preset (any of them but Guest). The last one besides Guest
    /// can't be deleted: the main menu needs one.
    pub fn launcher_delete(&mut self, name: &str) -> Result<Launcher> {
        let idx = self
            .launchers
            .index_of(name)
            .ok_or_else(|| ConfigError::NotFound(format!("launcher {name:?}")))?;
        if self.launchers.launchers[idx].guest() {
            return Err(guest_protected());
        }
        if self.launchers.own().count() <= 1 {
            return Err(ConfigError::Protected(
                "the last preset can't be deleted: add another first".into(),
            ));
        }
        let mut new = self.launchers.clone();
        let removed = new.launchers.remove(idx);
        self.save_launchers(new, Some(format!("launchers.{name}")))?;
        Ok(removed)
    }

    /// Copy a preset under a new name, inserted right after the original.
    pub fn launcher_duplicate(&mut self, name: &str, new_name: &str) -> Result<Launcher> {
        let idx = self
            .launchers
            .index_of(name)
            .ok_or_else(|| ConfigError::NotFound(format!("launcher {name:?}")))?;
        launchers::validate_name(new_name)
            .map_err(|m| ConfigError::invalid(format!("launchers.{new_name}"), m))?;
        if self.launchers.name_taken(new_name, None) {
            return Err(ConfigError::AlreadyExists(format!("launcher {new_name:?}")));
        }
        let mut copy = self.launchers.launchers[idx].clone();
        copy.name = new_name.to_string();
        copy.joined.clear();
        let mut new = self.launchers.clone();
        new.launchers.insert(idx + 1, copy.clone());
        self.save_launchers(new, Some(format!("launchers.{new_name}")))?;
        Ok(copy)
    }

    // ----- bindings ------------------------------------------------------------

    fn save_bindings(&mut self, new: BindingTable) -> Result<()> {
        let old = std::mem::replace(&mut self.bindings, new);
        if let Err(e) = self.save(ConfigFile::Bindings) {
            self.bindings = old;
            return Err(e);
        }
        self.notify(ConfigFile::Bindings, None);
        Ok(())
    }

    /// Add a binding. Returns false if it was already there.
    pub fn binding_add(&mut self, b: PlayerBinding) -> Result<bool> {
        if !(1..=4).contains(&b.player) {
            return Err(ConfigError::invalid(
                "bindings.player",
                format!("player must be 1-4, got {}", b.player),
            ));
        }
        if self.bindings.bindings.contains(&b) {
            return Ok(false);
        }
        let mut new = self.bindings.clone();
        new.add(b.player, b.layer, b.action, b.binding);
        self.save_bindings(new)?;
        Ok(true)
    }

    /// Remove a binding. Returns false if it wasn't there.
    pub fn binding_remove(&mut self, b: &PlayerBinding) -> Result<bool> {
        if !self.bindings.bindings.contains(b) {
            return Ok(false);
        }
        let mut new = self.bindings.clone();
        new.bindings.retain(|x| x != b);
        self.save_bindings(new)?;
        Ok(true)
    }

    /// Replace all bindings with the built-in defaults.
    pub fn bindings_reset(&mut self) -> Result<()> {
        self.save_bindings(BindingTable::defaults())
    }

    // ----- profile -------------------------------------------------------------

    /// Apply `f` to the profile, then save and notify. `f`'s result is returned.
    pub fn update_profile<R>(
        &mut self,
        path: &str,
        f: impl FnOnce(&mut Profile) -> R,
    ) -> Result<R> {
        let mut new = self.profile.clone();
        let r = f(&mut new);
        let old = std::mem::replace(&mut self.profile, new);
        if let Err(e) = self.save(ConfigFile::Profile) {
            self.profile = old;
            return Err(e);
        }
        self.notify(ConfigFile::Profile, Some(path.to_string()));
        Ok(r)
    }

    /// Mark a song (path relative to its song root) as a favorite. Returns false if it already was.
    pub fn favorite_add(&mut self, song: &str) -> Result<bool> {
        let song = check_song(song)?;
        self.update_profile("profile.favorites", |p| p.favorites.insert(song))
    }

    /// Unmark a favorite. Returns false if it wasn't one.
    pub fn favorite_remove(&mut self, song: &str) -> Result<bool> {
        let song = song.to_string();
        self.update_profile("profile.favorites", |p| p.favorites.remove(&song))
    }

    /// Add a song to a collection, creating the collection if needed.
    /// Returns false if the song was already in it.
    pub fn collection_add(&mut self, collection: &str, song: &str) -> Result<bool> {
        let name = check_collection(collection)?;
        let song = check_song(song)?;
        self.update_profile(&format!("profile.collections.{name}"), |p| {
            let c = p.collections.entry(name.clone()).or_default();
            let add = !c.contains(&song);
            if add {
                c.push(song);
            }
            add
        })
    }

    /// Create an empty collection. Returns false if it already existed.
    pub fn collection_create(&mut self, collection: &str) -> Result<bool> {
        let name = check_collection(collection)?;
        self.update_profile(&format!("profile.collections.{name}"), |p| {
            let new = !p.collections.contains_key(&name);
            p.collections.entry(name).or_default();
            new
        })
    }

    /// Remove a song from a collection. Returns false if it wasn't in it.
    pub fn collection_remove(&mut self, collection: &str, song: &str) -> Result<bool> {
        if !self.profile.collections.contains_key(collection) {
            return Err(ConfigError::NotFound(format!("collection {collection:?}")));
        }
        let (name, song) = (collection.to_string(), song.to_string());
        self.update_profile(&format!("profile.collections.{name}"), |p| {
            let c = p.collections.get_mut(&name).expect("checked above");
            let before = c.len();
            c.retain(|s| *s != song);
            c.len() != before
        })
    }

    /// Delete a whole collection (the songs themselves are untouched).
    pub fn collection_delete(&mut self, collection: &str) -> Result<Vec<String>> {
        if !self.profile.collections.contains_key(collection) {
            return Err(ConfigError::NotFound(format!("collection {collection:?}")));
        }
        let name = collection.to_string();
        self.update_profile(&format!("profile.collections.{name}"), |p| {
            p.collections.remove(&name).unwrap_or_default()
        })
    }

    /// Count a play of `song` now.
    pub fn record_play(&mut self, song: &str) -> Result<()> {
        let song = check_song(song)?;
        let now = crate::now_unix();
        self.update_profile("profile.songs", |p| p.record_play(&song, now))
    }

    /// Counts a play by `player` (the preset's name) with `steps` arrows hit
    /// on the local `day`, and returns their totals (plays, sessions, steps,
    /// steps today).
    pub fn record_player_play(
        &mut self,
        player: &str,
        day: &str,
        steps: u32,
    ) -> Result<crate::profile::PlayerStats> {
        let now = crate::now_unix();
        self.update_profile("profile.players", |p| {
            p.record_player_play(player, day, now, steps)
        })
    }

    /// Adds a play to `player`'s skill history (keeping the last
    /// [`crate::SKILL_PLAYS`] of each side).
    pub fn record_skill_play(&mut self, player: &str, play: crate::SkillPlay) -> Result<()> {
        self.update_profile("profile.players", |p| {
            let v = &mut p.players.entry(player.to_string()).or_default().skill;
            v.push(play);
            crate::sides::trim_skill_plays(v);
        })?;
        crate::moments::save(&self.dir, &self.profile)
    }

    /// Writes the files kept beside `profile.toml`.
    pub(crate) fn save_beside_profile(&self) -> Result<()> {
        self.profile.timed.save(&self.dir)?;
        self.profile.training.save(&self.dir)?;
        crate::moments::save(&self.dir, &self.profile)
    }

    /// Changes what training remembers of `player` on the keyboard or the
    /// pad, and saves it.
    pub fn update_training(
        &mut self,
        player: &str,
        keys: bool,
        f: impl FnOnce(&mut crate::Trained),
    ) -> Result<()> {
        f(self.profile.training.of_mut(player, keys));
        self.profile.training.save(&self.dir)
    }

    /// Whether the plays' moments have ever been measured here (else the
    /// game does it once from the play log).
    pub fn has_moments(&self) -> bool {
        crate::moments::saved(&self.dir)
    }

    /// Changes the skill plays and their moments (`f` gets every player's
    /// totals by name) and saves both.
    pub fn update_skill_plays(
        &mut self,
        f: impl FnOnce(&mut std::collections::BTreeMap<String, crate::PlayerStats>),
    ) -> Result<()> {
        self.update_profile("profile.players", |p| f(&mut p.players))?;
        crate::moments::save(&self.dir, &self.profile)
    }

    /// Keep (`1`) or discard (`-1`) a held "someone else?" play of
    /// `player`'s, found by its time.
    pub fn set_skill_verdict(&mut self, player: &str, at: u64, verdict: i8) -> Result<()> {
        self.update_profile("profile.players", |p| {
            if let Some(d) = p.players.get_mut(player) {
                for s in d.skill.iter_mut().filter(|s| s.at == at) {
                    s.verdict = verdict;
                }
            }
        })
    }

    /// Remembers `player`'s Up Next pick (`comfy`, `solid`, `spicy`,
    /// `wheel`, `retry`, `switch`).
    pub fn set_up_next(&mut self, player: &str, pick: &str) -> Result<()> {
        if self.profile.up_next(player) == pick {
            return Ok(());
        }
        self.update_profile("profile.players", |p| {
            p.players.entry(player.to_string()).or_default().up_next = pick.to_string();
        })
    }

    /// A key that doesn't say its side is about the one `profile` has in use.
    fn with_side(&self, profile: &str, mut key: ScoreKey) -> ScoreKey {
        let side = || self.launchers.find(profile).map(|l| l.play_style);
        key.side = key.side.or_else(|| Some(side().unwrap_or_default()));
        key
    }

    /// Store a score as `profile`'s (the launcher preset's name) if it's a
    /// new best for that profile; says whether it is a new best and a new
    /// machine record.
    pub fn record_score(
        &mut self,
        profile: &str,
        key: ScoreKey,
        score: Score,
    ) -> Result<ScoreOutcome> {
        let key = self.with_side(profile, key);
        check_song(&key.song)?;
        if !(0.0..=100.0).contains(&score.percent) {
            return Err(ConfigError::invalid(
                "profile.scores.percent",
                "percent must be 0-100",
            ));
        }
        let o = self.update_profile("profile.scores", |p| p.record_score(profile, key, score))?;
        self.profile.timed.save(&self.dir)?;
        Ok(o)
    }

    /// A play scored under every timing: saved in every speed tier its speed
    /// mod counts in (1X, X, ANY). Returns the tiers, narrowest first, as they
    /// went under the timing in use.
    pub fn record_timed_scores(
        &mut self,
        profile: &str,
        key: ScoreKey,
        scores: Vec<(JudgeTiming, Score)>,
    ) -> Result<Vec<(crate::SpeedTier, ScoreOutcome)>> {
        let key = self.with_side(profile, key);
        check_song(&key.song)?;
        if scores
            .iter()
            .any(|(_, s)| !(0.0..=100.0).contains(&s.percent))
        {
            return Err(ConfigError::invalid(
                "profile.scores.percent",
                "percent must be 0-100",
            ));
        }
        let tiers = self.update_profile("profile.scores", |p| {
            p.record_timed_scores(profile, key, scores)
        })?;
        self.profile.timed.save(&self.dir)?;
        Ok(tiers)
    }

    /// Changes the bests under the timings `profile.toml` doesn't hold, and
    /// saves them.
    pub fn update_timed_scores(&mut self, f: impl FnOnce(&mut Profile)) -> Result<()> {
        let mut new = self.profile.clone();
        f(&mut new);
        self.profile.timed = new.timed;
        self.profile.timed.save(&self.dir)
    }

    /// Changes anything about the players' results and saves all of it:
    /// `profile.toml` and the files beside it.
    pub fn update_results<R>(&mut self, f: impl FnOnce(&mut Profile) -> R) -> Result<R> {
        let r = self.update_profile("profile", f)?;
        crate::moments::save(&self.dir, &self.profile)?;
        self.profile.timed.save(&self.dir)?;
        self.profile.training.save(&self.dir)?;
        Ok(r)
    }

    // ----- what follows a player to another PC ----------------------------------

    /// The choices of preset `name` and of this PC that follow a player:
    /// speed, levels and modifiers, the gameplay settings, the theme,
    /// favorites and collections. Not in it, because they belong to the PC:
    /// graphics, sound, offsets, pads and keys, song folders.
    pub fn followed(&self, name: &str) -> Option<Value> {
        let l = &self.launchers.launchers[self.launchers.index_of(name)?];
        let mut launcher = to_json(l);
        let o = launcher.as_object_mut()?;
        for k in PRESET_STAYS {
            o.remove(*k);
        }
        // The settings of a side go under that side, in use or not.
        if let Some(side) = to_json(&l.sides()[&l.play_style]).as_object() {
            o.retain(|k, _| !side.contains_key(k));
        }
        o.insert("sides".into(), to_json(&l.sides()));
        let mut gameplay = to_json(&self.settings.gameplay);
        if let Some(o) = gameplay.as_object_mut() {
            for k in GAMEPLAY_STAYS {
                o.remove(*k);
            }
            for k in ["noteskin_p2", "noteskin_p3", "noteskin_p4"] {
                o.entry(k).or_insert(Value::Null);
            }
        }
        Some(serde_json::json!({
            "preset": launcher,
            "gameplay": gameplay,
            "accuracy_position": to_json(&self.settings.video.accuracy_position),
            "theme": to_json(&self.settings.theme),
            "favorites": to_json(&self.profile.favorites),
            "collections": to_json(&self.profile.collections),
        }))
    }

    /// Takes over what [`followed`](Self::followed) gave on another PC.
    /// Anything this version doesn't know or that isn't valid is left as it
    /// is here.
    pub fn apply_followed(&mut self, name: &str, v: &Value) -> Result<()> {
        let v = &whole(v);
        if let Some(idx) = self.launchers.index_of(name) {
            let mut new = self.launchers.clone();
            let mut l = merged(&new.launchers[idx], &v["preset"], PRESET_STAYS);
            l.take_sides(&v["preset"]["sides"]);
            if l.validate().is_ok() {
                new.launchers[idx] = l;
                self.save_launchers(new, Some(format!("launchers.{name}")))?;
            }
        }
        let mut new = self.settings.clone();
        new.gameplay = merged(&new.gameplay, &v["gameplay"], GAMEPLAY_STAYS);
        new.theme = merged(&new.theme, &v["theme"], &[]);
        if let Ok(p) = serde_json::from_value(v["accuracy_position"].clone()) {
            new.video.accuracy_position = p;
        }
        let old = std::mem::replace(&mut self.settings, new);
        if let Err(e) = self.save(ConfigFile::Settings) {
            self.settings = old;
            return Err(e);
        }
        self.profile.timing = self.settings.gameplay.timing;
        self.notify(ConfigFile::Settings, None);
        self.update_profile("profile", |p| {
            if let Ok(f) = serde_json::from_value(v["favorites"].clone()) {
                p.favorites = f;
            }
            if let Ok(c) = serde_json::from_value(v["collections"].clone()) {
                p.collections = c;
            }
        })
    }

    // ----- schema --------------------------------------------------------------

    /// JSON schema of a config file's TOML contents.
    pub fn json_schema(file: ConfigFile) -> Value {
        let schema = match file {
            ConfigFile::Settings => schemars::schema_for!(Settings),
            ConfigFile::Launchers => schemars::schema_for!(Launchers),
            ConfigFile::Bindings => schemars::schema_for!(BindingTable),
            ConfigFile::Profile => schemars::schema_for!(Profile),
        };
        to_json(&schema)
    }

    /// Replace in-memory state wholesale (used by import), save and notify.
    pub(crate) fn replace_all(
        &mut self,
        settings: Settings,
        launchers: Launchers,
        bindings: BindingTable,
        mut profile: Profile,
    ) -> Result<()> {
        profile.sort_sides(&launchers);
        launchers
            .validate()
            .map_err(|m| ConfigError::invalid("launchers", m))?;
        self.settings = settings;
        self.launchers = launchers;
        self.launchers.add_guest();
        self.launchers.ensure_not_empty();
        self.bindings = bindings;
        self.profile = profile;
        self.profile.timing = self.settings.gameplay.timing;
        self.save_all()?;
        self.save_beside_profile()?;
        for f in ConfigFile::ALL {
            self.notify(f, None);
        }
        Ok(())
    }
}

fn is_setting_leaf(rest: &[&str]) -> bool {
    let rel = match rest {
        ["machine", _, tail @ ..] => {
            return catalog::find(catalog::MACHINE, &tail.join(".")).is_some()
        }
        _ => rest.join("."),
    };
    catalog::find_shared(&rel)
        .or_else(|| catalog::find(catalog::MACHINE, &rel))
        .is_some()
}

fn check_song(song: &str) -> Result<String> {
    let s = song.trim().replace('\\', "/");
    let s = s.trim_matches('/');
    if s.is_empty()
        || s.split('/').any(|p| p == ".." || p == "." || p.is_empty())
        || s.contains(':')
    {
        return Err(ConfigError::invalid(
            "song",
            format!("{song:?} is not a song path relative to a song folder, e.g. \"Pack/Song\""),
        ));
    }
    Ok(s.to_string())
}

fn check_collection(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() || n.contains('.') || n.chars().any(char::is_control) || n.chars().count() > 64
    {
        return Err(ConfigError::invalid(
            "collection",
            "collection names are 1-64 characters without '.'",
        ));
    }
    Ok(n.to_string())
}

/// Play mode settings accept labels ("2P DOUBLE") as well as keys.
/// File in the config dir whose modification asks the game to rescan songs.
const RESCAN_REQUEST: &str = "rescan.request";

fn normalize_setting(rel: &str, value: Value) -> Value {
    let key = |v: &Value| -> Option<Value> {
        v.as_str()
            .and_then(PlayMode::parse)
            .map(|m| Value::from(m.key()))
    };
    match rel {
        "launcher.default_mode" => key(&value).unwrap_or(value),
        // "H.264", "AV1" and "H264" are accepted for the optimizer's video.
        "optimizer.video" => match value.as_str().and_then(crate::OptimizerVideo::parse) {
            Some(v) => Value::from(v.key()),
            None => value,
        },
        r if r.starts_with("launcher.default_speed_p") => match value
            .as_str()
            .and_then(|s| s.parse::<crate::SpeedMod>().ok())
        {
            Some(s) => Value::from(s.to_string()),
            None => value,
        },
        "launcher.hidden_modes" => match value {
            Value::Array(items) => {
                Value::Array(items.into_iter().map(|v| key(&v).unwrap_or(v)).collect())
            }
            v => v,
        },
        // Colours are stored as "#RRGGBB" whatever form they came in.
        r if r.starts_with("theme.colors.") || r.starts_with("theme.players.") => match value
            .as_str()
            .and_then(|s| s.parse::<crate::theme::Rgb>().ok())
        {
            Some(c) => Value::from(c.to_string()),
            None => value,
        },
        _ => value,
    }
}

fn normalize_launcher_field(field: &str, value: Value) -> Value {
    if field == "speed_mod" {
        if let Some(s) = value
            .as_str()
            .and_then(|s| s.parse::<crate::SpeedMod>().ok())
        {
            return Value::from(s.to_string());
        }
    }
    value
}

fn parse_toml<T: DeserializeOwned>(text: &str) -> std::result::Result<T, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

/// A preset as the config API shows it: its file fields, with `mods` as a
/// list of menu names (what [`Store::launcher_update`] takes).
fn launcher_view(l: &Launcher) -> Value {
    let mut v = to_json(l);
    if let Some(o) = v.as_object_mut() {
        o.insert("mods".into(), Value::from(l.mods.to_list()));
        o.entry("noteskin").or_insert(Value::Null);
        o.entry("fast_slow").or_insert(Value::Null);
        if let (Some(Value::Object(o)), Some(s)) = (o.get_mut("other_side"), &l.other_side) {
            o.insert("mods".into(), Value::from(s.mods.to_list()));
        }
    }
    v
}

pub(crate) fn to_json<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("config types serialize to JSON")
}

fn navigate(mut v: Value, segs: &[&str]) -> Option<Value> {
    for s in segs {
        v = match v {
            Value::Object(mut m) => m.remove(*s)?,
            Value::Array(mut a) => {
                let i: usize = s.parse().ok()?;
                (i < a.len()).then(|| a.swap_remove(i))?
            }
            _ => return None,
        };
    }
    Some(v)
}

fn lookup(v: &Value, rel: &str) -> Option<Value> {
    navigate(v.clone(), &rel.split('.').collect::<Vec<_>>())
}

/// Set `value` at `pointer` inside `root`, creating the last key; `null`
/// removes the key (optional fields).
fn set_at(root: &mut Value, pointer: &[String], value: Value) -> std::result::Result<(), String> {
    let (last, parents) = pointer.split_last().ok_or("empty path")?;
    let mut cur = root;
    for p in parents {
        cur = cur
            .as_object_mut()
            .and_then(|m| m.get_mut(p))
            .ok_or_else(|| format!("missing section {p:?}"))?;
    }
    let obj = cur.as_object_mut().ok_or("not a section")?;
    if value.is_null() {
        obj.remove(last);
    } else {
        obj.insert(last.clone(), value);
    }
    Ok(())
}

/// Why Guest can't be changed or deleted.
fn guest_protected() -> ConfigError {
    ConfigError::Protected(
        "Guest comes with the game: it can't be edited or deleted, only hidden (settings.launcher.show_guest)"
            .into(),
    )
}
