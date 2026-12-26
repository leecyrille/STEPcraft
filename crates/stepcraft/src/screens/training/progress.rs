//! What is known of a player from their songs and from training, and what a
//! run adds to it ([`stepcraft_config::training`]).

use stepcraft_config::{ConfigStore, Launcher, Trained, TrainedLimit};
use stepcraft_gameplay::abilities::{self, Known};
use stepcraft_gameplay::skill::Verdict;
use stepcraft_gameplay::training::{together, Finished, Know, Lesson, Level};

/// A Guest's training: what the current one said and showed. Never saved,
/// and gone when players are picked again (Lee, Dec 26).
#[derive(Debug, Clone, Default)]
pub struct GuestTraining {
    /// What they picked, until the next one.
    pub level: Option<Level>,
    /// [`Know::said`] as play has corrected it, dance pad and keyboard.
    said: [Option<(f64, f64)>; 2],
    trained: [Trained; 2],
}

impl GuestTraining {
    /// Someone at this level: starts from nothing else.
    pub fn new(level: Level) -> Self {
        GuestTraining {
            level: Some(level),
            said: [false, true].map(|keys| Some(level.streams(keys))),
            ..Self::default()
        }
    }

    pub fn trained(&self, keys: bool) -> &Trained {
        &self.trained[usize::from(keys)]
    }

    pub fn trained_mut(&mut self, keys: bool) -> &mut Trained {
        &mut self.trained[usize::from(keys)]
    }

    /// There is something to choose lessons by.
    pub fn known(&self, keys: bool) -> bool {
        self.level.is_some() || self.trained(keys).limits.contains_key(Lesson::Streams.id())
    }

    /// Goes by the level as `know` has it now.
    pub fn correct(&mut self, know: &Know, keys: bool) {
        self.said[usize::from(keys)] = know.said;
    }

    pub fn know(&self, store: &ConfigStore, l: &Launcher, keys: bool, now: u64) -> Know {
        Know {
            said: self.said[usize::from(keys)],
            ..know_from(store, l, keys, now, self.trained(keys))
        }
    }
}

/// What is known of the player: the songs played and training so far.
pub fn know(store: &ConfigStore, l: &Launcher, keys: bool, now: u64) -> Know {
    let none = Trained::default();
    let trained = store.profile().training.of(&l.name, keys);
    know_from(store, l, keys, now, trained.unwrap_or(&none))
}

fn know_from(
    store: &ConfigStore,
    l: &Launcher,
    keys: bool,
    now: u64,
    trained_so_far: &Trained,
) -> Know {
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
    let last_song = plays.iter().map(|p| p.at).max().unwrap_or(0);
    let mut know = Know {
        keys,
        spread_ms: trained_so_far.spread_ms,
        recent: trained_so_far
            .recent
            .iter()
            .filter_map(|r| Lesson::from_id(r))
            .collect(),
        best: trained_so_far
            .best
            .iter()
            .filter_map(|(l, v)| Some((Lesson::from_id(l)?, *v)))
            .collect(),
        mix: trained_so_far.mix,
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
        let aged = |l: &TrainedLimit| {
            let days = now.saturating_sub(l.at) as f64 / 86_400.0;
            (l.speed, l.unsure.max(0.05).hypot(0.01 * days))
        };
        // Songs don't tell this one apart.
        let often = trained_so_far.limits.get(&often_id(lesson)).map(aged);
        if let Some(v) = often.filter(|v| v.0.is_finite() && v.0 > 0.0) {
            know.often.insert(lesson, v);
        }
        let limit = trained_so_far.limits.get(lesson.id());
        let trained_at = limit.map_or(0, |l| l.at);
        let trained = limit.map(aged);
        let v = match (song, trained) {
            // What was known from the songs is in it already.
            (Some(_), Some(b)) if trained_at >= last_song => b,
            (Some(a), Some(b)) => together(a, b),
            (Some(a), None) | (None, Some(a)) => a,
            (None, None) => continue,
        };
        if v.0.is_finite() && v.0 > 0.0 {
            know.limits.insert(lesson, v);
        }
    }
    know
}

