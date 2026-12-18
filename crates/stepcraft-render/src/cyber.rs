//! The "Cyber" note skin by LightningXCE (from ITGmania while it was MIT
//! licensed; see `assets/noteskins/cyber/CREDITS.md`), drawn from its own
//! files with the sprite renderer.
//!
//! How the StepMania note skin maps onto sprites (read from its
//! `NoteSkin.lua`, `metrics.ini`, the `*.lua` actors and the MilkShape
//! models):
//!
//! * Every part is drawn for the Down arrow and rotated for the other
//!   columns (`RedirTable` / `Rotate`): Left 90°, Up 180°, Right -90°.
//! * **Tap note** (also hold and roll heads, `Redir`): a flat MilkShape model
//!   (`_down tap note model.txt`) with two meshes. "shell" samples
//!   `textures/Tap Note parts (mipmaps).png` (1024x128, one 128 px panel per
//!   quantization); "scroller" (the arrow's inner fill) samples a one-texel
//!   column at the right edge of the same panel through `Tap Note ani
//!   texture.ini`, which scrolls V by -1 per animation. `TapNoteAnimationLength
//!   = 2` beats, beat based, not vivid: every note scrolls in step, one full
//!   texture height per 2 beats. `TapNoteNoteColorTextureCoordSpacingX = 0.125`:
//!   quantization *n* (4th, 8th, 12th, 16th, 24th, 32nd, 48th, 64th, 192nd)
//!   shifts U by *n*/8, so 192nds wrap around to the 4th panel, as the GPU's
//!   repeat addressing does in StepMania.
//!   The model is rasterized here on the CPU (painter's order by triangle
//!   depth, 2x2 supersampling) into one tile per quantization and per scroll
//!   phase ([`TAP_PHASES`]), 64 model units = one note, so it draws as a
//!   plain sprite.
//! * **Mine**: `_mine model.txt`, a ring (top half of `_mine tex.png`) and a
//!   centre disc sampling the red-to-black strip; `_mine ani tex.ini` scrolls
//!   U by +1 per `TapMineAnimationLength = 1` beat and the bone turns the model
//!   a full circle over its 120 key frames. Here the U scroll is applied to the
//!   centre strip only (scrolling the ring's own picture sideways tears it) and
//!   the turn is one revolution per 4 beats, clockwise; baked in
//!   [`MINE_PHASES`] tiles, rotated as a sprite.
//! * **Receptor**: `_Down Receptor Go 4x1 (doubleres).png`, 4 frames, one per
//!   beat, with a beat-clocked brightness ramp (`diffuseramp`, 0.1 to 1); while
//!   a panel is held an additive copy shows at 20 % (`PressCommand`).
//! * **Explosions**: `Tap Explosion Dim W1`..`W5` (and `Bright W1` once the
//!   combo is bright) pop from zoom 1.1 to 1.0 and fade over 0.15 s
//!   (`GhostArrowDim` / `GhostArrowBright` `W*Command`); `down hold
//!   explosion.png` shows while a hold or roll is held. 106 px at the 64 px
//!   note scale.
//! * **Holds / rolls**: `Hold Body Active / Inactive` (64x128) and `Roll Body
//!   Inactive` (64x256) tile down from the head; `Roll Body active` animates 4
//!   frames (`_Down Roll Body active 4x1.png`, delays 0.44, 0.03, 0.03, 0.44,
//!   0.03, 0.03 over `RollBodyAnimationLength = 2` beats); the bottom caps
//!   (64x32) close the tail. Top caps and tails are blank (`ret.Blank`).
//!   `HoldLetGoGrayPercent = 0.25`: a dropped hold is drawn dark grey.
//! * Lifts (`Tap Lift`) and the mine hit explosion (from the "common"
//!   fallback skin, not bundled) are not used.

use std::path::{Path, PathBuf};

use crate::atlas::ShelfPacker;
use crate::color::{Color, Quant};
use crate::math::UvRect;
use crate::shapes::Image;
use crate::sprite::TextureId;

/// Side of a baked tap / mine tile, pixels (64 model units = one note).
pub const TILE: u32 = 128;
/// Scroll phases baked per quantization for the tap note's inner fill.
pub const TAP_PHASES: usize = 32;
/// Pulse phases baked for the mine's centre.
pub const MINE_PHASES: usize = 16;
/// Texture panels in `Tap Note parts` (one per quantization).
const PANELS: usize = 8;
/// Explosion sprites are this many note sizes wide (106 px at 64).
pub const EXPLOSION_SCALE: f32 = 106.0 / 64.0;
/// How long a tap explosion lasts, seconds.
pub const EXPLOSION_SECONDS: f32 = 0.15;

