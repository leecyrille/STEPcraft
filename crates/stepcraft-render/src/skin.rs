//! Textured note skins: StepMania 5 / ITGmania / OutFox `dance` note skins
//! (the bundled "Cyber" by LightningXCE, see
//! `assets/noteskins/cyber/CREDITS.md`, and any skin the player drops in a
//! `NoteSkins` folder), baked into two sprite textures.
//!
//! [`crate::smskin`] finds each part the way StepMania does (without Lua);
//! this module turns the parts into pixels:
//!
//! * Every part is drawn for the Down arrow and rotated for the other
//!   columns (`RedirTable` / `Rotate`): Left 90°, Up 180°, Right -90°;
//!   `PartsToRotate` says which parts turn.
//! * **Tap note** (also hold and roll heads, which every common skin
//!   redirects to `Tap Note`): sprites and MilkShape models are rasterized
//!   on the CPU (2x2 supersampling) into one tile per quantization panel
//!   and animation phase, 64 skin units = one note. A model is projected
//!   orthographically onto the XY plane and drawn like StepMania draws it:
//!   depth buffer plus alpha test, so Cyber's outline `shell` hides its
//!   scrolling `scroller` fill except through the clear centre line (checked
//!   against a screenshot of the real skin in `tests/cyber_reference.rs`).
//!   `TapNoteNoteColorTextureCoordSpacingX/Y` shift the texture per
//!   quantization *n* (4th, 8th, 12th, 16th, 24th, 32nd, 48th, 64th, 192nd)
//!   by *n* × spacing with repeat addressing (Cyber's 1024x128 `Tap Note
//!   parts` texture, spacing X 0.125: 192nds wrap to the 4th panel; SM's
//!   default `_arrow 1x8`, spacing Y 0.125). `[AnimatedTexture]` velocities
//!   (`TexVelocityX/Y`, per animation) and sprite frames run over
//!   `TapNoteAnimationLength` beats; animated taps get [`TAP_PHASES`] tiles.
//! * **Mine**: the same; `TapMineAnimationLength` beats. A mine model with
//!   bones turns once per 4 beats (Cyber's bone spins a full circle);
//!   `spin` commands turn sprite mines. Scrolling textures move only their
//!   lower half (Cyber's ring would tear; its centre strip scrolls).
//! * **Receptor**: the visible sprite's frames (Cyber: `_Down Receptor Go
//!   4x1 (doubleres).png`, one frame per beat) with a beat-clocked
//!   brightness ramp when it uses `diffuseramp`; a hidden overlay with a
//!   `PressCommand` is the press glow (SM default: `_rflash`), else an
//!   additive copy at 20 %.
//! * **Explosions**: `Tap Explosion Dim W1`..`W5` (`Bright` once the combo
//!   is bright), or one `Tap Explosion Dim` tinted by the metrics' `W*Command`
//!   `diffuse`; pop from zoom 1.1 to 1.0 and fade over 0.15 s. `Hold
//!   Explosion` shows while a hold or roll is held.
//! * **Holds / rolls**: `Hold/Roll Body Active/Inactive` tile down from the
//!   head, `Hold/Roll BottomCap` close the tail (sprite frames animate over
//!   the `*AnimationLength` metric; Cyber's `Roll Body active` delays 0.44,
//!   0.03, 0.03, 0.44, 0.03, 0.03 over 2 beats). Top caps and tails are not
//!   drawn. `HoldLetGoGrayPercent` greys dropped holds.
//! * Sizes come from the textures: `doubleres` art is half its pixel size,
//!   `(res WxH)` sets it, 64 units = one arrow.
//! * Not used: lifts, fakes, the mine hit explosion, per-column art
//!   (everything uses Down) and Lua logic (see [`crate::smskin`]).

use std::path::{Path, PathBuf};

use crate::atlas::ShelfPacker;
use crate::color::{Color, Quant};
use crate::math::UvRect;
use crate::shapes::Image;
use crate::smskin::{self, elements, texture_hints, Actor, Cmds, SkinChain};
use crate::sprite::TextureId;

/// Pixels per note in the baked tiles (64 skin units = one note).
pub const TILE: u32 = 128;

/// The tile size to bake for a screen `scale` times the canvas size.
pub fn tile_for(scale: f32) -> u32 {
    match scale {
        s if s > 1.6 => 2 * TILE,
        s if s > 1.1 => TILE * 3 / 2,
        _ => TILE,
    }
}
/// Animation phases baked per quantization for animated taps.
pub const TAP_PHASES: usize = 32;
/// Animation phases baked for animated mines.
pub const MINE_PHASES: usize = 16;
/// How long a tap explosion lasts, seconds.
pub const EXPLOSION_SECONDS: f32 = 0.15;
/// Skin units per note (StepMania's arrow size).
const UNITS: f32 = 64.0;

/// A baked picture: where it is and how big it draws, in notes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// UVs in the parts texture.
    pub uv: UvRect,
    /// Width and height in note sizes.
    pub size: [f32; 2],
}

/// Frames that play in a beat-clocked loop.
#[derive(Clone, Debug, PartialEq)]
pub struct Anim {
    /// The frames.
    pub frames: Vec<Part>,
    /// `(end of step as a fraction of the loop, frame)`.
    pub seq: Vec<(f32, usize)>,
    /// Loop length in beats.
    pub beats: f32,
}

impl Anim {
    /// The frame at `beat`.
    pub fn at(&self, beat: f32) -> Part {
        let p = (beat / self.beats.max(1e-3)).rem_euclid(1.0);
        let i = self
            .seq
            .iter()
            .find(|(end, _)| p < *end)
            .or(self.seq.last())
            .map_or(0, |&(_, f)| f);
        self.frames[i.min(self.frames.len() - 1)]
    }

    /// The frame index at `beat` (tests, previews).
    pub fn frame_at(&self, beat: f32) -> usize {
        let part = self.at(beat);
        self.frames.iter().position(|f| *f == part).unwrap_or(0)
    }
}

