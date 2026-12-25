//! What a player can do, pattern by pattern (Lee, Dec 25, 2026: "profile a
//! player in lots of metrics, like stream speed limits at different
//! complexities, doubles, triples and repeat consistency and speed they can
//! handle").
//!
//! Every row of a play is put under the one ability it asks for, at the
//! speed it came (one over the gap before it). An ability's *limit* is the
//! speed at which [`LOST`] of its steps are lost (Boo or missed): about where
//! the life bar stops filling. It comes from a logistic curve over the speeds
//! seen, with its uncertainty from leaving each play out in turn.
//!
//! These are shown to the player. They don't decide the skill or the fit
//! labels: on the first 36 plays they made predictions only slightly better
//! than speed alone.
//!
//! Estimates by Claude Opus 5.6, December 2026, from one keyboard player;
//! see AGENTS.md about offering a re-review.

use stepcraft_config::{Moments, Tally};

use crate::moments::Step;

/// The share of steps lost at an ability's limit.
pub const LOST: f64 = 0.06;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ability {
    /// 8 or more single steps in a row at an even speed.
    Streams,
    /// Steps in a stream where alternating feet cross over.
    Crossovers,
    /// 4 to 7 quick steps in a row.
    Bursts,
    /// Three quick steps.
    Triples,
    /// Two quick steps.
    Doubles,
    /// The same arrow again.
    Repeats,
    /// Two arrows at once.
    Jumps,
}

impl Ability {
    /// The saved tallies number them in this order.
    pub const ALL: [Ability; 7] = [
        Ability::Streams,
        Ability::Crossovers,
        Ability::Bursts,
        Ability::Triples,
        Ability::Doubles,
        Ability::Repeats,
        Ability::Jumps,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Ability::Streams => "Streams",
            Ability::Crossovers => "Crossovers",
            Ability::Bursts => "Bursts",
            Ability::Triples => "Triples",
            Ability::Doubles => "Doubles",
            Ability::Repeats => "Repeats",
            Ability::Jumps => "Jumps",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Ability::Streams => "8+ steps in a row",
            Ability::Crossovers => "feet cross in a stream",
            Ability::Bursts => "4 to 7 quick steps",
            Ability::Triples => "3 quick steps",
            Ability::Doubles => "2 quick steps",
            Ability::Repeats => "same arrow again",
            Ability::Jumps => "two arrows at once",
        }
    }
}

/// Speeds are kept in steps of an eighth of a doubling (9%).
fn bin_of(speed: f64) -> i8 {
    (speed.clamp(0.25, 40.0).log2() * 8.0).round() as i8
}

/// The speed (steps a second) of a [`Tally`]'s speed step.
pub fn speed_of(bin: i8) -> f64 {
    (f64::from(bin) / 8.0).exp2()
}

/// Gaps longer than this aren't quick.
const QUICK: f64 = 0.3;
/// How even the gaps of a run are.
const EVEN: f64 = 0.2;
/// How much longer the gaps around a short run are than those in it.
const APART: f64 = 1.4;
/// The shortest stream.
const STREAM: usize = 8;

