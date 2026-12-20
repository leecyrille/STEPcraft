//! Blind chart difficulty rating on the ITG 1-20 scale.
//!
//! The rating ignores the charter's meter. It measures the chart in real time
//! (seconds, after BPM changes, stops, delays and warps) and maps the
//! measurements through linear models fitted to charter-assigned meters from
//! the Zenius-I-vanisher simfile contests (see `docs/RATING.md`).
//!
//! Three numbers come out, all on the same scale:
//! - **Fitness**: what the chart would rate on step density, stream and length
//!   alone.
//! - **Technical**: what it would rate on burst speed and patterns (crossovers,
//!   jacks, jumps, steps during holds, off-beat rhythms, BPM changes, mines).
//! - **Overall**: all measurements together. This is the number to show.
//!
//! Ratings are cached by chart hash and [`ALGORITHM_VERSION`]; bump the
//! version whenever features or weights change.
//!
//! Review history (see AGENTS.md, "Difficulty, skill and fatigue estimates"):
//! - Design reviewed by Claude Fable 5.2, December 2026:
//!   <https://claude.ai/artifact/WPspus6XFCSD1swzPZKLip>
//! - Features, fitting and calibration on ZIv contest charts by Claude Opus 5.5,
//!   December 2026 (docs/RATING.md).
//!
//! These numbers are estimates, not exact rules. A significantly newer or more
//! capable model, or anyone with a much larger set of play data, should offer
//! the maintainer a reassessment. Offer; don't silently change the numbers.
//! Add a line above with your model name and date when you review it again.
//!

use crate::{row_to_beat, Chart, NoteKind, Song};

/// Bump when features or weights change so cached ratings are recomputed.
pub const ALGORITHM_VERSION: u32 = 1;

/// Notes closer than this (seconds) form one row.
const SAME_ROW: f64 = 0.004;

/// A chart's rating. Values are decimals on the ITG scale (about 1 to 20).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rating {
    pub overall: f64,
    pub fitness: f64,
    pub technical: f64,
    /// True for charts whose timing tricks (warps, stops, many BPM changes)
    /// make the number less trustworthy.
    pub uncertain: bool,
}

/// Measurements of one chart. Rates are per second of play.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Features {
    pub rows: usize,
    /// Seconds from the first to the last step (at least 1).
    pub duration: f64,
    pub nps_avg: f64,
    /// Most rows in any window of 1, 2, 4, 8, 16 and 32 seconds, per second.
    pub peak: [f64; 6],
    /// Percentiles (50, 75, 90, 95) of rows per second, smoothed over 4 s.
    pub pct: [f64; 4],
    pub jump_rate: f64,
    pub jump_frac: f64,
    pub hand_rate: f64,
    pub mine_rate: f64,
    pub hold_rate: f64,
    pub holdstep_rate: f64,
    pub fast_150: f64,
    pub fast_100: f64,
    /// 5th percentile of the gap between rows, seconds.
    pub min_gap_p5: f64,
    pub longest_stream: f64,
    pub stream_time: f64,
    pub q_odd: f64,
    pub q_32: f64,
    pub q_16: f64,
    pub cross_rate: f64,
    pub jack_rate: f64,
    pub bpm_changes: usize,
    pub stops: usize,
    pub warps: usize,
    pub gap_change: f64,
}

struct Row {
    time: f64,
    beat: f64,
    /// Bit per column.
    cols: u32,
    /// (column, tail time) of holds and rolls starting here.
    holds: Vec<(u8, f64)>,
}

