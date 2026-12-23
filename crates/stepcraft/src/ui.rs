//! Small drawing and hit-testing helpers for the launcher and settings
//! screens: cards, key caps, icons drawn from rectangles (so they never
//! depend on a font having the glyph), the difficulty strip, word wrap.

#![allow(clippy::too_many_arguments)]

use stepcraft_config::PlayMode;
use stepcraft_render::{Align, Blend, Color, FontId, Frame, Rect, Shape, Sprite, TextStyle};

use crate::theme::{self, pal, Fonts};

/// True if `p` (the pointer, canvas pixels) is inside `r`.
pub fn hit(p: Option<[f32; 2]>, r: Rect) -> bool {
    p.is_some_and(|p| r.contains(p))
}

/// Height of the small STEPcraft logo on the screens after the launcher
/// (song wheel footer, Settings and Results headers; docs/SPEC.md "Branding").
pub const BRAND_LOGO_H: f32 = 46.0;

/// Draws the STEPcraft logo `h` pixels high, vertically centred on `cy`,
/// with `x` its left edge, centre or right edge as `align` says, at `alpha`
/// opacity. Returns the drawn width (0 when the logo isn't installed).
pub fn brand_logo(
    frame: &mut Frame<'_>,
    logo: Option<crate::logo::Logo>,
    x: f32,
    cy: f32,
    h: f32,
    align: Align,
    alpha: f32,
) -> f32 {
    let Some(logo) = logo else {
        return 0.0;
    };
    let w = h * logo.size[0] as f32 / logo.size[1].max(1) as f32;
    let cx = match align {
        Align::Left => x + w * 0.5,
        Align::Center => x,
        Align::Right => x - w * 0.5,
    };
    let mut s = Sprite::new(logo.texture, [cx, cy], [w, h]);
    s.color = Color::WHITE.with_alpha(alpha);
    frame.sprite(&s);
    w
}

/// Plain text style.
pub fn ts(px: f32, color: Color, align: Align) -> TextStyle {
    TextStyle::new(px).color(color).align(align)
}

/// Draws one line of text vertically centred (on its capitals) at `cy`.
pub fn label(
    frame: &mut Frame<'_>,
    font: FontId,
    s: &str,
    x: f32,
    cy: f32,
    px: f32,
    color: Color,
    align: Align,
) {
    let y = cy - frame.cap_middle(font, px);
    frame.text(font, s, [x, y], &ts(px, color, align));
}

/// Width of `s` drawn with extra `spacing` between letters.
pub fn spaced_width(frame: &Frame<'_>, font: FontId, s: &str, px: f32, spacing: f32) -> f32 {
    let n = s.chars().count();
    frame.measure_text(font, s, px)[0] + spacing * n.saturating_sub(1) as f32
}

/// Letter-spaced label (CSS `letter-spacing`), vertically centred on `cy`.
#[allow(clippy::too_many_arguments)]
pub fn spaced(
    frame: &mut Frame<'_>,
    font: FontId,
    s: &str,
    x: f32,
    cy: f32,
    px: f32,
    spacing: f32,
    color: Color,
    align: Align,
) -> f32 {
    let w = spaced_width(frame, font, s, px, spacing);
    let mut cx = match align {
        Align::Left => x,
        Align::Center => x - w * 0.5,
        Align::Right => x - w,
    };
    let y = cy - frame.cap_middle(font, px);
    let mut buf = [0u8; 4];
    for ch in s.chars() {
        let g = ch.encode_utf8(&mut buf);
        frame.text(font, g, [cx, y], &ts(px, color, Align::Left));
        cx += frame.measure_text(font, g, px)[0] + spacing;
    }
    w
}

/// A card: rounded fill with a border `bw` thick inside `r`.
pub fn card(frame: &mut Frame<'_>, r: Rect, radius: f32, fill: Color, border: Color, bw: f32) {
    if bw <= 0.0 {
        frame.round_rect(r, radius, fill);
    } else if fill.a >= 0.999 && border.a >= 0.999 {
        frame.round_rect(r, radius, border);
        frame.round_rect(inset(r, bw), (radius - bw).max(0.0), fill);
    } else {
        frame.round_rect(inset(r, bw), (radius - bw).max(0.0), fill);
        frame.round_border(r, radius, bw, border);
    }
}

/// `r` shrunk by `d` on every side.
pub fn inset(r: Rect, d: f32) -> Rect {
    Rect::new(
        r.x + d,
        r.y + d,
        (r.w - 2.0 * d).max(0.0),
        (r.h - 2.0 * d).max(0.0),
    )
}

