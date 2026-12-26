//! How fast a player can go at one thing.
//!
//! The *limit* is the same as on the player profile: the steps a second at
//! which 6% are lost ([`crate::abilities::LOST`]). It is kept as a
//! probability for each speed, so a few bars at a well-chosen speed say a
//! lot: the assessment asks at the speed it is least sure about.

use crate::abilities::LOST;

/// Speeds, as log2 of steps a second, in sixteenths of a doubling.
const FROM: f64 = -1.0;
const STEP: f64 = 1.0 / 16.0;
const N: usize = 82;
/// How quickly steps go past the limit (log odds a doubling).
const SLOPE: f64 = 4.5;
/// Steps lost for no reason, and hit by luck.
pub(super) const LAPSE: f64 = 0.015;
const LUCK: f64 = 0.08;
/// Steps in one phrase go wrong together: they count for this share.
const TOGETHER: f64 = 0.5;
/// Tries that go wrong for another reason than the speed.
const STUMBLE: f64 = 0.07;

#[derive(Debug, Clone, PartialEq)]
pub struct Belief {
    p: Vec<f64>,
    /// Steps seen in training.
    pub seen: u32,
}

fn x(i: usize) -> f64 {
    FROM + STEP * i as f64
}

/// The share of steps lost at `speed` with this limit.
pub fn lost_at(speed: f64, limit: f64) -> f64 {
    let at = (LOST / (1.0 - LOST)).ln();
    let z = at + SLOPE * (speed.max(0.05).log2() - limit.log2());
    let p = 1.0 / (1.0 + (-z).exp());
    LAPSE + (1.0 - LAPSE - LUCK) * p
}

impl Belief {
    /// Around `limit` steps a second, give or take `sd` doublings.
    pub fn around(limit: f64, sd: f64) -> Self {
        let m = limit.clamp(0.5, 16.0).log2();
        let sd = sd.max(0.05);
        let mut b = Belief {
            p: (0..N)
                .map(|i| (-0.5 * ((x(i) - m) / sd).powi(2)).exp() + 1e-6)
                .collect(),
            seen: 0,
        };
        b.normalize();
        b
    }

    fn normalize(&mut self) {
        let sum: f64 = self.p.iter().sum();
        self.p.iter_mut().for_each(|p| *p /= sum);
    }

    /// `n` steps at `speed`, `lost` of them lost.
    pub fn observe(&mut self, speed: f64, n: u32, lost: u32) {
        if n == 0 || speed <= 0.0 {
            return;
        }
        let (n, lost) = (f64::from(n), f64::from(lost.min(n)));
        let logs: Vec<f64> = (0..N)
            .map(|i| {
                let q = lost_at(speed, x(i).exp2());
                TOGETHER * (lost * q.ln() + (n - lost) * (1.0 - q).ln())
            })
            .collect();
        let top = logs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        for (p, l) in self.p.iter_mut().zip(&logs) {
            *p *= (l - top).exp();
        }
        self.normalize();
        self.seen += n as u32;
    }

    /// [`observe`](Self::observe) for a test: the stretch may also have been
    /// a stumble that says nothing, so one bad try never rules anything out.
    /// Returns how well it fits what was believed (log likelihood).
    /// `also`: the share lost for a reason already known.
    pub fn try_at(&mut self, speed: f64, n: u32, lost: u32, also: f64) -> f64 {
        if n == 0 || speed <= 0.0 {
            return 0.0;
        }
        let lost = lost.min(n);
        let ways: f64 = (1..=lost)
            .map(|k| (f64::from(n - lost + k) / f64::from(k)).ln())
            .sum();
        let (all, bad) = (f64::from(n), f64::from(lost));
        let any = STUMBLE * (1.0 / (all + 1.0)).powf(TOGETHER);
        let fits: Vec<f64> = (0..N)
            .map(|i| {
                let q = 1.0 - (1.0 - lost_at(speed, x(i).exp2())) * (1.0 - also);
                let l = ways + bad * q.ln() + (all - bad) * (1.0 - q).ln();
                (1.0 - STUMBLE) * (TOGETHER * l).exp() + any
            })
            .collect();
        let whole: f64 = self.p.iter().zip(&fits).map(|(p, f)| p * f).sum();
        self.p.iter_mut().zip(&fits).for_each(|(p, f)| *p *= f);
        self.normalize();
        self.seen += n;
        whole.max(1e-12).ln()
    }

    fn mean(&self) -> f64 {
        self.p.iter().enumerate().map(|(i, p)| p * x(i)).sum()
    }

    /// Steps a second.
    pub fn limit(&self) -> f64 {
        self.mean().exp2()
    }

    /// How unsure it is, in doublings.
    pub fn sd(&self) -> f64 {
        let m = self.mean();
        self.p
            .iter()
            .enumerate()
            .map(|(i, p)| p * (x(i) - m).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    /// The speed that says most next: a little past the limit, where some
    /// steps go and most don't.
    pub fn ask(&self) -> f64 {
        (self.mean() + 0.35).exp2()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_is_where_six_percent_goes() {
        let p = lost_at(6.0, 6.0);
        assert!((p - 0.07).abs() < 0.015, "{p}");
        assert!(lost_at(3.0, 6.0) < 0.03);
        assert!(lost_at(12.0, 6.0) > 0.75);
    }

    #[test]
    fn a_few_phrases_find_the_limit() {
        for limit in [2.0, 3.5, 6.0, 9.0] {
            let mut b = Belief::around(4.0, 0.9);
            let before = b.sd();
            for _ in 0..6 {
                let speed = b.ask();
                let lost = (32.0 * lost_at(speed, limit)).round() as u32;
                b.observe(speed, 32, lost);
            }
            let off = (b.limit() / limit).log2().abs();
            assert!(off < 0.25, "{limit}: {} ({})", b.limit(), b.sd());
            assert!(b.sd() < 0.2 && b.sd() < before);
        }
    }

    #[test]
    fn hitting_everything_slowly_says_little() {
        let mut b = Belief::around(4.0, 0.6);
        b.observe(1.5, 32, 0);
        assert!((b.limit() / 4.0).log2().abs() < 0.15, "{}", b.limit());
        b.observe(8.0, 32, 0);
        assert!(b.limit() > 6.5, "{}", b.limit());
    }
}
