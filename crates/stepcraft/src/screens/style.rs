//! Traditional menu, first screen (`settings.launcher.menu_style =
//! "traditional"`): pick the play style, SOLO / DOUBLES / 2P / 3P / 4P /
//! 2P DOUBLE (minus `settings.launcher.hidden_modes`), then go straight to
//! the song wheel. There are no presets: each player's speed and other
//! options come from Settings > Game & menus and the player options (double-tap
//! Start on a song), and last until the game restarts.
//!
//! Left/Right pick a style, Start goes, Back quits (Back + Start too).
//! Unlocked (`--unlocked`): Down reaches a Settings button, so the menu
//! style can be switched back. Mouse: click a style to go, the scroll wheel
//! or a spinner moves the cursor.

use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_gameplay::{FlowCommand, FlowConfig, FlowController, Screen as FlowScreen};
use stepcraft_render::{Align, Color, Frame, Rect, Sprite};

use super::Next;
use crate::app::{Ctx, Input};
use crate::theme::{pal, H, W};
use crate::ui::{self, hit, Cap};

const TILE_W: f32 = 250.0;
const TILE_H: f32 = 300.0;
const TILE_GAP: f32 = 32.0;
const TILE_Y: f32 = 400.0;
const LOGO_W: f32 = 520.0;
const SETTINGS_W: f32 = 220.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Mode(usize),
    Settings,
}

pub struct StyleScreen {
    modes: Vec<PlayMode>,
    focus: Focus,
    flow: FlowController,
}