/// A dashed rounded border (the "+ New preset" row).
pub fn dashed_border(frame: &mut Frame<'_>, r: Rect, radius: f32, t: f32, color: Color) {
    let (dash, gap): (f32, f32) = (12.0, 8.0);
    let rad = radius.min(r.w * 0.5).min(r.h * 0.5);
    let run = |frame: &mut Frame<'_>, x0: f32, y0: f32, len: f32, horiz: bool| {
        let mut s = 0.0;
        while s < len {
            let l = dash.min(len - s);
            let rr = if horiz {
                Rect::new(x0 + s, y0, l, t)
            } else {
                Rect::new(x0, y0 + s, t, l)
            };
            frame.rect(rr, color);
            s += dash + gap;
        }
    };
    run(frame, r.x + rad, r.y, r.w - 2.0 * rad, true);
    run(frame, r.x + rad, r.y + r.h - t, r.w - 2.0 * rad, true);
    run(frame, r.x, r.y + rad, r.h - 2.0 * rad, false);
    run(frame, r.x + r.w - t, r.y + rad, r.h - 2.0 * rad, false);
    // Solid corner arcs: a rounded border clipped to the corners is not
    // available, so draw the full rounded border at corner size.
    for (cx, cy) in [
        (r.x, r.y),
        (r.x + r.w - 2.0 * rad, r.y),
        (r.x, r.y + r.h - 2.0 * rad),
        (r.x + r.w - 2.0 * rad, r.y + r.h - 2.0 * rad),
    ] {
        corner_arc(
            frame,
            Rect::new(cx, cy, 2.0 * rad, 2.0 * rad),
            rad,
            t,
            color,
            [cx == r.x, cy == r.y],
        );
    }
}

/// One quarter of a rounded border inside the `2r x 2r` box `b`.
fn corner_arc(frame: &mut Frame<'_>, b: Rect, r: f32, t: f32, color: Color, left_top: [bool; 2]) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let c = [b.x + r, b.y + r];
    let a0 = match left_top {
        [true, true] => PI,
        [false, true] => 1.5 * PI,
        [false, false] => 0.0,
        [true, false] => FRAC_PI_2,
    };
    let rm = r - t * 0.5;
    let steps = 8;
    let seg = FRAC_PI_2 / steps as f32;
    let len = 2.0 * rm * (seg * 0.5).sin() + 1.0;
    for i in 0..steps {
        let a = a0 + seg * (i as f32 + 0.5);
        let p = [c[0] + a.cos() * rm, c[1] + a.sin() * rm];
        frame.shape(
            Shape::White,
            p,
            [len, t],
            a + FRAC_PI_2,
            color,
            Blend::Alpha,
        );
    }
}

/// Direction of an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    fn angle(self) -> f32 {
        use std::f32::consts::{FRAC_PI_2, PI};
        match self {
            Dir::Right => 0.0,
            Dir::Down => FRAC_PI_2,
            Dir::Left => PI,
            Dir::Up => -FRAC_PI_2,
        }
    }
}

/// A chevron (`>`), `size` across, pointing `dir`.
pub fn chevron(frame: &mut Frame<'_>, c: [f32; 2], size: f32, dir: Dir, color: Color, t: f32) {
    use std::f32::consts::FRAC_PI_4;
    let a = dir.angle();
    let (s, co) = a.sin_cos();
    let rot = |p: [f32; 2]| [c[0] + p[0] * co - p[1] * s, c[1] + p[0] * s + p[1] * co];
    let h = size * 0.5;
    let len = h * std::f32::consts::SQRT_2 + t * 0.5;
    // Two strokes meeting at the tip (h * 0.5, 0).
    for sign in [-1.0f32, 1.0] {
        let mid = rot([0.0, sign * h * 0.5]);
        frame.shape(
            Shape::White,
            mid,
            [len, t],
            a - sign * FRAC_PI_4,
            color,
            Blend::Alpha,
        );
    }
}

/// A filled block arrow (the delete dialog's keys), `size` across.
pub fn block_arrow(frame: &mut Frame<'_>, c: [f32; 2], size: f32, dir: Dir, color: Color) {
    let a = dir.angle();
    let (s, co) = a.sin_cos();
    let rot = |p: [f32; 2]| [c[0] + p[0] * co - p[1] * s, c[1] + p[0] * s + p[1] * co];
    // Shaft (pointing +x before rotation), then a head of stacked bars that
    // narrow towards the tip.
    let shaft = rot([-size * 0.22, 0.0]);
    frame.shape(
        Shape::White,
        shaft,
        [size * 0.5, size * 0.3],
        a,
        color,
        Blend::Alpha,
    );
    let steps = 12;
    let head = size * 0.5;
    for i in 0..steps {
        let f = i as f32 / steps as f32;
        let x = f * head;
        let w = head / steps as f32 + 0.6;
        let h = size * (1.0 - f) * 0.95;
        let p = rot([x + w * 0.5, 0.0]);
        frame.shape(Shape::White, p, [w, h], a, color, Blend::Alpha);
    }
}

/// What a key cap shows.
#[derive(Debug, Clone, Copy)]
pub enum Cap<'a> {
    Text(&'a str),
    UpDown,
    LeftRight,
}

