//! Coming back from a pause (Lee, Dec 25: "give 3 seconds to get in
//! position before resuming, rewind and show the previous steps, with some
//! grey and a message"; docs/SPEC.md "Coming back from a pause").
//!
//! The song goes back [`SECONDS`] and plays up to where it was paused. The
//! steps from before the pause go by in grey and are not judged again; at
//! the pause the game goes on as it was.

use stepcraft_render::{Align, Color, Frame, Rect};

use super::{versus, GameplayScreen, Player, State};
use crate::app::Ctx;
use crate::notes::{self, FieldNote};
use crate::theme::{pal, H, W};
use crate::ui;

/// How far the song goes back (real seconds).
pub(super) const SECONDS: f64 = 3.0;
/// The colours come back over the last bit of it (real seconds).
const FADE: f64 = 0.4;

/// The grey over the background, and a little of it over the lanes.
pub(super) const GREY: Color = Color::rgb(0.30, 0.30, 0.32);

/// The number to show with `left` real seconds to go.
fn count(left: f64) -> u32 {
    left.ceil().clamp(1.0, SECONDS) as u32
}

/// How grey the screen is (0-1) with `left` real seconds to go.
fn greyness(left: f64) -> f32 {
    (left / FADE).clamp(0.0, 1.0) as f32
}

impl GameplayScreen {
    /// How far the song has been played: where it was paused, while it is
    /// still on its way back there.
    pub(super) fn reached(&self) -> f64 {
        self.rewind.unwrap_or(self.song_time)
    }

    /// Plays on from [`SECONDS`] before song time `at`, where it was paused.
    pub(super) fn rewind_to_resume(&mut self, ctx: &Ctx, at: f64) {
        let rate = self.music_rate;
        let from = at - SECONDS * rate;
        // The clock adds the global offset (real seconds).
        ctx.audio.seek(from - ctx.audio.global_offset() * rate);
        self.song_time = ctx.audio.song_time();
        self.rewind = Some(at);
        for p in 0..self.players.len() {
            let pl = &mut self.players[p];
            pl.log_pause(at, self.song_time, ctx.now - self.paused_at);
            // These would show again as the song passes them.
            pl.judgment = None;
            pl.uncounted = None;
            pl.hold = None;
            let ev = pl.session.rewind(self.song_time);
            self.apply_events(p, ev);
        }
    }

    /// Every frame: the song is back where it was paused.
    pub(super) fn update_rewind(&mut self) {
        if self.rewind.is_some_and(|at| self.song_time >= at) {
            self.rewind = None;
            for pl in &mut self.players {
                pl.uncounted = None;
            }
        }
    }

    /// Real seconds until the song is back where it was paused.
    fn rewind_left(&self) -> Option<f64> {
        Some((self.rewind? - self.song_time) / self.music_rate)
    }

    /// Whether `n` is only being shown again.
    pub(super) fn is_replayed(&self, pl: &Player, n: &FieldNote) -> bool {
        self.rewind
            .is_some_and(|at| notes::is_replayed(n, &pl.session.judge, at))
    }

    // ---- drawing ---------------------------------------------------------

    pub(super) fn rewind_grey(&self) -> f32 {
        self.rewind_left().map_or(0.0, greyness)
    }

    /// Grey over the background.
    pub(super) fn draw_rewind_veil(&self, frame: &mut Frame<'_>) {
        let a = self.rewind_grey();
        if a > 0.0 {
            frame.rect(Rect::new(0.0, 0.0, W, H), GREY.with_alpha(0.5 * a));
        }
    }

    /// The message and countdown on field `fi`, where the judgment and combo
    /// go. False when the song isn't on its way back.
    pub(super) fn draw_rewind_message(&self, ctx: &Ctx, frame: &mut Frame<'_>, fi: usize) -> bool {
        let Some(left) = self.rewind_left() else {
            return false;
        };
        if !matches!(self.state, State::Playing) {
            return true;
        }
        let (f, hud) = (&ctx.fonts, &self.hud);
        let cx = hud.centers[fi];
        let room = (hud.lane * f32::from(hud.columns)).min(560.0) - 16.0;
        let k = if hud.big { 1.0 } else { 0.75 };
        let number = count(left).to_string();
        for (text, y, px, spacing, color) in [
            ("GET IN POSITION", 430.0, 46.0, 2.0, pal().text),
            (number.as_str(), 540.0, 170.0, 0.0, pal().text),
            ("GREY STEPS DON'T COUNT", 642.0, 26.0, 1.5, pal().text),
        ] {
            let (y, px) = (540.0 + (y - 540.0) * k, px * k);
            let room = room - spacing * text.len() as f32;
            let px = versus::shrink(frame, f.heavy, text, px, room);
            let edge = (px * 0.09).clamp(3.0, 8.0);
            ui::outlined(
                frame,
                f.heavy,
                text,
                cx,
                y,
                px,
                spacing,
                color,
                edge,
                None,
                Align::Center,
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_three_two_one() {
        // The first frames can be a little early (the output latency).
        for (left, n) in [(3.08, 3), (2.5, 3), (2.0, 2), (1.01, 2), (0.4, 1), (0.0, 1)] {
            assert_eq!(count(left), n, "{left}");
        }
    }

    #[test]
    fn the_colours_are_back_at_the_pause() {
        assert_eq!(greyness(SECONDS), 1.0);
        assert_eq!(greyness(0.0), 0.0);
        assert!(greyness(0.1) < greyness(0.3));
    }
}
