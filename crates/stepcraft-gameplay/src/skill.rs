//! The adaptive player skill rating: Fitness, Technical and Overall on the
//! ITG 1-20 chart scale, learned from a profile's recent plays.
//!
//! A player is described by their level and their *top accuracy*: what they
//! score on charts far below their level, limited by timing and not by the
//! chart. Both are learned from the *strong moments* of their recent plays
//! (Lee's idea, Dec 25, 2026): every play is cut into 6-second moments
//! ([`crate::moments`]), and the curve top accuracy x [`expected_accuracy`]
//! is laid so that a quarter of the moments of each difficulty are above it
//! (quantile regression at [`STRONG`]). Moments are only ever compared with others as hard as
//! them, so an easy stretch is no strength and a song's easy stretches don't
//! hide its hard ones, as they do in a whole song's score. A slip, a pattern
//! read wrong or a fail pulls a moment under the curve, where how far under
//! hardly matters. Recent plays count more, and new profiles are pulled
//! toward their starting level.
//!
//! What a player scores on a whole song is the curve over a usual song's
//! moments, less what they usually lose to their weaker ones ([`Skill::slack`]).
//! Plays whose moments aren't known (their log line is gone) count by that.
//!
//! Fitness and Technical are fitted alike, with a play's moments moved by
//! how its chart's Fitness and Technical ratings differ from its Overall. Overall
//! blends the two: below about level 8 it is mostly Technical, from 8 up
//! Fitness counts as much as Technical.
//!
//! The accuracy of a play is the one with the song's steady offset (the
//! median of the hits) taken out, so a sitting played 30 ms late isn't read
//! as low skill; the caller does that (`steady_accuracy` in the game).
//! Keyboard and pad plays are learned apart: the caller passes the plays of
//! one or the other.
//!
//! Rules (design review, accepted by Lee on Dec 20, 2026):
//! - Last ~35 pad songs, recent ones weighted more (Fitness never slower than
//!   the last ~40, Technical ~30); repeat plays of a chart count less.
//! - Big steps while new (the starting level fades out over 10 songs) and
//!   after time away (older plays count less after a 14-day gap for Fitness,
//!   28 days for Technical).
//! - No single song moves the skill more than 1 level (3 for a profile's first
//!   song, 1.5 after 5, 1 from 10 on), up or down, however far off it is, nor
//!   holds it further than that from what the others say, and
//!   a long song counts for no more than a 2-minute one.
//! - Songs left early, or whose level or speed was changed on the way, count
//!   by the moments that were played.
//! - Fitness evidence is capped at about 3 songs a day.
//! - After 2+ weeks away Fitness drifts down (up to 2 levels).
//! - Near-100% scores are weak evidence; a fail uses the accuracy up to the
//!   fail point (the caller records it) and counts in full (Dec 20 change:
//!   it was weighted 0.6, which let a profile's starting level outvote
//!   clear fails).
//! - Keyboard plays teach Technical only; the caller leaves out Guest plays,
//!   autoplay and note-changing mods, and passes a lower weight for plays
//!   away from the usual speed.
//! - "Someone else played?": after 20 songs, a play far outside the
//!   profile's usual spread (robust, MAD based) is held as provisional and
//!   counts only if 3 of the next 5 agree; Keep / Discard on the profile
//!   settings decides for good.
//! - Abandoned songs (no arrow pressed for a good part of the song, see
//!   [`crate::away`]) never count: the game stores them as discarded.
//! - Label bands are decimal offsets of the chart's Overall from the
//!   profile's Overall: Snooze below -3.5, Comfy to -1.5, Solid to +0.5,
//!   Spicy to +2.5, Long Shot above.
//!
//! Review history (see AGENTS.md, "Difficulty, skill and fatigue estimates"):
//! - Design reviewed by Claude Fable 5.2, December 2026:
//!   <https://claude.ai/artifact/WPspus6XFCSD1swzPZKLip>
//! - Implemented by Claude Opus 5.5, December 2026 (expected-accuracy curve:
//!   88% at your level, 95% two levels below, 72% two above, 47% four above).
//! - Claude Opus 5.5, Dec 20, 2026, after Lee's profile stayed ~2 levels too
//!   high through two fails: the starting level's weight 2 -> 1 song and fails
//!   no longer down-weighted (offered to Lee to keep or revert).
//! - Claude Opus 5.6, Dec 24, 2026: abandoned songs left out (Lee's ask); no
//!   other number changed.
//! - Claude Opus 5.6, Dec 24, 2026 (Lee's choice): the top accuracy, steady
//!   offsets taken out, keyboard and pad apart. Until then every player was
//!   expected to reach 95%+ on easy charts, so easy songs lowered the skill of
//!   a player whose timing tops out near 88%. Leaving each of Lee's first 16
//!   songs out in turn, the error in its predicted accuracy fell from about
//!   0.13 to 0.10. One player's data: worth another look with more.
//! - Claude Opus 5.6, Dec 24, 2026: the limit on one song, after a single 94%
//!   on a 13.6 took a 9.0 test profile of 14 songs to 17.4. No other number
//!   changed.
//! - Claude Opus 5.6, Dec 25, 2026 (Lee's idea and choice): strong moments
//!   instead of whole-song scores. Lee kept failing charts labelled Solid: at a
//!   skill of 10.8 (Solid to 11.3) 7 of 10 charts rated 10+ were failed and none of
//!   26 below. Replaying Lee's plays in order, each judged from the ones
//!   before, once past the first two songs no Solid chart was failed (0 of 11;
//!   Spicy 2 of 9, Long Shot 2 of 2; before: Solid 1 of 14). This is about the
//!   labels: it does not predict whole-song scores better (off by 5 points on
//!   charts under 9 and 7 from 9 up, mostly too low; before 4 and 5). A plain
//!   average of the best quarter of all moments reads far too low when only
//!   easy songs are played, hence the comparison at equal difficulty. One
//!   player's data.
//! - Claude Opus 5.6, Dec 25, 2026 (Lee's ask): songs played faster than
//!   normal count in full, not half, as the harder songs they are; slowed ones
//!   stay at half. Reasoned, not checked against play data.
//!
//! These numbers are estimates, not exact rules. A significantly newer or more
//! capable model, or anyone with a much larger set of play data, should offer
//! the maintainer a reassessment. Offer; don't silently change the numbers.
//! Add a line above with your model name and date when you review it again.