/// A key cap 88 wide (or wider for long text) centred vertically on `cy`;
/// returns its width. `filled` = pink START style.
pub fn keycap(
    frame: &mut Frame<'_>,
    f: &Fonts,
    x: f32,
    cy: f32,
    cap: Cap<'_>,
    filled: bool,
    min_w: f32,
) -> f32 {
    let h = 34.0;
    let (w, text) = match cap {
        Cap::Text(t) => {
            let px = if t.chars().count() > 6 { 15.0 } else { 18.0 };
            let tw = frame.measure_text(f.bold, t, px)[0];
            ((tw + 20.0).max(min_w), Some((t, px)))
        }
        _ => (min_w.max(88.0), None),
    };
    let r = Rect::new(x, cy - h * 0.5, w, h);
    if filled {
        frame.round_rect(r, 10.0, pal().accent);
    } else {
        frame.round_border(r, 10.0, 2.0, pal().keycap);
    }
    match (cap, text) {
        (_, Some((t, px))) => label(
            frame,
            f.bold,
            t,
            x + w * 0.5,
            cy,
            px,
            pal().text,
            Align::Center,
        ),
        (Cap::UpDown, _) => {
            tri(frame, [x + w * 0.5 - 13.0, cy], 14.0, Dir::Up, pal().text);
            tri(frame, [x + w * 0.5 + 13.0, cy], 14.0, Dir::Down, pal().text);
        }
        (Cap::LeftRight, _) => {
            tri(frame, [x + w * 0.5 - 13.0, cy], 14.0, Dir::Left, pal().text);
            tri(
                frame,
                [x + w * 0.5 + 13.0, cy],
                14.0,
                Dir::Right,
                pal().text,
            );
        }
        _ => {}
    }
    w
}

/// A small solid triangle (▲) made of stacked bars.
pub fn tri(frame: &mut Frame<'_>, c: [f32; 2], size: f32, dir: Dir, color: Color) {
    let a = dir.angle();
    let (s, co) = a.sin_cos();
    let rot = |p: [f32; 2]| [c[0] + p[0] * co - p[1] * s, c[1] + p[0] * s + p[1] * co];
    let steps = 8;
    let len = size * 0.85;
    for i in 0..steps {
        let f = i as f32 / steps as f32;
        let w = len / steps as f32 + 0.6;
        let x = -len * 0.5 + f * len + w * 0.5;
        let h = size * (1.0 - f);
        frame.shape(Shape::White, rot([x, 0.0]), [w, h], a, color, Blend::Alpha);
    }
}

/// A gear icon (Settings), `r` outer radius.
pub fn gear(frame: &mut Frame<'_>, c: [f32; 2], r: f32, color: Color, bg: Color) {
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        let p = [c[0] + a.cos() * r * 0.78, c[1] + a.sin() * r * 0.78];
        frame.shape(
            Shape::White,
            p,
            [r * 0.45, r * 0.18],
            a,
            color,
            Blend::Alpha,
        );
    }
    frame.shape(
        Shape::Circle,
        c,
        [r * 1.25, r * 1.25],
        0.0,
        color,
        Blend::Alpha,
    );
    frame.shape(Shape::Circle, c, [r * 0.6, r * 0.6], 0.0, bg, Blend::Alpha);
}

/// A plus sign `size` across.
pub fn plus(frame: &mut Frame<'_>, c: [f32; 2], size: f32, t: f32, color: Color) {
    frame.round_rect(
        Rect::new(c[0] - size * 0.5, c[1] - t * 0.5, size, t),
        t * 0.5,
        color,
    );
    frame.round_rect(
        Rect::new(c[0] - t * 0.5, c[1] - size * 0.5, t, size),
        t * 0.5,
        color,
    );
}

/// An "x" `size` across.
pub fn cross(frame: &mut Frame<'_>, c: [f32; 2], size: f32, t: f32, color: Color) {
    for a in [std::f32::consts::FRAC_PI_4, -std::f32::consts::FRAC_PI_4] {
        frame.shape(Shape::White, c, [size * 1.2, t], a, color, Blend::Alpha);
    }
}

/// The shared difficulty track: meters `track.0..=track.1` as chips; the
/// preset's band `lo..=hi` as a bar of numbered chips and the nominal as a
/// taller block in `nominal` (the row's speed colour; docs/SPEC.md
/// "Launchers", the designer's mockup). Drawn right-aligned at `right`,
/// centred on `cy`; `chip_w` x `chip_h` per meter. Returns the strip's width.
#[allow(clippy::too_many_arguments)]
pub fn difficulty_strip(
    frame: &mut Frame<'_>,
    f: &Fonts,
    right: f32,
    cy: f32,
    (lo, nom, hi): (u8, u8, u8),
    track: (u8, u8),
    chip_w: f32,
    chip_h: f32,
    nominal: Color,
) -> f32 {
    let n = usize::from(track.1.saturating_sub(track.0)) + 1;
    let w = chip_w * n as f32;
    let x0 = right - w;
    let k = chip_h / 64.0;
    for (i, m) in (track.0..=track.1).enumerate() {
        let x = x0 + i as f32 * chip_w + 1.0;
        let cw = chip_w - 2.0;
        let in_r = (lo..=hi).contains(&m);
        if !in_r {
            let h = 4.0 * k;
            frame.round_rect(Rect::new(x, cy - h * 0.5, cw, h), 2.0, pal().border);
            continue;
        }
        let is_n = m == nom;
        let h = if is_n { 64.0 } else { 46.0 } * k;
        let r = Rect::new(x, cy - h * 0.5, cw, h);
        let color = if is_n { nominal } else { pal().chip };
        if is_n {
            frame.round_rect(r, 12.0 * k, color);
        } else {
            // Square inner corners, rounded outer ends of the band.
            let round_l = m == lo;
            let round_r = m == hi;
            if round_l || round_r {
                frame.round_rect(r, 12.0 * k, color);
                let half = Rect::new(
                    if round_l { r.x + r.w * 0.5 } else { r.x },
                    r.y,
                    if round_l && round_r { 0.0 } else { r.w * 0.5 },
                    r.h,
                );
                frame.round_rect(half, 3.0 * k, color);
            } else {
                frame.round_rect(r, 3.0 * k, color);
            }
        }
        // Numbers shrink with narrow chips (crowded tracks), not below 22 / 18.
        let sr = (chip_w / k / 54.0).max(0.8);
        let px = if is_n {
            (36.0 * sr).max(22.0)
        } else {
            (26.0 * sr).max(18.0)
        } * k;
        let fg = if is_n && luma(nominal) > 0.62 {
            Color::hex(0x111114)
        } else {
            pal().text
        };
        label(
            frame,
            f.heavy,
            &m.to_string(),
            x + cw * 0.5,
            cy,
            px,
            fg,
            Align::Center,
        );
    }
    w
}

