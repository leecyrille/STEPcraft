//! Monotonic microsecond timestamps.
//!
//! [`Timestamp`] is a plain value (microseconds since some backend-defined
//! epoch), so all the timing logic in this crate is testable with made-up
//! numbers. [`MonotonicClock`] produces real ones from [`std::time::Instant`].

use std::fmt;
use std::ops::{Add, Sub};
use std::time::{Duration, Instant};

/// A point on a monotonic clock, in microseconds since the clock's epoch.
///
/// All timestamps compared with each other must come from the same clock
/// (e.g. one backend). Arithmetic saturates instead of wrapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(u64);

impl Timestamp {
    /// The clock's epoch.
    pub const ZERO: Timestamp = Timestamp(0);

    pub const fn from_micros(us: u64) -> Self {
        Timestamp(us)
    }

    pub const fn from_millis(ms: u64) -> Self {
        Timestamp(ms.saturating_mul(1000))
    }

    /// From nanoseconds (SDL event timestamps are in ns), truncating.
    pub const fn from_nanos(ns: u64) -> Self {
        Timestamp(ns / 1000)
    }

    pub const fn as_micros(self) -> u64 {
        self.0
    }

    /// Time elapsed from `earlier` to `self`, zero if `earlier` is later.
    pub fn saturating_since(self, earlier: Timestamp) -> Duration {
        Duration::from_micros(self.0.saturating_sub(earlier.0))
    }
}

impl Add<Duration> for Timestamp {
    type Output = Timestamp;
    fn add(self, d: Duration) -> Timestamp {
        let us = u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
        Timestamp(self.0.saturating_add(us))
    }
}

impl Sub<Duration> for Timestamp {
    type Output = Timestamp;
    fn sub(self, d: Duration) -> Timestamp {
        let us = u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
        Timestamp(self.0.saturating_sub(us))
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:06}s", self.0 / 1_000_000, self.0 % 1_000_000)
    }
}

/// A real monotonic clock whose epoch is the moment it was created.
#[derive(Debug, Clone, Copy)]
pub struct MonotonicClock {
    epoch: Instant,
}

impl MonotonicClock {
    pub fn new() -> Self {
        MonotonicClock {
            epoch: Instant::now(),
        }
    }

    /// A clock with an explicit epoch, e.g. shared with the audio clock.
    pub fn with_epoch(epoch: Instant) -> Self {
        MonotonicClock { epoch }
    }

    pub fn epoch(&self) -> Instant {
        self.epoch
    }

    pub fn now(&self) -> Timestamp {
        self.at(Instant::now())
    }

    /// Converts an `Instant` to this clock (zero if before the epoch).
    pub fn at(&self, instant: Instant) -> Timestamp {
        let us = instant.saturating_duration_since(self.epoch).as_micros();
        Timestamp(u64::try_from(us).unwrap_or(u64::MAX))
    }
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_saturates() {
        let t = Timestamp::from_millis(5);
        assert_eq!(t.as_micros(), 5000);
        assert_eq!((t + Duration::from_millis(1)).as_micros(), 6000);
        assert_eq!((t - Duration::from_secs(1)), Timestamp::ZERO);
        assert_eq!(
            t.saturating_since(Timestamp::from_millis(9)),
            Duration::ZERO
        );
        assert_eq!(
            Timestamp::from_millis(9).saturating_since(t),
            Duration::from_millis(4)
        );
        assert_eq!(Timestamp::from_nanos(1_999), Timestamp::from_micros(1));
        assert_eq!(Timestamp::from_micros(1_500_042).to_string(), "1.500042s");
    }

    #[test]
    fn clock_is_monotonic() {
        let c = MonotonicClock::new();
        let a = c.now();
        let b = c.now();
        assert!(b >= a);
        assert_eq!(c.at(c.epoch()), Timestamp::ZERO);
    }
}
