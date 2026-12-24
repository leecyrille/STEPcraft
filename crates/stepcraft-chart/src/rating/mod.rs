//! Blind chart difficulty rating on the ITG 1-20 scale.
//!
//! The rating ignores the charter's meter. It is fitted only to officially
//! rated charts (In The Groove 1 and 2, DDR A era songs on the modern DDR
//! scale and DDR SuperNOVA; see `docs/RATING.md`) and works in three layers:
//!
//! 1. Every row of steps gets a cost. A plain step costs 1; jumps cost more
//!    the closer they come after the previous jump, and hands, crossovers,
//!    jacks, steps while a hold is down and off-beat rhythms add their own
//!    learned extra.
//! 2. The cost per second is measured like step density, in real time after
//!    BPM changes, stops and warps: the busiest 2 seconds, the 90th
//!    percentile of 4-second windows, and the average.
//! 3. A six-term formula gives the level: a curve in `x = ln(busy density)`
//!    (90th percentile), plus how the average and the busiest 2 seconds
//!    compare with it, the fastest gaps and mines.
//!
//! On top of that, a chart whose hardest 12 seconds would rate much higher
//! than the chart as a whole is raised most of the way towards that section
//! ([`hard_section_bonus`]). This part is a design choice, not fitted.
//!
//! Three numbers come out, all on the same scale:
//! - **Overall**: the formula above. This is the number to show.
//! - **Fitness**: the same formula with every step costing 1 (plain step
//!   density), plus a length bonus.
//! - **Technical**: the busiest 2 seconds of plain steps, the fastest gaps,
//!   and the share of the chart's load that comes from patterns and off-beat
//!   rhythms.
//!
//! Ratings are cached by chart hash and [`ALGORITHM_VERSION`]; bump the
//! version whenever features or weights change.
//!
//! Review history (see AGENTS.md, "Difficulty, skill and fatigue estimates"):
//! - Design reviewed by Claude Fable 5.2, December 2026:
//!   <https://claude.ai/artifact/WPspus6XFCSD1swzPZKLip>
//! - Features, fitting and calibration on ZIv contest charts by Claude Opus 5.5,
//!   December 2026 (docs/RATING.md).
//! - Rebuilt by Claude Opus 5.5 on 21 December 2026: trained on official packs
//!   only, with learned per-step pattern costs (docs/RATING.md).
//! - Hard section bonus added by Claude Opus 5.6 on 24 December 2026, at the
//!   maintainer's request (docs/RATING.md, "Hard sections").
//!
//! These numbers are estimates, not exact rules. A significantly newer or more
//! capable model, or anyone with a much larger set of play data, should offer
//! the maintainer a reassessment. Offer; don't silently change the numbers.
//! Add a line above with your model name and date when you review it again.
//!

use crate::{row_to_beat, Chart, NoteKind, Song};

/// Bump when features or weights change so cached ratings are recomputed.
pub const ALGORITHM_VERSION: u32 = 3;

/// Notes closer than this (seconds) form one row.
const SAME_ROW: f64 = 0.004;

/// Length in seconds of the hardest section [`hard_section_bonus`] looks at:
/// long enough that a short burst is averaged down, short enough to catch one
/// long run.
const HARD_SECTION: f64 = 12.0;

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

/// Densities of one per-row weighting, per second of play.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Density {
    /// 90th percentile over 4-second windows (1 s steps).
    pub p90: f64,
    /// Whole chart.
    pub avg: f64,
    /// Busiest 2 seconds.
    pub peak2: f64,
    /// Busiest [`HARD_SECTION`] seconds.
    pub peak12: f64,
}

