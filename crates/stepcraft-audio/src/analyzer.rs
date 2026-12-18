//! A small band analyzer run on the mixed output, for music-reactive lights.
//!
//! The audio callback filters a mono mix through [`BANDS`] band-pass biquads
//! and publishes each band's mean square (and the whole mix's) per callback
//! block as `f32` bits in atomics, so readers never lock the audio thread.
//! [`MusicMeter`] turns those raw levels into smoothed, auto-levelled 0..1
//! values on the game thread.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Band centre frequencies (Hz), low to high: 8 log-spaced bands from
/// 40 Hz to 16 kHz.
pub const BANDS: [f32; 8] = [
    40.0, 94.1, 221.6, 521.4, 1_227.2, 2_888.3, 6_797.5, 16_000.0,
];

/// Band-pass Q for the spacing above (x2.35, about 1.23 octaves, per band).
const Q: f32 = 1.13;

/// Latest levels: one mean square per band, then the whole mix's.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Levels {
    /// Mean square of each band-passed signal over the last block.
    pub bands: [f32; BANDS.len()],
    /// Mean square of the mono mix over the last block.
    pub total: f32,
    /// Blocks analysed so far (changes when new levels arrive).
    pub block: u64,
}

/// Lock-free slot the callback writes and the app reads.
pub(crate) struct LevelSlot {
    values: [AtomicU32; BANDS.len() + 1],
    block: AtomicU64,
}

impl LevelSlot {
    pub fn new() -> Self {
        Self {
            values: std::array::from_fn(|_| AtomicU32::new(0)),
            block: AtomicU64::new(0),
        }
    }

    pub fn load(&self) -> Levels {
        let get = |i: usize| f32::from_bits(self.values[i].load(Ordering::Relaxed));
        Levels {
            bands: std::array::from_fn(get),
            total: get(BANDS.len()),
            block: self.block.load(Ordering::Relaxed),
        }
    }

    fn store(&self, bands: &[f32; BANDS.len()], total: f32) {
        for (slot, v) in self.values.iter().zip(bands) {
            slot.store(v.to_bits(), Ordering::Relaxed);
        }
        self.values[BANDS.len()].store(total.to_bits(), Ordering::Relaxed);
        self.block.fetch_add(1, Ordering::Relaxed);
    }
}

/// RBJ band-pass (0 dB peak gain), transposed direct form II.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn band_pass(freq: f32, q: f32, rate: f32) -> Self {
        let w = std::f32::consts::TAU * (freq / rate).min(0.45);
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: alpha / a0,
            b2: -alpha / a0,
            a1: -2.0 * w.cos() / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = -self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Callback-side analyzer state.
pub(crate) struct Analyzer {
    filters: [Biquad; BANDS.len()],
}

impl Analyzer {
    pub fn new(sample_rate: u32) -> Self {
        let rate = sample_rate.max(1) as f32;
        Self {
            filters: BANDS.map(|f| Biquad::band_pass(f, Q, rate)),
        }
    }

    /// Analyse one interleaved stereo block and publish its levels.
    pub fn process(&mut self, out: &[f32], slot: &LevelSlot) {
        let frames = out.len() / 2;
        if frames == 0 {
            return;
        }
        let mut sums = [0.0f32; BANDS.len()];
        let mut total = 0.0f32;
        for f in out.chunks_exact(2) {
            let x = 0.5 * (f[0] + f[1]);
            total += x * x;
            for (s, filt) in sums.iter_mut().zip(self.filters.iter_mut()) {
                let y = filt.run(x);
                *s += y * y;
            }
        }
        // Keep the filters finite if something upstream ever produced NaN.
        if !total.is_finite() || !sums.iter().all(|s| s.is_finite()) {
            self.filters = self.filters.map(|mut f| {
                f.z1 = 0.0;
                f.z2 = 0.0;
                f
            });
            return;
        }
        let n = frames as f32;
        slot.store(&sums.map(|s| s / n), total / n);
    }
}

/// Quietest level (dB of mean square) the meter ever scales up to.
const FLOOR_DB: f32 = -75.0;
/// dB below the running peak that reads as 0.
const RANGE_DB: f32 = 30.0;
/// Levels older than this read as silence (the stream stopped).
const STALE_S: f32 = 0.5;

/// Smoothed, auto-levelled band and overall levels (0..1) for lights:
/// each band is scaled against its own slowly falling peak, rises fast and
/// falls over about 150 ms.
#[derive(Debug, Clone)]
pub struct MusicMeter {
    bands: [f32; BANDS.len()],
    level: f32,
    peak_db: [f32; BANDS.len() + 1],
    last_block: u64,
    since_block: f32,
    seen: bool,
}

