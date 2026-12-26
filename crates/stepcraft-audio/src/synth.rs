//! Tiny procedural sounds: metronome clicks and the assist tick.

use crate::sound::Sound;

/// Length of a metronome click in seconds.
pub const CLICK_SECONDS: f64 = 0.030;

/// One sample of a click `t` seconds after it started (decaying sine burst).
#[inline]
pub fn click_sample(t: f64, freq: f64) -> f32 {
    if !(0.0..CLICK_SECONDS).contains(&t) {
        return 0.0;
    }
    let env = (-t / 0.006).exp();
    ((t * freq * std::f64::consts::TAU).sin() * env) as f32
}

/// A short "tick" one-shot (assist tick, UI blips) at `sample_rate`.
pub fn tick(sample_rate: u32, freq: f64) -> Sound {
    let frames = (CLICK_SECONDS * sample_rate as f64).ceil() as usize;
    let mut samples = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let s = click_sample(i as f64 / sample_rate as f64, freq) * 0.8;
        samples.push(s);
        samples.push(s);
    }
    Sound::from_stereo(samples, sample_rate)
}

/// Length of a hand clap in seconds.
const CLAP_SECONDS: f64 = 0.09;

/// A hand clap: a burst of noise around 1.5 kHz, loudest within its first
/// 2 ms so it marks the moment it starts.
pub fn clap(sample_rate: u32) -> Sound {
    let rate = f64::from(sample_rate);
    let frames = (CLAP_SECONDS * rate).ceil() as usize;
    // A band-pass filter (Audio EQ Cookbook, constant peak gain).
    let w = std::f64::consts::TAU * 1500.0 / rate;
    let alpha = w.sin() / (2.0 * 0.9);
    let (b0, a0, a1, a2) = (alpha, 1.0 + alpha, -2.0 * w.cos(), 1.0 - alpha);
    let (mut x, mut y) = ([0.0; 2], [0.0; 2]);
    let mut seed = 0x2545_F491u32;
    let mono: Vec<f64> = (0..frames)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let t = i as f64 / rate;
            let env = (t / 0.0005).min(1.0) * (-t / 0.014).exp();
            let noise = (f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0) * env;
            let out = (b0 * (noise - x[1]) - a1 * y[0] - a2 * y[1]) / a0;
            x = [noise, x[0]];
            y = [out, y[0]];
            out
        })
        .collect();
    let peak = mono.iter().fold(1e-9f64, |p, s| p.max(s.abs()));
    let samples = mono
        .iter()
        .flat_map(|s| [(s / peak * 0.9) as f32; 2])
        .collect();
    Sound::from_stereo(samples, sample_rate)
}

/// Metronome settings for the offset tester.
///
/// Clicks fall exactly on song-time multiples of the beat (`first_beat + k * 60 / bpm`),
/// on the same timeline that [`crate::AudioEngine::song_time`] reports, so taps can be
/// compared directly against the clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metronome {
    /// Beats per minute.
    pub bpm: f64,
    /// Accent every this many beats (0 or 1 = no accent).
    pub beats_per_bar: u32,
    /// Song time of beat 0, seconds.
    pub first_beat: f64,
    /// Linear volume 0..1.
    pub volume: f32,
}

impl Default for Metronome {
    fn default() -> Self {
        Self {
            bpm: 120.0,
            beats_per_bar: 4,
            first_beat: 0.0,
            volume: 0.8,
        }
    }
}

impl Metronome {
    /// Seconds per beat.
    pub fn period(&self) -> f64 {
        60.0 / self.bpm.max(1.0)
    }

    /// The metronome's sample at song time `t` (seconds).
    #[inline]
    pub fn sample_at(&self, t: f64) -> f32 {
        let period = self.period();
        let rel = t - self.first_beat;
        if rel < 0.0 {
            return 0.0;
        }
        let beat = (rel / period).floor();
        let since = rel - beat * period;
        let accent =
            self.beats_per_bar > 1 && (beat as i64).rem_euclid(self.beats_per_bar as i64) == 0;
        let freq = if accent { 1760.0 } else { 1320.0 };
        click_sample(since, freq) * self.volume
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clap_starts_at_once_and_dies_away() {
        for rate in [44_100, 48_000] {
            let s = clap(rate);
            let at = |t: f64| (t * f64::from(rate)) as i64;
            let peak = |a: f64, b: f64| {
                (at(a)..at(b))
                    .map(|i| s.frame(i).0.abs())
                    .fold(0.0f32, f32::max)
            };
            assert!(peak(0.0, 0.002) > 0.3, "{}", peak(0.0, 0.002));
            assert!(peak(0.0, 0.09) <= 0.9001);
            assert!(peak(0.08, 0.09) < 0.02);
        }
    }

    #[test]
    fn metronome_clicks_on_the_beat() {
        let m = Metronome {
            bpm: 120.0,
            beats_per_bar: 4,
            first_beat: 0.0,
            volume: 1.0,
        };
        // Silent just before each beat, loud just after.
        for k in 1..8 {
            let t = k as f64 * 0.5;
            assert_eq!(m.sample_at(t - 0.001), 0.0);
            let peak = (1..20)
                .map(|i| m.sample_at(t + i as f64 * 0.0001).abs())
                .fold(0.0, f32::max);
            assert!(peak > 0.3, "beat {k} peak {peak}");
        }
    }

    #[test]
    fn tick_is_short_and_bounded() {
        let s = tick(48_000, 2000.0);
        assert!(s.duration() <= CLICK_SECONDS + 0.001);
        assert!(s.samples().iter().all(|x| x.abs() <= 1.0));
    }
}
