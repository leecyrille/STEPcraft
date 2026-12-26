//! The screen where a practice is set up (docs/SPEC.md "Practice a
//! section"): the whole song on a time bar as wide as the screen with the
//! section marked on it, the choices as rows, and the section's steps on a
//! loop.
//!
//! A dance pad reaches everything through the rows (Up/Down, Left/Right,
//! Start, Back). A mouse can also grab the section on the bar, stretch it by
//! its ends, mark a new one, scroll and click the buttons (Lee, Dec 26: "try
//! to make it workable with pad only, but awesome if you have a mouse
//! available").

use stepcraft_config::bindings::Action;
use stepcraft_gameplay::{FlowCommand, Screen as FlowScreen};
use stepcraft_render::{Align, Color, Frame, Rect};

use super::super::pause::Row;
use super::super::{arrows_ahead, versus, GameplayScreen, State};
use super::{Practice, Section, MEASURE};
use crate::app::Ctx;
use crate::busiest;
use crate::screens::Next;
use crate::speed;
use crate::theme::{self, pal, player_color, H, W};
use crate::ui::{self, Cap, Dir};

/// Left and right margin: small, for the longest time bar.
const X: f32 = 40.0;
const BANNER: Rect = Rect::new(X, 28.0, 300.0, 94.0);
/// The time bar's card, and the bar itself in it: the section's times go
/// above, the song's below.
const CARD: Rect = Rect::new(X, 144.0, W - 2.0 * X, 250.0);
const TRACK: Rect = Rect::new(X + 24.0, 196.0, W - 2.0 * X - 48.0, 150.0);
/// Between the time bar and the key hints.
const TOP: f32 = 414.0;
const BOTTOM: f32 = 1004.0;
const GAP: f32 = 24.0;
const ROW_H: f32 = 104.0;
const ROW_GAP: f32 = 12.0;
const BUTTON_H: f32 = 118.0;
const LEAVE_W: f32 = 300.0;
/// The ◀ and ▶ of a row, and the room for the value between them.
const STEP: f32 = 76.0;
const VALUE_W: f32 = 380.0;
/// Height of one colour in the section's bars.
const SLICE: f32 = 12.0;
/// How far around an end of the section the mouse grabs it.
const GRIP: f32 = 18.0;
/// Pixels the mouse moves before a press on the bar marks a new section.
const SLACK: f32 = 8.0;

/// What the mouse holds on the time bar (measures of the song, in parts).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Grab {
    /// The section, this far from its start.
    Section(f64),
    Start,
    End,
    /// Empty song: where it was pressed (pixels, measures), and whether it
    /// has moved far enough to mark a new section.
    Song(f32, f64, bool),
}

impl Section {
    /// Starts at `start`, as long as it is.
    fn place(&mut self, start: f64) {
        self.start = start.round() as i32;
        self.shift(0);
    }

    /// `at` in its middle.
    fn center(&mut self, at: f64) {
        self.place(at - f64::from(self.len) * 0.5);
    }

    /// Its start or end moves to `at`, the other one stays.
    fn stretch(&mut self, at: f64, end: bool) {
        let at = at.round() as i32;
        let to = self.start + self.len;
        if end {
            self.len = at.clamp(self.start + 1, self.total) - self.start;
        } else {
            self.start = at.clamp(0, to - 1);
            self.len = to - self.start;
        }
    }

    /// Every measure touched from `a` to `b`.
    fn mark(&mut self, a: f64, b: f64) {
        let last = f64::from(self.total);
        let from = a.min(b).clamp(0.0, last - 1.0).floor();
        let to = a.max(b).clamp(from + 1.0, last).ceil();
        self.start = from as i32;
        self.len = (to - from) as i32;
    }
}

impl Practice {
    /// The song's first and last moment on the time bar.
    fn whole(&self) -> (f64, f64) {
        (self.at(0), self.at(self.section.total))
    }

    fn x_of(&self, t: f64) -> f32 {
        let (a, b) = self.whole();
        TRACK.x + TRACK.w * (((t - a) / (b - a).max(0.001)) as f32).clamp(0.0, 1.0)
    }

    fn time_at(&self, x: f32) -> f64 {
        let (a, b) = self.whole();
        a + (b - a) * f64::from(((x - TRACK.x) / TRACK.w).clamp(0.0, 1.0))
    }