/// UVs of every Cyber part, plus the two textures they live in.
#[derive(Clone, Debug, PartialEq)]
pub struct CyberTable {
    /// Baked taps: `TILE` squares, [`TAP_PHASES`] per quantization panel.
    pub taps_texture: TextureId,
    /// Everything else.
    pub parts_texture: TextureId,
    /// `tap[panel][phase]`.
    pub tap: Vec<[UvRect; TAP_PHASES]>,
    /// Mine pulse phases.
    pub mine: [UvRect; MINE_PHASES],
    /// Receptor frames.
    pub receptor: [UvRect; 4],
    /// `Tap Explosion Dim W1`..`W5`.
    pub explosion_dim: [UvRect; 5],
    /// `Tap Explosion Bright W1`.
    pub explosion_bright: UvRect,
    /// `down hold explosion`.
    pub hold_explosion: UvRect,
    /// Hold body `[inactive, active]` (64x128 tiles, inset half a texel).
    pub hold_body: [UvRect; 2],
    /// Hold bottom cap `[inactive, active]`.
    pub hold_cap: [UvRect; 2],
    /// Roll body inactive (64x256).
    pub roll_body: UvRect,
    /// Roll body active frames.
    pub roll_body_active: [UvRect; 4],
    /// Roll bottom cap inactive.
    pub roll_cap: UvRect,
    /// Roll bottom cap active frames.
    pub roll_cap_active: [UvRect; 4],
    /// Hold / roll body tile heights in note sizes: `[hold, roll]`.
    pub body_tile: [f32; 2],
}

impl CyberTable {
    /// Tap tile for a quantization at `beat` (the fill scrolls with the beat).
    pub fn tap_uv(&self, q: Quant, beat: f32) -> UvRect {
        let panel = q.index() % PANELS;
        let phase = (beat * 0.5).rem_euclid(1.0);
        let i = ((phase * TAP_PHASES as f32) as usize).min(TAP_PHASES - 1);
        self.tap[panel][i]
    }

    /// Mine tile at `beat`, and its clockwise rotation in radians.
    pub fn mine_uv(&self, beat: f32) -> (UvRect, f32) {
        let phase = beat.rem_euclid(1.0);
        let i = ((phase * MINE_PHASES as f32) as usize).min(MINE_PHASES - 1);
        let turn = (beat / 4.0).rem_euclid(1.0) * std::f32::consts::TAU;
        (self.mine[i], turn)
    }

    /// Receptor frame and brightness (0..1) at `beat`.
    pub fn receptor_at(&self, beat: f32) -> (UvRect, f32) {
        let frame = (beat.floor() as i64).rem_euclid(4) as usize;
        // The beat-clocked diffuseramp: bright on the beat, settling to mid
        // grey by the next quarter beat.
        let t = beat.rem_euclid(1.0);
        let k = (1.0 - t / 0.25).max(0.0);
        (self.receptor[frame], 0.55 + 0.45 * k)
    }

    /// Active roll body / cap frame index at `beat`.
    pub fn roll_frame(beat: f32) -> usize {
        // Frames 0,1,2,3,2,1 with delays .44 .03 .03 .44 .03 .03 over 2 beats.
        const SEQ: [(f32, usize); 6] = [
            (0.44, 0),
            (0.47, 1),
            (0.50, 2),
            (0.94, 3),
            (0.97, 2),
            (1.00, 1),
        ];
        let p = (beat * 0.5).rem_euclid(1.0);
        SEQ.iter().find(|(end, _)| p < *end).map_or(1, |&(_, f)| f)
    }
}

/// The CPU side of the skin: two images to upload and the UVs into them
/// (texture ids still unset).
#[derive(Clone, Debug)]
pub struct CyberImages {
    /// Baked tap tiles.
    pub taps: Image,
    /// Receptors, mines, explosions, hold and roll parts.
    pub parts: Image,
    /// UVs ([`CyberTable::taps_texture`] / `parts_texture` are placeholders).
    pub table: CyberTable,
}

