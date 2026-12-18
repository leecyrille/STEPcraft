//! Main-menu launcher: one tile per preset, easiest at the bottom and harder
//! going up (see [`stepcraft_config::preset_order`]). Each tile has a play
//! mode selector on its right edge (SOLO, DOUBLES, 2P, 3P, 4P, 2P DOUBLE,
//! minus `settings.launcher.hidden_modes`).
//!
//! Up/Down move between tiles, Left/Right change the mode (shown on the
//! focused tile, it stays selected while moving between tiles), Start picks. In a multiplayer mode every player then picks their own
//! preset on the same screen with their own controls (one column each):
//! Up/Down to choose, Start to mark ready. Player 1's Start (or everyone
//! ready) goes to the wheel; player 1's Back returns to the tiles.

use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::Launcher;
use stepcraft_gameplay::{FlowCommand, FlowController, Screen as FlowScreen};
use stepcraft_render::{Align, Color, Frame, Rect};

use super::Next;
use crate::app::{Ctx, Input, Session};
use crate::theme::{
    self, plain, player_color, style, DIM, GOLD, H, LINE, PANEL, PANEL_HI, PINK, TEXT, W,
};

const TILE_W: f32 = 1000.0;
const TILE_H: f32 = 132.0;
const TILE_GAP: f32 = 18.0;
const LIST_TOP: f32 = 250.0;
const LIST_BOTTOM: f32 = H - 110.0;
/// Width of the mode selector on the tile's right edge.
const MODE_W: f32 = 300.0;

/// Second step of a multiplayer pick: every player chooses a preset.
struct PlayerPick {
    mode: PlayMode,
    /// Cursor per player (index into `presets`), P1 first.
    cursors: Vec<usize>,
    ready: Vec<bool>,
}

pub struct MenuScreen {
    /// Presets easiest first; drawn bottom-up.
    presets: Vec<Launcher>,
    /// Modes offered on the tiles.
    modes: Vec<PlayMode>,
    default_mode: PlayMode,
    /// Mode shown on the focused tile (it follows the cursor between tiles).
    mode: PlayMode,
    cursor: usize,
    pick: Option<PlayerPick>,
    flow: FlowController,
}

