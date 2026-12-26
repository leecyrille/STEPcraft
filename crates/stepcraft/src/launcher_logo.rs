//! Front-end launcher logos (CoinOps and the like): the StepStream logo on
//! the left, the preset's speed mod (pink) and difficulty range with the
//! small footprint (white) on the right, all with a dark outline, on a
//! transparent 1200 x 450 PNG. The same layout as `brand/stepstream_brand.py`
//! (which made `brand/out/stepstream-C450-7-11.png`), drawn on the CPU with
//! fontdue so it runs anywhere, with no GPU and no Python.

use anyhow::{anyhow, Context, Result};
use image::imageops::FilterType;
use image::RgbaImage;

/// Logo size in pixels.
pub const SIZE: [u32; 2] = [1200, 450];

const PINK: [f32; 3] = [236.0 / 255.0, 0.0, 140.0 / 255.0];
const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
/// Outline colour (the brand's ink).
const INK: [f32; 3] = [10.0 / 255.0, 10.0 / 255.0, 14.0 / 255.0];

/// Premultiplied RGBA canvas.
struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Self {
        Canvas {
            w: w as usize,
            h: h as usize,
            px: vec![[0.0; 4]; (w * h) as usize],
        }
    }

    /// Paints `color` through a coverage `mask` (same size as the canvas).
    fn fill(&mut self, mask: &[f32], color: [f32; 3]) {
        for (p, &a) in self.px.iter_mut().zip(mask) {
            if a <= 0.0 {
                continue;
            }
            let a = a.min(1.0);
            for k in 0..3 {
                p[k] = color[k] * a + p[k] * (1.0 - a);
            }
            p[3] = a + p[3] * (1.0 - a);
        }
    }

    /// Composites a straight-alpha image at (x, y).
    fn draw_image(&mut self, img: &RgbaImage, x: i64, y: i64) {
        for (ix, iy, p) in img.enumerate_pixels() {
            let (cx, cy) = (x + i64::from(ix), y + i64::from(iy));
            if cx < 0 || cy < 0 || cx >= self.w as i64 || cy >= self.h as i64 {
                continue;
            }
            let a = f32::from(p[3]) / 255.0;
            if a <= 0.0 {
                continue;
            }
            let d = &mut self.px[cy as usize * self.w + cx as usize];
            for k in 0..3 {
                d[k] = f32::from(p[k]) / 255.0 * a + d[k] * (1.0 - a);
            }
            d[3] = a + d[3] * (1.0 - a);
        }
    }

    fn into_image(self) -> RgbaImage {
        let mut out = RgbaImage::new(self.w as u32, self.h as u32);
        for (o, p) in out.pixels_mut().zip(&self.px) {
            let a = p[3].clamp(0.0, 1.0);
            let un = |c: f32| {
                if a > 0.0 {
                    ((c / a).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                } else {
                    0
                }
            };
            *o = image::Rgba([un(p[0]), un(p[1]), un(p[2]), (a * 255.0 + 0.5) as u8]);
        }
        out
    }
}

/// A line of text laid out at one size: glyph coverage in a box.
struct TextMask {
    /// Ink box size.
    w: usize,
    h: usize,
    cov: Vec<f32>,
    /// Ink box top relative to the baseline (down is positive).
    top: i32,
}

