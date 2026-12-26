//! The "flat" note skin (formerly called "cel"): StepStream's own flat look, drawn from
//! geometry here (no traced or bundled art). A bold swept-back arrow with a
//! thick dark outline, a flat fill in the quantization colour and one lighter
//! highlight band; receptors, hold/roll bodies and mines in the same style.

use tiny_skia::{FillRule, Mask, Paint, Path, PathBuilder, Pixmap, Transform};

use crate::color::{Color, Quant};
use crate::shapes::{rounded_polygon, solid, stroke, BODY_TILE, NOTE_TEX};

/// The flat arrow outline, pointing up, in a unit box (y down): a wide head
/// whose wings sweep back to a chunky stem.
pub const FLAT_ARROW_POLYGON: [[f32; 2]; 7] = [
    [0.0, -0.98],
    [0.98, 0.10],
    [0.46, -0.02],
    [0.46, 0.96],
    [-0.46, 0.96],
    [-0.46, -0.02],
    [-0.98, 0.10],
];

/// Outline colour shared by every flat-skin shape.
pub const FLAT_INK: Color = Color::hex(0x0C0C12);

const SCALE: f32 = NOTE_TEX as f32 * 0.43;
const OFFSET: [f32; 2] = [NOTE_TEX as f32 * 0.5, NOTE_TEX as f32 * 0.5];

fn arrow_path() -> Option<Path> {
    rounded_polygon(&FLAT_ARROW_POLYGON, 0.13, SCALE, OFFSET)
}

fn mask_of(path: &Path, w: u32, h: u32) -> Option<Mask> {
    let mut m = Mask::new(w, h)?;
    m.fill_path(path, FillRule::Winding, true, Transform::identity());
    Some(m)
}

/// The band `lo <= x + y <= hi` (unit arrow space) as a path: a stripe
/// parallel to the arrow's upper-left edge.
fn diagonal_band(lo: f32, hi: f32) -> Option<Path> {
    let p = |x: f32, y: f32| (x * SCALE + OFFSET[0], y * SCALE + OFFSET[1]);
    let mut pb = PathBuilder::new();
    // Corners of the stripe, extended well past the arrow.
    let pts = [
        (-2.0, lo + 2.0),
        (lo + 2.0, -2.0),
        (hi + 2.0, -2.0),
        (-2.0, hi + 2.0),
    ];
    for (i, (x, y)) in pts.into_iter().enumerate() {
        let (px, py) = p(x, y);
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    pb.close();
    pb.finish()
}

fn fill(pm: &mut Pixmap, path: &Path, paint: &Paint<'_>, mask: Option<&Mask>) {
    pm.fill_path(path, paint, FillRule::Winding, Transform::identity(), mask);
}

fn outline(pm: &mut Pixmap, path: &Path, width: f32, color: Color) {
    pm.stroke_path(
        path,
        &solid(color),
        &stroke(width),
        Transform::identity(),
        None,
    );
}

/// Light tone of a quant colour for the highlight band.
fn light(c: Color) -> Color {
    c.lerp(Color::WHITE, 0.5)
}

/// A tap note / hold head.
pub fn arrow(q: Quant) -> Pixmap {
    let mut pm = Pixmap::new(NOTE_TEX, NOTE_TEX).expect("pixmap");
    let Some(path) = arrow_path() else {
        return pm;
    };
    let s = NOTE_TEX as f32;
    let base = q.color();
    fill(&mut pm, &path, &solid(base), None);
    if let (Some(mask), Some(band)) = (
        mask_of(&path, NOTE_TEX, NOTE_TEX),
        diagonal_band(-0.8, -0.48),
    ) {
        fill(&mut pm, &band, &solid(light(base)), Some(&mask));
    }
    outline(&mut pm, &path, s * 0.085, FLAT_INK);
    pm
}

/// Receptor: dark translucent fill, thick ink outline, light rim (tint it
/// with the player's colour).
pub fn receptor() -> Pixmap {
    let mut pm = Pixmap::new(NOTE_TEX, NOTE_TEX).expect("pixmap");
    let Some(path) = arrow_path() else {
        return pm;
    };
    let s = NOTE_TEX as f32;
    fill(
        &mut pm,
        &path,
        &solid(Color::rgba(0.06, 0.06, 0.09, 0.55)),
        None,
    );
    outline(&mut pm, &path, s * 0.13, FLAT_INK);
    outline(&mut pm, &path, s * 0.06, Color::hex(0xE4E4EC));
    pm
}

/// Receptor press glow (drawn additive).
pub fn receptor_glow() -> Pixmap {
    let mut pm = Pixmap::new(NOTE_TEX, NOTE_TEX).expect("pixmap");
    if let Some(path) = arrow_path() {
        let s = NOTE_TEX as f32;
        outline(&mut pm, &path, s * 0.12, Color::WHITE.with_alpha(0.4));
        fill(&mut pm, &path, &solid(Color::WHITE.with_alpha(0.7)), None);
    }
    pm
}

fn body_width_px() -> u32 {
    crate::shapes::body_width_px()
}

/// Flat body tile: light grey fill, a white highlight band, ink edges.
fn body(w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).expect("pixmap");
    let wf = w as f32;
    let hf = h as f32;
    let rect = |x: f32, rw: f32| tiny_skia::Rect::from_xywh(x, 0.0, rw, hf);
    let paint_rect = |pm: &mut Pixmap, x: f32, rw: f32, c: Color| {
        if let Some(r) = rect(x, rw) {
            pm.fill_rect(r, &solid(c), Transform::identity(), None);
        }
    };
    paint_rect(&mut pm, 0.0, wf, Color::rgb(0.80, 0.80, 0.80));
    paint_rect(&mut pm, wf * 0.2, wf * 0.16, Color::WHITE);
    let edge = (wf * 0.09).max(3.0);
    paint_rect(&mut pm, 0.0, edge, FLAT_INK);
    paint_rect(&mut pm, wf - edge, edge, FLAT_INK);
    pm
}

