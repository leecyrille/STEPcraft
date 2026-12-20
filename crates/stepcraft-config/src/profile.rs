//! `profile.toml`: play history, favorites, collections and best scores.
//!
//! Songs are identified by their path relative to a song root, with `/`
//! separators (e.g. `"In The Groove/Bend Your Mind"`), so the data is portable.
//!
//! Scores are kept per player profile (for now the launcher preset's name,
//! e.g. `"C450"`): each profile has its own best per chart, and the machine
//! record for a chart is the best of those, together with the profile that
//! set it.
//!
//! Plays at a music rate other than 1.0x keep their own best and record per
//! chart (`rate_mod = true` on the key, the rate on the score). Plays with
//! mods that make the chart easier or harder (Remove, Insert, holds to
//! rolls) aren't saved at all; that is decided by the game, not here.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The whole `profile.toml` file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    /// Play count and last-played time per song.
    pub songs: BTreeMap<String, SongStats>,
    /// Favorite songs.
    pub favorites: BTreeSet<String>,
    /// User collections (wheel groups after the built-in ones), name -> songs in order.
    pub collections: BTreeMap<String, Vec<String>>,
    /// Best score per (player profile, song, chart style, difficulty).
    pub scores: Vec<ScoreEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SongStats {
    pub play_count: u32,
    /// Unix seconds of the last play; 0 = never.
    pub last_played: u64,
}

/// Which chart a score belongs to.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub struct ScoreKey {
    /// Song path relative to its song root.
    pub song: String,
    /// Chart style, e.g. "dance-single" or "dance-double".
    pub style: String,
    /// Difficulty slot, e.g. "Beginner", "Easy", "Medium", "Hard", "Challenge", "Edit".
    pub difficulty: String,
    /// Played at a music rate other than 1.0x: these bests and records are
    /// kept apart from normal-rate ones (the rate is on the [`Score`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub rate_mod: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A best score.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Score {
    /// Dance-points percentage, 0-100. Higher is better.
    pub percent: f64,
    pub marvelous: u32,
    pub perfect: u32,
    pub great: u32,
    pub good: u32,
    pub boo: u32,
    pub miss: u32,
    pub ok: u32,
    pub ng: u32,
    pub max_combo: u32,
    /// True if the life bar emptied (with fail off).
    pub failed: bool,
    /// Letter grade shown with it ("AAA", "AA", ...); empty if unknown.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub grade: String,
    /// Speed mod used, e.g. "C450".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_mod: Option<String>,
    /// Music rate, on rate-mod scores ([`ScoreKey::rate_mod`]), e.g. 1.2.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub music_rate: Option<f32>,
    /// Unix seconds when achieved.
    pub achieved: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScoreEntry {
    /// Player profile that set it: the launcher preset's name (e.g. "C450").
    /// Empty for scores saved before profiles were tracked.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile: String,
    #[serde(flatten)]
    pub key: ScoreKey,
    pub score: Score,
}

/// What [`Profile::record_score`] changed, for the results screen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScoreOutcome {
    /// The score is this profile's new best on the chart (or its first).
    pub new_best: bool,
    /// This profile's best before, if it had one.
    pub previous_best: Option<Score>,
    /// The score beats the machine record (or is the first score on the chart).
    pub new_record: bool,
    /// The machine record before: (profile that set it, score).
    pub previous_record: Option<(String, Score)>,
}

impl ScoreOutcome {
    /// Percentage points gained over the previous best (0 when there was none).
    pub fn best_gain(&self, now: &Score) -> f64 {
        self.previous_best
            .as_ref()
            .map_or(0.0, |b| (now.percent - b.percent).max(0.0))
    }
}

impl Score {
    /// True if `self` beats `other`: a pass beats a fail, then higher percent.
    pub fn beats(&self, other: &Score) -> bool {
        (!self.failed, self.percent) > (!other.failed, other.percent)
    }
}

impl Profile {
    /// Count a play of `song` at `when` (Unix seconds).
    pub fn record_play(&mut self, song: &str, when: u64) {
        let s = self.songs.entry(song.to_string()).or_default();
        s.play_count = s.play_count.saturating_add(1);
        s.last_played = s.last_played.max(when);
    }

    /// Store `score` as `profile`'s best on `key` if it is the first or a
    /// better one, and say whether it is a new best and a new machine record.
    pub fn record_score(&mut self, profile: &str, key: ScoreKey, score: Score) -> ScoreOutcome {
        let previous_record = self.record(&key).map(|(p, s)| (p.to_string(), s.clone()));
        let new_record = previous_record.as_ref().is_none_or(|(_, r)| score.beats(r));
        let mut out = ScoreOutcome {
            new_record,
            previous_record,
            ..ScoreOutcome::default()
        };
        match self
            .scores
            .iter_mut()
            .find(|e| e.key == key && e.profile == profile)
        {
            Some(e) => {
                out.previous_best = Some(e.score.clone());
                if score.beats(&e.score) {
                    e.score = score;
                    out.new_best = true;
                }
            }
            None => {
                self.scores.push(ScoreEntry {
                    profile: profile.to_string(),
                    key,
                    score,
                });
                out.new_best = true;
            }
        }
        out
    }

