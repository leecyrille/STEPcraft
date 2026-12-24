//! The adaptive player skill rating: Fitness, Technical and Overall on the
//! ITG 1-20 chart scale, learned from a profile's recent plays.
//!
//! Each eligible play is turned into a *performance*: the chart level at
//! which the player's accuracy would be expected (chart level plus
//! [`performance_offset`] of the accuracy, from the expected-accuracy curve
//! [`expected_accuracy`]). Fitness and Technical are recency-weighted means
//! of those performances, each play split between them by the chart's mix
//! (its Fitness and Technical ratings), pulled toward the profile's starting
//! level while it is new. Overall blends the two: below about level 8 it is
//! mostly Technical, from 8 up Fitness counts as much as Technical.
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

/// Expected accuracy (0-1) for a player of `skill` on a chart of `level`.
pub fn expected_accuracy(skill: f64, level: f64) -> f64 {
    let d = skill - level;
    1.0 / (1.0 + (-(d - CURVE_MID) / CURVE_WIDTH).exp())
}

/// How far above the chart's level a player who scored `acc` (0-1) plays:
/// the inverse of [`expected_accuracy`], clamped (near-perfect scores can't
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
            songs: 0,
        }
    }

    /// Still learning: the adaptive range stays the starting one.
    pub fn learning(&self) -> bool {
        self.songs < LEARNING_SONGS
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

/// Weighted means with recency `tau` and per-play weights.
struct Acc {
    w: f64,
    sum: f64,
}

impl Acc {
    fn add(&mut self, w: f64, v: f64) {
        self.w += w;
        self.sum += w * v;
    }
    fn mean(&self, fallback: f64) -> f64 {
        if self.w > 1e-9 {
            self.sum / self.w
        } else {
            fallback
        }
    }
}

/// The skill from `plays` (oldest first) with the given verdict per play
/// (plays not `Counted` / `Confirmed` are left out).
fn fit_skill(plays: &[SkillPlay], verdicts: &[Verdict], o: &Options) -> Skill {
    let counted: Vec<usize> = (0..plays.len())
        .filter(|&i| matches!(verdicts[i], Verdict::Counted | Verdict::Confirmed))
        .collect();
    let n = counted.len() as u32;
    let prior = PRIOR_WEIGHT * (1.0 - f64::from(n) / f64::from(NEW_SONGS)).max(0.0);
    let mut fit = Acc {
        w: prior,
        sum: prior * o.start,
    };
    let mut tech = Acc {
        w: prior,
        sum: prior * o.start,
    };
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
        let d = performance_offset(acc);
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
        fit.add(wf, f64::from(p.fitness) + d);
        tech.add(wt, f64::from(p.technical) + d);
    }
    let technical = tech.mean(o.start);
    let mut fitness = fit.mean(o.start);
    // Time away: Fitness drifts down after two weeks (up to 2 levels).
    if let Some(last) = counted.last().map(|&i| plays[i].at) {
        let away = o.now.saturating_sub(last) as f64 / 86_400.0;
        if away > AWAY_DAYS {
            fitness -= ((away - AWAY_DAYS) / AWAY_DAYS).min(AWAY_DROP_MAX);
        }
    }
    let keyboard_only = counted.iter().all(|&i| plays[i].keyboard) && n > 0;
    let overall = if keyboard_only {
        technical
    } else {
        overall(fitness, technical)
    };
    Skill {
        overall,
        fitness,
        technical,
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
        let level = f64::from(p.overall);
        let r = level + performance_offset(f64::from(p.accuracy)) - before.overall;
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
