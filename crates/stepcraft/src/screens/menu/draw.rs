//! Drawing the pickers, and where their parts are (shared with the mouse).

use stepcraft_config::bindings::PlayMode;
use stepcraft_render::{Align, Color, Frame, Rect, Sprite};

use super::look::{
    self, lean_x, text, GaugeSize, NameSpace, Shade, Slab, BUTTON_H, NEAR_BLACK, YELLOW,
};
use super::turn::{self, Open, Upright};
use super::{quit_caps, Confirm, Item, MenuScreen, Step, Versus, CONFIRM_KEYS, CONFIRM_SECS};
use crate::app::Ctx;
use crate::theme::{self, pal, H, W};
use crate::ui::{self, hit, Dir};
use crate::visualizer;
use stepcraft_config::bindings::Action;

/// How bright the visualizer is behind the pickers.
const VISUALIZER: f32 = 0.6;
/// The header's and footer's black, over the visualizer.
const BAR_ALPHA: f32 = 0.8;
/// The Fitness and Technical bars.
const FITNESS: Color = Color::WHITE;
const TECHNICAL: Color = YELLOW;

// ---- where things are --------------------------------------------------------------

/// Gap between slabs.
const GAP: f32 = 10.0;

/// The header's Settings button (Unlocked).
pub fn settings_button() -> Slab {
    Slab::at(1766.0, 55.0, 186.0, 52.0)
}

/// The header's play mode chip on the profile step: a click goes back.
pub fn mode_chip(mode: PlayMode, unlocked: bool) -> Slab {
    let w = 56.0
        + mode_name(mode).chars().count() as f32 * 15.0
        + pad_players(mode).len() as f32 * 34.0;
    let right = if unlocked { 1470.0 } else { 1864.0 };
    Slab::at(right - w * 0.5, 55.0, w, 52.0)
}

/// A play mode slab's room when closed, gap included.
const CLOSED_W: f32 = 322.0;
/// Where the last slab's contents end at the lean's axis.
const MODES_W: f32 = 1870.0;

/// Left edges and widths of the play mode slabs (gaps included).
fn mode_spans(open: &[f32]) -> Vec<(f32, f32)> {
    let wide = MODES_W - (open.len() as f32 - 1.0) * CLOSED_W;
    let mut x = 0.0;
    open.iter()
        .map(|w| {
            let span = (x, CLOSED_W + (wide - CLOSED_W) * w);
            x += span.1;
            span
        })
        .collect()
}

/// The play mode slabs; the outer ones run off the screen.
pub fn mode_columns(open: &[f32]) -> Vec<Slab> {
    let last = open.len().saturating_sub(1);
    mode_spans(open)
        .into_iter()
        .enumerate()
        .map(|(i, (x, w))| {
            let left = if i == 0 { -250.0 } else { x };
            let right = if i == last { 2250.0 } else { x + w - GAP };
            Slab::column(left, right)
        })
        .collect()
}

/// The line slab `i`'s contents are centred on.
pub fn mode_center(open: &[f32], i: usize) -> f32 {
    mode_spans(open)
        .get(i)
        .map_or(0.0, |(x, w)| x + (w - GAP) * 0.5)
}

/// The boxes for a player count's `n` play modes.
pub fn choice_boxes(center: f32, n: usize) -> Vec<Slab> {
    let step = 270.0;
    let y0 = 305.0 - (n as f32 - 1.0) * step * 0.5;
    (0..n)
        .map(|k| Slab::around(center + 200.0, 430.0, y0 + k as f32 * step, 250.0))
        .collect()
}

pub fn mode_button(center: f32) -> Slab {
    look::button_slab(center - 78.0, 480.0)
}

/// A line through `(-4, table[0]), (-3, table[1])...` at `d`.
fn along(table: &[f32], d: f32) -> f32 {
    let t = (d + 4.0).clamp(0.0, table.len() as f32 - 1.0001);
    let i = t as usize;
    table[i] + (table[i + 1] - table[i]) * (t - i as f32)
}

/// Left edges of the one-player row's slabs, by place from the chosen one
/// (-4 to 5).
const ROW_LEFT: [f32; 10] = [
    -520.0, -360.0, -200.0, 256.0, 420.0, 1436.0, 1598.0, 1760.0, 2200.0, 2360.0,
];
/// The lines their contents are centred on.
const ROW_CENTER: [f32; 10] = [
    -460.0, -300.0, 166.0, 332.0, 922.0, 1512.0, 1674.0, 1844.0, 2280.0, 2440.0,
];

/// The slab `d` places right of the chosen one (in between while turning).
pub fn row_slab(d: f32) -> Slab {
    Slab::column(along(&ROW_LEFT, d), along(&ROW_LEFT, d + 1.0) - GAP)
}

/// Width for the name and the speed on the open slab.
const OPEN_ROOM: f32 = 590.0;

/// The icons beside a "P1" tag.
const TAG_ICON: f32 = 58.0;

/// From a "P1" tag's left edge to the icons after it and the profile's tag.
fn tags_w(frame: &Frame<'_>, f: &theme::Fonts, seat: &str, tag: &str) -> f32 {
    look::tag_w(frame, f, seat, 48.0) + 14.0 + look::tag_w(frame, f, tag, 34.0) + 20.0
}

/// A profile's tag after its side, where it is in the list once for each.
fn side_tag(l: &stepcraft_config::Launcher, tag: &str) -> String {
    if l.other_side.is_none() {
        return tag.to_string();
    }
    format!("{} \u{b7} {tag}", look::side_name(l.play_style))
}

/// The chosen profile's name: as big as it fits, long ones over two lines.
fn open_name(dx: f32) -> Open<'static> {
    Open {
        x: 496.0 + dx,
        cy: 390.0,
        room: NameSpace {
            width: OPEN_ROOM,
            one: &[410.0, 330.0, 270.0],
            two: &[220.0, 180.0, 150.0, 120.0],
        },
    }
}

pub fn solo_button() -> Slab {
    look::button_slab(748.0, 560.0)
}

/// A click on the chosen profile's Fitness and Technical bars shows it in
/// detail.
pub fn details_area() -> Slab {
    Slab::new(1050.0, 1392.0, 140.0, 710.0)
}

/// What Guest is, where the other profiles have their skill.
const GUEST_LINES: [&str; 2] = ["Anyone can jump in", "No scores are kept"];

/// Edit and Delete for the mouse, under the skill bars (Unlocked).
pub fn edit_buttons() -> [Slab; 2] {
    [1130.0, 1312.0].map(|x| look::button_slab(x, 168.0))
}