/// Perceived brightness 0-1 (the mockups' `0.299 r + 0.587 g + 0.114 b`).
pub fn luma(c: Color) -> f32 {
    0.299 * c.r + 0.587 * c.g + 0.114 * c.b
}

/// Dark or white text for a fill, the way the mockups pick it.
pub fn text_on(fill: Color, threshold: f32) -> Color {
    if luma(fill) > threshold {
        Color::hex(0x111114)
    } else {
        Color::WHITE
    }
}

/// A pad diagram for a play mode on an 84 x 84 grid scaled by `s`, top-left
/// at `(x, y)` (the mode tiles' icons).
pub fn pad_diagram(frame: &mut Frame<'_>, x: f32, y: f32, s: f32, mode: PlayMode) {
    let layout: &[(f32, f32, usize)] = match mode {
        PlayMode::Solo => &[(23.0, 23.0, 0)],
        PlayMode::Doubles => &[(4.0, 23.0, 0), (42.0, 23.0, 0)],
        PlayMode::TwoPlayer => &[(0.0, 23.0, 0), (46.0, 23.0, 1)],
        PlayMode::ThreePlayer => &[(0.0, 0.0, 0), (46.0, 0.0, 1), (23.0, 46.0, 2)],
        PlayMode::FourPlayer => &[
            (0.0, 0.0, 0),
            (46.0, 0.0, 1),
            (0.0, 46.0, 2),
            (46.0, 46.0, 3),
        ],
        PlayMode::TwoPlayerDouble => &[
            (4.0, 0.0, 0),
            (42.0, 0.0, 0),
            (4.0, 46.0, 1),
            (42.0, 46.0, 1),
        ],
    };
    for &(px, py, p) in layout {
        let c = theme::player_color(p + 1);
        let r = Rect::new(x + px * s, y + py * s, 38.0 * s, 38.0 * s);
        frame.round_rect(r, 5.0 * s, c);
        frame.round_rect(inset(r, 2.5 * s), 3.0 * s, pal().menu_background);
        for (dx, dy) in [(14.0, 3.0), (14.0, 25.0), (3.0, 14.0), (25.0, 14.0)] {
            frame.round_rect(
                Rect::new(r.x + dx * s, r.y + dy * s, 10.0 * s, 10.0 * s),
                2.0 * s,
                c,
            );
        }
    }
}

/// Word-wraps `text` to lines no wider than `max_w`.
pub fn wrap(frame: &Frame<'_>, font: FontId, text: &str, px: f32, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let cand = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if frame.measure_text(font, &cand, px)[0] <= max_w || line.is_empty() {
                line = cand;
            } else {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            }
        }
        lines.push(line);
    }
    lines
}

/// A square icon button (◀ / ▶ in form rows), `hot` when hovered/focused.
/// A fit face (Snooze, Comfy, Solid, Spicy, Long Shot) `size` px square
/// centred on `(cx, cy)`. Draws nothing if the faces aren't loaded.
#[allow(clippy::too_many_arguments)]
pub fn fit_face(
    frame: &mut Frame<'_>,
    faces: &[crate::logo::Logo],
    fit: stepcraft_gameplay::skill::Fit,
    cx: f32,
    cy: f32,
    size: f32,
    alpha: f32,
) {
    let i = stepcraft_gameplay::skill::Fit::ALL
        .iter()
        .position(|f| *f == fit)
        .unwrap_or(2);
    let Some(face) = faces.get(i) else {
        return;
    };
    let mut s = Sprite::new(face.texture, [cx, cy], [size, size]);
    s.color = Color::WHITE.with_alpha(alpha);
    frame.sprite(&s);
}

pub fn arrow_button(frame: &mut Frame<'_>, r: Rect, dir: Dir, enabled: bool, hot: bool) {
    let bg = if hot && enabled {
        pal().keycap
    } else {
        pal().field_button
    };
    frame.round_rect(r, 14.0, bg);
    let c = if enabled { pal().text } else { pal().faint };
    tri(
        frame,
        [r.x + r.w * 0.5, r.y + r.h * 0.5],
        r.h * 0.32,
        dir,
        c,
    );
}

