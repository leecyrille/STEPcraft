//! The background tone map (docs/SPEC.md "Backgrounds and visualizer").
//!
//! Instead of a flat dim (which looks washed out and faded), the background
//! brightness setting drives a tone map: lower exposure, a steeper gamma,
//! crushed blacks, and a small saturation boost so colours stay rich as
//! they get darker. The same curve runs on the CPU ([`ToneMap::apply_rgba8`],
//! for still images baked once at load) and on the GPU (`fs_tone` in
//! `sprite.wgsl`, for the tone layer: see [`crate::Frame::begin_tone_layer`]).

use crate::logo_tint::{LogoTint, UNIFORM_LEN};

/// sRGB transfer function, encoded to linear (0..1).
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB transfer function, linear to encoded (0..1, clamped).
pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Tone-map parameters (see [`ToneMap::for_brightness`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneMap {
    /// Linear-light gain applied last.
    pub exposure: f32,
    /// Power applied after the black crush (> 1 darkens shadows more).
    pub gamma: f32,
    /// Linear level mapped to black.
    pub black: f32,
    /// Chroma gain around luminance (1 = unchanged).
    pub saturation: f32,
    /// How far colours are turned into shades of [`ToneMap::RED`] (0-1). A
    /// pixel's strongest channel sets its shade, so blues and greens turn as
    /// bright a red as reds and whites do (a red multiply leaves them dark).
    pub red: f32,
    /// Recolours the picture with a logo's colours (before the red).
    pub logo: Option<LogoTint>,
}

impl ToneMap {
    /// The full-strength red of [`ToneMap::red`], in linear light.
    pub const RED: [f32; 3] = [1.0, 0.012, 0.018];

    /// Leaves colours unchanged.
    pub const IDENTITY: ToneMap = ToneMap {
        exposure: 1.0,
        gamma: 1.0,
        black: 0.0,
        saturation: 1.0,
        red: 0.0,
        logo: None,
    };

    /// Parameters for a brightness `b` (0 = black, 1 = untouched).
    pub fn for_brightness(b: f32) -> Self {
        let b = b.clamp(0.0, 1.0);
        let d = 1.0 - b;
        ToneMap {
            exposure: b * b.sqrt(), // b^1.5 in linear light
            gamma: 1.0 + 0.6 * d,
            black: 0.03 * d,
            saturation: 1.0 + 0.35 * d,
            red: 0.0,
            logo: None,
        }
    }

    /// True when the map changes nothing.
    pub fn is_identity(&self) -> bool {
        self.exposure >= 1.0
            && self.black == 0.0
            && self.gamma == 1.0
            && self.saturation == 1.0
            && self.red == 0.0
            && self.logo.is_none()
    }

    /// The parameters as the shader's uniform: `[exposure, gamma, black,
    /// saturation]`, then [`ToneMap::RED`] and how far to turn to it, then
    /// the logo's colours.
    pub fn uniform(&self) -> [f32; Self::UNIFORM_LEN] {
        let mut out = [0.0; Self::UNIFORM_LEN];
        out[..8].copy_from_slice(&[
            self.exposure.max(0.0),
            self.gamma.max(0.01),
            self.black.clamp(0.0, 0.99),
            self.saturation.max(0.0),
            Self::RED[0],
            Self::RED[1],
            Self::RED[2],
            self.red.clamp(0.0, 1.0),
        ]);
        if let Some(logo) = &self.logo {
            out[8..].copy_from_slice(&logo.uniform());
        }
        out
    }

    /// Floats in [`ToneMap::uniform`].
    pub const UNIFORM_LEN: usize = 8 + UNIFORM_LEN;

    /// Maps one linear-light RGB colour (with [`ToneMap::logo`]: as in the
    /// middle of the screen).
    pub fn apply_linear(&self, rgb: [f32; 3]) -> [f32; 3] {
        self.apply_linear_at(rgb, [0.5, 0.5])
    }

    /// Maps one linear-light RGB colour at `uv` (0..1 from the top left).
    pub fn apply_linear_at(&self, rgb: [f32; 3], uv: [f32; 2]) -> [f32; 3] {
        let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let crush = |c: f32| ((c - self.black).max(0.0) / (1.0 - self.black)).powf(self.gamma);
        let mut c = [crush(rgb[0]), crush(rgb[1]), crush(rgb[2])];
        let l = lum(c);
        for v in &mut c {
            *v = (l + (*v - l) * self.saturation).max(0.0) * self.exposure;
        }
        if let Some(logo) = &self.logo {
            let shade = linear_to_srgb(rgb[0].max(rgb[1]).max(rgb[2]));
            c = logo.apply(c, shade, uv);
        }
        let top = c[0].max(c[1]).max(c[2]);
        let k = self.red.clamp(0.0, 1.0);
        for (v, red) in c.iter_mut().zip(Self::RED) {
            *v += (top * red - *v) * k;
        }
        c
    }

    /// What the shader makes of a shape's premultiplied sRGB colour at `uv`,
    /// composited with `tint`.
    pub fn apply_premultiplied(&self, c: [f32; 4], uv: [f32; 2], tint: crate::Color) -> [f32; 4] {
        let a = c[3];
        if a <= 0.0001 {
            return [0.0; 4];
        }
        let lin = self.apply_linear_at([c[0], c[1], c[2]].map(|v| srgb_to_linear(v / a)), uv);
        let t = tint.premultiplied();
        let out = |k: usize| linear_to_srgb(lin[k].clamp(0.0, 1.0)) * a * t[k];
        [out(0), out(1), out(2), a * t[3]]
    }

    /// Maps one 8-bit sRGB colour (what the shader does per pixel).
    pub fn apply_srgb8(&self, rgb: [u8; 3]) -> [u8; 3] {
        let c = self.apply_linear(rgb.map(|v| srgb_to_linear(f32::from(v) / 255.0)));
        c.map(|v| (linear_to_srgb(v) * 255.0 + 0.5) as u8)
    }

    /// Maps 8-bit sRGB RGBA pixels (straight alpha) in place; alpha untouched.
    pub fn apply_rgba8(&self, data: &mut [u8]) {
        if self.exposure >= 1.0 && self.black == 0.0 && self.red == 0.0 && self.logo.is_none() {
            return;
        }
        // 256-entry decode table; encode with the exact curve.
        let lut: Vec<f32> = (0..256).map(|i| srgb_to_linear(i as f32 / 255.0)).collect();
        for px in data.chunks_exact_mut(4) {
            let c = self.apply_linear([
                lut[px[0] as usize],
                lut[px[1] as usize],
                lut[px[2] as usize],
            ]);
            for k in 0..3 {
                px[k] = (linear_to_srgb(c[k]) * 255.0 + 0.5) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_brightness_is_identity_and_zero_is_black() {
        assert!(ToneMap::for_brightness(1.0).is_identity());
        assert_eq!(ToneMap::for_brightness(1.0), ToneMap::IDENTITY);
        let mut px = vec![10, 128, 250, 255, 200, 30, 90, 128];
        let orig = px.clone();
        ToneMap::for_brightness(1.0).apply_rgba8(&mut px);
        assert_eq!(px, orig);
        ToneMap::for_brightness(0.0).apply_rgba8(&mut px);
        assert_eq!(px, vec![0, 0, 0, 255, 0, 0, 0, 128]);
    }

    #[test]
    fn darkening_keeps_colour_rich() {
        // A mid saturated red at 40% brightness: darker, but chroma ratio
        // (max/min channel) does not fall like a flat dim towards grey would.
        let tm = ToneMap::for_brightness(0.4);
        let c = tm.apply_linear([0.6, 0.15, 0.1]);
        assert!(c[0] < 0.6 * 0.5, "darker: {c:?}");
        assert!(c[0] / c[1].max(1e-6) > 0.6 / 0.15, "saturation kept: {c:?}");
        // Shadows are crushed harder than highlights.
        let dark = tm.apply_linear([0.05; 3])[0] / 0.05;
        let bright = tm.apply_linear([0.8; 3])[0] / 0.8;
        assert!(dark < bright);
        // Near-black goes fully black.
        assert_eq!(tm.apply_srgb8([12, 12, 12]), [0, 0, 0]);
    }

    #[test]
    fn uniform_is_clamped() {
        let tm = ToneMap {
            exposure: -1.0,
            gamma: 0.0,
            black: 2.0,
            saturation: -3.0,
            red: 4.0,
            logo: None,
        };
        let [r, g, b] = ToneMap::RED;
        assert_eq!(tm.uniform()[..8], [0.0, 0.01, 0.99, 0.0, r, g, b, 1.0]);
    }

    #[test]
    fn red_turns_every_colour_the_same_bright_red() {
        let tm = ToneMap {
            red: 1.0,
            ..ToneMap::IDENTITY
        };
        assert!(!tm.is_identity());
        let red = tm.apply_srgb8([255, 0, 0]);
        assert!(red[0] == 255 && red[1] < 40 && red[2] < 40, "{red:?}");
        for c in [[0, 0, 255], [0, 255, 0], [255, 255, 255]] {
            assert_eq!(tm.apply_srgb8(c), red, "{c:?}");
        }
        assert_eq!(tm.apply_srgb8([0, 0, 0]), [0, 0, 0]);
    }
}
