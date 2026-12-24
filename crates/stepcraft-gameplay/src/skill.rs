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

/// The skill from `plays` (oldest first) with the given verdict per play
/// (plays not `Counted` / `Confirmed` are left out).
fn fit_skill(plays: &[SkillPlay], verdicts: &[Verdict], o: &Options) -> Skill {
    let counted: Vec<usize> = (0..plays.len())
        .filter(|&i| matches!(verdicts[i], Verdict::Counted | Verdict::Confirmed))
        .collect();
    let n = counted.len() as u32;
    let prior = PRIOR_WEIGHT * (1.0 - f64::from(n) / f64::from(NEW_SONGS)).max(0.0);
    // Evidence on Fitness, Technical and the axis Overall comes from.
    let mut fit: Vec<Seen> = Vec::with_capacity(counted.len());
    let mut tech: Vec<Seen> = Vec::with_capacity(counted.len());
    let mut all: Vec<Seen> = Vec::with_capacity(counted.len());
    let keyboard_only = counted.iter().all(|&i| plays[i].keyboard) && n > 0;
    // Fitness evidence per local day, capped at about 3 songs: a big day's
    // songs all count proportionally less.
    let mut per_day: std::collections::HashMap<i64, f64> = Default::default();
    for &i in &counted {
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
    let (mut fitness, _) = fit_axis(&fit, o.start, prior, Some(top));
    // Time away: Fitness drifts down after two weeks (up to 2 levels).
    if let Some(last) = counted.last().map(|&i| plays[i].at) {
        let away = o.now.saturating_sub(last) as f64 / 86_400.0;
        if away > AWAY_DAYS {
            fitness -= ((away - AWAY_DAYS) / AWAY_DAYS).min(AWAY_DROP_MAX);
        }
    }
    let overall = if keyboard_only {
        technical
    } else {
        overall(fitness, technical)
    };
    Skill {
        overall,
        fitness,
        technical,
        top,
        songs: n,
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
    for i in 0..plays.len() {
        if verdicts[i] == Verdict::Discarded {
            continue;
        }
        let before = fit_skill(&plays[..i], &verdicts[..i], o);
        let counted_before = before.songs as usize;
        let p = &plays[i];
        let r = before.residual(f64::from(p.overall), f64::from(p.accuracy));
        residuals[i] = Some(r);
        if counted_before < OUTLIER_AFTER || verdicts[i] != Verdict::Counted {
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
        }
    }
    // A held play is confirmed when 3 of the next 5 land on its side.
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
        }
    }
    let skill = fit_skill(plays, &verdicts, o);
    Estimate { skill, verdicts }
}

/// Overall after each of the last `n` plays that count, oldest first.
pub fn overall_history(plays: &[SkillPlay], o: &Options, n: usize) -> Vec<f64> {
    let verdicts = estimate(plays, o).verdicts;
    let mut ends: Vec<usize> = (0..plays.len())
        .rev()
        .filter(|&i| matches!(verdicts[i], Verdict::Counted | Verdict::Confirmed))
        .take(n)
        .collect();
    ends.reverse();
    ends.iter()
        .map(|&i| fit_skill(&plays[..=i], &verdicts[..=i], o).overall)
        .collect()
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
