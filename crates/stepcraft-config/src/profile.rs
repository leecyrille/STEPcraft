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
//!
//! Scroll-speed tiers (Lee, Dec 20: "a 3X best is sometimes much harder than
//! a C best"): every chart keeps three bests and records, `1X` (plays at
//! exactly 1X), `X` (any plain multiplier) and `ANY` (C and M too). A play
//! counts in every tier it qualifies for ([`SpeedTier::for_speed_mod`]), so
//! a 1X play can set all three. Old files had only ANY; their 1X / X scores
//! are copied into those tiers on load ([`Profile::fill_speed_tiers`]).
//!
//! A best belongs to the steps it was made on ([`ScoreKey::steps`]): once a
//! chart's steps are edited it starts without one. The old ones stay in the
//! file, and count again if the steps are changed back.
//!
//! The dance pad and the keyboard have their own of all of these
//! ([`ScoreKey::side`], [`crate::sides`]).

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{JudgeTiming, PlayStyle};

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
    /// Per player profile (the launcher preset's name): play totals, steps
    /// today and the last Up Next choice on the results screen. Every play's
    /// full detail is in `<config>/plays/` (see the game's play log).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub players: BTreeMap<String, PlayerStats>,
    /// Training mode's progress, from `training.json`
    /// ([`crate::training`]).
    #[serde(skip)]
    pub training: crate::Training,
    /// Best scores under the other timings, from `timing-scores.json`
    /// ([`crate::timed_scores`]); `scores` are the StepMania ones.
    #[serde(skip)]
    pub timed: crate::TimedScores,
    /// What people answered about sides, from `side-answers.json`.
    #[serde(skip)]
    pub sides: crate::SideAnswers,
    /// The timing in use (`settings.gameplay.timing`): whose bests
    /// [`best_for`](Self::best_for), [`record`](Self::record) and the like
    /// are about.
    #[serde(skip)]
    pub timing: JudgeTiming,
}

/// A play session ends after this long without a play (2 hours, as for the
/// Guest profile's reset).
pub const SESSION_GAP_SECS: u64 = 2 * 60 * 60;

/// One player profile's totals.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerStats {
    /// Songs played (finished or failed), ever.
    pub plays_total: u32,
    /// Play sessions, ever: a play more than 2 hours after the last one
    /// starts a new session.
    pub sessions_total: u32,
    /// Arrows stepped (hit, not missed), ever.
    pub steps_total: u64,
    /// Unix seconds of the last play; 0 = never.
    pub last_play: u64,
    /// The local day `steps_today` counts, `YYYY-MM-DD` (the game rolls the
    /// day over at 4 AM, so a late session stays one day).
    pub day: String,
    /// Arrows stepped on `day`, every mode.
    pub steps_today: u32,
    /// The last Up Next tile picked on the results screen: `comfy`,
    /// `solid`, `spicy`, `wheel`, `retry` or `switch`. Empty = `solid`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub up_next: String,
    /// The plays the adaptive skill rating learns from, oldest first (the
    /// last [`SKILL_PLAYS`] of each side); see the game's skill model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skill: Vec<SkillPlay>,
}

/// Plays kept per profile and side for the skill rating
/// ([`crate::sides::trim_skill_plays`]).
pub const SKILL_PLAYS: usize = 150;

/// One play as the skill rating sees it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SkillPlay {
    /// Unix seconds.
    pub at: u64,
    /// The chart: song id, style and difficulty (repeats count less).
    pub chart: String,
    /// The chart's Overall, Fitness and Technical ratings (ITG scale; the
    /// pack meter for all three where the chart has no StepStream rating),
    /// already adjusted for a music rate.
    pub overall: f32,
    pub fitness: f32,
    pub technical: f32,
    /// Accuracy 0-1, up to the fail point on a fail, with the song's steady
    /// offset (the median of its hits) taken out: at least the score.
    pub accuracy: f32,
    pub failed: bool,
    /// Really played on a keyboard (learned apart from the pad, and teaches
    /// Technical only).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keyboard: bool,
    /// Weight 0-1 (0.5 away from the profile's usual speed or at a music
    /// rate).
    pub weight: f32,
    /// "Someone else?" decision from the profile screen: 1 = keep, -1 =
    /// discard (also set by the game on an abandoned song), 0 = none.
    #[serde(skip_serializing_if = "is_zero_i8")]
    pub verdict: i8,
    /// The play up close, from `skill-moments.json` ([`crate::moments`]);
    /// `None` where only the whole song's score is known.
    #[serde(skip)]
    #[schemars(skip)]
    pub moments: Option<std::sync::Arc<crate::Moments>>,
}