pub fn hold_body() -> Pixmap {
    body(body_width_px(), BODY_TILE)
}

/// Roll body: the hold body with flat ink stripes (continuous across tiles).
pub fn roll_body() -> Pixmap {
    let w = body_width_px();
    let mut pm = body(w, BODY_TILE);
    let wf = w as f32;
    let t = BODY_TILE as f32;
    let mut pb = PathBuilder::new();
    for k in [-1.0f32, 0.0, 1.0] {
        let y = k * t * 0.5 + t * 0.25;
        pb.move_to(0.0, y);
        pb.line_to(wf, y + t * 0.22);
        pb.line_to(wf, y + t * 0.22 + t * 0.14);
        pb.line_to(0.0, y + t * 0.14);
        pb.close();
    }
    if let Some(p) = pb.finish() {
        fill(&mut pm, &p, &solid(FLAT_INK.with_alpha(0.8)), None);
    }
    pm
}

/// Tail cap: the body's flat profile ending in a round, ink-outlined end.
pub fn cap(striped: bool) -> Pixmap {
    let w = body_width_px();
    let h = (w / 2).max(1);
    let wf = w as f32;
    let hf = h as f32;
    let mut pm = Pixmap::new(w, h).expect("pixmap");
    let edge = (wf * 0.09).max(3.0);
    let mut pb = PathBuilder::new();
    pb.move_to(0.0, 0.0);
    pb.line_to(wf, 0.0);
    pb.line_to(wf, hf * 0.15);
    pb.cubic_to(wf, hf * 1.05, 0.0, hf * 1.05, 0.0, hf * 0.15);
    pb.close();
    let Some(shape) = pb.finish() else {
        return pm;
    };
    let Some(mask) = mask_of(&shape, w, h) else {
        return pm;
    };
    let tile = body(w, h);
    // The body profile clipped to the rounded end...
    pm.draw_pixmap(
        0,
        0,
        tile.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        Transform::identity(),
        Some(&mask),
    );
    if striped {
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, hf * 0.25);
        pb.line_to(wf, hf * 0.65);
        pb.line_to(wf, hf * 0.95);
        pb.line_to(0.0, hf * 0.55);
        pb.close();
        if let Some(p) = pb.finish() {
            fill(&mut pm, &p, &solid(FLAT_INK.with_alpha(0.8)), Some(&mask));
        }
    }
    // ...and an ink rim round the end, kept inside the shape (the sides
    // line up with the body's edges).
    pm.stroke_path(
        &shape,
        &solid(FLAT_INK),
        &stroke(edge * 2.0),
        Transform::identity(),
        Some(&mask),
    );
    // The flat top joins the body: no rim there.
    if let Some(r) = tiny_skia::Rect::from_xywh(edge, 0.0, wf - 2.0 * edge, edge) {
        let mut top = Pixmap::new(w, h).expect("pixmap");
        top.fill_rect(r, &solid(Color::WHITE), Transform::identity(), None);
        let tile = body(w, h);
        pm.draw_pixmap(
            0,
            0,
            tile.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            Transform::identity(),
            Some(&Mask::from_pixmap(top.as_ref(), tiny_skia::MaskType::Alpha)),
        );
    }
    pm
}

