//! Changing the difficulty from the pause card (Lee, Dec 24: "Make pause
//! have option to change difficulty mid song"; docs/SPEC.md "Pause card").
//!
//! Each player has a row with the song's levels. Down opens it, Left/Right
//! pick a level, Up puts the old one back; nothing changes until the song is
//! resumed. Down first, so stepping off the pad can't change the level.

use stepcraft_config::bindings::Action;
use stepcraft_gameplay::wheel::charts_by_meter;
use stepcraft_gameplay::{ChartStyle, JudgmentCounts};
use stepcraft_render::{Align, Frame, Rect};

use super::{GameplayScreen, Player};
use crate::app::Ctx;
use crate::theme::{difficulty_color, pal, player_color, W};
use crate::ui::{self, Dir};

/// Height of one player's row, and of the hint under the rows.
const ROW: f32 = 64.0;
const HINT: f32 = 48.0;

/// One player's difficulty row on the pause card.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct LevelPick {
    /// The level picked (a place in the song's levels) while the row is open.
    sel: Option<usize>,
}

impl LevelPick {
    /// An arrow pressed on a row of `n` levels, now playing number `current`.
    pub fn press(&mut self, a: Action, n: usize, current: usize) {
        if n < 2 {
            return;
        }
        self.sel = match (a, self.sel) {
            (Action::Down, None) => Some(current),
            (Action::Left, Some(s)) => Some(s.saturating_sub(1)),
            (Action::Right, Some(s)) => Some((s + 1).min(n - 1)),
            (Action::Up, _) => None,
            (_, s) => s,
        };
    }

    /// The level to change to, if it isn't the one being played.
    pub fn change(self, current: usize) -> Option<usize> {
        self.sel.filter(|s| *s != current)
    }
}

impl Player {
    /// Nothing judged yet: changing the level is the same as having picked
    /// the other chart on the wheel.
    pub(super) fn untouched(&self) -> bool {
        self.events.is_empty() && *self.session.score.counts() == JudgmentCounts::default()
    }
}

impl GameplayScreen {
    /// Simfile chart indices of the levels to choose from, easiest first.
    fn levels(&self) -> Vec<usize> {
        charts_by_meter(&self.meta.summary.charts, ChartStyle::for_mode(self.mode))
            .iter()
            .map(|c| c.index)
            .collect()
    }

    /// Where player `p`'s chart is in `levels`; `None` when there is nothing
    /// to choose (one level, or the player's song is over).
    fn level_of(&self, p: usize, levels: &[usize]) -> Option<usize> {
        let pl = &self.players[p];
        if levels.len() < 2 || pl.session.is_stopped() {
            return None;
        }
        levels.iter().position(|i| *i == pl.chart_index)
    }

    /// An arrow pressed by player `p` (0-based) on the pause card.
    pub(super) fn pause_arrow(&mut self, p: usize, a: Action) {
        let levels = self.levels();
        if let Some(current) = self.players.get(p).and_then(|_| self.level_of(p, &levels)) {
            self.players[p].pick.press(a, levels.len(), current);
        }
    }

    /// Player `p`'s newly picked chart, if they changed it.
    pub(super) fn picked_level(&self, p: usize) -> Option<usize> {
        let levels = self.levels();
        let current = self.level_of(p, &levels)?;
        self.players[p].pick.change(current).map(|s| levels[s])
    }

    /// Height the difficulty rows need on the pause card (0: no rows).
    pub(super) fn level_rows_height(&self) -> f32 {
        let levels = self.levels();
        let n = (0..self.players.len())
            .filter(|p| self.level_of(*p, &levels).is_some())
            .count();
        if n == 0 {
            0.0
        } else {
            n as f32 * ROW + HINT
        }
    }

