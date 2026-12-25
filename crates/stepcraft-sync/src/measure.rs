//! Comparing a chart's beats with the onsets in the audio.

use serde::{Deserialize, Serialize};
use stepcraft_chart::{row_to_beat, Song, TimingData, ROWS_PER_BEAT};

use crate::onset::Envelope;

/// Furthest shift looked for, in ms either way.
pub const MAX_LAG_MS: usize = 120;
const LAGS: usize = 2 * MAX_LAG_MS + 1;

/// A moment the chart says something should sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    pub time: f64,
    pub weight: f32,
}

/// The timing the check measures: the first chart's.
pub fn measured_timing(song: &Song) -> &TimingData {
    song.charts.first().map_or(&song.timing, |c| c.timing(song))
}

/// The moments to compare: every beat between the first and last step, plus
/// every row with steps (steps follow the music, so they weigh more).
pub fn events(song: &Song) -> Vec<Event> {
    let timing = measured_timing(song);
    let mut rows = std::collections::BTreeMap::<i32, f32>::new();
    for chart in &song.charts {
        // Split timing: only the charts that share the measured one.
        if chart.timing(song) != timing {
            continue;
        }
        for n in chart.notes.iter().filter(|n| n.kind.is_scored_step()) {
            rows.insert(n.row, 1.0);
        }
    }
    let (Some(first), Some(last)) = (
        rows.keys().next().copied(),
        rows.keys().next_back().copied(),
    ) else {
        return Vec::new();
    };
    for beat in first.div_euclid(ROWS_PER_BEAT)..=last.div_euclid(ROWS_PER_BEAT) {
        *rows.entry(beat * ROWS_PER_BEAT).or_insert(0.0) += 0.5;
    }
    rows.into_iter()
        .filter(|(row, _)| timing.is_judgable(row_to_beat(*row)))
        .map(|(row, weight)| Event {
            time: timing.time_at_row(row),
            weight,
        })
        .collect()
}

/// Average onset strength at each lag around the events.
pub fn curve(env: &Envelope, events: &[Event]) -> Vec<f32> {
    let mut sum = vec![0f64; LAGS];
    let mut total = 0f64;
    for e in events {
        total += f64::from(e.weight);
        for (i, s) in sum.iter_mut().enumerate() {
            let lag = (i as f64 - MAX_LAG_MS as f64) / 1000.0;
            *s += f64::from(e.weight * env.at(e.time + lag));
        }
    }
    let raw: Vec<f32> = sum.iter().map(|s| (s / total.max(1e-9)) as f32).collect();
    smooth(&raw)
}

/// A light blur (Gaussian, 2 ms), so a peak is a hump and not one sample.
fn smooth(x: &[f32]) -> Vec<f32> {
    const K: [f32; 6] = [1.0, 0.882, 0.607, 0.325, 0.135, 0.044];
    (0..x.len() as isize)
        .map(|i| {
            let (mut s, mut w) = (0.0, 0.0);
            for d in -5isize..=5 {
                if let Some(v) = usize::try_from(i + d).ok().and_then(|j| x.get(j)) {
                    let k = K[d.unsigned_abs()];
                    s += k * v;
                    w += k;
                }
            }
            s / w
        })
        .collect()
}

/// A hump of a [`curve`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Peak {
    /// ms the audio sounds after the chart's beat (negative: before it).
    pub lag: f64,
    /// Height over the curve's median, in units of its usual wobble.
    pub height: f64,
}

/// Peaks of a curve, highest first, at least `apart` ms from each other.
pub fn peaks(curve: &[f32], apart: f64) -> Vec<Peak> {
    let mut sorted = curve.to_vec();
    sorted.sort_by(f32::total_cmp);
    let q = |p: f64| f64::from(sorted[((sorted.len() - 1) as f64 * p) as usize]);
    let (base, spread) = (q(0.5), (q(0.5) - q(0.1)).max(0.01));
    let mut found: Vec<Peak> = (1..curve.len() - 1)
        .filter(|&i| curve[i] >= curve[i - 1] && curve[i] > curve[i + 1])
        .map(|i| {
            let (a, b, c) = (
                f64::from(curve[i - 1]),
                f64::from(curve[i]),
                f64::from(curve[i + 1]),
            );
            let bend = a - 2.0 * b + c;
            let nudge = if bend < 0.0 {
                0.5 * (a - c) / bend
            } else {
                0.0
            };
            Peak {
                lag: i as f64 + nudge - MAX_LAG_MS as f64,
                height: (b - base) / spread,
            }
        })
        .collect();
    found.sort_by(|a, b| b.height.total_cmp(&a.height));
    let mut out: Vec<Peak> = Vec::new();
    for p in found {
        if out.iter().all(|o| (o.lag - p.lag).abs() >= apart) {
            out.push(p);
        }
    }
    out
}
