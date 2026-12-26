//! The pickers' look: leaning slabs, their colours, and the big italic
//! lettering, level chips and skill bars drawn on them.

#![allow(clippy::too_many_arguments)]

use stepcraft_config::{Launcher, PlayStyle, ThemeSettings};
use stepcraft_gameplay::skill::{Skill, LEARNING_SONGS};
use stepcraft_render::{Align, Blend, Color, Frame, Rect, Shape, TextStyle};

use crate::theme::{self, Fonts};
use crate::ui;

/// How far everything leans: tan(10 degrees), pixels right per pixel up.
pub const LEAN: f32 = 0.176_327;
/// The height slab positions are given at (the middle of the slabs).
pub const AXIS: f32 = 550.0;
/// The slabs' top and bottom: under the header, above the footer.
pub const TOP: f32 = 110.0;
pub const BOTTOM: f32 = 990.0;
/// Every slab turns darker from here down.
pub const BAND: f32 = 760.0;
/// The action button on every screen.
pub const BUTTON_Y: f32 = 900.0;
pub const BUTTON_H: f32 = 72.0;

pub const NEAR_BLACK: Color = Color::hex(0x0B0B10);
pub const YELLOW: Color = Color::hex(0xFFE14A);
const YELLOW_INK: Color = Color::hex(0x2A0019);
const DARK_INK: Color = Color::hex(0x1C1300);

/// Where the leaning line through `x` (at [`AXIS`]) is at height `y`.
pub fn lean_x(x: f32, y: f32) -> f32 {
    x + (AXIS - y) * LEAN
}

/// A leaning box: its left and right edges as they'd be at [`AXIS`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slab {
    pub left: f32,
    pub right: f32,
    pub y: f32,
    pub h: f32,
}

impl Slab {
    pub fn new(left: f32, right: f32, y: f32, h: f32) -> Self {
        Slab { left, right, y, h }
    }

    /// A full-height slab.
    pub fn column(left: f32, right: f32) -> Self {
        Slab::new(left, right, TOP, BOTTOM - TOP)
    }

    /// `w` wide around the leaning line through `x`.
    pub fn around(x: f32, w: f32, y: f32, h: f32) -> Self {
        Slab::new(x - w * 0.5, x + w * 0.5, y, h)
    }

    /// `w` x `h` with its middle at the canvas point `(cx, cy)`.
    pub fn at(cx: f32, cy: f32, w: f32, h: f32) -> Self {
        Slab::around(cx - (AXIS - cy) * LEAN, w, cy - h * 0.5, h)
    }

    pub fn center(&self) -> [f32; 2] {
        let cy = self.y + self.h * 0.5;
        [lean_x((self.left + self.right) * 0.5, cy), cy]
    }

    pub fn contains(&self, p: [f32; 2]) -> bool {
        let x = p[0] - (AXIS - p[1]) * LEAN;
        (self.left..self.right).contains(&x) && (self.y..self.y + self.h).contains(&p[1])
    }

    pub fn grow(&self, d: f32) -> Self {
        Slab::new(self.left - d, self.right + d, self.y - d, self.h + 2.0 * d)
    }

    pub fn fill(&self, frame: &mut Frame<'_>, color: Color) {
        let w = self.right - self.left;
        if w <= 0.0 {
            return;
        }
        let x = lean_x(self.left, self.y + self.h * 0.5);
        frame.slant(Rect::new(x, self.y, w, self.h), LEAN, color);
    }

    /// An outline `t` thick inside the box, over whatever is behind it.
    pub fn outline(&self, frame: &mut Frame<'_>, t: f32, color: Color) {
        let (l, r) = (self.left, self.right);
        Slab::new(l, r, self.y, t).fill(frame, color);
        Slab::new(l, r, self.y + self.h - t, t).fill(frame, color);
        let (y, h) = (self.y + t, self.h - 2.0 * t);
        Slab::new(l, l + t, y, h).fill(frame, color);
        Slab::new(r - t, r, y, h).fill(frame, color);
    }
}

/// A slab's colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shade {
    pub main: Color,
    /// The lower band, and boxes on the slab.
    pub dark: Color,
    /// Text on `main`.
    pub ink: Color,
}

