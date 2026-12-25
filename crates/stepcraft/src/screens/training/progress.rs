//! What training remembers of a player: `training.json` in the config
//! folder, per profile and per kind of controller. The profile's own skill
//! rating comes from songs only and is not touched.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use stepcraft_config::{ConfigStore, Launcher};
use stepcraft_gameplay::abilities::{self, Known};
use stepcraft_gameplay::skill::Verdict;
use stepcraft_gameplay::training::{Know, Lesson};

const FILE: &str = "training.json";
/// Lessons remembered (so the same one doesn't come again at once).
const RECENT: usize = 6;

/// A measured limit: steps a second, how unsure (doublings), and when.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    pub speed: f64,
    pub unsure: f64,
    pub at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub limits: BTreeMap<String, Limit>,
    pub spread_ms: Option<f64>,
    pub recent: Vec<String>,
    /// The Intro was finished.
    pub intro: bool,
    /// When the last assessment was.
    pub assessed: Option<u64>,
    pub runs: u32,
    pub steps: u64,
}

/// `profiles[name]["pad" or "keys"]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    pub profiles: BTreeMap<String, BTreeMap<String, Saved>>,
}

fn kind(keys: bool) -> &'static str {
    if keys {
        "keys"
    } else {
        "pad"
    }
}

impl File {
    pub fn load(store: &ConfigStore) -> File {
        let path = store.dir().join(FILE);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return File::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            log::warn!("{}: {e}; starting over", path.display());
            // Kept for whoever wants to look at it.
            let _ = std::fs::rename(&path, path.with_extension("json.broken"));
            File::default()
        })
    }

    pub fn save(&self, store: &ConfigStore) {
        let path = store.dir().join(FILE);
        let text = serde_json::to_string_pretty(self).unwrap_or_default();
        if let Err(e) = stepcraft_config::atomic_write(&path, text.as_bytes()) {
            log::warn!("{}: {e}", path.display());
        }
    }

    pub fn of(&self, profile: &str, keys: bool) -> Saved {
        self.profiles
            .get(profile)
            .and_then(|p| p.get(kind(keys)))
            .cloned()
            .unwrap_or_default()
    }

    pub fn of_mut(&mut self, profile: &str, keys: bool) -> &mut Saved {
        self.profiles
            .entry(profile.to_string())
            .or_default()
            .entry(kind(keys).to_string())
            .or_default()
    }
}

/// Two estimates of the same thing: the surer one counts more.
fn both(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let (wa, wb) = (a.1.powi(-2), b.1.powi(-2));
    (
        ((a.0.log2() * wa + b.0.log2() * wb) / (wa + wb)).exp2(),
        (wa + wb).powf(-0.5),
    )
}

impl Saved {
    /// What is known of the player: the songs played and training so far.
    pub fn know(&self, store: &ConfigStore, l: &Launcher, keys: bool, now: u64) -> Know {
        let profile = store.profile();
        let e = crate::skill::estimate(profile, l, keys);
        let plays = crate::skill::plays_for(profile, l, now);
        let up_close: Vec<_> = plays
            .iter()
            .filter(|p| p.keyboard == keys)
            .enumerate()
            .filter(|(k, _)| {
                matches!(
                    e.verdicts.get(*k),
                    Some(Verdict::Counted | Verdict::Confirmed)
                )
            })
            .filter_map(|(_, p)| p.moments.as_deref())
            .collect();
        let readings = abilities::read(up_close.iter().copied());
        let mut know = Know {
            keys,
            spread_ms: self.spread_ms,
            recent: self
                .recent
                .iter()
                .filter_map(|r| Lesson::from_id(r))
                .collect(),
            ..Know::default()
        };
        if know.spread_ms.is_none() {
            let mut s: Vec<f64> = readings.iter().filter_map(|r| r.spread_ms).collect();
            s.sort_by(f64::total_cmp);
            know.spread_ms = s.get(s.len() / 2).copied();
        }
        for lesson in Lesson::ALL {
            let song = lesson.ability().and_then(|a| {
                let r = readings
                    .iter()
                    .find(|r| r.ability == a && r.known != Known::NotYet)?;
                let wide = (r.range.1 / r.range.0).log2() / 2.56;
                let mut sd = if wide.is_finite() { wide } else { 0.5 };
                sd = sd.clamp(if r.known == Known::Well { 0.12 } else { 0.3 }, 0.7);
                // Never pushed: it is faster than that, unclear by how much.
                Some(if r.untested {
                    (r.limit * 1.12, sd.max(0.35))
                } else {
                    (r.limit, sd)
                })
            });
            let trained = self.limits.get(lesson.id()).map(|l| {
                let days = now.saturating_sub(l.at) as f64 / 86_400.0;
                (l.speed, l.unsure.max(0.05).hypot(0.01 * days))
            });
            let v = match (song, trained) {
                (Some(a), Some(b)) => both(a, b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => continue,
            };
            if v.0.is_finite() && v.0 > 0.0 {
                know.limits.insert(lesson, v);
            }
        }
        know
    }

    /// Keeps what a run showed: `know` after it, of the lessons `measured`.
    pub fn learned(&mut self, know: &Know, measured: &[Lesson], now: u64) {
        for l in measured {
            if let Some((speed, unsure)) = know.limits.get(l) {
                self.limits.insert(
                    l.id().to_string(),
                    Limit {
                        speed: *speed,
                        unsure: *unsure,
                        at: now,
                    },
                );
            }
        }
        self.spread_ms = know.spread_ms;
    }

    pub fn did(&mut self, l: Lesson) {
        self.recent.push(l.id().to_string());
        let n = self.recent.len().saturating_sub(RECENT);
        self.recent.drain(..n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_by_profile_and_controller() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path()).unwrap();
        let l = store.default_launcher().clone();
        let mut f = File::load(&store);
        assert_eq!(f, File::default());
        let know = Know {
            limits: [(Lesson::Streams, (5.0, 0.1))].into(),
            spread_ms: Some(20.0),
            ..Know::default()
        };
        let s = f.of_mut(&l.name, false);
        s.learned(&know, &[Lesson::Streams, Lesson::Jumps], 1000);
        for _ in 0..9 {
            s.did(Lesson::Jumps);
        }
        assert_eq!(s.recent.len(), RECENT);
        f.save(&store);
        let f = File::load(&store);
        let k = f.of(&l.name, false).know(&store, &l, false, 1000);
        assert_eq!(k.limits.len(), 1);
        assert!((k.streams() - 5.0).abs() < 0.2, "{}", k.streams());
        assert_eq!(k.recent, vec![Lesson::Jumps; RECENT]);
        // The keyboard is something else.
        assert_eq!(f.of(&l.name, true), Saved::default());
        // A month later it is less sure.
        let later = f.of(&l.name, false).know(&store, &l, false, 1000 + 86_400 * 30);
        assert!(later.limits[&Lesson::Streams].1 > 0.3);
    }

    #[test]
    fn a_broken_file_is_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path()).unwrap();
        std::fs::write(dir.path().join(FILE), "{nope").unwrap();
        assert_eq!(File::load(&store), File::default());
        assert!(dir.path().join("training.json.broken").is_file());
    }
}