/// A text button. `primary` = pink fill, else outlined.
#[allow(clippy::too_many_arguments)]
pub fn text_button(
    frame: &mut Frame<'_>,
    f: &Fonts,
    r: Rect,
    text: &str,
    px: f32,
    primary: bool,
    focused: bool,
    hovered: bool,
) {
    let radius = (r.h * 0.24).min(20.0);
    if primary {
        let c = if hovered {
            pal().accent.lerp(Color::WHITE, 0.12)
        } else {
            pal().accent
        };
        frame.round_rect(r, radius, c);
        if focused {
            frame.round_border(inset(r, -6.0), radius + 6.0, 4.0, pal().text);
        }
        label(
            frame,
            f.bold,
            text,
            r.x + r.w * 0.5,
            r.y + r.h * 0.5,
            px,
            pal().text,
            Align::Center,
        );
    } else {
        let border = if focused {
            pal().accent
        } else if hovered {
            pal().text
        } else {
            Color::hex(0x4A4A56)
        };
        if hovered {
            frame.round_rect(r, radius, pal().card);
        }
        frame.round_border(r, radius, if focused { 4.0 } else { 3.0 }, border);
        label(
            frame,
            f.bold,
            text,
            r.x + r.w * 0.5,
            r.y + r.h * 0.5,
            px,
            pal()
                .label
                .lerp(pal().text, if focused || hovered { 1.0 } else { 0.0 }),
            Align::Center,
        );
    }
}

// ---- mockup effects: gradient rings, glows, backdrop lines ---------------------------

/// Colour at `t` (0..1) along gradient `stops` (position, colour), sorted.
pub fn gradient_at(stops: &[(f32, Color)], t: f32) -> Color {
    let Some(&(p0, c0)) = stops.first() else {
        return Color::WHITE;
    };
    if t <= p0 {
        return c0;
    }
    for w in stops.windows(2) {
        let ((a, ca), (b, cb)) = (w[0], w[1]);
        if t <= b {
            let k = if b > a { (t - a) / (b - a) } else { 1.0 };
            return ca.lerp(cb, k);
        }
    }
    stops[stops.len() - 1].1
}

/// The selection ring gradient (accent, highlight_mid, highlight_end):
/// selected song row, best results panel, selected settings section.
pub fn ring_hot() -> [(f32, Color); 3] {
    let p = pal();
    [
        (0.45, p.accent),
        (0.75, p.highlight_mid),
        (1.0, p.highlight_end),
    ]
}

/// The quiet row outline: the outline colour, darker at the left.
pub fn ring_quiet() -> [(f32, Color); 3] {
    let o = pal().outline;
    [
        (0.0, o.scale_rgb(0.6)),
        (0.35, o),
        (1.0, o.lerp(Color::WHITE, 0.06)),
    ]
}

/// A rounded-rectangle outline `t` thick inside `r` whose colour runs left
/// to right along `stops` (the mockups' gradient rings).
pub fn gradient_border(
    frame: &mut Frame<'_>,
    r: Rect,
    radius: f32,
    t: f32,
    stops: &[(f32, Color)],
) {
    let rad = radius.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
    let at = |x: f32| gradient_at(stops, ((x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0));
    // Top and bottom edges in slices.
    let span = r.w - 2.0 * rad;
    let n = (span / 24.0).ceil().max(1.0) as usize;
    let sw = span / n as f32;
    for i in 0..n {
        let x = r.x + rad + i as f32 * sw;
        let c = at(x + sw * 0.5);
        frame.rect(Rect::new(x, r.y, sw + 0.5, t), c);
        frame.rect(Rect::new(x, r.y + r.h - t, sw + 0.5, t), c);
    }
    frame.rect(Rect::new(r.x, r.y + rad, t, r.h - 2.0 * rad), at(r.x));
    frame.rect(
        Rect::new(r.x + r.w - t, r.y + rad, t, r.h - 2.0 * rad),
        at(r.x + r.w),
    );
    if rad < 0.5 {
        return;
    }
    use std::f32::consts::{FRAC_PI_2, PI};
    let rm = (rad - t * 0.5).max(0.0);
    let steps = ((rad * 0.35).ceil() as usize).clamp(3, 16);
    let seg = FRAC_PI_2 / steps as f32;
    let len = 2.0 * rm * (seg * 0.5).sin() + 1.0;
    for (c, a0) in [
        ([r.x + rad, r.y + rad], PI),
        ([r.x + r.w - rad, r.y + rad], 1.5 * PI),
        ([r.x + r.w - rad, r.y + r.h - rad], 0.0),
        ([r.x + rad, r.y + r.h - rad], 0.5 * PI),
    ] {
        for i in 0..steps {
            let a = a0 + seg * (i as f32 + 0.5);
            let p = [c[0] + a.cos() * rm, c[1] + a.sin() * rm];
            frame.shape(
                Shape::White,
                p,
                [len, t],
                a + FRAC_PI_2,
                at(p[0]),
                Blend::Alpha,
            );
        }
    }
}

/// A soft glow around `r` (CSS box-shadow): `color` at `alpha`, offset by
/// `off`, fading over `blur` pixels.
pub fn glow(
    frame: &mut Frame<'_>,
    r: Rect,
    radius: f32,
    off: [f32; 2],
    blur: f32,
    color: Color,
    alpha: f32,
) {
    let g = Rect::new(r.x + off[0], r.y + off[1], r.w, r.h);
    frame.soft_rect(g, radius, blur, color.with_alpha(alpha));
}

/// A polyline through `pts`, `t` thick.
pub fn polyline(frame: &mut Frame<'_>, pts: &[[f32; 2]], t: f32, color: Color) {
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 0.01 {
            continue;
        }
        frame.shape(
            Shape::White,
            [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
            [len + t * 0.5, t],
            dy.atan2(dx),
            color,
            Blend::Alpha,
        );
    }
}

/// An ellipse outline (radii `rx`, `ry`, rotated `deg` degrees) round `c`.
pub fn ellipse(
    frame: &mut Frame<'_>,
    c: [f32; 2],
    rx: f32,
    ry: f32,
    deg: f32,
    t: f32,
    color: Color,
) {
    let (s, co) = deg.to_radians().sin_cos();
    let n = 96;
    let pts: Vec<[f32; 2]> = (0..=n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            let (x, y) = (a.cos() * rx, a.sin() * ry);
            [c[0] + x * co - y * s, c[1] + x * s + y * co]
        })
        .collect();
    polyline(frame, &pts, t, color);
}

