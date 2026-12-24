//! Where sounds start: an onset-strength envelope at 1 ms steps.
//!
//! Short overlapping windows are turned into a few log-spaced bands; the
//! envelope is how much louder (in log level) the bands get across each
//! moment. A drum hit or a note start gives a sharp peak at its attack, a
//! held chord gives nothing.

use std::f32::consts::TAU;

/// Envelope samples per second.
pub const ENV_RATE: f64 = 1000.0;
/// FFT size (5.3 ms at 48 kHz: finer than anyone can hear or step).
const N: usize = 256;
/// Bands the spectrum is grouped in, as FFT bin edges (187 Hz per bin at 48 kHz).
const EDGES: [usize; 11] = [1, 2, 3, 5, 8, 12, 18, 27, 42, 65, 100];
const BANDS: usize = EDGES.len() - 1;
/// Half the distance (ms) the level rise is measured across.
const RISE: usize = 3;

/// Onset strength at each millisecond of a sound.
#[derive(Debug, Clone, Default)]
pub struct Envelope {
    values: Vec<f32>,
}

impl Envelope {
    /// Analyses a mono signal.
    pub fn new(mono: &[f32], rate: u32) -> Self {
        let levels = band_levels(mono, rate);
        let frames = levels.len() / BANDS;
        let mut raw = vec![0f32; frames];
        for b in 0..BANDS {
            // Compress against the band's own average, so a quiet hi-hat and
            // a loud bass count alike whatever the master volume.
            let mean =
                (0..frames).map(|f| levels[f * BANDS + b]).sum::<f32>() / frames.max(1) as f32;
            if mean <= 1e-9 {
                continue;
            }
            let log = |f: usize| (1.0 + 4.0 * levels[f * BANDS + b] / mean).ln();
            let end = frames.saturating_sub(RISE);
            for (f, r) in raw.iter_mut().enumerate().take(end).skip(RISE) {
                *r += (log(f + RISE) - log(f - RISE)).max(0.0);
            }
        }
        Self {
            values: level(&raw),
        }
    }

    /// Strength at `t` seconds (0 outside the sound).
    pub fn at(&self, t: f64) -> f32 {
        let x = t * ENV_RATE;
        if x < 0.0 {
            return 0.0;
        }
        let i = x as usize;
        let f = (x - i as f64) as f32;
        let v = |i: usize| self.values.get(i).copied().unwrap_or(0.0);
        v(i) * (1.0 - f) + v(i + 1) * f
    }

    /// Length in seconds.
    pub fn duration(&self) -> f64 {
        self.values.len() as f64 / ENV_RATE
    }
}

/// Takes out the slow part (the average over 0.2 s) and evens loud and quiet
/// passages (over 4 s), so no single section decides the result.
fn level(raw: &[f32]) -> Vec<f32> {
    let base = moving_average(raw, 100);
    let peaks: Vec<f32> = raw
        .iter()
        .zip(&base)
        .map(|(r, b)| (r - b).max(0.0))
        .collect();
    let square: Vec<f32> = peaks.iter().map(|p| p * p).collect();
    let power = moving_average(&square, 2000);
    let overall = square.iter().sum::<f32>() / square.len().max(1) as f32;
    peaks
        .iter()
        .zip(&power)
        // The floor keeps near-silence from being blown up to full strength.
        .map(|(p, w)| p / (w + 0.05 * overall + 1e-9).sqrt())
        .map(|v| v.min(8.0))
        .collect()
}

/// Mean over `half` samples either side.
fn moving_average(x: &[f32], half: usize) -> Vec<f32> {
    let mut sums = Vec::with_capacity(x.len() + 1);
    sums.push(0f64);
    let mut s = 0f64;
    for v in x {
        s += f64::from(*v);
        sums.push(s);
    }
    (0..x.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(x.len()));
            ((sums[b] - sums[a]) / (b - a) as f64) as f32
        })
        .collect()
}

