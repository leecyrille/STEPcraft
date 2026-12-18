//! Colours, fonts and small drawing helpers shared by the screens.

use stepcraft_chart::Difficulty;
use stepcraft_gameplay::{Grade, TapJudgment};
use stepcraft_render::{Align, Color, FontId, Frame, Rect, TextStyle};

/// Canvas size everything is laid out in.
pub const W: f32 = 1920.0;
pub const H: f32 = 1080.0;

// Flat, hard-edged palette from the logo: ink, white and the STEPcraft pink.

/// Screen background (the logo's outline ink).
pub const INK: Color = Color::hex(0x0A0A0E);
/// Panels and unselected tiles.
pub const PANEL: Color = Color::hex(0x18181E);
/// Raised / focused panels.
pub const PANEL_HI: Color = Color::hex(0x26262F);
/// Thin rules and empty slots.
pub const LINE: Color = Color::hex(0x34343E);
/// The logo's "craft" pink: selection, focus, highlights.
pub const PINK: Color = Color::hex(0xEC008C);
pub const ACCENT: Color = PINK;
pub const ACCENT2: Color = Color::hex(0x3CC8FF);
/// Warm highlight for numbers that need to pop (nominal difficulty).
pub const GOLD: Color = Color::hex(0xFFC83C);
pub const TEXT: Color = Color::hex(0xF4F4F8);
pub const DIM: Color = Color::hex(0x9A9AAA);
// Launcher / settings palette (the designer's mockups).

/// Launcher background.
pub const BG: Color = Color::hex(0x0E0E12);
/// Cards (unselected preset rows, dialogs).
pub const CARD: Color = Color::hex(0x16161B);
/// Selected card.
pub const CARD_SEL: Color = Color::hex(0x1F1E26);
/// Form field background.
pub const FIELD: Color = Color::hex(0x1B1A20);
/// Small buttons inside fields.
pub const FIELD_BTN: Color = Color::hex(0x26252D);
/// Card border / empty difficulty track.
pub const BORDER: Color = Color::hex(0x2A2A32);
/// Field border.
pub const BORDER2: Color = Color::hex(0x34343E);
/// Key-cap outline.
pub const KEYCAP: Color = Color::hex(0x3A3A44);
/// In-range difficulty chip.
pub const CHIP: Color = Color::hex(0x3A3946);
/// Secondary text.
pub const MUTED: Color = Color::hex(0xA9A9B6);
/// Field labels.
pub const MUTED2: Color = Color::hex(0xC9C9D3);
/// Faint labels (HARDER / EASIER rail).
pub const FAINT: Color = Color::hex(0x6E6E7C);
/// Selected mode tile.
pub const PINK_DARK: Color = Color::hex(0x2A1023);

/// Player marker colours, P1-P4.
pub const PLAYER_COLORS: [Color; 4] = [
    Color::hex(0xEC008C),
    Color::hex(0x3FA9FF),
    Color::hex(0xFFB21A),
    Color::hex(0x2ED18A),
];

/// Marker colour of player `p` (1-based).
pub fn player_color(p: usize) -> Color {
    PLAYER_COLORS[(p.max(1) - 1) % PLAYER_COLORS.len()]
}

/// An sRGB byte triple as a colour.
pub fn rgb8(c: [u8; 3]) -> Color {
    Color::rgb(
        f32::from(c[0]) / 255.0,
        f32::from(c[1]) / 255.0,
        f32::from(c[2]) / 255.0,
    )
}

/// The loaded fonts.
#[derive(Debug, Clone, Copy)]
pub struct Fonts {
    /// Titan One: the wordmark, speed mods, judgments.
    pub heading: FontId,
    /// System sans if available, else Titan One.
    pub body: FontId,
    /// Bold system sans if available, else `body`.
    pub bold: FontId,
    /// Archivo Black (OFL): heavy plain numbers (difficulty meters) and
    /// headline labels.
    pub heavy: FontId,
}

/// Difficulty slot colour (StepMania-style).
pub fn difficulty_color(d: Difficulty) -> Color {
    match d {
        Difficulty::Beginner => Color::hex(0x6CE0FF),
        Difficulty::Easy => Color::hex(0x5BE36A),
        Difficulty::Medium => Color::hex(0xFFE04A),
        Difficulty::Hard => Color::hex(0xFF5A5A),
        Difficulty::Challenge => Color::hex(0xC77DFF),
        Difficulty::Edit => Color::hex(0xB0B0B0),
    }
}

