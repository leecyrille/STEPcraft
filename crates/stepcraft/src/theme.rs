//! Colours, fonts and small drawing helpers shared by the screens.

use stepcraft_chart::Difficulty;
use stepcraft_gameplay::{Grade, TapJudgment};
use stepcraft_render::{Align, Color, FontId, Frame, Rect, TextStyle};

/// Canvas size everything is laid out in.
pub const W: f32 = 1920.0;
pub const H: f32 = 1080.0;

pub const BG_TOP: Color = Color::hex(0x10122A);
pub const BG_BOTTOM: Color = Color::hex(0x05060F);
pub const PANEL: Color = Color::rgba(0.07, 0.08, 0.16, 0.85);
pub const PANEL_HI: Color = Color::rgba(0.20, 0.22, 0.42, 0.95);
pub const ACCENT: Color = Color::hex(0xFFC83C);
pub const ACCENT2: Color = Color::hex(0x3CC8FF);
pub const TEXT: Color = Color::hex(0xF2F2F8);
pub const DIM: Color = Color::hex(0x9A9CB8);

/// The loaded fonts.
#[derive(Debug, Clone, Copy)]
pub struct Fonts {
    /// Titan One: titles, numbers, judgments.
    pub heading: FontId,
    /// System sans if available, else Titan One.
    pub body: FontId,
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

/// Vertical gradient backdrop in `bands` strips.
pub fn backdrop(frame: &mut Frame<'_>) {
    let bands = 24;
    let h = H / bands as f32;
    for i in 0..bands {
        let t = i as f32 / (bands - 1) as f32;
        frame.rect(
            Rect::new(0.0, i as f32 * h, W, h + 1.0),
            BG_TOP.lerp(BG_BOTTOM, t),
        );
    }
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