/// Whose side of the screen `p` is on.
pub fn seat_at(players: usize, p: [f32; 2]) -> usize {
    let x = p[0] - lean_x(0.0, p[1]);
    if players == 2 {
        return usize::from(x >= 955.0);
    }
    let (first, pitch) = reel_grid(players);
    let i = ((x - first) / pitch).round().max(0.0) as usize;
    i.min(players.saturating_sub(1))
}

pub fn versus_button(p: usize, players: usize) -> Slab {
    match players {
        2 => look::button_slab([480.0, 1510.0][p.min(1)], 580.0),
        3 => look::button_slab(reel_x(p, 3), 500.0),
        n => look::button_slab(reel_x(p, n), 352.0),
    }
}

/// Rows in a two-player list.
const LIST_ROWS: usize = 5;

/// The two-player screen's list for player `p`: the profiles in view, the
/// hardest at the top, scrolled to keep `cursor` near the middle.
pub fn list_rows(p: usize, cursor: usize, n: usize) -> Vec<(usize, Slab)> {
    let shown = n.min(LIST_ROWS);
    let at = n.saturating_sub(1 + cursor);
    let start = at.saturating_sub(LIST_ROWS / 2).min(n - shown);
    let x = [190.0, 1722.0][p.min(1)];
    (0..shown)
        .map(|k| {
            let i = n - 1 - (start + k);
            let w = if i == cursor { 310.0 } else { 270.0 };
            (i, Slab::around(x, w, 146.0 + k as f32 * 118.0, 106.0))
        })
        .collect()
}

/// First reel's line and the distance between reels.
fn reel_grid(players: usize) -> (f32, f32) {
    if players >= 4 {
        (270.0, 460.0)
    } else {
        (350.0, 612.0)
    }
}

fn reel_x(p: usize, players: usize) -> f32 {
    let (first, pitch) = reel_grid(players);
    first + p as f32 * pitch
}

/// The parts of a reel a click turns or locks.
pub struct ReelParts {
    pub up: Slab,
    pub name: Slab,
    pub down: Slab,
}

pub fn reel_parts(p: usize, players: usize) -> ReelParts {
    let (_, pitch) = reel_grid(players);
    let x = reel_x(p, players);
    let part = |y: f32, h: f32| Slab::around(x, pitch - 18.0, y, h);
    ReelParts {
        up: part(206.0, 104.0),
        name: part(312.0, 178.0),
        down: part(492.0, 104.0),
    }
}

// ---- words ----------------------------------------------------------------------------

fn mode_name(m: PlayMode) -> &'static str {
    match m {
        PlayMode::Solo => "Solo",
        PlayMode::Doubles => "Doubles",
        PlayMode::TwoPlayer => "2 players",
        PlayMode::ThreePlayer => "3 players",
        PlayMode::FourPlayer => "4 players",
        PlayMode::TwoPlayerDouble => "2P doubles",
    }
}

/// What the mode is called on its player count's slab.
fn choice_name(m: PlayMode) -> &'static str {
    match m {
        PlayMode::Solo | PlayMode::Doubles => mode_name(m),
        PlayMode::TwoPlayerDouble => "Two pads each",
        _ => "One pad each",
    }
}

/// Whose pad each pad of the mode is (0-based players).
fn pad_players(m: PlayMode) -> &'static [usize] {
    match m {
        PlayMode::Solo => &[0],
        PlayMode::Doubles => &[0, 0],
        PlayMode::TwoPlayer => &[0, 1],
        PlayMode::ThreePlayer => &[0, 1, 2],
        PlayMode::FourPlayer => &[0, 1, 2, 3],
        PlayMode::TwoPlayerDouble => &[0, 0, 1, 1],
    }
}