    /// Measures from the bar's start to `x`.
    fn measure_at(&self, x: f32) -> f64 {
        let beat = self.timing.beat_at_time(self.time_at(x));
        beat / MEASURE - f64::from(self.first)
    }

    /// The section's left and right edge on the bar.
    fn edges(&self) -> (f32, f32) {
        let (from, to) = self.span();
        let a = self.x_of(from);
        (a, self.x_of(to).max(a + 4.0))
    }

    /// What a press at `x` takes hold of.
    fn grab_at(&self, x: f32) -> Grab {
        let (a, b) = self.edges();
        // A short section keeps a middle to move it by.
        let inner = GRIP.min((b - a) * 0.3);
        if (a - GRIP..=a + inner).contains(&x) {
            Grab::Start
        } else if (b - inner..=b + GRIP).contains(&x) {
            Grab::End
        } else if (a..b).contains(&x) {
            Grab::Section(self.measure_at(x) - f64::from(self.section.start))
        } else {
            Grab::Song(x, self.measure_at(x), false)
        }
    }

    /// The mouse is at `x` with `grab` held; it was let go if `over`.
    fn drag(&mut self, grab: Grab, x: f32, over: bool) {
        let at = self.measure_at(x);
        let mut next = grab;
        match grab {
            Grab::Section(off) => self.section.place(at - off),
            Grab::Start => self.section.stretch(at, false),
            Grab::End => self.section.stretch(at, true),
            Grab::Song(from, anchor, moved) => {
                let moved = moved || (x - from).abs() > SLACK;
                if moved {
                    self.section.mark(anchor, at);
                } else if over {
                    // A click: the section goes there.
                    self.section.center(at);
                }
                next = Grab::Song(from, anchor, moved);
            }
        }
        self.grab = (!over).then_some(next);
    }
}

/// Seconds between the times under a bar for `length` seconds.
fn tick_every(length: f64) -> f64 {
    let steps = [5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0];
    let fits = |s: &f64| length / s <= 16.0;
    steps.into_iter().find(fits).unwrap_or(600.0)
}

impl GameplayScreen {
    /// The setup is up.
    pub(in super::super) fn in_setup(&self) -> bool {
        self.practice.is_some() && self.flow_screen() == FlowScreen::Paused
    }

    /// The mouse does something here: a practice, not a song being played.
    pub fn takes_mouse(&self) -> bool {
        self.practice.is_some() && !matches!(self.state, State::Loading(_))
    }

    /// Right edge of the rows, and where the steps go beside them.
    fn setup_split(&self) -> (f32, Rect) {
        let w = if self.players.len() == 1 && self.columns <= 4 {
            busiest::PANEL_W
        } else {
            840.0
        };
        let steps = Rect::new(W - X - w, TOP, w, BOTTOM - TOP);
        (steps.x - GAP, steps)
    }

    fn setup_rows(&self) -> Vec<(Row, Rect)> {
        let w = self.setup_split().0 - X;
        let place = |(i, row)| {
            let y = TOP + i as f32 * (ROW_H + ROW_GAP);
            (row, Rect::new(X, y, w, ROW_H))
        };
        Row::PRACTICE.into_iter().enumerate().map(place).collect()
    }

    /// The Play and Leave buttons.
    fn setup_buttons(&self) -> (Rect, Rect) {
        let (right, y) = (self.setup_split().0, BOTTOM - BUTTON_H);
        let leave = Rect::new(right - LEAVE_W, y, LEAVE_W, BUTTON_H);
        let play = Rect::new(X, y, leave.x - ROW_GAP - X, BUTTON_H);
        (play, leave)
    }

