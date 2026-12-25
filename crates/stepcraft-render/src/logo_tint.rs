//! Recolours the tone layer with a few colours taken from a picture (the
//! song wheel's visualizer in the highlighted logo's colours: docs/SPEC.md
//! "Backgrounds and visualizer").
//!
//! Each pixel picks one of [`SLOTS`] colours by its hue and where it is on
//! the screen, with narrow blends between neighbours, so the picture shows
//! the logo's separate colours and not their mix. A slot is a gradient (the
//! logo's darker to lighter shades of that colour) and the pixel's own
//! brightness says where on it. How bright the pixel is stays as it was.
//! `logo_color` in `sprite.wgsl` does the same on the GPU.

use std::f32::consts::TAU;

/// Colours round the hue circle. A logo with fewer repeats its larger ones.
pub const SLOTS: usize = 6;
/// Floats in [`LogoTint::uniform`].
pub(crate) const UNIFORM_LEN: usize = 4 + SLOTS * 8;

/// How much the place on the screen counts against the pixel's own hue, so
/// a one-colour preset still shows several of the logo's colours.
const PLACE: f32 = 1.0;
/// Turns of the colour circle across the screen and down it.
const ACROSS: [f32; 2] = [0.55, 0.4];
/// How narrow the blends between neighbouring colours are.
const SHARPNESS: f32 = 6.0;

/// One colour as a gradient, linear light, brightest channel 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shades {
    pub dark: [f32; 3],
    pub light: [f32; 3],
}

impl Shades {
    /// From any two linear colours; `None` when one is black.
    pub fn new(dark: [f32; 3], light: [f32; 3]) -> Option<Self> {
        let full = |c: [f32; 3]| {
            let top = c[0].max(c[1]).max(c[2]);
            (top > 1e-5).then(|| c.map(|v| (v / top).max(0.0)))
        };
        Some(Shades {
            dark: full(dark)?,
            light: full(light)?,
        })
    }

    fn lerp(self, to: Shades, t: f32) -> Shades {
        Shades {
            dark: mix(self.dark, to.dark, t),
            light: mix(self.light, to.light, t),
        }
    }
}

/// What [`crate::ToneMap::logo`] recolours the layer with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogoTint {
    pub slots: [Shades; SLOTS],
    /// 0: the picture's own colours, 1: only the logo's.
    pub strength: f32,
    /// Turns the colours round the screen, radians.
    pub phase: f32,
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

impl LogoTint {
    /// The slots part of the way to another logo's.
    pub fn blend_slots(a: &[Shades; SLOTS], b: &[Shades; SLOTS], t: f32) -> [Shades; SLOTS] {
        std::array::from_fn(|i| a[i].lerp(b[i], t))
    }

    /// Recolours a linear colour at `uv` (0..1 from the top left). `shade`
    /// (0..1) is where on the gradients to look: the brightest channel
    /// before the tone map, sRGB-encoded.
    pub fn apply(&self, rgb: [f32; 3], shade: f32, uv: [f32; 2]) -> [f32; 3] {
        let k = self.strength.clamp(0.0, 1.0);
        let top = rgb[0].max(rgb[1]).max(rgb[2]);
        if k <= 0.0 || top <= 0.0 {
            return rgb;
        }
        let n = rgb.map(|v| v / top);
        let turn = self.phase + TAU * (ACROSS[0] * uv[0] + ACROSS[1] * uv[1]);
        let v = [
            n[0] - 0.5 * (n[1] + n[2]) + PLACE * turn.cos(),
            0.866_025_4 * (n[1] - n[2]) + PLACE * turn.sin(),
        ];
        let len = v[0].hypot(v[1]).max(0.15);
        let s = shade.clamp(0.0, 1.0);
        let mut sum = [0.0f32; 3];
        let mut total = 0.0f32;
        for (i, slot) in self.slots.iter().enumerate() {
            let a = TAU * i as f32 / SLOTS as f32;
            let w = (SHARPNESS * (v[0] * a.cos() + v[1] * a.sin()) / len).exp();
            let c = mix(slot.dark, slot.light, s);
            for (total, v) in sum.iter_mut().zip(c) {
                *total += v * w;
            }
            total += w;
        }
        let c = sum.map(|v| v / total);
        // A pale logo over a deep blue preset would light up the screen
        // behind the list: take back half of what the new hue adds.
        let gain = (luma(n) / luma(c).max(1e-4)).sqrt().clamp(0.45, 1.0);
        mix(rgb, c.map(|v| v * top * gain), k)
    }

    /// For the shader: `[strength, phase, 0, 0]`, then each slot's dark and
    /// light end.
    pub(crate) fn uniform(&self) -> [f32; UNIFORM_LEN] {
        let mut out = [0.0; UNIFORM_LEN];
        out[0] = self.strength.clamp(0.0, 1.0);
        out[1] = self.phase;
        for (i, s) in self.slots.iter().enumerate() {
            out[4 + i * 8..7 + i * 8].copy_from_slice(&s.dark);
            out[8 + i * 8..11 + i * 8].copy_from_slice(&s.light);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shades(c: [f32; 3]) -> Shades {
        Shades::new(c, c).unwrap()
    }

    /// Half orange, half blue.
    fn two() -> LogoTint {
        let (o, b) = (shades([1.0, 0.3, 0.0]), shades([0.0, 0.2, 1.0]));
        LogoTint {
            slots: [o, o, o, b, b, b],
            strength: 1.0,
            phase: 0.0,
        }
    }

    #[test]
    fn zero_strength_and_black_are_untouched() {
        let t = LogoTint {
            strength: 0.0,
            ..two()
        };
        assert_eq!(t.apply([0.2, 0.7, 0.1], 0.5, [0.3, 0.3]), [0.2, 0.7, 0.1]);
        assert_eq!(two().apply([0.0; 3], 0.0, [0.3, 0.3]), [0.0; 3]);
    }

    #[test]
    fn one_grey_picture_shows_both_colours_apart() {
        let (mut orange, mut blue, mut mixed) = (0, 0, 0);
        for y in 0..20 {
            for x in 0..20 {
                let uv = [x as f32 / 19.0, y as f32 / 19.0];
                let c = two().apply([0.5; 3], 0.7, uv);
                if c[0] > 4.0 * c[2] {
                    orange += 1;
                } else if c[2] > 4.0 * c[0] {
                    blue += 1;
                } else {
                    mixed += 1;
                }
            }
        }
        assert!(orange > 80 && blue > 80, "{orange} orange, {blue} blue");
        assert!(mixed < 100, "{mixed} mixed");
    }

    #[test]
    fn never_brighter_than_before() {
        for rgb in [[0.8, 0.1, 0.0], [0.0, 0.0, 0.6], [0.4, 0.4, 0.4]] {
            for i in 0..10 {
                let c = two().apply(rgb, 0.5, [i as f32 / 9.0, 0.5]);
                let top = |c: [f32; 3]| c[0].max(c[1]).max(c[2]);
                assert!(top(c) <= top(rgb) + 1e-5, "{rgb:?} gave {c:?}");
            }
        }
    }

    #[test]
    fn black_is_no_colour() {
        assert_eq!(Shades::new([0.0; 3], [1.0; 3]), None);
    }
}