impl Shade {
    /// The "New profile" slab, and empty ones.
    pub const GREY: Shade = Shade {
        main: Color::hex(0x2B2B33),
        dark: Color::hex(0x17171E),
        ink: Color::WHITE,
    };
    /// Profile colours after the four player colours.
    const MORE: [Shade; 3] = [
        Shade {
            main: Color::hex(0x6A3FD0),
            dark: Color::hex(0x3E1F88),
            ink: Color::WHITE,
        },
        Shade {
            main: Color::hex(0xD2431A),
            dark: Color::hex(0x7C250B),
            ink: Color::WHITE,
        },
        Shade {
            main: Color::hex(0x1769D6),
            dark: Color::hex(0x0B3F87),
            ink: Color::WHITE,
        },
    ];

    /// The colour of profile `i` of `n`, the same wherever it shows and
    /// whether it is chosen or not. Seven colours; the row wraps, so the
    /// last profile never gets the first one's.
    pub fn profile(i: usize, n: usize) -> Shade {
        let colors = 4 + Self::MORE.len();
        let k = if i > 0 && i + 1 == n && i.is_multiple_of(colors) {
            // Not its neighbours' colours (the seventh and the first).
            3
        } else {
            i % colors
        };
        match k.checked_sub(4) {
            Some(m) => Self::MORE[m],
            None => Shade::player(k),
        }
    }

    /// Player `p`'s (0-based) slab, from their configured colour: the
    /// designed shades for the stock colours, else the colour darkened until
    /// white text reads on it (light warm ones keep dark text instead).
    pub fn player(p: usize) -> Shade {
        let c = theme::player_color(p + 1);
        let stock = ThemeSettings::default().players.all();
        let is_stock = stock
            .get(p % 4)
            .is_some_and(|s| theme::rgb8(s.bytes()) == c);
        if is_stock {
            let (main, dark, ink) = match p % 4 {
                0 => (c, Color::hex(0x8F0057), Color::WHITE),
                1 => (c, Color::hex(0x1A7FA6), DARK_INK),
                2 => (c, Color::hex(0x5A8417), DARK_INK),
                _ => (c, Color::hex(0xB87600), DARK_INK),
            };
            return Shade { main, dark, ink };
        }
        Shade::from_color(c)
    }

    pub fn from_color(c: Color) -> Shade {
        if ui::luma(c) > 0.66 {
            return Shade {
                main: c,
                dark: c.scale_rgb(0.62),
                ink: DARK_INK,
            };
        }
        let mut main = c;
        while white_contrast(main) < 4.0 {
            main = main.scale_rgb(0.94);
        }
        Shade {
            main,
            dark: main.scale_rgb(0.58),
            ink: Color::WHITE,
        }
    }

    fn light(&self) -> bool {
        ui::luma(self.ink) < 0.5
    }

    /// The big arrow printed on the chosen slab.
    pub fn print(&self) -> Color {
        self.main.lerp(self.dark, 0.3)
    }
}

/// WCAG contrast of white text on `c`.
fn white_contrast(c: Color) -> f32 {
    let lin = |v: f32| {
        if v <= 0.040_45 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    1.05 / (0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b) + 0.05)
}

/// Fills a full-height slab. `solid` (0-1): the visualizer shows through
/// the ones that aren't chosen.
pub fn column(frame: &mut Frame<'_>, s: Slab, c: Shade, solid: f32) {
    let a = |from: f32| from + (1.0 - from) * solid;
    Slab { h: BAND - s.y, ..s }.fill(frame, c.main.with_alpha(a(0.78)));
    Slab {
        y: BAND,
        h: s.y + s.h - BAND,
        ..s
    }
    .fill(frame, c.dark.with_alpha(a(0.86)));
}

/// A block arrow about 570 px across, pointing up or down.
pub fn big_arrow(frame: &mut Frame<'_>, c: [f32; 2], down: bool, color: Color) {
    let d = if down { -1.0 } else { 1.0 };
    let k = 0.95;
    let p = |x: f32, y: f32| [c[0] + x * k * d, c[1] + y * k * d];
    frame.triangle([p(0.0, -300.0), p(300.0, 0.0), p(-300.0, 0.0)], color);
    let (a, b) = (p(-140.0, -1.0), p(140.0, 300.0));
    frame.rect(
        Rect::new(
            a[0].min(b[0]),
            a[1].min(b[1]),
            (a[0] - b[0]).abs(),
            (a[1] - b[1]).abs(),
        ),
        color,
    );
}