    /// The mouse in a practice, every frame.
    pub(in super::super) fn update_practice_mouse(&mut self, ctx: &mut Ctx) -> Next {
        if !self.takes_mouse() {
            return Next::Stay;
        }
        if !self.in_setup() {
            // Any click brings the setup back, or goes on after a break.
            let right = ctx.pointer.take_right_click();
            if ctx.pointer.take_click().is_some() || right {
                let cmd = if matches!(self.state, State::Paused) {
                    FlowCommand::Unpause
                } else {
                    FlowCommand::Pause
                };
                return self.command(ctx, cmd);
            }
            return Next::Stay;
        }
        if ctx.pointer.take_right_click() {
            return self.command(ctx, FlowCommand::ExitToWheel);
        }
        let pos = ctx.pointer.pos;
        let rows = self.setup_rows();
        let over = rows.iter().position(|(_, r)| ui::hit(pos, *r));
        if ctx.pointer.moved && over.is_some() {
            self.players[0].pick.cursor = over;
        }
        if let Some((point, again)) = ctx.pointer.take_press() {
            let (play, leave) = self.setup_buttons();
            let at = Some(point);
            if let Some(i) = rows.iter().position(|(_, r)| ui::hit(at, *r)) {
                self.press_row(ctx, i, rows[i], at, again);
            } else if again {
            } else if ui::hit(at, play) {
                return self.command(ctx, FlowCommand::Unpause);
            } else if ui::hit(at, leave) {
                return self.command(ctx, FlowCommand::ExitToWheel);
            } else if let (true, Some(p)) = (ui::hit(at, CARD), &mut self.practice) {
                let grab = p.grab_at(point[0]);
                p.grab = Some(grab);
                // The row that does the same.
                let row = matches!(grab, Grab::Start | Grab::End);
                self.players[0].pick.cursor = Some(usize::from(row));
            }
        }
        if let Some(p) = &mut self.practice {
            let up = ctx.pointer.release.is_some() || !ctx.pointer.down;
            match (p.grab, ctx.pointer.release.or(pos)) {
                (Some(grab), Some(at)) => p.drag(grab, at[0], up),
                (Some(_), None) if up => p.grab = None,
                _ => {}
            }
        }
        // Up is more, on the bar and on a row.
        let on_bar = ui::hit(pos, CARD);
        if on_bar || over.is_some() {
            let side = ctx.pointer.wheel_x;
            let up = -ctx.pointer.take_scroll();
            if let Some(p) = self.practice.as_mut().filter(|_| on_bar) {
                p.shift(side);
                for _ in 0..up.abs().min(4) {
                    p.resize(up.signum());
                }
            } else if up != 0 {
                self.players[0].pick.cursor = over;
                for _ in 0..up.abs().min(4) {
                    let a = if up > 0 { Action::Right } else { Action::Left };
                    self.pause_arrow(0, a, ctx.now);
                }
            }
        }
        Next::Stay
    }

    /// The mouse pressed row `i`, or still holds it (`again`).
    fn press_row(
        &mut self,
        ctx: &Ctx,
        i: usize,
        (row, r): (Row, Rect),
        at: Option<[f32; 2]>,
        again: bool,
    ) {
        self.players[0].pick.cursor = Some(i);
        let [less, more] = steppers(r);
        if ui::hit(at, less) && (row != Row::Clap || !again) {
            self.pause_arrow(0, Action::Left, ctx.now);
        } else if ui::hit(at, more) && (row != Row::Clap || !again) || row == Row::Clap && !again {
            self.pause_arrow(0, Action::Right, ctx.now);
        }
    }

    // ---- drawing ---------------------------------------------------------

    pub(in super::super) fn draw_setup(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let Some(practice) = &self.practice else {
            return;
        };
        frame.rect(Rect::new(0.0, 0.0, W, H), Color::rgba(0.0, 0.0, 0.0, 0.5));
        self.draw_setup_header(ctx, frame, practice);
        self.draw_time_bar(ctx, frame, practice);
        for (i, (row, r)) in self.setup_rows().into_iter().enumerate() {
            self.draw_setup_row(ctx, frame, practice, i, row, r);
        }
        self.draw_setup_buttons(ctx, frame);
        let (_, steps) = self.setup_split();
        let n = self.players.len();
        // As far ahead as in the song, or a little more to fill the height.
        let ahead = arrows_ahead(n, self.columns).max(busiest::ahead_in(steps, n, self.columns));
        self.busiest
            .draw(ctx, frame, steps, 0..self.busiest.len(), ahead);
        self.draw_setup_hints(ctx, frame);
    }

