//! Procedural note-skin textures, rasterized with tiny-skia into the atlas at startup.
//!
//! No art assets yet: arrows, receptors, hold/roll bodies, mines and flashes are
//! all drawn from geometry here. Pixels are premultiplied RGBA8.

use tiny_skia::{
    Color as SkColor, FillRule, GradientStop, LineJoin, LinearGradient, Paint, Path, PathBuilder,
    Pixmap, Point, RadialGradient, SpreadMode, Stroke, Transform,
};

use crate::atlas::{AtlasRect, ShelfPacker};
use crate::color::{Color, Quant};
use crate::math::UvRect;

/// The StepStream arrow outline, pointing up, in a unit box (y down).
pub const ARROW_POLYGON: [[f32; 2]; 7] = [
    [0.0, -1.0],
    [1.0, 0.0],
    [0.5, 0.0],
    [0.5, 0.95],
    [-0.5, 0.95],
    [-0.5, 0.0],
    [-1.0, 0.0],
];

/// Side of the square note textures, pixels (enough for a 4K screen; halved
/// for smaller ones, see [`build_shapes`]).
pub const NOTE_TEX: u32 = 256;
/// Height of one hold/roll body tile, pixels.
pub const BODY_TILE: u32 = 128;

/// Every built-in sprite in the atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// A tap note / hold head, coloured by quantization. Points up.
    Arrow(Quant),
    /// Receptor outline (target), points up.
    Receptor,
    /// Receptor fill used for the press glow (draw additive).
    ReceptorGlow,
    /// Hold body tile (white, tint it), repeats vertically.
    HoldBody,
    /// Hold tail cap (rounded end), sits below the body.
    HoldCap,
    /// Roll body tile (striped, tint it), repeats vertically.
    RollBody,
    /// Roll tail cap.
    RollCap,
    /// Mine.
    Mine,
    /// Soft radial glow for judgment flashes (draw additive).
    Flash,
    /// Solid white, for rectangles.
    White,
    /// Anti-aliased filled circle.
    Circle,
    /// Soft glow falloff: a quarter, full at the top-left texel, fading to
    /// nothing right and down (product of two smooth 1D ramps). Corners
    /// and, sampled along an edge, the sides of [`Frame::soft_rect`].
    ///
    /// [`Frame::soft_rect`]: crate::Frame::soft_rect
    Glow,
}

/// A note skin: which look the skinnable [`Shape`]s (arrows, receptors,
/// hold/roll bodies and caps, mines) are drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NoteSkin {
    /// StepStream's own flat arrows with a thick dark outline (was "cel").
    #[default]
    Flat,
    /// The original gradient arrows.
    Classic,
    /// A StepMania-style textured skin installed with
    /// [`crate::Renderer::install_skin`] (the bundled Cyber, or one from a
    /// `NoteSkins` folder; see [`crate::skin`]). Drawn with the flat shapes
    /// until its textures are installed.
    Textured(SkinId),
}

/// An installed textured skin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SkinId(pub u16);

impl NoteSkin {
    /// The procedural skins.
    pub const PROCEDURAL: [NoteSkin; 2] = [NoteSkin::Flat, NoteSkin::Classic];
}

impl Shape {
    /// Drawn differently per [`NoteSkin`].
    pub fn skinned(self) -> bool {
        !matches!(
            self,
            Shape::Flash | Shape::White | Shape::Circle | Shape::Glow
        )
    }

    /// Every shape, in atlas order.
    pub fn all() -> impl Iterator<Item = Shape> {
        Quant::ALL.into_iter().map(Shape::Arrow).chain([
            Shape::Receptor,
            Shape::ReceptorGlow,
            Shape::HoldBody,
            Shape::HoldCap,
            Shape::RollBody,
            Shape::RollCap,
            Shape::Mine,
            Shape::Flash,
            Shape::White,
            Shape::Circle,
            Shape::Glow,
        ])
    }