/// Extra letter spacing for `px` lettering (big sizes sit tighter).
pub fn tracking(px: f32) -> f32 {
    if px >= 140.0 {
        px * -0.02
    } else {
        0.0
    }
}

pub fn text_w(frame: &Frame<'_>, f: &Fonts, s: &str, px: f32) -> f32 {
    ui::spaced_width(frame, f.display, s, px, tracking(px))
}

/// One line in the display face, its capitals centred on `cy`.
pub fn text(
    frame: &mut Frame<'_>,
    f: &Fonts,
    s: &str,
    x: f32,
    cy: f32,
    px: f32,
    color: Color,
    align: Align,
) {
    if color.a <= 0.004 {
        return;
    }
    let t = tracking(px);
    ui::spaced(frame, f.display, s, x, cy, px, t, color, align);
}

/// The biggest of `sizes` (largest first) at which `s` fits `max_w`; at the
/// smallest it is cut short. Fixed sizes keep the glyph cache small.
pub fn fit(frame: &Frame<'_>, f: &Fonts, s: &str, sizes: &[f32], max_w: f32) -> (f32, String) {
    for &px in sizes {
        if text_w(frame, f, s, px) <= max_w {
            return (px, s.to_string());
        }
    }
    let px = sizes.last().copied().unwrap_or(40.0);
    (px, theme::fit_text(frame, f.display, s, px, max_w))
}

/// Room and sizes for a profile's name.
pub struct NameSpace<'a> {
    pub width: f32,
    /// Sizes on one line, largest first.
    pub one: &'a [f32],
    /// Sizes over two lines, for longer names of several words.
    pub two: &'a [f32],
}

/// One line of a name, placed: its anchor, middle and size.
pub struct Line {
    pub s: String,
    pub x: f32,
    pub cy: f32,
    pub px: f32,
}

/// A profile's name as big as it fits around `cy`: on one line, else over
/// two, else at the smallest of `two` and cut short.
pub fn name(
    frame: &mut Frame<'_>,
    f: &Fonts,
    s: &str,
    x: f32,
    cy: f32,
    room: &NameSpace<'_>,
    color: Color,
    align: Align,
) {
    for l in name_lines(frame, f, s, x, cy, room) {
        text(frame, f, &l.s, l.x, l.cy, l.px, color, align);
    }
}

/// The one or two lines [`name`] draws.
pub fn name_lines(
    frame: &Frame<'_>,
    f: &Fonts,
    s: &str,
    x: f32,
    cy: f32,
    room: &NameSpace<'_>,
) -> Vec<Line> {
    let line = |s: String, x: f32, cy: f32, px: f32| Line { s, x, cy, px };
    let whole = |px: &&f32, s: &str, frame: &Frame<'_>| text_w(frame, f, s, **px) <= room.width;
    let s = s.to_uppercase();
    if let Some(&px) = room.one.iter().find(|px| whole(px, &s, frame)) {
        return vec![line(s, x, cy, px)];
    }
    if let Some((a, b)) = two_lines(&s) {
        let px = room
            .two
            .iter()
            .find(|px| whole(px, &a, frame) && whole(px, &b, frame));
        if let Some(&px) = px {
            // Lines 0.82 em apart; each follows the lean.
            let dy = px * 0.41;
            return vec![
                line(a, x + dy * LEAN, cy - dy, px),
                line(b, x - dy * LEAN, cy + dy, px),
            ];
        }
    }
    let (px, s) = fit(frame, f, &s, room.two, room.width);
    vec![line(s, x, cy, px)]
}

/// The way text runs up a slab: along the lean, 80 degrees up from level.
pub const UP: f32 = -80.0 * std::f32::consts::PI / 180.0;