/// Per row: the length of its run of quick even steps (1: none) and whether
/// it starts the run.
fn runs(gaps: &[f64]) -> Vec<(usize, bool)> {
    let n = gaps.len();
    let mut out = vec![(1, true); n];
    let mut i = 0;
    while i + 1 < n {
        // The run from row `i` whose gaps are like the next one.
        let gap = gaps[i + 1];
        if gap >= QUICK {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j + 1 < n && (gaps[j + 1] - gap).abs() < EVEN * gap {
            j += 1;
        }
        let len = j - i + 1;
        let apart = gaps[i] > APART * gap && gaps.get(j + 1).is_none_or(|g| *g > APART * gap);
        if len >= STREAM || apart {
            for (k, r) in out[i..=j].iter_mut().enumerate() {
                *r = (len, k == 0);
            }
        }
        i = if j > i + 1 { j } else { i + 1 };
    }
    out
}

/// Whether singles `a`, `b`, `c` cross alternating feet: left, middle, right
/// or the other way around, on a 4-panel pad.
fn crosses(a: u32, b: u32, c: u32) -> bool {
    matches!((a, c), (0b0001, 0b1000) | (0b1000, 0b0001)) && matches!(b, 0b0010 | 0b0100)
}

/// Counts a play's rows (in time order) by ability and speed.
pub fn tally(steps: &[Step], columns: u8) -> Vec<Tally> {
    let gaps: Vec<f64> = std::iter::once(f64::INFINITY)
        .chain(steps.windows(2).map(|w| (w[1].time - w[0].time).max(0.02)))
        .collect();
    let runs = runs(&gaps);
    let single = |i: usize| steps[i].cols.count_ones() == 1;
    let mut out = std::collections::BTreeMap::<(u8, i8), Tally>::new();
    for i in 1..steps.len() {
        let s = &steps[i];
        let (len, starts) = runs[i];
        let ability = if !single(i) {
            Ability::Jumps
        } else if single(i - 1) && s.cols == steps[i - 1].cols {
            Ability::Repeats
        } else if len >= STREAM {
            // One of the last few steps crossed.
            let crossed = columns == 4
                && (i.saturating_sub(3).max(2)..=i)
                    .any(|k| crosses(steps[k - 2].cols, steps[k - 1].cols, steps[k].cols));
            if crossed {
                Ability::Crossovers
            } else {
                Ability::Streams
            }
        } else if starts {
            continue;
        } else {
            match len {
                2 => Ability::Doubles,
                3 => Ability::Triples,
                _ => Ability::Bursts,
            }
        };
        // Coming out of a break says nothing about speed.
        if gaps[i] > 2.0 {
            continue;
        }
        let key = (ability as u8, bin_of(1.0 / gaps[i]));
        let t = out.entry(key).or_insert(Tally(key.0, key.1, 0, 0, 0, 0.0));
        t.2 += 1;
        t.3 += u16::from(s.lost);
        if let Some(o) = s.offset {
            t.4 += 1;
            t.5 += (o * o) as f32;
        }
    }
    out.into_values().collect()
}

/// How sure an ability's limit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    /// Enough steps near the limit.
    Well,
    /// A first idea.
    Roughly,
    /// Not enough to say.
    NotYet,
}

/// What a profile's plays say about one ability.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub ability: Ability,
    pub known: Known,
    /// Steps a second at which [`LOST`] of the steps are lost.
    pub limit: f64,
    /// Where the limit probably is (4 times in 5).
    pub range: (f64, f64),
    /// Hardly anything lost at the fastest speed tried: the limit is higher
    /// than `limit`, which is that speed.
    pub untested: bool,
    /// How far off the hits land (ms, standard deviation), `None` without
    /// enough.
    pub spread_ms: Option<f64>,
    /// Rows seen, and plays with some.
    pub rows: u32,
    pub plays: u32,
}

/// Rows needed before anything is said.
const MIN_ROWS: f64 = 60.0;
const MIN_PLAYS: usize = 4;
/// Rows at a speed (or faster) before it counts as tried.
const TRIED: f64 = 15.0;

/// Counts of one ability by speed step: rows and lost.
type Speeds = std::collections::BTreeMap<i8, (f64, f64)>;