    fn slot(self) -> usize {
        match self {
            Shape::Arrow(q) => q.index(),
            Shape::Receptor => 9,
            Shape::ReceptorGlow => 10,
            Shape::HoldBody => 11,
            Shape::HoldCap => 12,
            Shape::RollBody => 13,
            Shape::RollCap => 14,
            Shape::Mine => 15,
            Shape::Flash => 16,
            Shape::White => 17,
            Shape::Circle => 18,
            Shape::Glow => 19,
        }
    }
}

/// Base shapes; the flat versions of the skinned ones follow.
const BASE_COUNT: usize = 20;
/// Skinned shapes (slots 0..16).
const SKINNED_COUNT: usize = 16;
const SHAPE_COUNT: usize = BASE_COUNT + SKINNED_COUNT;

fn skin_slot(skin: NoteSkin, s: Shape) -> usize {
    match skin {
        NoteSkin::Flat | NoteSkin::Textured(_) if s.skinned() => BASE_COUNT + s.slot(),
        _ => s.slot(),
    }
}

/// UV rectangles of every [`Shape`] in the atlas.
#[derive(Clone, Debug)]
pub struct ShapeTable {
    uv: [UvRect; SHAPE_COUNT],
    px: [AtlasRect; SHAPE_COUNT],
}

impl ShapeTable {
    /// All-zero table (replaced once the atlas is built).
    pub(crate) fn placeholder() -> Self {
        Self {
            uv: [UvRect::FULL; SHAPE_COUNT],
            px: [AtlasRect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            }; SHAPE_COUNT],
        }
    }

    /// UVs of a shape in the classic skin.
    #[inline]
    pub fn uv(&self, s: Shape) -> UvRect {
        self.uv[s.slot()]
    }

    /// UVs of a shape in `skin`.
    #[inline]
    pub fn skin_uv(&self, skin: NoteSkin, s: Shape) -> UvRect {
        self.uv[skin_slot(skin, s)]
    }

    /// Pixel rectangle of a shape (classic skin) in the atlas.
    pub fn rect(&self, s: Shape) -> AtlasRect {
        self.px[s.slot()]
    }

    /// Pixel rectangle of a shape in `skin`.
    pub fn skin_rect(&self, skin: NoteSkin, s: Shape) -> AtlasRect {
        self.px[skin_slot(skin, s)]
    }
}

/// CPU-side RGBA8 image (premultiplied unless stated otherwise).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, row-major.
    pub data: Vec<u8>,
}

impl Image {
    /// A transparent image.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            data: vec![0; (width * height * 4) as usize],
        }
    }

    /// Copy `src` (tightly packed RGBA8, `w` x `h`) to `(x, y)`.
    pub fn blit(&mut self, x: u32, y: u32, w: u32, h: u32, src: &[u8]) {
        for row in 0..h {
            let d = (((y + row) * self.width + x) * 4) as usize;
            let s = (row * w * 4) as usize;
            self.data[d..d + (w * 4) as usize].copy_from_slice(&src[s..s + (w * 4) as usize]);
        }
    }

    /// RGBA8 of pixel `(x, y)`.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }

    /// Encode as PNG (the data is written as-is, i.e. treated as straight RGBA).
    pub fn to_png(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width, self.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header()?;
            w.write_image_data(&self.data)?;
        }
        Ok(out)
    }

    /// Write a PNG file.
    pub fn save_png(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        let bytes = self.to_png().map_err(std::io::Error::other)?;
        std::fs::write(path, bytes)
    }

    /// Decode a PNG into premultiplied RGBA8.
    pub fn from_png(bytes: &[u8]) -> Result<Self, png::DecodingError> {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = dec.read_info()?;
        let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
        let info = reader.next_frame(&mut buf)?;
        let (w, h) = (info.width, info.height);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        let src = &buf[..info.buffer_size()];
        match info.color_type {
            png::ColorType::Rgba => data.extend_from_slice(src),
            png::ColorType::Rgb => src
                .chunks_exact(3)
                .for_each(|p| data.extend_from_slice(&[p[0], p[1], p[2], 255])),
            png::ColorType::GrayscaleAlpha => src
                .chunks_exact(2)
                .for_each(|p| data.extend_from_slice(&[p[0], p[0], p[0], p[1]])),
            _ => src
                .iter()
                .for_each(|&g| data.extend_from_slice(&[g, g, g, 255])),
        }
        let mut img = Self {
            width: w,
            height: h,
            data,
        };
        img.premultiply();
        Ok(img)
    }

    /// Convert straight alpha to premultiplied in place.
    pub fn premultiply(&mut self) {
        for p in self.data.chunks_exact_mut(4) {
            let a = p[3] as u16;
            for c in &mut p[..3] {
                *c = ((*c as u16 * a + 127) / 255) as u8;
            }
        }
    }

    /// Convert premultiplied alpha to straight in place.
    pub fn unpremultiply(&mut self) {
        for p in self.data.chunks_exact_mut(4) {
            let a = p[3] as u16;
            if a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u16 * 255 + a / 2) / a).min(255) as u8;
                }
            }
        }
    }
}