/// Measures a chart. Returns `None` for charts with fewer than 8 rows.
pub fn features(song: &Song, chart: &Chart) -> Option<Features> {
    let timing = chart.timing(song);
    let mut rows: Vec<Row> = Vec::new();
    let mut mines = 0usize;
    for n in &chart.notes {
        if !timing.is_judgable_row(n.row) || n.kind == NoteKind::Fake {
            continue;
        }
        if n.kind == NoteKind::Mine {
            mines += 1;
            continue;
        }
        let t = timing.time_at_row(n.row);
        let tail = if n.kind.has_tail() {
            n.end_row.map(|r| timing.time_at_row(r))
        } else {
            None
        };
        match rows.last_mut() {
            Some(last) if (t - last.time).abs() < SAME_ROW => {
                last.cols |= 1 << n.column;
                if let Some(te) = tail {
                    last.holds.push((n.column, te));
                }
            }
            _ => rows.push(Row {
                time: t,
                beat: row_to_beat(n.row),
                cols: 1 << n.column,
                holds: tail.map(|te| vec![(n.column, te)]).unwrap_or_default(),
            }),
        }
    }
    rows.sort_by(|a, b| a.time.total_cmp(&b.time));
    if rows.len() < 8 {
        return None;
    }
    let times: Vec<f64> = rows.iter().map(|r| r.time).collect();
    let n = rows.len();
    let dur = (times[n - 1] - times[0]).max(1.0);
    let mut f = Features {
        rows: n,
        duration: dur,
        nps_avg: n as f64 / dur,
        ..Default::default()
    };
    for (i, w) in [1.0, 2.0, 4.0, 8.0, 16.0, 32.0].iter().enumerate() {
        f.peak[i] = window_max(&times, *w) as f64 / w;
    }
    // Rows per 1 s bin, smoothed over 4 s.
    let nb = dur.ceil() as usize + 1;
    let mut bins = vec![0.0f64; nb];
    for t in &times {
        bins[((t - times[0]) as usize).min(nb - 1)] += 1.0;
    }
    let sm: Vec<f64> = if nb >= 4 {
        bins.windows(4)
            .map(|w| w.iter().sum::<f64>() / 4.0)
            .collect()
    } else {
        bins
    };
    for (i, p) in [50.0, 75.0, 90.0, 95.0].iter().enumerate() {
        f.pct[i] = percentile(&sm, *p);
    }
    let jumps = rows.iter().filter(|r| r.cols.count_ones() == 2).count();
    let hands = rows.iter().filter(|r| r.cols.count_ones() >= 3).count();
    let holds: usize = rows.iter().map(|r| r.holds.len()).sum();
    f.jump_rate = jumps as f64 / dur;
    f.jump_frac = jumps as f64 / n as f64;
    f.hand_rate = hands as f64 / dur;
    f.mine_rate = mines as f64 / dur;
    f.hold_rate = holds as f64 / dur;

    // Steps on another panel while a hold is down.
    let mut active: Vec<(u8, f64)> = Vec::new();
    let mut holdsteps = 0usize;
    for r in &rows {
        active.retain(|&(_, te)| te > r.time + SAME_ROW);
        let held: u32 = active.iter().fold(0, |m, &(c, _)| m | 1 << c);
        if !active.is_empty() && r.cols & !held != 0 {
            holdsteps += 1;
        }
        active.extend(r.holds.iter().copied());
    }
    f.holdstep_rate = holdsteps as f64 / dur;

    let gaps: Vec<f64> = times
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|g| *g > 0.0)
        .collect();
    if !gaps.is_empty() {
        let g = gaps.len() as f64;
        f.fast_150 = gaps.iter().filter(|x| **x < 0.150).count() as f64 / g;
        f.fast_100 = gaps.iter().filter(|x| **x < 0.100).count() as f64 / g;
        f.min_gap_p5 = percentile(&gaps, 5.0);
        let (mut run, mut best, mut total) = (0.0f64, 0.0f64, 0.0f64);
        for &x in &gaps {
            if x < 0.2 {
                run += x;
                total += x;
                best = best.max(run);
            } else {
                run = 0.0;
            }
        }
        f.longest_stream = best;
        f.stream_time = total / dur;
    } else {
        f.min_gap_p5 = 1.0;
    }
    if gaps.len() > 2 {
        let lg: Vec<f64> = gaps.iter().map(|x| x.clamp(0.03, 2.0).ln()).collect();
        let changes = lg.windows(2).filter(|w| (w[1] - w[0]).abs() > 0.3).count();
        f.gap_change = changes as f64 / (lg.len() - 1) as f64;
    }
    let (mut odd, mut q32, mut q16) = (0usize, 0usize, 0usize);
    for r in &rows {
        match quantization(r.beat) {
            12 | 24 => odd += 1,
            16 => q16 += 1,
            q if q >= 32 => q32 += 1,
            _ => {}
        }
    }
    f.q_odd = odd as f64 / n as f64;
    f.q_32 = q32 as f64 / n as f64;
    f.q_16 = q16 as f64 / n as f64;
    let (cross, jacks) = feet(&rows, chart.columns);
    f.cross_rate = cross as f64 / dur;
    f.jack_rate = jacks as f64 / dur;
    let seg = timing.segments();
    f.bpm_changes = seg.bpms.len().saturating_sub(1);
    f.stops = seg.stops.len() + seg.delays.len();
    f.warps = seg.warps.len();
    Some(f)
}

/// Rates a chart. `None` for charts too short to rate.
pub fn rate(song: &Song, chart: &Chart) -> Option<Rating> {
    let f = features(song, chart)?;
    Some(rate_features(&f, chart.columns))
}