/// UVs and timing of every part of a textured skin, plus the two textures
/// they live in.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinTable {
    /// The skin's folder name.
    pub name: String,
    /// Baked taps.
    pub taps_texture: TextureId,
    /// Everything else.
    pub parts_texture: TextureId,
    /// `tap[panel][phase]`.
    pub tap: Vec<Vec<UvRect>>,
    /// Panel of each [`Quant`].
    pub tap_panel: [usize; 9],
    /// Tap animation loop in beats.
    pub tap_beats: f32,
    /// Tap tile size in notes.
    pub tap_size: f32,
    /// Mine phases.
    pub mine: Vec<UvRect>,
    /// Mine tile size in notes.
    pub mine_size: f32,
    /// Mine animation loop in beats.
    pub mine_beats: f32,
    /// Mine turns per beat (clockwise positive).
    pub mine_spin: f32,
    /// Receptor frames (in beats).
    pub receptor: Anim,
    /// Beat brightness ramp `[off-beat, on the beat]`, if the skin pulses.
    pub receptor_ramp: Option<[f32; 2]>,
    /// Press overlay (else an additive copy of the receptor).
    pub receptor_press: Option<Part>,
    /// Receptors turn with their column.
    pub receptor_rotates: bool,
    /// Dim explosions W1..W5 with their tint.
    pub explosion_dim: [Option<(Part, Color)>; 5],
    /// Bright explosions (high combo) W1..W5.
    pub explosion_bright: [Option<(Part, Color)>; 5],
    /// Explosions turn with their column.
    pub explosion_rotates: bool,
    /// Shown while a hold or roll is held.
    pub hold_explosion: Option<Part>,
    /// The hold explosion turns with its column.
    pub hold_explosion_rotates: bool,
    /// Hold body `[inactive, active]` (tiles; `size[1]` is the tile height).
    pub hold_body: [Anim; 2],
    /// Hold bottom cap `[inactive, active]`.
    pub hold_cap: [Anim; 2],
    /// Roll body `[inactive, active]`.
    pub roll_body: [Anim; 2],
    /// Roll bottom cap `[inactive, active]`.
    pub roll_cap: [Anim; 2],
    /// Brightness of a dropped hold (`HoldLetGoGrayPercent`).
    pub let_go: f32,
    /// What could not be loaded (fell back to another skin's part).
    pub warnings: Vec<String>,
}

impl SkinTable {
    /// Tap tile for a quantization at `beat`.
    pub fn tap_uv(&self, q: Quant, beat: f32) -> UvRect {
        let phases = &self.tap[self.tap_panel[q.index()].min(self.tap.len() - 1)];
        let p = (beat / self.tap_beats.max(1e-3)).rem_euclid(1.0);
        let i = ((p * phases.len() as f32) as usize).min(phases.len() - 1);
        phases[i]
    }

    /// Mine tile at `beat`, and its clockwise rotation in radians.
    pub fn mine_uv(&self, beat: f32) -> (UvRect, f32) {
        let p = (beat / self.mine_beats.max(1e-3)).rem_euclid(1.0);
        let i = ((p * self.mine.len() as f32) as usize).min(self.mine.len() - 1);
        let turn = (beat * self.mine_spin).rem_euclid(1.0) * std::f32::consts::TAU;
        (self.mine[i], turn)
    }

    /// Receptor frame, brightness (0..1) and beat flash (0..1) at `beat`:
    /// bright on the beat, settling to the off-beat level by the next
    /// quarter beat.
    pub fn receptor_at(&self, beat: f32) -> (Part, f32, f32) {
        let part = self.receptor.at(beat);
        let k = (1.0 - beat.rem_euclid(1.0) / 0.25).max(0.0);
        match self.receptor_ramp {
            Some([lo, hi]) => (part, lo + (hi - lo) * k, k),
            None => (part, 1.0, 0.0),
        }
    }

    /// Explosion for a judgment tier (0 = W1) and brightness.
    pub fn explosion(&self, tier: u8, bright: bool) -> Option<(Part, Color)> {
        let t = usize::from(tier.min(4));
        if bright {
            self.explosion_bright[t].or(self.explosion_dim[t])
        } else {
            self.explosion_dim[t]
        }
    }
}