/// Band magnitudes per millisecond, `BANDS` values per frame. Frame `f` is
/// centred on `f` ms.
fn band_levels(mono: &[f32], rate: u32) -> Vec<f32> {
    let hop = f64::from(rate) / ENV_RATE;
    let frames = (mono.len() as f64 / hop) as usize;
    let window: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (TAU * (i as f32 + 0.5) / N as f32).cos())
        .collect();
    let fft = Fft::new();
    let mut out = vec![0f32; frames * BANDS];
    let (mut re, mut im) = ([0f32; N], [0f32; N]);
    let load = |f: usize, buf: &mut [f32; N]| {
        let start = (f as f64 * hop).round() as isize - (N / 2) as isize;
        for (i, (b, w)) in buf.iter_mut().zip(&window).enumerate() {
            let s = usize::try_from(start + i as isize)
                .ok()
                .and_then(|j| mono.get(j))
                .copied()
                .unwrap_or(0.0);
            *b = s * w;
        }
    };
    // Two real frames go through each complex transform.
    for f in (0..frames).step_by(2) {
        load(f, &mut re);
        load(f + 1, &mut im);
        fft.run(&mut re, &mut im);
        for b in 0..BANDS {
            let (mut p0, mut p1) = (0f32, 0f32);
            for k in EDGES[b]..EDGES[b + 1] {
                let m = N - k;
                let (ar, ai) = (re[k] + re[m], im[k] - im[m]);
                let (br, bi) = (im[k] + im[m], re[m] - re[k]);
                p0 += ar * ar + ai * ai;
                p1 += br * br + bi * bi;
            }
            out[f * BANDS + b] = p0.sqrt();
            if f + 1 < frames {
                out[(f + 1) * BANDS + b] = p1.sqrt();
            }
        }
    }
    out
}

/// In-place radix-2 FFT of size [`N`].
struct Fft {
    cos: [f32; N / 2],
    sin: [f32; N / 2],
    swap: [usize; N],
}

impl Fft {
    fn new() -> Self {
        let angle = |i: usize| -TAU * i as f32 / N as f32;
        Self {
            cos: std::array::from_fn(|i| angle(i).cos()),
            sin: std::array::from_fn(|i| angle(i).sin()),
            swap: std::array::from_fn(|i| i.reverse_bits() >> (usize::BITS - N.trailing_zeros())),
        }
    }

    fn run(&self, re: &mut [f32; N], im: &mut [f32; N]) {
        for i in 0..N {
            let j = self.swap[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut half = 1;
        while half < N {
            let stride = N / (2 * half);
            for start in (0..N).step_by(2 * half) {
                for k in 0..half {
                    let (c, s) = (self.cos[k * stride], self.sin[k * stride]);
                    let (a, b) = (start + k, start + k + half);
                    let (tr, ti) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            half *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_finds_a_tone() {
        let fft = Fft::new();
        let mut re: [f32; N] = std::array::from_fn(|i| (TAU * 10.0 * i as f32 / N as f32).cos());
        let mut im = [0f32; N];
        fft.run(&mut re, &mut im);
        let mag = |k: usize| re[k].hypot(im[k]);
        assert!((mag(10) - N as f32 / 2.0).abs() < 0.01);
        assert!(mag(11) < 0.01 && mag(3) < 0.01);
    }

    #[test]
    fn onset_peaks_at_the_attack() {
        for rate in [44_100u32, 48_000] {
            let mut x = vec![0f32; rate as usize];
            let at = (0.5 * f64::from(rate)) as usize;
            for i in 0..(rate / 10) as usize {
                let t = i as f32 / rate as f32;
                x[at + i] = (TAU * 900.0 * t).sin() * (-t * 40.0).exp();
            }
            let env = Envelope::new(&x, rate);
            let best = (0..1000)
                .max_by(|a, b| env.values[*a].total_cmp(&env.values[*b]))
                .unwrap();
            assert!((497..=503).contains(&best), "{rate}: {best}");
        }
    }
}
