//! Offline time stretch that keeps pitch (WSOLA), for the music rate mod.
//!
//! WSOLA (waveform-similarity overlap-add, Verhelst & Roelands 1993): the
//! output is built from Hann-windowed grains laid down every `hop` frames.
//! The grain centred on output frame `t` is read from the input around the
//! frame the time map gives for `t`, nudged by up to ±12 ms to the spot whose
//! waveform best matches the natural continuation of the previous grain, so
//! overlapping grains add up in phase. Pitch stays the same because the
//! grains themselves are never resampled.
//!
//! Drum hits need more care: when a slowed song repeats a bit of sound, a
//! kick or snare inside that bit is heard twice. So the song's attacks are
//! found first ([`attacks`]) and the time map ([`TimeMap`]) runs at normal
//! speed through each one, making up the time between them. That also keeps
//! every attack within ±4 ms of where the steps expect it.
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
/// The time map runs at normal speed this long before and after an attack:
/// half a grain each way, so no grain that touches it is out of step.
const HOLD_SECONDS: f64 = 0.024;
/// How far an attack may move to line up with the sound before it.
const ATTACK_TOLERANCE_SECONDS: f64 = 0.004;
/// Attacks closer together than this count as one.
const ATTACK_GAP_SECONDS: f64 = 0.050;
/// Block length of the attack detector.
const ATTACK_BLOCK_SECONDS: f64 = 0.004;
/// How many times louder (in energy, highs weighted) than the moment before
/// an attack is.
const ATTACK_RISE: f32 = 4.0;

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
        if e > mean * 0.5 && rise(i) > ATTACK_RISE && last.is_none_or(|l| i >= l + gap) {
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
    /// Output ranges at normal speed, in order.
    holds: Vec<(f64, f64)>,
}

impl TimeMap {
    fn new(attacks: &[usize], frames: usize, sample_rate: f64, rate: f64) -> Self {
        let hold = HOLD_SECONDS * sample_rate;
        // The shorter of the two distances to a neighbour, before and after
        // the stretch, leaves some of the way between them to stretch.
        let near = |a: usize, b: usize| b.abs_diff(a) as f64 * (1.0 / rate).min(1.0) * 0.4;
        let mut points = vec![(0.0, 0.0)];
        let mut holds = Vec::with_capacity(attacks.len());
        for (i, &a) in attacks.iter().enumerate() {
            let before = i.checked_sub(1).map_or(0, |j| attacks[j]);
            let after = attacks.get(i + 1).copied().unwrap_or(frames);
            let (l, r) = (hold.min(near(before, a)), hold.min(near(a, after)));
            let (x, y) = (a as f64 / rate, a as f64);
            points.push((x - l, y - l));
            points.push((x + r, y + r));
            holds.push((x - l, x + r));
        }
        points.push((frames as f64 / rate, frames as f64));
        TimeMap { points, holds }
    }

    /// The input frame for output frame `t` (rising over the calls: `seg`
    /// remembers the place).
    fn at(&self, t: f64, seg: &mut usize) -> f64 {
        while *seg + 2 < self.points.len() && self.points[*seg + 1].0 <= t {
            *seg += 1;
        }
        let ((x0, y0), (x1, y1)) = (self.points[*seg], self.points[*seg + 1]);
        if x1 - x0 < 1e-9 {
            return y1;
        }
        y0 + (t - x0) * (y1 - y0) / (x1 - x0)
    }

    /// The attack whose normal-speed range holds output frame `t`.
    fn hold(&self, t: f64) -> Option<usize> {
        let i = self.holds.partition_point(|h| h.1 < t);
        (self.holds.get(i)?.0 <= t).then_some(i)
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
    let attack_tol = ((ATTACK_TOLERANCE_SECONDS * sr) as usize).max(1);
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
    // The attack the previous grain was held on.
    let mut held: Option<usize> = None;
    let map = TimeMap::new(&attacks(&mono, sr), frames, sr, rate);
    let mut seg = 0;
    let mut k = 0usize;
    loop {
        let out_pos = k * hop;
        if out_pos >= out_frames {
            break;
        }
        // The grain's middle, its loudest part, goes where the map says.
        let mid = (out_pos + hop) as f64;
        let nominal = map.at(mid, &mut seg).round() as isize - hop as isize;
        let hold = map.hold(mid);
        let src = match prev {
            None => nominal,
            Some(p) => {
                // What the previous grain would have continued with.
                let target = p + hop as isize;
                if hold.is_some() && hold == held {
                    // Through an attack the sound just carries on.
                    target
                } else {
                    let tol = if hold.is_some() { attack_tol } else { tol };
                    best_offset(&mono, &coarse, &at, target, nominal, tol, hop)
                }
            }
        };
        held = hold;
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
