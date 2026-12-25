//! The adaptive player skill rating: Fitness, Technical and Overall on the
//! ITG 1-20 chart scale, learned from a profile's recent plays.
//!
//! A player is described by their level and their *top accuracy*: what they
//! score on charts far below their level, limited by timing and not by the
//! chart. On a chart they are expected to score top accuracy x
//! [`expected_accuracy`]. Both are fitted to the profile's recent plays by
//! recency-weighted least squares, Fitness and Technical each against the
//! chart's own Fitness and Technical ratings, pulled toward the profile's
//! starting level while it is new. An easy chart played at the usual top
//! accuracy therefore says little, and doesn't lower the skill. Overall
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
//! - No single song counts for more than 1 level (3 for a profile's first song,
//!   1.5 after 5, 1 from 10 on), up or down, however far off it is.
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
//! - Claude Opus 5.6, Dec 25, 2026 (Lee's ask): songs played faster than
//!   normal count in full, not half, as the harder songs they are; slowed ones
//!   stay at half. Reasoned, not checked against play data.
//!
//! These numbers are estimates, not exact rules. A significantly newer or more
//! capable model, or anyone with a much larger set of play data, should offer
//! the maintainer a reassessment. Offer; don't silently change the numbers.
//! Add a line above with your model name and date when you review it again.

use stepcraft_config::SkillPlay;

/// Fitness recency: weights fall by e every this many songs (the review's
/// ~35-song window, never slower than ~40 for Fitness, ~30 for Technical).
const FITNESS_TAU: f64 = 40.0;
/// Technical recency (see [`FITNESS_TAU`]).
const TECHNICAL_TAU: f64 = 30.0;
/// The starting level's weight, in songs, while new; it fades over
/// [`NEW_SONGS`].
const PRIOR_WEIGHT: f64 = 1.0;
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

/// The most levels one song may count for (see [`one_song_limit`]): the first
/// one, and once a profile is no longer new.
const ONE_SONG_NEW: f64 = 3.0;
const ONE_SONG: f64 = 1.0;

/// Expected-accuracy curve: a logistic in skill minus chart level.
const CURVE_MID: f64 = -3.8;
const CURVE_WIDTH: f64 = 1.9;
/// How much one song's accuracy scatters around the curve (0-1).
const ACC_SD: f64 = 0.07;
/// Beyond this many of those a song pulls less and less.
const FAR_OFF: f64 = 1.5;
/// Everyone's top accuracy is taken as 100% until their scores on easier
/// charts say otherwise; this is how far below is still ordinary.
const TOP_SD: f64 = 0.08;
/// The lowest top accuracy: below this the charts were simply too hard.
const TOP_MIN: f64 = 0.75;
/// How far the starting level may be off (levels).
const START_SD: f64 = 2.0;
/// How far one song may stray from the player's level (levels).
const SONG_SD: f64 = 2.0;
/// The lowest skill level.
const LEVEL_MIN: f64 = 0.5;

/// Expected accuracy (0-1) for a player of `skill` on a chart of `level`.
pub fn expected_accuracy(skill: f64, level: f64) -> f64 {
    let d = skill - level;
    1.0 / (1.0 + (-(d - CURVE_MID) / CURVE_WIDTH).exp())
}

