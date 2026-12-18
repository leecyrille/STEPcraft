//! Sprites, the GPU instance format and the batched draw list.

use bytemuck::{Pod, Zeroable};

use crate::color::Color;
use crate::math::UvRect;

/// Handle of a GPU texture. [`TextureId::ATLAS`] holds the built-in shapes and glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureId(pub(crate) u32);

impl TextureId {
    /// The shared atlas (shapes + glyph cache).
    pub const ATLAS: TextureId = TextureId(0);
}

/// How a sprite combines with what is behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blend {
    /// Normal (premultiplied) alpha blending.
    #[default]
    Alpha,
    /// Additive (glows, flashes). Uses the same pipeline: premultiplied colour with zero alpha.
    Additive,
}

/// A textured, tinted, rotated quad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    /// Texture to sample.
    pub texture: TextureId,
    /// Region of the texture.
    pub uv: UvRect,
    /// Centre in canvas pixels.
    pub center: [f32; 2],
    /// Width and height in canvas pixels.
    pub size: [f32; 2],
    /// Clockwise rotation in radians (y is down).
    pub rotation: f32,
    /// Tint (multiplies the texture).
    pub color: Color,
    /// Blend mode.
    pub blend: Blend,
}

impl Sprite {
    /// An untinted, unrotated sprite of a whole texture.
    pub fn new(texture: TextureId, center: [f32; 2], size: [f32; 2]) -> Self {
        Self {
            texture,
            uv: UvRect::FULL,
            center,
            size,
            rotation: 0.0,
            color: Color::WHITE,
            blend: Blend::Alpha,
        }
    }
}

/// One quad as uploaded to the GPU (per-instance vertex data).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Instance {
    /// Centre, canvas pixels.
    pub pos: [f32; 2],
    /// Size, canvas pixels.
    pub size: [f32; 2],
    /// `u0, v0, u1, v1`.
    pub uv: [f32; 4],
    /// Premultiplied tint.
    pub color: [f32; 4],
    /// `cos, sin` of the rotation.
    pub rot: [f32; 2],
}

impl Instance {
    /// Build from parts.
    #[inline]
    pub fn new(
        center: [f32; 2],
        size: [f32; 2],
        rotation: f32,
        uv: UvRect,
        color: Color,
        blend: Blend,
    ) -> Self {
        let mut c = color.premultiplied();
        if blend == Blend::Additive {
            c[3] = 0.0;
        }
        let (s, co) = if rotation == 0.0 {
            (0.0, 1.0)
        } else {
            rotation.sin_cos()
        };
        Self {
            pos: center,
            size,
            uv: [uv.u0, uv.v0, uv.u1, uv.v1],
            color: c,
            rot: [co, s],
        }
    }

    /// The four corners in canvas space (for tests and hit-testing).
    pub fn corners(&self) -> [[f32; 2]; 4] {
        let [c, s] = self.rot;
        let mut out = [[0.0; 2]; 4];
        for (i, (dx, dy)) in [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)]
            .into_iter()
            .enumerate()
        {
            let (lx, ly) = (dx * self.size[0], dy * self.size[1]);
            out[i] = [self.pos[0] + lx * c - ly * s, self.pos[1] + lx * s + ly * c];
        }
        out
    }
}

/// A contiguous run of instances sharing one texture (one draw call).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Batch {
    /// Texture bound for the run.
    pub texture: TextureId,
    /// First instance.
    pub start: u32,
    /// One past the last instance.
    pub end: u32,
    /// Where the run is drawn.
    pub kind: BatchKind,
}

/// Where a [`Batch`] is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BatchKind {
    /// Straight onto the frame.
    #[default]
    Main,
    /// Into the tone layer (an offscreen canvas composited later).
    Layer,
    /// The tone layer composited onto the frame through the tone map
    /// (one canvas-sized quad; `texture` is unused).
    Composite,
}

/// Instances in painter's order, split into batches when the texture changes.
/// Buffers are reused frame to frame (no per-frame allocation once warmed up).
#[derive(Clone, Debug, Default)]
pub struct DrawList {
    /// All instances.
    pub instances: Vec<Instance>,
    /// Draw calls.
    pub batches: Vec<Batch>,
    /// Instances pushed now go into the tone layer.
    in_layer: bool,
}

