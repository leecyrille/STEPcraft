//! Offline band-limited resampler (windowed sinc, polyphase table).
//!
//! Songs are decoded up front, so quality matters more than latency here. The
//! kernel is a Blackman-windowed sinc with [`HALF_TAPS`] zero crossings on each
//! side, tabulated at [`PHASES`] sub-sample phases and linearly interpolated
//! between them. When down-sampling the cutoff is lowered to the target Nyquist
//! so nothing aliases.

use std::f64::consts::PI;

/// Zero crossings of the sinc on each side of the centre tap.
const HALF_TAPS: usize = 16;
/// Number of tabulated sub-sample phases.
const PHASES: usize = 512;

/// Resample interleaved `input` (`channels` channels) from `from_rate` to `to_rate`.
///
/// Returns a new interleaved buffer. If the rates are equal the input is copied.
pub fn resample_interleaved(
    input: &[f32],
    channels: usize,
    from_rate: u32,
    to_rate: u32,
) -> Vec<f32> {
    assert!(channels > 0, "channel count must be positive");
    if from_rate == to_rate || input.is_empty() || from_rate == 0 || to_rate == 0 {
        return input.to_vec();
    }
    let in_frames = input.len() / channels;
    let ratio = to_rate as f64 / from_rate as f64;
    let out_frames = ((in_frames as f64) * ratio).round() as usize;

    // Cutoff relative to the input Nyquist (1.0 = no lowpass beyond input Nyquist).
    let cutoff = ratio.min(1.0) * 0.95;
    // When down-sampling the kernel is stretched by 1/cutoff in input samples.
    let half_width = (HALF_TAPS as f64 / cutoff).ceil() as usize;
    let taps = 2 * half_width;

    // table[phase][k] for k in 0..taps, phase p in 0..=PHASES (extra row for interpolation).
    // Tap k sits at input offset (k - half_width + 1) relative to floor(pos);
    // its distance to the exact position is (k - half_width + 1) - frac.
    let mut table = vec![0f32; (PHASES + 1) * taps];
    for p in 0..=PHASES {
        let frac = p as f64 / PHASES as f64;
        let row = &mut table[p * taps..(p + 1) * taps];
        for (k, w) in row.iter_mut().enumerate() {
            let x = (k as f64 - half_width as f64 + 1.0) - frac;
            *w = (kernel(x, cutoff, half_width as f64)) as f32;
        }
    }

    let mut out = vec![0f32; out_frames * channels];
    let step = from_rate as f64 / to_rate as f64;
    let mut acc = vec![0f32; channels];
    for (o, out_frame) in out.chunks_exact_mut(channels).enumerate() {
        let pos = o as f64 * step;
        let base = pos.floor();
        let frac = pos - base;
        let base = base as isize;
        let pf = frac * PHASES as f64;
        let p0 = pf.floor() as usize;
        let t = (pf - p0 as f64) as f32;
        let r0 = &table[p0 * taps..(p0 + 1) * taps];
        let r1 = &table[(p0 + 1) * taps..(p0 + 2) * taps];
        acc.iter_mut().for_each(|a| *a = 0.0);
        let first = base - half_width as isize + 1;
        for k in 0..taps {
            let idx = first + k as isize;
            if idx < 0 || idx as usize >= in_frames {
                continue;
            }
            let w = r0[k] + (r1[k] - r0[k]) * t;
            let frame = &input[idx as usize * channels..idx as usize * channels + channels];
            for (a, s) in acc.iter_mut().zip(frame) {
                *a += w * s;
            }
        }
        out_frame.copy_from_slice(&acc);
    }
    out
}

/// Blackman-windowed sinc lowpass, `x` in input samples.
fn kernel(x: f64, cutoff: f64, half_width: f64) -> f64 {
    if x.abs() >= half_width {
        return 0.0;
    }
    let sinc = if x.abs() < 1e-12 {
        1.0
    } else {
        let a = PI * x * cutoff;
        a.sin() / a
    };
    // Blackman window over [-half_width, half_width].
    let n = (x + half_width) / (2.0 * half_width);
    let w = 0.42 - 0.5 * (2.0 * PI * n).cos() + 0.08 * (4.0 * PI * n).cos();
    cutoff * sinc * w
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, freq: f64, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| (2.0 * PI * freq * i as f64 / rate as f64).sin() as f32)
            .collect()
    }

    /// Amplitude of `freq` in `x` (single-bin DFT), ignoring the edges.
    fn tone_amplitude(x: &[f32], rate: u32, freq: f64) -> f64 {
        let skip = x.len() / 8;
        let body = &x[skip..x.len() - skip];
        let (mut re, mut im) = (0.0, 0.0);
        for (i, s) in body.iter().enumerate() {
            let ph = 2.0 * PI * freq * i as f64 / rate as f64;
            re += *s as f64 * ph.cos();
            im += *s as f64 * ph.sin();
        }
        2.0 * (re * re + im * im).sqrt() / body.len() as f64
    }

    #[test]
    fn length_scales_with_ratio() {
        let x = vec![0.0f32; 44_100 * 2];
        let y = resample_interleaved(&x, 2, 44_100, 48_000);
        assert_eq!(y.len(), 48_000 * 2);
    }

    #[test]
    fn identity_when_rates_match() {
        let x = sine(48_000, 440.0, 1000);
        assert_eq!(resample_interleaved(&x, 1, 48_000, 48_000), x);
    }

    #[test]
    fn upsample_preserves_tone() {
        let x = sine(44_100, 1000.0, 44_100);
        let y = resample_interleaved(&x, 1, 44_100, 48_000);
        let amp = tone_amplitude(&y, 48_000, 1000.0);
        assert!((amp - 1.0).abs() < 0.02, "amplitude {amp}");
        // Compare against an ideal 48 kHz sine sample by sample (away from the edges).
        let ideal = sine(48_000, 1000.0, y.len());
        let err = y[1000..y.len() - 1000]
            .iter()
            .zip(&ideal[1000..ideal.len() - 1000])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(err < 0.01, "max error {err}");
    }

    #[test]
    fn downsample_removes_content_above_nyquist() {
        // 30 kHz at 96 kHz cannot exist at 48 kHz and must be filtered, not aliased to 18 kHz.
        let x = sine(96_000, 30_000.0, 96_000);
        let y = resample_interleaved(&x, 1, 96_000, 48_000);
        assert!(tone_amplitude(&y, 48_000, 18_000.0) < 0.01);
        let x = sine(96_000, 1000.0, 96_000);
        let y = resample_interleaved(&x, 1, 96_000, 48_000);
        assert!((tone_amplitude(&y, 48_000, 1000.0) - 1.0).abs() < 0.02);
    }

    #[test]
    fn stereo_channels_stay_separate() {
        let frames = 4800;
        let mut x = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            x.push(0.5);
            x.push(0.0);
        }
        let y = resample_interleaved(&x, 2, 48_000, 44_100);
        for f in y.chunks_exact(2).skip(200).take(3000) {
            assert!((f[0] - 0.5).abs() < 0.01, "left {}", f[0]);
            assert!(f[1].abs() < 1e-6, "right {}", f[1]);
        }
    }
}