/// Applies the fitted models to measured features.
pub fn rate_features(f: &Features, columns: u8) -> Rating {
    let x = transformed(f);
    let m = if columns >= 8 {
        &model::DOUBLE
    } else {
        &model::SINGLE
    };
    let apply = |w: &[f64; N_FEATURES], c: f64| {
        let v = c + w.iter().zip(x.iter()).map(|(a, b)| a * b).sum::<f64>();
        v.clamp(1.0, 25.0)
    };
    let fitness = apply(&m.fitness, m.fitness_c);
    Rating {
        overall: apply(&m.overall, m.overall_c),
        fitness: (fitness + length_bonus(f.duration, fitness)).clamp(1.0, 25.0),
        technical: apply(&m.technical, m.technical_c),
        uncertain: f.warps > 0 || f.stops > 8 || f.bpm_changes > 8,
    }
}

/// Number of model inputs.
pub const N_FEATURES: usize = 31;

/// Feature names in model order (for tools and docs).
pub const FEATURE_NAMES: [&str; N_FEATURES] = [
    "peak1",
    "peak2",
    "peak4",
    "peak8",
    "peak16",
    "peak32",
    "p50",
    "p75",
    "p90",
    "p95",
    "nps_avg",
    "dur",
    "jump_rate",
    "jump_frac",
    "hand_rate",
    "mine_rate",
    "hold_rate",
    "holdstep_rate",
    "fast_150",
    "fast_100",
    "min_iv_p5",
    "longest_stream",
    "stream_time",
    "q_odd",
    "q_32",
    "q_16",
    "cross_rate",
    "jack_rate",
    "bpm_changes",
    "stops",
    "iv_change",
];

/// Model inputs: densities as logs, rates as log(1 + 10 x).
pub fn transformed(f: &Features) -> [f64; N_FEATURES] {
    let lg = |x: f64| x.max(0.05).ln();
    let lr = |x: f64| (x * 10.0).ln_1p();
    [
        lg(f.peak[0]),
        lg(f.peak[1]),
        lg(f.peak[2]),
        lg(f.peak[3]),
        lg(f.peak[4]),
        lg(f.peak[5]),
        lg(f.pct[0]),
        lg(f.pct[1]),
        lg(f.pct[2]),
        lg(f.pct[3]),
        lg(f.nps_avg),
        f.duration.max(1.0).ln(),
        lr(f.jump_rate),
        f.jump_frac,
        lr(f.hand_rate),
        lr(f.mine_rate),
        lr(f.hold_rate),
        lr(f.holdstep_rate),
        f.fast_150,
        f.fast_100,
        f.min_gap_p5,
        f.longest_stream.max(1.0).ln(),
        f.stream_time,
        f.q_odd,
        f.q_32,
        f.q_16,
        lr(f.cross_rate),
        lr(f.jack_rate),
        f.bpm_changes as f64,
        f.stops as f64,
        f.gap_change,
    ]
}

/// Extra Fitness for long songs. Not fitted: the contest charts used for fitting
/// are capped at 2:30, so length barely shows in their meters. Adds 0.75 per
/// doubling of play time past 2 minutes, phased in between Fitness 4 and 10 so
/// a long easy song stays easy.
fn length_bonus(duration: f64, fitness: f64) -> f64 {
    if duration <= 120.0 {
        return 0.0;
    }
    0.75 * (duration / 120.0).log2() * ((fitness - 4.0) / 6.0).clamp(0.0, 1.0)
}

fn window_max(times: &[f64], w: f64) -> usize {
    let (mut best, mut j) = (0usize, 0usize);
    for i in 0..times.len() {
        while times[i] - times[j] > w {
            j += 1;
        }
        best = best.max(i - j + 1);
    }
    best
}