/// The CPU side of a skin: two images to upload and the UVs into them
/// (texture ids still unset).
#[derive(Clone, Debug)]
pub struct SkinImages {
    /// Baked tap tiles.
    pub taps: Image,
    /// Receptors, mines, explosions, hold and roll parts.
    pub parts: Image,
    /// UVs ([`SkinTable::taps_texture`] / `parts_texture` are placeholders).
    pub table: SkinTable,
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
    /// Bones (animated models turn: the Cyber mine).
    pub bones: usize,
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
    if let Ok(mut line) = next("Bones") {
        while !line.starts_with("Bones:") {
            match next("Bones") {
                Ok(l) => line = l,
                Err(_) => return Ok(model),
            }
        }
        model.bones = count(line, "bone").unwrap_or(0);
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
    /// Sprites: sample inside this frame only (it moves with the UV shift).
    clamp: Option<UvRect>,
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

/// StepMania's alpha test: texels at or below this alpha are discarded
/// (they neither draw nor write depth). Tuned against a screenshot of Cyber
/// in ITGmania (see `tests/cyber_reference.rs`).
pub const ALPHA_REF: f32 = 0.05;

/// One triangle's contribution to one sample, kept in drawing order.
#[derive(Clone, Copy, Debug)]
struct Frag {
    /// Interpolated depth (MilkShape z, towards the viewer).
    depth: f32,
    material: u8,
    /// Actor leaf: each leaf is drawn over the ones before it; the depth
    /// buffer only applies within a leaf.
    layer: u8,
    /// Alpha-tested (model meshes; plain sprites are not).
    test: bool,
    u: f32,
    v: f32,
}

/// How one mesh of a [`Scene`] is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct MeshDraw {
    layer: u8,
    model: bool,
}

/// A scene rasterized once into per-sample fragment lists, so each
/// quantization / phase only re-samples textures.
///
/// Models are drawn the way StepMania draws a model note in 2D: an
/// orthographic projection onto the XY plane, a depth buffer (larger z is
/// nearer) and the alpha test. A texel that passes the alpha test hides
/// everything drawn later behind it, even when it is mostly transparent.
/// Meshes go last to first: that is what reproduces the real Cyber note
/// (its outline `shell` keeps the scrolling `scroller` fill out of the
/// glow, which only shows through the fully clear centre line).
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
    fn new(scene: &Scene, side: u32, ss: u32, scale: f32) -> Raster {
        let n = side * ss;
        let mut per: Vec<Vec<Frag>> = vec![Vec::new(); (n * n) as usize];
        let k = scale * ss as f32;
        let c = n as f32 * 0.5;
        for (mi, mesh) in scene.model.meshes.iter().enumerate() {
            let draw = scene.draw.get(mi).copied().unwrap_or_default();
            for t in &mesh.triangles {
                let p = t.map(|i| mesh.vertices[i]);
                let sx = p.map(|v| v[0] * k + c);
                let sy = p.map(|v| -v[1] * k + c);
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
                        let lerp = |i: usize| w0 * p[0][i] + w1 * p[1][i] + w2 * p[2][i];
                        per[(yy * n + xx) as usize].push(Frag {
                            depth: lerp(2),
                            material: mesh.material as u8,
                            layer: draw.layer,
                            test: draw.model,
                            u: lerp(3),
                            v: lerp(4),
                        });
                    }
                }
            }
        }
        let mut offsets = Vec::with_capacity(per.len() + 1);
        let mut frags = Vec::new();
        for list in per {
            offsets.push(frags.len() as u32);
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
                        let mut layer = None;
                        let mut zbuf = f32::NEG_INFINITY;
                        for f in &self.frags[self.offsets[s] as usize..self.offsets[s + 1] as usize]
                        {
                            let Some(m) = materials.get(usize::from(f.material)) else {
                                continue;
                            };
                            if layer != Some(f.layer) {
                                layer = Some(f.layer);
                                zbuf = f32::NEG_INFINITY;
                            }
                            if f.depth <= zbuf {
                                continue;
                            }
                            let [du, dv] = offset(usize::from(f.material), f.u, f.v);
                            let (mut u, mut v) = (f.u + du, f.v + dv);
                            if let Some(r) = m.clamp {
                                // Stay inside the (shifted) frame so
                                // neighbouring frames don't bleed in.
                                let hu = 0.5 / m.image.width as f32;
                                let hv = 0.5 / m.image.height as f32;
                                let (u0, v0) = (r.u0 + du, r.v0 + dv);
                                u = u0 + (u - u0).clamp(hu, (r.u1 - r.u0 - hu).max(hu));
                                v = v0 + (v - v0).clamp(hv, (r.v1 - r.v0 - hv).max(hv));
                            }
                            let c = sample(&m.image, u, v);
                            if f.test {
                                if c[3] <= ALPHA_REF {
                                    continue;
                                }
                                zbuf = f.depth;
                            }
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

/// Load a model's material: a PNG directly or an `[AnimatedTexture]` ini.
fn load_material(dir: &Path, name: &str) -> Result<Material, String> {
    let path = dir.join(name.replace('\\', "/"));
    if name.to_ascii_lowercase().ends_with(".ini") {
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let a = parse_animated_texture(&text);
        let base = path.parent().unwrap_or(dir);
        Ok(Material {
            image: read_png(&base.join(&a.frame))?,
            velocity: a.velocity,
            clamp: None,
        })
    } else {
        Ok(Material {
            image: read_png(&path)?,
            velocity: [0.0, 0.0],
            clamp: None,
        })
    }
}

fn load_model(path: &Path) -> Result<(Model, Vec<Material>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let model = parse_ms3d_ascii(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    let mats = model
        .materials
        .iter()
        .map(|m| load_material(dir, m))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((model, mats))
}

/// `(end fraction, frame slot)` steps from delays.
fn steps(delays: &[f32]) -> Vec<(f32, usize)> {
    let total: f32 = delays.iter().map(|d| d.max(0.0)).sum();
    let n = delays.len().max(1);
    let mut acc = 0.0;
    delays
        .iter()
        .enumerate()
        .map(|(i, d)| {
            acc += if total > 0.0 {
                d.max(0.0) / total
            } else {
                1.0 / n as f32
            };
            (if i + 1 == n { 1.0 } else { acc }, i)
        })
        .collect()
}

/// A sprite's texture, hints and frame cells.
struct Sheet {
    image: Image,
    cols: u32,
    rows: u32,
    /// One frame's on-screen size, skin units.
    size: [f32; 2],
}

impl Sheet {
    fn open(path: &Path) -> Result<Sheet, String> {
        let image = read_png(path)?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let h = texture_hints(&name);
        Ok(Sheet {
            size: h.frame_size([image.width, image.height]),
            cols: h.cols.min(image.width.max(1)),
            rows: h.rows.min(image.height.max(1)),
            image,
        })
    }

    fn cell(&self, frame: u32) -> [u32; 4] {
        let f = frame % (self.cols * self.rows);
        let (w, h) = (self.image.width / self.cols, self.image.height / self.rows);
        [(f % self.cols) * w, (f / self.cols) * h, w, h]
    }

    fn uv(&self, frame: u32) -> UvRect {
        let [x, y, w, h] = self.cell(frame);
        UvRect::from_pixels(x, y, w, h, [self.image.width, self.image.height])
    }

    fn crop(&self, frame: u32) -> Image {
        let [x0, y0, w, h] = self.cell(frame);
        let mut out = Image::new(w, h);
        for y in 0..h {
            let s = (((y0 + y) * self.image.width + x0) * 4) as usize;
            let d = (y * w * 4) as usize;
            out.data[d..d + (w * 4) as usize]
                .copy_from_slice(&self.image.data[s..s + (w * 4) as usize]);
        }
        out
    }
}

/// Per-material frame animation: UV shifts through the loop.
#[derive(Default)]
struct MatAnim {
    shifts: Vec<[f32; 2]>,
    seq: Vec<(f32, usize)>,
}

impl MatAnim {
    fn at(&self, p: f32) -> [f32; 2] {
        if self.shifts.len() < 2 {
            return [0.0, 0.0];
        }
        let i = self
            .seq
            .iter()
            .find(|(e, _)| p < *e)
            .or(self.seq.last())
            .map_or(0, |s| s.1);
        self.shifts[i.min(self.shifts.len() - 1)]
    }
}

/// An actor's visible leaves as one model to rasterize.
struct Scene {
    model: Model,
    /// How each of `model.meshes` is drawn (same order).
    draw: Vec<MeshDraw>,
    mats: Vec<Material>,
    anims: Vec<MatAnim>,
    /// Half the size of the square that holds everything, skin units.
    extent: f32,
    /// A model with bones (turns).
    bones: bool,
    /// The first leaf's commands.
    cmds: Cmds,
}

impl Scene {
    fn animated(&self) -> bool {
        self.mats.iter().any(|m| m.velocity != [0.0, 0.0])
            || self.anims.iter().any(|a| a.shifts.len() > 1)
    }

    /// Visible leaves of `actor`; with `skip_effects`, leaves that only
    /// flash with an effect are left out (SM default's tap circles).
    fn build(actor: &Actor, skip_effects: bool) -> Result<Scene, String> {
        let all = actor.leaves();
        let mut leaves: Vec<&Actor> = all
            .iter()
            .copied()
            .filter(|a| a.cmds().is_none_or(|c| !c.hidden))
            .collect();
        if skip_effects && leaves.len() > 1 {
            let first = leaves[0];
            leaves.retain(|a| a.cmds().is_none_or(|c| !c.effect));
            if leaves.is_empty() {
                leaves.push(first);
            }
        }
        if leaves.is_empty() {
            return Err("nothing visible".into());
        }
        let mut scene = Scene {
            model: Model::default(),
            draw: Vec::new(),
            mats: Vec::new(),
            anims: Vec::new(),
            extent: 1.0,
            bones: false,
            cmds: leaves[0].cmds().cloned().unwrap_or_default(),
        };
        for (layer, leaf) in leaves.iter().enumerate() {
            let cmds = leaf.cmds().cloned().unwrap_or_default();
            let zoom = if cmds.zoom > 0.0 { cmds.zoom } else { 1.0 };
            let [ox, oy] = cmds.offset;
            let z = layer as f32 * 10.0;
            match leaf {
                Actor::Sprite {
                    texture, frames, ..
                } => {
                    let sheet = Sheet::open(texture)?;
                    let f0 = frames.first().map_or(0, |f| f.0);
                    let uv = sheet.uv(f0);
                    let (w, h) = (sheet.size[0] * zoom * 0.5, sheet.size[1] * zoom * 0.5);
                    let (cx, cy) = (ox, -oy);
                    let m = scene.mats.len();
                    scene.draw.push(MeshDraw {
                        layer: layer.min(255) as u8,
                        model: false,
                    });
                    scene.model.meshes.push(Mesh {
                        name: "sprite".into(),
                        material: m,
                        vertices: vec![
                            [cx - w, cy + h, z, uv.u0, uv.v0],
                            [cx + w, cy + h, z, uv.u1, uv.v0],
                            [cx + w, cy - h, z, uv.u1, uv.v1],
                            [cx - w, cy - h, z, uv.u0, uv.v1],
                        ],
                        triangles: vec![[0, 1, 2], [0, 2, 3]],
                    });
                    let base = sheet.uv(f0);
                    let shifts = frames
                        .iter()
                        .map(|f| {
                            let r = sheet.uv(f.0);
                            [r.u0 - base.u0, r.v0 - base.v0]
                        })
                        .collect();
                    let delays: Vec<f32> = frames.iter().map(|f| f.1).collect();
                    scene.anims.push(MatAnim {
                        shifts,
                        seq: steps(&delays),
                    });
                    scene.mats.push(Material {
                        image: sheet.image,
                        velocity: [0.0, 0.0],
                        clamp: Some(uv),
                    });
                }
                Actor::Model { path, .. } => {
                    let (model, mats) = load_model(path)?;
                    scene.bones |= model.bones > 0;
                    let base = scene.mats.len();
                    // Last mesh first (see `Raster`).
                    for mut mesh in model.meshes.into_iter().rev() {
                        mesh.material += base;
                        for v in &mut mesh.vertices {
                            v[0] = v[0] * zoom + ox;
                            v[1] = v[1] * zoom - oy;
                            v[2] += z;
                        }
                        scene.draw.push(MeshDraw {
                            layer: layer.min(255) as u8,
                            model: true,
                        });
                        scene.model.meshes.push(mesh);
                    }
                    for m in mats {
                        scene.mats.push(m);
                        scene.anims.push(MatAnim::default());
                    }
                }
                _ => {}
            }
        }
        scene.extent = scene
            .model
            .meshes
            .iter()
            .flat_map(|m| m.vertices.iter())
            .fold(1.0f32, |e, v| e.max(v[0].abs()).max(v[1].abs()));
        Ok(scene)
    }

    /// Square side in notes (at least one note, quarter steps, at most 2).
    fn side_notes(&self) -> f32 {
        ((self.extent * 2.0 / UNITS).max(1.0) * 4.0).ceil().min(8.0) / 4.0
    }
}

/// Bakes parts into one atlas.
#[derive(Default)]
struct Parts {
    images: Vec<(Image, bool)>,
}

/// A part waiting for its atlas slot.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pending {
    idx: usize,
    size: [f32; 2],
}

#[derive(Clone, Debug, PartialEq)]
struct PendingAnim {
    frames: Vec<Pending>,
    seq: Vec<(f32, usize)>,
    beats: f32,
}

impl Parts {
    fn add(&mut self, img: Image, inset: bool) -> usize {
        self.images.push((img, inset));
        self.images.len() - 1
    }

    /// Pack everything; UVs by index.
    fn finish(self) -> Result<(Image, Vec<UvRect>), String> {
        for (w, h) in [(2048, 1024), (2048, 2048), (4096, 4096)] {
            let mut packer = ShelfPacker::new(w, h, 2);
            let mut rects = Vec::new();
            for (img, _) in &self.images {
                match packer.pack(img.width, img.height) {
                    Some(r) => rects.push(r),
                    None => break,
                }
            }
            if rects.len() < self.images.len() {
                continue;
            }
            let mut atlas = Image::new(w, h);
            let mut uvs = Vec::new();
            for ((img, inset), r) in self.images.iter().zip(rects) {
                atlas.blit(r.x, r.y, r.w, r.h, &img.data);
                let mut uv = UvRect::from_pixels(r.x, r.y, r.w, r.h, [w, h]);
                if *inset {
                    // Body tiles repeat: sample half a texel inside vertically.
                    let hv = 0.5 / h as f32;
                    uv.v0 += hv;
                    uv.v1 -= hv;
                }
                uvs.push(uv);
            }
            return Ok((atlas, uvs));
        }
        Err("note skin parts don't fit a 4096x4096 texture".into())
    }

    /// A still picture of an actor: a lone sprite's frame as is, anything
    /// else rasterized.
    fn still(&mut self, actor: &Actor, tile: u32, inset: bool) -> Result<Pending, String> {
        let a = self.anim(actor, tile, inset, 1.0)?;
        Ok(a.frames[0])
    }

    /// An actor's frames: a lone sprite's frames (delays → steps), or one
    /// rasterized still.
    fn anim(
        &mut self,
        actor: &Actor,
        tile: u32,
        inset: bool,
        beats: f32,
    ) -> Result<PendingAnim, String> {
        let leaves: Vec<&Actor> = actor
            .leaves()
            .into_iter()
            .filter(|a| a.cmds().is_none_or(|c| !c.hidden))
            .collect();
        if let [Actor::Sprite {
            texture,
            frames,
            cmds,
        }] = leaves.as_slice()
        {
            if cmds.offset == [0.0, 0.0] && (cmds.zoom == 0.0 || cmds.zoom == 1.0) {
                let sheet = Sheet::open(texture)?;
                let size = [sheet.size[0] / UNITS, sheet.size[1] / UNITS];
                let list: Vec<(u32, f32)> = if frames.is_empty() {
                    vec![(0, 1.0)]
                } else {
                    frames.clone()
                };
                let mut uniq: Vec<(u32, usize)> = Vec::new();
                let mut slots = Vec::new();
                for (f, _) in &list {
                    let slot = match uniq.iter().position(|u| u.0 == *f) {
                        Some(k) => k,
                        None => {
                            let idx = self.add(sheet.crop(*f), inset);
                            uniq.push((*f, idx));
                            uniq.len() - 1
                        }
                    };
                    slots.push(slot);
                }
                let delays: Vec<f32> = list.iter().map(|f| f.1).collect();
                let seq = steps(&delays)
                    .into_iter()
                    .map(|(e, i)| (e, slots[i]))
                    .collect();
                return Ok(PendingAnim {
                    frames: uniq.iter().map(|&(_, idx)| Pending { idx, size }).collect(),
                    seq,
                    beats,
                });
            }
        }
        let scene = Scene::build(actor, false)?;
        let notes = scene.side_notes();
        let side = (tile as f32 * notes).round() as u32;
        let raster = Raster::new(&scene, side, 2, side as f32 / (notes * UNITS));
        let mut img = Image::new(side, side);
        raster.render(&scene.mats, |_, _, _| [0.0, 0.0], &mut img, 0, 0);
        let idx = self.add(img, inset);
        Ok(PendingAnim {
            frames: vec![Pending {
                idx,
                size: [notes, notes],
            }],
            seq: vec![(1.0, 0)],
            beats,
        })
    }
}

impl SkinImages {
    /// Load and bake the skin in `dir`. `roots` are the `NoteSkins/dance`
    /// folders its fallbacks are looked for in; `last` is the final
    /// fallback (the bundled Cyber skin). `tile` is the baked size of one
    /// note in pixels ([`TILE`] in the game; smaller in tests).
    pub fn load(
        dir: &Path,
        roots: &[PathBuf],
        last: Option<&Path>,
        tile: u32,
    ) -> Result<SkinImages, String> {
        let chain = SkinChain::open(dir, roots, last)?;
        let metric = |k: &str| chain.metric_f32("NoteDisplay", k);
        let visible = |a: Option<Actor>| a.filter(|a| *a != Actor::Blank && !a.leaves().is_empty());

        // ---- taps
        let tap = visible(chain.element("Down", elements::TAP_NOTE))
            .ok_or("no Tap Note in the skin or its fallbacks")?;
        let scene = Scene::build(&tap, true).map_err(|e| format!("Tap Note: {e}"))?;
        let notes = scene.side_notes();
        let side = (tile as f32 * notes).round() as u32;
        let raster = Raster::new(&scene, side, 2, side as f32 / (notes * UNITS));
        let sx = metric("TapNoteNoteColorTextureCoordSpacingX").unwrap_or(0.0);
        let sy = metric("TapNoteNoteColorTextureCoordSpacingY").unwrap_or(0.0);
        let ax = metric("TapNoteAdditionTextureCoordOffsetX").unwrap_or(0.0);
        let ay = metric("TapNoteAdditionTextureCoordOffsetY").unwrap_or(0.0);
        let mut panels: Vec<[f32; 2]> = Vec::new();
        let mut tap_panel = [0usize; 9];
        for (q, slot) in tap_panel.iter_mut().enumerate() {
            let sh = [
                (ax + q as f32 * sx).rem_euclid(1.0),
                (ay + q as f32 * sy).rem_euclid(1.0),
            ];
            *slot = match panels
                .iter()
                .position(|p| (p[0] - sh[0]).abs() < 1e-4 && (p[1] - sh[1]).abs() < 1e-4)
            {
                Some(i) => i,
                None => {
                    panels.push(sh);
                    panels.len() - 1
                }
            };
        }
        let phases = if scene.animated() { TAP_PHASES } else { 1 };
        let n = (panels.len() * phases) as u32;
        let cols = n.min(16);
        let rows = n.div_ceil(cols);
        let mut taps = Image::new(cols * side, rows * side);
        let tsize = [taps.width, taps.height];
        let mut tap_uv = vec![Vec::with_capacity(phases); panels.len()];
        for (panel, sh) in panels.iter().enumerate() {
            for ph in 0..phases {
                let k = (panel * phases + ph) as u32;
                let (x, y) = ((k % cols) * side, (k / cols) * side);
                let p = ph as f32 / phases as f32;
                raster.render(
                    &scene.mats,
                    |m, _, _| {
                        let vel = scene.mats[m].velocity;
                        let a = scene.anims[m].at(p);
                        [sh[0] + vel[0] * p + a[0], sh[1] + vel[1] * p + a[1]]
                    },
                    &mut taps,
                    x,
                    y,
                );
                tap_uv[panel].push(UvRect::from_pixels(x, y, side, side, tsize));
            }
        }

        let mut parts = Parts::default();

        // ---- mine
        let mine_actor = visible(chain.element("Down", elements::TAP_MINE))
            .ok_or("no Tap Mine in the skin or its fallbacks")?;
        let mscene = Scene::build(&mine_actor, true).map_err(|e| format!("Tap Mine: {e}"))?;
        let mine_notes = mscene.side_notes();
        let mside = (tile as f32 * mine_notes).round() as u32;
        let mraster = Raster::new(&mscene, mside, 2, mside as f32 / (mine_notes * UNITS));
        let mphases = if mscene.animated() { MINE_PHASES } else { 1 };
        let mut mine_idx = Vec::new();
        for i in 0..mphases {
            let p = i as f32 / mphases as f32;
            let mut img = Image::new(mside, mside);
            mraster.render(
                &mscene.mats,
                |m, _, v| {
                    let vel = mscene.mats[m].velocity;
                    let a = mscene.anims[m].at(p);
                    // Only the lower half of a scrolling texture moves.
                    let k = if v >= 0.5 { p } else { 0.0 };
                    [vel[0] * k + a[0], vel[1] * k + a[1]]
                },
                &mut img,
                0,
                0,
            );
            mine_idx.push(parts.add(img, false));
        }
        let mine_spin = if mscene.bones {
            0.25
        } else {
            mscene.cmds.spin.map_or(0.0, |deg| deg / 360.0 * 0.5)
        };

        // ---- receptor
        let rec = visible(chain.element("Down", elements::RECEPTOR))
            .ok_or("no Receptor in the skin or its fallbacks")?;
        let leaves = rec.leaves();
        let base: Vec<Actor> = leaves
            .iter()
            .filter(|a| a.cmds().is_none_or(|c| !c.hidden))
            .map(|a| (*a).clone())
            .collect();
        if base.is_empty() {
            return Err("Receptor: nothing visible".into());
        }
        let beats: f32 = match base.as_slice() {
            [Actor::Sprite { frames, .. }] if !frames.is_empty() => {
                frames.iter().map(|f| f.1.max(0.0)).sum::<f32>().max(1e-3)
            }
            _ => 1.0,
        };
        let receptor = parts.anim(&Actor::Frame(base.clone()), tile, false, beats)?;
        let ramp = base[0].cmds().and_then(|c| c.ramp).map(|[lo, hi]| {
            let hi = hi.clamp(0.1, 1.0);
            [lo.max(0.55).min(hi), hi]
        });
        let base_tex = match &base[0] {
            Actor::Sprite { texture, .. } => Some(texture.clone()),
            _ => None,
        };
        let press = match leaves
            .iter()
            .find(|a| a.cmds().is_some_and(|c| c.hidden && (c.press || c.add)))
        {
            Some(Actor::Sprite { texture, .. }) if Some(texture) == base_tex.as_ref() => None,
            Some(a) => {
                let mut a = (*a).clone();
                if let Some(c) = a.cmds_mut() {
                    c.hidden = false;
                }
                Some(parts.still(&a, tile, false)?)
            }
            None => None,
        };

        // ---- explosions
        let tint = |section: &str, n: usize| -> Color {
            let mut c = Cmds::default();
            if let Some(t) = chain.metric(section, &format!("W{n}Command")) {
                smskin::parse_commands(t, &mut c);
            }
            c.diffuse
                .map_or(Color::WHITE, |d| Color::rgb(d[0], d[1], d[2]))
        };
        let mut cache: Vec<(Actor, Pending)> = Vec::new();
        let mut explosion = |kind: &str,
                             section: &str,
                             n: usize,
                             parts: &mut Parts|
         -> Result<Option<(Pending, Color)>, String> {
            let names = [
                format!("Tap Explosion {kind} W{n}"),
                format!("Tap Explosion {kind}"),
            ];
            let refs = [names[0].as_str(), names[1].as_str()];
            let Some((which, actor)) = chain.first_of("Down", &refs) else {
                return Ok(None);
            };
            if actor == Actor::Blank || actor.leaves().is_empty() {
                return Ok(None);
            }
            let color = if which == 0 {
                Color::WHITE
            } else {
                tint(section, n)
            };
            let p = match cache.iter().find(|(a, _)| *a == actor) {
                Some((_, p)) => *p,
                None => {
                    let p = parts.still(&actor, tile, false)?;
                    cache.push((actor, p));
                    p
                }
            };
            Ok(Some((p, color)))
        };
        let mut dim = [None; 5];
        let mut bright = [None; 5];
        for n in 1..=5 {
            dim[n - 1] = explosion("Dim", "GhostArrowDim", n, &mut parts)?;
            bright[n - 1] = explosion("Bright", "GhostArrowBright", n, &mut parts)?;
        }
        let hold_explosion = match visible(chain.element("Down", elements::HOLD_EXPLOSION)) {
            Some(a) => Some(parts.still(&a, tile, false)?),
            None => None,
        };

        // ---- holds and rolls
        let body = |names: [&str; 2], metric_name: &str, inset: bool, parts: &mut Parts| {
            let beats = metric(&format!("{metric_name}AnimationLength"))
                .filter(|b| *b > 0.0)
                .unwrap_or(1.0);
            let mut out: [Option<PendingAnim>; 2] = [None, None];
            for (i, name) in names.iter().enumerate() {
                if let Some(a) = visible(chain.element("Down", name)) {
                    match parts.anim(&a, tile, inset, beats) {
                        Ok(p) => out[i] = Some(p),
                        Err(e) => chain.warn(format!("{name}: {e}")),
                    }
                }
            }
            out
        };
        let hb = body(elements::HOLD_BODY, "HoldBody", true, &mut parts);
        let hc = body(elements::HOLD_CAP, "HoldBottomCap", false, &mut parts);
        let rb = body(elements::ROLL_BODY, "RollBody", true, &mut parts);
        let rc = body(elements::ROLL_CAP, "RollBottomCap", false, &mut parts);
        let pick = |own: &[Option<PendingAnim>; 2],
                    other: Option<&[Option<PendingAnim>; 2]>,
                    what: &str| {
            let get = |s: &[Option<PendingAnim>; 2]| -> Option<[PendingAnim; 2]> {
                let inactive = s[0].clone().or_else(|| s[1].clone())?;
                let active = s[1].clone().unwrap_or_else(|| inactive.clone());
                Some([inactive, active])
            };
            get(own)
                .or_else(|| other.and_then(get))
                .ok_or_else(|| format!("no {what} in the skin or its fallbacks"))
        };
        let hold_body = pick(&hb, None, "Hold Body")?;
        let hold_cap = pick(&hc, None, "Hold BottomCap")?;
        let roll_body = pick(&rb, Some(&hb), "Roll Body")?;
        let roll_cap = pick(&rc, Some(&hc), "Roll BottomCap")?;

        let (parts_img, uvs) = parts.finish()?;
        let part = |p: Pending| Part {
            uv: uvs[p.idx],
            size: p.size,
        };
        let anim = |a: &PendingAnim| Anim {
            frames: a.frames.iter().map(|p| part(*p)).collect(),
            seq: a.seq.clone(),
            beats: a.beats,
        };
        let anim2 = |a: &[PendingAnim; 2]| [anim(&a[0]), anim(&a[1])];
        let rotates_explosion = chain.rotates("Tap Explosion Dim W1", true)
            || chain.rotates("Tap Explosion Dim", false);
        let table = SkinTable {
            name: chain.name().to_string(),
            taps_texture: TextureId::ATLAS,
            parts_texture: TextureId::ATLAS,
            tap: tap_uv,
            tap_panel,
            tap_beats: metric("TapNoteAnimationLength")
                .filter(|b| *b > 0.0)
                .unwrap_or(1.0),
            tap_size: notes,
            mine: mine_idx.iter().map(|&i| uvs[i]).collect(),
            mine_size: mine_notes,
            mine_beats: metric("TapMineAnimationLength")
                .filter(|b| *b > 0.0)
                .unwrap_or(1.0),
            mine_spin,
            receptor: anim(&receptor),
            receptor_ramp: ramp,
            receptor_press: press.map(part),
            receptor_rotates: chain.rotates("Receptor", true),
            explosion_dim: dim.map(|e| e.map(|(p, c)| (part(p), c))),
            explosion_bright: bright.map(|e| e.map(|(p, c)| (part(p), c))),
            explosion_rotates: rotates_explosion,
            hold_explosion: hold_explosion.map(part),
            hold_explosion_rotates: chain.rotates("Hold Explosion", false),
            hold_body: anim2(&hold_body),
            hold_cap: anim2(&hold_cap),
            roll_body: anim2(&roll_body),
            roll_cap: anim2(&roll_cap),
            let_go: metric("HoldLetGoGrayPercent")
                .unwrap_or(0.25)
                .clamp(0.0, 1.0),
            warnings: chain.warnings.borrow().clone(),
        };
        Ok(SkinImages {
            taps,
            parts: parts_img,
            table,
        })
    }
}

/// The bundled skins folder in an assets dir: `<dir>/noteskins`.
pub fn bundled_root(assets: &Path) -> PathBuf {
    assets.join("noteskins")
}

/// Where the bundled Cyber skin is: `<dir>/noteskins/cyber`.
pub fn cyber_dir_in(assets: &Path) -> PathBuf {
    bundled_root(assets).join("cyber")
}

/// Tint for a dropped hold at `gray` (`HoldLetGoGrayPercent`).
pub fn let_go_color(gray: f32) -> Color {
    Color::rgb(gray, gray, gray)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_skin() -> PathBuf {
        cyber_dir_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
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
        assert_eq!(m.bones, 0);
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

    /// Cyber through the generic StepMania loader.
    #[test]
    fn bakes_cyber_through_the_generic_loader() {
        let imgs = SkinImages::load(&repo_skin(), &[], None, 64).unwrap();
        let t = &imgs.table;
        assert_eq!(t.name, "cyber");
        assert!(t.warnings.is_empty(), "{:?}", t.warnings);
        // 9 quantizations on 8 panels: 192nds wrap to the 4th panel.
        assert_eq!(t.tap.len(), 8);
        assert_eq!(t.tap[0].len(), TAP_PHASES);
        assert_eq!(t.tap_panel[8], t.tap_panel[0]);
        assert_eq!(t.tap_beats, 2.0);
        assert_eq!(t.tap_size, 1.0);
        let px = |uv: UvRect, fx: f32, fy: f32| {
            let x = ((uv.u0 + (uv.u1 - uv.u0) * fx) * imgs.taps.width as f32) as u32;
            let y = ((uv.v0 + (uv.v1 - uv.v0) * fy) * imgs.taps.height as f32) as u32;
            imgs.taps.pixel(x, y)
        };
        // A neon outline: the chevron's edge is solid, its inside only a
        // faint glow (the shell hides the scrolling fill), the corners are
        // clear; each panel has its own colour (4th red, 8th cyan).
        let red = px(t.tap[0][0], 0.5, 0.90);
        assert!(red[3] > 200 && red[0] > red[2], "{red:?}");
        let cyan = px(t.tap[1][0], 0.5, 0.90);
        assert!(cyan[3] > 200 && cyan[2] > cyan[0], "{cyan:?}");
        let inside = px(t.tap[0][0], 0.5, 0.80);
        assert!(inside[3] < 100, "hollow: {inside:?}");
        assert_eq!(px(t.tap[0][0], 0.02, 0.02)[3], 0);
        assert_eq!(t.tap_uv(Quant::Q192, 0.0), t.tap_uv(Quant::Q4, 0.0));
        // The fill scrolls: phases differ; the loop is 2 beats.
        assert_ne!(t.tap_uv(Quant::Q4, 0.0), t.tap_uv(Quant::Q4, 0.5));
        assert_eq!(t.tap_uv(Quant::Q4, 0.0), t.tap_uv(Quant::Q4, 2.0));
        // Mine: 16 phases, one turn per 4 beats.
        assert_eq!(t.mine.len(), MINE_PHASES);
        let (_, r) = t.mine_uv(2.0);
        assert!((r - std::f32::consts::PI).abs() < 1e-4);
        // Receptor: 4 frames, one per beat, pulsing.
        assert_eq!(t.receptor.frames.len(), 4);
        assert_eq!(t.receptor.frames[0].size, [1.0, 1.0]);
        assert_eq!(t.receptor.frame_at(2.5), 2);
        let (_, b0, f0) = t.receptor_at(3.0);
        let (_, b1, f1) = t.receptor_at(3.5);
        assert!(f0 > 0.99 && f1 == 0.0);
        assert!(b0 > 0.99 && (b1 - 0.55).abs() < 1e-4, "{b0} {b1}");
        assert!(t.receptor_press.is_none() && t.receptor_rotates);
        // Explosions: W1..W5 dim, bright W1 only; 106 px at 64 per note.
        for e in &t.explosion_dim {
            let (p, c) = e.unwrap();
            assert!((p.size[0] - 106.0 / 64.0).abs() < 1e-4);
            assert_eq!(c, Color::WHITE);
        }
        assert!(t.explosion_bright[0].is_some() && t.explosion_bright[1].is_none());
        assert_eq!(t.explosion(1, true), t.explosion_dim[1]);
        assert!(t.explosion_rotates && t.hold_explosion.is_some());
        // Bodies: 64x128 hold tiles, 64x256 roll tiles; the active roll
        // animates 4 frames (0,1,2,3,2,1) over 2 beats.
        assert_eq!(t.hold_body[0].frames[0].size, [1.0, 2.0]);
        assert_eq!(t.roll_body[0].frames[0].size, [1.0, 4.0]);
        assert_eq!(t.hold_cap[1].frames[0].size, [1.0, 0.5]);
        let ra = &t.roll_body[1];
        assert_eq!(ra.frames.len(), 4);
        assert_eq!(ra.beats, 2.0);
        assert_eq!(ra.frame_at(0.0), 0);
        assert_eq!(ra.frame_at(0.9), 1);
        assert_eq!(ra.frame_at(1.2), 3);
        assert_eq!(ra.frame_at(1.95), 1);
        assert_eq!(t.let_go, 0.25);
    }

    fn solid(w: u32, h: u32, frames: &[[u8; 4]], cols: u32) -> Image {
        let mut img = Image::new(w, h);
        let rows = (frames.len() as u32).div_ceil(cols);
        let (fw, fh) = (w / cols, h / rows);
        for y in 0..h {
            for x in 0..w {
                let f = ((y / fh) * cols + x / fw) as usize;
                let c = frames.get(f).copied().unwrap_or([0, 0, 0, 0]);
                let i = ((y * w + x) * 4) as usize;
                img.data[i..i + 4].copy_from_slice(&c);
            }
        }
        img
    }

    /// A made-up skin in StepMania's usual shapes: a quantized `_arrow 1x8`
    /// sprite sheet behind a Lua sprite, a two-layer receptor with a press
    /// overlay, a `.redir` explosion tinted by metrics, a Lua mine with logic
    /// (refused: the fallback skin's mine is used), rolls missing (holds
    /// used) and the hold explosion blanked.
    #[test]
    fn loads_a_stepmania_style_skin() {
        let root = tempfile::tempdir().unwrap();
        let dance = root.path().join("NoteSkins").join("dance");
        let skin = dance.join("fixture");
        let base = dance.join("fixturebase");
        std::fs::create_dir_all(&skin).unwrap();
        std::fs::create_dir_all(&base).unwrap();
        let w = |dir: &Path, name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        w(
            &skin,
            "metrics.ini",
            "[Global]\nFallbackNoteSkin=fixturebase\n[NoteDisplay]\nTapNoteNoteColorTextureCoordSpacingY=0.125\nTapNoteAnimationLength=1 // comment\n[GhostArrowDim]\nW2Command=finishtweening;diffuse,color(\"1,.5,1,1\");sleep,.1\n",
        );
        w(
            &skin,
            "NoteSkin.lua",
            "local ret = ... or {};\nret.Blank = { [\"Hold Explosion\"] = true, };\nret.PartsToRotate = { [\"Receptor\"] = true, [\"Tap Note\"] = true };\nreturn ret;\n",
        );
        let quant: Vec<[u8; 4]> = (0..8u8).map(|i| [30 * i, 255 - 30 * i, 40, 255]).collect();
        solid(16, 128, &quant, 1)
            .save_png(skin.join("_arrow 1x8 (res 64x512).png"))
            .unwrap();
        w(
            &skin,
            "Down Tap Note.lua",
            "local t = Def.Sprite {\n\tTexture=\"_arrow\";\n\tFrame0000=0;\n\tDelay0000=1;\n};\nreturn t;\n",
        );
        solid(32, 16, &[[200, 200, 200, 255], [90, 90, 90, 255]], 2)
            .save_png(skin.join("_down receptor 2x1 (res 128x64).png"))
            .unwrap();
        solid(8, 8, &[[255, 255, 255, 128]], 1)
            .save_png(skin.join("_flash (res 74x74).png"))
            .unwrap();
        w(
            &skin,
            "Down Receptor.lua",
            "local t = Def.ActorFrame {\n Def.Sprite { Texture=NOTESKIN:GetPath('_down','receptor'); Frame0000=0; Delay0000=1; Frame0001=1; Delay0001=1;\n  InitCommand=cmd(effectclock,\"beat\";diffuseramp;effectcolor1,.8,.8,.8,1;effectcolor2,1,1,1,1) };\n LoadActor(\"_flash\") .. { InitCommand=cmd(diffusealpha,0); PressCommand=cmd(diffusealpha,1) };\n};\nreturn t;",
        );
        solid(16, 16, &[[255, 255, 0, 255]], 1)
            .save_png(skin.join("_glow (res 96x96).png"))
            .unwrap();
        w(&skin, "Down Tap Explosion Dim.redir", "_glow\n");
        w(
            &skin,
            "Down Tap Mine.lua",
            "local function f() return 1 end\nreturn Def.Sprite { Texture=\"_glow\" };",
        );
        solid(8, 16, &[[0, 255, 0, 255]], 1)
            .save_png(skin.join("Down Hold Body Active.png"))
            .unwrap();
        solid(8, 16, &[[0, 128, 0, 255]], 1)
            .save_png(skin.join("Down Hold Body Inactive.png"))
            .unwrap();
        solid(8, 4, &[[0, 200, 0, 255]], 1)
            .save_png(skin.join("Down Hold BottomCap Inactive.png"))
            .unwrap();
        solid(64, 16, &[[255, 0, 0, 255]; 4], 4)
            .save_png(base.join("Down Tap Mine 4x1 (res 256x64).png"))
            .unwrap();

        let imgs = SkinImages::load(&skin, std::slice::from_ref(&dance), None, 16).unwrap();
        let t = &imgs.table;
        assert_eq!(t.name, "fixture");
        // Quantization by frame: 8 panels, still (one phase each).
        assert_eq!(t.tap.len(), 8);
        assert_eq!(t.tap[0].len(), 1);
        assert_eq!(t.tap_panel[8], 0);
        let centre = |uv: UvRect| {
            let x = ((uv.u0 + uv.u1) * 0.5 * imgs.taps.width as f32) as u32;
            let y = ((uv.v0 + uv.v1) * 0.5 * imgs.taps.height as f32) as u32;
            imgs.taps.pixel(x, y)
        };
        for q in [Quant::Q4, Quant::Q8, Quant::Q16, Quant::Q64] {
            let c = centre(t.tap_uv(q, 0.3));
            let want = quant[q.index()];
            assert!(
                c.iter()
                    .zip(want)
                    .all(|(a, b)| (*a as i32 - b as i32).abs() < 4),
                "{q:?}: {c:?} vs {want:?}"
            );
        }
        // Receptor: 2 frames of 64 units, ramp from .8, press overlay.
        assert_eq!(t.receptor.frames.len(), 2);
        assert_eq!(t.receptor.frames[0].size, [1.0, 1.0]);
        assert_eq!(t.receptor_ramp, Some([0.8, 1.0]));
        let press = t.receptor_press.unwrap();
        assert!((press.size[0] - 74.0 / 64.0).abs() < 1e-4);
        // One redirected explosion, W2 tinted from the metrics.
        let (p1, c1) = t.explosion_dim[0].unwrap();
        let (p2, c2) = t.explosion_dim[1].unwrap();
        assert_eq!(p1, p2);
        assert_eq!(p1.size, [1.5, 1.5]);
        assert_eq!(c1, Color::WHITE);
        assert_eq!(c2, Color::rgb(1.0, 0.5, 1.0));
        assert!(t.explosion_bright.iter().all(Option::is_none));
        assert!(t.hold_explosion.is_none());
        // The Lua mine was refused; the fallback skin's sprite is used.
        assert!(
            t.warnings.iter().any(|w| w.contains("logic")),
            "{:?}",
            t.warnings
        );
        assert_eq!(t.mine.len(), 1);
        assert_eq!(t.mine_spin, 0.0);
        // No roll parts: the hold's are used; caps: active <- inactive.
        assert_eq!(t.roll_body, t.hold_body);
        assert_eq!(t.hold_cap[0], t.hold_cap[1]);
        assert_ne!(t.hold_body[0], t.hold_body[1]);
        assert_eq!(t.hold_body[0].frames[0].size, [0.125, 0.25]);
    }

    /// Parts missing from a skin come from the last fallback (the bundled
    /// Cyber skin in the game).
    #[test]
    fn missing_parts_come_from_the_last_fallback() {
        let root = tempfile::tempdir().unwrap();
        let skin = root.path().join("tiny");
        std::fs::create_dir_all(&skin).unwrap();
        solid(64, 64, &[[255, 255, 255, 255]], 1)
            .save_png(skin.join("Down Tap Note (doubleres).png"))
            .unwrap();
        assert!(SkinImages::load(&skin, &[], None, 16).is_err());
        let imgs = SkinImages::load(&skin, &[], Some(&repo_skin()), 16).unwrap();
        let t = &imgs.table;
        assert_eq!(t.tap.len(), 1);
        assert_eq!(t.tap[0].len(), 1);
        assert_eq!(t.receptor.frames.len(), 4);
        assert_eq!(t.mine.len(), MINE_PHASES);
    }
}