/// A cubic Bézier from `p0` to `p3`.
pub fn bezier(frame: &mut Frame<'_>, p: [[f32; 2]; 4], t: f32, color: Color) {
    let n = 48;
    let pts: Vec<[f32; 2]> = (0..=n)
        .map(|i| {
            let u = i as f32 / n as f32;
            let v = 1.0 - u;
            let (a, b, c, d) = (v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u);
            [
                a * p[0][0] + b * p[1][0] + c * p[2][0] + d * p[3][0],
                a * p[0][1] + b * p[1][1] + c * p[2][1] + d * p[3][1],
            ]
        })
        .collect();
    polyline(frame, &pts, t, color);
}

/// The dark visualizer stand-in behind the wheel, results and settings: a
/// few rotated ellipses round `c` and slow curves across the screen in the
/// backdrop colours (the mockups' placeholder for the projectM visualizer).
pub fn visualizer_lines(frame: &mut Frame<'_>, c: [f32; 2], scale: f32, curves_y: [f32; 2]) {
    let p = pal();
    let (a, b) = (p.backdrop_line, p.backdrop_line2);
    let mid = a.lerp(p.accent, 0.12);
    let rings: [(f32, f32, f32, Color); 6] = [
        (520.0, 300.0, -18.0, a),
        (460.0, 250.0, -6.0, a.scale_rgb(0.72)),
        (400.0, 210.0, 8.0, mid),
        (330.0, 170.0, 22.0, b),
        (250.0, 130.0, 36.0, mid.lerp(p.accent, 0.1)),
        (170.0, 90.0, 50.0, b.lerp(a, 0.2)),
    ];
    for (rx, ry, deg, col) in rings {
        ellipse(
            frame,
            c,
            rx * scale,
            ry * scale,
            deg,
            2.4,
            col.with_alpha(0.8),
        );
    }
    let [y1, y2] = curves_y;
    let s_curve = |y: f32| -> [[f32; 2]; 7] {
        [
            [0.0, y],
            [300.0, y - 120.0],
            [520.0, y + 140.0],
            [820.0, y],
            [1120.0, y - 140.0],
            [1400.0, y - 120.0],
            [1920.0, y + 40.0],
        ]
    };
    for (y, col) in [(y1, a.scale_rgb(0.95)), (y2, b)] {
        let q = s_curve(y);
        bezier(frame, [q[0], q[1], q[2], q[3]], 2.4, col.with_alpha(0.8));
        bezier(frame, [q[3], q[4], q[5], q[6]], 2.4, col.with_alpha(0.8));
    }
}

/// Text whose glyphs take colours along `stops` left to right (the
/// mockups' gradient grades). Left-aligned, vertically centred on `cy`;
/// returns the width.
#[allow(clippy::too_many_arguments)]
pub fn gradient_label(
    frame: &mut Frame<'_>,
    font: FontId,
    s: &str,
    x: f32,
    cy: f32,
    px: f32,
    spacing: f32,
    stops: &[(f32, Color)],
) -> f32 {
    let total = spaced_width(frame, font, s, px, spacing).max(1.0);
    let mut cx = x;
    let mut buf = [0u8; 4];
    for ch in s.chars() {
        let g = ch.encode_utf8(&mut buf);
        let w = frame.measure_text(font, g, px)[0];
        let c = gradient_at(stops, ((cx + w * 0.5 - x) / total).clamp(0.0, 1.0));
        label(frame, font, g, cx, cy, px, c, Align::Left);
        cx += w + spacing;
    }
    total
}

