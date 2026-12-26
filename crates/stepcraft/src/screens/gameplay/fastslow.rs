//! FAST / SLOW over the judgment word (docs/SPEC.md "In-game HUD"): which
//! way a step missed its moment. A lean that every step shares is left out:
//! it nearly always comes from the screen's or the sound's delay, and being
//! told SLOW on every step for it helps nobody. The 1P panel's average still
//! shows it.

use stepcraft_config::FastSlow;
use stepcraft_gameplay::TapJudgment;
use stepcraft_render::{Color, FontId, Frame};

use super::word_neon;
use crate::moments::{STEADY_MAX_MS, STEADY_MIN_HITS};

/// The lean is the median of this many of the latest hits.
const RECENT: usize = 40;
/// A smaller lean than this (ms) is taken as none.
const LEAN_MIN_MS: f32 = 10.0;
/// It is only steady when this share of those hits is on its side. Scattered
/// steps drift past the minimum by chance, but not nearly all to one side.
const LEAN_SHARE: f32 = 0.75;
/// Lit apart from each other for colour-blind eyes too.
const FAST: Color = Color::rgb(0.25, 0.62, 1.0);
const SLOW: Color = Color::rgb(1.0, 0.55, 0.12);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Fast,
    Slow,
}

/// How far off all the recent hits are together (ms, negative = early); 0
/// when that is little, they are scattered or there are too few to tell.
fn lean(offsets: &[f32]) -> f32 {
    if offsets.len() < STEADY_MIN_HITS {
        return 0.0;
    }
    let mut recent = offsets[offsets.len().saturating_sub(RECENT)..].to_vec();
    recent.sort_by(f32::total_cmp);
    let mid = recent[recent.len() / 2];
    let with = recent.iter().filter(|o| **o * mid > 0.0).count();
    if mid.abs() < LEAN_MIN_MS || (with as f32) < LEAN_SHARE * recent.len() as f32 {
        return 0.0;
    }
    let most = STEADY_MAX_MS as f32;
    mid.clamp(-most, most)
}

/// The side the newest of `offsets` (real ms, negative = early) fell on.
/// `None` within `marvelous` ms of the beat, or of where the player's steps
/// have been landing.
pub(super) fn side(offsets: &[f32], marvelous: f32) -> Option<Side> {
    let last = *offsets.last()?;
    let own = last - lean(offsets);
    if last > marvelous && own > marvelous {
        Some(Side::Slow)
    } else if last < -marvelous && own < -marvelous {
        Some(Side::Fast)
    } else {
        None
    }
}

/// Whether the setting wants a side shown with this judgment.
pub(super) fn wanted(setting: FastSlow, j: TapJudgment) -> bool {
    match setting {
        FastSlow::Perfect => !matches!(j, TapJudgment::Marvelous | TapJudgment::Miss),
        FastSlow::Great => !matches!(j, TapJudgment::Miss) && !j.at_least(TapJudgment::Perfect),
        FastSlow::Hidden => false,
    }
}

fn px(big: bool) -> f32 {
    if big {
        24.0
    } else {
        20.0
    }
}

/// Draws the word over a judgment word whose line starts at `top`: FAST left
/// of the middle, SLOW right of it, so the place alone tells them apart.
pub(super) fn draw(
    frame: &mut Frame<'_>,
    font: FontId,
    side: Side,
    [cx, top]: [f32; 2],
    big: bool,
    alpha: f32,
) {
    let px = px(big);
    let (word, light, x) = match side {
        Side::Fast => ("FAST", FAST, cx - px * 3.2),
        Side::Slow => ("SLOW", SLOW, cx + px * 3.2),
    };
    word_neon(px, 2.0, light, alpha).draw(frame, font, word, [x, top - 10.0]);
}

/// Get the letters ready while the song loads.
pub(super) fn warm(frame: &mut Frame<'_>, font: FontId, big: bool) {
    word_neon(px(big), 0.0, Color::WHITE, 1.0).warm(frame, font, "FASTLOW");
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: f32 = 24.0;

    /// `n` hits around `mid`, then `last`.
    fn hits(n: usize, mid: f32, last: f32) -> Vec<f32> {
        let mut v: Vec<f32> = (0..n).map(|i| mid + (i % 5) as f32 * 4.0 - 8.0).collect();
        v.push(last);
        v
    }

    #[test]
    fn a_step_off_the_beat_has_a_side() {
        assert_eq!(side(&[], M), None);
        assert_eq!(side(&[10.0], M), None);
        assert_eq!(side(&[30.0], M), Some(Side::Slow));
        assert_eq!(side(&[-30.0], M), Some(Side::Fast));
        // A small lean changes nothing.
        assert_eq!(side(&hits(40, 6.0, 26.0), M), Some(Side::Slow));
    }

    #[test]
    fn a_steady_lean_is_not_called_out() {
        // Everything lands 35 ms late: the usual step says nothing.
        assert_eq!(side(&hits(40, 35.0, 38.0), M), None);
        assert_eq!(side(&hits(40, -35.0, -30.0), M), None);
        // Later than usual still does, and so does early.
        assert_eq!(side(&hits(40, 35.0, 70.0), M), Some(Side::Slow));
        assert_eq!(side(&hits(40, 35.0, -30.0), M), Some(Side::Fast));
        // Early for them but late on the beat: neither.
        assert_eq!(side(&hits(40, 50.0, 25.0), M), None);
        // Scattered steps that happen to average late aren't steady.
        let mut v: Vec<f32> = (0..40)
            .map(|i| if i % 5 < 2 { -40.0 } else { 15.0 })
            .collect();
        v.push(30.0);
        assert_eq!(side(&v, M), Some(Side::Slow));
        // Too few hits to call it steady.
        assert_eq!(side(&hits(10, 35.0, 38.0), M), Some(Side::Slow));
        // Only so much is forgiven.
        assert_eq!(side(&hits(40, 100.0, 100.0), M), Some(Side::Slow));
        // The lean follows the latest hits.
        let mut v = hits(100, 35.0, 35.0);
        v.extend(hits(40, 0.0, 30.0));
        assert_eq!(side(&v, M), Some(Side::Slow));
    }

    #[test]
    fn which_judgments_say_it() {
        use TapJudgment::*;
        let shown = |s| [Marvelous, Perfect, Great, Good, Boo, Miss].map(|j| wanted(s, j));
        assert_eq!(
            shown(FastSlow::Perfect),
            [false, true, true, true, true, false]
        );
        assert_eq!(
            shown(FastSlow::Great),
            [false, false, true, true, true, false]
        );
        assert_eq!(shown(FastSlow::Hidden), [false; 6]);
    }
}