fn layout(font: &fontdue::Font, text: &str, px: f32) -> TextMask {
    let mut glyphs = Vec::new();
    let mut pen = 0.0f32;
    let mut prev: Option<char> = None;
    for c in text.chars() {
        if let Some(p) = prev {
            pen += font.horizontal_kern(p, c, px).unwrap_or(0.0);
        }
        let (m, bmp) = font.rasterize(c, px);
        let x = pen.round() as i32 + m.xmin;
        let y = -(m.ymin + m.height as i32);
        glyphs.push((x, y, m.width, m.height, bmp));
        pen += m.advance_width;
        prev = Some(c);
    }
    let left = glyphs.iter().map(|g| g.0).min().unwrap_or(0);
    let top = glyphs.iter().map(|g| g.1).min().unwrap_or(0);
    let right = glyphs.iter().map(|g| g.0 + g.2 as i32).max().unwrap_or(0);
    let bottom = glyphs.iter().map(|g| g.1 + g.3 as i32).max().unwrap_or(0);
    let (w, h) = (
        (right - left).max(0) as usize,
        (bottom - top).max(0) as usize,
    );
    let mut cov = vec![0.0f32; w * h];
    for (x, y, gw, gh, bmp) in glyphs {
        for row in 0..gh {
            for col in 0..gw {
                let v = f32::from(bmp[row * gw + col]) / 255.0;
                let i = (y - top) as usize + row;
                let j = (x - left) as usize + col;
                let c = &mut cov[i * w + j];
                *c = (*c + v).min(1.0);
            }
        }
    }
    TextMask { w, h, cov, top }
}

/// The largest size from `max_h` down (in 5 % steps) whose ink fits
/// `max_w` x `max_h`, like the brand script's `fit`.
fn fit(font: &fontdue::Font, text: &str, max_w: f32, max_h: f32) -> f32 {
    let mut px = max_h.floor();
    while px > 10.0 {
        let m = layout(font, text, px);
        if m.w as f32 <= max_w && m.h as f32 <= max_h {
            return px;
        }
        px = (px * 0.95).floor();
    }
    px
}

/// Coverage of the text placed with its ink box at (x, y), plus its
/// outline grown by `ow` pixels.
fn place(mask: &TextMask, w: usize, h: usize, x: i32, y: i32, ow: f32) -> (Vec<f32>, Vec<f32>) {
    let mut fill = vec![0.0f32; w * h];
    for row in 0..mask.h {
        for col in 0..mask.w {
            let (cx, cy) = (x + col as i32, y + row as i32);
            if cx >= 0 && cy >= 0 && (cx as usize) < w && (cy as usize) < h {
                fill[cy as usize * w + cx as usize] = mask.cov[row * mask.w + col];
            }
        }
    }
    (dilate(&fill, w, h, ow), fill)
}

/// Grows a coverage mask by a disc of radius `r` (soft edge).
fn dilate(mask: &[f32], w: usize, h: usize, r: f32) -> Vec<f32> {
    let ri = r.ceil() as i32;
    let offsets: Vec<(i32, i32, f32)> = (-ri..=ri)
        .flat_map(|dy| (-ri..=ri).map(move |dx| (dx, dy)))
        .filter_map(|(dx, dy)| {
            let d = ((dx * dx + dy * dy) as f32).sqrt();
            let k = (r + 0.5 - d).clamp(0.0, 1.0);
            (k > 0.0).then_some((dx, dy, k))
        })
        .collect();
    let mut out = vec![0.0f32; w * h];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let v = mask[y as usize * w + x as usize];
            if v <= 0.0 {
                continue;
            }
            for &(dx, dy, k) in &offsets {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                    continue;
                }
                let o = &mut out[ny as usize * w + nx as usize];
                *o = o.max(v * k);
            }
        }
    }
    out
}

/// Coverage of filled ellipses (x0, y0, x1, y1), 4x4 supersampled.
fn ellipses(shapes: &[[f32; 4]], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h];
    for &[x0, y0, x1, y1] in shapes {
        let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
        let (rx, ry) = (((x1 - x0) * 0.5).max(0.01), ((y1 - y0) * 0.5).max(0.01));
        let xs = (x0.floor().max(0.0) as usize)..(x1.ceil().max(0.0) as usize).min(w);
        let ys = (y0.floor().max(0.0) as usize)..(y1.ceil().max(0.0) as usize).min(h);
        for y in ys {
            for x in xs.clone() {
                let mut hits = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let px = x as f32 + (sx as f32 + 0.5) / 4.0;
                        let py = y as f32 + (sy as f32 + 0.5) / 4.0;
                        let (dx, dy) = ((px - cx) / rx, (py - cy) / ry);
                        if dx * dx + dy * dy <= 1.0 {
                            hits += 1;
                        }
                    }
                }
                let o = &mut out[y * w + x];
                *o = o.max(hits as f32 / 16.0);
            }
        }
    }
    out
}