impl DrawList {
    /// Forget everything (keeps capacity).
    pub fn clear(&mut self) {
        self.instances.clear();
        self.batches.clear();
        self.in_layer = false;
    }

    /// Append one instance.
    #[inline]
    pub fn push(&mut self, texture: TextureId, inst: Instance) {
        let i = self.instances.len() as u32;
        self.instances.push(inst);
        let kind = if self.in_layer {
            BatchKind::Layer
        } else {
            BatchKind::Main
        };
        match self.batches.last_mut() {
            Some(b) if b.texture == texture && b.end == i && b.kind == kind => b.end = i + 1,
            _ => self.batches.push(Batch {
                texture,
                start: i,
                end: i + 1,
                kind,
            }),
        }
    }

    /// Following instances go into the tone layer, until [`end_layer`](Self::end_layer).
    pub fn begin_layer(&mut self) {
        self.in_layer = true;
    }

    /// Back to the frame: composites the layer here as `quad` (a canvas-sized
    /// instance). Does nothing unless a layer was begun.
    pub fn end_layer(&mut self, quad: Instance) {
        if !std::mem::take(&mut self.in_layer) {
            return;
        }
        let i = self.instances.len() as u32;
        self.instances.push(quad);
        self.batches.push(Batch {
            texture: TextureId::ATLAS,
            start: i,
            end: i + 1,
            kind: BatchKind::Composite,
        });
    }

    /// True while instances go into the tone layer.
    pub fn in_layer(&self) -> bool {
        self.in_layer
    }

    /// Append a sprite.
    #[inline]
    pub fn sprite(&mut self, s: &Sprite) {
        self.push(
            s.texture,
            Instance::new(s.center, s.size, s.rotation, s.uv, s.color, s.blend),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batches_split_only_on_texture_change() {
        let mut dl = DrawList::default();
        let a = TextureId::ATLAS;
        let b = TextureId(3);
        for _ in 0..100 {
            dl.push(a, Instance::default());
        }
        dl.push(b, Instance::default());
        dl.push(a, Instance::default());
        assert_eq!(dl.batches.len(), 3);
        assert_eq!(
            dl.batches[0],
            Batch {
                texture: a,
                start: 0,
                end: 100,
                kind: BatchKind::Main,
            }
        );
        assert_eq!(
            dl.batches[2],
            Batch {
                texture: a,
                start: 101,
                end: 102,
                kind: BatchKind::Main,
            }
        );
        let cap = dl.instances.capacity();
        dl.clear();
        assert!(dl.instances.is_empty() && dl.instances.capacity() == cap);
    }

    #[test]
    fn layer_batches_split_and_composite() {
        let mut dl = DrawList::default();
        let a = TextureId::ATLAS;
        dl.push(a, Instance::default());
        dl.begin_layer();
        dl.push(a, Instance::default());
        dl.push(a, Instance::default());
        dl.end_layer(Instance::default());
        dl.push(a, Instance::default());
        let kinds: Vec<_> = dl
            .batches
            .iter()
            .map(|b| (b.kind, b.end - b.start))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (BatchKind::Main, 1),
                (BatchKind::Layer, 2),
                (BatchKind::Composite, 1),
                (BatchKind::Main, 1),
            ]
        );
        // end_layer without begin_layer adds nothing.
        dl.end_layer(Instance::default());
        assert_eq!(dl.batches.len(), 4);
        dl.begin_layer();
        dl.clear();
        assert!(!dl.in_layer());
    }

    #[test]
    fn rotation_and_additive() {
        let inst = Instance::new(
            [10.0, 10.0],
            [4.0, 2.0],
            std::f32::consts::FRAC_PI_2,
            UvRect::FULL,
            Color::rgba(1.0, 0.0, 0.0, 0.5),
            Blend::Additive,
        );
        assert_eq!(inst.color, [0.5, 0.0, 0.0, 0.0]);
        let c = inst.corners();
        // Rotated 90° clockwise: the top-left corner moves to the top-right.
        assert!(
            (c[0][0] - 11.0).abs() < 1e-5 && (c[0][1] - 8.0).abs() < 1e-5,
            "{:?}",
            c[0]
        );
    }

    #[test]
    fn instance_layout_is_tight() {
        assert_eq!(std::mem::size_of::<Instance>(), 56);
    }
}