/// Text turned to run up a slab, centred on its leaning line at `cy`.
pub fn text_up(frame: &mut Frame<'_>, f: &Fonts, s: &str, x: f32, cy: f32, px: f32, color: Color) {
    if color.a <= 0.004 {
        return;
    }
    let mid = frame.cap_middle(f.display, px);
    let (sin, cos) = UP.sin_cos();
    let c = [lean_x(x, cy), cy];
    frame.text_rotated(
        f.display,
        s,
        [c[0] + mid * sin, c[1] - mid * cos],
        &TextStyle::new(px).color(color).align(Align::Center),
        UP,
    );
}

/// A leaning label; returns its width. `x` is its left edge at `cy`.
pub fn tag(
    frame: &mut Frame<'_>,
    f: &Fonts,
    s: &str,
    x: f32,
    cy: f32,
    px: f32,
    fill: Color,
    ink: Color,
) -> f32 {
    let w = tag_w(frame, f, s, px);
    let h = px + 18.0;
    Slab::at(x + w * 0.5, cy, w, h).fill(frame, fill);
    text(frame, f, s, x + w * 0.5, cy, px, ink, Align::Center);
    w
}

pub fn tag_w(frame: &Frame<'_>, f: &Fonts, s: &str, px: f32) -> f32 {
    text_w(frame, f, s, px) + 36.0
}

/// The action button around the leaning line through `x`.
pub fn button_slab(x: f32, w: f32) -> Slab {
    Slab::around(x, w, BUTTON_Y, BUTTON_H)
}

/// Draws the action button: outlined, or solid yellow once `done`.
pub fn button(
    frame: &mut Frame<'_>,
    f: &Fonts,
    s: Slab,
    label: &str,
    px: f32,
    done: bool,
    hot: bool,
    alpha: f32,
) {
    let c = s.center();
    let (px, ink) = if done {
        s.fill(frame, YELLOW.with_alpha(alpha));
        (64.0, NEAR_BLACK)
    } else if hot {
        s.fill(frame, Color::WHITE.with_alpha(alpha));
        (px, NEAR_BLACK)
    } else {
        s.outline(frame, 4.0, Color::WHITE.with_alpha(alpha));
        (px, Color::WHITE)
    };
    let (px, label) = fit(
        frame,
        f,
        label,
        &[px, px * 0.84, px * 0.7],
        s.right - s.left - 24.0,
    );
    text(
        frame,
        f,
        &label,
        c[0],
        c[1],
        px,
        ink.with_alpha(alpha),
        Align::Center,
    );
}

/// A row of dance pads, one per colour, centred on `c`.
pub fn pads(
    frame: &mut Frame<'_>,
    c: [f32; 2],
    size: f32,
    gap: f32,
    colors: &[Color],
    hole: Color,
) {
    let n = colors.len() as f32;
    let mut x = c[0] - (n * size + (n - 1.0) * gap) * 0.5;
    let k = size / 32.0;
    for &col in colors {
        if col.a > 0.004 {
            let r = Rect::new(x, c[1] - size * 0.5, size, size);
            if hole.a > 0.0 {
                frame.round_rect(r, 4.0 * k, hole);
            }
            frame.round_border(r, 4.0 * k, 2.4 * k, col);
            for (dx, dy) in [(12.0, 3.4), (3.4, 12.0), (20.6, 12.0), (12.0, 20.6)] {
                frame.round_rect(
                    Rect::new(r.x + dx * k, r.y + dy * k, 8.0 * k, 8.0 * k),
                    1.5 * k,
                    col,
                );
            }
        }
        x += size + gap;
    }
}

/// A computer keyboard, `h` tall, its left edge at `x`: drawn like the
/// dance pads of [`pads`].
fn keyboard(frame: &mut Frame<'_>, x: f32, cy: f32, h: f32, color: Color) {
    let k = h / 32.0;
    let r = Rect::new(x, cy - h * 0.5, h * KEYBOARD_W, h);
    frame.round_border(r, 4.0 * k, 2.4 * k, color);
    let mut key = |x: f32, y: f32, w: f32| {
        let r = Rect::new(r.x + x * k, r.y + y * k, w * k, 5.6 * k);
        frame.round_rect(r, 1.2 * k, color);
    };
    for y in [5.6, 13.2] {
        for i in 0..5 {
            key(5.6 + i as f32 * 8.0, y, 5.6);
        }
    }
    key(5.6, 20.8, 5.6);
    key(13.6, 20.8, 21.6);
    key(37.6, 20.8, 5.6);
}

