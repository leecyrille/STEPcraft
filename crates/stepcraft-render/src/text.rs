//! Text: TTF loading (fontdue), a glyph cache living in the shared atlas, and layout.

use std::collections::HashMap;

use fontdue::{Font, FontSettings};

use crate::atlas::{PackerMark, ShelfPacker};
use crate::color::Color;
use crate::math::UvRect;

/// Handle of a loaded font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FontId(pub(crate) u16);

/// Horizontal alignment relative to the text position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// Position is the left edge.
    #[default]
    Left,
    /// Position is the centre.
    Center,
    /// Position is the right edge.
    Right,
}

/// How to draw a piece of text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Font size in canvas pixels (em height).
    pub px: f32,
    /// Fill colour.
    pub color: Color,
    /// Horizontal alignment.
    pub align: Align,
    /// Outline colour and thickness in canvas pixels (drawn as 8 offset copies).
    pub outline: Option<(Color, f32)>,
    /// Drop shadow colour and offset.
    pub shadow: Option<(Color, [f32; 2])>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            px: 32.0,
            color: Color::WHITE,
            align: Align::Left,
            outline: None,
            shadow: None,
        }
    }
}

impl TextStyle {
    /// Plain text of size `px`.
    pub fn new(px: f32) -> Self {
        Self {
            px,
            ..Self::default()
        }
    }

    /// Builder: colour.
    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Builder: alignment.
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Builder: outline.
    pub fn outline(mut self, color: Color, width: f32) -> Self {
        self.outline = Some((color, width));
        self
    }

    /// Builder: drop shadow.
    pub fn shadow(mut self, color: Color, offset: [f32; 2]) -> Self {
        self.shadow = Some((color, offset));
        self
    }
}

/// A cached glyph bitmap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glyph {
    pub uv: UvRect,
    pub w: f32,
    pub h: f32,
    /// Offset of the bitmap's left edge from the pen.
    pub xmin: f32,
    /// Offset of the bitmap's top edge above the baseline (positive = up).
    pub top: f32,
}

/// A glyph bitmap waiting to be uploaded to the GPU atlas.
pub(crate) struct PendingUpload {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// Glyph bitmaps cached in the shared atlas.
pub(crate) struct GlyphCache {
    map: HashMap<(u16, u16, u16), Option<Glyph>>,
    pub pending: Vec<PendingUpload>,
    mark: Option<PackerMark>,
}

/// Fonts plus the glyph cache (separate fields so both can be borrowed at once).
pub(crate) struct TextSystem {
    pub fonts: Vec<Font>,
    pub glyphs: GlyphCache,
}

/// Size key: text is rasterized at whole-pixel sizes.
pub(crate) fn size_key(px: f32) -> u16 {
    px.round().clamp(1.0, 1024.0) as u16
}

impl TextSystem {
    pub fn new() -> Self {
        Self {
            fonts: Vec::new(),
            glyphs: GlyphCache {
                map: HashMap::new(),
                pending: Vec::new(),
                mark: None,
            },
        }
    }

    /// Remember where the permanent atlas content ends so the cache can be flushed.
    pub fn set_mark(&mut self, mark: PackerMark) {
        self.glyphs.mark = Some(mark);
    }

    pub fn add_font(&mut self, bytes: &[u8]) -> Result<FontId, String> {
        let font = Font::from_bytes(bytes, FontSettings::default()).map_err(|e| e.to_string())?;
        self.fonts.push(font);
        Ok(FontId((self.fonts.len() - 1) as u16))
    }

