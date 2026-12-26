//! Training mode's pictures: the stage behind everything and the pad with a
//! pair of feet on it (`scene.wgsl`). They are drawn on the GPU from these
//! few numbers.

use bytemuck::{Pod, Zeroable};

/// Which picture [`crate::Frame::scene`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenePart {
    /// Sun, hills, grid floor and lights. Opaque.
    Stage,
    /// The dance pad (or the arrow keys) and the feet, on nothing.
    Pad,
}

/// What the pictures show this frame. Arrows are left, down, up, right.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Scene {
    /// Seconds (for slow movement).
    pub time: f32,
    pub beat: f32,
    /// How much is going on, 0-1.
    pub intensity: f32,
    /// How built up the stage is, 0-1.
    pub grown: f32,
    /// Kick, snare, bass and lead, 0-1 each.
    pub layers: [f32; 4],
    pub color_a: [f32; 3],
    /// The sun: 0 is below the horizon, 1 is up.
    pub sun: f32,
    pub color_b: [f32; 3],
    /// How far along the floor, in grid lines.
    pub travel: f32,
    pub color_c: [f32; 3],
    /// Beams and lasers, 0-1.
    pub drop: f32,
    /// A clean run, 0-1.
    pub hit: f32,
    /// A rough patch, 0-1.
    pub trouble: f32,
    /// Lean of the picture, radians.
    pub roll: f32,
    /// Darkens everything, 0-1.
    pub night: f32,
    /// Arrows held down.
    pub press: [f32; 4],
    /// How near the next step on each arrow is, 0-1.
    pub aim: [f32; 4],
    /// Light left from a hit.
    pub burst: [f32; 4],
    /// A bomb is on its way there.
    pub bomb: [f32; 4],
    /// Feet: across and forward in arrows from the middle, height, turn.
    pub left: [f32; 4],
    pub right: [f32; 4],
    /// Their colour and how visible they are.
    pub left_color: [f32; 4],
    pub right_color: [f32; 4],
    /// 1: arrow keys instead of a pad.
    pub keys: f32,
    pub ring: f32,
    /// Moves the camera forward.
    pub tilt: f32,
    /// Marks the middle as the wrong place to wait, 0-1.
    pub wrong: f32,
}

impl Default for Scene {
    fn default() -> Self {
        let mut s = Scene::zeroed();
        s.color_a = [1.0, 0.18, 0.55];
        s.color_b = [0.45, 0.16, 0.95];
        s.color_c = [0.10, 0.85, 1.0];
        s.intensity = 0.4;
        s.sun = 0.6;
        s.ring = 1.0;
        s.left = [-1.0, 0.0, 0.0, 0.0];
        s.right = [1.0, 0.0, 0.0, 0.0];
        s
    }
}