/// Measurements of one chart. Rates are per second of play.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Features {
    pub rows: usize,
    /// Seconds from the first to the last step (at least 1).
    pub duration: f64,
    /// Weighted by the learned per-row costs ([`model::Costs`]).
    pub load: Density,
    /// Every row costing 1: plain step density.
    pub steps: Density,
    /// 5th percentile of the gap between rows, seconds.
    pub gap_p5: f64,
    pub mine_rate: f64,
    /// How often the gap between rows changes by more than about 35%.
    pub gap_change: f64,
    /// Share of the load that comes from patterns rather than plain steps.
    pub pattern_share: f64,
    /// Share of rows on 12th, 24th, 32nd or finer beats.
    pub off_beat_share: f64,
    /// Rates of the patterns the costs price, per second (for logs and tools).
    pub jump_rate: f64,
    pub hand_rate: f64,
    pub cross_rate: f64,
    pub jack_rate: f64,
    pub hold_step_rate: f64,
    pub bpm_changes: usize,
    pub stops: usize,
    pub warps: usize,
}

/// One row of a chart in real time: every step within [`SAME_ROW`] seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Seconds from the chart's beat 0.
    pub time: f64,
    pub beat: f64,
    /// Bit per column.
    pub cols: u32,
    /// (column, tail time) of holds and rolls starting here.
    pub holds: Vec<(u8, f64)>,
}

/// A chart's judgable steps in real time, as the rating sees them: rows in
/// time order and the times of mines. Notes inside warps and fakes are left
/// out.
pub fn steps(song: &Song, chart: &Chart) -> (Vec<Row>, Vec<f64>) {
    let timing = chart.timing(song);
    let mut rows: Vec<Row> = Vec::new();
    let mut mines = Vec::new();
    for n in &chart.notes {
        if !timing.is_judgable_row(n.row) || n.kind == NoteKind::Fake {
            continue;
        }
        let t = timing.time_at_row(n.row);
        if n.kind == NoteKind::Mine {
            mines.push(t);
            continue;
        }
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
    mines.sort_by(f64::total_cmp);
    (rows, mines)
}

/// Measures a chart. Returns `None` for charts with fewer than 8 rows.
pub fn features(song: &Song, chart: &Chart) -> Option<Features> {
    let (rows, mines) = steps(song, chart);
    if rows.len() < 8 {
        return None;
    }
    let costs = &model::for_columns(chart.columns).costs;
    let times: Vec<f64> = rows.iter().map(|r| r.time).collect();
    let n = rows.len();
    let dur = (times[n - 1] - times[0]).max(1.0);

    let (cross, jack) = feet(&rows, chart.columns);
    let hold_step = hold_steps(&rows);
    let mut cost = Vec::with_capacity(n);
    let mut last_jump: Option<f64> = None;
    let (mut jumps, mut hands, mut off_beat) = (0usize, 0usize, 0usize);
    for (i, r) in rows.iter().enumerate() {
        let panels = r.cols.count_ones();
        let mut c = 1.0;
        if panels == 2 {
            jumps += 1;
            let since = last_jump.map_or(99.0, |t| r.time - t);
            c += costs.jump + costs.jump_dense * (-since / costs.jump_tau).exp();
        } else if panels >= 3 {
            hands += 1;
            c += costs.hand;
        }
        if panels >= 2 {
            last_jump = Some(r.time);
        }
        if cross[i] {
            c += costs.crossover;
        }
        if jack[i] {
            c += costs.jack;
        }
        if hold_step[i] {
            c += costs.hold_step;
        }
        if matches!(quantization(r.beat), 12 | 24 | 32 | 64) {
            off_beat += 1;
            c += costs.off_beat;
        }
        cost.push(c);
    }
    let ones = vec![1.0; n];
    let total: f64 = cost.iter().sum();

    let gaps: Vec<f64> = times
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|g| *g > 0.0)
        .collect();
    let mut gap_change = 0.0;
    if gaps.len() > 2 {
        let lg: Vec<f64> = gaps.iter().map(|x| x.clamp(0.03, 2.0).ln()).collect();
        let changes = lg.windows(2).filter(|w| (w[1] - w[0]).abs() > 0.3).count();
        gap_change = changes as f64 / (lg.len() - 1) as f64;
    }
    let seg = chart.timing(song).segments();
    let count = |v: &[bool]| v.iter().filter(|x| **x).count() as f64 / dur;
    Some(Features {
        rows: n,
        duration: dur,
        load: density(&times, &cost, dur),
        steps: density(&times, &ones, dur),
        gap_p5: if gaps.is_empty() {
            1.0
        } else {
            percentile(&gaps, 5.0)
        },
        mine_rate: mines.len() as f64 / dur,
        gap_change,
        pattern_share: 1.0 - n as f64 / total,
        off_beat_share: off_beat as f64 / n as f64,
        jump_rate: jumps as f64 / dur,
        hand_rate: hands as f64 / dur,
        cross_rate: count(&cross),
        jack_rate: count(&jack),
        hold_step_rate: count(&hold_step),
        bpm_changes: seg.bpms.len().saturating_sub(1),
        stops: seg.stops.len() + seg.delays.len(),
        warps: seg.warps.len(),
    })
}