impl MenuScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        let mut s = MenuScreen {
            presets: Vec::new(),
            modes: Vec::new(),
            default_mode: PlayMode::Solo,
            mode: PlayMode::Solo,
            cursor: 0,
            pick: None,
            flow: FlowController::default(),
        };
        s.reload(ctx);
        s.mode = s.default_mode;
        // Start on the preset used last, else the configured default.
        let (name, mode) = match &ctx.session {
            Some(sess) => (sess.p1().name.clone(), Some(sess.mode)),
            None => (ctx.store.default_launcher().name.clone(), None),
        };
        if let Some(i) = s.presets.iter().position(|l| l.name == name) {
            s.cursor = i;
        }
        if let Some(m) = mode.filter(|m| s.modes.contains(m)) {
            s.mode = m;
        }
        s
    }

    fn reload(&mut self, ctx: &Ctx) {
        let keep = self.presets.get(self.cursor).map(|l| l.name.clone());
        self.presets = ctx.store.launchers_sorted().into_iter().cloned().collect();
        let ls = &ctx.store.settings().launcher;
        self.modes = ls.visible_modes();
        self.default_mode = ls.default_mode;
        if let Some(i) = keep.and_then(|n| self.presets.iter().position(|l| l.name == n)) {
            self.cursor = i;
        }
        self.cursor = self.cursor.min(self.presets.len().saturating_sub(1));
        if let Some(p) = &mut self.pick {
            for c in &mut p.cursors {
                *c = (*c).min(self.presets.len().saturating_sub(1));
            }
        }
    }

    /// The selected mode (falls back to the default if it was hidden).
    fn current_mode(&self) -> PlayMode {
        if self.modes.contains(&self.mode) {
            self.mode
        } else {
            self.default_mode
        }
    }

    fn cycle_mode(&mut self, dir: isize) {
        let n = self.modes.len() as isize;
        if n == 0 {
            return;
        }
        let cur = self.current_mode();
        let i = self.modes.iter().position(|m| *m == cur).unwrap_or(0) as isize;
        self.mode = self.modes[(i + dir).rem_euclid(n) as usize];
    }

    /// Routing for the input pipeline: SOLO on the tiles (any device moves
    /// the cursor), the chosen mode while players pick.
    pub fn input_mode(&self) -> PlayMode {
        self.pick.as_ref().map_or(PlayMode::Solo, |p| p.mode)
    }

    fn start(&mut self, ctx: &mut Ctx, mode: PlayMode, presets: Vec<Launcher>) -> Next {
        let session = Session::new(mode, presets);
        if ctx.session.as_ref() != Some(&session) {
            ctx.wheel_memory.range = None;
        }
        ctx.session = Some(session);
        Next::Wheel
    }

    fn picked(&mut self, ctx: &mut Ctx) -> Next {
        let Some(l) = self.presets.get(self.cursor).cloned() else {
            return Next::Stay;
        };
        let mode = self.current_mode();
        if mode.players() <= 1 {
            return self.start(ctx, mode, vec![l]);
        }
        let n = usize::from(mode.players());
        // Other players start on the last preset they used, else P1's.
        let mut cursors = vec![self.cursor; n];
        if let Some(s) = &ctx.session {
            for (p, c) in cursors.iter_mut().enumerate().skip(1) {
                if let Some(i) = s
                    .presets
                    .get(p)
                    .and_then(|pl| self.presets.iter().position(|l| l.name == pl.name))
                {
                    *c = i;
                }
            }
        }
        let mut ready = vec![false; n];
        ready[0] = true;
        self.pick = Some(PlayerPick {
            mode,
            cursors,
            ready,
        });
        self.flow.reset();
        Next::Stay
    }

    fn update_pick(&mut self, ctx: &mut Ctx, i: &Input) -> Next {
        let n_presets = self.presets.len();
        let Some(pick) = self.pick.as_mut() else {
            return Next::Stay;
        };
        let p = usize::from(i.player).wrapping_sub(1);
        if p >= pick.cursors.len() {
            return Next::Stay;
        }
        let go = |pick: &PlayerPick, presets: &[Launcher]| -> Vec<Launcher> {
            pick.cursors.iter().map(|&c| presets[c].clone()).collect()
        };
        match (i.action, i.pressed) {
            (Action::Start, _) => {
                if let Some(FlowCommand::PlaySong) =
                    self.flow
                        .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
                {
                    pick.ready[p] = true;
                    if p == 0 || pick.ready.iter().all(|r| *r) {
                        let (mode, presets) = (pick.mode, go(pick, &self.presets));
                        self.pick = None;
                        return self.start(ctx, mode, presets);
                    }
                }
            }
            (Action::Back, true) => {
                if p == 0 {
                    self.pick = None;
                } else {
                    pick.ready[p] = false;
                }
            }
            (Action::Up, true) if n_presets > 0 => {
                pick.cursors[p] = (pick.cursors[p] + 1).min(n_presets - 1);
                pick.ready[p] = p == 0;
            }
            (Action::Down, true) => {
                pick.cursors[p] = pick.cursors[p].saturating_sub(1);
                pick.ready[p] = p == 0;
            }
            _ => {}
        }
        Next::Stay
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        if ctx.launchers_changed {
            self.reload(ctx);
        }
        for i in inputs {
            if self.pick.is_some() {
                match self.update_pick(ctx, i) {
                    Next::Stay => continue,
                    n => return n,
                }
            }
            if let Some(cmd) =
                self.flow
                    .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
            {
                match cmd {
                    FlowCommand::QuitGame => return Next::Quit,
                    FlowCommand::PlaySong => match self.picked(ctx) {
                        Next::Stay => continue,
                        n => return n,
                    },
                    _ => {}
                }
            }
            if !i.pressed || self.presets.is_empty() {
                continue;
            }
            let n = self.presets.len();
            match i.action {
                // Harder presets are higher up.
                Action::Up => self.cursor = (self.cursor + 1).min(n - 1),
                Action::Down => self.cursor = self.cursor.saturating_sub(1),
                Action::PrevGroup => self.cursor = n - 1,
                Action::NextGroup => self.cursor = 0,
                Action::Left => self.cycle_mode(-1),
                Action::Right => self.cycle_mode(1),
                _ => {}
            }
        }
        Next::Stay
    }

    // ---- drawing --------------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        theme::backdrop(frame);
        theme::wordmark(frame, f.heading, [80.0, 44.0], 110.0);
        let sub = match &self.pick {
            None => "Choose a preset".to_string(),
            Some(p) => format!("{}: each player picks a preset", p.mode.label()),
        };
        frame.text(f.body, &sub, [86.0, 178.0], &plain(34.0, DIM, Align::Left));
        frame.rect(Rect::new(80.0, 228.0, W - 160.0, 3.0), LINE);
        match &self.pick {
            None => self.draw_tiles(ctx, frame),
            Some(p) => self.draw_pick(ctx, frame, p),
        }
        frame.rect(Rect::new(0.0, H - 76.0, W, 76.0), Color::BLACK);
        let hint = match &self.pick {
            None => format!(
                "Up/Down: preset   Left/Right: mode   Start: play   |   {}",
                ctx.footer
            ),
            Some(_) => {
                "Up/Down: preset   Start: ready   |   P1 Start: play   P1 Back: back".to_string()
            }
        };
        frame.text(
            f.body,
            &hint,
            [W * 0.5, H - 56.0],
            &plain(28.0, DIM, Align::Center),
        );
    }

    /// Which presets fit, bottom-up, keeping the cursor visible.
    fn window(&self, cursor: usize, per: usize) -> std::ops::Range<usize> {
        let n = self.presets.len();
        if n <= per {
            return 0..n;
        }
        let first = cursor.saturating_sub(per / 2).min(n - per);
        first..first + per
    }

    fn draw_tiles(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        let per = ((LIST_BOTTOM - LIST_TOP + TILE_GAP) / (TILE_H + TILE_GAP)).floor() as usize;
        let range = self.window(self.cursor, per.max(1));
        let shown = range.len();
        // Bottom-aligned stack: easiest at the bottom.
        let x = (W - TILE_W) * 0.5;
        let stack_h = shown as f32 * (TILE_H + TILE_GAP) - TILE_GAP;
        let top = LIST_TOP + ((LIST_BOTTOM - LIST_TOP) - stack_h) * 0.5;
        for (row, i) in range.clone().rev().enumerate() {
            let l = &self.presets[i];
            let y = top + row as f32 * (TILE_H + TILE_GAP);
            let sel = i == self.cursor;
            let r = Rect::new(x, y, TILE_W, TILE_H);
            frame.rect(r, if sel { PANEL_HI } else { PANEL });
            if sel {
                theme::outline(
                    frame,
                    Rect::new(x - 6.0, y - 6.0, TILE_W + 12.0, TILE_H + 12.0),
                    6.0,
                    PINK,
                );
            }
            self.draw_tile_body(ctx, frame, l, r, sel);
            // Mode selector on the right edge.
            let mx = x + TILE_W - MODE_W;
            frame.rect(Rect::new(mx, y, 3.0, TILE_H), if sel { PINK } else { LINE });
            let mode = self.current_mode();
            let cx = mx + MODE_W * 0.5;
            frame.text(
                f.heading,
                mode.label(),
                [cx, y + TILE_H * 0.5 - 24.0],
                &style(40.0, if sel { TEXT } else { DIM }, Align::Center),
            );
            if sel && self.modes.len() > 1 {
                for (dx, glyph) in [(-MODE_W * 0.5 + 34.0, "<"), (MODE_W * 0.5 - 34.0, ">")] {
                    frame.text(
                        f.heading,
                        glyph,
                        [cx + dx, y + TILE_H * 0.5 - 26.0],
                        &style(44.0, PINK, Align::Center),
                    );
                }
            }
            let players = mode.players();
            if sel && (players > 1 || mode.is_double()) {
                let note = match (players, mode.is_double()) {
                    (1, _) => "8 panels".to_string(),
                    (n, true) => format!("{n} players, 8 panels"),
                    (n, false) => format!("{n} players"),
                };
                frame.text(
                    f.body,
                    &note,
                    [cx, y + TILE_H - 40.0],
                    &plain(22.0, DIM, Align::Center),
                );
            }
        }
        // More presets above / below.
        if range.end < self.presets.len() {
            frame.text(
                f.body,
                "more above",
                [W * 0.5, top - 52.0],
                &plain(24.0, DIM, Align::Center),
            );
        }
        if range.start > 0 {
            let bottom = top + stack_h;
            frame.text(
                f.body,
                "easier below",
                [W * 0.5, bottom + 14.0],
                &plain(24.0, DIM, Align::Center),
            );
        }
    }

    /// Name, range with the foot icon, speed and nominal.
    fn draw_tile_body(&self, ctx: &Ctx, frame: &mut Frame<'_>, l: &Launcher, r: Rect, sel: bool) {
        let f = ctx.fonts;
        let pad = 40.0;
        let name_w = 380.0;
        let name = theme::fit_text(frame, f.heading, &l.name, 70.0, name_w);
        frame.text(
            f.heading,
            &name,
            [r.x + pad, r.y + r.h * 0.5 - 44.0],
            &style(70.0, if sel { PINK } else { TEXT }, Align::Left),
        );
        // Range "7-11" + foot, then the speed and nominal underneath.
        let rx = r.x + pad + name_w + 30.0;
        let range = l.range_label();
        frame.text(
            f.heading,
            &range,
            [rx, r.y + 18.0],
            &style(56.0, TEXT, Align::Left),
        );
        let rw = frame.measure_text(f.heading, &range, 56.0)[0];
        theme::foot(frame, [rx + rw + 12.0, r.y + 30.0], 44.0, TEXT);
        frame.text(
            f.body,
            &format!("{}   nominal ", l.speed_mod),
            [rx, r.y + 88.0],
            &plain(28.0, DIM, Align::Left),
        );
        let lead = frame.measure_text(f.body, &format!("{}   nominal ", l.speed_mod), 28.0)[0];
        frame.text(
            f.heading,
            &l.nominal.to_string(),
            [rx + lead, r.y + 84.0],
            &plain(30.0, GOLD, Align::Left),
        );
    }

    fn draw_pick(&self, ctx: &Ctx, frame: &mut Frame<'_>, pick: &PlayerPick) {
        let f = ctx.fonts;
        let n = pick.cursors.len();
        let gap = 30.0;
        let col_w = ((W - 160.0 - gap * (n as f32 - 1.0)) / n as f32).min(560.0);
        let total = col_w * n as f32 + gap * (n as f32 - 1.0);
        let x0 = (W - total) * 0.5;
        let row_h = 84.0;
        let rows_top = LIST_TOP + 110.0;
        let per = ((LIST_BOTTOM - rows_top) / (row_h + 8.0)).floor().max(1.0) as usize;
        for (p, &cur) in pick.cursors.iter().enumerate() {
            let x = x0 + p as f32 * (col_w + gap);
            let pc = player_color(p + 1);
            // Header: P1 tag, state.
            frame.rect(Rect::new(x, LIST_TOP + 20.0, col_w, 70.0), PANEL);
            frame.rect(Rect::new(x, LIST_TOP + 20.0, 12.0, 70.0), pc);
            frame.text(
                f.heading,
                &format!("P{}", p + 1),
                [x + 30.0, LIST_TOP + 30.0],
                &style(44.0, pc, Align::Left),
            );
            let state = if p == 0 {
                "Start: play"
            } else if pick.ready[p] {
                "READY"
            } else {
                "choosing"
            };
            frame.text(
                f.body,
                state,
                [x + col_w - 24.0, LIST_TOP + 40.0],
                &plain(
                    28.0,
                    if pick.ready[p] && p > 0 { pc } else { DIM },
                    Align::Right,
                ),
            );
            // Presets, hardest at the top.
            let range = self.window(cur, per);
            for (row, i) in range.rev().enumerate() {
                let l = &self.presets[i];
                let y = rows_top + row as f32 * (row_h + 8.0);
                let sel = i == cur;
                frame.rect(
                    Rect::new(x, y, col_w, row_h),
                    if sel { PANEL_HI } else { PANEL },
                );
                if sel {
                    theme::outline(frame, Rect::new(x, y, col_w, row_h), 5.0, pc);
                }
                let name = theme::fit_text(frame, f.heading, &l.name, 44.0, col_w * 0.5);
                frame.text(
                    f.heading,
                    &name,
                    [x + 24.0, y + 14.0],
                    &style(44.0, if sel { TEXT } else { DIM }, Align::Left),
                );
                frame.text(
                    f.body,
                    &format!("{}  {}", l.range_label(), l.speed_mod),
                    [x + col_w - 24.0, y + 24.0],
                    &plain(30.0, if sel { TEXT } else { DIM }, Align::Right),
                );
            }
        }
    }
}
