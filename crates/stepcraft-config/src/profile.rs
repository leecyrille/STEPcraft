//! `profile.toml`: play history, favorites, collections and best scores.
//!
//! Songs are identified by their path relative to a song root, with `/`
//! separators (e.g. `"In The Groove/Bend Your Mind"`), so the data is portable.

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
    /// Best score per (song, chart style, difficulty).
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
    /// Speed mod used, e.g. "C450".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_mod: Option<String>,
    /// Unix seconds when achieved.
    pub achieved: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScoreEntry {
    #[serde(flatten)]
    pub key: ScoreKey,
    pub score: Score,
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

    /// Store `score` if it is the first or a better one for `key`.
    /// Returns true if stored (a new best).
    pub fn record_score(&mut self, key: ScoreKey, score: Score) -> bool {
        match self.scores.iter_mut().find(|e| e.key == key) {
            Some(e) if score.beats(&e.score) => {
                e.score = score;
                true
            }
            Some(_) => false,
            None => {
                self.scores.push(ScoreEntry { key, score });
                true
            }
        }
    }

    /// Best score for a chart.
    pub fn best(&self, key: &ScoreKey) -> Option<&Score> {
        self.scores.iter().find(|e| &e.key == key).map(|e| &e.score)
    }

    /// Scores matching optional filters.
    pub fn scores_matching(
        &self,
        song: Option<&str>,
        style: Option<&str>,
        difficulty: Option<&str>,
    ) -> Vec<&ScoreEntry> {
        let ok = |want: Option<&str>, have: &str| want.is_none_or(|w| w.eq_ignore_ascii_case(have));
        self.scores
            .iter()
            .filter(|e| {
                song.is_none_or(|s| s == e.key.song)
                    && ok(style, &e.key.style)
                    && ok(difficulty, &e.key.difficulty)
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
            self.record_score(e.key.clone(), e.score.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(song: &str) -> ScoreKey {
        ScoreKey {
            song: song.into(),
            style: "dance-single".into(),
            difficulty: "Hard".into(),
        }
    }

    #[test]
    fn best_score_kept() {
        let mut p = Profile::default();
        assert!(p.record_score(
            key("a"),
            Score {
                percent: 80.0,
                ..Default::default()
            }
        ));
        assert!(!p.record_score(
            key("a"),
            Score {
                percent: 70.0,
                ..Default::default()
            }
        ));
        assert!(!p.record_score(
            key("a"),
            Score {
                percent: 99.0,
                failed: true,
                ..Default::default()
            }
        ));
        assert!(p.record_score(
            key("a"),
            Score {
                percent: 90.0,
                ..Default::default()
            }
        ));
        assert_eq!(p.best(&key("a")).unwrap().percent, 90.0);
        assert_eq!(p.scores.len(), 1);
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