/// Linear-interpolated percentile (numpy's default).
fn percentile(v: &[f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let pos = p / 100.0 * (s.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    s[lo] + (s[hi] - s[lo]) * (pos - lo as f64)
}

/// Note value of a beat position: 4, 8, 12, 16, 24, 32 or 64 (anything finer).
fn quantization(beat: f64) -> u32 {
    let frac = beat.rem_euclid(1.0);
    for (d, name) in [
        (1.0, 4),
        (2.0, 8),
        (3.0, 12),
        (4.0, 16),
        (6.0, 24),
        (8.0, 32),
    ] {
        let x: f64 = frac * d;
        if (x - x.round()).abs() < 0.02 {
            return name;
        }
    }
    64
}

/// A small alternating-feet model: counts crossovers and jacks.
fn feet(rows: &[Row], columns: u8) -> (usize, usize) {
    let cols = i32::from(columns.max(1));
    let (mut cross, mut jacks) = (0usize, 0usize);
    let mut last_foot: Option<bool> = None; // true = left
    let mut last_col: Option<i32> = None;
    let mut last_t = -10.0;
    let mut pos_l = 0i32;
    let mut pos_r = cols - 1;
    for r in rows {
        let gap = r.time - last_t;
        if r.cols.count_ones() >= 2 {
            last_foot = None;
            last_col = None;
            last_t = r.time;
            pos_l = r.cols.trailing_zeros() as i32;
            pos_r = 31 - r.cols.leading_zeros() as i32;
            continue;
        }
        let c = r.cols.trailing_zeros() as i32;
        let half = f64::from(cols) / 2.0;
        let left = match last_foot {
            Some(lf) if gap <= 0.6 => {
                if Some(c) == last_col {
                    jacks += 1;
                    lf
                } else {
                    let left = !lf;
                    let other = if left { pos_r } else { pos_l };
                    if ((left && c > other) || (!left && c < other))
                        && (cols != 4 || c == 0 || c == 3)
                    {
                        cross += 1;
                    }
                    left
                }
            }
            _ => {
                if Some(c) == last_col && gap <= 0.6 {
                    jacks += 1;
                }
                if f64::from(c) < half - 0.5 {
                    true
                } else if f64::from(c) > half - 0.5 {
                    false
                } else {
                    pos_l != c
                }
            }
        };
        if left {
            pos_l = c;
        } else {
            pos_r = c;
        }
        last_foot = Some(left);
        last_col = Some(c);
        last_t = r.time;
    }
    (cross, jacks)
}

mod model;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_sm;

    /// A single chart of `measures` measures, each `per` evenly spaced steps
    /// cycling through `pattern` columns, at `bpm`.
    fn song(bpm: f64, measures: usize, per: usize, pattern: &[u8]) -> Song {
        let mut data = String::new();
        let mut k = 0;
        for m in 0..measures {
            if m > 0 {
                data.push_str(",\n");
            }
            for _ in 0..per {
                let mut row = *b"0000";
                row[usize::from(pattern[k % pattern.len()])] = b'1';
                k += 1;
                data.push_str(std::str::from_utf8(&row).unwrap());
                data.push('\n');
            }
        }
        let text = format!(
            "#TITLE:t;#BPMS:0={bpm};#OFFSET:0;\n#NOTES:dance-single:x:Hard:9:0,0,0,0,0:\n{data};"
        );
        parse_sm(&text).unwrap()
    }

    fn overall(s: &Song) -> f64 {
        rate(s, &s.charts[0]).unwrap().overall
    }

    #[test]
    fn faster_is_harder() {
        let walk = [0u8, 3, 1, 2];
        let slow = song(100.0, 40, 4, &walk);
        let mid = song(140.0, 40, 8, &walk);
        let fast = song(180.0, 40, 16, &walk);
        assert!(overall(&slow) < overall(&mid));
        assert!(overall(&mid) < overall(&fast));
    }

    #[test]
    fn range_is_sane() {
        let easy = song(120.0, 30, 4, &[0, 3]);
        let r = overall(&easy);
        assert!((1.0..6.0).contains(&r), "easy chart rated {r}");
        let stream = song(180.0, 60, 16, &[0, 1, 2, 3]);
        let r = overall(&stream);
        assert!((9.0..16.0).contains(&r), "180 BPM 16th stream rated {r}");
    }

    #[test]
    fn short_charts_are_not_rated() {
        let s = song(120.0, 1, 4, &[0]);
        assert!(rate(&s, &s.charts[0]).is_none());
    }

    #[test]
    fn crossovers_and_jacks_are_counted() {
        // L D R: alternating feet puts the left foot on Right.
        let cross = song(120.0, 20, 8, &[0, 1, 3, 1]);
        let f = features(&cross, &cross.charts[0]).unwrap();
        assert!(f.cross_rate > 0.5, "{}", f.cross_rate);
        let jack = song(120.0, 20, 8, &[0, 0, 3, 3]);
        let f = features(&jack, &jack.charts[0]).unwrap();
        assert!(f.jack_rate > 1.0, "{}", f.jack_rate);
    }

    #[test]
    fn long_songs_add_fitness_only() {
        let short = song(150.0, 60, 8, &[0, 3, 1, 2]);
        let long = song(150.0, 240, 8, &[0, 3, 1, 2]);
        let (a, b) = (
            rate(&short, &short.charts[0]).unwrap(),
            rate(&long, &long.charts[0]).unwrap(),
        );
        assert!(b.fitness > a.fitness + 0.3);
    }
}
