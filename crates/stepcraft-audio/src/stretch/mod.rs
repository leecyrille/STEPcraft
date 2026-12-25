//! Offline time stretch that keeps pitch, for the song speed.
//!
//! The song is cut into overlapping frames, laid down closer together or
//! further apart than they were, and each frame's spectrum is turned so that
//! its notes carry on smoothly from the frame before (a phase vocoder, see
//! [`vocoder`]). Notes, chords and voices come out clean, where splicing bits
//! of the waveform (WSOLA, as this did at first) made them rough: no single
//! splice fits every note of a chord (Lee, Dec 25: "a little rough playing
//! slow").
//!
//! Low notes need long frames to be told apart and drum hits short ones to
//! stay sharp, so the song is done in two bands, each with its own length.
//!
//! Drum hits need more care: spread over frames that move apart, a hit
//! smears. So the song's attacks are found first ([`attacks`]) and the time
//! map ([`TimeMap`]) runs at normal speed through each one, making up the
//! time between them. That also keeps every attack where the steps expect it.
//!
//! It runs once, on the decoder thread, when a song loads at a speed other
//! than 1.0; the mixer then plays the result like any other [`Sound`].

mod vocoder;

use crate::sound::Sound;
use vocoder::{vocode, Band};

/// The time map runs at normal speed this long before and after an attack.
const HOLD_SECONDS: f64 = 0.035;
/// Attacks closer together than this count as one.
const ATTACK_GAP_SECONDS: f64 = 0.050;
/// Block length of the attack detector.
const ATTACK_BLOCK_SECONDS: f64 = 0.004;
/// How many times louder (in energy, highs weighted) than the moment before
/// an attack is.
const ATTACK_RISE: f32 = 2.5;
/// An attack is at least this loud next to the song's average (in energy).
const ATTACK_LOUDNESS: f32 = 0.2;

/// Frames where drum hits and other sharp attacks start.
fn attacks(mono: &[f32], sample_rate: f64) -> Vec<usize> {
    let block = ((ATTACK_BLOCK_SECONDS * sample_rate) as usize).max(1);
    // The difference signal weights the highs, where attacks stand out.
    let energy: Vec<f32> = mono
        .chunks(block)
        .map(|c| c.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>() / block as f32)
        .collect();
    let mean = energy.iter().sum::<f32>() / energy.len().max(1) as f32;
    let floor = mean * 0.05 + 1e-10;
    // Against the ~20 ms before, skipping none: a hit rises within a block.
    let rise = |i: usize| {
        let before = &energy[i.saturating_sub(5)..i];
        let base = before.iter().sum::<f32>() / before.len().max(1) as f32;
        energy[i] / (base + floor)
    };
    let gap = (ATTACK_GAP_SECONDS / ATTACK_BLOCK_SECONDS) as usize;
    let mut out: Vec<usize> = Vec::new();
    let mut last: Option<usize> = None;
    for (i, &e) in energy.iter().enumerate().skip(1) {
        if e > mean * ATTACK_LOUDNESS && rise(i) > ATTACK_RISE && last.is_none_or(|l| i >= l + gap)
        {
            out.push(i * block);
            last = Some(i);
        }
    }
    out
}

/// Which input frame each output frame plays: straight lines between the
/// points, at normal speed around every attack.
struct TimeMap {
    /// (output frame, input frame), both rising.
    points: Vec<(f64, f64)>,
    rate: f64,
}

impl TimeMap {
    fn new(attacks: &[usize], frames: usize, sample_rate: f64, rate: f64) -> Self {
        let hold = HOLD_SECONDS * sample_rate;
        // The shorter of the two distances to a neighbour, before and after
        // the stretch, leaves some of the way between them to stretch.
        let near = |a: usize, b: usize| b.abs_diff(a) as f64 * (1.0 / rate).min(1.0) * 0.4;
        let mut points = vec![(0.0, 0.0)];
        for (i, &a) in attacks.iter().enumerate() {
            let before = i.checked_sub(1).map_or(0, |j| attacks[j]);
            let after = attacks.get(i + 1).copied().unwrap_or(frames);
            let (l, r) = (hold.min(near(before, a)), hold.min(near(a, after)));
            let (x, y) = (a as f64 / rate, a as f64);
            points.push((x - l, y - l));
            points.push((x + r, y + r));
        }
        points.push((frames as f64 / rate, frames as f64));
        TimeMap { points, rate }
    }

    /// The input frame for output frame `t` (rising over the calls: `seg`
    /// remembers the place).
    fn at(&self, t: f64, seg: &mut usize) -> f64 {
        if t < 0.0 {
            return t * self.rate;
        }
        while *seg + 2 < self.points.len() && self.points[*seg + 1].0 <= t {
            *seg += 1;
        }
        let ((x0, y0), (x1, y1)) = (self.points[*seg], self.points[*seg + 1]);
        if x1 - x0 < 1e-9 {
            return y1;
        }
        y0 + (t - x0) * (y1 - y0) / (x1 - x0)
    }
}

