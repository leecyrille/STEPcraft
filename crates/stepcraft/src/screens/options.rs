//! Traditional menu: player options, opened by pressing Start twice on a
//! song (see the wheel). One column per player with Speed, Note skin, Fail
//! and Background rows. Each player moves in their own column with
//! Up/Down and changes a value with Left/Right (holding repeats), then
//! presses Start when ready; the song starts once everyone is ready. Back
//! takes a ready player back to editing, else returns to the wheel.
//!
//! What a player picks is kept per player slot (P1-P4) until the game
//! restarts ([`crate::app::PlayerOptions`]); nothing is saved. The speed
//! starts at `settings.launcher.default_speed_pN` until it is changed here.
//!
//! Mouse: click a value's arrows to change it, click Start to play, right
//! click goes back.

use stepcraft_config::bindings::Action;
use stepcraft_config::SpeedMod;
use stepcraft_render::{Align, Frame, Rect};

use super::{Next, PlayRequest};
use crate::app::{Ctx, Input};
use crate::theme::{self, pal, player_color, H, W};
use crate::ui::{self, hit, Cap, Dir};

const ROWS: [Row; 4] = [Row::Speed, Row::NoteSkin, Row::Fail, Row::Background];
const COL_TOP: f32 = 250.0;
const COL_H: f32 = 600.0;
const ROW_Y0: f32 = 120.0;
const ROW_STEP: f32 = 104.0;
const REPEAT_DELAY: f64 = 0.40;
const REPEAT_EVERY: f64 = 0.06;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Speed,
    NoteSkin,
    Fail,
    Background,
}