    pub fn font(&self, id: FontId) -> &Font {
        &self.fonts[id.0 as usize]
    }
}

impl GlyphCache {
    /// Look up (rasterizing on a miss) a glyph. `None` for blank glyphs (space).
    pub fn get(
        &mut self,
        packer: &mut ShelfPacker,
        font_id: FontId,
        font: &Font,
        index: u16,
        px: f32,
    ) -> Option<Glyph> {
        let key = (font_id.0, index, size_key(px));
        if let Some(g) = self.map.get(&key) {
            return *g;
        }
        let (m, coverage) = font.rasterize_indexed(index, key.2 as f32);
        if m.width == 0 || m.height == 0 {
            self.map.insert(key, None);
            return None;
        }
        let (w, h) = (m.width as u32, m.height as u32);
        let rect = match packer.pack(w, h) {
            Some(r) => r,
            None => {
                // Atlas full: drop every cached glyph and start over.
                log::warn!("glyph atlas full; flushing the glyph cache");
                let mark = self.mark.as_ref()?;
                packer.reset_to(mark);
                self.map.clear();
                self.pending.clear();
                packer.pack(w, h)?
            }
        };
        let rgba = coverage.iter().flat_map(|&a| [a, a, a, a]).collect();
        self.pending.push(PendingUpload {
            x: rect.x,
            y: rect.y,
            w,
            h,
            rgba,
        });
        let g = Glyph {
            uv: UvRect::from_pixels(rect.x, rect.y, w, h, packer.size()),
            w: w as f32,
            h: h as f32,
            xmin: m.xmin as f32,
            top: m.ymin as f32 + h as f32,
        };
        self.map.insert(key, Some(g));
        Some(g)
    }
}

/// Line height for a font at `px`.
pub fn line_height(font: &Font, px: f32) -> f32 {
    font.horizontal_line_metrics(px)
        .map(|m| m.new_line_size)
        .unwrap_or(px * 1.2)
}

/// Ascent (baseline distance from the line top) for a font at `px`.
pub fn ascent(font: &Font, px: f32) -> f32 {
    font.horizontal_line_metrics(px)
        .map(|m| m.ascent)
        .unwrap_or(px * 0.8)
}

/// Distance from the line top to the middle of the capital letters, so
/// labels can be centred on a line visually.
pub fn cap_middle(font: &Font, px: f32) -> f32 {
    let cap = font.metrics('H', px).height as f32;
    ascent(font, px) - cap * 0.5
}

/// Width of a single line (no newlines considered).
pub fn line_width(font: &Font, line: &str, px: f32) -> f32 {
    let mut w = 0.0;
    layout_line(font, line, px, |_, _| {}, &mut w);
    w
}

/// Size `[width, height]` of (possibly multi-line) text.
pub fn measure(font: &Font, text: &str, px: f32) -> [f32; 2] {
    let px = size_key(px) as f32;
    let mut w: f32 = 0.0;
    let mut lines = 0;
    for line in text.split('\n') {
        w = w.max(line_width(font, line, px));
        lines += 1;
    }
    [w, lines as f32 * line_height(font, px)]
}

/// Walk a line, calling `emit(glyph_index, pen_x)` per character; writes the width.
pub fn layout_line(
    font: &Font,
    line: &str,
    px: f32,
    mut emit: impl FnMut(u16, f32),
    width: &mut f32,
) {
    let mut pen = 0.0f32;
    let mut prev: Option<u16> = None;
    for c in line.chars() {
        let idx = font.lookup_glyph_index(c);
        if let Some(p) = prev {
            pen += font.horizontal_kern_indexed(p, idx, px).unwrap_or(0.0);
        }
        emit(idx, pen);
        pen += font.metrics_indexed(idx, px).advance_width;
        prev = Some(idx);
    }
    *width = pen;
}

/// Lay out text with its top-left/centre/right anchor at `pos`; calls
/// `emit(glyph_index, pen_x, baseline_y)` for every character.
pub fn layout(
    font: &Font,
    text: &str,
    pos: [f32; 2],
    px: f32,
    align: Align,
    mut emit: impl FnMut(u16, f32, f32),
) {
    let px = size_key(px) as f32;
    let lh = line_height(font, px);
    let mut baseline = pos[1] + ascent(font, px);
    for line in text.split('\n') {
        let x0 = match align {
            Align::Left => pos[0],
            Align::Center => pos[0] - line_width(font, line, px) * 0.5,
            Align::Right => pos[0] - line_width(font, line, px),
        };
        let mut w = 0.0;
        layout_line(
            font,
            line,
            px,
            |g, x| emit(g, (x0 + x).round(), baseline.round()),
            &mut w,
        );
        baseline += lh;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titan() -> Font {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../brand/fonts/TitanOne-Regular.ttf"
        );
        Font::from_bytes(std::fs::read(path).unwrap(), FontSettings::default()).unwrap()
    }

    #[test]
    fn measure_grows_with_text_and_size() {
        let f = titan();
        let a = measure(&f, "7", 100.0);
        let b = measure(&f, "7  8  9", 100.0);
        assert!(b[0] > a[0] * 3.0);
        let c = measure(&f, "7  8  9", 200.0);
        assert!((c[0] / b[0] - 2.0).abs() < 0.05);
        let two = measure(&f, "A\nB", 50.0);
        assert!((two[1] - 2.0 * line_height(&f, 50.0)).abs() < 1e-3);
    }

    #[test]
    fn alignment_positions_lines() {
        let f = titan();
        let w = line_width(&f, "MARVELOUS", 64.0);
        let mut xs = Vec::new();
        layout(
            &f,
            "MARVELOUS",
            [960.0, 0.0],
            64.0,
            Align::Center,
            |_, x, _| xs.push(x),
        );
        assert!((xs[0] - (960.0 - w * 0.5)).abs() <= 1.0);
        let mut xs = Vec::new();
        layout(
            &f,
            "MARVELOUS",
            [960.0, 0.0],
            64.0,
            Align::Right,
            |_, x, _| xs.push(x),
        );
        assert!(xs.iter().all(|&x| x < 960.0));
        let mut ys = Vec::new();
        layout(&f, "a\nb", [0.0, 100.0], 40.0, Align::Left, |_, _, y| {
            ys.push(y)
        });
        assert!(ys[0] > 100.0 && ys[1] > ys[0]);
    }

    #[test]
    fn glyphs_are_cached_in_the_atlas() {
        let mut ts = TextSystem::new();
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../brand/fonts/Yellowtail-Regular.ttf"
        ))
        .unwrap();
        let id = ts.add_font(&bytes).unwrap();
        let mut packer = ShelfPacker::new(256, 256, 1);
        ts.set_mark(packer.mark());
        let idx = ts.font(id).lookup_glyph_index('S');
        let TextSystem { fonts, glyphs } = &mut ts;
        let font = &fonts[0];
        let g1 = glyphs.get(&mut packer, id, font, idx, 48.0).unwrap();
        let g2 = glyphs.get(&mut packer, id, font, idx, 48.2).unwrap();
        assert_eq!(g1, g2);
        assert_eq!(glyphs.pending.len(), 1);
        let space = font.lookup_glyph_index(' ');
        assert!(glyphs.get(&mut packer, id, font, space, 48.0).is_none());
        // Fill the tiny atlas until it flushes; it must keep working.
        for px in 20..120 {
            assert!(
                glyphs.get(&mut packer, id, font, idx, px as f32).is_some(),
                "px {px}"
            );
        }
    }
}