/// The footprint's ellipses (`brand/`'s `draw_foot`, also
/// [`crate::theme::foot`]), `h` tall with its top-left at (x, y), grown by
/// `grow` pixels on every side.
fn foot_shapes(x: f32, y: f32, h: f32, grow: f32) -> Vec<[f32; 4]> {
    const PARTS: [[f32; 4]; 7] = [
        [0.10, 0.22, 0.95, 0.72],
        [0.20, 0.55, 0.85, 1.00],
        [0.05, 0.00, 0.37, 0.20],
        [0.38, 0.02, 0.58, 0.17],
        [0.58, 0.06, 0.75, 0.20],
        [0.74, 0.12, 0.89, 0.25],
        [0.86, 0.20, 0.99, 0.31],
    ];
    let w = h * 0.5;
    PARTS
        .iter()
        .map(|[a, b, c, d]| {
            [
                x + w * a - grow,
                y + h * b - grow,
                x + w * c + grow,
                y + h * d + grow,
            ]
        })
        .collect()
}

/// Renders a launcher logo: `logo` (the StepStream logo, straight RGBA) on
/// the left, `speed` (e.g. "C450") and `range` (e.g. "7-11", may be empty)
/// on the right in `font` (the shipped Titan One).
pub fn render(logo: &RgbaImage, font: &fontdue::Font, speed: &str, range: &str) -> RgbaImage {
    let [cw, ch] = SIZE;
    let (w, h) = (cw as usize, ch as usize);
    let (wf, hf) = (cw as f32, ch as f32);
    let mut canvas = Canvas::new(cw, ch);

    // The logo: ~64 % of the width, vertically centred. Resampled in
    // premultiplied alpha so the clear corners don't fringe.
    let (lw, lh) = (logo.width().max(1) as f32, logo.height().max(1) as f32);
    let scale = (wf * 0.64 / lw).min(hf * 0.9 / lh);
    let (sw, sh) = (((lw * scale) as u32).max(1), ((lh * scale) as u32).max(1));
    let mut pre = logo.clone();
    for p in pre.pixels_mut() {
        let a = u16::from(p[3]);
        for c in &mut p.0[..3] {
            *c = ((u16::from(*c) * a + 127) / 255) as u8;
        }
    }
    let mut small = image::imageops::resize(&pre, sw, sh, FilterType::Lanczos3);
    for p in small.pixels_mut() {
        let a = u16::from(p[3]);
        for c in &mut p.0[..3] {
            if let Some(v) = (u16::from(*c) * 255 + a / 2).checked_div(a) {
                *c = v.min(255) as u8;
            }
        }
    }
    canvas.draw_image(&small, 0, i64::from((ch - sh) / 2));

    // The text block on the right.
    let x0 = sw as f32 + wf * 0.035;
    let box_w = wf - x0;
    let cx = x0 + box_w / 2.0;
    let ow = hf * 0.012;
    // Vertical "middle" anchor: halfway between ascender and descender.
    let middle = |px: f32| -> f32 {
        font.horizontal_line_metrics(px)
            .map_or(0.0, |m| (m.ascent + m.descent) / 2.0)
    };
    let mut draw_text = |text: &str, px: f32, centre: [f32; 2], color: [f32; 3]| -> TextMask {
        let m = layout(font, text, px);
        let baseline = centre[1] + middle(px);
        let x = (centre[0] - m.w as f32 / 2.0).round() as i32;
        let y = (baseline + m.top as f32).round() as i32;
        let (outline, fill) = place(&m, w, h, x, y, ow);
        canvas.fill(&outline, INK);
        canvas.fill(&fill, color);
        m
    };
    let px1 = fit(font, speed, box_w, hf * 0.30);
    draw_text(speed, px1, [cx, hf * 0.36], PINK);
    if !range.is_empty() {
        let px2 = fit(font, range, box_w, hf * 0.20);
        let m = layout(font, range, px2);
        let fh = m.h as f32 * 1.05;
        let fw = fh * 0.5;
        let gap = fh * 0.18;
        let total = m.w as f32 + gap + fw;
        let tx = cx - total / 2.0 + m.w as f32 / 2.0;
        let bot_cy = hf * 0.70;
        draw_text(range, px2, [tx, bot_cy], WHITE);
        let fx = tx + m.w as f32 / 2.0 + gap;
        let fy = bot_cy - fh / 2.0;
        canvas.fill(&ellipses(&foot_shapes(fx, fy, fh, ow), w, h), INK);
        canvas.fill(&ellipses(&foot_shapes(fx, fy, fh, 0.0), w, h), WHITE);
    }
    canvas.into_image()
}