/// How far above the chart's level a player with a top accuracy of 100% who
/// scored `acc` (0-1) plays: the inverse of [`expected_accuracy`], clamped (near-perfect scores can't
/// say how much easier the chart was).
pub fn performance_offset(acc: f64) -> f64 {
    let a = acc.clamp(0.02, 0.985);
    (CURVE_MID + CURVE_WIDTH * (a / (1.0 - a)).ln()).clamp(-6.0, 4.0)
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
            songs: 0,
        }
    }

    /// Still learning: the adaptive range stays the starting one.
    pub fn learning(&self) -> bool {
        self.songs < LEARNING_SONGS
    }

    /// Expected accuracy (0-1) on a chart of `level` (Overall).
    pub fn expected(&self, level: f64) -> f64 {
        self.top * expected_accuracy(self.overall, level)
    }

    /// The level a single song was played at on one axis, for a player at
    /// `skill` there who scored `acc` on a chart of `level`. Near the
    /// player's top accuracy a score says little, so it stays close to
    /// `skill`; a score on a hard chart, or a poor one, moves it fully.
    pub fn song_level(&self, skill: f64, level: f64, acc: f64) -> f64 {
        let cost = |s: f64| {
            ((acc - self.top * expected_accuracy(s, level)) / ACC_SD).powi(2)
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

/// One play as evidence on an axis: the chart's level there, the accuracy
/// and the weight.
#[derive(Clone, Copy)]
struct Seen {
    level: f64,
    acc: f64,
    w: f64,
}

/// The level that explains `seen` best (weighted least squares on accuracy,
/// with a prior at `start` of weight `prior`), and the player's top
/// accuracy: fitted along with it, or `top` if given. Songs far off the rest
/// pull less (pseudo-Huber weights), so no single one moves a profile much.
fn fit_axis(seen: &[Seen], start: f64, prior: f64, top: Option<f64>) -> (f64, f64) {
    if seen.is_empty() {
        return (start, top.unwrap_or(1.0));
    }
    let v = ACC_SD * ACC_SD;
    let tv = TOP_SD * TOP_SD;
    // exp(level / width) of each play, so a trial level costs one `exp`.
    let odds: Vec<f64> = seen.iter().map(|p| (p.level / CURVE_WIDTH).exp()).collect();
    let at = |s: f64| ((CURVE_MID - s) / CURVE_WIDTH).exp();
    let cost = |s: f64, w: &[f64]| {
        let a = at(s);
        let expected = |o: f64| 1.0 / (1.0 + a * o);
        // For a given level the best top accuracy has a closed form.
        let t = top.unwrap_or_else(|| {
            let (mut num, mut den) = (1.0 / tv, 1.0 / tv);
            for ((p, w), o) in seen.iter().zip(w).zip(&odds) {
                let e = expected(*o);
                num += w * p.acc * e / v;
                den += w * e * e / v;
            }
            (num / den).clamp(TOP_MIN, 1.0)
        });
        let mut c = prior * ((s - start) / START_SD).powi(2) + (t - 1.0).powi(2) / tv;
        for ((p, w), o) in seen.iter().zip(w).zip(&odds) {
            c += w * (p.acc - t * expected(*o)).powi(2) / v;
        }
        (c, t)
    };
    // The scores can't say more than about 6 levels below the easiest chart
    // or 4 above the hardest (or the starting level, if that is higher).
    let lo = seen.iter().map(|p| p.level).fold(start, f64::min) - 6.0;
    let hi = seen.iter().map(|p| p.level + 4.0).fold(start, f64::max);
    let (lo, hi) = (lo.max(LEVEL_MIN), hi.max(LEVEL_MIN));
    let mut w: Vec<f64> = seen.iter().map(|p| p.w).collect();
    let (mut s, mut t) = (start, 1.0);
    for _ in 0..4 {
        let scan = |from: f64, to: f64, step: f64| {
            let n = ((to - from) / step).ceil().max(0.0) as usize;
            (0..=n)
                .map(|i| (from + i as f64 * step).min(to))
                .map(|s| (cost(s, &w).0, s))
                .fold((f64::MAX, from), |a, b| if b.0 < a.0 { b } else { a })
                .1
        };
        s = scan(lo, hi, 0.5);
        s = scan((s - 0.5).max(lo), (s + 0.5).min(hi), 0.1);
        s = scan((s - 0.1).max(lo), (s + 0.1).min(hi), 0.01);
        t = cost(s, &w).1;
        for ((p, w), o) in seen.iter().zip(&mut w).zip(&odds) {
            let r = (p.acc - t / (1.0 + at(s) * o)) / (ACC_SD * FAR_OFF);
            *w = p.w / (1.0 + r * r).sqrt();
        }
    }
    (s, t)
}

/// What the plays say on their own, before the limits on one song.
#[derive(Clone, Copy)]
struct Raw {
    fitness: f64,
    technical: f64,
    top: f64,
}

/// Fits the plays numbered `counted` (oldest first), with the starting level
/// at weight `prior`.
fn fit_plays(plays: &[SkillPlay], counted: &[usize], prior: f64, o: &Options) -> Raw {
    // Evidence on Fitness, Technical and the axis Overall comes from.
    let mut fit: Vec<Seen> = Vec::with_capacity(counted.len());
    let mut tech: Vec<Seen> = Vec::with_capacity(counted.len());
    let mut all: Vec<Seen> = Vec::with_capacity(counted.len());
    let keyboard_only = on_keyboard_only(plays, counted);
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
        let acc = f64::from(p.accuracy);
        let mut w = f64::from(p.weight).clamp(0.0, 1.0) * repeat;
        if acc >= 0.98 {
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
        let see = |level: f32, w: f64| Seen {
            level: f64::from(level),
            acc,
            w,
        };
        fit.push(see(p.fitness, wf));
        tech.push(see(p.technical, wt));
        let level = if keyboard_only {
            p.technical
        } else {
            p.overall
        };
        all.push(see(level, wt));
    }
    // The top accuracy comes from all the evidence at once; then each axis
    // is read against it.
    let (_, top) = fit_axis(&all, o.start, prior, None);
    let (technical, _) = fit_axis(&tech, o.start, prior, Some(top));
    // Keyboard plays say nothing about Fitness.
    fit.retain(|p| p.w > 0.0);
    let (fitness, _) = fit_axis(&fit, o.start, prior, Some(top));
    Raw {
        fitness,
        technical,
        top,
    }
}

fn on_keyboard_only(plays: &[SkillPlay], counted: &[usize]) -> bool {
    !counted.is_empty() && counted.iter().all(|&i| plays[i].keyboard)
}

/// The most levels one song may count for, after `before` songs: 3 for the
/// first, 1.5 after 5, 1 from 10 on.
fn one_song_limit(before: usize) -> f64 {
    (ONE_SONG_NEW / (1.0 + before as f64 / 5.0)).max(ONE_SONG)
}

/// The skill as the songs come in, one at a time.
struct Learner<'a> {
    plays: &'a [SkillPlay],
    o: &'a Options,
    /// The plays that counted so far.
    counted: Vec<usize>,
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
            skill: Skill::starting(o.start),
            history: Vec::new(),
        }
    }

    /// Counts play `i`. No single song may hold the skill further than
    /// [`one_song_limit`] from where the others put it, and no song moves it
    /// further than that at once. Level and top accuracy look alike to a
    /// player who has only played what suits them ("88% on level 8" fits a
    /// level 8.5 whose best is 97% and a level 14 whose best is 88%), so
    /// without the limits one great score on a much harder chart flips the
    /// reading: 9.0 to 17.4 in a demo recording.
    fn count(&mut self, i: usize) {
        let limit = one_song_limit(self.counted.len());
        self.counted.push(i);
        let n = self.counted.len();
        let prior = PRIOR_WEIGHT * (1.0 - n as f64 / f64::from(NEW_SONGS)).max(0.0);
        let raw = fit_plays(self.plays, &self.counted, prior, self.o);
        // The skill without the songs that speak for the highest and the
        // lowest level: the ones that can hold it up or down alone.
        let says = |&i: &usize| {
            let p = &self.plays[i];
            f64::from(p.overall) + performance_offset(f64::from(p.accuracy))
        };
        let by = |a: &&usize, b: &&usize| says(a).total_cmp(&says(b));
        let without = |song: Option<usize>| {
            let others: Vec<usize> = self
                .counted
                .iter()
                .copied()
                .filter(|i| Some(*i) != song)
                .collect();
            fit_plays(self.plays, &others, prior, self.o)
        };
        let no_best = without(self.counted.iter().max_by(by).copied());
        let no_worst = without(self.counted.iter().min_by(by).copied());
        let hold = |x: f64, no_best: f64, no_worst: f64| {
            if x > no_best + limit {
                no_best + limit
            } else if x < no_worst - limit {
                no_worst - limit
            } else {
                x
            }
        };
        let fitness = hold(raw.fitness, no_best.fitness, no_worst.fitness);
        let technical = hold(raw.technical, no_best.technical, no_worst.technical);
        // The top accuracy goes with the level it was read with.
        let top = if fitness < raw.fitness || technical < raw.technical {
            no_best.top
        } else if fitness > raw.fitness || technical > raw.technical {
            no_worst.top
        } else {
            raw.top
        };
        let step = |now: f64, to: f64| to.clamp(now - limit, now + limit);
        let fitness = step(self.skill.fitness, fitness);
        let technical = step(self.skill.technical, technical);
        self.skill = Skill {
            overall: if on_keyboard_only(self.plays, &self.counted) {
                technical
            } else {
                overall(fitness, technical)
            },
            fitness,
            technical,
            top,
            songs: n as u32,
        };
        self.history.push(self.skill.overall);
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
        let r = before.residual(f64::from(p.overall), f64::from(p.accuracy));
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

/// Overall after each of the last `n` plays that count, oldest first.
pub fn overall_history(plays: &[SkillPlay], o: &Options, n: usize) -> Vec<f64> {
    let mut h = estimate(plays, o).history;
    h.split_off(h.len().saturating_sub(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(at: u64, chart: &str, level: f32, acc: f32) -> SkillPlay {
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
        for acc in [0.3, 0.6, 0.88, 0.95] {
            let d = performance_offset(acc);
            assert!((expected_accuracy(10.0 + d, 10.0) - acc).abs() < 1e-6);
        }
    }

    #[test]
    fn new_profile_sits_at_its_start_and_learns_fast() {
        let e = estimate(&[], &opts(0));
        assert_eq!(e.skill.overall, 5.0);
        assert!(e.skill.learning());
        // Ten songs at 9 with 88% (a level-9 player): close to 9.
        let plays: Vec<SkillPlay> = (0..10)
            .map(|i| play(1_000_000 + i * 86_400, &format!("c{i}"), 9.0, 0.88))
            .collect();
        let e = estimate(&plays, &opts(2_000_000));
        assert!((e.skill.overall - 9.0).abs() < 0.3, "{:?}", e.skill);
        assert!(!e.skill.learning());
    }

    #[test]
    fn fitness_counts_about_three_songs_a_day() {
        // A song a day at 8 for 20 days, then a 12-song day way higher.
        let mut plays: Vec<SkillPlay> = (0..20)
            .map(|i| play(1_000_000 + i * 86_400, &format!("a{i}"), 8.0, 0.88))
            .collect();
        let day = 1_000_000 + 21 * 86_400;
        plays.extend((0..12).map(|i| play(day + i * 60, &format!("b{i}"), 12.0, 0.88)));
        let e = estimate(&plays, &opts(day + 3600));
        assert!(e.skill.technical > e.skill.fitness + 0.3, "{:?}", e.skill);
    }

    #[test]
    fn fitness_drifts_down_after_two_weeks_away() {
        let plays: Vec<SkillPlay> = (0..20)
            .map(|i| play(1_000_000 + i * 86_400, &format!("c{i}"), 9.0, 0.88))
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
                play(
                    1_000_000 + i * 3600,
                    &format!("c{i}"),
                    9.0,
                    0.86 + 0.004 * (i % 5) as f32,
                )
            })
            .collect();
        // Someone much better plays a 14 at 90%.
        plays.push(play(1_200_000, "x", 14.0, 0.9));
        let e = estimate(&plays, &opts(1_300_000));
        assert_eq!(e.verdicts.last(), Some(&Verdict::Held));
        assert!(e.skill.overall < 9.6, "{:?}", e.skill);
        // Then they keep playing like that: it was real progress.
        for i in 0..4 {
            plays.push(play(1_210_000 + i * 600, &format!("y{i}"), 14.0, 0.9));
        }
        let e = estimate(&plays, &opts(1_300_000));
        assert_eq!(e.verdicts[30], Verdict::Confirmed);
    }

    #[test]
    fn keyboard_plays_teach_technical_only() {
        let plays: Vec<SkillPlay> = (0..10)
            .map(|i| SkillPlay {
                keyboard: true,
                ..play(1_000_000 + i * 86_400, &format!("c{i}"), 10.0, 0.88)
            })
            .collect();
        let s = estimate(&plays, &opts(2_000_000)).skill;
        assert!((s.technical - 10.0).abs() < 0.3);
        assert_eq!(s.fitness, 5.0);
        assert_eq!(s.overall, s.technical);
    }

    /// 14 songs that suit a level 9 player.
    fn steady_player() -> Vec<SkillPlay> {
        (0..14)
            .map(|k| {
                let step = (k % 5) as f32;
                play(
                    1_000 + k,
                    &k.to_string(),
                    7.5 + 0.5 * step,
                    0.89 - 0.02 * step,
                )
            })
            .collect()
    }

    #[test]
    fn one_great_score_counts_for_a_level_at_most() {
        let o = Options {
            start: 9.0,
            ..opts(9_000)
        };
        let mut plays = steady_player();
        let before = estimate(&plays, &o).skill;
        // The demo recording's song (it went to 17.4), and wilder ones.
        for (level, acc) in [(13.56, 0.944), (14.0, 0.98), (18.0, 0.98)] {
            let mut p = plays.clone();
            p.push(play(2_000, "great", level, acc));
            let after = estimate(&p, &o).skill;
            let up = after.overall - before.overall;
            assert!((0.3..=1.01).contains(&up), "{before:?} {after:?}");
        }
        // The usual songs after it don't carry on up toward it.
        plays.push(play(2_000, "great", 13.56, 0.944));
        for mut p in steady_player().into_iter().take(5) {
            p.at += 2_000;
            p.chart.push('b');
            plays.push(p);
            let s = estimate(&plays, &o).skill;
            assert!(s.overall < before.overall + 1.2, "{before:?} {s:?}");
        }
    }

    #[test]
    fn a_new_profile_still_learns_fast_but_not_all_from_one_song() {
        let o = opts(9_000);
        let first = estimate(&[play(1_000, "a", 14.0, 0.98)], &o).skill;
        assert!((first.overall - 8.0).abs() < 0.01, "{first:?}");
        let many: Vec<SkillPlay> = (0..5)
            .map(|k| play(1_000 + k, &k.to_string(), 12.0, 0.88))
            .collect();
        let s = estimate(&many, &o).skill;
        assert!(s.overall > 10.5, "{s:?}");
    }

    #[test]
    fn easy_charts_say_little_about_a_high_starting_level() {
        let plays: Vec<SkillPlay> = (0..5)
            .map(|k| play(1_000 + k, &k.to_string(), 3.0, 0.92))
            .collect();
        let o = Options {
            start: 9.0,
            ..opts(2_000)
        };
        let s = estimate(&plays, &o).skill;
        assert!(s.overall > 7.5, "{s:?}");
    }

    #[test]
    fn easy_charts_dont_lower_a_player_whose_scores_top_out() {
        // A level-9 player whose timing tops out at 88%.
        let acc = |level: f32| (0.88 * expected_accuracy(9.0, f64::from(level))) as f32;
        let mut plays: Vec<SkillPlay> = [9.0f32, 10.5, 8.0, 9.5, 7.0, 11.0]
            .iter()
            .enumerate()
            .map(|(i, &l)| play(1_000_000 + i as u64 * 86_400, &format!("h{i}"), l, acc(l)))
            .collect();
        let before = estimate(&plays, &opts(2_000_000)).skill;
        // Then a run of easy songs, each at that same top accuracy.
        plays.extend((0..8).map(|i| {
            let l = 4.0 + 0.3 * i as f32;
            play(1_600_000 + i * 300, &format!("e{i}"), l, acc(l))
        }));
        let after = estimate(&plays, &opts(2_000_000)).skill;
        assert!((after.top - 0.88).abs() < 0.03, "{after:?}");
        assert!((after.overall - 9.0).abs() < 0.8, "{after:?}");
        assert!(after.overall > before.overall - 0.3, "{before:?} {after:?}");
        // The prediction for an easy song is their top, not 97%.
        assert!((after.expected(5.0) - f64::from(acc(5.0))).abs() < 0.03);
    }

    #[test]
    fn one_song_at_the_top_says_little_and_a_hard_one_a_lot() {
        let s = Skill {
            top: 0.88,
            songs: 20,
            ..Skill::starting(8.0)
        };
        assert!(s.residual(4.0, 0.89) < 0.6);
        assert!(s.residual(8.0, s.expected(8.0)).abs() < 0.03);
        assert!(s.residual(11.0, 0.78) > 2.0);
        assert!(s.residual(5.0, 0.30) < -4.0);
    }

    #[test]
    fn history_leaves_out_discarded_plays() {
        let mut plays: Vec<SkillPlay> = (0..6)
            .map(|i| play(1_000_000 + i * 600, &format!("c{i}"), 8.0, 0.88))
            .collect();
        plays[3].verdict = -1;
        let o = opts(1_100_000);
        let h = overall_history(&plays, &o, 15);
        assert_eq!(h.len(), 5);
        assert_eq!(h.last(), Some(&estimate(&plays, &o).skill.overall));
        assert_eq!(overall_history(&plays, &o, 2).len(), 2);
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