/// Polygon with rounded corners (`radius` in the polygon's units).
pub fn rounded_polygon(
    points: &[[f32; 2]],
    radius: f32,
    scale: f32,
    offset: [f32; 2],
) -> Option<Path> {
    let n = points.len();
    let p = |i: usize| {
        let q = points[i % n];
        [q[0] * scale + offset[0], q[1] * scale + offset[1]]
    };
    let r = radius * scale;
    let toward = |a: [f32; 2], b: [f32; 2], d: f32| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1e-6);
        let d = d.min(len * 0.5);
        [a[0] + dx / len * d, a[1] + dy / len * d]
    };
    let mut pb = PathBuilder::new();
    for i in 0..n {
        let prev = p(i + n - 1);
        let cur = p(i);
        let next = p(i + 1);
        let a = toward(cur, prev, r);
        let b = toward(cur, next, r);
        if i == 0 {
            pb.move_to(a[0], a[1]);
        } else {
            pb.line_to(a[0], a[1]);
        }
        pb.quad_to(cur[0], cur[1], b[0], b[1]);
    }
    pb.close();
    pb.finish()
}

pub(crate) fn sk(c: Color) -> SkColor {
    SkColor::from_rgba(
        c.r.clamp(0.0, 1.0),
        c.g.clamp(0.0, 1.0),
        c.b.clamp(0.0, 1.0),
        c.a.clamp(0.0, 1.0),
    )
    .unwrap_or(SkColor::WHITE)
}

pub(crate) fn solid(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(sk(c));
    p.anti_alias = true;
    p
}

pub(crate) fn stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

/// Map arrow-space (centre 0,0, ±1) into a `NOTE_TEX` pixmap with a margin.
const ARROW_SCALE: f32 = NOTE_TEX as f32 * 0.43;
const ARROW_OFFSET: [f32; 2] = [NOTE_TEX as f32 * 0.5, NOTE_TEX as f32 * 0.5];

fn arrow_path(inset: f32) -> Option<Path> {
    // Shrink towards the centre for inner strokes.
    let pts: Vec<[f32; 2]> = ARROW_POLYGON
        .iter()
        .map(|p| [p[0] * (1.0 - inset), p[1] * (1.0 - inset)])
        .collect();
    rounded_polygon(&pts, 0.12, ARROW_SCALE, ARROW_OFFSET)
}