use stepcraft_config::{Moment, SkillPlay};

/// Fitness recency: weights fall by e every this many songs (the review's
/// ~35-song window, never slower than ~40 for Fitness, ~30 for Technical).
const FITNESS_TAU: f64 = 40.0;
/// Technical recency (see [`FITNESS_TAU`]).
const TECHNICAL_TAU: f64 = 30.0;
/// The starting level's weight, in moments, while new; it fades over
/// [`NEW_SONGS`].
const PRIOR_WEIGHT: f64 = 8.0;
/// Songs until a profile is no longer new (bigger steps until then).
pub const NEW_SONGS: u32 = 10;
/// Songs before an adaptive profile's range follows its skill (it uses the
/// starting range until then): "LEARNING n/5".
pub const LEARNING_SONGS: u32 = 5;
/// Fitness evidence per day, in songs.
const FITNESS_PER_DAY: f64 = 3.0;
/// Days away before Fitness loosens and drifts down; Technical loosens
/// after twice that.
const AWAY_DAYS: f64 = 14.0;
/// Most Fitness drifts down after time away.
const AWAY_DROP_MAX: f64 = 2.0;
/// Older plays' weight after such a gap.
const AWAY_LOOSEN: f64 = 0.4;
/// "Someone else?" checks start after this many songs.
pub const OUTLIER_AFTER: usize = 20;
/// Robust standard deviations beyond which a play is held.
const OUTLIER_SD: f64 = 2.5;
/// The smallest spread the outlier check assumes (levels).
const OUTLIER_MIN_SPREAD: f64 = 0.75;

/// The most levels one song may move the skill (see [`one_song_limit`]): the first
/// one, and once a profile is no longer new.
const ONE_SONG_NEW: f64 = 3.0;
const ONE_SONG: f64 = 1.0;

/// Expected-accuracy curve: a logistic in skill minus chart level.
const CURVE_MID: f64 = -3.8;
const CURVE_WIDTH: f64 = 1.9;
/// How much one song's accuracy scatters around the curve (0-1).
const ACC_SD: f64 = 0.07;
/// The share of a player's moments under their curve: the strong ones are
/// the quarter above it.
pub const STRONG: f64 = 0.75;
/// How far off a moment is, for its cost of being off the curve to be 1.
const MOMENT_OFF: f64 = 0.05;
/// A song counts as this many moments at most (2 minutes)...
const SONG_MOMENTS: f64 = 20.0;
/// ...and one of which only the score is known as this many.
const SCORE_MOMENTS: f64 = 10.0;
/// What a whole song's score is under the strong curve while there are no
/// moments to tell.
const USUAL_SLACK: f64 = 0.04;
/// How many songs that counts as.
const SLACK_SONGS: f64 = 2.0;
/// Where the moments of a chart sit against its rating: the 10th, 30th,
/// 50th, 70th and 90th percentiles over 2,019 official charts
/// (`stepcraft-chart/examples/moment_map.rs`).
const SONG_SHAPE: [f64; 5] = [-3.0, -1.5, -0.8, -0.3, 0.2];
/// How far above the hardest moments played a level may be learned: a flat
/// score on easy charts fits any level above them.
const ABOVE_TRIED: f64 = 2.5;
/// How many moments make a level tried.
const TRIED: f64 = 6.0;
/// A song this far off the curve (0-1) may be holding it.
const FAR_OFF: f64 = 0.08;
/// How many moments' worth of doubt a top accuracy [`TOP_SD`] below 100% is.
const TOP_WEIGHT: f64 = 1.0;
/// Everyone's top accuracy is taken as 100% until their scores on easier
/// charts say otherwise; this is how far below is still ordinary.
const TOP_SD: f64 = 0.08;
/// The lowest top accuracy: below this the charts were simply too hard.
const TOP_MIN: f64 = 0.75;
/// How far the starting level may be off (levels).
const START_SD: f64 = 2.0;
/// How far one song may stray from the player's level (levels).
const SONG_SD: f64 = 2.0;
/// The lowest and highest skill levels.
const LEVEL_MIN: f64 = 0.5;
const LEVEL_MAX: f64 = 25.0;

/// Expected accuracy (0-1) for a player of `skill` on a chart of `level`.
pub fn expected_accuracy(skill: f64, level: f64) -> f64 {
    let d = skill - level;
    1.0 / (1.0 + (-(d - CURVE_MID) / CURVE_WIDTH).exp())
}

/// [`expected_accuracy`] over a whole song rated `level`: the mean over a
/// usual song's moments.
fn song_accuracy(skill: f64, level: f64) -> f64 {
    let n = SONG_SHAPE.len() as f64;
    SONG_SHAPE
        .iter()
        .map(|d| expected_accuracy(skill, level + d))
        .sum::<f64>()
        / n
}

/// Overall from Fitness and Technical: mostly Technical below about 8,
/// with Fitness counting as much from 8 up.
pub fn overall(fitness: f64, technical: f64) -> f64 {
    let top = fitness.max(technical);
    let x = ((top - 6.0) / 2.5).clamp(0.0, 1.0);
    let a = 0.5 * x * x * (3.0 - 2.0 * x);
    technical * (1.0 - a) + fitness * a
}

/// A profile's learned skill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skill {
    pub overall: f64,
    pub fitness: f64,
    pub technical: f64,
    /// Top accuracy (0-1): what this player scores on charts far below their
    /// level, limited by their timing and not by the chart.
    pub top: f64,
    /// How far their usual score is under their strong moments (0-1).
    pub slack: f64,
    /// Plays that counted.
    pub songs: u32,
}

impl Skill {
    /// A new profile at its starting level.
    pub fn starting(level: f64) -> Self {
        Skill {
            overall: level,
            fitness: level,
            technical: level,
            top: 1.0,
            slack: USUAL_SLACK,
            songs: 0,
        }
    }

    /// Still learning: the adaptive range stays the starting one.
    pub fn learning(&self) -> bool {
        self.songs < LEARNING_SONGS
    }

    /// Expected accuracy (0-1) on a chart of `level` (Overall).
    pub fn expected(&self, level: f64) -> f64 {
        (self.top * song_accuracy(self.overall, level) - self.slack).max(0.0)
    }