/// Where `Trained::limits` keeps how often the groups of `l` may come.
fn often_id(l: Lesson) -> String {
    format!("{}.often", l.id())
}

/// Keeps what a run showed: `know` after it, of the lessons `measured`.
pub fn learned(t: &mut Trained, know: &Know, measured: &[Lesson], now: u64) {
    for l in measured {
        let limits = [
            (l.id().to_string(), &know.limits),
            (often_id(*l), &know.often),
        ];
        for (id, of) in limits {
            let Some(&(speed, unsure)) = of.get(l) else {
                continue;
            };
            // Not measured this time: its date stays too.
            if t.limits.get(&id).is_some_and(|old| old.speed == speed) {
                continue;
            }
            let at = now;
            t.limits.insert(id, TrainedLimit { speed, unsure, at });
        }
    }
    t.mix = know.mix;
    t.spread_ms = know.spread_ms;
    if know.limits.contains_key(&Lesson::Streams) {
        t.level = Some(know.level());
        t.level_at = now;
    }
}

/// Keeps a finished lesson.
pub fn finished(t: &mut Trained, f: &Finished) {
    let id = f.lesson.id().to_string();
    t.did(&id);
    if f.medal() > 0 {
        let m = t.medals.entry(id.clone()).or_default();
        *m = (*m).max(f.medal());
        // Learned after all: no longer open from the Intro.
        let part = match f.lesson {
            Lesson::Holds => "hold",
            Lesson::Jumps => "jump",
            _ => "",
        };
        t.unfinished.retain(|u| u != part);
    }
    let b = t.best.entry(id).or_default();
    *b = b.max(f.best);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guest_starts_at_the_level_picked_and_moves_from_there() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path()).unwrap();
        let l = Launcher::guest_default();
        assert!(!GuestTraining::default().known(false));
        let mut g = GuestTraining::new(Level::Beginner);
        assert!(g.known(false) && g.known(true));
        let k = g.know(&store, &l, false, 1000);
        assert!((k.streams() - 2.0).abs() < 0.2, "{}", k.streams());
        assert!(k.limits.is_empty() && !k.enough());
        // Much better at jumps than a beginner: that much is kept.
        let said = Some((3.0, 0.3));
        let after = Know {
            limits: [(Lesson::Jumps, (1.6, 0.15))].into(),
            said,
            ..k
        };
        learned(g.trained_mut(false), &after, &[Lesson::Jumps], 1000);
        g.correct(&after, false);
        let k = g.know(&store, &l, false, 1000);
        assert_eq!((k.said, k.limits.len()), (said, 1));
        // The keyboard still goes by the level, and nothing was saved.
        assert_eq!(
            g.know(&store, &l, true, 1000).said,
            Some(Level::Beginner.streams(true))
        );
        assert!(store.profile().training.profiles.is_empty());
    }

    #[test]
    fn training_and_songs_come_together() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConfigStore::open(dir.path()).unwrap();
        let l = store.default_launcher().clone();
        let k = Know {
            limits: [(Lesson::Streams, (5.0, 0.1))].into(),
            spread_ms: Some(20.0),
            often: [(Lesson::Doubles, (2.5, 0.1))].into(),
            mix: Some(0.8),
            ..Know::default()
        };
        store
            .update_training(&l.name, false, |t| {
                learned(t, &k, &[Lesson::Streams, Lesson::Doubles], 1000);
            })
            .unwrap();
        let k = know(&store, &l, false, 1000);
        assert_eq!(k.limits.len(), 1);
        assert_eq!((k.often[&Lesson::Doubles].0, k.mix), (2.5, Some(0.8)));
        assert!((k.streams() - 5.0).abs() < 0.2, "{}", k.streams());
        // The keyboard is something else.
        assert!(know(&store, &l, true, 1000).limits.is_empty());
        // A month later it is less sure.
        let later = know(&store, &l, false, 1000 + 86_400 * 30);
        assert!(later.limits[&Lesson::Streams].1 > 0.3);
        // A new profile now starts where training found it, near level 8.
        let s = crate::skill::estimate(store.profile(), &l, false).skill;
        assert!((7.0..9.0).contains(&s.overall), "{}", s.overall);
    }
}
