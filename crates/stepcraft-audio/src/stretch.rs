//! Offline time stretch that keeps pitch (WSOLA), for the music rate mod.
//!
//! WSOLA (waveform-similarity overlap-add, Verhelst & Roelands 1993): the
//! output is built from Hann-windowed grains laid down every `hop` frames.
//! Grain `k` is read from the input near `k * hop * rate`, nudged by up to
//! ±12 ms to the spot whose waveform best matches the natural continuation
//! of the previous grain, so overlapping grains add up in phase. Pitch stays
//! the same because the grains themselves are never resampled.
//!
//! It runs once, on the decoder thread, when a song loads at a rate other
//! than 1.0; the mixer then plays the result like any other [`Sound`]. The
//! similarity search is coarse to fine (a 4x-decimated mono copy first, then
//! the full-rate mono signal within ±4 frames), which keeps a 3-minute song
//! well under a second in a release build.

use crate::sound::Sound;

/// Grain length in seconds (~46 ms: long enough for bass, short enough that
/// drums don't smear).
const GRAIN_SECONDS: f64 = 0.046;
/// How far a grain may move to line up with the previous one.
const TOLERANCE_SECONDS: f64 = 0.012;
/// Decimation of the coarse search signal.
const DECIM: usize = 4;

impl Sound {
    /// This sound played `rate` times as fast with its pitch kept
    /// (`1.5` = 1.5x tempo, two thirds as long). `rate` is clamped to
    /// `0.25..=4.0`; `1.0` returns a copy.
    pub fn time_stretched(&self, rate: f64) -> Sound {
        let rate = rate.clamp(0.25, 4.0);
        if (rate - 1.0).abs() < 1e-6 {
            return self.clone();
        }
        let out = wsola(self.samples(), self.sample_rate(), rate);
        Sound::from_stereo(out, self.sample_rate())
    }
}

/// Interleaved-stereo WSOLA. See the module docs.
fn wsola(input: &[f32], sample_rate: u32, rate: f64) -> Vec<f32> {
    let frames = input.len() / 2;
    let sr = f64::from(sample_rate.max(1));
    // Even grain length, 50% overlap.
    let n = ((GRAIN_SECONDS * sr) as usize).max(64) & !1;
    let hop = n / 2;
    let tol = ((TOLERANCE_SECONDS * sr) as usize).max(1);
    let out_frames = ((frames as f64) / rate).ceil() as usize;
    if frames == 0 || out_frames == 0 {
        return Vec::new();
    }

    // Periodic Hann: two copies half a grain apart sum to exactly 1.
    let window: Vec<f32> = (0..n)
        .map(|i| {
            let x = std::f64::consts::PI * 2.0 * i as f64 / n as f64;
            (0.5 - 0.5 * x.cos()) as f32
        })
        .collect();

    // Mono copies for the similarity search.
    let mono: Vec<f32> = input.chunks_exact(2).map(|s| 0.5 * (s[0] + s[1])).collect();
    let coarse: Vec<f32> = mono
        .chunks(DECIM)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    let at = |sig: &[f32], i: isize| -> f32 {
        if i < 0 {
            0.0
        } else {
            sig.get(i as usize).copied().unwrap_or(0.0)
        }
    };

    let mut out = vec![0.0f32; (out_frames + n) * 2];
    let mut weight = vec![0.0f32; out_frames + n];
    // Input frame where the previous grain was read from.
    let mut prev: Option<isize> = None;
    let mut k = 0usize;
    loop {
        let out_pos = k * hop;
        if out_pos >= out_frames {
            break;
        }
        let nominal = (out_pos as f64 * rate).round() as isize;
        let src = match prev {
            None => nominal,
            Some(p) => {
                // What the previous grain would have continued with.
                let target = p + hop as isize;
                best_offset(&mono, &coarse, &at, target, nominal, tol, hop)
            }
        };
        for (j, w) in window.iter().enumerate() {
            let i = src + j as isize;
            if i >= 0 && (i as usize) < frames {
                let i = i as usize;
                let o = out_pos + j;
                out[o * 2] += input[i * 2] * w;
                out[o * 2 + 1] += input[i * 2 + 1] * w;
            }
            weight[out_pos + j] += w;
        }
        prev = Some(src);
        k += 1;
    }
    // Even out the edges (the first half grain has only one window).
    for (f, w) in weight.iter().enumerate().take(out_frames) {
        if *w > 1e-3 && (*w - 1.0).abs() > 1e-4 {
            out[f * 2] /= w;
            out[f * 2 + 1] /= w;
        }
    }
    out.truncate(out_frames * 2);
    out
}

/// The read position within `nominal ± tol` whose first half grain best
/// matches the half grain at `target` (normalised cross-correlation).
fn best_offset(
    mono: &[f32],
    coarse: &[f32],
    at: &dyn Fn(&[f32], isize) -> f32,
    target: isize,
    nominal: isize,
    tol: usize,
    len: usize,
) -> isize {
    let d = DECIM as isize;
    let score = |sig: &[f32], cand: isize, tgt: isize, n: isize, step: isize| -> f32 {
        let (mut xy, mut yy) = (0.0f32, 0.0f32);
        let mut j = 0;
        while j < n {
            let x = at(sig, tgt + j);
            let y = at(sig, cand + j);
            xy += x * y;
            yy += y * y;
            j += step;
        }
        if yy <= 1e-12 {
            0.0
        } else {
            xy / yy.sqrt()
        }
    };
    // Coarse: every 4th frame on the decimated signal.
    let lo = (nominal - tol as isize).div_euclid(d);
    let hi = (nominal + tol as isize).div_euclid(d);
    let tgt = target.div_euclid(d);
    let n = (len / DECIM) as isize;
    let mut best = nominal.div_euclid(d);
    let mut best_score = f32::MIN;
    for c in lo..=hi {
        let s = score(coarse, c, tgt, n, 1);
        if s > best_score {
            best_score = s;
            best = c;
        }
    }
    // Fine: ±DECIM frames around it on the full-rate signal.
    let centre = best * d;
    let mut best = centre;
    let mut best_score = f32::MIN;
    for c in (centre - d)..=(centre + d) {
        let s = score(mono, c, target, len as isize, 2);
        if s > best_score {
            best_score = s;
            best = c;
        }
    }
    best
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

    #[test]
    fn unit_rate_is_a_copy() {
        let s = sine(220.0, 0.1, 8_000);
        assert_eq!(s.time_stretched(1.0), s);
    }
}