    fn draw_setup_header(&self, ctx: &Ctx, frame: &mut Frame<'_>, practice: &Practice) {
        let f = &ctx.fonts;
        self.draw_banner(ctx, frame, BANNER);
        let (x, y) = (BANNER.x + BANNER.w + 24.0, BANNER.y);
        let white = pal().text;
        ui::spaced(
            frame,
            f.xbold,
            "PRACTICE A SECTION",
            x,
            y + 12.0,
            18.0,
            4.0,
            pal().accent,
            Align::Left,
        );
        let song = &self.meta.summary;
        let title = theme::fit_text(frame, f.semi, &song.title, 42.0, 800.0);
        ui::label(frame, f.semi, &title, x, y + 48.0, 42.0, white, Align::Left);
        let bpm = self.meta.bpm_label_at(self.speed_pick());
        let line = format!("{} \u{b7} {bpm} BPM", song.artist);
        let line = theme::fit_text(frame, f.semi, &line, 20.0, 800.0);
        ui::label(frame, f.semi, &line, x, y + 83.0, 20.0, white, Align::Left);

        // How it went, as long as it is the same section and speed.
        let right = W - X;
        let same = practice.played == Some((practice.section, self.speed_pick()));
        if !same || practice.count == 0 {
            let note = "Practice saves no scores";
            ui::label(
                frame,
                f.body,
                note,
                right,
                y + 47.0,
                20.0,
                white,
                Align::Right,
            );
            return;
        }
        let head = match practice.count {
            1 => "BEST OF 1 PASS".to_string(),
            n => format!("BEST OF {n} PASSES"),
        };
        ui::spaced(
            frame,
            f.xbold,
            &head,
            right,
            y + 12.0,
            16.0,
            3.0,
            white,
            Align::Right,
        );
        let mut rx = right;
        for (p, passes) in practice.passes.iter().enumerate().rev() {
            let best = passes
                .best
                .map_or("\u{2013}".into(), |b| format!("{b:.2}%"));
            let color = if self.players.len() == 1 {
                white
            } else {
                player_color(p + 1)
            };
            ui::label(
                frame,
                f.heavy,
                &best,
                rx,
                y + 56.0,
                40.0,
                color,
                Align::Right,
            );
            rx -= frame.measure_text(f.heavy, &best, 40.0)[0] + 28.0;
        }
    }