/// Most of `w` (one weight per row at `times`) within any `secs` seconds, per
/// second.
fn busiest(times: &[f64], w: &[f64], secs: f64) -> f64 {
    let (mut best, mut sum, mut j) = (0.0f64, 0.0f64, 0usize);
    for i in 0..times.len() {
        sum += w[i];
        while times[i] - times[j] > secs + 1e-9 {
            sum -= w[j];
            j += 1;
        }
        best = best.max(sum);
    }
    best / secs
}

/// Busiest 2 and 12 seconds, 90th percentile of 4-second windows and average
/// of `w` (one weight per row at `times`), per second.
fn density(times: &[f64], w: &[f64], dur: f64) -> Density {
    // 1 s bins, smoothed over 4 s.
    let nb = dur.ceil() as usize + 1;
    let mut bins = vec![0.0f64; nb];
    for (t, x) in times.iter().zip(w) {
        bins[((t - times[0]) as usize).min(nb - 1)] += x;
    }
    let sm: Vec<f64> = if nb >= 4 {
        bins.windows(4)
            .map(|b| b.iter().sum::<f64>() / 4.0)
            .collect()
    } else {
        bins
    };
    Density {
        p90: percentile(&sm, 90.0),
        avg: w.iter().sum::<f64>() / dur,
        peak2: busiest(times, w, 2.0),
        peak12: busiest(times, w, HARD_SECTION),
    }
}

/// Rates a chart. `None` for charts too short to rate.
pub fn rate(song: &Song, chart: &Chart) -> Option<Rating> {
    let f = features(song, chart)?;
    Some(rate_features(&f, chart.columns))
}

/// Applies the fitted formulas to measured features.
pub fn rate_features(f: &Features, columns: u8) -> Rating {
    let x = transformed(f);
    let m = model::for_columns(columns);
    let apply = |w: &[f64; N_FEATURES], c: f64| {
        let v = c + w.iter().zip(x.iter()).map(|(a, b)| a * b).sum::<f64>();
        v.clamp(1.0, 25.0)
    };
    let overall = apply(&m.overall, m.overall_c);
    let fitness = apply(&m.fitness, m.fitness_c);
    let technical = apply(&m.technical, m.technical_c);
    let hard = hard_section_bonus(f, m, overall);
    Rating {
        overall: (overall + hard).clamp(1.0, 25.0),
        fitness: (fitness + length_bonus(f.duration, fitness) + hard).clamp(1.0, 25.0),
        technical: (technical + hard).clamp(1.0, 25.0),
        uncertain: f.warps > 0 || f.stops > 8 || f.bpm_changes > 8,
    }
}

/// Number of formula inputs.
pub const N_FEATURES: usize = 18;

/// Formula inputs in order (for tools, play logs and docs).
pub const FEATURE_NAMES: [&str; N_FEATURES] = [
    "ln_load_p90",
    "ln_load_p90_sq",
    "ln_load_avg_rel",
    "ln_load_peak2_rel",
    "ln_gap_p5",
    "mines",
    "ln_steps_p90",
    "ln_steps_p90_sq",
    "ln_steps_avg_rel",
    "ln_steps_peak2_rel",
    "ln_steps_peak2",
    "ln_steps_peak2_sq",
    "gap_change",
    "ln_bpm_changes",
    "ln_stops",
    "pattern_share",
    "off_beat_share",
    "ln_load_peak12_rel",
];