impl Sound {
    /// This sound played `rate` times as fast with its pitch kept
    /// (`1.5` = 1.5x tempo, two thirds as long). `rate` is clamped to
    /// `0.25..=4.0`; `1.0` returns a copy.
    pub fn time_stretched(&self, rate: f64) -> Sound {
        let rate = rate.clamp(0.25, 4.0);
        if (rate - 1.0).abs() < 1e-6 {
            return self.clone();
        }
        let input = self.samples();
        let sr = f64::from(self.sample_rate().max(1));
        let mono: Vec<f32> = input.chunks_exact(2).map(|s| 0.5 * (s[0] + s[1])).collect();
        let hits = attacks(&mono, sr);
        let map = TimeMap::new(&hits, mono.len(), sr, rate);
        let frames = (mono.len() as f64 / rate).ceil() as usize;
        drop(mono);
        let (mut out, high) = std::thread::scope(|s| {
            let low = s.spawn(|| vocode(input, sr, &map, &hits, frames, Band::Low));
            let high = vocode(input, sr, &map, &hits, frames, Band::High);
            (low.join(), high)
        });
        let out = match &mut out {
            Ok(low) => {
                for (o, h) in low.iter_mut().zip(&high) {
                    *o += h;
                }
                std::mem::take(low)
            }
            Err(_) => high,
        };
        Sound::from_stereo(out, self.sample_rate())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, seconds: f32, rate: u32) -> Sound {
        let n = (seconds * rate as f32) as usize;
        let mut s = Vec::with_capacity(n * 2);
        for i in 0..n {
            let v = (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin() * 0.5;
            s.push(v);
            s.push(v);
        }
        Sound::from_stereo(s, rate)
    }

    /// Frequency from upward zero crossings over the middle of the sound.
    fn pitch(s: &Sound) -> f32 {
        let l: Vec<f32> = s.samples().iter().step_by(2).copied().collect();
        let (a, b) = (l.len() / 5, l.len() * 4 / 5);
        let ups = (a..b - 1)
            .filter(|&i| l[i] <= 0.0 && l[i + 1] > 0.0)
            .count();
        ups as f32 / ((b - a) as f32 / s.sample_rate() as f32)
    }

    #[test]
    fn keeps_pitch_changes_length() {
        let s = sine(440.0, 0.6, 16_000);
        for rate in [0.5, 0.8, 1.5, 2.0] {
            let t = s.time_stretched(rate);
            let want = (s.frames() as f64 / rate).ceil() as usize;
            assert_eq!(t.frames(), want, "length at {rate}");
            let p = pitch(&t);
            assert!((p - 440.0).abs() < 8.0, "pitch {p} at rate {rate}");
            // No dropouts or blow-ups: the level stays near the sine's.
            let mid = &t.samples()[t.samples().len() / 4..t.samples().len() * 3 / 4];
            let peak = mid.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!((0.4..0.6).contains(&peak), "peak {peak} at rate {rate}");
        }
    }

    /// Clicks (short decaying bursts) over a quiet tone.
    fn clicks(at: &[f64], seconds: f64, rate: u32) -> Sound {
        let sr = f64::from(rate);
        let mut s = vec![0.0f32; (seconds * sr) as usize * 2];
        for (i, f) in s.chunks_exact_mut(2).enumerate() {
            let t = i as f64 / sr;
            let mut v = 0.05 * (std::f64::consts::TAU * 220.0 * t).sin();
            for a in at {
                let d = t - a;
                if (0.0..0.03).contains(&d) {
                    v += 0.8 * (-d * 200.0).exp() * (std::f64::consts::TAU * 1800.0 * d).cos();
                }
            }
            f.fill(v as f32);
        }
        Sound::from_stereo(s, rate)
    }

    #[test]
    fn drum_hits_stay_single_and_on_time() {
        // Sixteenths at 150 BPM, off the grain grid.
        let hits: Vec<f64> = (0..30).map(|i| 0.217 + f64::from(i) * 0.1).collect();
        let s = clicks(&hits, 3.5, 48_000);
        for rate in [0.6, 0.8, 0.95, 1.5] {
            let t = s.time_stretched(rate);
            let l: Vec<f32> = t.samples().iter().step_by(2).copied().collect();
            // Every rise over half the hit's height that isn't its own ring.
            let mut found: Vec<f64> = Vec::new();
            for (i, v) in l.iter().enumerate() {
                let x = i as f64 / 48_000.0;
                if v.abs() > 0.3 && found.last().is_none_or(|f| x - f > 0.008) {
                    found.push(x);
                }
            }
            assert_eq!(found.len(), hits.len(), "hits at {rate}: {found:?}");
            for (f, h) in found.iter().zip(&hits) {
                assert!(
                    (f - h / rate).abs() < 0.005,
                    "{f} vs {} at {rate}",
                    h / rate
                );
            }
        }
    }

    #[test]
    fn unit_rate_is_a_copy() {
        let s = sine(220.0, 0.1, 8_000);
        assert_eq!(s.time_stretched(1.0), s);
    }
}