    /// The whole song: how busy it is, the section on it, and where the loop
    /// is now.
    fn draw_time_bar(&self, ctx: &Ctx, frame: &mut Frame<'_>, practice: &Practice) {
        let f = &ctx.fonts;
        let white = pal().text;
        frame.round_rect(CARD, 18.0, Color::rgba(0.0, 0.0, 0.0, 0.82));
        ui::gradient_border(frame, CARD, 18.0, 1.5, &ui::ring_quiet());

        // Times under the bar.
        let (start, end) = practice.whole();
        let below = TRACK.y + TRACK.h;
        let every = tick_every(end - start);
        let mut t = (start / every).ceil() * every;
        while t <= end {
            let x = practice.x_of(t);
            frame.rect(Rect::new(x - 1.0, below, 2.0, 10.0), white.with_alpha(0.5));
            // Not cut off by the card's ends.
            let tx = x.clamp(TRACK.x + 14.0, TRACK.x + TRACK.w - 14.0);
            let text = busiest::clock(t);
            ui::label(
                frame,
                f.semi,
                &text,
                tx,
                below + 26.0,
                18.0,
                white,
                Align::Center,
            );
            t += every;
        }

        let (a, b) = practice.edges();
        let part = Rect::new(a, TRACK.y, b - a, TRACK.h);
        let [c0, c1, c2] = ui::hot_colors();
        let hot = [(0.1, c0), (0.5, c1), (0.9, c2)];
        frame.round_rect(TRACK, 8.0, white.with_alpha(0.05));
        ui::glow(frame, part, 8.0, [0.0, 0.0], 22.0, c0, 0.55);
        frame.round_rect(part, 8.0, Color::hex(0x120812));
        frame.round_rect(part, 8.0, c0.with_alpha(0.2));
        let w = TRACK.w / practice.map.len() as f32;
        for (k, v) in practice.map.iter().enumerate() {
            let h = (TRACK.h - 12.0) * v;
            if h < 1.0 {
                continue;
            }
            let x = TRACK.x + k as f32 * w;
            let mid = x + w * 0.5;
            if !(a..=b).contains(&mid) {
                let bar = Rect::new(x + 1.0, below - h, w - 2.0, h);
                frame.rect(bar, white.with_alpha(0.3));
                continue;
            }
            // Hotter the higher it goes.
            let mut y = 0.0;
            while y < h {
                let slice = SLICE.min(h - y);
                let bar = Rect::new(x + 1.0, below - y - slice, w - 2.0, slice);
                frame.rect(bar, ui::gradient_at(&hot, y / TRACK.h));
                y += SLICE;
            }
        }

        // Where the loop is.
        if let Some(t) = self.busiest.position(ctx.now) {
            if t >= start && t <= end {
                let x = practice.x_of(t);
                let line = Rect::new(x - 1.5, TRACK.y, 3.0, TRACK.h);
                ui::glow(frame, line, 2.0, [0.0, 0.0], 10.0, Color::WHITE, 0.6);
                frame.rect(line, Color::WHITE);
            }
        }

        // The section's frame and its two grips.
        let pos = ctx.pointer.pos.filter(|p| ui::hit(Some(*p), CARD));
        let held = practice.grab;
        let under = held.or_else(|| pos.map(|p| practice.grab_at(p[0])));
        let levels = self.levels();
        let on = |row| (0..self.players.len()).any(|p| self.row_at(p, &levels) == Some(row));
        let moving = on(Row::Section) || matches!(under, Some(Grab::Section(_)));
        let edge = if moving { white } else { c0 };
        frame.round_border(part, 8.0, 3.0, edge);
        for (x, lit) in [
            (a, matches!(under, Some(Grab::Start))),
            (b, matches!(under, Some(Grab::End)) || on(Row::Length)),
        ] {
            let grip = Rect::new(x - 8.0, TRACK.y + TRACK.h * 0.5 - 32.0, 16.0, 64.0);
            if lit {
                ui::glow(frame, grip, 8.0, [0.0, 0.0], 16.0, c2, 0.9);
            }
            frame.round_rect(grip, 8.0, if lit { c2 } else { white });
            for dx in [-2.5, 2.5] {
                let line = Rect::new(x + dx - 1.0, grip.y + 20.0, 2.0, 24.0);
                frame.rect(line, Color::rgba(0.0, 0.0, 0.0, 0.7));
            }
        }

        // Its times on a tab over it, inside the card.
        let (text, _) = practice.section_label();
        let tw = frame.measure_text(f.bold, &text, 22.0)[0] + 32.0;
        let tx = ((a + b - tw) * 0.5).clamp(TRACK.x, TRACK.x + TRACK.w - tw);
        let tab = Rect::new(tx, TRACK.y - 42.0, tw, 34.0);
        frame.round_rect(tab, 10.0, c0);
        ui::label(
            frame,
            f.bold,
            &text,
            tab.x + tw * 0.5,
            tab.y + tab.h * 0.5,
            22.0,
            ui::text_on(c0, 0.6),
            Align::Center,
        );

        // The time under the mouse.
        if let (Some(p), None) = (pos, held) {
            let x = p[0].clamp(TRACK.x, TRACK.x + TRACK.w);
            let line = Rect::new(x - 1.0, TRACK.y, 2.0, TRACK.h);
            frame.rect(line, white.with_alpha(0.6));
            let text = busiest::clock(practice.time_at(x));
            let chip = Rect::new(
                (x - 36.0).clamp(TRACK.x, TRACK.x + TRACK.w - 72.0),
                below + 10.0,
                72.0,
                32.0,
            );
            frame.round_rect(chip, 8.0, white);
            ui::label(
                frame,
                f.bold,
                &text,
                chip.x + 36.0,
                chip.y + 16.0,
                20.0,
                Color::BLACK,
                Align::Center,
            );
        }
    }