/// Loads the shipped number font (Titan One).
pub fn number_font() -> Result<fontdue::Font> {
    let path = crate::assets::find_font(crate::assets::HEADING_FONT)
        .with_context(|| format!("font {} not found", crate::assets::HEADING_FONT))?;
    let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
        .map_err(|e| anyhow!("{}: {e}", path.display()))
}

/// A preset's launcher logo: the installed StepStream logo with its speed
/// mod and MIN-MAX range.
pub fn for_preset(l: &stepcraft_config::Launcher) -> Result<RgbaImage> {
    let path = crate::assets::find_image(crate::assets::LOGO_IMAGE)
        .with_context(|| format!("{} not found", crate::assets::LOGO_IMAGE))?;
    let logo = crate::logo::read(&path)?;
    Ok(render(
        &logo,
        &number_font()?,
        &l.speed_mod.to_string(),
        &l.range_label(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same layout as the brand script's C450 7-11 logo: the alpha
    /// masks overlap almost entirely.
    #[test]
    fn matches_the_brand_script() {
        let reference = crate::assets::find_image("stepstream-C450-7-11.png")
            .expect("brand/out/stepstream-C450-7-11.png");
        let reference = crate::logo::read(&reference).unwrap();
        let l =
            stepcraft_config::Launcher::new("C450", stepcraft_config::SpeedMod::C(450), 7, 9, 11);
        let ours = for_preset(&l).unwrap();
        assert_eq!(ours.dimensions(), reference.dimensions());
        let (mut both, mut either) = (0u32, 0u32);
        for (a, b) in ours.pixels().zip(reference.pixels()) {
            let (a, b) = (a[3] > 127, b[3] > 127);
            both += u32::from(a && b);
            either += u32::from(a || b);
        }
        let iou = both as f32 / either as f32;
        eprintln!("alpha overlap with the brand script's logo: {iou}");
        assert!(iou > 0.9, "alpha overlap {iou}");
        // The speed text is pink, the range white, both outlined in ink.
        let pink = ours
            .pixels()
            .filter(|p| p[3] == 255 && p[0] > 200 && p[1] < 40 && p[2] > 110 && p[2] < 170)
            .count();
        assert!(pink > 10_000, "pink pixels {pink}");
        assert_eq!(ours.get_pixel(1199, 0)[3], 0, "transparent corner");
    }

    #[test]
    fn foot_and_outline_geometry() {
        let f = foot_shapes(10.0, 20.0, 40.0, 0.0);
        assert_eq!(f.len(), 7);
        assert_eq!(f[1], [14.0, 42.0, 27.0, 60.0]);
        let g = foot_shapes(10.0, 20.0, 40.0, 2.0);
        assert_eq!(g[1], [12.0, 40.0, 29.0, 62.0]);
        // Dilation by 2 px turns a single pixel into a disc.
        let mut m = vec![0.0; 49];
        m[24] = 1.0;
        let d = dilate(&m, 7, 7, 2.0);
        assert_eq!(d[24], 1.0);
        assert_eq!(d[24 + 1], 1.0);
        assert_eq!(d[24 + 2], 0.5, "soft edge");
        assert_eq!(d[0], 0.0);
    }
}
