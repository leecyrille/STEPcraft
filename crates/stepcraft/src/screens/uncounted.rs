//! A press that doesn't count still answers (Lee, Dec 26: "If you are
//! ignoring inputs, you should still show the arrows pulse when you hit, and
//! it should show the timing, but just grey out with a message"; docs/SPEC.md
//! "Presses that don't count"). Songs, practice and training share it.
//!
//! It is only something to look at: the judge has seen the press before and
//! found nothing to judge, and nothing here goes back to it.

use stepcraft_gameplay::{JudgeEvent, TapJudgment, TimingWindows};
use stepcraft_render::{Color, Explosion, FontId, Frame};

use super::gameplay::{judgment_tier, word_neon, JUDGMENT_SECONDS};

/// The grey of the words and of the flash on the arrow.
pub(super) const GREY: Color = Color::rgb(0.55, 0.55, 0.58);
/// Said over the timing while nothing else on the field says so.
const MESSAGE: &str = "NOT COUNTED YET";

/// The last press that didn't count.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Uncounted {
    /// How it was timed, when there was something to time it by.
    pub timing: Option<TapJudgment>,
    /// How far off that was, seconds (negative = early).
    pub off: Option<f64>,
    /// When, on the app clock.
    at: f64,
}

impl Uncounted {
    /// A press `off` seconds from what it was timed by (negative = early).
    pub fn new(off: Option<f64>, windows: &TimingWindows, now: f64) -> Self {
        let timing = off.and_then(|o| windows.judge(o));
        Uncounted {
            timing,
            off: off.filter(|_| timing.is_some()),
            at: now,
        }
    }

    /// How solid the words are (0-1); `None` once they are gone.
    pub fn alpha(&self, now: f64) -> Option<f32> {
        let age = now - self.at;
        (0.0..JUDGMENT_SECONDS)
            .contains(&age)
            .then(|| ((JUDGMENT_SECONDS - age) / 0.2).clamp(0.0, 1.0) as f32)
    }

    /// The flash on its arrow, without the colours.
    pub fn explosion(&self) -> Explosion {
        Explosion {
            tier: self.timing.map_or(0, judgment_tier),
            age: 0.0,
            bright: false,
            grey: true,
        }
    }

    /// Draws the timing with its middle at `at`, letters `px` high, and the
    /// message over it (`message`: unless the field says it already).
    pub fn draw(
        &self,
        frame: &mut Frame<'_>,
        font: FontId,
        at: [f32; 2],
        px: f32,
        message: bool,
        now: f64,
    ) {
        let Some(a) = self.alpha(now) else {
            return;
        };
        let grey = |px: f32, spacing: f32| grey_neon(px, spacing, a);
        if let Some(j) = self.timing {
            grey(px, 3.0).draw(frame, font, &j.label().to_uppercase(), at);
        }
        if message {
            let over = [at[0], at[1] - px * 0.9];
            grey(px * 0.46, 1.5).draw(frame, font, MESSAGE, over);
        }
    }
}

fn grey_neon(px: f32, spacing: f32, a: f32) -> crate::ui::Neon {
    crate::ui::Neon {
        color: GREY.lerp(Color::WHITE, 0.35).with_alpha(a),
        ..word_neon(px, spacing, GREY, a)
    }
}

/// Whether a press on `column` that gave `events` did anything: it was a
/// step, or it set off a mine.
pub(super) fn counted(events: &[JudgeEvent], column: u8) -> bool {
    events.iter().any(|e| match *e {
        JudgeEvent::Tap {
            column: c,
            judgment,
            ..
        } => c == column && judgment != TapJudgment::Miss,
        JudgeEvent::Mine { column: c, hit, .. } => c == column && hit,
        _ => false,
    })
}

/// The nearest of `times` to `t`, as `t` minus it, if within `window`.
pub(super) fn nearest(times: impl Iterator<Item = f64>, t: f64, window: f64) -> Option<f64> {
    times
        .map(|n| t - n)
        .filter(|o| o.abs() <= window)
        .min_by(|a, b| a.abs().total_cmp(&b.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timed_by_the_nearest() {
        let times = [1.0, 1.5, 2.0];
        let near = |t| nearest(times.into_iter(), t, 0.18);
        assert!((near(1.45).unwrap() + 0.05).abs() < 1e-9);
        assert!((near(2.1).unwrap() - 0.1).abs() < 1e-9);
        assert_eq!(near(1.25), None);
    }

    #[test]
    fn a_press_far_from_everything_has_no_timing() {
        let w = TimingWindows::ITG;
        assert_eq!(
            Uncounted::new(Some(0.01), &w, 0.0).timing,
            Some(TapJudgment::Marvelous)
        );
        assert_eq!(Uncounted::new(Some(0.5), &w, 0.0).timing, None);
        assert_eq!(Uncounted::new(None, &w, 0.0).timing, None);
        assert!(Uncounted::new(None, &w, 0.0).explosion().grey);
    }

    #[test]
    fn only_a_step_or_a_mine_on_its_own_arrow_counts() {
        let tap = |column, judgment| JudgeEvent::Tap {
            time: 1.0,
            column,
            row: 0,
            judgment,
            offset: 0.0,
        };
        assert!(counted(&[tap(2, TapJudgment::Boo)], 2));
        assert!(!counted(&[tap(1, TapJudgment::Boo)], 2));
        // Another step went by missed at the same moment.
        assert!(!counted(&[tap(2, TapJudgment::Miss)], 2));
        let mine = |hit| JudgeEvent::Mine {
            time: 1.0,
            column: 2,
            row: 0,
            hit,
        };
        assert!(counted(&[mine(true)], 2) && !counted(&[mine(false)], 2));
    }
}