    fn draw_setup_row(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        practice: &Practice,
        i: usize,
        row: Row,
        r: Rect,
    ) {
        let f = &ctx.fonts;
        let white = pal().text;
        let on: Vec<usize> = (0..self.players.len())
            .filter(|p| self.players[*p].pick.cursor == Some(i))
            .collect();
        let alone = self.players.len() == 1;
        let rate = self.speed_pick();
        let (name, about, value, note, more) = match row {
            Row::Section => {
                let (text, more) = practice.section_label();
                let s = &practice.section;
                let (a, b) = (s.start + 1, s.start + s.len);
                let note = if a == b {
                    format!("measure {a} of {}", s.total)
                } else {
                    format!("measures {a} \u{2013} {b} of {}", s.total)
                };
                ("SECTION", "Where in the song it is", text, note, more)
            }
            Row::Length => {
                let (text, secs, more) = practice.length_label(rate);
                ("LENGTH", "How much of the song to loop", text, secs, more)
            }
            Row::Speed => {
                let bpm = format!("{} BPM", self.meta.bpm_label_at(rate));
                let more = [speed::step(rate, -1) < rate, speed::step(rate, 1) > rate];
                (
                    "SONG SPEED",
                    "Slow it down, then build back up",
                    speed::label(rate),
                    bpm,
                    more,
                )
            }
            _ => {
                let text = if practice.claps() { "ON" } else { "OFF" };
                (
                    "CLAP ON ARROWS",
                    "Hear when every step is due",
                    text.into(),
                    String::new(),
                    [true; 2],
                )
            }
        };
        if let (false, Some(p)) = (alone, on.first()) {
            ui::glow(frame, r, 16.0, [0.0, 0.0], 16.0, player_color(p + 1), 0.35);
        } else if !on.is_empty() {
            ui::glow(frame, r, 16.0, [0.0, 0.0], 18.0, pal().accent, 0.4);
        }
        frame.round_rect(r, 16.0, Color::rgba(0.0, 0.0, 0.0, 0.82));
        match on.first() {
            None => ui::gradient_border(frame, r, 16.0, 1.5, &ui::ring_quiet()),
            Some(_) if alone => ui::gradient_border(frame, r, 16.0, 3.0, &ui::ring_hot()),
            Some(p) => frame.round_border(r, 16.0, 3.0, player_color(p + 1)),
        }
        let (x, cy) = (r.x + 32.0, r.y + r.h * 0.5);
        ui::spaced(
            frame,
            f.xbold,
            name,
            x,
            cy - 16.0,
            28.0,
            2.0,
            white,
            Align::Left,
        );
        if !alone {
            let nx = x + ui::spaced_width(frame, f.xbold, name, 28.0, 2.0);
            ui::player_chips(frame, f, &on, nx + 16.0, cy - 16.0, 28.0);
        }
        ui::label(frame, f.body, about, x, cy + 20.0, 20.0, white, Align::Left);

        let [less, plus] = steppers(r);
        let pos = ctx.pointer.pos;
        for (b, dir, enabled) in [(less, Dir::Left, more[0]), (plus, Dir::Right, more[1])] {
            ui::arrow_button(frame, b, dir, enabled, ui::hit(pos, b));
        }
        let cx = (less.x + less.w + plus.x) * 0.5;
        let up = if note.is_empty() { 0.0 } else { 14.0 };
        let px = versus::shrink(frame, f.heavy, &value, 38.0, VALUE_W - 24.0);
        ui::label(
            frame,
            f.heavy,
            &value,
            cx,
            cy - up,
            px,
            white,
            Align::Center,
        );
        if !note.is_empty() {
            ui::label(
                frame,
                f.semi,
                &note,
                cx,
                cy + 24.0,
                20.0,
                white,
                Align::Center,
            );
        }
    }

    fn draw_setup_buttons(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let (play, leave) = self.setup_buttons();
        let pos = ctx.pointer.pos;
        let white = pal().text;
        let radius = 18.0;

        let hot = ui::hit(pos, play);
        let accent = pal().accent;
        let fill = if hot {
            accent.lerp(Color::WHITE, 0.14)
        } else {
            accent
        };
        let fg = ui::text_on(fill, 0.6);
        let lit = if hot { 0.85 } else { 0.5 };
        ui::glow(frame, play, radius, [0.0, 0.0], 24.0, accent, lit);
        frame.round_rect(play, radius, fill);
        let (text, below) = if self.tempo.waiting() {
            ("GETTING READY", "Changing the song's speed\u{2026}")
        } else {
            ("PLAY THIS SECTION", "Tap START")
        };
        let (cx, cy) = (play.x + play.w * 0.5, play.y + play.h * 0.5);
        let tw = ui::spaced_width(frame, f.heavy, text, 42.0, 3.0);
        ui::spaced(
            frame,
            f.heavy,
            text,
            cx + 24.0,
            cy - 14.0,
            42.0,
            3.0,
            fg,
            Align::Center,
        );
        let icon = [cx + 24.0 - tw * 0.5 - 38.0, cy - 14.0];
        ui::tri(frame, icon, 38.0, Dir::Right, fg);
        ui::label(frame, f.semi, below, cx, cy + 30.0, 22.0, fg, Align::Center);

        // Filling up while Start is held.
        let p = self.flow.hold_progress(FlowScreen::Paused, ctx.now);
        frame.round_rect(leave, radius, Color::rgba(0.0, 0.0, 0.0, 0.82));
        if p > 0.0 {
            let w = (leave.w * p.clamp(0.0, 1.0)).max(radius * 2.0);
            let done = Rect::new(leave.x, leave.y, w, leave.h);
            frame.round_rect(done, radius, accent.with_alpha(0.6));
        }
        if ui::hit(pos, leave) {
            frame.round_border(leave, radius, 3.0, white);
        } else {
            ui::gradient_border(frame, leave, radius, 1.5, &ui::ring_quiet());
        }
        let (cx, cy) = (leave.x + leave.w * 0.5, leave.y + leave.h * 0.5);
        let (text, below) = if p > 0.0 {
            ("KEEP HOLDING", "to leave")
        } else {
            ("LEAVE", "BACK, or hold START")
        };
        ui::spaced(
            frame,
            f.heavy,
            text,
            cx,
            cy - 14.0,
            30.0,
            2.0,
            white,
            Align::Center,
        );
        ui::label(
            frame,
            f.semi,
            below,
            cx,
            cy + 28.0,
            20.0,
            white,
            Align::Center,
        );
    }