    /// The accuracy (0-1) their strong moments reach at a moment's `level`.
    pub fn strong(&self, level: f64) -> f64 {
        self.top * expected_accuracy(self.overall, level)
    }

    /// The level a single song was played at on one axis, for a player at
    /// `skill` there who scored `acc` on a chart of `level`. Near the
    /// player's top accuracy a score says little, so it stays close to
    /// `skill`; a score on a hard chart, or a poor one, moves it fully.
    pub fn song_level(&self, skill: f64, level: f64, acc: f64) -> f64 {
        self.level_for(skill, acc, |s| song_accuracy(s, level))
    }

    fn level_for(&self, skill: f64, acc: f64, reach: impl Fn(f64) -> f64) -> f64 {
        let cost = |s: f64| {
            ((acc + self.slack - self.top * reach(s)) / ACC_SD).powi(2)
                + ((s - skill) / SONG_SD).powi(2)
        };
        // Within 8 levels, to 0.02.
        (-400..=400)
            .map(|i| skill + f64::from(i) * 0.02)
            .map(|s| (cost(s), s))
            .fold((f64::MAX, skill), |a, b| if b.0 < a.0 { b } else { a })
            .1
    }

    /// How far above (or below) their Overall the player played one song,
    /// in levels.
    pub fn residual(&self, level: f64, acc: f64) -> f64 {
        self.song_level(self.overall, level, acc) - self.overall
    }

    /// The same for a saved play: against its own moments where they are
    /// known (a song left early or changed on the way has no other measure).
    fn play_residual(&self, p: &SkillPlay) -> f64 {
        let Some(m) = moments_of(p) else {
            return self.residual(f64::from(p.overall), f64::from(p.accuracy));
        };
        let rows: f64 = m.iter().map(|m| f64::from(m.2)).sum();
        let mean = |f: &dyn Fn(&Moment) -> f64| {
            m.iter().map(|m| f64::from(m.2) * f(m)).sum::<f64>() / rows
        };
        let acc = mean(&|m| f64::from(m.1));
        self.level_for(self.overall, acc, |s| {
            mean(&|m| expected_accuracy(s, f64::from(m.0)))
        }) - self.overall
    }

    /// The fit label of a chart rated `level` (Overall) for this player.
    pub fn fit(&self, level: f64) -> Fit {
        Fit::of(level - self.overall)
    }

    /// The adaptive difficulty range: (min, nominal, max) chart meters,
    /// round(Overall) - 1 ..= round(Overall) + 2.
    pub fn range(&self) -> (i32, i32, i32) {
        let m = self.overall.round() as i32;
        ((m - 1).max(1), m.max(1), (m + 2).max(1))
    }
}

/// How a chart fits a player (Lee's labels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Fit {
    Snooze,
    Comfy,
    Solid,
    Spicy,
    LongShot,
}

impl Fit {
    pub const ALL: [Fit; 5] = [
        Fit::Snooze,
        Fit::Comfy,
        Fit::Solid,
        Fit::Spicy,
        Fit::LongShot,
    ];

    /// The label for a chart `d` levels above the player's Overall.
    pub fn of(d: f64) -> Fit {
        if d < -3.5 {
            Fit::Snooze
        } else if d < -1.5 {
            Fit::Comfy
        } else if d < 0.5 {
            Fit::Solid
        } else if d < 2.5 {
            Fit::Spicy
        } else {
            Fit::LongShot
        }
    }

    /// The band's offsets from the player's Overall (open ends at ±20).
    pub fn band(self) -> (f64, f64) {
        match self {
            Fit::Snooze => (-20.0, -3.5),
            Fit::Comfy => (-3.5, -1.5),
            Fit::Solid => (-1.5, 0.5),
            Fit::Spicy => (0.5, 2.5),
            Fit::LongShot => (2.5, 20.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Fit::Snooze => "Snooze",
            Fit::Comfy => "Comfy",
            Fit::Solid => "Solid",
            Fit::Spicy => "Spicy",
            Fit::LongShot => "Long Shot",
        }
    }
}

/// What the model made of one play (for the profile screen and results).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Counted normally.
    Counted,
    /// Far off the profile's usual results: waiting for the next 5 songs
    /// (or Keep / Discard).
    Held,
    /// Far off, then confirmed by the next songs (or kept).
    Confirmed,
    /// Discarded by the player.
    Discarded,
}

/// The skill estimate and each play's verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct Estimate {
    pub skill: Skill,
    /// Per play, in the order given.
    pub verdicts: Vec<Verdict>,
    /// Overall after each play that counted, oldest first.
    pub history: Vec<f64>,
}

/// Options for [`estimate`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// The starting level (the profile's starting nominal).
    pub start: f64,
    /// Unix seconds now (for time away).
    pub now: u64,
    /// Seconds added to Unix time to get local time (days roll at 4 AM
    /// local).
    pub utc_offset: i64,
}

fn local_day(at: u64, utc_offset: i64) -> i64 {
    (at as i64 + utc_offset - 4 * 3600).div_euclid(86_400)
}

/// Each play's share of Fitness and Technical evidence by its chart's mix:
/// the stronger axis gets the whole play, the other its ratio.
fn shares(p: &SkillPlay) -> (f64, f64) {
    let f = f64::from(p.fitness).max(0.5);
    let t = f64::from(p.technical).max(0.5);
    let m = f.max(t);
    let sf = if p.keyboard { 0.0 } else { f / m };
    (sf, t / m)
}

/// A play's moments, if it has any.
fn moments_of(p: &SkillPlay) -> Option<&[Moment]> {
    p.moments
        .as_ref()
        .map(|m| m.moments.as_slice())
        .filter(|m| !m.is_empty())
}

/// A handful of moments alike in level and accuracy (or one whole song's score).
#[derive(Clone, Copy, Default)]
struct Seen {
    level: f64,
    acc: f64,
    w: f64,
}

/// The evidence on one axis.
#[derive(Default)]
struct Evidence {
    /// Moments, put together by level and accuracy to keep the fit quick.
    moments: std::collections::HashMap<(i32, i32), Seen>,
    /// Whole songs of which only the score is known, by the chart's rating.
    songs: Vec<Seen>,
}