/// Formula inputs. `x = ln(busy density)` (90th percentile of 4-second
/// windows) and its square; how the average and the busiest 2 seconds compare
/// with it (`ln(avg) - x`, `ln(peak2) - x`); the 5th percentile gap as a log;
/// mines as ln(1 + 10 per second); counts as ln(1 + n). The busiest 12 seconds
/// (`ln(peak12) - x`) has no fitted weight: it is there for logs and refits,
/// and [`hard_section_bonus`] uses the same measurement.
pub fn transformed(f: &Features) -> [f64; N_FEATURES] {
    let lg = |x: f64| x.max(0.05).ln();
    let (lp, la, lk) = (lg(f.load.p90), lg(f.load.avg), lg(f.load.peak2));
    let (sp, sa, sk) = (lg(f.steps.p90), lg(f.steps.avg), lg(f.steps.peak2));
    [
        lp,
        lp * lp,
        la - lp,
        lk - lp,
        f.gap_p5.max(0.02).ln(),
        (f.mine_rate * 10.0).ln_1p(),
        sp,
        sp * sp,
        sa - sp,
        sk - sp,
        sk,
        sk * sk,
        f.gap_change,
        (f.bpm_changes as f64).ln_1p(),
        (f.stops as f64).ln_1p(),
        f.pattern_share,
        f.off_beat_share,
        lg(f.load.peak12) - lp,
    ]
}

/// Extra levels for a chart with a long section much harder than the rest.
///
/// The formula averages over the whole chart, so 12 seconds of fast stream in
/// an otherwise easy song used to rate about 2 levels below the stream itself,
/// though the player still has to get through it. Here the hardest 12 seconds
/// are rated as if the whole chart were like that. Most charts have a hardest
/// section somewhat above their rating; beyond that usual gap
/// (`hard_section_gap`, about the 90th percentile of official charts), the
/// rating goes up by 0.8 of the difference. Staying below 1 keeps a chart with
/// more of the same hard section above one with less.
///
/// Not fitted: official meters don't raise such charts. The maintainer wants
/// the rating to say how the song will feel, not whether it can be scraped.
fn hard_section_bonus(f: &Features, m: &model::Model, overall: f64) -> f64 {
    let t = transformed(f);
    let x = f.load.peak12.max(0.05).ln();
    // Same speed and mine terms; the "how much of the song" terms are zero
    // for a steady chart.
    let section = m.overall_c
        + m.overall[0] * x
        + m.overall[1] * x * x
        + m.overall[4] * t[4]
        + m.overall[5] * t[5];
    0.8 * (section - overall - m.hard_section_gap).max(0.0)
}

/// Extra Fitness for long songs. Not fitted: official charts are mostly
/// under 2:30, so length barely shows in their meters. Adds 0.75 per
/// doubling of play time past 2 minutes, phased in between Fitness 4 and 10 so
/// a long easy song stays easy.
fn length_bonus(duration: f64, fitness: f64) -> f64 {
    if duration <= 120.0 {
        return 0.0;
    }
    0.75 * (duration / 120.0).log2() * ((fitness - 4.0) / 6.0).clamp(0.0, 1.0)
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

/// Rows with a step on another panel while a hold is down.
fn hold_steps(rows: &[Row]) -> Vec<bool> {
    let mut active: Vec<(u8, f64)> = Vec::new();
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        active.retain(|&(_, te)| te > r.time + SAME_ROW);
        let held: u32 = active.iter().fold(0, |m, &(c, _)| m | 1 << c);
        out.push(!active.is_empty() && r.cols & !held != 0);
        active.extend(r.holds.iter().copied());
    }
    out
}