/// The judgment bar: Miss (red) on the left, then Boo, Good, Great, Perfect
/// and Marvelous (white) on the right, each as wide as its share of the
/// steps, with rounded ends (`radius`). Draws nothing before the first step.
pub fn judgment_bar(
    frame: &mut Frame<'_>,
    bar: Rect,
    radius: f32,
    c: &stepcraft_gameplay::JudgmentCounts,
) {
    use stepcraft_gameplay::TapJudgment;
    let taps = c.marvelous + c.perfect + c.great + c.good + c.boo + c.miss;
    if taps == 0 {
        return;
    }
    let order = [
        (c.miss, TapJudgment::Miss),
        (c.boo, TapJudgment::Boo),
        (c.good, TapJudgment::Good),
        (c.great, TapJudgment::Great),
        (c.perfect, TapJudgment::Perfect),
        (c.marvelous, TapJudgment::Marvelous),
    ];
    let segs: Vec<(f32, Color)> = order
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, j)| {
            (
                bar.w * *n as f32 / taps as f32,
                crate::theme::judgment_color(*j),
            )
        })
        .collect();
    // Rounded ends: the whole bar in the right-most colour, the left-most
    // segment rounded and stretched under its neighbour, the rest square.
    if let Some(&(_, last)) = segs.last() {
        frame.round_rect(bar, radius, last);
    }
    let mut bx = bar.x;
    for (k, &(w, col)) in segs.iter().enumerate() {
        if k + 1 == segs.len() {
            break;
        }
        if k == 0 {
            let ext = radius.min(bar.x + bar.w - (bx + w) - radius).max(0.0);
            frame.round_rect(
                Rect::new(bx, bar.y, w + ext, bar.h),
                radius.min((w + ext) / 2.0),
                col,
            );
        } else {
            frame.rect(Rect::new(bx, bar.y, w, bar.h), col);
        }
        bx += w;
    }
}

/// A life graph (`life` samples 0..1, oldest first) filling `gr`: the area
/// under the line in `color` at 22 %, then the line itself.
pub fn life_graph(frame: &mut Frame<'_>, gr: Rect, life: &[f32], color: Color) {
    if life.len() < 2 {
        return;
    }
    let n = life.len() - 1;
    let y_of = |v: f32| gr.y + gr.h - v.clamp(0.0, 1.0) * (gr.h - 4.0);
    let pts: Vec<[f32; 2]> = life
        .iter()
        .enumerate()
        .map(|(k, v)| [gr.x + gr.w * k as f32 / n as f32, y_of(*v)])
        .collect();
    // Area under the line as 1-pixel columns (no overlap, so the
    // translucent fill stays even).
    let cols = gr.w.floor() as usize;
    for k in 0..cols {
        let fi = (k as f32 + 0.5) / cols as f32 * n as f32;
        let (a, b) = (fi.floor() as usize, (fi.ceil() as usize).min(n));
        let t = fi - fi.floor();
        let y = y_of(life[a] + (life[b] - life[a]) * t);
        frame.rect(
            Rect::new(gr.x + k as f32, y, 1.0, gr.y + gr.h - y),
            color.with_alpha(0.22),
        );
    }
    polyline(frame, &pts, 2.5, color);
}

/// Text with a black outline (CSS `-webkit-text-stroke` with `paint-order:
/// stroke fill`: `outline` is the visible width) and an optional soft glow,
/// letter-spaced, vertically centred on `cy`. Returns the width.
#[allow(clippy::too_many_arguments)]
pub fn outlined(
    frame: &mut Frame<'_>,
    font: FontId,
    s: &str,
    x: f32,
    cy: f32,
    px: f32,
    spacing: f32,
    color: Color,
    outline: f32,
    glow: Option<Color>,
    align: Align,
) -> f32 {
    let w = spaced_width(frame, font, s, px, spacing);
    let x0 = match align {
        Align::Left => x,
        Align::Center => x - w * 0.5,
        Align::Right => x - w,
    };
    let y = cy - frame.cap_middle(font, px);
    let pass = |frame: &mut Frame<'_>, style: TextStyle| {
        let mut cx = x0;
        let mut buf = [0u8; 4];
        for ch in s.chars() {
            let g = ch.encode_utf8(&mut buf);
            frame.text(font, g, [cx, y], &style);
            cx += frame.measure_text(font, g, px)[0] + spacing;
        }
    };
    if let Some(g) = glow {
        let a = g.a * color.a;
        pass(
            frame,
            ts(px, g.with_alpha(0.0), Align::Left)
                .outline(g.with_alpha(a * 0.16), outline + px * 0.16),
        );
        pass(
            frame,
            ts(px, g.with_alpha(0.0), Align::Left)
                .outline(g.with_alpha(a * 0.22), outline + px * 0.08),
        );
    }
    pass(
        frame,
        ts(px, color, Align::Left).outline(Color::BLACK.with_alpha(color.a), outline),
    );
    w
}

/// The clean neon text look: crisp letters lit from behind by a smooth halo.
#[derive(Clone, Copy, Debug)]
pub struct Neon {
    pub px: f32,
    /// Extra space between letters.
    pub spacing: f32,
    /// The letters. Its alpha fades the whole thing.
    pub color: Color,
    /// The light behind them; its alpha is the strength.
    pub glow: Color,
    /// How far the glow reaches (1 = as on the accuracy %).
    pub reach: f32,
    /// Drawn this many times bigger about its centre, for a pop.
    pub zoom: f32,
}

impl Neon {
    pub fn new(px: f32, color: Color, glow: Color) -> Self {
        Self {
            px,
            spacing: 0.0,
            color,
            glow,
            reach: 1.0,
            zoom: 1.0,
        }
    }

    /// The layers, back to front: a faint dark halo so it reads on any
    /// background, a wide and a tight one in `glow`, then the letters.
    fn layers(&self) -> [TextStyle; 4] {
        let k = self.px / 60.0;
        let r = |v: f32| (v * k).round().max(1.0) as u8;
        let base = ts(self.px, self.color, Align::Left).zoom(self.zoom);
        let a = self.color.a;
        let light = |v: f32| self.glow.with_alpha(v * a * self.glow.a);
        let n = self.reach;
        [
            base.color(Color::BLACK.with_alpha(0.55 * a))
                .soft(r(4.0 * n), r(14.0)),
            base.color(light(0.55)).soft(r(3.0 * n), r(26.0)).additive(),
            base.color(light(0.8)).soft(r(2.0 * n), r(8.0 * n)),
            base,
        ]
    }

