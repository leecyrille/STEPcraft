//! The verdict on one song: on time, off by a fixed amount, off by a tempo
//! that is slightly wrong, or nothing a single correction can fix.
//!
//! The song is cut into [`PARTS`] and each part's lag is measured by itself.
//! A fixed offset gives the same lag in every part; a wrong tempo gives lags
//! on a straight line; anything else (a missing stop, a live drummer) is left
//! alone. A correction is only offered when measuring again with it applied
//! puts the song on time.
//!
//! The limits come from 1,400 songs (Dec 2026): in packs known to be well
//! synced the measured lag is within about 2 ms of zero.

use serde::{Deserialize, Serialize};
use stepcraft_chart::{BeatValue, Song, TimingData, TimingSegments};

use crate::measure::{curve, events, measured_timing, peaks, Event};
use crate::onset::Envelope;

/// Bump when verdicts can change, so songs are measured again.
pub const ALGORITHM_VERSION: u32 = 1;
/// Parts a song is measured in.
const PARTS: usize = 12;
/// Songs with fewer beats and steps than this are not judged.
const MIN_EVENTS: usize = 48;
/// Lags under this (ms) are on time: a third of the Marvelous window.
pub const TOLERANCE_MS: f64 = 8.0;
/// A peak this many times the curve's usual wobble is a beat, not chance.
const MIN_HEIGHT: f64 = 8.0;
/// Share of the parts that must agree.
const MIN_AGREE: f64 = 0.75;

/// What the check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Within [`TOLERANCE_MS`] all through.
    OnTime,
    /// Off by the same amount all through: the offset is wrong.
    Offset,
    /// Off by an amount that grows or shrinks steadily: the tempo is
    /// slightly wrong.
    Tempo,
    /// The gap changes part way: no single correction fits.
    Varies,
    /// The audio has no clear beat to compare with.
    Unclear,
}

/// A correction: a chart time `t` (s) becomes `t + shift + stretch * t`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fix {
    /// Seconds.
    pub shift: f64,
    /// Fraction (0 for a plain offset).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stretch: f64,
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

impl Fix {
    fn time(&self, t: f64) -> f64 {
        t + self.shift + self.stretch * t
    }

    /// The timing with the correction in it: every beat moves, no note does.
    pub fn timing(&self, timing: &TimingData) -> TimingData {
        let s = timing.segments();
        let k = 1.0 + self.stretch;
        let scale = |v: &[BeatValue], k: f64| -> Vec<BeatValue> {
            v.iter()
                .map(|b| BeatValue::new(b.beat, b.value * k))
                .collect()
        };
        TimingData::new(TimingSegments {
            // Beat 0 is at -offset.
            offset: s.offset * k - self.shift,
            bpms: scale(&s.bpms, 1.0 / k),
            stops: scale(&s.stops, k),
            delays: scale(&s.delays, k),
            warps: s.warps.clone(),
            fakes: s.fakes.clone(),
        })
    }

    /// Corrects the song and every chart that shares the timing measured
    /// (split-timed charts of their own were not checked and stay).
    pub fn apply(&self, song: &mut Song) {
        let old = measured_timing(song).clone();
        let new = self.timing(&old);
        for t in std::iter::once(&mut song.timing)
            .chain(song.charts.iter_mut().filter_map(|c| c.timing.as_mut()))
        {
            if *t == old {
                *t = new.clone();
            }
        }
    }
}

/// The result for one song.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub verdict: Verdict,
    /// ms the audio comes after the steps, mid-song (negative: before them).
    pub lag_ms: f64,
    /// How much the lag changes from the first step to the last, ms.
    #[serde(default)]
    pub drift_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
}

impl Check {
    fn plain(verdict: Verdict, lag_ms: f64, drift_ms: f64) -> Self {
        let r1 = |x: f64| (x * 10.0).round() / 10.0;
        Self {
            verdict,
            lag_ms: r1(lag_ms),
            drift_ms: r1(drift_ms),
            fix: None,
        }
    }
}

/// Median of the values (0 for none).
fn median(v: impl IntoIterator<Item = f64>) -> f64 {
    let mut v: Vec<f64> = v.into_iter().collect();
    v.sort_by(f64::total_cmp);
    match v.len() {
        0 => 0.0,
        n if n % 2 == 1 => v[n / 2],
        n => 0.5 * (v[n / 2 - 1] + v[n / 2]),
    }
}