impl Evidence {
    /// Adds a play at weight `w`, its chart `shift` levels harder on this
    /// axis than its Overall.
    fn add(&mut self, p: &SkillPlay, shift: f64, w: f64) {
        if w <= 0.0 {
            return;
        }
        let Some(moments) = moments_of(p) else {
            self.songs.push(Seen {
                level: f64::from(p.overall) + shift,
                acc: f64::from(p.accuracy),
                w: w * SCORE_MOMENTS,
            });
            return;
        };
        let w = w * (SONG_MOMENTS / moments.len() as f64).min(1.0);
        for m in moments {
            let (level, acc) = (f64::from(m.0) + shift, f64::from(m.1));
            let key = ((level * 4.0).round() as i32, (acc * 50.0).round() as i32);
            let s = self.moments.entry(key).or_default();
            // The means of what is put together.
            s.level = (s.level * s.w + level * w) / (s.w + w);
            s.acc = (s.acc * s.w + acc * w) / (s.w + w);
            s.w += w;
        }
    }

    /// The level of the hardest [`TRIED`] moments.
    fn tried(&self) -> f64 {
        let hardest = SONG_SHAPE[SONG_SHAPE.len() - 1];
        let mut seen: Vec<(f64, f64)> = self
            .moments
            .values()
            .map(|m| (m.level, m.w))
            .chain(self.songs.iter().map(|m| (m.level + hardest, m.w)))
            .collect();
        seen.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.total_cmp(&b.1)));
        let mut w = 0.0;
        for (level, more) in &seen {
            w += more;
            if w >= TRIED {
                return *level;
            }
        }
        seen.last().map_or(LEVEL_MIN, |s| s.0)
    }

    fn is_empty(&self) -> bool {
        self.moments.is_empty() && self.songs.is_empty()
    }
}

/// The level within `limit` of `from` whose curve has [`STRONG`] of the
/// moments under it (and the songs' scores, their usual slack added, around
/// it), no higher than the moments tried can tell, and the top accuracy: found along with it, or `top` if given. The
/// starting level `start` holds it with weight `prior`.
fn fit_axis(
    seen: &Evidence,
    start: f64,
    prior: f64,
    (from, limit): (f64, f64),
    top: Option<f64>,
) -> (f64, f64) {
    if seen.is_empty() {
        return (from, top.unwrap_or(1.0));
    }
    // In a fixed order, so the same plays always give the same sums.
    let mut moments: Vec<Seen> = seen.moments.values().copied().collect();
    moments.sort_by(|a, b| a.level.total_cmp(&b.level).then(a.acc.total_cmp(&b.acc)));
    let mut reach: Vec<f64> = Vec::new();
    // The cost of level `s` with its best top accuracy, and that.
    let mut cost = |s: f64| {
        reach.clear();
        reach.extend(moments.iter().map(|m| expected_accuracy(s, m.level)));
        reach.extend(seen.songs.iter().map(|m| song_accuracy(s, m.level)));
        let (of_moments, of_songs) = reach.split_at(moments.len());
        let at = |t: f64| {
            let mut c = TOP_WEIGHT * ((t - 1.0) / TOP_SD).powi(2);
            for (m, e) in moments.iter().zip(of_moments) {
                let r = m.acc - t * e;
                let side = if r > 0.0 { STRONG } else { STRONG - 1.0 };
                c += m.w * side * r / MOMENT_OFF;
            }
            for (m, e) in seen.songs.iter().zip(of_songs) {
                c += m.w * 0.5 * (m.acc + USUAL_SLACK - t * e).abs() / MOMENT_OFF;
            }
            c
        };
        let (mut lo, mut hi) = (TOP_MIN, 1.0);
        let t = top.unwrap_or_else(|| {
            // The cost has one valley in the top accuracy.
            for _ in 0..12 {
                let (a, b) = (lo + (hi - lo) * 0.382, lo + (hi - lo) * 0.618);
                if at(a) <= at(b) {
                    hi = b;
                } else {
                    lo = a;
                }
            }
            0.5 * (lo + hi)
        });
        (at(t) + prior * ((s - start) / START_SD).powi(2), t)
    };
    let (lo, hi) = (
        (from - limit).max(LEVEL_MIN),
        (from + limit)
            .min((seen.tried() + ABOVE_TRIED).max(from))
            .clamp(LEVEL_MIN, LEVEL_MAX),
    );
    let mut best = (f64::MAX, from, 1.0);
    let mut around = (lo, hi);
    for step in [0.25, 0.05, 0.01] {
        let n = ((around.1 - around.0) / step).ceil().max(0.0) as usize;
        for i in 0..=n {
            let s = (around.0 + i as f64 * step).min(around.1);
            let (c, t) = cost(s);
            if c < best.0 {
                best = (c, s, t);
            }
        }
        around = ((best.1 - step).max(lo), (best.1 + step).min(hi));
    }
    (best.1, best.2)
}

/// Where the axes stand: `all` is the one the top accuracy is read with, and
/// a keyboard player's Overall.
#[derive(Clone, Copy)]
struct Axes {
    all: f64,
    fitness: f64,
    technical: f64,
    top: f64,
    slack: f64,
}

