//! What training mode remembers of each profile: `training.json` next to
//! `profile.toml`, apart for the dance pad and the keyboard.

use std::collections::BTreeMap;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Result;

pub(crate) const FILE: &str = "training.json";
/// Lessons remembered (so the same one doesn't come again at once).
const RECENT: usize = 6;

/// A measured limit: steps a second, how unsure (doublings), and when.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TrainedLimit {
    pub speed: f64,
    pub unsure: f64,
    pub at: u64,
}

/// One profile's training on one kind of controller.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Trained {
    /// By lesson id; `<id>.often` is how often its groups may come.
    pub limits: BTreeMap<String, TrainedLimit>,
    pub spread_ms: Option<f64>,
    /// Lessons done lately, newest last.
    pub recent: Vec<String>,
    /// The share of the limits left when everything is mixed.
    pub mix: Option<f64>,
    /// The Intro was finished.
    pub intro: bool,
    /// Its parts that weren't learned yet, by id.
    pub unfinished: Vec<String>,
    /// When the last assessment was.
    pub assessed: Option<u64>,
    /// The song level all of it comes to, and when that was measured: where
    /// the skill rating starts.
    pub level: Option<f64>,
    pub level_at: u64,
    /// Best last test per lesson, 1 to 3.
    pub medals: BTreeMap<String, u8>,
    /// Fastest that went well per lesson (steps a second).
    pub best: BTreeMap<String, f64>,
    pub runs: u32,
    pub steps: u64,
    pub best_combo: u32,
    /// The last day trained (`YYYY-MM-DD`) and how many in a row.
    pub day: String,
    pub days: u32,
}

impl Trained {
    /// Takes in the same profile's training from another PC: the newer
    /// measurements and the better medals and speeds.
    pub fn merge(&mut self, other: &Trained) {
        for (id, l) in &other.limits {
            if self.limits.get(id).is_none_or(|mine| mine.at < l.at) {
                self.limits.insert(id.clone(), *l);
            }
        }
        for (id, m) in &other.medals {
            let mine = self.medals.entry(id.clone()).or_default();
            *mine = (*mine).max(*m);
        }
        for (id, b) in &other.best {
            let mine = self.best.entry(id.clone()).or_default();
            *mine = mine.max(*b);
        }
        if other.level_at > self.level_at {
            self.level = other.level;
            self.level_at = other.level_at;
        }
        // Days compare as text (YYYY-MM-DD).
        if other.day > self.day {
            self.day = other.day.clone();
            self.days = other.days;
            self.recent = other.recent.clone();
            self.spread_ms = other.spread_ms.or(self.spread_ms);
        } else if other.day == self.day {
            self.days = self.days.max(other.days);
        }
        self.intro |= other.intro;
        self.assessed = self.assessed.max(other.assessed);
        self.runs = self.runs.max(other.runs);
        self.steps = self.steps.max(other.steps);
        self.best_combo = self.best_combo.max(other.best_combo);
    }
}

impl Trained {
    /// Nothing was trained yet.
    pub fn is_new(&self) -> bool {
        self.runs == 0
    }

    pub fn did(&mut self, lesson: &str) {
        self.recent.push(lesson.to_string());
        let n = self.recent.len().saturating_sub(RECENT);
        self.recent.drain(..n);
    }

    /// Counts `today` (`yesterday` keeps the row of days going).
    pub fn train_on(&mut self, today: &str, yesterday: &str) {
        if self.day == today {
            return;
        }
        self.days = if self.day == yesterday {
            self.days + 1
        } else {
            1
        };
        self.day = today.to_string();
    }
}

/// `profile -> "pad" or "keys" -> Trained`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Training {
    pub profiles: BTreeMap<String, BTreeMap<String, Trained>>,
}

pub(crate) fn kind(keys: bool) -> &'static str {
    if keys {
        "keys"
    } else {
        "pad"
    }
}

impl Training {
    pub fn of(&self, profile: &str, keys: bool) -> Option<&Trained> {
        self.profiles.get(profile)?.get(kind(keys))
    }

    pub fn of_mut(&mut self, profile: &str, keys: bool) -> &mut Trained {
        self.profiles
            .entry(profile.to_string())
            .or_default()
            .entry(kind(keys).to_string())
            .or_default()
    }

    pub(crate) fn load(dir: &Path) -> Training {
        let path = dir.join(FILE);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Training::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            // Starts over; the broken one is kept for whoever wants to look.
            let _ = std::fs::rename(&path, path.with_extension("json.broken"));
            Training::default()
        })
    }

    pub(crate) fn save(&self, dir: &Path) -> Result<()> {
        let text = serde_json::to_string_pretty(self).unwrap_or_default();
        crate::atomic_write(&dir.join(FILE), text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ConfigStore;

    #[test]
    fn kept_by_profile_and_controller() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConfigStore::open(dir.path()).unwrap();
        store
            .update_training("Sam", false, |t| {
                t.runs = 1;
                for _ in 0..9 {
                    t.did("jumps");
                }
            })
            .unwrap();
        let store = ConfigStore::open(dir.path()).unwrap();
        let t = &store.profile().training;
        assert_eq!(t.of("Sam", false).unwrap().recent.len(), RECENT);
        assert!(t.of("Sam", true).is_none());
        // Not in the profile's own file, which older versions read too.
        let toml = std::fs::read_to_string(dir.path().join("profile.toml")).unwrap();
        assert!(!toml.contains("jumps"));
    }

    #[test]
    fn a_broken_file_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "{nope").unwrap();
        assert_eq!(Training::load(dir.path()), Training::default());
        assert!(dir.path().join("training.json.broken").is_file());
    }

    #[test]
    fn days_in_a_row() {
        let mut t = Trained::default();
        t.train_on("2026-12-25", "2026-12-24");
        t.train_on("2026-12-25", "2026-12-24");
        assert_eq!(t.days, 1);
        t.train_on("2026-12-26", "2026-12-25");
        assert_eq!(t.days, 2);
        t.train_on("2026-12-29", "2026-12-28");
        assert_eq!(t.days, 1);
    }
}