/// A small alternating-feet model: which single-panel rows are crossovers
/// and which are jacks.
fn feet(rows: &[Row], columns: u8) -> (Vec<bool>, Vec<bool>) {
    let cols = i32::from(columns.max(1));
    let mut cross = vec![false; rows.len()];
    let mut jacks = vec![false; rows.len()];
    let mut last_foot: Option<bool> = None; // true = left
    let mut last_col: Option<i32> = None;
    let mut last_t = -10.0;
    let mut pos_l = 0i32;
    let mut pos_r = cols - 1;
    for (i, r) in rows.iter().enumerate() {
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
                    jacks[i] = true;
                    lf
                } else {
                    let left = !lf;
                    let other = if left { pos_r } else { pos_l };
                    if ((left && c > other) || (!left && c < other))
                        && (cols != 4 || c == 0 || c == 3)
                    {
                        cross[i] = true;
                    }
                    left
                }
            }
            _ => {
                if Some(c) == last_col && gap <= 0.6 {
                    jacks[i] = true;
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
        rows_song(
            bpm,
            measures,
            per,
            &pattern.iter().map(|c| 1u8 << c).collect::<Vec<_>>(),
        )
    }

    /// Like [`song`], but each pattern entry is a bit per column (3 = a
    /// Left+Down jump).
    fn rows_song(bpm: f64, measures: usize, per: usize, pattern: &[u8]) -> Song {
        let mut data = String::new();
        let mut k = 0;
        for m in 0..measures {
            if m > 0 {
                data.push_str(",\n");
            }
            for _ in 0..per {
                let mut row = *b"0000";
                for (c, x) in row.iter_mut().enumerate() {
                    if pattern[k % pattern.len()] & (1 << c) != 0 {
                        *x = b'1';
                    }
                }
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
    fn jumps_cost_more_when_close_together() {
        // 8th notes at 150 BPM: plain steps, a jump every 4 measures, and a
        // jump every beat (8 times as many jumps, each right after another).
        let plain = song(150.0, 60, 8, &[0, 3, 1, 2]);
        let mut sparse: Vec<u8> = [1u8, 8, 2, 4].iter().copied().cycle().take(32).collect();
        sparse[0] = 9;
        let sparse = rows_song(150.0, 60, 8, &sparse);
        let dense = rows_song(150.0, 60, 8, &[9, 2, 6, 1]);
        let (p, s, d) = (overall(&plain), overall(&sparse), overall(&dense));
        assert!(p < s && s < d, "{p:.2} {s:.2} {d:.2}");
        assert!(
            d - p > 4.0 * (s - p),
            "spaced-out jumps add little: {p:.2} {s:.2} {d:.2}"
        );
    }

    /// 120 s of 5 steps/s, with `n` runs of `secs` seconds at 10 steps/s.
    fn uneven(n: usize, secs: usize) -> f64 {
        // 150 BPM, 16th grid: a measure is 1.6 s; plain measures step on 8ths.
        let hard = (secs as f64 / 1.6).round() as usize;
        let mut data = String::new();
        let mut k = 0;
        for m in 0..75 {
            if m > 0 {
                data.push_str(",\n");
            }
            let fast = (0..n).any(|i| (10 + i * 30..10 + i * 30 + hard).contains(&m));
            for i in 0..16 {
                let mut row = *b"0000";
                if fast || i % 2 == 0 {
                    row[[0, 3, 1, 2][k % 4]] = b'1';
                    k += 1;
                }
                data.push_str(std::str::from_utf8(&row).unwrap());
                data.push('\n');
            }
        }
        let text = format!(
            "#TITLE:t;#BPMS:0=150;#OFFSET:0;\n#NOTES:dance-single:x:Hard:9:0,0,0,0,0:\n{data};"
        );
        overall(&parse_sm(&text).unwrap())
    }

    #[test]
    fn a_long_hard_section_raises_the_rating() {
        let (even, spike, section, two) =
            (uneven(0, 0), uneven(1, 3), uneven(1, 13), uneven(2, 13));
        let all = uneven(1, 200);
        assert!(section > even + 2.5, "{even:.2} {section:.2}");
        assert!(spike < even + 1.7, "{even:.2} {spike:.2}");
        assert!(section < two && two < all, "{section:.2} {two:.2} {all:.2}");
        assert!(all - section < 1.6, "{section:.2} {all:.2}");
    }

    #[test]
    fn even_charts_get_no_hard_section_bonus() {
        let s = song(150.0, 60, 16, &[0, 3, 1, 2]);
        let f = features(&s, &s.charts[0]).unwrap();
        let m = model::for_columns(4);
        let o = rate_features(&f, 4).overall;
        assert_eq!(hard_section_bonus(&f, m, o), 0.0);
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