    /// The pad's keys; the mouse's ways while it is in use.
    fn draw_setup_hints(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let (mut x, cy, px) = (X, 1042.0, 20.0);
        for (cap, text) in [
            (Cap::UpDown, "Move"),
            (Cap::LeftRight, "Change, hold to go faster"),
        ] {
            x += ui::keycap(frame, f, x, cy, cap, false, 88.0) + 12.0;
            ui::label(frame, f.body, text, x, cy, px, pal().text, Align::Left);
            x += frame.measure_text(f.body, text, px)[0] + 32.0;
        }
        if ctx.pointer.pos.is_some() {
            let tip = "On the time bar: drag the section or its ends, drag elsewhere to mark a new one, scroll to resize";
            ui::label(frame, f.body, tip, W - X, cy, px, pal().text, Align::Right);
        }
    }
}

/// A row's ◀ and ▶.
fn steppers(r: Rect) -> [Rect; 2] {
    let y = r.y + (r.h - STEP) * 0.5;
    let more = r.x + r.w - 14.0 - STEP;
    [
        Rect::new(more - VALUE_W - STEP, y, STEP, STEP),
        Rect::new(more, y, STEP, STEP),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(start: i32, len: i32) -> Section {
        Section {
            start,
            len,
            total: 40,
        }
    }

    #[test]
    fn moves_and_stays_in_the_song() {
        let mut s = section(10, 8);
        s.place(12.6);
        assert_eq!((s.start, s.len), (13, 8));
        s.place(-5.0);
        assert_eq!((s.start, s.len), (0, 8));
        s.center(39.0);
        assert_eq!((s.start, s.len), (32, 8));
        s.center(20.0);
        assert_eq!((s.start, s.len), (16, 8));
    }

    #[test]
    fn stretches_by_either_end() {
        let mut s = section(10, 8);
        s.stretch(25.2, true);
        assert_eq!((s.start, s.len), (10, 15));
        s.stretch(20.0, false);
        assert_eq!((s.start, s.len), (20, 5));
        // Never past the other end or the song's.
        s.stretch(30.0, false);
        assert_eq!((s.start, s.len), (24, 1));
        s.stretch(3.0, true);
        assert_eq!((s.start, s.len), (24, 1));
        s.stretch(99.0, true);
        assert_eq!((s.start, s.len), (24, 16));
        s.stretch(-3.0, false);
        assert_eq!((s.start, s.len), (0, 40));
    }

    #[test]
    fn marks_every_measure_touched_either_way() {
        for (a, b) in [(4.7, 9.1), (9.1, 4.7)] {
            let mut s = section(20, 8);
            s.mark(a, b);
            assert_eq!((s.start, s.len), (4, 6));
        }
        let mut s = section(20, 8);
        s.mark(40.0, 40.0);
        assert_eq!((s.start, s.len), (39, 1));
        s.mark(38.5, 60.0);
        assert_eq!((s.start, s.len), (38, 2));
    }

    #[test]
    fn times_under_the_bar_have_room() {
        for secs in [20.0, 95.0, 120.0, 400.0, 1800.0] {
            let n = secs / tick_every(secs);
            assert!((3.0..=16.0).contains(&n), "{secs}: {n}");
        }
    }
}