fn is_zero_i8(v: &i8) -> bool {
    *v == 0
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
    Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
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
    /// Scroll-speed tier (see the module docs). Absent = ANY.
    #[serde(default, skip_serializing_if = "SpeedTier::is_any")]
    pub speed: SpeedTier,
    /// The side it was played on: dance pad and keyboard have their own bests
    /// and records. Absent only in files from before there were sides, until
    /// they are read ([`Profile::sort_sides`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<PlayStyle>,
    /// The steps hash of the chart as it was played
    /// (`stepcraft_chart::ChartHashes::steps`). Empty where it isn't known:
    /// in files from before Dec 26, 2026, until the game has looked it up
    /// ([`Profile::stamp_steps`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub steps: String,
}

impl ScoreKey {
    /// Whether a best under this key counts for `chart`: the same key, or one
    /// whose steps aren't known yet.
    fn counts_for(&self, chart: &ScoreKey) -> bool {
        (self.steps == chart.steps || self.steps.is_empty())
            && self.song == chart.song
            && self.style == chart.style
            && self.difficulty == chart.difficulty
            && self.rate_mod == chart.rate_mod
            && self.speed == chart.speed
            && self.side == chart.side
    }
}

/// Which scroll speeds a best counts: see the module docs.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
pub enum SpeedTier {
    /// Any speed mod, C and M included.
    #[default]
    #[serde(rename = "any")]
    Any,
    /// Any plain multiplier (no C or M).
    #[serde(rename = "x")]
    X,
    /// Exactly 1X.
    #[serde(rename = "1x")]
    OneX,
}

impl SpeedTier {
    /// Narrowest first, as the wheel lists them.
    pub const ALL: [SpeedTier; 3] = [SpeedTier::OneX, SpeedTier::X, SpeedTier::Any];

    pub fn is_any(&self) -> bool {
        *self == SpeedTier::Any
    }

    /// Short label: "1X", "X", "ANY".
    pub fn label(self) -> &'static str {
        match self {
            SpeedTier::OneX => "1X",
            SpeedTier::X => "X",
            SpeedTier::Any => "ANY",
        }
    }

    /// The tiers a play at `speed_mod` (e.g. "1X", "2.5X", "C450") counts in,
    /// narrowest first. An unreadable mod counts as ANY only.
    pub fn for_speed_mod(speed_mod: &str) -> Vec<SpeedTier> {
        match speed_mod.parse::<crate::SpeedMod>() {
            Ok(crate::SpeedMod::X(x)) if (x - 1.0).abs() < 1e-6 => {
                vec![SpeedTier::OneX, SpeedTier::X, SpeedTier::Any]
            }
            Ok(crate::SpeedMod::X(_)) => vec![SpeedTier::X, SpeedTier::Any],
            _ => vec![SpeedTier::Any],
        }
    }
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

/// Percentage points a score is worth per doubling of the music rate: 6
/// levels (`skill::at_rate` in the game) at about 5 points each, between the
/// 3.5 and 8 a level costs just below and above a player's own. An estimate.
const RATE_POINTS: f64 = 30.0;

impl Score {
    /// True if `self` beats `other`: a pass beats a fail, then higher
    /// percent. Between scores at different music rates (the "other speed"
    /// best, [`ScoreKey::rate_mod`]) the faster one gets a head start, so 90%
    /// at 120% beats 95% at 80%.
    pub fn beats(&self, other: &Score) -> bool {
        (!self.failed, self.worth()) > (!other.failed, other.worth())
    }