// ---- MilkShape 3D ASCII ---------------------------------------------------------------------

/// One mesh of a MilkShape ASCII model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    /// Name in quotes in the file.
    pub name: String,
    /// Index into [`Model::materials`].
    pub material: usize,
    /// `x, y, z, u, v` per vertex (MilkShape: y up).
    pub vertices: Vec<[f32; 5]>,
    /// Vertex indices.
    pub triangles: Vec<[usize; 3]>,
}

/// A parsed MilkShape 3D ASCII model (meshes and material texture names;
/// normals, lighting and bones are not needed for these flat models).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    /// Meshes in file order.
    pub meshes: Vec<Mesh>,
    /// Each material's diffuse texture file name (relative to the model).
    pub materials: Vec<String>,
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches('"').to_string()
}

/// Parse MilkShape 3D ASCII text.
pub fn parse_ms3d_ascii(text: &str) -> Result<Model, String> {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"));
    let mut next = |what: &str| {
        lines
            .next()
            .ok_or_else(|| format!("model ends before {what}"))
    };
    let count = |l: &str, what: &str| -> Result<usize, String> {
        l.split_whitespace()
            .last()
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| format!("bad {what} count: {l:?}"))
    };
    let num = |s: Option<&str>, l: &str| -> Result<f32, String> {
        s.and_then(|x| x.parse().ok())
            .ok_or_else(|| format!("bad number in {l:?}"))
    };
    let mut model = Model::default();
    let mut line = next("Meshes")?;
    while !line.starts_with("Meshes:") {
        line = next("Meshes")?;
    }
    for _ in 0..count(line, "mesh")? {
        let head = next("mesh header")?;
        let close = head
            .rfind('"')
            .ok_or_else(|| format!("bad mesh header {head:?}"))?;
        let name = unquote(&head[..=close]);
        let material = head[close + 1..]
            .split_whitespace()
            .last()
            .and_then(|m| m.parse::<i64>().ok())
            .ok_or_else(|| format!("bad mesh header {head:?}"))?;
        let mut mesh = Mesh {
            name,
            material: material.max(0) as usize,
            ..Mesh::default()
        };
        let nv = count(next("vertex count")?, "vertex")?;
        for _ in 0..nv {
            let l = next("vertex")?;
            let mut it = l.split_whitespace().skip(1);
            let mut v = [0.0; 5];
            for c in &mut v {
                *c = num(it.next(), l)?;
            }
            mesh.vertices.push(v);
        }
        let nn = count(next("normal count")?, "normal")?;
        for _ in 0..nn {
            next("normal")?;
        }
        let nt = count(next("triangle count")?, "triangle")?;
        for _ in 0..nt {
            let l = next("triangle")?;
            let mut it = l.split_whitespace().skip(1);
            let mut t = [0usize; 3];
            for c in &mut t {
                *c = it
                    .next()
                    .and_then(|x| x.parse().ok())
                    .filter(|&i: &usize| i < nv)
                    .ok_or_else(|| format!("bad triangle {l:?}"))?;
            }
            mesh.triangles.push(t);
        }
        model.meshes.push(mesh);
    }
    let mut line = next("Materials")?;
    while !line.starts_with("Materials:") {
        line = next("Materials")?;
    }
    for _ in 0..count(line, "material")? {
        next("material name")?;
        for _ in 0..6 {
            next("material colour")?;
        }
        model.materials.push(unquote(next("diffuse texture")?));
        next("alpha texture")?;
    }
    Ok(model)
}

/// A StepMania `[AnimatedTexture]` ini: the first frame's file and the
/// texture velocity per animation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnimatedTexture {
    /// `Frame0000`, relative to the ini.
    pub frame: String,
    /// `TexVelocityX`, `TexVelocityY`.
    pub velocity: [f32; 2],
}

/// Parse an `[AnimatedTexture]` ini.
pub fn parse_animated_texture(text: &str) -> AnimatedTexture {
    let mut a = AnimatedTexture::default();
    for l in text.lines() {
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "Frame0000" => a.frame = v.to_string(),
            "TexVelocityX" => a.velocity[0] = v.parse().unwrap_or(0.0),
            "TexVelocityY" => a.velocity[1] = v.parse().unwrap_or(0.0),
            _ => {}
        }
    }
    a
}

// ---- software rasterizer ------------------------------------------------------------------