impl Default for MusicMeter {
    fn default() -> Self {
        Self {
            bands: [0.0; BANDS.len()],
            level: 0.0,
            peak_db: [FLOOR_DB + RANGE_DB; BANDS.len() + 1],
            last_block: 0,
            since_block: STALE_S,
            seen: false,
        }
    }
}

impl MusicMeter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Fold in the latest levels; `dt` is seconds since the last call.
    pub fn update(&mut self, dt: f32, levels: &Levels) {
        let dt = dt.clamp(0.0, 0.25);
        let fresh = levels.block != self.last_block;
        self.last_block = levels.block;
        if fresh {
            self.since_block = 0.0;
            self.seen = true;
        } else {
            self.since_block += dt;
        }
        let live = self.since_block < STALE_S;
        let mut step = |i: usize, ms: f32, value: &mut f32| {
            let db = 10.0 * (ms.max(0.0) + 1e-12).log10();
            let peak = &mut self.peak_db[i];
            if fresh && db > *peak {
                *peak = db;
            } else {
                *peak = (*peak - 4.0 * dt).max(FLOOR_DB + RANGE_DB);
            }
            let target = if live {
                ((db - (*peak - RANGE_DB)) / RANGE_DB)
                    .clamp(0.0, 1.0)
                    .powf(1.5)
            } else {
                0.0
            };
            let k = if target > *value {
                0.6
            } else {
                1.0 - (-dt * 7.0).exp()
            };
            *value += (target - *value) * k;
            if !value.is_finite() {
                *value = 0.0;
            }
        };
        for i in 0..BANDS.len() {
            step(i, levels.bands[i], &mut self.bands[i]);
        }
        step(BANDS.len(), levels.total, &mut self.level);
    }

    /// Band levels, low to high, 0..1.
    pub fn bands(&self) -> [f32; BANDS.len()] {
        self.bands
    }

    /// Overall loudness, 0..1.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Levels are arriving from the audio callback (false before the first
    /// block, and once blocks stop coming).
    pub fn live(&self) -> bool {
        self.seen && self.since_block < STALE_S
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(freq: f32, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let s = (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin() * 0.5;
                [s, s]
            })
            .collect()
    }

    #[test]
    fn eight_log_spaced_bands() {
        assert_eq!(BANDS.len(), 8);
        assert_eq!(BANDS[0], 40.0);
        assert_eq!(BANDS[7], 16_000.0);
        let r = BANDS[1] / BANDS[0];
        for w in BANDS.windows(2) {
            assert!((w[1] / w[0] - r).abs() < 0.01, "{w:?}");
        }
    }

    #[test]
    fn tones_land_in_their_band() {
        for (band, &freq) in BANDS.iter().enumerate() {
            let mut a = Analyzer::new(48_000);
            let slot = LevelSlot::new();
            let buf = tone(freq, 48_000, 9_600);
            a.process(&buf, &slot);
            a.process(&buf, &slot);
            let l = slot.load();
            let loudest = l
                .bands
                .iter()
                .enumerate()
                .max_by(|x, y| x.1.total_cmp(y.1))
                .unwrap()
                .0;
            assert_eq!(loudest, band, "{freq} Hz: {:?}", l.bands);
            assert!((l.total - 0.125).abs() < 0.01, "{}", l.total);
            assert_eq!(l.block, 2);
        }
    }

    #[test]
    fn silence_is_zero() {
        let mut a = Analyzer::new(44_100);
        let slot = LevelSlot::new();
        a.process(&[0.0; 512], &slot);
        assert_eq!(slot.load().total, 0.0);
        assert!(slot.load().bands.iter().all(|&b| b == 0.0));
    }

    #[test]
    fn meter_levels_and_falls_back_to_zero() {
        let mut m = MusicMeter::new();
        assert!(!m.live());
        let mut a = Analyzer::new(48_000);
        let slot = LevelSlot::new();
        let buf = tone(BANDS[0], 48_000, 2_400);
        for _ in 0..30 {
            a.process(&buf, &slot);
            m.update(1.0 / 60.0, &slot.load());
        }
        assert!(m.live());
        let b = m.bands();
        assert!(b[0] > 0.8, "{b:?}");
        assert!(b[7] < 0.5, "{b:?}");
        assert!(m.level() > 0.8, "{}", m.level());
        assert!(b
            .iter()
            .chain([m.level()].iter())
            .all(|v| (0.0..=1.0).contains(v)));
        // No new blocks: stale, then silent.
        for _ in 0..120 {
            m.update(1.0 / 60.0, &slot.load());
        }
        assert!(!m.live());
        assert!(m.bands()[0] < 0.01 && m.level() < 0.01);
    }
}