    /// `profile`'s best score on a chart.
    pub fn best_for(&self, profile: &str, key: &ScoreKey) -> Option<&Score> {
        self.scores
            .iter()
            .find(|e| &e.key == key && e.profile == profile)
            .map(|e| &e.score)
    }

    /// The machine record on a chart: the best score of any profile, with the
    /// profile that set it (on a tie, whoever got there first keeps it).
    pub fn record(&self, key: &ScoreKey) -> Option<(&str, &Score)> {
        self.scores
            .iter()
            .filter(|e| &e.key == key)
            .fold(None, |best: Option<&ScoreEntry>, e| match best {
                Some(b)
                    if !e.score.beats(&b.score)
                        && (b.score.beats(&e.score) || b.score.achieved <= e.score.achieved) =>
                {
                    Some(b)
                }
                _ => Some(e),
            })
            .map(|e| (e.profile.as_str(), &e.score))
    }

    /// Scores matching optional filters (`profile` is matched exactly).
    pub fn scores_matching(
        &self,
        profile: Option<&str>,
        song: Option<&str>,
        style: Option<&str>,
        difficulty: Option<&str>,
    ) -> Vec<&ScoreEntry> {
        let ok = |want: Option<&str>, have: &str| want.is_none_or(|w| w.eq_ignore_ascii_case(have));
        self.scores
            .iter()
            .filter(|e| {
                profile.is_none_or(|p| p == e.profile)
                    && song.is_none_or(|s| s == e.key.song)
                    && ok(style, &e.key.style)
                    && ok(difficulty, &e.key.difficulty)
            })
            .collect()
    }

    /// Machine records (best of any profile) for every chart matching the
    /// filters, in chart order.
    pub fn records_matching(
        &self,
        song: Option<&str>,
        style: Option<&str>,
        difficulty: Option<&str>,
    ) -> Vec<&ScoreEntry> {
        let mut keys: Vec<&ScoreKey> = self
            .scores_matching(None, song, style, difficulty)
            .into_iter()
            .map(|e| &e.key)
            .collect();
        keys.sort();
        keys.dedup();
        keys.into_iter()
            .filter_map(|k| {
                let (p, _) = self.record(k)?;
                self.scores.iter().find(|e| &e.key == k && e.profile == p)
            })
            .collect()
    }

    /// Songs by play count (desc), ties by most recent. At most `n`.
    pub fn most_played(&self, n: usize) -> Vec<&str> {
        let mut v: Vec<_> = self
            .songs
            .iter()
            .filter(|(_, s)| s.play_count > 0)
            .collect();
        v.sort_by(|a, b| {
            b.1.play_count
                .cmp(&a.1.play_count)
                .then(b.1.last_played.cmp(&a.1.last_played))
        });
        v.into_iter().take(n).map(|(k, _)| k.as_str()).collect()
    }