/// The right half of a game controller's outline from the middle of its top
/// edge to the middle of its lower one, in a box 46 wide and 32 tall.
const GAMEPAD: [[f32; 2]; 10] = [
    [23.0, 7.0],
    [31.0, 7.0],
    [35.5, 4.4],
    [40.0, 7.4],
    [43.2, 16.0],
    [44.6, 24.6],
    [42.4, 28.9],
    [38.2, 28.0],
    [33.0, 21.8],
    [23.0, 21.8],
];

/// A game controller (no maker's in particular), `h` tall, its left edge at
/// `x`: drawn like the dance pads of [`pads`].
fn gamepad(frame: &mut Frame<'_>, x: f32, cy: f32, h: f32, color: Color) {
    let k = h / 32.0;
    let at = |[px, py]: [f32; 2]| [x + px * k, cy + (py - 16.0) * k];
    // The outline all the way round, rounded off between its points.
    let left = GAMEPAD[1..GAMEPAD.len() - 1].iter().rev();
    let points: Vec<[f32; 2]> = GAMEPAD
        .iter()
        .copied()
        .chain(left.map(|p| [46.0 - p[0], p[1]]))
        .collect();
    let n = points.len();
    let line: Vec<[f32; 2]> = (0..n * 4)
        .map(|i| {
            let p = |o: usize| points[(i / 4 + n + o - 1) % n];
            at(spline([p(0), p(1), p(2), p(3)], (i % 4) as f32 / 4.0))
        })
        .collect();
    let t = 2.4 * k;
    for (i, a) in line.iter().enumerate() {
        let b = line[(i + 1) % line.len()];
        let d = [b[0] - a[0], b[1] - a[1]];
        frame.shape(
            Shape::White,
            [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
            [d[0].hypot(d[1]) + t * 0.3, t],
            d[1].atan2(d[0]),
            color,
            Blend::Alpha,
        );
    }
    ui::plus(frame, at([14.6, 14.2]), 8.4 * k, 3.0 * k, color);
    for c in [[29.4, 16.4], [33.6, 12.0]] {
        let d = 4.4 * k;
        frame.shape(Shape::Circle, at(c), [d, d], 0.0, color, Blend::Alpha);
    }
}

/// A smooth curve through `p[1]` (`t` = 0) and `p[2]` (`t` = 1).
fn spline(p: [[f32; 2]; 4], t: f32) -> [f32; 2] {
    [0, 1].map(|i| {
        let [a, b, c, d] = p.map(|p| p[i]);
        b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
    })
}

/// The icons' widths for their height, and the space between two.
const KEYBOARD_W: f32 = 1.525;
const GAMEPAD_W: f32 = 46.0 / 32.0;
const ICON_GAP: f32 = 0.2;

/// A side of a profile, in words.
pub fn side_name(side: PlayStyle) -> &'static str {
    match side {
        PlayStyle::Pad => "Dance pad",
        PlayStyle::Keyboard => "Keyboard",
    }
}

/// What a profile plays on. Guest is for whoever walks up, on either.
pub fn plays_on(l: &Launcher) -> &'static [PlayStyle] {
    match l.play_style {
        _ if l.guest() => &[PlayStyle::Pad, PlayStyle::Keyboard],
        PlayStyle::Pad => &[PlayStyle::Pad],
        PlayStyle::Keyboard => &[PlayStyle::Keyboard],
    }
}

/// How wide [`play_icons`] are, `h` tall.
pub fn play_icons_w(on: &[PlayStyle], h: f32) -> f32 {
    let each = on.iter().map(|s| match s {
        PlayStyle::Pad => 1.0,
        PlayStyle::Keyboard => KEYBOARD_W + ICON_GAP + GAMEPAD_W,
    });
    h * (each.sum::<f32>() + ICON_GAP * on.len().saturating_sub(1) as f32)
}