fn arrow(q: Quant) -> Pixmap {
    let mut pm = Pixmap::new(NOTE_TEX, NOTE_TEX).expect("pixmap");
    let Some(path) = arrow_path(0.0) else {
        return pm;
    };
    let base = q.color();
    let light = base.lerp(Color::WHITE, 0.55);
    let dark = base.scale_rgb(0.55);
    let s = NOTE_TEX as f32;
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(0.0, s * 0.08),
        Point::from_xy(0.0, s * 0.92),
        vec![
            GradientStop::new(0.0, sk(light)),
            GradientStop::new(0.45, sk(base)),
            GradientStop::new(1.0, sk(dark)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        paint.shader = shader;
    }
    pm.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    // Inner highlight, then a dark outline.
    if let Some(inner) = arrow_path(0.22) {
        pm.stroke_path(
            &inner,
            &solid(Color::WHITE.with_alpha(0.35)),
            &stroke(s * 0.02),
            Transform::identity(),
            None,
        );
    }
    pm.stroke_path(
        &path,
        &solid(Color::hex(0x101018)),
        &stroke(s * 0.045),
        Transform::identity(),
        None,
    );
    pm
}

fn receptor() -> Pixmap {
    let mut pm = Pixmap::new(NOTE_TEX, NOTE_TEX).expect("pixmap");
    let Some(path) = arrow_path(0.0) else {
        return pm;
    };
    let s = NOTE_TEX as f32;
    pm.fill_path(
        &path,
        &solid(Color::rgba(0.05, 0.05, 0.08, 0.45)),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    pm.stroke_path(
        &path,
        &solid(Color::hex(0x101018)),
        &stroke(s * 0.09),
        Transform::identity(),
        None,
    );
    pm.stroke_path(
        &path,
        &solid(Color::hex(0xD8D8E0)),
        &stroke(s * 0.045),
        Transform::identity(),
        None,
    );
    pm
}

fn receptor_glow() -> Pixmap {
    let mut pm = Pixmap::new(NOTE_TEX, NOTE_TEX).expect("pixmap");
    if let Some(path) = arrow_path(0.0) {
        let s = NOTE_TEX as f32;
        pm.stroke_path(
            &path,
            &solid(Color::WHITE.with_alpha(0.35)),
            &stroke(s * 0.12),
            Transform::identity(),
            None,
        );
        pm.fill_path(
            &path,
            &solid(Color::WHITE.with_alpha(0.75)),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    pm
}

/// Body width as a fraction of the note texture.
pub const BODY_WIDTH: f32 = 0.70;

fn body_profile_paint(w: f32) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(0.0, 0.0),
        Point::from_xy(w, 0.0),
        vec![
            GradientStop::new(0.0, sk(Color::rgb(0.45, 0.45, 0.45))),
            GradientStop::new(0.12, sk(Color::rgb(0.75, 0.75, 0.75))),
            GradientStop::new(0.4, sk(Color::WHITE)),
            GradientStop::new(0.88, sk(Color::rgb(0.75, 0.75, 0.75))),
            GradientStop::new(1.0, sk(Color::rgb(0.45, 0.45, 0.45))),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        paint.shader = shader;
    }
    paint
}

pub(crate) fn body_width_px() -> u32 {
    (NOTE_TEX as f32 * BODY_WIDTH) as u32
}

fn hold_body() -> Pixmap {
    let w = body_width_px();
    let mut pm = Pixmap::new(w, BODY_TILE).expect("pixmap");
    let rect = tiny_skia::Rect::from_xywh(0.0, 0.0, w as f32, BODY_TILE as f32).expect("rect");
    pm.fill_rect(
        rect,
        &body_profile_paint(w as f32),
        Transform::identity(),
        None,
    );
    pm
}

fn roll_body() -> Pixmap {
    let mut pm = hold_body();
    let w = body_width_px() as f32;
    let t = BODY_TILE as f32;
    // Two diagonal dark stripes per tile; continuous across tile boundaries.
    let mut pb = PathBuilder::new();
    for k in [-1.0f32, 0.0, 1.0] {
        let y = k * t * 0.5 + t * 0.25;
        pb.move_to(0.0, y);
        pb.line_to(w, y + t * 0.25);
        pb.line_to(w, y + t * 0.25 + t * 0.15);
        pb.line_to(0.0, y + t * 0.15);
        pb.close();
    }
    if let Some(p) = pb.finish() {
        pm.fill_path(
            &p,
            &solid(Color::rgba(0.0, 0.0, 0.0, 0.45)),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    pm
}

fn cap(striped: bool) -> Pixmap {
    let w = body_width_px();
    let h = (w / 2).max(1);
    let mut pm = Pixmap::new(w, h).expect("pixmap");
    let wf = w as f32;
    let mut pb = PathBuilder::new();
    pb.move_to(0.0, 0.0);
    pb.line_to(wf, 0.0);
    pb.line_to(wf, h as f32 * 0.2);
    pb.cubic_to(wf, h as f32 * 1.1, 0.0, h as f32 * 1.1, 0.0, h as f32 * 0.2);
    pb.close();
    if let Some(p) = pb.finish() {
        pm.fill_path(
            &p,
            &body_profile_paint(wf),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        if striped {
            pm.stroke_path(
                &p,
                &solid(Color::rgba(0.0, 0.0, 0.0, 0.35)),
                &stroke(3.0),
                Transform::identity(),
                None,
            );
        }
    }
    pm
}

fn mine() -> Pixmap {
    let s = NOTE_TEX as f32;
    let c = s * 0.5;
    let mut pm = Pixmap::new(NOTE_TEX, NOTE_TEX).expect("pixmap");
    // Spikes.
    let mut pb = PathBuilder::new();
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let (sa, ca) = a.sin_cos();
        let (sb, cb) = (a + 0.22).sin_cos();
        let (sc, cc) = (a - 0.22).sin_cos();
        pb.move_to(c + ca * s * 0.44, c + sa * s * 0.44);
        pb.line_to(c + cb * s * 0.28, c + sb * s * 0.28);
        pb.line_to(c + cc * s * 0.28, c + sc * s * 0.28);
        pb.close();
    }
    if let Some(p) = pb.finish() {
        pm.fill_path(
            &p,
            &solid(Color::hex(0x2A2A2E)),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pm.stroke_path(
            &p,
            &solid(Color::hex(0x101014)),
            &stroke(2.0),
            Transform::identity(),
            None,
        );
    }
    if let Some(body) = PathBuilder::from_circle(c, c, s * 0.3) {
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(shader) = RadialGradient::new(
            Point::from_xy(c - s * 0.08, c - s * 0.08),
            0.0,
            Point::from_xy(c, c),
            s * 0.32,
            vec![
                GradientStop::new(0.0, sk(Color::hex(0xFF8080))),
                GradientStop::new(0.5, sk(Color::hex(0xD01818))),
                GradientStop::new(1.0, sk(Color::hex(0x500808))),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            paint.shader = shader;
        }
        pm.fill_path(
            &body,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pm.stroke_path(
            &body,
            &solid(Color::hex(0x101014)),
            &stroke(s * 0.035),
            Transform::identity(),
            None,
        );
    }
    if let Some(ring) = PathBuilder::from_circle(c, c, s * 0.12) {
        pm.stroke_path(
            &ring,
            &solid(Color::WHITE.with_alpha(0.85)),
            &stroke(s * 0.03),
            Transform::identity(),
            None,
        );
    }
    pm
}

fn flash() -> Pixmap {
    let s = NOTE_TEX as f32;
    let c = s * 0.5;
    let mut pm = Pixmap::new(NOTE_TEX, NOTE_TEX).expect("pixmap");
    let mut paint = Paint::default();
    if let Some(shader) = RadialGradient::new(
        Point::from_xy(c, c),
        0.0,
        Point::from_xy(c, c),
        c,
        vec![
            GradientStop::new(0.0, sk(Color::WHITE)),
            GradientStop::new(0.35, sk(Color::WHITE.with_alpha(0.8))),
            GradientStop::new(1.0, sk(Color::WHITE.with_alpha(0.0))),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        paint.shader = shader;
    }
    if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, s, s) {
        pm.fill_rect(rect, &paint, Transform::identity(), None);
    }
    pm
}

fn white() -> Pixmap {
    let mut pm = Pixmap::new(4, 4).expect("pixmap");
    pm.fill(SkColor::WHITE);
    pm
}

fn circle() -> Pixmap {
    let mut pm = Pixmap::new(64, 64).expect("pixmap");
    if let Some(p) = PathBuilder::from_circle(32.0, 32.0, 31.0) {
        pm.fill_path(
            &p,
            &solid(Color::WHITE),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    pm
}

/// Side of the [`Shape::Glow`] texture.
pub const GLOW_TEX: u32 = 64;

/// The glow falloff at `t` (0 = inner edge, 1 = outer edge): a Gaussian
/// pulled down so it reaches exactly 0 at the outer edge.
pub fn glow_ramp(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let k = 4.0f32;
    let tail = (-k).exp();
    (((-k * t * t).exp()) - tail) / (1.0 - tail)
}

fn glow() -> Pixmap {
    let n = GLOW_TEX;
    let mut pm = Pixmap::new(n, n).expect("pixmap");
    let data = pm.data_mut();
    for y in 0..n {
        let fy = glow_ramp((y as f32 + 0.5) / n as f32);
        for x in 0..n {
            let fx = glow_ramp((x as f32 + 0.5) / n as f32);
            let a = (fx * fy * 255.0).round() as u8;
            let i = ((y * n + x) * 4) as usize;
            data[i..i + 4].copy_from_slice(&[a, a, a, a]);
        }
    }
    pm
}

/// Rasterize one shape in `skin`.
pub fn rasterize_skin(skin: NoteSkin, shape: Shape) -> Pixmap {
    if skin == NoteSkin::Classic || !shape.skinned() {
        return rasterize(shape);
    }
    use crate::flat;
    match shape {
        Shape::Arrow(q) => flat::arrow(q),
        Shape::Receptor => flat::receptor(),
        Shape::ReceptorGlow => flat::receptor_glow(),
        Shape::HoldBody => flat::hold_body(),
        Shape::HoldCap => flat::cap(false),
        Shape::RollBody => flat::roll_body(),
        Shape::RollCap => flat::cap(true),
        Shape::Mine => flat::mine(),
        other => rasterize(other),
    }
}

/// Rasterize one shape (classic skin).
pub fn rasterize(shape: Shape) -> Pixmap {
    match shape {
        Shape::Arrow(q) => arrow(q),
        Shape::Receptor => receptor(),
        Shape::ReceptorGlow => receptor_glow(),
        Shape::HoldBody => hold_body(),
        Shape::HoldCap => cap(false),
        Shape::RollBody => roll_body(),
        Shape::RollCap => cap(true),
        Shape::Mine => mine(),
        Shape::Flash => flash(),
        Shape::White => white(),
        Shape::Circle => circle(),
        Shape::Glow => glow(),
    }
}

/// `pm` at half size (every 2x2 pixels averaged).
fn halve(pm: &Pixmap) -> Pixmap {
    let (w, h) = ((pm.width() / 2).max(1), (pm.height() / 2).max(1));
    let mut out = Pixmap::new(w, h).expect("pixmap");
    let (sw, src) = (pm.width() as usize, pm.data());
    for (i, px) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % w as usize * 2, i / w as usize * 2);
        for (c, v) in px.iter_mut().enumerate() {
            let at = |x: usize, y: usize| u32::from(src[(y * sw + x) * 4 + c]);
            let sum = at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1);
            *v = ((sum + 2) / 4) as u8;
        }
    }
    out
}

/// Rasterize every shape into `atlas`, packing with `packer`. The note
/// shapes go in at full size only with `fine` (screens above 1080p, whose
/// atlas has room), else at half size.
pub fn build_shapes(atlas: &mut Image, packer: &mut ShelfPacker, fine: bool) -> ShapeTable {
    let mut uv = [UvRect::FULL; SHAPE_COUNT];
    let mut px = [AtlasRect {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    }; SHAPE_COUNT];
    let size = [atlas.width, atlas.height];
    let all = Shape::all().map(|s| (NoteSkin::Classic, s)).chain(
        Shape::all()
            .filter(|s| s.skinned())
            .map(|s| (NoteSkin::Flat, s)),
    );
    for (skin, shape) in all {
        let mut pm = rasterize_skin(skin, shape);
        if shape.skinned() && !fine {
            pm = halve(&pm);
        }
        let r = packer
            .pack(pm.width(), pm.height())
            .expect("atlas too small for the built-in shapes");
        atlas.blit(r.x, r.y, r.w, r.h, pm.data());
        // Body tiles are sampled half a texel inside vertically so they tile seamlessly
        // and the white square is sampled at its centre (no edge bleed).
        let mut rect_uv = UvRect::from_pixels(r.x, r.y, r.w, r.h, size);
        if matches!(shape, Shape::White) {
            rect_uv = UvRect::from_pixels(r.x + 1, r.y + 1, 2, 2, size);
        }
        if matches!(shape, Shape::HoldBody | Shape::RollBody) {
            let hv = 0.5 / size[1] as f32;
            rect_uv.v0 += hv;
            rect_uv.v1 -= hv;
        }
        uv[skin_slot(skin, shape)] = rect_uv;
        px[skin_slot(skin, shape)] = r;
    }
    ShapeTable { uv, px }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_arrow_fills_the_centre_not_the_corners() {
        let pm = arrow(Quant::Q4);
        let at = |x: u32, y: u32| pm.pixel(x, y).unwrap();
        let c = at(NOTE_TEX / 2, NOTE_TEX / 2 + 10);
        assert_eq!(c.alpha(), 255);
        assert!(
            c.red() > c.green() && c.red() > c.blue(),
            "4th notes are red"
        );
        assert_eq!(at(2, 2).alpha(), 0);
        assert_eq!(at(NOTE_TEX - 3, NOTE_TEX - 3).alpha(), 0);
        // The tip is at the top: a pixel on the axis near the top is covered,
        // the same height off-axis is not.
        let tip_y = (ARROW_OFFSET[1] - ARROW_SCALE * 0.85) as u32;
        assert!(at(NOTE_TEX / 2, tip_y).alpha() > 128);
        assert_eq!(at(NOTE_TEX / 2 + 30, tip_y).alpha(), 0);
    }

    #[test]
    fn every_quant_gets_its_hue() {
        for q in Quant::ALL {
            let pm = arrow(q);
            let p = pm.pixel(NOTE_TEX / 2, NOTE_TEX / 2 + 4).unwrap();
            let want = q.color().to_rgba8();
            // Mid-body is the base colour (within the gradient's range).
            let d = (p.red() as i32 - want[0] as i32).abs()
                + (p.green() as i32 - want[1] as i32).abs()
                + (p.blue() as i32 - want[2] as i32).abs();
            assert!(d < 150, "{q:?}: {p:?} vs {want:?}");
        }
    }

    #[test]
    fn shapes_pack_into_a_small_atlas() {
        let mut img = Image::new(1024, 1024);
        let mut packer = ShelfPacker::new(1024, 1024, 2);
        let table = build_shapes(&mut img, &mut packer, false);
        let r = table.rect(Shape::Mine);
        assert_eq!((r.w, r.h), (NOTE_TEX / 2, NOTE_TEX / 2));
        let uv = table.uv(Shape::White);
        let px = img.pixel((uv.u0 * 1024.0) as u32, (uv.v0 * 1024.0) as u32);
        assert_eq!(px, [255, 255, 255, 255]);
        assert!(packer.fill_ratio() < 0.9);
        // Each skin has its own arrows; unskinned shapes are shared.
        assert_ne!(
            table.skin_uv(NoteSkin::Flat, Shape::Arrow(Quant::Q4)),
            table.uv(Shape::Arrow(Quant::Q4))
        );
        assert_eq!(
            table.skin_uv(NoteSkin::Classic, Shape::Mine),
            table.uv(Shape::Mine)
        );
        assert_eq!(
            table.skin_uv(NoteSkin::Flat, Shape::White),
            table.uv(Shape::White)
        );
        assert_eq!(table.skin_rect(NoteSkin::Flat, Shape::Mine).w, NOTE_TEX / 2);
        // Full size for a big screen, in the atlas it gets.
        let mut img = Image::new(4096, 4096);
        let mut packer = ShelfPacker::new(4096, 4096, 2);
        let table = build_shapes(&mut img, &mut packer, true);
        assert_eq!(table.rect(Shape::Mine).w, NOTE_TEX);
        assert!(packer.fill_ratio() < 0.3, "{}", packer.fill_ratio());
    }

    #[test]
    fn png_round_trip() {
        let mut img = Image::new(3, 2);
        img.data.copy_from_slice(&[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 10, 20, 30, 255, 0, 0, 0, 0, 255, 255,
            255, 255,
        ]);
        let png = img.to_png().unwrap();
        let back = Image::from_png(&png).unwrap();
        assert_eq!(back, img);
    }
}
