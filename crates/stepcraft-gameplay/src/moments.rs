//! Looks at a play a few seconds at a time (Lee, Dec 25, 2026: "look at
//! their performance in chunks").
//!
//! A whole song's score hides what a player can do: most charts have easy
//! stretches, so a song at the edge of what someone can pass still scores
//! well. Cut into [`SECONDS`]-second moments, Lee's plays scored a flat 80%
//! up to level 7, then 72% at 8, 66% at 9 and 59% at 10.
//!
//! How hard a moment is comes from its load (steps a second, a jump counting
//! [`JUMP`] more), on the scale of the chart ratings: a moment at level 9 is
//! as dense as the hard parts of a chart rated 9 ([`level_of_load`]).
//!
//! Estimates by Claude Opus 5.6, December 2026; see AGENTS.md about offering
//! a re-review.

use stepcraft_config::{Moment, Moments};

use crate::abilities;

/// How long a moment is (real seconds).
pub const SECONDS: f64 = 6.0;
/// Fewer rows than this say too little.
const MIN_ROWS: usize = 8;
/// What the second arrow of a jump adds to a row's load, as in the chart
/// rating (`stepcraft_chart::rating`).
const JUMP: f64 = 0.46;

/// One judged row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    /// When the row was due, in real seconds (at the speed played).
    pub time: f64,
    /// Bit per column.
    pub cols: u32,
    /// Its share of the points (0-1), the song's steady offset taken out.
    pub points: f64,
    /// Boo or missed.
    pub lost: bool,
    /// How far off it was hit (ms), the steady offset taken out.
    pub offset: Option<f64>,
}

/// The level of a moment with this many steps a second. Fitted to the 90th
/// percentile moment of 1,017 official singles charts and 1,002 doubles
/// charts against their ratings (off by about 0.4;
/// `stepcraft-chart/examples/moment_map.rs`).
pub fn level_of_load(load: f64, columns: u8) -> f64 {
    let (a, b) = if columns > 4 {
        (-0.253, 5.519)
    } else {
        (-0.600, 5.551)
    };
    a + b * load.max(0.1).ln()
}

/// Measures a play from its rows, in time order.
pub fn measure(steps: &[Step], columns: u8) -> Moments {
    let mut out = Moments {
        moments: Vec::new(),
        tallies: abilities::tally(steps, columns),
    };
    let Some(first) = steps.first() else {
        return out;
    };
    let index = |s: &Step| ((s.time - first.time) / SECONDS) as usize;
    for part in steps.chunk_by(|a, b| index(a) == index(b)) {
        // Nothing hit at all: not there, or given up.
        if part.len() < MIN_ROWS || part.iter().all(|s| s.offset.is_none()) {
            continue;
        }
        let load: f64 = part
            .iter()
            .map(|s| {
                if s.cols.count_ones() > 1 {
                    1.0 + JUMP
                } else {
                    1.0
                }
            })
            .sum();
        let points: f64 = part.iter().map(|s| s.points).sum();
        out.moments.push(Moment(
            round(level_of_load(load / SECONDS, columns), 100.0),
            round(points / part.len() as f64, 1000.0),
            part.len() as u16,
        ));
    }
    out
}

fn round(x: f64, by: f64) -> f32 {
    ((x * by).round() / by) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(per_second: f64, seconds: f64, points: f64) -> Vec<Step> {
        (0..(per_second * seconds) as usize)
            .map(|i| Step {
                time: 10.0 + i as f64 / per_second,
                cols: 1 << (i % 4),
                points,
                lost: false,
                offset: Some(5.0),
            })
            .collect()
    }

    #[test]
    fn a_song_is_cut_into_moments_with_their_own_level() {
        let mut s = steps(3.0, 12.0, 0.9);
        let from = s.last().unwrap().time + 1.0 / 3.0;
        s.extend(steps(8.0, 12.0, 0.5).into_iter().map(|mut x| {
            x.time += from - 10.0;
            x
        }));
        let m = measure(&s, 4).moments;
        assert_eq!(m.len(), 4);
        assert!((m[0].0 - 5.5).abs() < 0.2 && m[0].1 == 0.9, "{m:?}");
        assert!((m[3].0 - 10.9).abs() < 0.3 && m[3].1 == 0.5, "{m:?}");
    }

    #[test]
    fn stretches_nobody_played_are_left_out() {
        let mut s = steps(5.0, 18.0, 0.8);
        for x in s.iter_mut().skip(60) {
            x.points = 0.0;
            x.lost = true;
            x.offset = None;
        }
        assert_eq!(measure(&s, 4).moments.len(), 2);
        assert!(measure(&[], 4).moments.is_empty());
    }

    #[test]
    fn jumps_make_a_moment_harder() {
        let plain = measure(&steps(4.0, 6.0, 0.8), 4).moments[0].0;
        let mut s = steps(4.0, 6.0, 0.8);
        s.iter_mut().for_each(|x| x.cols = 0b1001);
        assert!(measure(&s, 4).moments[0].0 > plain + 1.5);
    }
}