/// The icons in a row from `x`, `h` tall: a dance pad, or a keyboard and a
/// game controller, which count as the same way to play.
pub fn play_icons(
    frame: &mut Frame<'_>,
    on: &[PlayStyle],
    mut x: f32,
    cy: f32,
    h: f32,
    color: Color,
) {
    if color.a <= 0.004 {
        return;
    }
    for s in on {
        match s {
            PlayStyle::Pad => {
                let c = [x + h * 0.5, cy];
                pads(frame, c, h, 0.0, &[color], Color::TRANSPARENT);
            }
            PlayStyle::Keyboard => {
                keyboard(frame, x, cy, h, color);
                gamepad(frame, x + h * (KEYBOARD_W + ICON_GAP), cy, h, color);
            }
        }
        x += play_icons_w(&[*s], h) + h * ICON_GAP;
    }
}

/// [`play_icons`] for a narrow place, ending at `right`: the keyboard over
/// the controller. Returns their width.
pub fn play_icons_stacked(
    frame: &mut Frame<'_>,
    on: &[PlayStyle],
    right: f32,
    cy: f32,
    h: f32,
    color: Color,
) -> f32 {
    let mut x = right;
    for s in on.iter().rev() {
        match s {
            PlayStyle::Pad => {
                x -= h;
                play_icons(frame, &[*s], x, cy, h, color);
            }
            PlayStyle::Keyboard => {
                let small = h * 0.82;
                let dy = small * 0.56;
                x -= small * KEYBOARD_W;
                keyboard(frame, x + dy * LEAN, cy - dy, small, color);
                let gx = x + small * (KEYBOARD_W - GAMEPAD_W) * 0.5 - dy * LEAN;
                gamepad(frame, gx, cy + dy, small, color);
            }
        }
        x -= h * ICON_GAP;
    }
    right - x - h * ICON_GAP
}

/// How the level chips are laid out: chip width, and whether they had to be
/// shortened to MIN, NOMINAL, MAX.
fn chip_layout(n: u8, w: f32, gap: f32, max_w: f32) -> (f32, bool) {
    let n = f32::from(n);
    // The nominal chip is 1.2 times as wide.
    let fits = (max_w - gap * (n - 1.0)) / (n + 0.2);
    if fits >= w * 0.62 {
        (fits.min(w), false)
    } else {
        (w, true)
    }
}

/// The profile's levels as chips, the usual one bigger and yellow. `x` is
/// the row's left edge, or its middle with [`Align::Center`].
pub fn levels(
    frame: &mut Frame<'_>,
    f: &Fonts,
    l: &Launcher,
    x: f32,
    cy: f32,
    (w, h, px): (f32, f32, f32),
    max_w: f32,
    c: Shade,
    align: Align,
    alpha: f32,
) {
    if alpha <= 0.004 {
        return;
    }
    if l.guest() {
        let px = (px * 1.25).round();
        let ink = c.ink.with_alpha(alpha);
        text(frame, f, "All songs", x, cy, px, ink, align);
        return;
    }
    let gap = 4.0;
    let (lo, nom, hi) = (l.min.min(l.nominal), l.nominal, l.max.max(l.nominal));
    let (cw, short) = chip_layout(hi - lo + 1, w, gap, max_w);
    let k = cw / w;
    let shown: Vec<u8> = if short {
        let mut v = vec![lo, nom, hi];
        v.dedup();
        v
    } else {
        (lo..=hi).collect()
    };
    let gap = if short { 16.0 } else { gap };
    let total = cw * (shown.len() as f32 + 0.2) + gap * (shown.len() as f32 - 1.0);
    let mut x = if align == Align::Center {
        x - total * 0.5
    } else {
        x
    };
    let (nominal, nominal_ink) = if c.light() {
        (c.ink, YELLOW)
    } else {
        (YELLOW, YELLOW_INK)
    };
    let chip_ink = if c.light() { c.ink } else { c.dark };
    for (i, m) in shown.iter().enumerate() {
        let is_n = *m == nom;
        let (cw, h, px, bg, ink) = if is_n {
            (cw * 1.2, h * 1.28, px * 1.25, nominal, nominal_ink)
        } else {
            (cw, h, px, Color::WHITE, chip_ink)
        };
        // Two digits fill a narrow chip.
        let px = if *m >= 10 && k < 0.9 {
            px * k.max(0.7)
        } else {
            px
        };
        frame.round_rect(Rect::new(x, cy - h * 0.5, cw, h), 3.0, bg.with_alpha(alpha));
        text(
            frame,
            f,
            &m.to_string(),
            x + cw * 0.5,
            cy,
            px.round(),
            ink.with_alpha(alpha),
            Align::Center,
        );
        x += cw;
        if short && i + 1 < shown.len() {
            let c = [x + gap * 0.5, cy];
            frame.rect(
                Rect::new(c[0] - 5.0, c[1] - 2.0, 10.0, 4.0),
                nominal.with_alpha(alpha),
            );
        }
        x += gap;
    }
}