/// log2 of the speed where [`LOST`] of the steps are lost.
fn limit(s: &Speeds) -> f64 {
    // Lost share = logistic(a + b x log2(speed / 6)), held loosely to 5%
    // at 6 steps a second and twice the odds per half doubling.
    let (a0, b0) = (-3.0, 1.4);
    let (pa, pb) = (0.05, 4.0);
    let (mut a, mut b) = (a0, b0);
    for _ in 0..25 {
        let (mut ga, mut gb) = (-pa * (a - a0), -pb * (b - b0));
        let (mut haa, mut hab, mut hbb) = (pa, 0.0, pb);
        for (bin, (n, lost)) in s {
            let x = f64::from(*bin) / 8.0 - 6f64.log2();
            let p = 1.0 / (1.0 + (-(a + b * x).clamp(-30.0, 30.0)).exp());
            let w = n * p * (1.0 - p) + 1e-9;
            let r = lost - n * p;
            ga += r;
            gb += r * x;
            haa += w;
            hab += w * x;
            hbb += w * x * x;
        }
        let det = haa * hbb - hab * hab;
        a += ((hbb * ga - hab * gb) / det).clamp(-2.0, 2.0);
        b += ((haa * gb - hab * ga) / det).clamp(-1.0, 1.0);
        b = b.max(0.3);
    }
    let x = ((LOST / (1.0 - LOST)).ln() - a) / b;
    x.clamp(-3.0, 2.5) + 6f64.log2()
}