    /// The difficulty rows, from `y` down between `x` and `x + w`.
    pub(super) fn draw_level_rows(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        x: f32,
        mut y: f32,
        w: f32,
    ) {
        let f = &ctx.fonts;
        let levels = self.levels();
        let mut open = false;
        for (p, pl) in self.players.iter().enumerate() {
            let Some(current) = self.level_of(p, &levels) else {
                continue;
            };
            let sel = pl.pick.sel.unwrap_or(current);
            let Some(c) = self
                .meta
                .summary
                .charts
                .iter()
                .find(|c| c.index == levels[sel])
            else {
                continue;
            };
            let is_open = pl.pick.sel.is_some();
            open |= is_open;
            let r = Rect::new(x, y, w, ROW - 10.0);
            let cy = r.y + r.h * 0.5;
            frame.round_rect(r, 12.0, pal().text.with_alpha(0.07));
            if is_open {
                frame.round_border(r, 12.0, 2.5, pal().accent);
            }
            let mut tx = r.x + 52.0;
            if self.players.len() > 1 {
                let tag = format!("P{}", p + 1);
                let pc = player_color(p + 1);
                ui::label(frame, f.heavy, &tag, tx, cy, 24.0, pc, Align::Left);
                tx += 52.0;
            }
            let name = c.difficulty.as_str().to_uppercase();
            ui::spaced(
                frame,
                f.bold,
                &name,
                tx,
                cy,
                22.0,
                2.0,
                difficulty_color(c.difficulty),
                Align::Left,
            );
            // STEPcraft's rating first and bright, the pack's number dimmer.
            let mut rx = r.x + r.w - 52.0;
            let meter = c.meter.to_string();
            if let Some(x10) = c.rating_x10 {
                ui::label(
                    frame,
                    f.semi,
                    &meter,
                    rx,
                    cy,
                    22.0,
                    pal().text_dim,
                    Align::Right,
                );
                rx -= frame.measure_text(f.semi, &meter, 22.0)[0] + 16.0;
                let level = f64::from(x10) / 10.0;
                let (o, _, _) = crate::skill::at_rate((level, level, level), self.music_rate);
                let text = format!("{o:.1}");
                ui::label(
                    frame,
                    f.heavy,
                    &text,
                    rx,
                    cy,
                    30.0,
                    pal().text,
                    Align::Right,
                );
            } else {
                ui::label(
                    frame,
                    f.heavy,
                    &meter,
                    rx,
                    cy,
                    30.0,
                    pal().text,
                    Align::Right,
                );
            }
            if is_open {
                for (dir, cx, more) in [
                    (Dir::Left, r.x + 26.0, sel > 0),
                    (Dir::Right, r.x + r.w - 26.0, sel + 1 < levels.len()),
                ] {
                    let color = if more { pal().text } else { pal().faint };
                    ui::tri(frame, [cx, cy], 20.0, dir, color);
                }
            }
            y += ROW;
        }
        // The arrows that work now.
        let parts: &[(&[Dir], &str)] = if open {
            &[
                (&[Dir::Left, Dir::Right], "difficulty"),
                (&[Dir::Up], "keep the old one"),
            ]
        } else {
            &[(&[Dir::Down], "change difficulty")]
        };
        let (px, gap) = (20.0, 28.0);
        let cap_w = |dirs: &[Dir]| 18.0 + 26.0 * dirs.len() as f32;
        let total: f32 = parts
            .iter()
            .map(|(d, t)| cap_w(d) + 10.0 + frame.measure_text(f.semi, t, px)[0])
            .sum::<f32>()
            + gap * (parts.len() - 1) as f32;
        let mut hx = W * 0.5 - total * 0.5;
        let cy = y + 14.0;
        for (dirs, text) in parts {
            let kw = cap_w(dirs);
            let cap = Rect::new(hx, cy - 17.0, kw, 34.0);
            frame.round_border(cap, 10.0, 2.0, pal().keycap);
            for (i, d) in dirs.iter().enumerate() {
                let cx = hx + 9.0 + 26.0 * (i as f32 + 0.5);
                ui::tri(frame, [cx, cy], 14.0, *d, pal().text);
            }
            hx += kw + 10.0;
            ui::label(frame, f.semi, text, hx, cy, px, pal().text, Align::Left);
            hx += frame.measure_text(f.semi, text, px)[0] + gap;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn down_opens_the_row_before_left_and_right_do_anything() {
        let mut p = LevelPick::default();
        // Stepping off the pad: no change.
        p.press(Action::Left, 5, 2);
        p.press(Action::Right, 5, 2);
        assert_eq!(p.change(2), None);
        p.press(Action::Down, 5, 2);
        assert_eq!(p.change(2), None);
        p.press(Action::Left, 5, 2);
        assert_eq!(p.change(2), Some(1));
        // Down again keeps the pick; the ends hold.
        p.press(Action::Down, 5, 2);
        for _ in 0..9 {
            p.press(Action::Left, 5, 2);
        }
        assert_eq!(p.change(2), Some(0));
        for _ in 0..9 {
            p.press(Action::Right, 5, 2);
        }
        assert_eq!(p.change(2), Some(4));
        // Up puts the old level back.
        p.press(Action::Up, 5, 2);
        assert_eq!(p, LevelPick::default());
    }

    #[test]
    fn going_back_to_the_same_level_is_no_change() {
        let mut p = LevelPick::default();
        for a in [Action::Down, Action::Right, Action::Left] {
            p.press(a, 3, 1);
        }
        assert_eq!(p.change(1), None);
    }

    #[test]
    fn one_level_leaves_nothing_to_pick() {
        let mut p = LevelPick::default();
        p.press(Action::Down, 1, 0);
        assert_eq!(p, LevelPick::default());
    }
}
