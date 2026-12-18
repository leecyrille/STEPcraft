//! Song backgrounds with computed darkening.
//!
//! Instead of a flat dim (which looks washed out and faded), the background
//! brightness setting drives a tone map (docs/SPEC.md "Backgrounds and
//! visualizer", [`ToneMap`]): lower exposure, a steeper gamma, crushed
//! blacks, and a small saturation boost so colours stay rich as they get
//! darker. Still images get it once on the CPU when loaded; the live
//! visualizer (projectM or the line stand-in) gets the same curve every
//! frame from the renderer's tone layer.

use std::path::Path;

use anyhow::{Context, Result};
use stepcraft_render::Image;
pub use stepcraft_render::ToneMap;
pub(crate) use stepcraft_render::{linear_to_srgb, srgb_to_linear};

/// Largest side a background is kept at (it is drawn on a 1920x1080 canvas).
const MAX_SIDE: u32 = 1920;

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