    /// Draw `s` centred on `cx`, `cy` (the middle of its capitals).
    pub fn draw(&self, frame: &mut Frame<'_>, font: FontId, s: &str, [cx, cy]: [f32; 2]) {
        let w = spaced_width(frame, font, s, self.px, self.spacing);
        let x0 = cx - w * 0.5 * self.zoom;
        let y = cy - frame.cap_middle(font, self.px) * self.zoom;
        // Whole string per layer, so no halo lands on a neighbouring letter.
        for st in self.layers() {
            if self.spacing == 0.0 {
                frame.text(font, s, [x0, y], &st);
                continue;
            }
            let (mut x, mut buf) = (x0, [0u8; 4]);
            for ch in s.chars() {
                let g = ch.encode_utf8(&mut buf);
                frame.text(font, g, [x, y], &st);
                x += (frame.measure_text(font, g, self.px)[0] + self.spacing) * self.zoom;
            }
        }
    }

    /// Get the letters of `s` ready ahead of time (blurring takes a moment).
    pub fn warm(&self, frame: &mut Frame<'_>, font: FontId, s: &str) {
        for st in self.layers() {
            frame.warm_text(font, s, &st);
        }
    }
}

/// The "Keep holding to quit" pill shown while Back is held on a menu,
/// filling over the hold (`progress` `0..=1`). Nothing below a short delay,
/// so a tap of Back doesn't flash it.
pub fn quit_hold(frame: &mut Frame<'_>, fonts: &Fonts, progress: f32) {
    if progress < 0.12 {
        return;
    }
    hold_bar(frame, fonts, progress, "KEEP HOLDING TO QUIT");
}

/// A centred "keep holding" card with `text` over a bar filled to
/// `progress` (0..1).
pub fn hold_bar(frame: &mut Frame<'_>, fonts: &Fonts, progress: f32, text: &str) {
    if progress <= 0.0 {
        return;
    }
    let (w, h) = (420.0, 64.0);
    let r = Rect::new((theme::W - w) * 0.5, theme::H * 0.5 - h * 0.5, w, h);
    glow(frame, r, 14.0, [0.0, 0.0], 16.0, pal().accent, 0.5);
    frame.round_rect(r, 14.0, Color::rgba(0.0, 0.0, 0.0, 0.88));
    label(
        frame,
        fonts.xbold,
        text,
        r.x + w * 0.5,
        r.y + 26.0,
        20.0,
        Color::WHITE,
        Align::Center,
    );
    let bar = Rect::new(r.x + 24.0, r.y + h - 18.0, w - 48.0, 6.0);
    frame.round_rect(bar, 3.0, Color::rgba(1.0, 1.0, 1.0, 0.15));
    frame.round_rect(
        Rect::new(bar.x, bar.y, bar.w * progress.clamp(0.0, 1.0), bar.h),
        3.0,
        pal().accent,
    );
}

/// A heart `size` wide centred on `c`: filled, or an outline.
pub fn heart(frame: &mut Frame<'_>, c: [f32; 2], size: f32, color: Color, filled: bool) {
    let draw = |frame: &mut Frame<'_>, s: f32, col: Color| {
        let r = s * 0.27;
        let cy = c[1] - s * 0.12;
        for dx in [-r, r] {
            frame.round_rect(Rect::new(c[0] + dx - r, cy - r, 2.0 * r, 2.0 * r), r, col);
        }
        // The point: a square turned 45 degrees under the two lobes.
        let side = s * 0.54;
        frame.shape(
            stepcraft_render::Shape::White,
            [c[0], cy + s * 0.17],
            [side, side],
            std::f32::consts::FRAC_PI_4,
            col,
            stepcraft_render::Blend::Alpha,
        );
    };
    if filled {
        draw(frame, size, color);
    } else {
        draw(frame, size, color);
        draw(frame, size * 0.62, crate::theme::pal().background);
    }
}

/// A banner in `r`: the whole image fitted and centred (logos are never cut
/// off), or, with `crop`, cropped to fill `r` (for a background standing in
/// for a banner).
pub fn banner_sprite(
    frame: &mut Frame<'_>,
    tex: stepcraft_render::TextureId,
    size: [u32; 2],
    r: Rect,
    alpha: f32,
    crop: bool,
) {
    let mut s = if crop {
        let mut s = Sprite::new(tex, [r.x + r.w * 0.5, r.y + r.h * 0.5], [r.w, r.h]);
        s.uv = stepcraft_render::UvRect::cover(size, [r.w, r.h]);
        s
    } else {
        let k = (r.w / size[0].max(1) as f32).min(r.h / size[1].max(1) as f32);
        Sprite::new(
            tex,
            [r.x + r.w * 0.5, r.y + r.h * 0.5],
            [size[0] as f32 * k, size[1] as f32 * k],
        )
    };
    s.color = Color::WHITE.with_alpha(alpha);
    frame.sprite(&s);
}
