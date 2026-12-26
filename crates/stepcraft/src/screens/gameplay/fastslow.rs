//! FAST / SLOW between the receptors and the judgment (docs/SPEC.md "In-game
//! HUD"): which way a step missed the beat, and by where the word stands, how
//! far. Off unless the player turns it on.

use stepcraft_config::VideoSettings;
use stepcraft_render::{Color, FontId, Frame};

use super::word_neon;
use crate::theme::pal;

/// This close to the beat (real ms) is ON TIME, in the middle.
const ON_TIME_MS: f32 = 8.0;
/// Lee's colours (Dec 26).
const FAST: Color = Color::rgb(1.0, 0.16, 0.16);
const SLOW: Color = Color::rgb(0.1, 0.9, 0.3);

/// How a step landed, in real milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Off {
    /// Negative = early.
    pub ms: f32,
    /// The edge of Marvelous, where the word has gone all the way out.
    pub edge_ms: f32,
}

impl Off {
    fn word(self) -> &'static str {
        if self.ms.abs() <= ON_TIME_MS {
            "ON TIME"
        } else if self.ms < 0.0 {
            "FAST"
        } else {
            "SLOW"
        }
    }

    /// Where the word stands, -1 (left: late) to 1 (right: early).
    fn place(self) -> f32 {
        if self.ms.abs() <= ON_TIME_MS {
            return 0.0;
        }
        (-self.ms / self.edge_ms.max(ON_TIME_MS)).clamp(-1.0, 1.0)
    }
}

/// Size and place, from the settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Look {
    px: f32,
    /// How far from the receptors (0) to the judgment (1).
    height: f32,
    /// Lanes from the middle at the edge of Marvelous.
    spread: f32,
}

impl Look {
    pub fn new(v: &VideoSettings, big: bool) -> Self {
        let px = if big { 44.0 } else { 34.0 };
        Look {
            px: px * v.fast_slow_size as f32 / 100.0,
            height: v.fast_slow_height as f32 / 100.0,
            spread: v.fast_slow_spread as f32 / 100.0,
        }
    }
}

/// Draws the word between the receptors' edge and the judgment's (`span`,
/// in that order; `grey` for a press that doesn't count), SLOW left of the middle and FAST right of it (Lee, Dec 26).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    frame: &mut Frame<'_>,
    font: FontId,
    off: Off,
    grey: Option<Color>,
    cx: f32,
    span: [f32; 2],
    lane: f32,
    look: Look,
    alpha: f32,
) {
    let word = off.word();
    let light = grey.unwrap_or(match word {
        "FAST" => FAST,
        "SLOW" => SLOW,
        _ => pal().judgment_marvelous,
    });
    let at = [
        cx + off.place() * look.spread * lane,
        span[0] + (span[1] - span[0]) * look.height,
    ];
    let mut style = word_neon(look.px, 2.0, light, alpha);
    if grey.is_some() {
        style.color = light.with_alpha(alpha);
    }
    style.draw(frame, font, word, at);
}

/// Get the letters ready while the song loads.
pub(super) fn warm(frame: &mut Frame<'_>, font: FontId, look: Look) {
    word_neon(look.px, 0.0, Color::WHITE, 1.0).warm(frame, font, "FASTLOWNIME");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_slides_with_the_timing() {
        let at = |ms: f32| {
            let o = Off { ms, edge_ms: 24.0 };
            (o.word(), (o.place() * 100.0).round() as i32)
        };
        assert_eq!(at(0.0), ("ON TIME", 0));
        assert_eq!(at(-8.0), ("ON TIME", 0));
        assert_eq!(at(12.0), ("SLOW", -50));
        assert_eq!(at(-12.0), ("FAST", 50));
        // All the way out from the edge of Marvelous on.
        assert_eq!(at(24.0), ("SLOW", -100));
        assert_eq!(at(-90.0), ("FAST", 100));
    }
}