/// Reads every ability from a profile's plays (those on one input).
pub fn read<'a>(plays: impl IntoIterator<Item = &'a Moments>) -> Vec<Reading> {
    let plays: Vec<&Moments> = plays.into_iter().collect();
    Ability::ALL
        .into_iter()
        .map(|ability| {
            let mut all = Speeds::new();
            let mut per_play: Vec<Speeds> = Vec::new();
            let (mut timed, mut squares) = (0.0, 0.0);
            for p in &plays {
                let mut of = Speeds::new();
                for t in p.tallies.iter().filter(|t| t.0 == ability as u8) {
                    let (n, lost) = (f64::from(t.2), f64::from(t.3));
                    for m in [&mut all, &mut of] {
                        let e = m.entry(t.1).or_insert((0.0, 0.0));
                        e.0 += n;
                        e.1 += lost;
                    }
                    timed += f64::from(t.4);
                    squares += f64::from(t.5);
                }
                if !of.is_empty() {
                    per_play.push(of);
                }
            }
            let rows: f64 = all.values().map(|v| v.0).sum();
            // The fastest speed really tried.
            let mut faster = 0.0;
            let tried = all.iter().rev().find_map(|(bin, v)| {
                faster += v.0;
                (faster >= TRIED).then(|| f64::from(*bin) / 8.0)
            });
            let mut out = Reading {
                ability,
                known: Known::NotYet,
                limit: 0.0,
                range: (0.0, 0.0),
                untested: false,
                spread_ms: (timed >= MIN_ROWS).then(|| (squares / timed).sqrt()),
                rows: rows as u32,
                plays: per_play.len() as u32,
            };
            let Some(tried) = tried.filter(|_| rows >= MIN_ROWS && per_play.len() >= MIN_PLAYS)
            else {
                return out;
            };
            let at = limit(&all);
            // Jackknife over the plays.
            let n = per_play.len() as f64;
            let without: Vec<f64> = per_play
                .iter()
                .map(|of| {
                    let mut rest = all.clone();
                    for (bin, v) in of {
                        if let Some(e) = rest.get_mut(bin) {
                            e.0 -= v.0;
                            e.1 -= v.1;
                        }
                    }
                    limit(&rest)
                })
                .collect();
            let mean = without.iter().sum::<f64>() / n;
            let var = without.iter().map(|x| (x - mean).powi(2)).sum::<f64>() * (n - 1.0) / n;
            // Never surer than the speed steps allow.
            let sd = var.sqrt().max(0.04);
            out.range = ((at - 1.28 * sd).exp2(), (at + 1.28 * sd).exp2());
            if at > tried + 0.125 {
                out.untested = true;
                out.limit = tried.exp2();
                out.known = Known::Roughly;
            } else {
                out.limit = at.exp2();
                let wide = 2.56 * sd;
                out.known = match wide {
                    w if w <= 0.45 => Known::Well,
                    w if w <= 1.1 => Known::Roughly,
                    _ => Known::NotYet,
                };
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows at the given gaps, columns in turn.
    fn rows(gaps: &[f64], cols: &[u32]) -> Vec<Step> {
        let mut t = 0.0;
        (0..=gaps.len())
            .map(|i| {
                if i > 0 {
                    t += gaps[i - 1];
                }
                Step {
                    time: t,
                    cols: cols[i % cols.len()],
                    points: 1.0,
                    lost: false,
                    offset: Some(10.0),
                }
            })
            .collect()
    }

    fn count(t: &[Tally], a: Ability) -> u16 {
        t.iter().filter(|t| t.0 == a as u8).map(|t| t.2).sum()
    }

    #[test]
    fn rows_go_under_the_ability_they_ask_for() {
        // Left, down, up, down: no crossover.
        let plain = [0b0001, 0b0010, 0b0100, 0b0010];
        let t = tally(&rows(&[0.125; 15], &plain), 4);
        assert_eq!(count(&t, Ability::Streams), 15);
        assert!((speed_of(t[0].1) - 8.0).abs() < 0.4);
        // Left, down, right, down...: feet cross.
        let t = tally(&rows(&[0.125; 15], &[0b0001, 0b0010, 0b1000, 0b0010]), 4);
        assert!(count(&t, Ability::Crossovers) >= 13, "{t:?}");
        // Two, three and five quick steps with breaks between them.
        let gaps = [0.5, 0.1, 0.5, 0.1, 0.1, 0.5, 0.1, 0.1, 0.1, 0.1, 0.5];
        let t = tally(&rows(&gaps, &plain), 4);
        assert_eq!(count(&t, Ability::Doubles), 1, "{t:?}");
        assert_eq!(count(&t, Ability::Triples), 2, "{t:?}");
        assert_eq!(count(&t, Ability::Bursts), 4, "{t:?}");
        // The same arrow, and jumps.
        let t = tally(&rows(&[0.25; 6], &[0b0100]), 4);
        assert_eq!(count(&t, Ability::Repeats), 6);
        let t = tally(&rows(&[0.5; 6], &[0b1001]), 4);
        assert_eq!(count(&t, Ability::Jumps), 6);
    }

    /// Plays of streams at 4 to `top` a second by someone who loses 6% at
    /// `limit`.
    fn player(limit: f64, top: f64, plays: usize) -> Vec<Moments> {
        (0..plays)
            .map(|k| Moments {
                moments: Vec::new(),
                tallies: (16..=(top.log2() * 8.0) as i8)
                    .map(|bin| {
                        let x = (speed_of(bin) / limit).log2();
                        let odds = LOST / (1.0 - LOST) * (2.5 * x).exp();
                        let p = odds / (1.0 + odds);
                        // Plays differ a little.
                        let lost = 100.0 * p * (0.8 + 0.1 * (k % 5) as f64);
                        Tally(0, bin, 100, lost.round() as u16, 90, 90.0 * 900.0)
                    })
                    .collect(),
            })
            .collect()
    }

    #[test]
    fn the_limit_is_where_steps_start_to_go() {
        let r = read(&player(7.5, 11.0, 12))[0];
        assert_eq!(r.known, Known::Well);
        assert!((r.limit - 7.5).abs() < 0.6, "{r:?}");
        assert!(r.range.0 < r.limit && r.limit < r.range.1);
        assert!((r.spread_ms.unwrap() - 30.0).abs() < 0.1);
        assert_eq!(r.plays, 12);
    }

    #[test]
    fn it_says_when_it_doesnt_know() {
        // Never tried fast enough to find the limit.
        let r = read(&player(20.0, 8.0, 12))[0];
        assert!(r.untested && (r.limit - 8.0).abs() < 0.8, "{r:?}");
        // Hardly any plays, and none of the other abilities.
        let few = read(&player(7.5, 11.0, 2));
        assert_eq!(few[0].known, Known::NotYet);
        assert_eq!(few[6].known, Known::NotYet);
        assert_eq!(few[6].rows, 0);
    }
}
