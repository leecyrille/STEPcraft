//! The StepStream logo (`brand/out/StepStream-logo.png`, the DesignCraft
//! export: pink rounded frame, arrows, "STEP" and the pink script "stream"),
//! found at runtime like the fonts ([`crate::assets::find_image`]).
//!
//! The PNG is about 2000 px wide and is shown at 100-200 px tall, so it is
//! uploaded with a full mip chain made on the CPU with a Lanczos filter (in
//! premultiplied alpha, so the transparent corners don't fringe) and drawn
//! trilinearly: crisp at any size and window resolution.
//!
//! The window and shortcut icon is the separate app icon
//! (`brand/out/icons/StepStream-icon-1024.png`, [`find_icon`]); the logo
//! centred on a transparent square stands in when it is missing.

use std::path::Path;

use anyhow::{Context, Result};
use image::imageops::FilterType;
use image::RgbaImage;
use stepcraft_render::{mip_count, mip_size, Image, Renderer, TextureId};

/// The logo uploaded with its mip levels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Logo {
    pub texture: TextureId,
    /// Pixel size of the full-size image (its aspect ratio).
    pub size: [u32; 2],
}

impl Logo {
    /// Height for drawing it `width` wide.
    pub fn height_for(&self, width: f32) -> f32 {
        width * self.size[1] as f32 / self.size[0].max(1) as f32
    }
}

/// Reads the logo PNG (straight RGBA).
pub fn read(path: &Path) -> Result<RgbaImage> {
    Ok(image::open(path)
        .with_context(|| format!("loading {}", path.display()))?
        .to_rgba8())
}

/// The installed logo, if found and readable (a warning is logged if not).
pub fn find() -> Option<RgbaImage> {
    let Some(path) = crate::assets::find_image(crate::assets::LOGO_IMAGE) else {
        log::warn!(
            "logo {} not found next to the game or in brand/out",
            crate::assets::LOGO_IMAGE
        );
        return None;
    };
    read(&path).map_err(|e| log::warn!("logo: {e:#}")).ok()
}

/// The app icon (`brand/out/icons/StepStream-icon-1024.png`) as a straight
/// RGBA `size` x `size` square, else the logo on a transparent square, else
/// `None` (a warning is logged).
pub fn find_icon(size: u32) -> Option<RgbaImage> {
    let icon = crate::assets::find_image(crate::assets::ICON_IMAGE)
        .and_then(|p| read(&p).map_err(|e| log::warn!("icon: {e:#}")).ok());
    match icon {
        Some(img) => Some(square_icon(&img, size)),
        None => {
            log::warn!(
                "icon {} not found next to the game or in brand/out; using the logo",
                crate::assets::ICON_IMAGE
            );
            find().map(|l| square_icon(&l, size))
        }
    }
}

fn premultiplied(img: &RgbaImage) -> RgbaImage {
    let mut out = img.clone();
    for p in out.pixels_mut() {
        let a = u16::from(p[3]);
        for c in &mut p.0[..3] {
            *c = ((u16::from(*c) * a + 127) / 255) as u8;
        }
    }
    out
}

/// Every mip level of `img` down to 1x1, premultiplied: level 0 as is, the
/// others resampled from it with Lanczos3 (no colour above its alpha).
pub fn mip_chain(img: &RgbaImage) -> Vec<Image> {
    let base = premultiplied(img);
    let size = [base.width(), base.height()];
    (0..mip_count(size))
        .map(|level| {
            let [w, h] = mip_size(size, level);
            let mut l = if level == 0 {
                base.clone()
            } else {
                image::imageops::resize(&base, w, h, FilterType::Lanczos3)
            };
            for p in l.pixels_mut() {
                let a = p[3];
                for c in &mut p.0[..3] {
                    *c = (*c).min(a);
                }
            }
            Image {
                width: w,
                height: h,
                data: l.into_raw(),
            }
        })
        .collect()
}