/// Checks a song against its audio's envelope.
pub fn check(env: &Envelope, song: &Song) -> Check {
    let ev = events(song);
    if ev.len() < MIN_EVENTS {
        return Check::plain(Verdict::Unclear, 0.0, 0.0);
    }
    let whole = peaks(&curve(env, &ev), 12.0);
    let Some(&top) = whole.first() else {
        return Check::plain(Verdict::Unclear, 0.0, 0.0);
    };
    // Each part's own lag, at the time of its middle event.
    let parts: Vec<(f64, f64)> = ev
        .chunks(ev.len().div_ceil(PARTS))
        .filter_map(|c| {
            let p = *peaks(&curve(env, c), 12.0).first()?;
            Some((c[c.len() / 2].time, p.lag))
        })
        .collect();
    let near: Vec<(f64, f64)> = parts
        .iter()
        .copied()
        .filter(|p| (p.1 - top.lag).abs() <= 40.0)
        .collect();
    let share = |n: usize| n as f64 / parts.len().max(1) as f64;
    // A second hump almost as high and no further from zero could just as
    // well be the beat.
    let rival = whole[1..]
        .iter()
        .any(|p| p.height > 0.7 * top.height && p.lag.abs() < top.lag.abs() + 10.0);
    if top.height < MIN_HEIGHT || share(near.len()) < MIN_AGREE || rival {
        return Check::plain(Verdict::Unclear, top.lag, 0.0);
    }

    // The line through the parts (Theil-Sen: a few odd parts don't bend it).
    let slope = median(near.iter().enumerate().flat_map(|(i, a)| {
        near[i + 1..]
            .iter()
            .filter(|b| b.0 > a.0)
            .map(|b| (b.1 - a.1) / (b.0 - a.0))
    }));
    let base = median(near.iter().map(|p| p.1 - slope * p.0));
    let (first, last) = (ev[0].time, ev[ev.len() - 1].time);
    let drift = slope * (last - first);
    let ends = [base + slope * first, base + slope * last];
    let mid = 0.5 * (ends[0] + ends[1]);
    let flat = median(near.iter().map(|p| p.1));
    let agree = |f: &dyn Fn(f64) -> f64, within: f64| {
        share(
            near.iter()
                .filter(|p| (p.1 - f(p.0)).abs() <= within)
                .count(),
        )
    };
    let on_line = agree(&|t| base + slope * t, 2.5) >= 0.8;
    let on_flat = agree(&|_| flat, 5.0) >= MIN_AGREE;

    let (verdict, lag, drift, fix) = if on_line && drift.abs() >= TOLERANCE_MS {
        if ends.iter().all(|e| e.abs() < TOLERANCE_MS) {
            return Check::plain(Verdict::OnTime, mid, drift);
        }
        let fix = Fix {
            shift: base / 1000.0,
            stretch: slope / 1000.0,
        };
        (Verdict::Tempo, mid, drift, fix)
    } else if on_flat {
        if flat.abs() < TOLERANCE_MS {
            return Check::plain(Verdict::OnTime, flat, 0.0);
        }
        let fix = Fix {
            shift: flat / 1000.0,
            stretch: 0.0,
        };
        (Verdict::Offset, flat, 0.0, fix)
    } else {
        return Check::plain(Verdict::Varies, mid, drift);
    };

    // Measure again with the correction in.
    let moved: Vec<Event> = ev
        .iter()
        .map(|e| Event {
            time: fix.time(e.time),
            ..*e
        })
        .collect();
    let again = peaks(&curve(env, &moved), 12.0);
    let good = again
        .first()
        .is_some_and(|p| p.lag.abs() <= 3.0 && p.height >= 0.9 * top.height);
    if !good {
        return Check::plain(Verdict::Varies, lag, drift);
    }
    Check {
        fix: Some(fix),
        ..Check::plain(verdict, lag, drift)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_chart::parse_sm;

    const RATE: u32 = 44_100;

    /// 32 measures of quarter notes at `bpm`.
    fn song(bpm: f64, offset: f64) -> Song {
        let measures = ["1000\n0100\n0010\n0001\n"; 32].join(",\n");
        parse_sm(&format!(
            "#TITLE:t;\n#OFFSET:{offset};\n#BPMS:0={bpm};\n#STOPS:;\n#NOTES:\ndance-single:\n:\nHard:\n5:\n0,0,0,0,0:\n{measures};\n"
        ))
        .unwrap()
    }

    /// Drum hits over a held chord, at the given times.
    fn drums(times: impl IntoIterator<Item = f64>, seconds: f64) -> Envelope {
        let mut x: Vec<f32> = (0..(seconds * f64::from(RATE)) as usize)
            .map(|i| 0.05 * (i as f32 * 0.03).sin())
            .collect();
        for t in times {
            let at = (t * f64::from(RATE)) as usize;
            for i in 0..4000 {
                if let Some(s) = x.get_mut(at + i) {
                    let k = i as f32 / RATE as f32;
                    *s += 0.6 * (k * std::f32::consts::TAU * 180.0).cos() * (-k * 50.0).exp();
                }
            }
        }
        Envelope::new(&x, RATE)
    }

    fn beats(bpm: f64, start: f64) -> impl Iterator<Item = f64> {
        (0..128).map(move |i| start + f64::from(i) * 60.0 / bpm)
    }

    #[test]
    fn in_time_is_left_alone() {
        let c = check(&drums(beats(130.0, 1.0), 62.0), &song(130.0, -1.0));
        assert_eq!(c.verdict, Verdict::OnTime, "{c:?}");
        assert!(c.fix.is_none() && c.lag_ms.abs() < 3.0, "{c:?}");
    }

    #[test]
    fn offset_is_found_and_fixed() {
        for late in [0.034, -0.052] {
            let env = drums(beats(130.0, 1.0 + late), 62.0);
            let mut s = song(130.0, -1.0);
            let c = check(&env, &s);
            assert_eq!(c.verdict, Verdict::Offset, "{c:?}");
            assert!((c.lag_ms - late * 1000.0).abs() < 3.0, "{c:?}");
            c.fix.unwrap().apply(&mut s);
            assert!((s.timing.time_at_beat(0.0) - 1.0 - late).abs() < 0.003);
            assert_eq!(check(&env, &s).verdict, Verdict::OnTime);
        }
    }

    #[test]
    fn tempo_is_found_and_fixed() {
        // Written as 130, played at 129.94.
        let env = drums(beats(129.94, 1.0), 62.0);
        let mut s = song(130.0, -1.0);
        let c = check(&env, &s);
        assert_eq!(c.verdict, Verdict::Tempo, "{c:?}");
        c.fix.unwrap().apply(&mut s);
        assert!((s.timing.bpm_at_beat(0.0) - 129.94).abs() < 0.01);
        assert_eq!(check(&env, &s).verdict, Verdict::OnTime);
    }

    #[test]
    fn a_jump_part_way_is_not_fixed() {
        let times = beats(130.0, 1.0)
            .enumerate()
            .map(|(i, t)| if i < 64 { t } else { t + 0.03 });
        let c = check(&drums(times, 62.0), &song(130.0, -1.0));
        assert!(c.fix.is_none(), "{c:?}");
        assert!(matches!(c.verdict, Verdict::Varies | Verdict::Unclear));
    }

    #[test]
    fn no_beat_is_unclear() {
        // Hits with nothing to do with the chart.
        let mut seed = 7u64;
        let times: Vec<f64> = (0..150)
            .map(|_| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                (seed >> 40) as f64 / f64::from(1 << 24) * 60.0
            })
            .collect();
        let c = check(&drums(times, 62.0), &song(130.0, -1.0));
        assert!(c.fix.is_none(), "{c:?}");
    }

    #[test]
    fn fix_moves_every_kind_of_timing() {
        let t = TimingData::new(TimingSegments {
            offset: -0.5,
            bpms: vec![BeatValue::new(0.0, 120.0), BeatValue::new(8.0, 90.0)],
            stops: vec![BeatValue::new(4.0, 0.25)],
            delays: vec![BeatValue::new(12.0, 0.1)],
            warps: vec![BeatValue::new(20.0, 2.0)],
            fakes: Vec::new(),
        });
        let fix = Fix {
            shift: -0.03,
            stretch: 0.001,
        };
        let new = fix.timing(&t);
        for beat in [0.0, 3.0, 4.0, 7.5, 12.0, 19.0, 25.0, 60.0] {
            let want = fix.time(t.time_at_beat(beat));
            assert!((new.time_at_beat(beat) - want).abs() < 1e-9, "beat {beat}");
        }
    }
}