/// Fits the plays numbered `counted` (oldest first), each axis within
/// `limit` of where it is in `now`, with the starting level at weight
/// `prior`.
fn fit_plays(
    plays: &[SkillPlay],
    counted: &[usize],
    prior: f64,
    (now, limit): (Axes, f64),
    o: &Options,
) -> Axes {
    let mut fit = Evidence::default();
    let mut tech = Evidence::default();
    let mut all = Evidence::default();
    // Fitness evidence per local day, capped at about 3 songs: a big day's
    // songs all count proportionally less.
    let mut per_day: std::collections::HashMap<i64, f64> = Default::default();
    for &i in counted {
        let p = &plays[i];
        *per_day.entry(local_day(p.at, o.utc_offset)).or_insert(0.0) +=
            f64::from(p.weight).clamp(0.0, 1.0) * shares(p).0;
    }
    let mut loosen_f = 1.0;
    let mut loosen_t = 1.0;
    let mut newer_at: Option<u64> = None;
    let mut repeats: std::collections::HashMap<&str, u32> = Default::default();
    let mut weights: Vec<(usize, f64)> = Vec::with_capacity(counted.len());
    // Newest first.
    for (rank, &i) in counted.iter().rev().enumerate() {
        let p = &plays[i];
        if let Some(t) = newer_at {
            let gap = t.saturating_sub(p.at) as f64 / 86_400.0;
            if gap > AWAY_DAYS {
                loosen_f *= AWAY_LOOSEN;
            }
            if gap > 2.0 * AWAY_DAYS {
                loosen_t *= AWAY_LOOSEN;
            }
        }
        newer_at = Some(p.at);
        let rep = repeats.entry(p.chart.as_str()).or_insert(0);
        let repeat = 1.0 / (1.0 + 0.5 * f64::from(*rep));
        *rep += 1;
        let mut w = f64::from(p.weight).clamp(0.0, 1.0) * repeat;
        if p.accuracy >= 0.98 {
            w *= 0.5;
        }
        let (sf, st) = shares(p);
        let r = rank as f64;
        let wf = w * sf * (-r / FITNESS_TAU).exp() * loosen_f;
        let wt = w * st * (-r / TECHNICAL_TAU).exp() * loosen_t;
        let day_total = per_day
            .get(&local_day(p.at, o.utc_offset))
            .copied()
            .unwrap_or(0.0);
        let wf = if day_total > FITNESS_PER_DAY {
            wf * FITNESS_PER_DAY / day_total
        } else {
            wf
        };
        // Keyboard plays say nothing about Fitness (their share is 0).
        fit.add(p, f64::from(p.fitness - p.overall), wf);
        tech.add(p, f64::from(p.technical - p.overall), wt);
        all.add(p, 0.0, wt);
        weights.push((i, wt));
    }
    // The top accuracy comes from all the evidence at once; then each axis
    // is read against it.
    let (level, top) = fit_axis(&all, o.start, prior, (now.all, limit), None);
    let axis =
        |seen: &Evidence, from: f64| fit_axis(seen, o.start, prior, (from, limit), Some(top)).0;
    // How far whole songs usually are under the curve: the median, so songs
    // that went wrong or were left early don't count as usual.
    let under = weights.iter().map(|&(i, w)| {
        let p = &plays[i];
        let strong = top * song_accuracy(level, f64::from(p.overall));
        (strong - f64::from(p.accuracy), w)
    });
    let slack = weighted_median(under.chain([(USUAL_SLACK, SLACK_SONGS)]).collect());
    Axes {
        all: level,
        fitness: axis(&fit, now.fitness),
        technical: axis(&tech, now.technical),
        top,
        slack: slack.clamp(0.0, 0.3),
    }
}

fn on_keyboard_only(plays: &[SkillPlay], counted: &[usize]) -> bool {
    !counted.is_empty() && counted.iter().all(|&i| plays[i].keyboard)
}

/// The most levels one song may move the skill, after `before` songs: 3 for
/// the first, 1.5 after 5, 1 from 10 on.
fn one_song_limit(before: usize) -> f64 {
    (ONE_SONG_NEW / (1.0 + before as f64 / 5.0)).max(ONE_SONG)
}

/// The skill as the songs come in, one at a time.
struct Learner<'a> {
    plays: &'a [SkillPlay],
    o: &'a Options,
    /// The plays that counted so far.
    counted: Vec<usize>,
    axes: Axes,
    skill: Skill,
    /// Overall after each of them.
    history: Vec<f64>,
}

impl<'a> Learner<'a> {
    fn new(plays: &'a [SkillPlay], o: &'a Options) -> Self {
        Learner {
            plays,
            o,
            counted: Vec::new(),
            axes: Axes {
                all: o.start,
                fitness: o.start,
                technical: o.start,
                top: 1.0,
                slack: USUAL_SLACK,
            },
            skill: Skill::starting(o.start),
            history: Vec::new(),
        }
    }

    /// Counts play `i`. No song moves the skill further than
    /// [`one_song_limit`]: level and top accuracy look alike to a player who
    /// has only played what suits them, and one great score on a much harder
    /// chart once took a 9.0 to 17.4 in a demo recording.
    fn count(&mut self, i: usize) {
        let limit = one_song_limit(self.counted.len());
        self.counted.push(i);
        let n = self.counted.len();
        let prior = PRIOR_WEIGHT * (1.0 - n as f64 / f64::from(NEW_SONGS)).max(0.0);
        let fit = |plays: &[usize]| fit_plays(self.plays, plays, prior, (self.axes, limit), self.o);
        let mut a = fit(&self.counted);
        // Nor does it hold the skill further than that from what all the
        // others say, as the next songs come in.
        let (off, odd) = self.oddest(&a);
        if n > 1 && off > FAR_OFF {
            let others: Vec<usize> = self.counted.iter().copied().filter(|&i| i != odd).collect();
            let b = fit(&others);
            let hold = |x: f64, y: f64| x.clamp(y - limit, y + limit);
            a.all = hold(a.all, b.all);
            a.fitness = hold(a.fitness, b.fitness);
            a.technical = hold(a.technical, b.technical);
        }
        self.axes = a;
        self.skill = Skill {
            overall: if on_keyboard_only(self.plays, &self.counted) {
                a.all
            } else {
                overall(a.fitness, a.technical)
            },
            fitness: a.fitness,
            technical: a.technical,
            top: a.top,
            slack: a.slack,
            songs: n as u32,
        };
        self.history.push(self.skill.overall);
    }

    /// The counted play furthest from the curve, and how far (0-1).
    fn oddest(&self, a: &Axes) -> (f64, usize) {
        let off = |i: usize| {
            let p = &self.plays[i];
            let (sum, rows) = match moments_of(p) {
                Some(m) => m.iter().fold((0.0, 0.0), |(s, n), m| {
                    let w = f64::from(m.2);
                    let e = a.top * expected_accuracy(a.all, f64::from(m.0)) - a.slack;
                    (s + w * (f64::from(m.1) - e), n + w)
                }),
                None => {
                    let e = a.top * song_accuracy(a.all, f64::from(p.overall)) - a.slack;
                    (f64::from(p.accuracy) - e, 1.0)
                }
            };
            f64::abs(sum / rows)
        };
        let mut worst = (-1.0, 0);
        for &i in &self.counted {
            let x = off(i);
            if x > worst.0 {
                worst = (x, i);
            }
        }
        worst
    }