/// Judgment text colour.
pub fn judgment_color(j: TapJudgment) -> Color {
    match j {
        TapJudgment::Marvelous => Color::hex(0xA8F0FF),
        TapJudgment::Perfect => Color::hex(0xFFE45A),
        TapJudgment::Great => Color::hex(0x6CF078),
        TapJudgment::Good => Color::hex(0x5AA8FF),
        TapJudgment::Boo => Color::hex(0xC88CFF),
        TapJudgment::Miss => Color::hex(0xFF4A4A),
    }
}

/// Grade colour.
pub fn grade_color(g: Grade) -> Color {
    match g {
        Grade::AAAA => Color::hex(0xA8F0FF),
        Grade::AAA => Color::hex(0xFFE45A),
        Grade::AA => Color::hex(0xFFD070),
        Grade::A => Color::hex(0x6CF078),
        Grade::B => Color::hex(0x5AA8FF),
        Grade::C => Color::hex(0xC88CFF),
        Grade::D => Color::hex(0xB0B0B0),
        Grade::F => Color::hex(0xFF4A4A),
    }
}

/// Flat ink backdrop (no gradients: clean, sharp layout like the logo).
pub fn backdrop(frame: &mut Frame<'_>) {
    frame.rect(Rect::new(0.0, 0.0, W, H), INK);
}

/// A rectangle outline `t` pixels thick, drawn inside `r`.
pub fn outline(frame: &mut Frame<'_>, r: Rect, t: f32, color: Color) {
    frame.rect(Rect::new(r.x, r.y, r.w, t), color);
    frame.rect(Rect::new(r.x, r.y + r.h - t, r.w, t), color);
    frame.rect(Rect::new(r.x, r.y + t, t, r.h - 2.0 * t), color);
    frame.rect(Rect::new(r.x + r.w - t, r.y + t, t, r.h - 2.0 * t), color);
}

/// The logo's small footprint icon (same geometry as `brand/`'s
/// `draw_foot`: sole, heel and five toes), `h` tall, top-left at `pos`.
pub fn foot(frame: &mut Frame<'_>, pos: [f32; 2], h: f32, color: Color) {
    use stepcraft_render::{Blend, Shape};
    let w = h * 0.5;
    // Ellipses as (x0, y0, x1, y1) fractions of (w, h).
    const PARTS: [[f32; 4]; 7] = [
        [0.10, 0.22, 0.95, 0.72],
        [0.20, 0.55, 0.85, 1.00],
        [0.05, 0.00, 0.37, 0.20],
        [0.38, 0.02, 0.58, 0.17],
        [0.58, 0.06, 0.75, 0.20],
        [0.74, 0.12, 0.89, 0.25],
        [0.86, 0.20, 0.99, 0.31],
    ];
    for [x0, y0, x1, y1] in PARTS {
        let c = [pos[0] + w * (x0 + x1) * 0.5, pos[1] + h * (y0 + y1) * 0.5];
        let size = [w * (x1 - x0), h * (y1 - y0)];
        frame.shape(Shape::Circle, c, size, 0.0, color, Blend::Alpha);
    }
}

/// "STEPcraft" wordmark: STEP in white, craft in pink, left-aligned at `pos`.
pub fn wordmark(frame: &mut Frame<'_>, font: FontId, pos: [f32; 2], px: f32) {
    let step_w = frame.measure_text(font, "STEP", px)[0];
    frame.text(font, "STEP", pos, &style(px, TEXT, Align::Left));
    frame.text(
        font,
        "craft",
        [pos[0] + step_w + px * 0.08, pos[1]],
        &style(px, PINK, Align::Left),
    );
}

/// Shortens `s` with an ellipsis until it fits `max_w` pixels at `px`.
pub fn fit_text(frame: &Frame<'_>, font: FontId, s: &str, px: f32, max_w: f32) -> String {
    if frame.measure_text(font, s, px)[0] <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t: String = chars[..mid].iter().collect::<String>() + "...";
        if frame.measure_text(font, &t, px)[0] <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut t: String = chars[..lo]
        .iter()
        .collect::<String>()
        .trim_end()
        .to_string();
    t.push_str("...");
    t
}

/// Text style shorthand with an outline for readability over backgrounds.
pub fn style(px: f32, color: Color, align: Align) -> TextStyle {
    TextStyle::new(px).color(color).align(align).outline(
        Color::BLACK.with_alpha(0.85 * color.a),
        (px / 24.0).max(1.5),
    )
}

/// Plain text style (no outline) for body copy on panels.
pub fn plain(px: f32, color: Color, align: Align) -> TextStyle {
    TextStyle::new(px).color(color).align(align)
}

/// Truncates `s` to at most `max` characters with an ellipsis.
pub fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(3)).collect();
        t.push_str("...");
        t
    }
}