impl Row {
    fn label(self) -> &'static str {
        match self {
            Row::Speed => "SPEED",
            Row::NoteSkin => "NOTE SKIN",
            Row::Fail => "FAIL",
            Row::Background => "BACKGROUND",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Repeat {
    action: Action,
    next: f64,
}

pub struct OptionsScreen {
    request: PlayRequest,
    players: usize,
    cursor: [usize; 4],
    ready: [bool; 4],
    repeat: [Option<Repeat>; 4],
    /// Note skins to pick from: (name, label).
    skins: Vec<(String, String)>,
}

/// Speeds Left/Right step through: 0.25X-8X in 0.25 steps, then C100-C1000
/// in 50s, then M100-M1000 in 50s. A speed between steps (typed in a file or by MCP) moves to the
/// next one in the direction pressed.
pub fn step_speed(cur: SpeedMod, dir: i32) -> SpeedMod {
    let list: Vec<SpeedMod> = (1..=32)
        .map(|i| SpeedMod::X(i as f32 * 0.25))
        .chain((2..=20).map(|i| SpeedMod::C(i * 50)))
        .chain((2..=20).map(|i| SpeedMod::M(i * 50)))
        .collect();
    let key = |s: &SpeedMod| match *s {
        SpeedMod::X(x) => x as f64,
        SpeedMod::C(c) => 1000.0 + f64::from(c),
        SpeedMod::M(m) => 3000.0 + f64::from(m),
    };
    let k = key(&cur);
    let i = if dir > 0 {
        list.iter().position(|s| key(s) > k + 1e-6)
    } else {
        list.iter().rposition(|s| key(s) < k - 1e-6)
    };
    i.map_or(cur, |i| list[i])
}

impl OptionsScreen {
    pub fn new(ctx: &mut Ctx, request: PlayRequest) -> Self {
        let players = ctx.session.as_ref().map_or(1, |s| s.players()).min(4);
        let skins = ctx
            .store
            .noteskins()
            .into_iter()
            .map(|k| (k.name, k.label))
            .collect();
        OptionsScreen {
            request,
            players,
            cursor: [0; 4],
            ready: [false; 4],
            repeat: [None; 4],
            skins,
        }
    }

    fn speed(ctx: &Ctx, p: usize) -> SpeedMod {
        ctx.player_options[p]
            .speed
            .unwrap_or_else(|| ctx.store.settings().launcher.default_speed(p as u8 + 1))
    }

    fn skin_label(&self, name: &str) -> String {
        self.skins
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map_or_else(|| name.to_string(), |(_, l)| l.clone())
    }

    fn value(&self, ctx: &Ctx, p: usize, row: Row) -> String {
        let o = &ctx.player_options[p];
        match row {
            Row::Speed => Self::speed(ctx, p).to_string(),
            Row::NoteSkin => match &o.noteskin {
                Some(n) => self.skin_label(n),
                None => {
                    let g = &ctx.store.settings().gameplay;
                    self.skin_label(g.noteskin_for(p as u8 + 1))
                }
            },
            Row::Fail => if o.fail_off { "Off" } else { "On" }.into(),
            Row::Background => format!(
                "{:.0}%",
                o.brightness
                    .unwrap_or(stepcraft_config::launchers::DEFAULT_BRIGHTNESS)
                    * 100.0
            ),
        }
    }

    /// Left/Right on player `p`'s row.
    fn change(&mut self, ctx: &mut Ctx, p: usize, row: Row, dir: i32) {
        match row {
            Row::Speed => {
                let next = step_speed(Self::speed(ctx, p), dir);
                ctx.player_options[p].speed = Some(next);
            }
            Row::NoteSkin => {
                if self.skins.is_empty() {
                    return;
                }
                let cur = ctx.player_options[p].noteskin.clone().unwrap_or_else(|| {
                    ctx.store
                        .settings()
                        .gameplay
                        .noteskin_for(p as u8 + 1)
                        .to_string()
                });
                let n = self.skins.len() as i32;
                let i = self
                    .skins
                    .iter()
                    .position(|(k, _)| k.eq_ignore_ascii_case(&cur))
                    .map_or(if dir > 0 { -1 } else { 0 }, |i| i as i32);
                let next = self.skins[(i + dir).rem_euclid(n) as usize].0.clone();
                ctx.player_options[p].noteskin = Some(next);
            }
            Row::Fail => {
                let o = &mut ctx.player_options[p];
                o.fail_off = !o.fail_off;
            }
            Row::Background => {
                let o = &mut ctx.player_options[p];
                let cur = o
                    .brightness
                    .unwrap_or(stepcraft_config::launchers::DEFAULT_BRIGHTNESS);
                let v = ((cur * 10.0).round() + dir as f32).clamp(0.0, 10.0) / 10.0;
                o.brightness = Some(v);
            }
        }
        self.ready[p] = false;
        Self::apply(ctx);
    }

    /// Rebuilds the session from the players' options (gameplay reads it).
    fn apply(ctx: &mut Ctx) {
        if let Some(mode) = ctx.session.as_ref().map(|s| s.mode) {
            ctx.session = Some(ctx.traditional_session(mode));
        }
    }

    fn all_ready(&self) -> bool {
        self.ready.iter().take(self.players).all(|r| *r)
    }

    fn play(&self, ctx: &mut Ctx) -> Next {
        Self::apply(ctx);
        Next::Play(self.request.clone())
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        for i in inputs {
            let p = usize::from(i.player.max(1)) - 1;
            if p >= self.players {
                continue;
            }
            if !i.pressed {
                if self.repeat[p].is_some_and(|r| r.action == i.action) {
                    self.repeat[p] = None;
                }
                continue;
            }
            let row = ROWS[self.cursor[p]];
            match i.action {
                Action::Start => {
                    self.ready[p] = true;
                    if self.all_ready() {
                        return self.play(ctx);
                    }
                }
                Action::Back => {
                    if self.ready[p] {
                        self.ready[p] = false;
                    } else {
                        return Next::Wheel;
                    }
                }
                Action::Up => {
                    self.cursor[p] = self.cursor[p].saturating_sub(1);
                    self.ready[p] = false;
                }
                Action::Down => {
                    self.cursor[p] = (self.cursor[p] + 1).min(ROWS.len() - 1);
                    self.ready[p] = false;
                }
                Action::Left | Action::Right => {
                    let dir = if i.action == Action::Left { -1 } else { 1 };
                    self.change(ctx, p, row, dir);
                    if matches!(row, Row::Speed | Row::Background) {
                        self.repeat[p] = Some(Repeat {
                            action: i.action,
                            next: i.time + REPEAT_DELAY,
                        });
                    }
                }
                _ => {}
            }
        }
        for p in 0..self.players {
            if let Some(r) = self.repeat[p] {
                if ctx.now >= r.next {
                    let dir = if r.action == Action::Left { -1 } else { 1 };
                    let row = ROWS[self.cursor[p]];
                    self.change(ctx, p, row, dir);
                    self.repeat[p] = Some(Repeat {
                        next: r.next + REPEAT_EVERY,
                        ..r
                    });
                }
            }
        }
        self.update_mouse(ctx)
    }

    fn column(&self, p: usize) -> Rect {
        let n = self.players as f32;
        let gap = 32.0;
        let w = ((W - 128.0 - gap * (n - 1.0)) / n).min(520.0);
        let total = n * w + (n - 1.0) * gap;
        Rect::new((W - total) * 0.5 + p as f32 * (w + gap), COL_TOP, w, COL_H)
    }

    /// The ◀ and ▶ buttons of player `p`'s row `r`.
    fn arrows(&self, p: usize, r: usize) -> [Rect; 2] {
        let c = self.column(p);
        let y = c.y + ROW_Y0 + r as f32 * ROW_STEP + 26.0;
        [
            Rect::new(c.x + 24.0, y, 48.0, 48.0),
            Rect::new(c.x + c.w - 72.0, y, 48.0, 48.0),
        ]
    }

    fn start_button(&self) -> Rect {
        Rect::new((W - 300.0) * 0.5, COL_TOP + COL_H + 40.0, 300.0, 64.0)
    }

    fn update_mouse(&mut self, ctx: &mut Ctx) -> Next {
        if ctx.pointer.take_right_click() {
            return Next::Wheel;
        }
        let Some(c) = ctx.pointer.take_click() else {
            return Next::Stay;
        };
        if self.start_button().contains(c) {
            return self.play(ctx);
        }
        for p in 0..self.players {
            for (r, row) in ROWS.iter().enumerate() {
                let [l, rt] = self.arrows(p, r);
                if l.contains(c) || rt.contains(c) {
                    self.cursor[p] = r;
                    self.change(ctx, p, *row, if l.contains(c) { -1 } else { 1 });
                    return Next::Stay;
                }
            }
        }
        Next::Stay
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        theme::backdrop(frame);
        ui::spaced(
            frame,
            f.heavy,
            "PLAYER OPTIONS",
            W * 0.5,
            96.0,
            40.0,
            6.0,
            pal().text,
            Align::Center,
        );
        let song = ctx.library.songs.get(self.request.song);
        if let Some(m) = song {
            let t = theme::fit_text(frame, f.medium, &m.summary.title, 28.0, W - 200.0);
            ui::label(
                frame,
                f.medium,
                &t,
                W * 0.5,
                160.0,
                28.0,
                pal().muted,
                Align::Center,
            );
        }
        let ptr = ctx.pointer.pos;
        for p in 0..self.players {
            let c = self.column(p);
            let pc = player_color(p + 1);
            ui::card(frame, c, 24.0, pal().card.with_alpha(0.96), pc, 3.0);
            // Header: P1 and their chart.
            ui::label(
                frame,
                f.heavy,
                &format!("P{}", p + 1),
                c.x + 28.0,
                c.y + 50.0,
                36.0,
                pc,
                Align::Left,
            );
            let chart = song.and_then(|m| {
                let idx = *self.request.charts.get(p).or(self.request.charts.first())?;
                m.summary.charts.iter().find(|ch| ch.index == idx)
            });
            if let Some(ch) = chart {
                let d = format!("{} {}", capitalize(ch.difficulty.as_str()), ch.meter);
                ui::label(
                    frame,
                    f.semi,
                    &d,
                    c.x + c.w - 28.0,
                    c.y + 50.0,
                    24.0,
                    pal().label,
                    Align::Right,
                );
            }
            for (r, row) in ROWS.iter().enumerate() {
                let y = c.y + ROW_Y0 + r as f32 * ROW_STEP;
                let sel = self.cursor[p] == r && !self.ready[p];
                if sel {
                    let rr = Rect::new(c.x + 12.0, y - 8.0, c.w - 24.0, ROW_STEP - 8.0);
                    frame.round_rect(rr, 16.0, pal().selection);
                    frame.round_border(rr, 16.0, 2.0, pc);
                }
                ui::spaced(
                    frame,
                    f.bold,
                    row.label(),
                    c.x + c.w * 0.5,
                    y + 12.0,
                    15.0,
                    3.0,
                    pal().label,
                    Align::Center,
                );
                let [l, rt] = self.arrows(p, r);
                ui::arrow_button(frame, l, Dir::Left, true, hit(ptr, l) || sel);
                ui::arrow_button(frame, rt, Dir::Right, true, hit(ptr, rt) || sel);
                let v = self.value(ctx, p, *row);
                let v = theme::fit_text(frame, f.bold, &v, 30.0, c.w - 200.0);
                ui::label(
                    frame,
                    f.bold,
                    &v,
                    c.x + c.w * 0.5,
                    l.y + l.h * 0.5,
                    30.0,
                    if sel { pal().text } else { pal().muted },
                    Align::Center,
                );
            }
            // Ready line at the bottom of the column.
            let ry = c.y + c.h - 44.0;
            let (text, col) = if self.ready[p] {
                ("READY \u{2713}", pc)
            } else {
                ("Press START when ready", pal().faint)
            };
            ui::label(
                frame,
                f.bold,
                text,
                c.x + c.w * 0.5,
                ry,
                22.0,
                col,
                Align::Center,
            );
        }
        let b = self.start_button();
        ui::text_button(
            frame,
            f,
            b,
            "Start the song",
            24.0,
            true,
            false,
            hit(ptr, b),
        );
        // Key hints.
        let cy = H - 45.0;
        let mut x = 64.0;
        let items: [(Cap<'_>, bool, &str); 4] = [
            (Cap::UpDown, false, "Option"),
            (Cap::LeftRight, false, "Change"),
            (Cap::Text("START"), true, "Ready"),
            (Cap::Text("BACK"), false, "Back to the songs"),
        ];
        for (cap, filled, text) in items {
            x += ui::keycap(frame, f, x, cy, cap, filled, 68.0) + 10.0;
            ui::label(frame, f.body, text, x, cy, 19.0, pal().muted, Align::Left);
            x += frame.measure_text(f.body, text, 19.0)[0] + 40.0;
        }
        ui::label(
            frame,
            f.body,
            "Kept for each player until the game restarts",
            W - 64.0,
            cy,
            19.0,
            pal().faint,
            Align::Right,
        );
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::step_speed;
    use stepcraft_config::SpeedMod;

    #[test]
    fn speed_steps() {
        assert_eq!(step_speed(SpeedMod::X(1.0), 1), SpeedMod::X(1.25));
        assert_eq!(step_speed(SpeedMod::X(1.0), -1), SpeedMod::X(0.75));
        assert_eq!(step_speed(SpeedMod::X(0.25), -1), SpeedMod::X(0.25));
        assert_eq!(step_speed(SpeedMod::X(8.0), 1), SpeedMod::C(100));
        assert_eq!(step_speed(SpeedMod::C(100), -1), SpeedMod::X(8.0));
        assert_eq!(step_speed(SpeedMod::C(1000), 1), SpeedMod::M(100));
        assert_eq!(step_speed(SpeedMod::M(1000), 1), SpeedMod::M(1000));
        assert_eq!(step_speed(SpeedMod::X(1.1), 1), SpeedMod::X(1.25));
        assert_eq!(step_speed(SpeedMod::C(470), -1), SpeedMod::C(450));
    }
}
