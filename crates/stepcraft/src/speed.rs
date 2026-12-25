//! Song speed (Lee, Dec 25: "modify actual speed [of the] song, to help
//! train"): the numbers behind the Modifiers row, the pause card and the
//! "Slow down" fail option. The audio side is `stepcraft_audio`'s stretch.

use stepcraft_config::mods::MUSIC_RATE_RANGE;

/// Songs as they are.
pub const NORMAL: f64 = 1.0;
/// One press of Left/Right.
const STEP: f64 = 0.05;
/// How much "Slow down" takes off, each time.
const SLOW_DOWN: f64 = 0.20;

fn limits() -> (f64, f64) {
    (
        f64::from(*MUSIC_RATE_RANGE.start()),
        f64::from(*MUSIC_RATE_RANGE.end()),
    )
}

/// Whole percents, so sums of steps stay exact.
fn round(speed: f64) -> f64 {
    (speed * 100.0).round() / 100.0
}

/// `speed` as the game plays it.
pub fn tidy(speed: f64) -> f64 {
    let (lo, hi) = limits();
    round(speed).clamp(lo, hi)
}

pub fn is_normal(speed: f64) -> bool {
    (speed - NORMAL).abs() < 1e-6
}

/// The next speed up (`dir` 1) or down (-1): 5% steps from 50% to 200%.
pub fn step(speed: f64, dir: i32) -> f64 {
    tidy(((speed / STEP).round() + f64::from(dir)) * STEP)
}

/// The speed "Slow down" goes to from `speed`: 20% (of the normal speed)
/// less, no lower than 50%. `None` at the bottom.
pub fn slower(speed: f64) -> Option<f64> {
    let next = tidy(speed - SLOW_DOWN);
    (next < speed - 1e-6).then_some(next)
}

/// "85%".
pub fn label(speed: f64) -> String {
    format!("{:.0}%", speed * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_of_five_percent() {
        let mut s = NORMAL;
        for want in [0.95, 0.9, 0.85, 0.8] {
            s = step(s, -1);
            assert_eq!(s, want);
        }
        assert_eq!(step(0.5, -1), 0.5);
        assert_eq!(step(2.0, 1), 2.0);
        assert!(is_normal(step(0.95, 1)));
        assert_eq!(label(0.85), "85%");
    }

    #[test]
    fn slowing_down_stops_at_half_speed() {
        assert_eq!(slower(1.0), Some(0.8));
        assert_eq!(slower(0.8), Some(0.6));
        assert_eq!(slower(0.6), Some(0.5));
        assert_eq!(slower(0.5), None);
    }
}
