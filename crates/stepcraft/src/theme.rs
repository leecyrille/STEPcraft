//! Colours, fonts and small drawing helpers shared by the screens.

use std::sync::RwLock;

use stepcraft_chart::Difficulty;
use stepcraft_config::{Rgb, ThemeSettings};
use stepcraft_gameplay::{Grade, TapJudgment};
use stepcraft_render::{Align, Color, FontId, Frame, Rect, TextStyle};

/// Canvas size everything is laid out in.
pub const W: f32 = 1920.0;
pub const H: f32 = 1080.0;

// Flat, hard-edged palette from the logo: ink, white and the STEPcraft pink.
// Every colour comes from `settings.theme` (hot-reloaded): screens read the
// live palette through [`pal`].

/// Declares [`Palette`] with one [`Color`] per `settings.theme.colors` key.
macro_rules! palette {
    ($( $field:ident ),* $(,)?) => {
        /// The live theme palette (see `stepcraft_config::ThemeColors` for
        /// what each colour is for) plus the player colours.
        #[derive(Debug, Clone, Copy, PartialEq)]
        pub struct Palette {
            $( pub $field: Color, )*
            /// Player marker colours, P1-P4.
            pub players: [Color; 4],
        }

        impl Palette {
            /// The palette for a `[theme]` config section.
            pub fn from_config(t: &ThemeSettings) -> Self {
                Palette {
                    $( $field: rgb(t.colors.$field), )*
                    players: t.players.all().map(rgb),
                }
            }
        }
    };
}

palette!(
    background,
    menu_background,
    panel,
    panel_raised,
    card,
    card_selected,
    field,
    field_button,
    line,
    border,
    border_strong,
    keycap,
    chip,
    text,
    text_dim,
    muted,
    label,
    faint,
    accent,
    selection,
    accent2,
    highlight,
    highlight_mid,
    highlight_end,
    outline,
    row,
    tile,
    tile_active,
    border_active,
    backdrop_line,
    backdrop_line2,
    judgment_marvelous,
    judgment_perfect,
    judgment_great,
    judgment_good,
    judgment_boo,
    judgment_miss,
    hold_ok,
    hold_ng,
    life_normal,
    life_hot,
    life_danger,
    life_failed,
    grade_aaaa,
    grade_aaa,
    grade_aa,
    grade_a,
    grade_b,
    grade_c,
    grade_d,
    grade_f,
    difficulty_beginner,
    difficulty_easy,
    difficulty_medium,
    difficulty_hard,
    difficulty_challenge,
    difficulty_edit,
);

fn rgb(c: Rgb) -> Color {
    rgb8(c.bytes())
}

impl Default for Palette {
    fn default() -> Self {
        Palette::from_config(&ThemeSettings::default())
    }
}

static PALETTE: RwLock<Option<Palette>> = RwLock::new(None);

/// The live palette.
pub fn pal() -> Palette {
    if let Some(p) = *PALETTE.read().unwrap_or_else(|e| e.into_inner()) {
        return p;
    }
    let p = Palette::default();
    *PALETTE.write().unwrap_or_else(|e| e.into_inner()) = Some(p);
    p
}

/// Switches to the colours in `t` (on start and whenever the config changes).
/// Returns true if anything changed.
pub fn apply(t: &ThemeSettings) -> bool {
    let p = Palette::from_config(t);
    let mut cur = PALETTE.write().unwrap_or_else(|e| e.into_inner());
    if *cur == Some(p) {
        return false;
    }
    *cur = Some(p);
    true
}

/// Marker colour of player `p` (1-based).
pub fn player_color(p: usize) -> Color {
    pal().players[(p.max(1) - 1) % 4]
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
    /// Inter Regular (400): body copy and hints.
    pub body: FontId,
    /// Inter Medium (500).
    pub medium: FontId,
    /// Inter SemiBold (600): titles, artists, group tabs.
    pub semi: FontId,
    /// Inter Bold (700): names, labels.
    pub bold: FontId,
    /// Inter ExtraBold (800): headings, letter-spaced captions, key caps.
    pub xbold: FontId,
    /// Inter Black (900): difficulty chips, level numbers, grades.
    pub heavy: FontId,
}

/// Difficulty slot colour (StepMania-style).
pub fn difficulty_color(d: Difficulty) -> Color {
    let p = pal();
    match d {
        Difficulty::Beginner => p.difficulty_beginner,
        Difficulty::Easy => p.difficulty_easy,
        Difficulty::Medium => p.difficulty_medium,
        Difficulty::Hard => p.difficulty_hard,
        Difficulty::Challenge => p.difficulty_challenge,
        Difficulty::Edit => p.difficulty_edit,
    }
}

/// Judgment text colour.
pub fn judgment_color(j: TapJudgment) -> Color {
    let p = pal();
    match j {
        TapJudgment::Marvelous => p.judgment_marvelous,
        TapJudgment::Perfect => p.judgment_perfect,
        TapJudgment::Great => p.judgment_great,
        TapJudgment::Good => p.judgment_good,
        TapJudgment::Boo => p.judgment_boo,
        TapJudgment::Miss => p.judgment_miss,
    }
}

/// Grade colour.
pub fn grade_color(g: Grade) -> Color {
    let p = pal();
    match g {
        Grade::AAAA => p.grade_aaaa,
        Grade::AAA => p.grade_aaa,
        Grade::AA => p.grade_aa,
        Grade::A => p.grade_a,
        Grade::B => p.grade_b,
        Grade::C => p.grade_c,
        Grade::D => p.grade_d,
        Grade::F => p.grade_f,
    }
}

/// Flat ink backdrop (no gradients: clean, sharp layout like the logo).
pub fn backdrop(frame: &mut Frame<'_>) {
    frame.rect(Rect::new(0.0, 0.0, W, H), pal().background);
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
    frame.text(font, "STEP", pos, &style(px, pal().text, Align::Left));
    frame.text(
        font,
        "craft",
        [pos[0] + step_w + px * 0.08, pos[1]],
        &style(px, pal().accent, Align::Left),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_follows_config() {
        let mut t = ThemeSettings::default();
        let d = Palette::from_config(&t);
        assert_eq!(d.accent.to_rgba8(), [0xEC, 0x00, 0x8C, 0xFF]);
        assert_eq!(d.players[1].to_rgba8(), [0x3F, 0xA9, 0xFF, 0xFF]);
        assert_eq!(d.players[2].to_rgba8(), [0x2E, 0xD1, 0x8A, 0xFF]);
        t.colors.accent = Rgb(0x00FF00);
        t.players.p4 = Rgb(0x112233);
        let p = Palette::from_config(&t);
        assert_eq!(p.accent.to_rgba8(), [0, 255, 0, 255]);
        assert_eq!(p.players[3].to_rgba8(), [0x11, 0x22, 0x33, 0xFF]);
        assert_ne!(p, d);
    }
}