/// A texture to sample (premultiplied) and how its UVs scroll.
struct Material {
    image: Image,
    velocity: [f32; 2],
}

fn sample(img: &Image, u: f32, v: f32) -> [f32; 4] {
    // Bilinear, repeat addressing, premultiplied.
    let (w, h) = (img.width as i64, img.height as i64);
    let x = u * w as f32 - 0.5;
    let y = v * h as f32 - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let px = |xi: i64, yi: i64| {
        let p = img.pixel(xi.rem_euclid(w) as u32, yi.rem_euclid(h) as u32);
        [
            f32::from(p[0]) / 255.0,
            f32::from(p[1]) / 255.0,
            f32::from(p[2]) / 255.0,
            f32::from(p[3]) / 255.0,
        ]
    };
    let (x0, y0) = (x0 as i64, y0 as i64);
    let a = px(x0, y0);
    let b = px(x0 + 1, y0);
    let c = px(x0, y0 + 1);
    let d = px(x0 + 1, y0 + 1);
    let mut out = [0.0; 4];
    for i in 0..4 {
        let top = a[i] + (b[i] - a[i]) * fx;
        let bot = c[i] + (d[i] - c[i]) * fx;
        out[i] = top + (bot - top) * fy;
    }
    out
}

/// One triangle's contribution to one sample.
#[derive(Clone, Copy, Debug)]
struct Frag {
    depth: f32,
    material: u8,
    u: f32,
    v: f32,
}

/// A model rasterized once into per-sample fragment lists, so each
/// quantization / phase only re-samples textures.
struct Raster {
    side: u32,
    ss: u32,
    /// Start of each sample's fragments in `frags` (len = samples + 1).
    offsets: Vec<u32>,
    frags: Vec<Frag>,
}

impl Raster {
    /// `scale` canvas pixels per model unit, model origin at the tile centre,
    /// MilkShape's y up flipped to y down.
    fn new(model: &Model, side: u32, ss: u32, scale: f32) -> Raster {
        let n = side * ss;
        let mut per: Vec<Vec<Frag>> = vec![Vec::new(); (n * n) as usize];
        let k = scale * ss as f32;
        let c = n as f32 * 0.5;
        for mesh in &model.meshes {
            for t in &mesh.triangles {
                let p = t.map(|i| mesh.vertices[i]);
                let sx = p.map(|v| v[0] * k + c);
                let sy = p.map(|v| -v[1] * k + c);
                let depth = (p[0][2] + p[1][2] + p[2][2]) / 3.0;
                let d = (sy[1] - sy[2]) * (sx[0] - sx[2]) + (sx[2] - sx[1]) * (sy[0] - sy[2]);
                if d.abs() < 1e-9 {
                    continue;
                }
                let minx = sx.iter().copied().fold(f32::MAX, f32::min).floor().max(0.0) as u32;
                let maxx = sx
                    .iter()
                    .copied()
                    .fold(f32::MIN, f32::max)
                    .ceil()
                    .min(n as f32) as u32;
                let miny = sy.iter().copied().fold(f32::MAX, f32::min).floor().max(0.0) as u32;
                let maxy = sy
                    .iter()
                    .copied()
                    .fold(f32::MIN, f32::max)
                    .ceil()
                    .min(n as f32) as u32;
                for yy in miny..maxy {
                    for xx in minx..maxx {
                        let (x, y) = (xx as f32 + 0.5, yy as f32 + 0.5);
                        let w0 =
                            ((sy[1] - sy[2]) * (x - sx[2]) + (sx[2] - sx[1]) * (y - sy[2])) / d;
                        let w1 =
                            ((sy[2] - sy[0]) * (x - sx[2]) + (sx[0] - sx[2]) * (y - sy[2])) / d;
                        let w2 = 1.0 - w0 - w1;
                        const E: f32 = -1e-4;
                        if w0 < E || w1 < E || w2 < E {
                            continue;
                        }
                        per[(yy * n + xx) as usize].push(Frag {
                            depth,
                            material: mesh.material as u8,
                            u: w0 * p[0][3] + w1 * p[1][3] + w2 * p[2][3],
                            v: w0 * p[0][4] + w1 * p[1][4] + w2 * p[2][4],
                        });
                    }
                }
            }
        }
        let mut offsets = Vec::with_capacity(per.len() + 1);
        let mut frags = Vec::new();
        for mut list in per {
            offsets.push(frags.len() as u32);
            // Back to front (MilkShape z points at the viewer).
            list.sort_by(|a, b| a.depth.total_cmp(&b.depth));
            frags.extend(list);
        }
        offsets.push(frags.len() as u32);
        Raster {
            side,
            ss,
            offsets,
            frags,
        }
    }