    /// The percent with the music rate counted in: [`RATE_POINTS`] per
    /// doubling, nothing at 1.0x.
    fn worth(&self) -> f64 {
        match self.music_rate {
            Some(r) if r > 0.0 => self.percent + RATE_POINTS * f64::from(r).log2(),
            _ => self.percent,
        }
    }
}

impl Profile {
    /// Counts one play by `player` at `when` (Unix seconds) on the local
    /// `day` with `steps` arrows hit, and returns their updated totals.
    pub fn record_player_play(
        &mut self,
        player: &str,
        day: &str,
        when: u64,
        steps: u32,
    ) -> PlayerStats {
        let d = self.players.entry(player.to_string()).or_default();
        if d.day != day {
            d.day = day.to_string();
            d.steps_today = 0;
        }
        if d.last_play == 0 || when.saturating_sub(d.last_play) > SESSION_GAP_SECS {
            d.sessions_total = d.sessions_total.saturating_add(1);
        }
        d.last_play = d.last_play.max(when);
        d.plays_total = d.plays_total.saturating_add(1);
        d.steps_today = d.steps_today.saturating_add(steps);
        d.steps_total = d.steps_total.saturating_add(u64::from(steps));
        d.clone()
    }

    /// `player`'s steps on `day` (0 when they haven't played that day).
    pub fn steps_today(&self, player: &str, day: &str) -> u32 {
        self.players
            .get(player)
            .filter(|d| d.day == day)
            .map_or(0, |d| d.steps_today)
    }

    /// `player`'s last Up Next pick (empty when none).
    pub fn up_next(&self, player: &str) -> &str {
        self.players.get(player).map_or("", |d| d.up_next.as_str())
    }

    /// Count a play of `song` at `when` (Unix seconds).
    pub fn record_play(&mut self, song: &str, when: u64) {
        let s = self.songs.entry(song.to_string()).or_default();
        s.play_count = s.play_count.saturating_add(1);
        s.last_played = s.last_played.max(when);
    }

    /// Every best under the timing in use.
    pub fn bests(&self) -> &Vec<ScoreEntry> {
        self.timed.of(self.timing).unwrap_or(&self.scores)
    }

    fn bests_mut(&mut self) -> &mut Vec<ScoreEntry> {
        self.under_mut(self.timing)
    }

    /// Every best under `timing`.
    pub(crate) fn under_mut(&mut self, timing: JudgeTiming) -> &mut Vec<ScoreEntry> {
        match self.timed.of_mut(timing) {
            Some(b) => b,
            None => &mut self.scores,
        }
    }

    /// Runs `f` with `timing` in use.
    pub fn under<R>(&mut self, timing: JudgeTiming, f: impl FnOnce(&mut Profile) -> R) -> R {
        let before = std::mem::replace(&mut self.timing, timing);
        let r = f(self);
        self.timing = before;
        r
    }