/// Segments on every skill bar (the ITG 1-20 scale).
pub const SEGMENTS: usize = 20;

/// Sizes of a level gauge.
#[derive(Clone, Copy)]
pub struct GaugeSize {
    /// One segment.
    pub w: f32,
    pub h: f32,
    pub gap: f32,
    /// The label's column and letters.
    pub label_w: f32,
    pub px: f32,
}

impl GaugeSize {
    /// The whole row, with room for a two-digit value.
    pub fn total(&self) -> f32 {
        self.label_w + 36.0 + self.bar_w() + self.px * 1.75 * 1.25
    }

    fn bar_w(&self) -> f32 {
        SEGMENTS as f32 * (self.w + self.gap) - self.gap
    }
}

/// A skill as a label, a bar of 20 leaning segments and its number.
pub fn gauge(
    frame: &mut Frame<'_>,
    f: &Fonts,
    label: &str,
    value: Option<f64>,
    x: f32,
    cy: f32,
    size: GaugeSize,
    color: Color,
) {
    let g = size;
    text(frame, f, label, x, cy, g.px, Color::WHITE, Align::Left);
    let v = value.unwrap_or(0.0) as f32;
    let x0 = x + g.label_w + 18.0;
    for i in 0..SEGMENTS {
        let sx = x0 + i as f32 * (g.w + g.gap);
        let seg = Slab::at(sx + g.w * 0.5, cy, g.w, g.h);
        seg.fill(frame, Color::WHITE.with_alpha(0.24));
        let part = (v - i as f32).clamp(0.0, 1.0);
        if part > 0.02 {
            Slab {
                right: seg.left + g.w * part,
                ..seg
            }
            .fill(frame, color);
        }
    }
    text(
        frame,
        f,
        &skill_text(value),
        x0 + g.bar_w() + 18.0,
        cy,
        (g.px * 1.75).round(),
        Color::WHITE,
        Align::Left,
    );
}

/// "9.4", or a dash when there's nothing to show yet.
pub fn skill_text(v: Option<f64>) -> String {
    v.map_or("\u{2013}".into(), |v| format!("{v:.1}"))
}

/// Fitness and Technical as shown: dashes for a fixed profile without
/// songs, and for Fitness learned on a keyboard.
pub fn shown_skill(l: &Launcher, s: &Skill, keyboard: bool) -> [Option<f64>; 2] {
    if s.songs == 0 && !l.adaptive() {
        return [None, None];
    }
    [(!keyboard).then_some(s.fitness), Some(s.technical)]
}

/// How the profile's levels are set, in a few words.
pub fn profile_tag(l: &Launcher, s: &Skill) -> String {
    if l.guest() {
        "Party".into()
    } else if !l.adaptive() {
        "Fixed".into()
    } else if l.session_only() {
        "Single session".into()
    } else if s.songs < LEARNING_SONGS {
        format!("Learning {}/{LEARNING_SONGS}", s.songs)
    } else {
        "Adaptive".into()
    }
}