    /// Songs by last played (most recent first). At most `n`.
    pub fn recently_played(&self, n: usize) -> Vec<&str> {
        let mut v: Vec<_> = self
            .songs
            .iter()
            .filter(|(_, s)| s.last_played > 0)
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.1.last_played));
        v.into_iter().take(n).map(|(k, _)| k.as_str()).collect()
    }

    /// Merge another profile in (used by bundle import): play counts and
    /// last-played take the max, favorites and collections are unioned, and
    /// the better score wins.
    pub fn merge(&mut self, other: &Profile) {
        for (song, s) in &other.songs {
            let e = self.songs.entry(song.clone()).or_default();
            e.play_count = e.play_count.max(s.play_count);
            e.last_played = e.last_played.max(s.last_played);
        }
        self.favorites.extend(other.favorites.iter().cloned());
        for (name, songs) in &other.collections {
            let mine = self.collections.entry(name.clone()).or_default();
            for s in songs {
                if !mine.contains(s) {
                    mine.push(s.clone());
                }
            }
        }
        for e in &other.scores {
            self.record_score(&e.profile, e.key.clone(), e.score.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_mod_scores_are_kept_apart() {
        let mut p = Profile::default();
        let plain = key("a");
        let rated = ScoreKey {
            rate_mod: true,
            ..key("a")
        };
        let sc = |pct: f64| Score {
            percent: pct,
            ..Score::default()
        };
        assert!(p.record_score("Lee", plain.clone(), sc(90.0)).new_record);
        // A better rate play doesn't touch the 1.0x best, and is its own first.
        let o = p.record_score("Lee", rated.clone(), sc(95.0));
        assert!(o.new_best && o.new_record && o.previous_best.is_none());
        assert_eq!(p.best_for("Lee", &plain).unwrap().percent, 90.0);
        assert_eq!(p.best_for("Lee", &rated).unwrap().percent, 95.0);
        // Old files (no rate_mod) read as 1.0x.
        let t = toml::to_string(&p).unwrap();
        assert_eq!(t.matches("rate_mod").count(), 1);
        let back: Profile = toml::from_str(&t).unwrap();
        assert_eq!(back, p);
    }

    fn key(song: &str) -> ScoreKey {
        ScoreKey {
            song: song.into(),
            style: "dance-single".into(),
            difficulty: "Hard".into(),
            rate_mod: false,
        }
    }

    fn pct(percent: f64) -> Score {
        Score {
            percent,
            ..Default::default()
        }
    }

    #[test]
    fn best_score_kept() {
        let mut p = Profile::default();
        assert!(p.record_score("C450", key("a"), pct(80.0)).new_best);
        assert!(!p.record_score("C450", key("a"), pct(70.0)).new_best);
        let failed = Score {
            failed: true,
            ..pct(99.0)
        };
        assert!(!p.record_score("C450", key("a"), failed).new_best);
        let o = p.record_score("C450", key("a"), pct(90.0));
        assert!(o.new_best && o.new_record);
        assert_eq!(o.previous_best.as_ref().unwrap().percent, 80.0);
        assert!((o.best_gain(&pct(90.0)) - 10.0).abs() < 1e-9);
        assert_eq!(p.best_for("C450", &key("a")).unwrap().percent, 90.0);
        assert_eq!(p.scores.len(), 1);
    }

    #[test]
    fn bests_per_profile_and_machine_record() {
        let mut p = Profile::default();
        // First score on a chart: a new best and the record.
        let o = p.record_score("Lee", key("a"), pct(90.0));
        assert!(o.new_best && o.new_record && o.previous_record.is_none());
        // Another profile: its own first best, but not the record.
        let o = p.record_score("Kids", key("a"), pct(85.0));
        assert!(o.new_best && !o.new_record);
        assert_eq!(o.previous_record.as_ref().unwrap().0, "Lee");
        // Kids beats their own best and the record.
        let o = p.record_score("Kids", key("a"), pct(95.0));
        assert!(o.new_best && o.new_record);
        assert_eq!(o.previous_best.unwrap().percent, 85.0);
        assert_eq!(p.best_for("Lee", &key("a")).unwrap().percent, 90.0);
        assert_eq!(p.best_for("Kids", &key("a")).unwrap().percent, 95.0);
        assert_eq!(p.best_for("Sam", &key("a")), None);
        let (by, rec) = p.record(&key("a")).unwrap();
        assert_eq!((by, rec.percent), ("Kids", 95.0));
        // A tie, set later, doesn't take the record.
        let later = Score {
            achieved: 10,
            ..pct(95.0)
        };
        assert!(!p.record_score("Lee", key("a"), later).new_record);
        assert_eq!(p.record(&key("a")).unwrap().0, "Kids");
        assert_eq!(p.scores_matching(Some("Lee"), None, None, None).len(), 1);
        assert_eq!(p.scores_matching(None, Some("a"), None, None).len(), 2);
        let recs = p.records_matching(None, None, None);
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].profile, "Kids");
    }

    #[test]
    fn play_lists() {
        let mut p = Profile::default();
        p.record_play("a", 10);
        p.record_play("b", 20);
        p.record_play("b", 30);
        p.record_play("c", 40);
        assert_eq!(p.most_played(2), ["b", "c"]);
        assert_eq!(p.recently_played(5), ["c", "b", "a"]);
    }

    #[test]
    fn toml_round_trip_and_merge() {
        let mut p = Profile::default();
        p.record_play("Pack/Song", 5);
        p.favorites.insert("Pack/Song".into());
        p.collections
            .insert("Warmup".into(), vec!["Pack/Song".into()]);
        p.record_score(
            "C450",
            key("Pack/Song"),
            Score {
                percent: 95.5,
                marvelous: 100,
                ..Default::default()
            },
        );
        let text = toml::to_string_pretty(&p).unwrap();
        let back: Profile = toml::from_str(&text).unwrap();
        assert_eq!(p, back);

        let mut other = Profile::default();
        other.record_play("Pack/Song", 9);
        other.record_play("Pack/Song", 9);
        other
            .collections
            .insert("Warmup".into(), vec!["X/Y".into(), "Pack/Song".into()]);
        p.merge(&other);
        assert_eq!(
            p.songs["Pack/Song"],
            SongStats {
                play_count: 2,
                last_played: 9
            }
        );
        assert_eq!(p.collections["Warmup"], ["Pack/Song", "X/Y"]);
    }
}
