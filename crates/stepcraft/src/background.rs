//! Song backgrounds with computed darkening.
//!
//! Instead of a flat dim (which looks washed out and faded), the background
//! brightness setting drives a tone-map pass (docs/SPEC.md "Backgrounds and
//! visualizer"): lower exposure, a steeper gamma, crushed blacks, and a small
//! saturation boost so colours stay rich as they get darker. It runs once on
//! the CPU when the image is loaded.
//!
//! TODO(projectM): the visualizer will render into a texture each frame; move
//! this tone map into a shader post pass so it applies to both.

use std::path::Path;

use anyhow::{Context, Result};
use stepcraft_render::Image;

/// Largest side a background is kept at (it is drawn on a 1920x1080 canvas).
const MAX_SIDE: u32 = 1920;

pub(crate) fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Tone-map parameters for a brightness `b` (0 = black, 1 = untouched).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneMap {
    pub exposure: f32,
    pub gamma: f32,
    pub black: f32,
    pub saturation: f32,
}

impl ToneMap {
    pub fn for_brightness(b: f32) -> Self {
        let b = b.clamp(0.0, 1.0);
        let d = 1.0 - b;
        ToneMap {
            exposure: b * b.sqrt(), // b^1.5 in linear light
            gamma: 1.0 + 0.6 * d,
            black: 0.03 * d,
            saturation: 1.0 + 0.35 * d,
        }
    }

    /// Maps one linear-light RGB colour.
    pub fn apply_linear(&self, rgb: [f32; 3]) -> [f32; 3] {
        let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let crush = |c: f32| ((c - self.black).max(0.0) / (1.0 - self.black)).powf(self.gamma);
        let mut c = [crush(rgb[0]), crush(rgb[1]), crush(rgb[2])];
        let l = lum(c);
        for v in &mut c {
            *v = (l + (*v - l) * self.saturation).max(0.0) * self.exposure;
        }
        c
    }

    /// Maps 8-bit sRGB RGBA pixels in place (alpha untouched).
    pub fn apply_rgba8(&self, data: &mut [u8]) {
        if self.exposure >= 1.0 && self.black == 0.0 {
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

/// Loads an image file (PNG, JPEG, BMP, GIF, WebP), downscales it to fit
/// 1920 px, applies the darkening tone map and returns renderer-ready RGBA.
pub fn load(path: &Path, brightness: f32) -> Result<Image> {
    load_sized(path, brightness, MAX_SIDE)
}

/// Like [`load`] but fitting inside `max_side` pixels (the wheel's dark
/// backdrop doesn't need full resolution).
pub fn load_sized(path: &Path, brightness: f32, max_side: u32) -> Result<Image> {
    let img = image::open(path).with_context(|| format!("loading {}", path.display()))?;
    let img = if img.width() > max_side || img.height() > max_side {
        img.resize(max_side, max_side, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let mut rgba = img.to_rgba8();
    ToneMap::for_brightness(brightness).apply_rgba8(&mut rgba);
    let (width, height) = rgba.dimensions();
    let mut out = Image {
        width,
        height,
        data: rgba.into_raw(),
    };
    out.premultiply();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_brightness_is_identity_and_zero_is_black() {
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
    }
}