impl StyleScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        let l = &ctx.store.settings().launcher;
        let modes = l.visible_modes();
        // Start on the style played last, else the default mode.
        let want = ctx
            .session
            .as_ref()
            .filter(|s| s.traditional)
            .map_or(l.default_mode, |s| s.mode);
        let i = modes.iter().position(|m| *m == want).unwrap_or(0);
        StyleScreen {
            modes,
            focus: Focus::Mode(i),
            flow: FlowController::new(FlowConfig::default()),
        }
    }

    fn tile(&self, i: usize) -> Rect {
        let n = self.modes.len() as f32;
        let total = n * TILE_W + (n - 1.0) * TILE_GAP;
        let x = (W - total) * 0.5 + i as f32 * (TILE_W + TILE_GAP);
        Rect::new(x, TILE_Y, TILE_W, TILE_H)
    }

    fn settings_button(&self) -> Rect {
        Rect::new(
            (W - SETTINGS_W) * 0.5,
            TILE_Y + TILE_H + 130.0,
            SETTINGS_W,
            60.0,
        )
    }

    fn go(&mut self, ctx: &mut Ctx) -> Next {
        match self.focus {
            Focus::Settings => Next::Settings,
            Focus::Mode(i) => {
                let Some(&mode) = self.modes.get(i) else {
                    return Next::Stay;
                };
                let session = ctx.traditional_session(mode);
                if ctx.session.as_ref() != Some(&session) {
                    ctx.wheel_memory.range = None;
                    ctx.played.clear();
                }
                ctx.session = Some(session);
                ctx.song_speed = crate::speed::NORMAL;
                Next::Wheel
            }
        }
    }

    fn step(&mut self, ctx: &Ctx, d: i32) {
        let n = self.modes.len() as i32;
        if let Focus::Mode(i) = self.focus {
            self.focus = Focus::Mode((i as i32 + d).clamp(0, n - 1) as usize);
        } else if !ctx.unlocked {
            self.focus = Focus::Mode(0);
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        if ctx.launchers_changed {
            // Hidden modes may have changed in Settings (by MCP or by hand).
            let modes = ctx.store.settings().launcher.visible_modes();
            if modes != self.modes {
                let cur = match self.focus {
                    Focus::Mode(i) => self.modes.get(i).copied(),
                    Focus::Settings => None,
                };
                self.modes = modes;
                if let Some(m) = cur {
                    let i = self.modes.iter().position(|x| *x == m).unwrap_or(0);
                    self.focus = Focus::Mode(i);
                }
            }
        }
        for i in inputs {
            if matches!(i.action, Action::Start | Action::Back) {
                match self
                    .flow
                    .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
                {
                    Some(FlowCommand::QuitGame) => return Next::Quit,
                    Some(FlowCommand::PlaySong) => return self.go(ctx),
                    _ => {}
                }
                continue;
            }
            if !i.pressed {
                continue;
            }
            match i.action {
                Action::Left => self.step(ctx, -1),
                Action::Right => self.step(ctx, 1),
                Action::Down if ctx.unlocked => self.focus = Focus::Settings,
                Action::Up if self.focus == Focus::Settings => {
                    self.focus = Focus::Mode(0);
                }
                _ => {}
            }
        }
        // Hold Back (Esc) quits; a tap does nothing here.
        if let Some(FlowCommand::QuitGame) = self.flow.update(FlowScreen::Wheel, ctx.now) {
            return Next::Quit;
        }
        self.update_mouse(ctx)
    }

    fn update_mouse(&mut self, ctx: &mut Ctx) -> Next {
        let scroll = ctx.pointer.take_scroll();
        if scroll != 0 {
            self.step(ctx, scroll);
        }
        if ctx.pointer.moved {
            if let Some(i) = (0..self.modes.len()).find(|&i| hit(ctx.pointer.pos, self.tile(i))) {
                self.focus = Focus::Mode(i);
            } else if ctx.unlocked && hit(ctx.pointer.pos, self.settings_button()) {
                self.focus = Focus::Settings;
            }
        }
        let Some(c) = ctx.pointer.take_click() else {
            return Next::Stay;
        };
        if let Some(i) = (0..self.modes.len()).find(|&i| self.tile(i).contains(c)) {
            self.focus = Focus::Mode(i);
            return self.go(ctx);
        }
        if ctx.unlocked && self.settings_button().contains(c) {
            return Next::Settings;
        }
        Next::Stay
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().menu_background);
        if let Some(logo) = ctx.logo {
            let h = logo.height_for(LOGO_W).min(240.0);
            let w = h * LOGO_W / logo.height_for(LOGO_W);
            let mut s = Sprite::new(logo.texture, [W * 0.5, 72.0 + h * 0.5], [w, h]);
            s.color = Color::WHITE;
            frame.sprite(&s);
        }
        ui::spaced(
            frame,
            f.heavy,
            "SELECT STYLE",
            W * 0.5,
            TILE_Y - 62.0,
            34.0,
            6.0,
            pal().text,
            Align::Center,
        );
        let ptr = ctx.pointer.pos;
        for (i, &m) in self.modes.iter().enumerate() {
            let t = self.tile(i);
            let sel = self.focus == Focus::Mode(i);
            let hot = hit(ptr, t);
            let (bg, bc, bw) = if sel {
                (pal().selection, pal().accent, 4.0)
            } else if hot {
                (pal().card_selected, pal().keycap, 2.0)
            } else {
                (pal().tile, pal().border_strong, 2.0)
            };
            ui::card(frame, t, 22.0, bg, bc, bw);
            let s = 1.9;
            ui::pad_diagram(frame, t.x + (t.w - 84.0 * s) * 0.5, t.y + 30.0, s, m);
            ui::spaced(
                frame,
                f.xbold,
                m.label(),
                t.x + t.w * 0.5,
                t.y + t.h - 62.0,
                26.0,
                2.0,
                if sel { pal().text } else { pal().label },
                Align::Center,
            );
            ui::label(
                frame,
                f.body,
                players_text(m),
                t.x + t.w * 0.5,
                t.y + t.h - 28.0,
                18.0,
                if sel { pal().muted } else { pal().faint },
                Align::Center,
            );
        }
        if ctx.unlocked {
            let r = self.settings_button();
            ui::text_button(
                frame,
                f,
                r,
                "Settings",
                24.0,
                false,
                self.focus == Focus::Settings,
                hit(ptr, r),
            );
        }
        // Key hints.
        let cy = H - 45.0;
        let mut x = 64.0;
        let mut items: Vec<(Cap<'_>, bool, &str)> = vec![
            (Cap::LeftRight, false, "Style"),
            (Cap::Text("START"), true, "Go to the songs"),
            (Cap::Text("HOLD BACK"), false, "Quit"),
        ];
        if ctx.unlocked {
            items.push((Cap::UpDown, false, "Settings"));
        }
        for (cap, filled, text) in items {
            x += ui::keycap(frame, f, x, cy, cap, filled, 68.0) + 10.0;
            ui::label(frame, f.body, text, x, cy, 19.0, pal().muted, Align::Left);
            x += frame.measure_text(f.body, text, 19.0)[0] + 40.0;
        }
        ui::label(
            frame,
            f.body,
            "On a song: Up/Down picks your difficulty \u{b7} press Start twice for modifiers",
            W - 64.0,
            cy,
            19.0,
            pal().faint,
            Align::Right,
        );
        ui::quit_hold(frame, ctx, self.flow.quit_progress(ctx.now));
    }
}

fn players_text(m: PlayMode) -> &'static str {
    match m {
        PlayMode::Solo => "1 player",
        PlayMode::Doubles => "1 player \u{b7} 8 panels",
        PlayMode::TwoPlayer => "2 players",
        PlayMode::ThreePlayer => "3 players",
        PlayMode::FourPlayer => "4 players",
        PlayMode::TwoPlayerDouble => "2 players \u{b7} 8 panels",
    }
}