/// A footer hint's key.
enum Key<'a> {
    Text(&'a str),
    Arrows(&'a [Dir]),
}

const LEFT_RIGHT: Key<'static> = Key::Arrows(&[Dir::Left, Dir::Right]);
const UP_DOWN: Key<'static> = Key::Arrows(&[Dir::Up, Dir::Down]);
const START: Key<'static> = Key::Text("START");

/// The visualizer behind the pickers.
pub fn backdrop(ctx: &Ctx, frame: &mut Frame<'_>) {
    theme::backdrop(frame);
    if let Some((tex, size)) = ctx.visualizer.texture(ctx.now) {
        frame.begin_tone_layer(visualizer::projectm_tone(VISUALIZER));
        visualizer::draw_frame(frame, tex, size, 1.0);
        frame.end_tone_layer();
    } else {
        frame.begin_tone_layer(visualizer::stand_in_tone(1.0));
        ui::visualizer_lines(frame, [560.0, 560.0], 1.0, [820.0, 870.0]);
        frame.end_tone_layer();
    }
}

impl MenuScreen {
    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        backdrop(ctx, frame);
        match (&self.versus, self.step) {
            (Some(v), _) if v.players() == 2 => self.draw_two(ctx, frame, v),
            (Some(v), _) => self.draw_reels(ctx, frame, v),
            (None, Step::Mode) => self.draw_modes(ctx, frame),
            (None, Step::Profile) => self.draw_solo(ctx, frame),
        }
        self.draw_header(ctx, frame);
        self.draw_footer(ctx, frame);
        if let Some((msg, _)) = &self.toast {
            self.draw_toast(ctx, frame, msg);
        }
        if let Some(c) = &self.confirm {
            self.draw_confirm(ctx, frame, c);
        }
        if let Some(offer) = &self.join {
            offer.draw(ctx, frame);
        }
        if !self.kiosk {
            ui::quit_hold(frame, ctx, self.flow.quit_progress(ctx.now));
        }
    }

    /// The pointer is on `s` and a click would reach it.
    fn hot(&self, ctx: &Ctx, s: Slab) -> bool {
        self.confirm.is_none()
            && self.join.is_none()
            && ctx.pointer.pos.is_some_and(|p| s.contains(p))
    }

    // ---- header and footer ----------------------------------------------------------

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let cy = look::TOP * 0.5;
        frame.rect(
            Rect::new(0.0, 0.0, W, look::TOP),
            NEAR_BLACK.with_alpha(BAR_ALPHA),
        );
        let lw = ui::brand_logo(frame, ctx.logo, 56.0, cy, 84.0, Align::Left, 1.0);
        let title = match self.step {
            Step::Mode => "HOW MANY PLAYERS?",
            Step::Profile => "WHO\u{2019}S PLAYING?",
        };
        let x = if lw > 0.0 { 56.0 + lw + 34.0 } else { 56.0 };
        text(frame, f, title, x, cy, 84.0, Color::WHITE, Align::Left);
        if self.step == Step::Profile {
            let m = self.mode();
            let s = self.mode_chip();
            let hot = self.hot(ctx, s) && !self.only_mode();
            let (bg, ink) = if hot {
                (Color::WHITE, NEAR_BLACK)
            } else {
                (Shade::GREY.main, Color::WHITE)
            };
            s.fill(frame, bg);
            let who = pad_players(m);
            let pads_w = who.len() as f32 * 34.0 - 4.0;
            let [cx, _] = s.center();
            let x0 = cx - (s.right - s.left) * 0.5 + 22.0;
            let colors: Vec<Color> = who.iter().map(|&p| theme::player_color(p + 1)).collect();
            look::pads(
                frame,
                [x0 + pads_w * 0.5, cy],
                30.0,
                4.0,
                &colors,
                if hot { NEAR_BLACK } else { Color::TRANSPARENT },
            );
            text(
                frame,
                f,
                mode_name(m),
                x0 + pads_w + 14.0,
                cy,
                34.0,
                ink,
                Align::Left,
            );
        }
        if self.unlocked {
            let s = Slab::at(1570.0, cy, 164.0, 48.0);
            s.outline(frame, 3.0, Color::WHITE);
            text(
                frame,
                f,
                "Unlocked",
                1570.0,
                cy,
                30.0,
                Color::WHITE,
                Align::Center,
            );
            let s = settings_button();
            let bg = if self.on_settings || self.hot(ctx, s) {
                YELLOW
            } else {
                Color::WHITE
            };
            if self.on_settings {
                s.grow(6.0).fill(frame, Color::WHITE);
                s.grow(3.0).fill(frame, NEAR_BLACK);
            }
            s.fill(frame, bg);
            let [cx, _] = s.center();
            ui::gear(frame, [cx - 58.0, cy], 12.0, NEAR_BLACK, bg);
            ui::label(
                frame,
                f.bold,
                "Settings",
                cx - 34.0,
                cy,
                22.0,
                NEAR_BLACK,
                Align::Left,
            );
        }
    }

    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let cy = (look::BOTTOM + H) * 0.5;
        frame.rect(
            Rect::new(0.0, look::BOTTOM, W, H - look::BOTTOM),
            NEAR_BLACK.with_alpha(BAR_ALPHA),
        );
        let caps = quit_caps(&ctx.footer);
        let quit = (Key::Text(caps.last().map_or("HOLD ESC", |c| c)), "Quit");
        let back = (Key::Text("BACK"), "Play mode");
        let mut keys: Vec<(Key<'_>, &str)> = match (self.step, &self.versus) {
            (Step::Mode, _) => {
                let mut v = vec![(LEFT_RIGHT, "Players")];
                if let Some(c) = self.columns.get(self.column).filter(|c| c.modes.len() > 1) {
                    v.push((
                        UP_DOWN,
                        if c.players == 1 {
                            "Solo or doubles"
                        } else {
                            "One pad or two"
                        },
                    ));
                }
                v.push((START, "Continue"));
                v
            }
            (Step::Profile, None) => {
                let mut v = vec![(LEFT_RIGHT, "Player"), (START, "Play")];
                if matches!(self.item(), Some(Item::Preset(_))) && !self.on_guest() {
                    v.push((Key::Arrows(&[Dir::Down]), "Full profile"));
                }
                if !self.only_mode() {
                    v.push(back);
                }
                if self.unlocked && !self.on_guest() {
                    v.push((Key::Text("HOLD START"), "Edit profile"));
                }
                v
            }
            (Step::Profile, Some(v)) => {
                let mut k = vec![(UP_DOWN, "Your profile"), (START, "Lock in")];
                if v.ready.contains(&true) {
                    k.push((Key::Text("BACK"), "Undo"));
                } else if !self.only_mode() {
                    k.push(back);
                }
                k
            }
        };
        if self.unlocked && self.versus.is_none() {
            keys.push((Key::Arrows(&[Dir::Up]), "Settings"));
        }
        if !self.kiosk {
            keys.push(quit);
        }
        // "Brought to you by" PactoTech (Lee, Dec 20) at the right end.
        let mut right = W - 56.0;
        if let Some(logo) = ctx.sponsor_logo {
            let h = 34.0;
            let w = h * logo.size[0] as f32 / logo.size[1].max(1) as f32;
            let s = Sprite::new(logo.texture, [right - w * 0.5, cy], [w, h]);
            frame.sprite(&s);
            right -= w + 16.0;
            let by = "Brought to you by";
            ui::label(
                frame,
                f.body,
                by,
                right,
                cy,
                20.0,
                Color::WHITE,
                Align::Right,
            );
            right -= frame.measure_text(f.body, by, 20.0)[0] + 24.0;
        }
        let mut x = 60.0;
        for (key, what) in keys {
            let text_w = frame.measure_text(f.body, what, 22.0)[0];
            let cap_w = match &key {
                Key::Text(t) => frame.measure_text(f.xbold, t, 20.0)[0] + 32.0,
                Key::Arrows(a) => a.len() as f32 * 26.0 + 24.0,
            };
            if x + cap_w + 14.0 + text_w > right {
                break;
            }
            let start = matches!(key, Key::Text("START"));
            let (bg, ink) = if start {
                (theme::player_color(1), Color::WHITE)
            } else {
                (Color::WHITE, NEAR_BLACK)
            };
            let mid = x + cap_w * 0.5;
            Slab::at(mid, cy, cap_w, 40.0).fill(frame, bg);
            match key {
                Key::Text(t) => {
                    ui::label(frame, f.xbold, t, mid, cy, 20.0, ink, Align::Center);
                }
                Key::Arrows(a) => {
                    let n = a.len() as f32;
                    for (i, d) in a.iter().enumerate() {
                        let ax = mid + (i as f32 - (n - 1.0) * 0.5) * 26.0;
                        ui::tri(frame, [ax, cy], 17.0, *d, ink);
                    }
                }
            }
            x += cap_w + 14.0;
            ui::label(frame, f.body, what, x, cy, 22.0, Color::WHITE, Align::Left);
            x += text_w + 32.0;
        }
    }

    // ---- play mode -------------------------------------------------------------------

    fn draw_modes(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let slabs = mode_columns(&self.open);
        // The open one last: its white edge lies over its neighbours.
        for i in (0..slabs.len()).filter(|&i| i != self.column) {
            self.draw_mode(ctx, frame, i, slabs[i]);
        }
        if let Some(&s) = slabs.get(self.column) {
            self.draw_mode(ctx, frame, self.column, s);
        }
    }

    fn draw_mode(&self, ctx: &Ctx, frame: &mut Frame<'_>, i: usize, s: Slab) {
        let f = &ctx.fonts;
        let c = &self.columns[i];
        let players = usize::from(c.players);
        let shade = Shade::player(players - 1);
        let w = self.open[i];
        let on = i == self.column;
        if on {
            Slab {
                left: s.left - 8.0,
                right: s.right + 8.0,
                ..s
            }
            .fill(frame, Color::WHITE.with_alpha(w));
        }
        let lit = if !on && self.hot(ctx, s) { 0.6 } else { w };
        look::column(frame, s, shade, lit);
        let x = mode_center(&self.open, i);
        // Closed: just the number.
        let a = (1.0 - w * 2.2).clamp(0.0, 1.0);
        if a > 0.0 {
            let ink = shade.ink.with_alpha(a);
            let word = if players == 1 { "player" } else { "players" };
            text(
                frame,
                f,
                &players.to_string(),
                lean_x(x, 430.0),
                440.0,
                500.0,
                ink,
                Align::Center,
            );
            let white = Color::WHITE.with_alpha(a);
            text(
                frame,
                f,
                word,
                lean_x(x, 819.0),
                822.0,
                66.0,
                white,
                Align::Center,
            );
            look::pads(
                frame,
                [lean_x(x, 902.0), 902.0],
                54.0,
                8.0,
                &vec![white; players],
                Color::TRANSPARENT,
            );
        }
        let a = ((w - 0.45) * 2.2).clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        look::big_arrow(
            frame,
            [x + 40.0, 440.0],
            false,
            shade.main.lerp(shade.print(), a),
        );
        text(
            frame,
            f,
            &players.to_string(),
            lean_x(x - 210.0, 435.0),
            450.0,
            640.0,
            shade.ink.with_alpha(a),
            Align::Center,
        );
        text(
            frame,
            f,
            if players == 1 { "PLAYER" } else { "PLAYERS" },
            lean_x(x - 120.0, 830.0),
            835.0,
            140.0,
            Color::WHITE.with_alpha(a),
            Align::Center,
        );
        for (k, b) in choice_boxes(x, c.modes.len()).into_iter().enumerate() {
            let m = c.modes[k];
            let chosen = k == c.pick;
            let (bg, ink) = if chosen {
                (Color::WHITE, NEAR_BLACK)
            } else if self.hot(ctx, b) {
                (shade.dark.lerp(Color::WHITE, 0.25), Color::WHITE)
            } else {
                (shade.dark, Color::WHITE)
            };
            b.fill(frame, bg.with_alpha(a));
            let who = pad_players(m);
            let (size, gap) = match who.len() {
                4 => (84.0, 9.0),
                3 => (104.0, 12.0),
                _ => (112.0, 12.0),
            };
            let colors: Vec<Color> = who
                .iter()
                .map(|&p| {
                    let pad = if players == 1 {
                        shade.main
                    } else {
                        Shade::player(p).main
                    };
                    if chosen { pad } else { Color::WHITE }.with_alpha(a)
                })
                .collect();
            let [cx, cy] = b.center();
            look::pads(
                frame,
                [cx + 8.0, cy - 45.0],
                size,
                gap,
                &colors,
                Color::TRANSPARENT,
            );
            let (px, name) = look::fit(frame, f, choice_name(m), &[76.0, 68.0], 390.0);
            text(
                frame,
                f,
                &name,
                cx - 11.0,
                cy + 64.0,
                px,
                ink.with_alpha(a),
                Align::Center,
            );
        }
        let b = mode_button(x);
        look::button(
            frame,
            f,
            b,
            "START to continue",
            50.0,
            false,
            self.hot(ctx, b),
            a,
        );
    }

    // ---- one player --------------------------------------------------------------------

    fn draw_solo(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let off = self.reel - self.pos as f32;
        // With few profiles the row would show the same one twice: only the
        // nearest gets its name.
        let mut seen: Vec<Item> = Vec::new();
        let mut order: Vec<i32> = (-4..=4).collect();
        order.sort_by_key(|d| (d.abs(), -d));
        let named: Vec<(i32, Option<Item>)> = order
            .into_iter()
            .map(|d| {
                let it = self.item_at(self.pos + d).filter(|i| !seen.contains(i));
                seen.extend(it);
                (d, it)
            })
            .collect();
        for (d, it) in named.into_iter().rev() {
            self.draw_row_slab(ctx, frame, d as f32 - off, it, d == 0);
        }
        if off == 0.0 {
            for d in [1, -1] {
                if let Some(Item::Preset(i)) = self.item_at(self.pos + d) {
                    turn::warm(frame, &ctx.fonts, &self.presets[i].name, &open_name(0.0));
                }
            }
        }
    }

    fn draw_row_slab(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        d: f32,
        item: Option<Item>,
        chosen: bool,
    ) {
        let f = &ctx.fonts;
        let s = row_slab(d);
        let near = (1.0 - d.abs()).clamp(0.0, 1.0);
        // A profile keeps its colour when it opens.
        let shade = match item {
            Some(Item::Preset(i)) => Shade::profile(i, self.presets.len()),
            Some(Item::New) | None => Shade::GREY,
        };
        if chosen {
            Slab {
                left: s.left - 8.0,
                right: s.right + 8.0,
                ..s
            }
            .fill(frame, Color::WHITE.with_alpha(near));
        }
        let lit = if !chosen && item.is_some() && self.hot(ctx, s) {
            0.6
        } else {
            near
        };
        look::column(frame, s, shade, lit);
        let x = along(&ROW_CENTER, d);
        // Everything on the open slab moves with it.
        let dx = x - ROW_CENTER[4];
        // Beside the chosen one: speed and levels under the name.
        let a = ((d.abs() - 0.5) * 2.2).clamp(0.0, 1.0);
        if a > 0.0 {
            match item {
                Some(Item::Preset(i)) => {
                    let l = self.preset(ctx, i, 0).unwrap_or(&self.presets[i]);
                    let white = Color::WHITE.with_alpha(a);
                    let mut line = |s: &str, cy: f32, sizes: &[f32]| {
                        let (px, s) = look::fit(frame, f, s, sizes, 140.0);
                        text(frame, f, &s, lean_x(x, cy), cy, px, white, Align::Center);
                    };
                    line(&l.speed_mod.to_string(), 815.0, &[62.0, 52.0, 42.0]);
                    let (what, range) = if l.guest() {
                        ("Songs", "All".to_string())
                    } else {
                        ("Levels", format!("{}\u{2013}{}", l.min, l.max))
                    };
                    line(what, 877.0, &[32.0]);
                    line(&range, 934.0, &[72.0, 60.0, 50.0]);
                }
                Some(Item::New) => {
                    let white = Color::WHITE.with_alpha(a);
                    let cx = lean_x(x, 540.0);
                    ui::plus(frame, [cx, 488.0], 58.0, 13.0, white);
                    text(frame, f, "New", cx, 562.0, 40.0, white, Align::Center);
                    text(frame, f, "profile", cx, 602.0, 40.0, white, Align::Center);
                }
                None => {}
            }
        }
        let a = ((near - 0.5) * 2.0).clamp(0.0, 1.0);
        match item {
            Some(Item::Preset(i)) if a > 0.0 => self.draw_open(ctx, frame, i, shade, dx, a),
            Some(Item::New) if a > 0.0 => {
                let white = Color::WHITE.with_alpha(a);
                ui::plus(
                    frame,
                    [lean_x(922.0, 330.0) + dx, 330.0],
                    200.0,
                    44.0,
                    white,
                );
                text(
                    frame,
                    f,
                    "NEW PROFILE",
                    lean_x(922.0, 560.0) + dx,
                    560.0,
                    170.0,
                    white,
                    Align::Center,
                );
                let b = solo_button();
                let hot = self.hot(ctx, b);
                look::button(frame, f, b, "START to create", 50.0, false, hot, a);
            }
            _ => {}
        }
        // The name runs up the slab beside the chosen one and turns level as
        // the slab opens.
        if let Some(Item::Preset(i)) = item {
            let up = Upright {
                x,
                cy: 470.0,
                sizes: &[160.0, 140.0, 118.0, 96.0, 78.0],
                length: 530.0,
            };
            let t = turn::progress(d);
            let l = &self.presets[i];
            // What it plays on: over the name, and beside the tags once open.
            let on = look::plays_on(l);
            let up_rows = on.len();
            let tag = side_tag(l, &look::profile_tag(l, &self.skills[i].0));
            let mut open = 536.0 + dx + tags_w(frame, f, "P1", &tag);
            for (row, style) in on.iter().enumerate() {
                let on = &[*style];
                // Closed: as wide as the slab allows, each way to play on a
                // row of its own.
                let h = (138.0 / look::play_icons_w(on, 1.0)).min(72.0);
                let h = if up_rows > 1 { h.min(46.0) } else { h };
                let cy = 160.0 + (row as f32 - (up_rows - 1) as f32 * 0.35) * 54.0;
                let closed = lean_x(x, cy) - look::play_icons_w(on, h) * 0.5;
                let at = [
                    closed + (open - closed) * t,
                    cy + (167.0 - cy) * t,
                    h + (TAG_ICON - h) * t,
                ];
                look::play_icons(frame, on, at[0], at[1], at[2], shade.ink);
                open += look::play_icons_w(on, TAG_ICON) + 14.0;
            }
            let name = &l.name;
            turn::name(frame, f, name, &up, &open_name(dx), t, shade.ink);
        }
    }

    /// The chosen profile, `dx` off its place while the row turns.
    fn draw_open(&self, ctx: &Ctx, frame: &mut Frame<'_>, i: usize, c: Shade, dx: f32, a: f32) {
        let f = &ctx.fonts;
        let l = self.preset(ctx, i, 0).unwrap_or(&self.presets[i]);
        let (skill, keyboard) = &self.skills[i];
        let ink = c.ink.with_alpha(a);
        look::big_arrow(frame, [750.0 + dx, 440.0], false, c.print().with_alpha(a));
        let x = 536.0 + dx;
        let tw = look::tag(
            frame,
            f,
            "P1",
            x,
            167.0,
            48.0,
            Color::WHITE.with_alpha(a),
            NEAR_BLACK.with_alpha(a),
        );
        look::tag(
            frame,
            f,
            &side_tag(l, &look::profile_tag(l, skill)),
            x + tw + 14.0,
            167.0,
            34.0,
            c.dark.with_alpha(a),
            Color::WHITE.with_alpha(a),
        );
        text(frame, f, "Speed", 458.0 + dx, 581.0, 34.0, ink, Align::Left);
        let speed = l.speed_mod.to_string();
        let (px, speed) = look::fit(frame, f, &speed, &[166.0, 140.0], OPEN_ROOM);
        text(frame, f, &speed, 454.0 + dx, 677.0, px, ink, Align::Left);
        look::levels(
            frame,
            f,
            l,
            424.0 + dx,
            828.0,
            (66.0, 76.0, 50.0),
            590.0,
            c,
            Align::Left,
            a,
        );
        // Fitness and Technical as bars running up.
        let skills = look::shown_skill(l, skill, *keyboard);
        let bars = [
            (1130.0, "Fitness", skills[0], FITNESS),
            (1312.0, "Technical", skills[1], TECHNICAL),
        ];
        if l.guest() {
            // Lower right, clear of the big name.
            for (line, cy) in GUEST_LINES.iter().zip([606.0, 672.0]) {
                let cx = lean_x(1190.0, cy) + dx;
                text(frame, f, line, cx, cy, 52.0, ink, Align::Center);
            }
        }
        for (x, label, v, color) in bars.into_iter().filter(|_| !l.guest()) {
            text(
                frame,
                f,
                &look::skill_text(v),
                lean_x(x, 188.0) + dx,
                192.0,
                104.0,
                ink,
                Align::Center,
            );
            for k in 0..look::SEGMENTS {
                let y = 704.0 - k as f32 * 24.0;
                let seg = Slab::around(x + dx, 124.0, y, 19.0);
                seg.fill(frame, c.main.lerp(c.dark, 0.75).with_alpha(a));
                let part = (v.unwrap_or(0.0) as f32 - k as f32).clamp(0.0, 1.0);
                if part > 0.05 {
                    let h = 19.0 * part;
                    Slab {
                        y: seg.y + 19.0 - h,
                        h,
                        ..seg
                    }
                    .fill(frame, color.with_alpha(a));
                }
            }
            let white = Color::WHITE.with_alpha(a);
            let lx = lean_x(x, 815.0) + dx;
            text(frame, f, label, lx, 817.0, 50.0, white, Align::Center);
        }
        let b = solo_button();
        look::button(
            frame,
            f,
            b,
            "START to play",
            50.0,
            false,
            self.hot(ctx, b),
            a,
        );
        // How far the hold that edits has got.
        let hold = self.flow.menu_progress(self.now);
        if hold > 0.2 && !self.on_settings {
            let part = (hold - 0.2) / 0.8;
            Slab {
                right: b.left + (b.right - b.left) * part,
                y: b.y + BUTTON_H - 10.0,
                h: 10.0,
                ..b
            }
            .fill(frame, YELLOW);
        }
        if self.unlocked && ctx.pointer.pos.is_some() && !l.guest() {
            for (b, label) in edit_buttons().into_iter().zip(["Edit", "Delete"]) {
                look::button(frame, f, b, label, 44.0, false, self.hot(ctx, b), a);
            }
        }
    }

    // ---- two players ----------------------------------------------------------------------

    fn draw_two(&self, ctx: &Ctx, frame: &mut Frame<'_>, v: &Versus) {
        let f = &ctx.fonts;
        for p in 0..2 {
            let right = p == 1;
            let c = Shade::player(p);
            let s = if right {
                Slab::column(960.0, 2250.0)
            } else {
                Slab::column(-250.0, 950.0)
            };
            look::column(frame, s, c, if v.ready[p] { 1.0 } else { 0.0 });
            let over = c.print().with_alpha(if v.ready[p] { 1.0 } else { 0.5 });
            let ax = if right { 1290.0 } else { 580.0 };
            look::big_arrow(frame, [ax, 440.0], right, over);
            let i = v.cursors[p];
            let l = self.preset(ctx, i, p).unwrap_or(&self.presets[i]);
            let (skill, keyboard) = &self.skills[v.cursors[p]];
            // Turning the list nudges the name the way it goes.
            let nudge = v.turn[p] * 26.0;
            let x = if right { 1012.0 } else { 372.0 };
            let tx = lean_x(x, 180.0);
            // Less room than with one player: the side is what matters.
            let tag = if l.other_side.is_some() {
                look::side_name(l.play_style).to_string()
            } else {
                look::profile_tag(l, skill)
            };
            let tw = look::tag(
                frame,
                f,
                &format!("P{}", p + 1),
                tx,
                167.0,
                48.0,
                Color::WHITE,
                NEAR_BLACK,
            );
            look::tag(
                frame,
                f,
                &tag,
                tx + tw + 14.0,
                167.0,
                34.0,
                c.dark,
                Color::WHITE,
            );
            let seat = format!("P{}", p + 1);
            let ix = tx + tags_w(frame, f, &seat, &tag);
            let on = look::plays_on(l);
            // Clear of the list on the right, of the other side on the left.
            let room = [1000.0, 1612.0][p] - ix;
            let h = (room / look::play_icons_w(on, 1.0)).min(TAG_ICON);
            look::play_icons(frame, on, ix, 167.0, h, c.ink);
            look::name(
                frame,
                f,
                &l.name,
                lean_x(x, 320.0) - 6.0,
                340.0 + nudge,
                &NameSpace {
                    width: if right { 480.0 } else { 530.0 },
                    one: &[300.0, 250.0, 214.0, 180.0],
                    two: &[140.0, 118.0, 96.0, 80.0],
                },
                c.ink,
                Align::Left,
            );
            let sx = lean_x(x, 520.0);
            text(frame, f, "Speed", sx, 487.0, 34.0, c.ink, Align::Left);
            let speed = l.speed_mod.to_string();
            text(frame, f, &speed, sx, 560.0, 120.0, c.ink, Align::Left);
            look::levels(
                frame,
                f,
                l,
                lean_x(x, 660.0) + if right { 66.0 } else { 0.0 },
                686.0,
                (58.0, 72.0, 46.0),
                460.0,
                c,
                Align::Left,
                1.0,
            );
            let size = GaugeSize {
                w: 18.0,
                h: 32.0,
                gap: 4.0,
                label_w: 170.0,
                px: 38.0,
            };
            let gx = if right { 1084.0 } else { 56.0 };
            let skills = look::shown_skill(l, skill, *keyboard);
            if l.guest() {
                for (line, cy) in GUEST_LINES.iter().zip([794.0, 850.0]) {
                    text(frame, f, line, gx, cy, 40.0, Color::WHITE, Align::Left);
                }
            } else {
                look::gauge(frame, f, "Fitness", skills[0], gx, 794.0, size, FITNESS);
                look::gauge(frame, f, "Technical", skills[1], gx, 855.0, size, TECHNICAL);
            }
            self.draw_lock_button(ctx, frame, v, p, 50.0);
            self.draw_list(ctx, frame, v, p, c);
        }
        let vs = Slab::at(936.0, 734.0, 216.0, 176.0);
        vs.fill(frame, NEAR_BLACK);
        Slab::at(936.0, 734.0, 194.0, 154.0).fill(frame, Color::WHITE);
        text(
            frame,
            f,
            "VS",
            934.0,
            736.0,
            168.0,
            NEAR_BLACK,
            Align::Center,
        );
    }

    fn draw_list(&self, ctx: &Ctx, frame: &mut Frame<'_>, v: &Versus, p: usize, c: Shade) {
        let f = &ctx.fonts;
        for (i, s) in list_rows(p, v.cursors[p], self.presets.len()) {
            let on = i == v.cursors[p];
            let own = Shade::profile(i, self.presets.len());
            // Somebody else has locked this one in (anyone may still use it).
            let taken = (0..v.players()).find(|&q| q != p && v.ready[q] && v.cursors[q] == i);
            let (bg, ink) = if on && v.ready[p] {
                (YELLOW, NEAR_BLACK)
            } else if on {
                (own.main, own.ink)
            } else if self.hot(ctx, s) && !v.ready[p] {
                (c.dark.lerp(Color::WHITE, 0.25), Color::WHITE)
            } else if taken.is_some() {
                (c.dark, Color::WHITE.with_alpha(0.7))
            } else {
                (c.dark, Color::WHITE)
            };
            s.fill(frame, bg);
            if on {
                s.outline(frame, 6.0, Color::WHITE);
            }
            let [cx, cy] = s.center();
            let w = s.right - s.left;
            let mut room = w - 48.0;
            if let Some(q) = taken {
                let t = format!("P{}", q + 1);
                let tw = look::tag_w(frame, f, &t, 30.0);
                let q = Shade::player(q);
                look::tag(
                    frame,
                    f,
                    &t,
                    cx + w * 0.5 - 18.0 - tw,
                    cy,
                    30.0,
                    q.main,
                    q.ink,
                );
                room -= tw + 6.0;
            } else {
                let kinds = look::plays_on(&self.presets[i]);
                let right = cx + w * 0.5 - 18.0;
                let iw = look::play_icons_stacked(frame, kinds, right, cy, 38.0, ink);
                room -= iw + 14.0;
            }
            look::name(
                frame,
                f,
                &self.presets[i].name,
                cx - w * 0.5 + 24.0,
                cy,
                &NameSpace {
                    width: room,
                    one: if on {
                        &[84.0, 72.0, 62.0, 52.0]
                    } else {
                        &[62.0, 52.0]
                    },
                    two: &[46.0, 38.0, 32.0],
                },
                ink,
                Align::Left,
            );
        }
    }

    fn draw_lock_button(&self, ctx: &Ctx, frame: &mut Frame<'_>, v: &Versus, p: usize, px: f32) {
        let b = versus_button(p, v.players());
        let label = if v.ready[p] {
            "READY!"
        } else {
            "START to lock in"
        };
        let hot = self.hot(ctx, b);
        look::button(frame, &ctx.fonts, b, label, px, v.ready[p], hot, 1.0);
    }

    // ---- three and four players ---------------------------------------------------------------

    fn draw_reels(&self, ctx: &Ctx, frame: &mut Frame<'_>, v: &Versus) {
        let f = &ctx.fonts;
        let players = v.players();
        let four = players >= 4;
        let (_, pitch) = reel_grid(players);
        let n = self.presets.len();
        for p in 0..players {
            let c = Shade::player(p);
            let x = reel_x(p, players);
            let left = if p == 0 {
                -250.0
            } else {
                x - pitch * 0.5 + 5.0
            };
            let right = if p + 1 == players {
                2250.0
            } else {
                x + pitch * 0.5 - 5.0
            };
            let ready = v.ready[p];
            let s = Slab::column(left, right);
            look::column(frame, s, c, if ready { 1.0 } else { 0.0 });
            let tag = format!("P{}", p + 1);
            let tw = look::tag_w(frame, f, &tag, 48.0);
            look::tag(
                frame,
                f,
                &tag,
                lean_x(x, 165.0) - tw * 0.5,
                165.0,
                48.0,
                Color::WHITE,
                NEAR_BLACK,
            );
            let i = v.cursors[p];
            let l = self.preset(ctx, i, p).unwrap_or(&self.presets[i]);
            let (skill, keyboard) = &self.skills[i];
            // The names slide into place as the reel turns (harder above).
            let slide = -v.turn[p] * 46.0;
            let parts = reel_parts(p, players);
            for (part, dir, by) in [(parts.up, Dir::Up, 1), (parts.down, Dir::Down, n - 1)] {
                if n < 2 || ready {
                    continue;
                }
                let cy = part.y + part.h * 0.5;
                let near = &self.presets[(i + by) % n];
                let name = near.name.to_uppercase();
                // Which of its two entries this is.
                let on = look::plays_on(near);
                let on = if near.other_side.is_some() { on } else { &[] };
                let iw = look::play_icons_w(on, 34.0);
                let iw = if on.is_empty() { 0.0 } else { iw + 14.0 };
                let sizes = [74.0, 62.0, 52.0, 42.0];
                let (px, name) = look::fit(frame, f, &name, &sizes, pitch - 160.0 - iw);
                let nw = look::text_w(frame, f, &name, px);
                let w = nw + 48.0 + iw;
                let ink = c
                    .ink
                    .with_alpha(if self.hot(ctx, part) { 1.0 } else { 0.85 });
                let x0 = lean_x(x, cy) - w * 0.5;
                ui::tri(frame, [x0 + 15.0, cy], 28.0, dir, ink);
                text(frame, f, &name, x0 + 48.0, cy + slide, px, ink, Align::Left);
                look::play_icons(frame, on, x0 + nw + 62.0, cy + slide, 34.0, ink);
            }
            let own = Shade::profile(i, n);
            let (band, band_ink) = if ready {
                (YELLOW, NEAR_BLACK)
            } else {
                (own.main, own.ink)
            };
            parts.name.fill(frame, band);
            parts.name.outline(frame, 8.0, Color::WHITE);
            // Kept inside its band while it slides.
            look::name(
                frame,
                f,
                &l.name,
                lean_x(x, 401.0),
                401.0 + (slide * 0.6).clamp(-14.0, 14.0),
                &NameSpace {
                    width: pitch - 60.0,
                    one: if four {
                        &[186.0, 158.0, 128.0, 104.0]
                    } else {
                        &[190.0, 158.0, 128.0]
                    },
                    two: &[92.0, 78.0, 64.0, 52.0],
                },
                band_ink,
                Align::Center,
            );
            // What it plays on, and the speed.
            let speed = l.speed_mod.to_string();
            let on = look::plays_on(l);
            let sw = look::text_w(frame, f, &speed, 92.0);
            let h = (pitch - 72.0 - sw) / look::play_icons_w(on, 1.0);
            let h = h.min(TAG_ICON);
            let iw = look::play_icons_w(on, h) + 22.0;
            let sx = lean_x(x, 632.0) - (iw + sw) * 0.5;
            look::play_icons(frame, on, sx, 634.0, h, c.ink);
            text(frame, f, &speed, sx + iw, 634.0, 92.0, c.ink, Align::Left);
            look::levels(
                frame,
                f,
                l,
                lean_x(x, 716.0),
                716.0,
                (if four { 48.0 } else { 56.0 }, 46.0, 34.0),
                pitch - 70.0,
                c,
                Align::Center,
                1.0,
            );
            let size = GaugeSize {
                w: if four { 7.0 } else { 13.0 },
                h: 26.0,
                gap: 3.0,
                label_w: 112.0,
                px: 32.0,
            };
            let skills = look::shown_skill(l, skill, *keyboard);
            for (label, value, color, cy) in [
                ("Fitness", skills[0], FITNESS, 803.0),
                ("Technical", skills[1], TECHNICAL, 857.0),
            ] {
                if l.guest() {
                    let line = GUEST_LINES[usize::from(cy > 830.0)];
                    let cx = lean_x(x, cy);
                    text(frame, f, line, cx, cy, 34.0, Color::WHITE, Align::Center);
                    continue;
                }
                let gx = lean_x(x, cy) - size.total() * 0.5;
                look::gauge(frame, f, label, value, gx, cy, size, color);
            }
            self.draw_lock_button(ctx, frame, v, p, if four { 44.0 } else { 50.0 });
        }
    }

    fn draw_toast(&self, ctx: &Ctx, frame: &mut Frame<'_>, msg: &str) {
        let f = &ctx.fonts;
        let w = frame.measure_text(f.body, msg, 22.0)[0] + 56.0;
        let r = Rect::new((W - w) * 0.5, H - 60.0 - 60.0, w, 60.0);
        ui::card(frame, r, 16.0, pal().card, pal().accent, 2.0);
        ui::label(
            frame,
            f.body,
            msg,
            W * 0.5,
            r.y + 30.0,
            22.0,
            pal().text,
            Align::Center,
        );
    }

    fn draw_confirm(&self, ctx: &Ctx, frame: &mut Frame<'_>, c: &Confirm) {
        let f = &ctx.fonts;
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().background.with_alpha(0.85));
        let dw = 820.0;
        let top = H * 0.5 - 250.0;
        let d = Rect::new((W - dw) * 0.5, top - 40.0, dw, 560.0);
        ui::card(frame, d, 36.0, pal().card, pal().accent, 6.0);
        let l = self.presets.iter().find(|l| l.name == c.name);
        ui::label(
            frame,
            f.bold,
            &format!("Delete {}?", c.name),
            W * 0.5,
            top + 30.0,
            40.0,
            pal().text,
            Align::Center,
        );
        if let Some(l) = l {
            ui::label(
                frame,
                f.body,
                &if l.other_side.is_some() {
                    "This deletes both entries, dance pad and keyboard".to_string()
                } else {
                    format!(
                        "{} \u{b7} {}, nominal {}",
                        l.speed_mod,
                        l.range_label(),
                        l.nominal
                    )
                },
                W * 0.5,
                top + 90.0,
                24.0,
                pal().text,
                Align::Center,
            );
        }
        ui::label(
            frame,
            f.body,
            "Press these in order to confirm",
            W * 0.5,
            top + 150.0,
            22.0,
            pal().label,
            Align::Center,
        );
        let (keys, cancel) = Self::confirm_rects();
        for (k, r) in keys.iter().enumerate() {
            let done = k < c.step;
            let cur = k == c.step;
            let hot = hit(ctx.pointer.pos, *r);
            let bg = if done {
                pal().accent
            } else if hot {
                pal().card_selected
            } else {
                pal().menu_background
            };
            frame.round_rect(*r, 24.0, if cur { pal().text } else { pal().border_strong });
            frame.round_rect(ui::inset(*r, 4.0), 20.0, bg);
            let dir = match CONFIRM_KEYS[k] {
                Action::Left => Dir::Left,
                Action::Up => Dir::Up,
                _ => Dir::Down,
            };
            let col = if k <= c.step {
                pal().text
            } else {
                Color::hex(0x5A5A66)
            };
            ui::block_arrow(frame, [r.x + r.w * 0.5, r.y + r.h * 0.5], 64.0, dir, col);
        }
        let left = (CONFIRM_SECS - (self.now - c.since)).max(0.0);
        let bar = Rect::new(d.x + 56.0, top + 352.0, dw - 112.0, 10.0);
        frame.round_rect(bar, 5.0, Color::hex(0x2E2E36));
        frame.round_rect(
            Rect::new(bar.x, bar.y, bar.w * (left / CONFIRM_SECS) as f32, bar.h),
            5.0,
            pal().accent,
        );
        ui::label(
            frame,
            f.body,
            &format!(
                "{} s left \u{b7} any other button cancels",
                left.ceil() as u32
            ),
            W * 0.5,
            top + 392.0,
            20.0,
            pal().label,
            Align::Center,
        );
        let hot = hit(ctx.pointer.pos, cancel);
        ui::text_button(frame, f, cancel, "Cancel", 19.0, false, false, hot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_slabs_fill_the_screen_with_the_open_one_wide() {
        for n in 1..=4 {
            for on in 0..n {
                let mut open = vec![0.0; n];
                open[on] = 1.0;
                let s = mode_columns(&open);
                assert!(s[0].left < 0.0 && s[n - 1].right > W);
                for w in s.windows(2) {
                    assert!((w[1].left - w[0].right - GAP).abs() < 0.01);
                }
                // The open one's boxes and button stay on its slab.
                let x = mode_center(&open, on);
                for b in choice_boxes(x, 2) {
                    assert!(b.left > s[on].left && b.right <= s[on].right, "{n} {on}");
                }
                assert!(mode_button(x).left > s[on].left.max(0.0));
            }
        }
    }

    #[test]
    fn the_row_covers_the_screen_while_it_turns() {
        for step in 0..=10 {
            let off = step as f32 / 10.0 - 0.5;
            let s: Vec<Slab> = (-4..=4).map(|d| row_slab(d as f32 - off)).collect();
            assert!(s[0].left < -78.0);
            assert!(s[8].right > W + 78.0);
            for w in s.windows(2) {
                assert!((w[1].left - w[0].right - GAP).abs() < 0.01);
            }
        }
        assert_eq!(row_slab(0.0).left, 420.0);
    }

    #[test]
    fn lists_keep_the_choice_in_view() {
        for n in 1..=12 {
            for cursor in 0..n {
                let rows = list_rows(0, cursor, n);
                assert_eq!(rows.len(), n.min(LIST_ROWS));
                assert!(rows.iter().any(|(i, _)| *i == cursor));
                // Hardest first.
                assert!(rows.windows(2).all(|w| w[0].0 == w[1].0 + 1));
            }
        }
    }

    #[test]
    fn seats_follow_the_lean() {
        assert_eq!(seat_at(2, [900.0, 550.0]), 0);
        assert_eq!(seat_at(2, [1000.0, 550.0]), 1);
        // At the top the split sits further right.
        assert_eq!(seat_at(2, [1000.0, 120.0]), 0);
        for n in [3, 4] {
            for p in 0..n {
                assert_eq!(seat_at(n, versus_button(p, n).center()), p);
                assert_eq!(seat_at(n, reel_parts(p, n).up.center()), p);
            }
        }
        assert_eq!(seat_at(4, [1919.0, 980.0]), 3);
    }
}