    /// The skill now. Time away: Fitness drifts down after two weeks (up to
    /// 2 levels).
    fn skill(&self) -> Skill {
        let mut s = self.skill;
        let Some(last) = self.counted.last().map(|&i| self.plays[i].at) else {
            return s;
        };
        let away = self.o.now.saturating_sub(last) as f64 / 86_400.0;
        if away > AWAY_DAYS {
            s.fitness -= ((away - AWAY_DAYS) / AWAY_DAYS).min(AWAY_DROP_MAX);
            if !on_keyboard_only(self.plays, &self.counted) {
                s.overall = overall(s.fitness, s.technical);
            }
        }
        s
    }
}

/// The value with half the weight (`.1`) on either side.
fn weighted_median(mut v: Vec<(f64, f64)>) -> f64 {
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = 0.5 * v.iter().map(|x| x.1).sum::<f64>();
    let mut sum = 0.0;
    for (x, w) in &v {
        sum += w;
        if sum >= half {
            return *x;
        }
    }
    0.0
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    let m = v.len() / 2;
    if v.len() % 2 == 1 {
        v[m]
    } else {
        0.5 * (v[m - 1] + v[m])
    }
}

/// Learns the skill from `plays` (oldest first), deciding along the way
/// which plays look like someone else (see the module docs).
pub fn estimate(plays: &[SkillPlay], o: &Options) -> Estimate {
    let mut verdicts: Vec<Verdict> = plays
        .iter()
        .map(|p| match p.verdict {
            v if v < 0 => Verdict::Discarded,
            v if v > 0 => Verdict::Confirmed,
            _ => Verdict::Counted,
        })
        .collect();
    // Residual of each play against the skill learned from the plays
    // before it (in Overall terms).
    let mut residuals: Vec<Option<f64>> = vec![None; plays.len()];
    let mut learner = Learner::new(plays, o);
    for i in 0..plays.len() {
        if verdicts[i] == Verdict::Discarded {
            continue;
        }
        let before = learner.skill;
        let counted_before = learner.counted.len();
        let p = &plays[i];
        let r = before.play_residual(p);
        residuals[i] = Some(r);
        if counted_before < OUTLIER_AFTER || verdicts[i] != Verdict::Counted {
            learner.count(i);
            continue;
        }
        let mut recent: Vec<f64> = residuals[..i]
            .iter()
            .rev()
            .zip(verdicts[..i].iter().rev())
            .filter(|(_, v)| matches!(v, Verdict::Counted | Verdict::Confirmed))
            .filter_map(|(r, _)| *r)
            .take(30)
            .collect();
        let med = median(&mut recent.clone());
        let mut dev: Vec<f64> = recent.iter_mut().map(|x| (*x - med).abs()).collect();
        let spread = (1.4826 * median(&mut dev)).max(OUTLIER_MIN_SPREAD);
        if (r - med).abs() > OUTLIER_SD * spread {
            verdicts[i] = Verdict::Held;
        } else {
            learner.count(i);
        }
    }
    // A held play is confirmed when 3 of the next 5 land on its side.
    let mut confirmed = false;
    for i in 0..plays.len() {
        if verdicts[i] != Verdict::Held || plays[i].verdict != 0 {
            continue;
        }
        let Some(r) = residuals[i] else { continue };
        let next: Vec<f64> = (i + 1..plays.len())
            .filter(|&j| verdicts[j] != Verdict::Discarded)
            .filter_map(|j| residuals[j])
            .take(5)
            .collect();
        let agree = next
            .iter()
            .filter(|&&x| x.signum() == r.signum() && x.abs() > OUTLIER_MIN_SPREAD)
            .count();
        if agree >= 3 {
            verdicts[i] = Verdict::Confirmed;
            confirmed = true;
        }
    }
    // Songs held at first count after all: learn again with them.
    if confirmed {
        learner = Learner::new(plays, o);
        for (i, v) in verdicts.iter().enumerate() {
            if matches!(v, Verdict::Counted | Verdict::Confirmed) {
                learner.count(i);
            }
        }
    }
    Estimate {
        skill: learner.skill(),
        verdicts,
        history: learner.history,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A play of which only the score is known.
    fn scored(at: u64, chart: &str, level: f32, acc: f32) -> SkillPlay {
        SkillPlay {
            at,
            chart: chart.into(),
            overall: level,
            fitness: level,
            technical: level,
            accuracy: acc,
            weight: 1.0,
            ..SkillPlay::default()
        }
    }

    /// A song rated `level` by a player at `skill` with a top accuracy of
    /// `top`: 20 moments, a quarter of them above their curve.
    fn by(skill: f64, top: f64, at: u64, chart: &str, level: f32) -> SkillPlay {
        let mut moments = Vec::new();
        for d in SONG_SHAPE {
            let m = f64::from(level) + d;
            for off in [0.02, -0.01, -0.07, -0.18] {
                let acc = (top * expected_accuracy(skill, m) + off).clamp(0.0, 1.0);
                moments.push(Moment(m as f32, acc as f32, 30));
            }
        }
        let acc = moments.iter().map(|m| m.1).sum::<f32>() / moments.len() as f32;
        SkillPlay {
            moments: Some(std::sync::Arc::new(stepcraft_config::Moments {
                moments,
                tallies: Vec::new(),
            })),
            ..scored(at, chart, level, acc)
        }
    }

    fn opts(now: u64) -> Options {
        Options {
            start: 5.0,
            now,
            utc_offset: 0,
        }
    }

    #[test]
    fn curve_matches_its_design_points() {
        assert!((expected_accuracy(9.0, 9.0) - 0.88).abs() < 0.01);
        assert!((expected_accuracy(9.0, 7.0) - 0.955).abs() < 0.01);
        assert!((expected_accuracy(9.0, 11.0) - 0.72).abs() < 0.01);
        assert!((expected_accuracy(9.0, 13.0) - 0.47).abs() < 0.02);
    }

    #[test]
    fn new_profile_sits_at_its_start_and_learns_fast() {
        let e = estimate(&[], &opts(0));
        assert_eq!(e.skill.overall, 5.0);
        assert!(e.skill.learning());
        // Ten songs around 9 by a level-9 player.
        let plays: Vec<SkillPlay> = (0..10)
            .map(|i| {
                let level = 8.0 + 0.5 * (i % 5) as f32;
                by(9.0, 0.95, 1_000_000 + i * 86_400, &format!("c{i}"), level)
            })
            .collect();
        let e = estimate(&plays, &opts(2_000_000));
        assert!((e.skill.overall - 9.0).abs() < 0.4, "{:?}", e.skill);
        assert!((e.skill.top - 0.95).abs() < 0.03, "{:?}", e.skill);
        assert!(!e.skill.learning());
        // It says what they will score, too.
        let next = by(9.0, 0.95, 0, "n", 9.7);
        let off = e.skill.expected(9.7) - f64::from(next.accuracy);
        assert!(off.abs() < 0.02, "{off}");
        // Near enough the same where only the scores are known.
        let scores: Vec<SkillPlay> = plays
            .iter()
            .map(|p| SkillPlay {
                moments: None,
                ..p.clone()
            })
            .collect();
        let s = estimate(&scores, &opts(2_000_000)).skill;
        assert!((s.overall - 9.0).abs() < 1.2, "{s:?}");
    }

    #[test]
    fn a_songs_easy_stretches_dont_hide_its_hard_ones() {
        // Most of each song is easy, the rest falls apart at 10.
        let plays: Vec<SkillPlay> = (0..12)
            .map(|i| {
                let mut p = by(8.0, 0.9, 1_000_000 + i * 600, &format!("c{i}"), 10.0);
                let m = std::sync::Arc::make_mut(p.moments.as_mut().unwrap());
                for k in 0..40 {
                    m.moments
                        .push(Moment(4.0, 0.85 + 0.01 * (k % 8) as f32, 30));
                }
                p.accuracy = m.moments.iter().map(|m| m.1).sum::<f32>() / m.moments.len() as f32;
                p
            })
            .collect();
        let s = estimate(&plays, &opts(1_100_000)).skill;
        assert!((s.overall - 8.0).abs() < 0.6, "{s:?}");
        assert_eq!(s.fit(10.0), Fit::Spicy);
        // Their whole scores alone look a good deal stronger.
        let scores: Vec<SkillPlay> = plays
            .iter()
            .map(|p| SkillPlay {
                moments: None,
                ..p.clone()
            })
            .collect();
        let whole = estimate(&scores, &opts(1_100_000)).skill;
        assert!(whole.overall > s.overall + 1.0, "{whole:?}");
    }

    #[test]
    fn a_few_awful_moments_hardly_matter() {
        let mut plays: Vec<SkillPlay> = (0..12)
            .map(|i| {
                let level = 8.0 + 0.5 * (i % 5) as f32;
                by(9.0, 0.95, 1_000_000 + i * 600, &format!("c{i}"), level)
            })
            .collect();
        let before = estimate(&plays, &opts(1_100_000)).skill;
        for p in &mut plays {
            let m = std::sync::Arc::make_mut(p.moments.as_mut().unwrap());
            // Lost the thread twice.
            m.moments[7].1 = 0.05;
            m.moments[11].1 = 0.05;
        }
        let after = estimate(&plays, &opts(1_100_000)).skill;
        assert!((after.overall - before.overall).abs() < 0.3);
    }

    #[test]
    fn fitness_counts_about_three_songs_a_day() {
        // A song a day at 8 for 20 days, then a 12-song day way higher.
        let mut plays: Vec<SkillPlay> = (0..20)
            .map(|i| by(8.0, 0.95, 1_000_000 + i * 86_400, &format!("a{i}"), 8.0))
            .collect();
        let day = 1_000_000 + 21 * 86_400;
        plays.extend((0..12).map(|i| by(11.0, 0.95, day + i * 60, &format!("b{i}"), 11.0)));
        let e = estimate(&plays, &opts(day + 3600));
        assert!(e.skill.technical > e.skill.fitness + 0.3, "{:?}", e.skill);
    }

    #[test]
    fn fitness_drifts_down_after_two_weeks_away() {
        let plays: Vec<SkillPlay> = (0..20)
            .map(|i| by(9.0, 0.95, 1_000_000 + i * 86_400, &format!("c{i}"), 9.0))
            .collect();
        let last = plays.last().unwrap().at;
        let fresh = estimate(&plays, &opts(last + 86_400)).skill;
        let away = estimate(&plays, &opts(last + 60 * 86_400)).skill;
        assert!(away.fitness < fresh.fitness - 1.5);
        assert!((away.technical - fresh.technical).abs() < 1e-9);
    }

    #[test]
    fn a_far_off_play_is_held_until_the_next_ones_agree() {
        let mut plays: Vec<SkillPlay> = (0..30)
            .map(|i| {
                let level = 8.0 + 0.5 * (i % 5) as f32;
                by(9.0, 0.95, 1_000_000 + i * 3600, &format!("c{i}"), level)
            })
            .collect();
        // Someone much better plays a 14.
        plays.push(by(15.0, 0.97, 1_200_000, "x", 14.0));
        let e = estimate(&plays, &opts(1_300_000));
        assert_eq!(e.verdicts.last(), Some(&Verdict::Held));
        assert!(e.skill.overall < 9.6, "{:?}", e.skill);
        // Then they keep playing like that: it was real progress.
        for i in 0..4 {
            plays.push(by(15.0, 0.97, 1_210_000 + i * 600, &format!("y{i}"), 14.0));
        }
        let e = estimate(&plays, &opts(1_300_000));
        assert_eq!(e.verdicts[30], Verdict::Confirmed);
    }

    #[test]
    fn keyboard_plays_teach_technical_only() {
        let plays: Vec<SkillPlay> = (0..10)
            .map(|i| SkillPlay {
                keyboard: true,
                ..by(10.0, 0.95, 1_000_000 + i * 86_400, &format!("c{i}"), 10.5)
            })
            .collect();
        let s = estimate(&plays, &opts(2_000_000)).skill;
        assert!((s.technical - 10.0).abs() < 0.5, "{s:?}");
        assert_eq!(s.fitness, 5.0);
        assert!((s.overall - s.technical).abs() < 0.1);
    }

    #[test]
    fn one_great_score_moves_the_skill_a_level_at_most() {
        let o = Options {
            start: 9.0,
            ..opts(9_000)
        };
        let usual = |at: u64, k: u64| {
            by(
                9.0,
                0.95,
                at + k,
                &format!("{at}-{k}"),
                7.5 + 0.5 * (k % 5) as f32,
            )
        };
        let mut plays: Vec<SkillPlay> = (0..14).map(|k| usual(1_000, k)).collect();
        let before = estimate(&plays, &o).skill;
        // Like the demo recording's song (it once went from 9.0 to 17.4),
        // and a wilder one.
        for level in [13.6, 18.0] {
            for great in [
                by(20.0, 1.0, 2_000, "great", level),
                scored(2_000, "great", level, 0.96),
            ] {
                let mut p = plays.clone();
                p.push(great);
                let after = estimate(&p, &o).skill;
                let up = after.overall - before.overall;
                assert!((0.0..=1.01).contains(&up), "{before:?} {after:?}");
            }
        }
        // The usual songs after it don't carry on up toward it.
        plays.push(by(20.0, 1.0, 2_000, "great", 13.6));
        for k in 0..5 {
            plays.push(usual(3_000, k));
            let s = estimate(&plays, &o).skill;
            assert!(s.overall < before.overall + 1.2, "{before:?} {s:?}");
        }
    }

    #[test]
    fn a_new_profile_still_learns_fast_but_not_all_from_one_song() {
        let o = opts(9_000);
        let first = estimate(&[by(14.0, 1.0, 1_000, "a", 14.0)], &o).skill;
        assert!((first.overall - 8.0).abs() < 0.01, "{first:?}");
        let many: Vec<SkillPlay> = (0..5)
            .map(|k| by(12.0, 0.95, 1_000 + k, &k.to_string(), 12.0))
            .collect();
        let s = estimate(&many, &o).skill;
        assert!(s.overall > 10.0, "{s:?}");
    }

    #[test]
    fn easy_charts_say_little_about_a_high_starting_level() {
        let plays: Vec<SkillPlay> = (0..5)
            .map(|k| by(9.0, 0.95, 1_000 + k, &k.to_string(), 3.0))
            .collect();
        let o = Options {
            start: 9.0,
            ..opts(2_000)
        };
        let s = estimate(&plays, &o).skill;
        assert!(s.overall > 7.5, "{s:?}");
    }

    #[test]
    fn only_easy_charts_dont_teach_a_high_level() {
        // A flat 80% on easy songs fits any level; it stays near them.
        let plays: Vec<SkillPlay> = (0..40)
            .map(|k| by(30.0, 0.8, 1_000 + k, &k.to_string(), 4.0 + (k % 3) as f32))
            .collect();
        let s = estimate(&plays, &opts(2_000)).skill;
        assert!(s.overall <= 6.2 + ABOVE_TRIED + 0.01, "{s:?}");
    }

    #[test]
    fn easy_charts_dont_lower_a_player_whose_scores_top_out() {
        // A level-9 player whose timing tops out at 88%.
        let mut plays: Vec<SkillPlay> = [9.0f32, 10.5, 8.0, 9.5, 7.0, 11.0]
            .iter()
            .enumerate()
            .map(|(i, &l)| {
                by(
                    9.0,
                    0.88,
                    1_000_000 + i as u64 * 86_400,
                    &format!("h{i}"),
                    l,
                )
            })
            .collect();
        let before = estimate(&plays, &opts(2_000_000)).skill;
        // Then a run of easy songs, each at that same top accuracy.
        plays.extend((0..8).map(|i| {
            let l = 4.0 + 0.3 * i as f32;
            by(9.0, 0.88, 1_600_000 + i * 300, &format!("e{i}"), l)
        }));
        let after = estimate(&plays, &opts(2_000_000)).skill;
        assert!((after.top - 0.88).abs() < 0.03, "{after:?}");
        assert!((after.overall - 9.0).abs() < 0.8, "{after:?}");
        assert!(after.overall > before.overall - 0.3, "{before:?} {after:?}");
        // The prediction for an easy song is their top less the usual slips.
        let easy = by(9.0, 0.88, 0, "e", 5.0);
        assert!((after.expected(5.0) - f64::from(easy.accuracy)).abs() < 0.03);
    }

    #[test]
    fn a_song_left_early_is_judged_by_what_was_played() {
        let s = Skill {
            top: 0.95,
            slack: 0.06,
            songs: 20,
            ..Skill::starting(9.0)
        };
        // Only the easy start of a 13: as good as ever.
        let mut p = by(9.0, 0.95, 0, "x", 13.0);
        let m = std::sync::Arc::make_mut(p.moments.as_mut().unwrap());
        m.moments = by(9.0, 0.95, 0, "y", 6.0).moments.unwrap().moments.clone();
        assert!(s.play_residual(&p).abs() < 0.3);
        p.moments = None;
        p.accuracy = 0.88;
        assert!(s.play_residual(&p) > 1.0);
    }

    #[test]
    fn one_song_at_the_top_says_little_and_a_hard_one_a_lot() {
        let s = Skill {
            top: 0.88,
            songs: 20,
            ..Skill::starting(8.0)
        };
        assert!(s.residual(4.0, 0.83) < 0.6);
        assert!(s.residual(8.0, s.expected(8.0)).abs() < 0.03);
        assert!(s.residual(11.0, 0.78) > 1.5);
        assert!(s.residual(5.0, 0.30) < -4.0);
    }

    #[test]
    fn history_leaves_out_discarded_plays() {
        let mut plays: Vec<SkillPlay> = (0..6)
            .map(|i| scored(1_000_000 + i * 600, &format!("c{i}"), 8.0, 0.88))
            .collect();
        plays[3].verdict = -1;
        let o = opts(1_100_000);
        let e = estimate(&plays, &o);
        assert_eq!(e.history.len(), 5);
        assert_eq!(e.history.last(), Some(&e.skill.overall));
    }

    #[test]
    fn labels_follow_the_decimal_bands() {
        let s = Skill::starting(9.2);
        assert_eq!(s.fit(5.0), Fit::Snooze);
        assert_eq!(s.fit(7.0), Fit::Comfy);
        assert_eq!(s.fit(9.0), Fit::Solid);
        assert_eq!(s.fit(10.0), Fit::Spicy);
        assert_eq!(s.fit(12.0), Fit::LongShot);
        assert_eq!(s.range(), (8, 9, 11));
    }

    #[test]
    fn overall_leans_technical_below_eight() {
        assert!((overall(3.0, 5.0) - 5.0).abs() < 1e-9);
        assert!((overall(12.0, 10.0) - 11.0).abs() < 1e-9);
    }
}