/// Splits a long name over two lines at the space (or " - ") nearest its
/// middle.
pub fn two_lines(name: &str) -> Option<(String, String)> {
    let half = name.chars().count() as isize;
    let (at, _) = name
        .char_indices()
        .enumerate()
        .filter(|(_, (_, c))| *c == ' ')
        .map(|(i, (b, _))| (b, (2 * i as isize - half).abs()))
        .min_by_key(|&(_, d)| d)?;
    let a = name[..at].trim_end_matches([' ', '-']).to_string();
    let b = name[at..].trim_start_matches([' ', '-']).to_string();
    (!a.is_empty() && !b.is_empty()).then_some((a, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::SpeedMod;

    #[test]
    fn slabs_hit_test_along_the_lean() {
        let s = Slab::column(400.0, 500.0);
        assert!(s.contains([450.0, AXIS]));
        // 440 px up, the slab sits 77.6 px further right.
        assert!(s.contains([lean_x(405.0, TOP), TOP + 0.5]));
        assert!(!s.contains([405.0, TOP + 0.5]));
        assert!(!s.contains([450.0, BOTTOM + 1.0]));
        let b = Slab::at(700.0, 300.0, 200.0, 50.0);
        let c = b.center();
        assert!((c[0] - 700.0).abs() < 0.01 && (c[1] - 300.0).abs() < 0.01);
    }

    #[test]
    fn player_shades_read_with_their_ink() {
        for c in [
            0x3BC6F3, 0xA6E64A, 0x3FA9FF, 0xFF0000, 0x00FFFF, 0x808080, 0xEC008C,
        ] {
            let s = Shade::from_color(Color::hex(c));
            if s.ink == Color::WHITE {
                assert!(white_contrast(s.main) >= 4.0, "{c:06x}");
            } else {
                assert!(ui::luma(s.main) > 0.66, "{c:06x}");
            }
        }
    }

    #[test]
    fn profiles_show_what_they_play_on() {
        let mut l = Launcher::guest_default();
        assert_eq!(plays_on(&l), [PlayStyle::Pad, PlayStyle::Keyboard]);
        l.name = "Sam".into();
        assert_eq!(plays_on(&l), [PlayStyle::Pad]);
        l.play_style = PlayStyle::Keyboard;
        assert_eq!(plays_on(&l), [PlayStyle::Keyboard]);
        assert!(play_icons_w(plays_on(&l), 40.0) > 40.0);
    }

    #[test]
    fn neighbouring_profiles_differ_in_colour() {
        for n in 2..30 {
            for i in 0..n {
                let (a, b) = (Shade::profile(i, n), Shade::profile((i + 1) % n, n));
                assert_ne!(a.main, b.main, "{i} of {n}");
            }
        }
        for s in Shade::MORE {
            assert!(white_contrast(s.main) >= 4.0);
        }
    }

    #[test]
    fn wide_level_ranges_are_shortened() {
        assert_eq!(chip_layout(4, 66.0, 4.0, 560.0), (66.0, false));
        let (w, short) = chip_layout(9, 66.0, 4.0, 560.0);
        assert!(!short && w < 66.0 && w * 9.2 + 32.0 <= 560.5);
        assert_eq!(chip_layout(30, 66.0, 4.0, 560.0), (66.0, true));
    }

    #[test]
    fn names_split_near_the_middle() {
        let s = |n: &str| two_lines(n).map(|(a, b)| format!("{a}/{b}"));
        assert_eq!(s("GUEST - BEGINNER").as_deref(), Some("GUEST/BEGINNER"));
        assert_eq!(s("LEE KEYBOARD").as_deref(), Some("LEE/KEYBOARD"));
        assert_eq!(s("WOODY"), None);
    }

    #[test]
    fn skills_without_plays_show_dashes() {
        let mut l = Launcher::new("A", SpeedMod::X(1.0), 3, 4, 5);
        let mut s = Skill::starting(4.0);
        if !l.adaptive() {
            assert_eq!(shown_skill(&l, &s, false), [None, None]);
            assert_eq!(profile_tag(&l, &s), "Fixed");
        }
        l.difficulty = stepcraft_config::DifficultyMode::Adaptive;
        assert_eq!(profile_tag(&l, &s), format!("Learning 0/{LEARNING_SONGS}"));
        s.songs = 9;
        assert_eq!(shown_skill(&l, &s, true), [None, Some(4.0)]);
        assert_eq!(profile_tag(&l, &s), "Adaptive");
        assert_eq!(skill_text(None), "\u{2013}");
        assert_eq!(profile_tag(&Launcher::guest_default(), &s), "Party");
    }
}
