//! stepcraft-config: the config model and the single config API shared by the
//! game, the launcher GUI and the MCP server. See docs/SPEC.md.
//!
//! Config lives as TOML files in one directory ([`default_config_dir`]):
//!
//! | file | contents |
//! |---|---|
//! | `settings.toml` | [`Settings`]: video, gameplay, MCP, and per-machine values under `[machine.<platform>]` |
//! | `launchers.toml` | [`Launchers`]: launcher presets |
//! | `bindings.toml` | [`BindingTable`]: input bindings |
//! | `profile.toml` | [`Profile`]: play counts, favorites, collections, best scores |
//! | `training.json` | [`training`]: what training mode remembers |
//! | `timing-scores.json` | [`timed_scores`]: best scores under the other timings, rebuilt from the play log when missing |
//! | `skill-moments.json` | [`moments`]: what the skill rating learns from, rebuilt from the play log when missing |
//!
//! [`ConfigStore`] is the one API over all of it: typed accessors, path based
//! `get`/`set`/`list`, launcher/binding/profile operations, change
//! notifications, and `.stepcraft` bundle export/import.
//!
//! ```no_run
//! use stepcraft_config::ConfigStore;
//! let mut store = ConfigStore::open_default()?;
//! store.set("settings.audio.global_offset_ms", serde_json::json!(-12.0))?;
//! store.set("launchers.C450.max", serde_json::json!(12))?;
//! for preset in store.launchers_sorted().iter().rev() {
//!     println!("{} {}", preset.name, preset.range_label());
//! }
//! # Ok::<(), stepcraft_config::ConfigError>(())
//! ```

#![forbid(unsafe_code)]

pub mod assets;
pub mod bindings;
pub mod bundle;
pub mod catalog;
mod fsutil;
pub mod launchers;
pub mod lights;
pub mod mods;
pub mod moments;
pub mod profile;
pub mod settings;
pub mod sides;
pub mod speed;
mod store;
pub mod theme;
pub mod timed_scores;
pub mod training;
pub mod version;

use std::path::{Path, PathBuf};

pub use bindings::{BindingTable, PlayMode};
pub use bundle::{BundleManifest, ExportOptions, ImportOptions, ImportReport};
pub use catalog::{SettingInfo, ValueKind};
pub use fsutil::{atomic_write, current_platform, default_config_dir, now_unix, rfc3339, HOME_ENV};
pub use launchers::{
    preset_order, DifficultyMode, FailSetting, Launcher, Launchers, PlayStyle, GUEST_LAUNCHER,
};
pub use lights::{
    LedRange, LightsDriver, LightsSettings, WledProtocol, LIGHT_NAMES, PACTO_HOST, PACTO_PORT,
};
pub use mods::Modifiers;
pub use moments::{Moment, Moments, Tally};
pub use profile::{
    PlayerStats, Profile, Score, ScoreEntry, ScoreKey, ScoreOutcome, SkillPlay, SongStats,
    SpeedTier, SKILL_PLAYS,
};
pub use settings::{
    on_small_board, AccuracyPosition, CoachVoice, DeviceRole, DeviceRule, HeavyPresets,
    InputSettings, JudgeTiming, LauncherSettings, MachineSettings, MachineVisualizerApp, MenuStyle,
    OptimizerSettings, OptimizerVideo, Quality, Resolution, Settings, SongBackground, SpinAxis,
    SpinDevice, TargetFps, UpdateMode, UpdateSettings, VideoSettings, VisualizerKind,
    VisualizerPresets, VisualizerResolution,
};
pub use sides::{Filed, Pair, SideAnswers, SideSettings};
pub use speed::SpeedMod;
pub use store::{ConfigChange, ConfigFile, ConfigStore};
pub use theme::{PlayerColors, Rgb, ThemeColors, ThemeFonts, ThemeSettings};
pub use timed_scores::TimedScores;
pub use training::{Trained, TrainedLimit, Training};
pub use version::{version_label, Version};

/// Errors from the config API.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}: parse error: {message}")]
    Parse { path: PathBuf, message: String },
    /// A path that doesn't name anything (for `get`) or isn't settable (for `set`).
    #[error("unknown config path {0:?}")]
    UnknownPath(String),
    /// A value that failed validation.
    #[error("invalid value for {path}: {message}")]
    Invalid { path: String, message: String },
    #[error("not found: {0}")]
    NotFound(String),
    #[error("already exists: {0}")]
    AlreadyExists(String),
    /// An operation refused to protect required data (e.g. deleting Guest).
    #[error("not allowed: {0}")]
    Protected(String),
    #[error("bundle: {0}")]
    Bundle(String),
}

impl ConfigError {
    pub(crate) fn io(path: &Path, source: std::io::Error) -> Self {
        ConfigError::Io {
            path: path.to_path_buf(),
            source,
        }
    }

    pub(crate) fn invalid(path: impl Into<String>, message: impl Into<String>) -> Self {
        ConfigError::Invalid {
            path: path.into(),
            message: message.into(),
        }
    }
}

/// Result alias for the config API.
pub type Result<T, E = ConfigError> = std::result::Result<T, E>;
