//! The smoothed song clock.
//!
//! The raw position comes from the audio callback: "the first frame of this
//! buffer is song time `t` and will be heard `latency` seconds after the
//! callback ran at instant `i`". Between callbacks it is extrapolated with
//! [`Instant`]. That raw value is right on average but steps by up to one
//! buffer whenever a callback lands. [`SongClock`] turns it into what notes
//! should be drawn against:
//!
//! * runs at exactly 1x real time between updates (no jitter),
//! * steers gently toward the raw value (error halves every ~0.35 s),
//! * snaps when the error is big (start, seek, device hiccup forward),
//! * never goes backwards unless explicitly [`reset`](SongClock::reset).

use std::time::Instant;

/// Error (seconds) above which the clock jumps instead of steering.
pub const SNAP_THRESHOLD: f64 = 0.100;
/// Time constant (seconds) of the drift correction.
pub const CORRECTION_TAU: f64 = 0.5;

/// One raw observation of the song position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawPosition {
    /// Song time (seconds) of the audio being heard at `at`.
    pub time: f64,
    /// When that was true.
    pub at: Instant,
    /// Whether the transport is running (false = paused / stopped).
    pub running: bool,
}

impl RawPosition {
    /// Extrapolate to `now` (only advances while running).
    pub fn at(&self, now: Instant) -> f64 {
        if self.running {
            self.time + now.saturating_duration_since(self.at).as_secs_f64()
        } else {
            self.time
        }
    }
}

/// Monotonic, jitter-free song time derived from noisy raw positions.
#[derive(Clone, Debug)]
pub struct SongClock {
    last_output: f64,
    last_instant: Option<Instant>,
}

impl Default for SongClock {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl SongClock {
    /// A clock showing `time` until the first update.
    pub fn new(time: f64) -> Self {
        Self {
            last_output: time,
            last_instant: None,
        }
    }

    /// Forget history and show `time` (seek, new song). May go backwards.
    pub fn reset(&mut self, time: f64) {
        self.last_output = time;
        self.last_instant = None;
    }

    /// The last value returned.
    pub fn last(&self) -> f64 {
        self.last_output
    }

    /// Advance to `now` given the latest raw observation and return the smoothed time.
    pub fn update(&mut self, raw: RawPosition, now: Instant) -> f64 {
        let target = raw.at(now);
        let Some(prev) = self.last_instant else {
            self.last_instant = Some(now);
            // First sample after a reset: never step back past the reset point
            // by less than the snap threshold (avoids a visible hitch).
            if (target - self.last_output).abs() > SNAP_THRESHOLD || target > self.last_output {
                self.last_output = target;
            }
            return self.last_output;
        };
        let dt = now.saturating_duration_since(prev).as_secs_f64();
        if now > prev {
            self.last_instant = Some(now);
        }
        let predicted = if raw.running {
            self.last_output + dt
        } else {
            self.last_output
        };
        let err = target - predicted;
        let out = if err > SNAP_THRESHOLD {
            target
        } else {
            let k = (dt / CORRECTION_TAU).min(1.0);
            predicted + err * k
        };
        // Monotonic: hold rather than step back (a backwards snap needs `reset`).
        self.last_output = out.max(self.last_output);
        self.last_output
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn raw(time: f64, at: Instant) -> RawPosition {
        RawPosition {
            time,
            at,
            running: true,
        }
    }

    #[test]
    fn smooths_buffer_steps_and_stays_monotonic() {
        let t0 = Instant::now();
        let mut clock = SongClock::new(0.0);
        // Callbacks every 10.7 ms with +-3 ms scheduling jitter; frames run 0.1% fast.
        let mut last = f64::MIN;
        let mut max_step_err: f64 = 0.0;
        let mut prev_out = None;
        for frame in 0..600 {
            let now = t0 + Duration::from_micros(frame * 16_667);
            let tn = now.duration_since(t0).as_secs_f64();
            let n_cb = (tn / 0.0107).floor();
            let jitter = ((n_cb * 7.0).sin()) * 0.003;
            let cb_at = n_cb * 0.0107 + jitter;
            let cb_instant = t0 + Duration::from_secs_f64(cb_at.max(0.0));
            let r = raw(n_cb * 0.0107 * 1.001, cb_instant);
            let out = clock.update(r, now);
            assert!(out >= last, "went backwards at frame {frame}");
            if let Some(p) = prev_out {
                if frame > 60 {
                    let step: f64 = out - p;
                    max_step_err = max_step_err.max((step - 0.016_667).abs());
                }
            }
            prev_out = Some(out);
            last = out;
            if frame > 300 {
                assert!(
                    (out - tn * 1.001).abs() < 0.008,
                    "frame {frame}: {out} vs {tn}"
                );
            }
        }
        // Frame-to-frame steps deviate from real time by well under a millisecond.
        assert!(max_step_err < 0.001, "step jitter {max_step_err}");
    }

    #[test]
    fn snaps_forward_and_holds_instead_of_going_back() {
        let t0 = Instant::now();
        let mut clock = SongClock::new(0.0);
        clock.update(raw(0.0, t0), t0);
        let t1 = t0 + Duration::from_millis(10);
        assert!((clock.update(raw(5.0, t1), t1) - 5.0).abs() < 1e-9);
        let t2 = t1 + Duration::from_millis(10);
        let out = clock.update(raw(1.0, t2), t2);
        assert!(out >= 5.0);
        clock.reset(1.0);
        assert!((clock.update(raw(1.0, t2), t2) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn freezes_when_paused() {
        let t0 = Instant::now();
        let mut clock = SongClock::new(0.0);
        let r = RawPosition {
            time: 2.0,
            at: t0,
            running: false,
        };
        let a = clock.update(r, t0);
        let b = clock.update(r, t0 + Duration::from_secs(1));
        assert_eq!(a, 2.0);
        assert_eq!(b, 2.0);
    }
}