/// Mine: flat red core with one highlight, ink outline, flat spikes.
pub fn mine() -> Pixmap {
    let s = NOTE_TEX as f32;
    let c = s * 0.5;
    let mut pm = Pixmap::new(NOTE_TEX, NOTE_TEX).expect("pixmap");
    let mut pb = PathBuilder::new();
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0 + std::f32::consts::FRAC_PI_8;
        let (sa, ca) = a.sin_cos();
        let (sb, cb) = (a + 0.38).sin_cos();
        let (sc, cc) = (a - 0.38).sin_cos();
        pb.move_to(c + ca * s * 0.47, c + sa * s * 0.47);
        pb.line_to(c + cb * s * 0.24, c + sb * s * 0.24);
        pb.line_to(c + cc * s * 0.24, c + sc * s * 0.24);
        pb.close();
    }
    if let Some(p) = pb.finish() {
        fill(&mut pm, &p, &solid(Color::hex(0x8A8A96)), None);
        outline(&mut pm, &p, s * 0.04, FLAT_INK);
    }
    if let Some(core) = PathBuilder::from_circle(c, c, s * 0.29) {
        fill(&mut pm, &core, &solid(Color::hex(0xE0203A)), None);
        if let (Some(mask), Some(hl)) = (
            mask_of(&core, NOTE_TEX, NOTE_TEX),
            PathBuilder::from_circle(c - s * 0.07, c - s * 0.07, s * 0.2),
        ) {
            // Lighter disc offset up-left, cut back by the base colour:
            // leaves a crescent highlight.
            fill(&mut pm, &hl, &solid(Color::hex(0xFF7A8C)), Some(&mask));
            if let Some(cut) = PathBuilder::from_circle(c - s * 0.02, c - s * 0.02, s * 0.19) {
                fill(&mut pm, &cut, &solid(Color::hex(0xE0203A)), Some(&mask));
            }
        }
        outline(&mut pm, &core, s * 0.075, FLAT_INK);
    }
    if let Some(dot) = PathBuilder::from_circle(c, c, s * 0.07) {
        fill(&mut pm, &dot, &solid(Color::WHITE), None);
        outline(&mut pm, &dot, s * 0.03, FLAT_INK);
    }
    pm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cel_arrow_is_flat_with_an_ink_outline() {
        for q in Quant::ALL {
            let pm = arrow(q);
            let want = q.color().to_rgba8();
            // Lower stem: flat base colour (premultiplied, opaque).
            let p = pm.pixel(NOTE_TEX / 2 + 6, NOTE_TEX * 3 / 4).unwrap();
            let d = (p.red() as i32 - want[0] as i32).abs()
                + (p.green() as i32 - want[1] as i32).abs()
                + (p.blue() as i32 - want[2] as i32).abs();
            assert!(d < 12, "{q:?}: {p:?} vs {want:?}");
            assert_eq!(p.alpha(), 255);
        }
        let pm = arrow(Quant::Q4);
        // The bottom edge of the stem is ink.
        let y = (OFFSET[1] + SCALE * 0.96) as u32;
        let ink = pm.pixel(NOTE_TEX / 2, y).unwrap();
        assert!(ink.red() < 40 && ink.alpha() > 200, "{ink:?}");
        // Corners are empty.
        assert_eq!(pm.pixel(1, 1).unwrap().alpha(), 0);
        assert_eq!(pm.pixel(NOTE_TEX - 2, NOTE_TEX - 2).unwrap().alpha(), 0);
        // The highlight band is lighter than the base.
        let hx = OFFSET[0] - SCALE * 0.35;
        let hy = OFFSET[1] - SCALE * 0.3;
        let h = pm.pixel(hx as u32, hy as u32).unwrap();
        let base = Quant::Q4.color().to_rgba8();
        assert!(
            u32::from(h.green()) > u32::from(base[1]) + 40,
            "band {h:?} vs base {base:?}"
        );
    }

    #[test]
    fn cel_parts_rasterize() {
        for pm in [
            receptor(),
            receptor_glow(),
            hold_body(),
            roll_body(),
            cap(false),
            cap(true),
            mine(),
        ] {
            assert!(pm.pixels().iter().any(|p| p.alpha() > 0));
        }
        let b = hold_body();
        assert!(b.pixel(1, 5).unwrap().red() < 40, "ink edge");
        assert_eq!(b.pixel(b.width() / 2 + 8, 5).unwrap().alpha(), 255);
    }
}