    /// Composite the fragments with per-material UV offsets into `out`
    /// (premultiplied RGBA8, `side` x `side`) at `(x, y)`. `offset(material,
    /// u, v)` returns the UV shift for that fragment.
    fn render(
        &self,
        materials: &[Material],
        offset: impl Fn(usize, f32, f32) -> [f32; 2],
        out: &mut Image,
        x: u32,
        y: u32,
    ) {
        let n = self.side * self.ss;
        let inv = 1.0 / (self.ss * self.ss) as f32;
        for py in 0..self.side {
            for px in 0..self.side {
                let mut acc = [0.0f32; 4];
                for sy in 0..self.ss {
                    for sx in 0..self.ss {
                        let s = ((py * self.ss + sy) * n + px * self.ss + sx) as usize;
                        let mut col = [0.0f32; 4];
                        for f in &self.frags[self.offsets[s] as usize..self.offsets[s + 1] as usize]
                        {
                            let Some(m) = materials.get(usize::from(f.material)) else {
                                continue;
                            };
                            let [du, dv] = offset(usize::from(f.material), f.u, f.v);
                            let c = sample(&m.image, f.u + du, f.v + dv);
                            let k = 1.0 - c[3];
                            for i in 0..4 {
                                col[i] = c[i] + col[i] * k;
                            }
                        }
                        for i in 0..4 {
                            acc[i] += col[i];
                        }
                    }
                }
                let i = (((y + py) * out.width + x + px) * 4) as usize;
                for (c, a) in out.data[i..i + 4].iter_mut().zip(acc) {
                    *c = (a * inv * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

// ---- loading ------------------------------------------------------------------------------

fn read_png(path: &Path) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Image::from_png(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Load a model's materials: a PNG directly or an `[AnimatedTexture]` ini.
fn load_material(dir: &Path, name: &str) -> Result<Material, String> {
    let path = dir.join(name);
    if name.to_ascii_lowercase().ends_with(".ini") {
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let a = parse_animated_texture(&text);
        let base = path.parent().unwrap_or(dir);
        Ok(Material {
            image: read_png(&base.join(&a.frame))?,
            velocity: a.velocity,
        })
    } else {
        Ok(Material {
            image: read_png(&path)?,
            velocity: [0.0, 0.0],
        })
    }
}

fn load_model(dir: &Path, file: &str) -> Result<(Model, Vec<Material>), String> {
    let path = dir.join(file);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let model = parse_ms3d_ascii(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mats = model
        .materials
        .iter()
        .map(|m| load_material(dir, m))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((model, mats))
}

/// Split a horizontal strip of `n` frames.
fn frames(img: &Image, n: u32) -> Vec<Image> {
    let w = img.width / n;
    (0..n)
        .map(|f| {
            let mut out = Image::new(w, img.height);
            for y in 0..img.height {
                let s = ((y * img.width + f * w) * 4) as usize;
                let d = (y * w * 4) as usize;
                out.data[d..d + (w * 4) as usize]
                    .copy_from_slice(&img.data[s..s + (w * 4) as usize]);
            }
            out
        })
        .collect()
}

/// Where the skin is looked for: `<dir>/noteskins/cyber` for each asset dir.
pub fn skin_dir_in(assets: &Path) -> PathBuf {
    assets.join("noteskins").join("cyber")
}

impl CyberImages {
    /// Load and bake the skin from its folder (`assets/noteskins/cyber`).
    /// `tile` is the side of the baked tap / mine tiles ([`TILE`] in the game;
    /// smaller in tests).
    pub fn load(dir: &Path, tile: u32) -> Result<CyberImages, String> {
        let ss = 2;
        let scale = tile as f32 / 64.0;
        // Taps.
        let (model, mats) = load_model(dir, "_down tap note model.txt")?;
        let raster = Raster::new(&model, tile, ss, scale);
        let cols = (TAP_PHASES as u32).min(16);
        let rows = (PANELS * TAP_PHASES) as u32 / cols;
        let mut taps = Image::new(cols * tile, rows * tile);
        let tsize = [taps.width, taps.height];
        let mut tap = vec![[UvRect::FULL; TAP_PHASES]; PANELS];
        for (panel, phases) in tap.iter_mut().enumerate() {
            for (ph, uv) in phases.iter_mut().enumerate() {
                let k = (panel * TAP_PHASES + ph) as u32;
                let (x, y) = ((k % cols) * tile, (k / cols) * tile);
                let p = ph as f32 / TAP_PHASES as f32;
                let du = panel as f32 / PANELS as f32;
                raster.render(
                    &mats,
                    |m, _, _| {
                        let vel = mats[m].velocity;
                        [du + vel[0] * p, vel[1] * p]
                    },
                    &mut taps,
                    x,
                    y,
                );
                *uv = UvRect::from_pixels(x, y, tile, tile, tsize);
            }
        }

        // Everything else in one shelf-packed image.
        let (pw, ph) = (2048, 1024);
        let mut parts = Image::new(pw, ph);
        let mut packer = ShelfPacker::new(pw, ph, 2);
        let psize = [pw, ph];
        let mut put = |img: &Image, inset: bool| -> Result<UvRect, String> {
            let r = packer
                .pack(img.width, img.height)
                .ok_or("cyber: parts atlas too small")?;
            parts.blit(r.x, r.y, r.w, r.h, &img.data);
            let mut uv = UvRect::from_pixels(r.x, r.y, r.w, r.h, psize);
            if inset {
                // Body tiles repeat: sample half a texel inside vertically.
                let hv = 0.5 / ph as f32;
                uv.v0 += hv;
                uv.v1 -= hv;
            }
            Ok(uv)
        };

        // Mine.
        let (mmodel, mmats) = load_model(dir, "_mine model.txt")?;
        let mraster = Raster::new(&mmodel, tile, ss, scale);
        let mut mine = [UvRect::FULL; MINE_PHASES];
        for (i, uv) in mine.iter_mut().enumerate() {
            let p = i as f32 / MINE_PHASES as f32;
            let mut img = Image::new(tile, tile);
            mraster.render(
                &mmats,
                |m, _, v| {
                    // Only the centre strip (lower half of the texture) scrolls.
                    if v >= 0.5 {
                        let vel = mmats[m].velocity;
                        [vel[0] * p, vel[1] * p]
                    } else {
                        [0.0, 0.0]
                    }
                },
                &mut img,
                0,
                0,
            );
            *uv = put(&img, false)?;
        }

        let png = |name: &str| read_png(&dir.join(name));
        let rec = frames(&png("_Down Receptor Go 4x1 (doubleres).png")?, 4);
        let mut receptor = [UvRect::FULL; 4];
        for (uv, img) in receptor.iter_mut().zip(&rec) {
            *uv = put(img, false)?;
        }
        let mut explosion_dim = [UvRect::FULL; 5];
        for (i, uv) in explosion_dim.iter_mut().enumerate() {
            *uv = put(
                &png(&format!("Down Tap Explosion Dim W{}.png", i + 1))?,
                false,
            )?;
        }
        let explosion_bright = put(&png("Down Tap Explosion Bright W1.png")?, false)?;
        let hold_explosion = put(&png("down hold explosion.png")?, false)?;
        let hb_in = png("Down Hold Body Inactive.png")?;
        let hold_body = [
            put(&hb_in, true)?,
            put(&png("Down Hold Body Active.png")?, true)?,
        ];
        let hold_cap = [
            put(&png("Down Hold BottomCap inactive.png")?, false)?,
            put(&png("Down Hold BottomCap active.png")?, false)?,
        ];
        let rb_in = png("Down Roll Body Inactive.png")?;
        let roll_body = put(&rb_in, true)?;
        let mut roll_body_active = [UvRect::FULL; 4];
        for (uv, img) in roll_body_active
            .iter_mut()
            .zip(&frames(&png("_Down Roll Body active 4x1.png")?, 4))
        {
            *uv = put(img, true)?;
        }
        let roll_cap = put(&png("Down Roll BottomCap Inactive.png")?, false)?;
        let mut roll_cap_active = [UvRect::FULL; 4];
        for (uv, img) in roll_cap_active
            .iter_mut()
            .zip(&frames(&png("_Down Roll BottomCap active 4x1.png")?, 4))
        {
            *uv = put(img, false)?;
        }
        let body_tile = [
            hb_in.height as f32 / hb_in.width as f32,
            rb_in.height as f32 / rb_in.width as f32,
        ];
        Ok(CyberImages {
            taps,
            parts,
            table: CyberTable {
                taps_texture: TextureId::ATLAS,
                parts_texture: TextureId::ATLAS,
                tap,
                mine,
                receptor,
                explosion_dim,
                explosion_bright,
                hold_explosion,
                hold_body,
                hold_cap,
                roll_body,
                roll_body_active,
                roll_cap,
                roll_cap_active,
                body_tile,
            },
        })
    }
}

/// Tint for a dropped hold (`HoldLetGoGrayPercent = 0.25`).
pub const LET_GO: Color = Color::rgb(0.25, 0.25, 0.25);

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_skin() -> PathBuf {
        skin_dir_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
    }

    #[test]
    fn parses_the_tap_model() {
        let text = std::fs::read_to_string(repo_skin().join("_down tap note model.txt")).unwrap();
        let m = parse_ms3d_ascii(&text).unwrap();
        assert_eq!(m.meshes.len(), 2);
        assert_eq!(m.meshes[0].name, "scroller");
        assert_eq!(m.meshes[0].material, 0);
        assert_eq!(m.meshes[1].name, "shell");
        assert_eq!(m.meshes[1].vertices.len(), 43);
        assert_eq!(m.meshes[1].triangles.len(), 69);
        assert_eq!(
            m.materials,
            vec![
                "textures/Tap Note ani texture.ini".to_string(),
                "textures/Tap Note parts (mipmaps).png".to_string()
            ]
        );
        let a = parse_animated_texture("[AnimatedTexture]\nTexVelocityY=-1\nFrame0000=a b.png\n");
        assert_eq!(a.frame, "a b.png");
        assert_eq!(a.velocity, [0.0, -1.0]);
    }

    #[test]
    fn bakes_every_part() {
        let imgs = CyberImages::load(&repo_skin(), 32).unwrap();
        let t = &imgs.table;
        assert_eq!(t.tap.len(), PANELS);
        assert_eq!(t.body_tile, [2.0, 4.0]);
        // The arrow fills the centre of its tile and leaves the corners clear;
        // each panel has its own colour (4th red, 8th cyan).
        let px = |uv: UvRect, fx: f32, fy: f32| {
            let x = ((uv.u0 + (uv.u1 - uv.u0) * fx) * imgs.taps.width as f32) as u32;
            let y = ((uv.v0 + (uv.v1 - uv.v0) * fy) * imgs.taps.height as f32) as u32;
            imgs.taps.pixel(x, y)
        };
        let red = px(t.tap[0][0], 0.5, 0.80);
        assert!(red[3] > 200 && red[0] > red[2], "{red:?}");
        let cyan = px(t.tap[1][0], 0.5, 0.80);
        assert!(cyan[3] > 200 && cyan[2] > cyan[0], "{cyan:?}");
        assert_eq!(px(t.tap[0][0], 0.02, 0.02)[3], 0);
        // 192nds wrap to the 4th panel, like the texture wrap in StepMania.
        assert_eq!(t.tap_uv(Quant::Q192, 0.0), t.tap_uv(Quant::Q4, 0.0));
        // The fill scrolls: phases differ.
        assert_ne!(t.tap_uv(Quant::Q4, 0.0), t.tap_uv(Quant::Q4, 0.5));
        assert_eq!(t.tap_uv(Quant::Q4, 0.0), t.tap_uv(Quant::Q4, 2.0));
    }

    #[test]
    fn animation_clocks() {
        assert_eq!(CyberTable::roll_frame(0.0), 0);
        assert_eq!(CyberTable::roll_frame(0.9), 1);
        assert_eq!(CyberTable::roll_frame(1.2), 3);
        assert_eq!(CyberTable::roll_frame(1.95), 1);
        let imgs = CyberImages::load(&repo_skin(), 16).unwrap();
        let (_, b0) = imgs.table.receptor_at(3.0);
        let (_, b1) = imgs.table.receptor_at(3.5);
        assert!(b0 > 0.99 && (b1 - 0.55).abs() < 1e-4);
        let (_, r) = imgs.table.mine_uv(2.0);
        assert!((r - std::f32::consts::PI).abs() < 1e-4);
    }
}