/// Uploads the logo with its mip chain.
pub fn upload(r: &mut Renderer, img: &RgbaImage) -> Logo {
    Logo {
        texture: r.create_texture_mipmapped(&mip_chain(img)),
        size: [img.width(), img.height()],
    }
}

/// The logo centred on a transparent `size` x `size` square (straight
/// RGBA), for the window and shortcut icons.
pub fn square_icon(img: &RgbaImage, size: u32) -> RgbaImage {
    let (w, h) = (img.width().max(1), img.height().max(1));
    let k = size as f32 / w.max(h) as f32;
    let (sw, sh) = (
        ((w as f32 * k).round() as u32).clamp(1, size),
        ((h as f32 * k).round() as u32).clamp(1, size),
    );
    // Resample premultiplied, then back to straight alpha.
    let small = image::imageops::resize(&premultiplied(img), sw, sh, FilterType::Lanczos3);
    let mut out = RgbaImage::new(size, size);
    image::imageops::overlay(
        &mut out,
        &small,
        i64::from((size - sw) / 2),
        i64::from((size - sh) / 2),
    );
    for p in out.pixels_mut() {
        let a = u16::from(p[3]);
        for c in &mut p.0[..3] {
            if let Some(v) = (u16::from(*c) * 255 + a / 2).checked_div(a) {
                *c = v.min(255) as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_real_logo_is_installed() {
        let img = find().expect("brand/out/StepStream-logo.png");
        assert_eq!(img.dimensions(), (1987, 992));
        // Pink frame on the left edge, ink inside, clear corner.
        assert_eq!(img.get_pixel(5, 496).0, [236, 0, 140, 255]);
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        let ink = img.get_pixel(100, 900).0;
        assert!(ink[0] < 40 && ink[3] == 255, "{ink:?}");
    }

    #[test]
    fn the_real_icon_is_installed() {
        let icon = find_icon(256).expect("brand/out/icons/StepStream-icon-1024.png");
        assert_eq!(icon.dimensions(), (256, 256));
        // Pink border at the left edge's middle, dark inside, rounded
        // (clear) corner.
        let edge = icon.get_pixel(2, 128).0;
        assert!(edge[0] > 200 && edge[1] < 40 && edge[3] == 255, "{edge:?}");
        let inside = icon.get_pixel(20, 128).0;
        assert!(inside[0] < 50 && inside[3] == 255, "{inside:?}");
        assert!(icon.get_pixel(0, 0)[3] < 32);
    }

    #[test]
    fn mip_chain_halves_down_to_one_pixel() {
        let mut img = RgbaImage::new(40, 10);
        for (x, _, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba(if x < 20 {
                [255, 0, 128, 255]
            } else {
                [255, 255, 255, 0]
            });
        }
        let chain = mip_chain(&img);
        let sizes: Vec<[u32; 2]> = chain.iter().map(|l| [l.width, l.height]).collect();
        assert_eq!(sizes, [[40, 10], [20, 5], [10, 2], [5, 1], [2, 1], [1, 1]]);
        for l in &chain {
            assert_eq!(l.data.len(), (l.width * l.height * 4) as usize);
            // Premultiplied: never more colour than alpha (no white fringe
            // from the clear half).
            assert!(l.data.chunks(4).all(|p| p[0] <= p[3] && p[1] <= p[3]));
        }
        // Level 2 (10 px): the left pixels are the pink, the right clear.
        let l = &chain[2];
        assert_eq!(&l.data[..4], &[255, 0, 128, 255]);
        assert_eq!(l.data[(9 * 4 + 3) as usize], 0);
    }

    #[test]
    fn square_icon_letterboxes() {
        let img = RgbaImage::from_pixel(200, 100, image::Rgba([236, 0, 140, 255]));
        let icon = square_icon(&img, 64);
        assert_eq!(icon.dimensions(), (64, 64));
        assert_eq!(icon.get_pixel(32, 2)[3], 0, "transparent band above");
        assert_eq!(icon.get_pixel(32, 32).0, [236, 0, 140, 255]);
    }
}
