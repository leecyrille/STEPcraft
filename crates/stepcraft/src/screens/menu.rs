//! Main-menu launcher: preset tiles grouped by play mode. Only modes with
//! presets are shown, so unused modes add no clutter; the 1X 3-5 preset is
//! always there.

use stepcraft_config::bindings::Action;
use stepcraft_config::Launcher;
use stepcraft_gameplay::{FlowCommand, FlowController, Screen as FlowScreen};
use stepcraft_render::{Align, Color, Frame, Rect};

use super::Next;
use crate::app::{Ctx, Input};
use crate::theme::{self, style, ACCENT, DIM, H, PANEL, PANEL_HI, TEXT, W};

const TILE_W: f32 = 330.0;
const TILE_H: f32 = 190.0;
const TILE_GAP: f32 = 30.0;
const ROW_H: f32 = 250.0;

pub struct MenuScreen {
    /// (mode label, presets) in main-menu order.
    rows: Vec<(&'static str, Vec<Launcher>)>,
    row: usize,
    col: usize,
    flow: FlowController,
}

impl MenuScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        let mut s = MenuScreen {
            rows: Vec::new(),
            row: 0,
            col: 0,
            flow: FlowController::default(),
        };
        s.reload(ctx);
        // Start on the preset used last, if any.
        if let Some(p) = &ctx.preset {
            for (r, (_, ls)) in s.rows.iter().enumerate() {
                if let Some(c) = ls.iter().position(|l| l.name == p.name) {
                    (s.row, s.col) = (r, c);
                }
            }
        }
        s
    }

    fn reload(&mut self, ctx: &Ctx) {
        self.rows = ctx
            .store
            .launcher_groups()
            .into_iter()
            .map(|g| (g.label, g.launchers.into_iter().cloned().collect()))
            .collect();
        self.row = self.row.min(self.rows.len().saturating_sub(1));
        self.clamp_col();
    }

    fn clamp_col(&mut self) {
        let n = self.rows.get(self.row).map_or(0, |r| r.1.len());
        self.col = self.col.min(n.saturating_sub(1));
    }

    fn selected(&self) -> Option<&Launcher> {
        self.rows.get(self.row)?.1.get(self.col)
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        if ctx.launchers_changed {
            self.reload(ctx);
        }
        for i in inputs {
            if let Some(cmd) =
                self.flow
                    .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
            {
                match cmd {
                    FlowCommand::QuitGame => return Next::Quit,
                    FlowCommand::PlaySong => {
                        if let Some(l) = self.selected().cloned() {
                            if ctx.preset.as_ref().is_some_and(|p| p.name != l.name) {
                                ctx.wheel_memory.range = None;
                            }
                            ctx.preset = Some(l);
                            return Next::Wheel;
                        }
                    }
                    _ => {}
                }
            }
            if !i.pressed || self.rows.is_empty() {
                continue;
            }
            match i.action {
                Action::Left => {
                    let n = self.rows[self.row].1.len();
                    self.col = (self.col + n - 1) % n;
                }
                Action::Right => {
                    let n = self.rows[self.row].1.len();
                    self.col = (self.col + 1) % n;
                }
                Action::Up | Action::PrevGroup => {
                    self.row = (self.row + self.rows.len() - 1) % self.rows.len();
                    self.clamp_col();
                }
                Action::Down | Action::NextGroup => {
                    self.row = (self.row + 1) % self.rows.len();
                    self.clamp_col();
                }
                _ => {}
            }
        }
        Next::Stay
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        theme::backdrop(frame);
        frame.text(
            f.heading,
            "STEPcraft",
            [W * 0.5, 40.0],
            &style(140.0, ACCENT, Align::Center).shadow(Color::BLACK, [6.0, 6.0]),
        );
        frame.text(
            f.body,
            "Choose a preset",
            [W * 0.5, 210.0],
            &style(40.0, DIM, Align::Center),
        );
        let top = 290.0;
        // Rows shrink to fit every mode (up to six) on screen.
        let rows = self.rows.len().max(1) as f32;
        let row_h = ((H - top - 110.0) / rows).min(ROW_H);
        let k = (row_h / ROW_H).clamp(0.45, 1.0);
        let (tw, th, gap) = (TILE_W * k, TILE_H * k, TILE_GAP * k);
        for (r, (label, presets)) in self.rows.iter().enumerate() {
            let y = top + r as f32 * row_h;
            frame.text(
                f.heading,
                label,
                [120.0, y + th * 0.5 - 30.0 * k],
                &style(
                    52.0 * k.max(0.7),
                    if r == self.row { TEXT } else { DIM },
                    Align::Left,
                ),
            );
            let x0 = 460.0;
            let visible_cols = ((W - x0 - 40.0) / (tw + gap)).floor().max(1.0) as usize;
            let first_col = if r == self.row {
                self.col.saturating_sub(visible_cols - 1)
            } else {
                0
            };
            for (c, l) in presets
                .iter()
                .enumerate()
                .skip(first_col)
                .take(visible_cols)
            {
                let x = x0 + (c - first_col) as f32 * (tw + gap);
                let sel = r == self.row && c == self.col;
                if sel {
                    frame.rect(Rect::new(x - 6.0, y - 6.0, tw + 12.0, th + 12.0), ACCENT);
                }
                frame.rect(Rect::new(x, y, tw, th), if sel { PANEL_HI } else { PANEL });
                frame.text(
                    f.heading,
                    &theme::ellipsize(&l.name, 10),
                    [x + tw * 0.5, y + 12.0 * k],
                    &style(64.0 * k, if sel { ACCENT } else { TEXT }, Align::Center),
                );
                frame.text(
                    f.heading,
                    &l.range_label(),
                    [x + tw * 0.5, y + 88.0 * k],
                    &style(46.0 * k, TEXT, Align::Center),
                );
                frame.text(
                    f.body,
                    &format!("{}  |  nominal {}", l.speed_mod, l.nominal),
                    [x + tw * 0.5, y + 150.0 * k],
                    &theme::plain(24.0 * k.max(0.75), DIM, Align::Center),
                );
            }
        }
        frame.text(
            f.body,
            &format!("Start: play   |   {}", ctx.footer),
            [W * 0.5, H - 60.0],
            &style(28.0, DIM, Align::Center),
        );
    }
}