    /// Store `score` as `profile`'s best on `key` if it is the first or a
    /// better one, and say whether it is a new best and a new machine record.
    pub fn record_score(&mut self, profile: &str, key: ScoreKey, score: Score) -> ScoreOutcome {
        let previous_record = self.record(&key).map(|(p, s)| (p.to_string(), s.clone()));
        let new_record = previous_record.as_ref().is_none_or(|(_, r)| score.beats(r));
        let shown = self.best_for(profile, &key).cloned();
        let mut out = ScoreOutcome {
            new_record,
            previous_record,
            ..ScoreOutcome::default()
        };
        match self
            .bests_mut()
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
                out.new_best = shown.as_ref().is_none_or(|b| score.beats(b));
                out.previous_best = shown;
                self.bests_mut().push(ScoreEntry {
                    profile: profile.to_string(),
                    key,
                    score,
                });
            }
        }
        out
    }

    /// [`record_score`](Self::record_score) in every speed tier the score's
    /// speed mod counts in (`key.speed` is ignored), narrowest first.
    pub fn record_score_tiers(
        &mut self,
        profile: &str,
        key: ScoreKey,
        score: Score,
    ) -> Vec<(SpeedTier, ScoreOutcome)> {
        let tiers = SpeedTier::for_speed_mod(score.speed_mod.as_deref().unwrap_or(""));
        tiers
            .into_iter()
            .map(|t| {
                let k = ScoreKey {
                    speed: t,
                    ..key.clone()
                };
                (t, self.record_score(profile, k, score.clone()))
            })
            .collect()
    }

    /// [`record_score_tiers`](Self::record_score_tiers) for a play scored
    /// under every timing: what changed under the one in use.
    pub fn record_timed_scores(
        &mut self,
        profile: &str,
        key: ScoreKey,
        scores: Vec<(JudgeTiming, Score)>,
    ) -> Vec<(SpeedTier, ScoreOutcome)> {
        let mut out = Vec::new();
        for (timing, score) in scores {
            self.timed.seen = self.timed.seen.max(score.achieved);
            let o = self.under(timing, |p| {
                p.record_score_tiers(profile, key.clone(), score)
            });
            if timing == self.timing {
                out = o;
            }
        }
        out
    }

    /// Copy ANY-tier scores set at 1X or another plain multiplier into the
    /// 1X / X tiers where they beat what's there (files from before tiers).
    /// Returns whether anything changed.
    pub fn fill_speed_tiers(&mut self) -> bool {
        let mut add: Vec<ScoreEntry> = Vec::new();
        for e in self.scores.iter().filter(|e| e.key.speed.is_any()) {
            let tiers = SpeedTier::for_speed_mod(e.score.speed_mod.as_deref().unwrap_or(""));
            for t in tiers.into_iter().filter(|t| !t.is_any()) {
                let key = ScoreKey {
                    speed: t,
                    ..e.key.clone()
                };
                let have = self
                    .scores
                    .iter()
                    .chain(add.iter())
                    .find(|x| x.key == key && x.profile == e.profile);
                if have.is_none() {
                    add.push(ScoreEntry {
                        profile: e.profile.clone(),
                        key,
                        score: e.score.clone(),
                    });
                }
            }
        }
        let changed = !add.is_empty();
        self.scores.extend(add);
        changed
    }

    /// Fills in the steps of bests that don't say which they were made on, as
    /// far as `steps` knows. Returns whether any changed.
    pub fn stamp_steps(&mut self, steps: impl Fn(&ScoreEntry) -> Option<String>) -> bool {
        let mut changed = false;
        for t in JudgeTiming::ALL {
            let mut known = Vec::new();
            self.under_mut(t).retain(|e| {
                let found = e.key.steps.is_empty().then(|| steps(e)).flatten();
                let Some(steps) = found.filter(|s| !s.is_empty()) else {
                    return true;
                };
                let mut e = e.clone();
                e.key.steps = steps;
                known.push(e);
                false
            });
            changed |= !known.is_empty();
            self.under(t, |p| {
                for e in known {
                    p.record_score(&e.profile, e.key, e.score);
                }
            });
        }
        changed
    }

    /// `profile`'s best score on a chart.
    pub fn best_for(&self, profile: &str, key: &ScoreKey) -> Option<&Score> {
        let mut best: Option<&Score> = None;
        for e in self.bests() {
            if e.profile == profile
                && e.key.counts_for(key)
                && best.is_none_or(|b| e.score.beats(b))
            {
                best = Some(&e.score);
            }
        }
        best
    }

    /// The machine record on a chart: the best score of any profile, with the
    /// profile that set it (on a tie, whoever got there first keeps it).
    pub fn record(&self, key: &ScoreKey) -> Option<(&str, &Score)> {
        self.bests()
            .iter()
            .filter(|e| e.key.counts_for(key))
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
        self.bests()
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
                self.bests().iter().find(|e| &e.key == k && e.profile == p)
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
        // The game works out the other timings' scores from these.
        self.under(JudgeTiming::Stepmania, |p| {
            for e in &other.scores {
                p.record_score(&e.profile, e.key.clone(), e.score.clone());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A profile whose bests are the ones in `profile.toml`.
    fn stepmania() -> Profile {
        Profile {
            timing: JudgeTiming::Stepmania,
            ..Profile::default()
        }
    }

    fn read(toml: &str) -> Profile {
        Profile {
            timing: JudgeTiming::Stepmania,
            ..toml::from_str(toml).unwrap()
        }
    }

    #[test]
    fn each_timing_has_its_own_bests() {
        let mut p = Profile::default();
        let s = |percent, achieved| Score {
            percent,
            achieved,
            ..Score::default()
        };
        let play = |p: &mut Profile, [itg, ddr, sm]: [f64; 3], at| {
            let scores = vec![
                (JudgeTiming::Itg, s(itg, at)),
                (JudgeTiming::Ddr, s(ddr, at)),
                (JudgeTiming::Stepmania, s(sm, at)),
            ];
            p.record_timed_scores("Lee", key("a"), scores)
        };
        assert!(play(&mut p, [80.0, 72.0, 80.5], 5)[0].1.new_best);
        // Better by StepMania's timing only: no best while ITG is in use.
        let o = &play(&mut p, [79.0, 71.0, 81.0], 6)[0].1;
        assert!(!o.new_best);
        assert_eq!(o.previous_best.as_ref().unwrap().percent, 80.0);
        let best = |p: &Profile| p.best_for("Lee", &key("a")).unwrap().percent;
        assert_eq!(best(&p), 80.0);
        assert_eq!(p.under(JudgeTiming::Ddr, |p| best(p)), 72.0);
        assert_eq!(p.under(JudgeTiming::Stepmania, |p| best(p)), 81.0);
        assert_eq!(p.timing, JudgeTiming::Itg);
        // Only the StepMania ones are in profile.toml.
        assert_eq!((p.scores.len(), p.timed.seen), (1, 6));
        assert_eq!(read(&toml::to_string(&p).unwrap()).scores, p.scores);
    }

    #[test]
    fn rate_mod_scores_are_kept_apart() {
        let mut p = stepmania();
        let plain = key("a");
        let rated = ScoreKey {
            rate_mod: true,
            speed: SpeedTier::Any,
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
        let back = read(&t);
        assert_eq!(back, p);
    }

    #[test]
    fn a_faster_song_beats_a_slowed_one() {
        let at = |percent: f64, rate: f32| Score {
            percent,
            music_rate: Some(rate),
            ..Score::default()
        };
        assert!(at(90.0, 1.2).beats(&at(95.0, 0.8)));
        assert!(!at(95.0, 0.8).beats(&at(90.0, 1.2)));
        // Same speed: the percent alone. A much better score still wins.
        assert!(at(91.0, 1.2).beats(&at(90.0, 1.2)));
        assert!(at(95.0, 1.1).beats(&at(60.0, 1.2)));
        // A pass still beats a fail at any speed.
        let failed = Score {
            failed: true,
            ..at(90.0, 1.5)
        };
        assert!(at(70.0, 0.8).beats(&failed));
    }

    #[test]
    fn speed_tiers() {
        use SpeedTier::*;
        assert_eq!(SpeedTier::for_speed_mod("1X"), [OneX, X, Any]);
        assert_eq!(SpeedTier::for_speed_mod("2.5x"), [X, Any]);
        assert_eq!(SpeedTier::for_speed_mod("C450"), [Any]);
        assert_eq!(SpeedTier::for_speed_mod("M600"), [Any]);
        assert_eq!(SpeedTier::for_speed_mod(""), [Any]);

        let mut p = stepmania();
        let sc = |pct: f64, m: &str| Score {
            percent: pct,
            speed_mod: Some(m.into()),
            ..Score::default()
        };
        let tier = |t: SpeedTier| ScoreKey {
            speed: t,
            ..key("a")
        };
        // A C450 run only counts in ANY.
        let o = p.record_score_tiers("Lee", key("a"), sc(95.0, "C450"));
        assert_eq!(o.len(), 1);
        // A weaker 3X run: X best and record, but not ANY.
        let o = p.record_score_tiers("Lee", key("a"), sc(90.0, "3X"));
        assert_eq!(o.iter().map(|(t, _)| *t).collect::<Vec<_>>(), [X, Any]);
        assert!(o[0].1.new_record && !o[1].1.new_best);
        assert_eq!(p.best_for("Lee", &tier(X)).unwrap().percent, 90.0);
        assert_eq!(p.best_for("Lee", &tier(Any)).unwrap().percent, 95.0);
        assert!(p.best_for("Lee", &tier(OneX)).is_none());
        // 1X sets all three it beats.
        let o = p.record_score_tiers("Lee", key("a"), sc(92.0, "1X"));
        assert!(o[0].1.new_best && o[1].1.new_best && !o[2].1.new_best);
    }

    #[test]
    fn old_files_fill_speed_tiers() {
        let mut p = stepmania();
        let s = |pct: f64, m: &str| Score {
            percent: pct,
            speed_mod: Some(m.into()),
            ..Score::default()
        };
        p.record_score("Lee", key("a"), s(91.0, "1X"));
        p.record_score("Lee", key("b"), s(80.0, "C450"));
        assert!(p.fill_speed_tiers());
        assert_eq!(p.scores.len(), 4);
        // Idempotent.
        assert!(!p.fill_speed_tiers());
        let k = ScoreKey {
            speed: SpeedTier::OneX,
            ..key("a")
        };
        assert_eq!(p.best_for("Lee", &k).unwrap().percent, 91.0);
        let t = toml::to_string(&p).unwrap();
        assert!(t.contains("speed = \"1x\""));
        assert_eq!(read(&t), p);
    }

    fn key(song: &str) -> ScoreKey {
        ScoreKey {
            song: song.into(),
            style: "dance-single".into(),
            difficulty: "Hard".into(),
            rate_mod: false,
            speed: SpeedTier::Any,
            side: None,
            steps: String::new(),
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
        let mut p = stepmania();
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
        let mut p = stepmania();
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
        let mut p = stepmania();
        p.record_play("a", 10);
        p.record_play("b", 20);
        p.record_play("b", 30);
        p.record_play("c", 40);
        assert_eq!(p.most_played(2), ["b", "c"]);
        assert_eq!(p.recently_played(5), ["c", "b", "a"]);
    }

    #[test]
    fn toml_round_trip_and_merge() {
        let mut p = stepmania();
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
        let back = read(&text);
        assert_eq!(p, back);

        let mut other = stepmania();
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

    #[test]
    fn player_totals_and_steps_today() {
        let mut p = stepmania();
        let t0 = 1_800_000_000;
        let a = p.record_player_play("Lee", "2026-12-20", t0, 300);
        assert_eq!(
            (a.steps_today, a.plays_total, a.sessions_total),
            (300, 1, 1)
        );
        let a = p.record_player_play("Lee", "2026-12-20", t0 + 600, 200);
        assert_eq!(
            (a.steps_today, a.plays_total, a.sessions_total),
            (500, 2, 1)
        );
        assert_eq!(
            p.record_player_play("Kids", "2026-12-20", t0, 50)
                .steps_today,
            50
        );
        assert_eq!(p.steps_today("Lee", "2026-12-20"), 500);
        assert_eq!(p.steps_today("Lee", "2026-12-21"), 0);
        // Next day, after a long break: a new session, today restarts.
        let a = p.record_player_play("Lee", "2026-12-21", t0 + 86_400, 10);
        assert_eq!((a.steps_today, a.steps_total), (10, 510));
        assert_eq!((a.plays_total, a.sessions_total), (3, 2));
        p.players.get_mut("Lee").unwrap().up_next = "spicy".into();
        assert_eq!(p.up_next("Lee"), "spicy");
        assert_eq!(p.up_next("Nobody"), "");
        let text = toml::to_string(&p).unwrap();
        let back = read(&text);
        assert_eq!(back, p);
    }
}
