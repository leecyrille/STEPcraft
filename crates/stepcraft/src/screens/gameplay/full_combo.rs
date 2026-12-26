//! The payoff for a full combo (Lee, Dec 26): as the last step or hold is
//! judged, FULL COMBO lands on the player's own field with the gold light of
//! a combo milestone around it, under MARVELOUS or PERFECT when every step
//! was at least that.

use stepcraft_gameplay::TapJudgment;
use stepcraft_render::{Color, FontId, Frame};

use super::{field_envelope, word_neon, word_sizes, Burst, GameplayScreen, Player, GOLD};
use crate::theme::{judgment_color, pal};
use crate::ui;

/// How long the words stay up (s); Results waits for them.
pub(super) const SECONDS: f64 = 2.8;
/// How long the light around the field lasts (s).
const LIGHT_SECONDS: f64 = 2.2;
/// The words drop into place over this long (s), and fade out over [`FADE`].
const LAND: f64 = 0.16;
const FADE: f64 = 0.4;

const WORDS: &str = "FULL COMBO";

/// The background's part: the strongest milestone's gold, and no new preset
/// for the last seconds of a song.
const BURST: Burst = Burst {
    strength: 1.0,
    seconds: 2.0,
    zoom: 1.0,
    next_preset: false,
};

/// A full combo being celebrated.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct FullCombo {
    /// The worst judgment in it: Marvelous, Perfect or Great.
    worst: TapJudgment,
    /// When it was finished ([`crate::app::Ctx::now`]).
    at: f64,
}

impl FullCombo {
    /// Its light's strength now (0-1) and how far through it is (0-1).
    pub(super) fn light(&self, now: f64) -> (f32, f32) {
        let t = now - self.at;
        let k = (t / LIGHT_SECONDS).clamp(0.0, 1.0) as f32;
        (field_envelope(t, LIGHT_SECONDS), k)
    }

    /// The words are up: the judgment and OK / NG make room for them.
    pub(super) fn showing(&self, now: f64) -> bool {
        (0.0..SECONDS).contains(&(now - self.at))
    }

    /// Seconds until the words are gone.
    pub(super) fn left(&self, now: f64) -> f64 {
        (self.at + SECONDS - now).max(0.0)
    }
}

/// How visible the words are and how much bigger than their final size, `t`
/// seconds in.
fn landing(t: f64) -> (f32, f32) {
    if !(0.0..SECONDS).contains(&t) {
        return (0.0, 1.0);
    }
    let k = (t / LAND).min(1.0) as f32;
    let fade = ((SECONDS - t) / FADE).min(1.0) as f32;
    (k * fade, 1.0 + 0.7 * (1.0 - k) * (1.0 - k))
}

fn words_px(big: bool) -> f32 {
    if big {
        72.0
    } else {
        52.0
    }
}

/// Get the letters ready while the song loads. (MARVELOUS and PERFECT are
/// the judgment words, ready already.)
pub(super) fn warm(frame: &mut Frame<'_>, font: FontId, big: bool) {
    word_neon(words_px(big), 0.0, Color::WHITE, 1.0).warm(frame, font, "FULCOMB");
}

impl Player {
    /// The worst judgment of a full combo kept to the end, `None` without
    /// one. The lights and the screen go by the same rule.
    pub(super) fn full_combo(&self) -> Option<TapJudgment> {
        if !self.session.judge.is_finished() || self.session.life.is_failed() {
            return None;
        }
        self.session.score.counts().full_combo()
    }
}

impl GameplayScreen {
    /// Starts the celebration for each player whose last step was just
    /// judged.
    pub(super) fn celebrate_full_combos(&mut self, now: f64) {
        // A part of a song is not a full combo; the next pass says how it went.
        if self.practice.is_some() {
            return;
        }
        for pl in &mut self.players {
            if pl.full_combo_fx.is_some() {
                continue;
            }
            if let Some(worst) = pl.full_combo() {
                pl.full_combo_fx = Some(FullCombo { worst, at: now });
                // One gold effect at a time.
                pl.milestone = None;
                self.burst = (BURST, now);
            }
        }
    }

    /// FULL COMBO where the judgment was, the combo's number still under it.
    pub(super) fn draw_full_combo(
        &self,
        frame: &mut Frame<'_>,
        font: FontId,
        cx: f32,
        pl: &Player,
        now: f64,
    ) {
        let Some(fc) = pl.full_combo_fx.filter(|fc| fc.showing(now)) else {
            return;
        };
        let (alpha, zoom) = landing(now - fc.at);
        let big = self.hud.big;
        let px = words_px(big);
        let y = 452.0;
        let style = ui::Neon {
            zoom,
            ..word_neon(px, 0.0, GOLD, alpha)
        };
        style.draw(frame, font, WORDS, [cx, y]);
        if fc.worst < TapJudgment::Great {
            let (jpx, _) = word_sizes(big);
            let style = ui::Neon {
                zoom,
                color: pal()
                    .text
                    .lerp(judgment_color(fc.worst), 0.35)
                    .with_alpha(alpha),
                ..word_neon(jpx, 3.0, judgment_color(fc.worst), alpha)
            };
            let word = fc.worst.label().to_uppercase();
            style.draw(frame, font, &word, [cx, y - px * 0.55 - jpx * 0.6]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_land_stay_and_fade() {
        assert_eq!(landing(-0.1).0, 0.0);
        let (a, z) = landing(0.0);
        assert!(a < 0.01 && z > 1.5);
        assert_eq!(landing(1.0), (1.0, 1.0));
        assert!(landing(SECONDS - 0.1).0 < 0.5);
        assert_eq!(landing(SECONDS).0, 0.0);
    }

    #[test]
    fn the_light_is_gone_before_the_words() {
        let fc = FullCombo {
            worst: TapJudgment::Perfect,
            at: 10.0,
        };
        assert!(fc.light(10.3).0 > 0.99);
        assert!(fc.light(10.0 + LIGHT_SECONDS).0 < 1e-6);
        assert!(fc.showing(10.0 + LIGHT_SECONDS));
        assert!((fc.left(11.0) - (SECONDS - 1.0)).abs() < 1e-9);
        assert_eq!(fc.left(20.0), 0.0);
    }
}
