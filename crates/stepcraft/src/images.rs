//! Images decoded off the main thread and an LRU texture cache, so the wheel
//! can show a banner on every row of a large library without stalls.
//!
//! [`ImageLoader`] runs a couple of worker threads over a job stack that the
//! wheel replaces every frame with what is on screen now (most important
//! last), so fast scrolling never builds a backlog of rows already gone.
//! [`TextureCache`] keeps the uploaded textures and frees the least recently
//! drawn ones past its capacity.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};

use anyhow::{Context, Result};
use stepcraft_render::{Image, Renderer, TextureId};

/// What to make of an image file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decode {
    /// Fit inside `max_w` x `max_h`, keeping the aspect ratio (never upscaled).
    Fit { max_w: u32, max_h: u32 },
    /// A background: fit inside `max_side` and darken with the tone map.
    Background { max_side: u32, brightness: f32 },
}

/// One decode job.
#[derive(Debug, Clone)]
pub struct Job<K> {
    pub key: K,
    pub path: PathBuf,
    pub decode: Decode,
}

struct Shared<K> {
    jobs: Mutex<Vec<Job<K>>>,
    wake: Condvar,
    stop: AtomicBool,
}

/// Decodes images on worker threads.
pub struct ImageLoader<K: Send + 'static> {
    shared: Arc<Shared<K>>,
    results: mpsc::Receiver<(K, Result<Image>)>,
}

/// Loads an image file and prepares it per `decode` (premultiplied RGBA).
pub fn decode_file(path: &std::path::Path, decode: Decode) -> Result<Image> {
    match decode {
        Decode::Background {
            max_side,
            brightness,
        } => crate::background::load_sized(path, brightness, max_side),
        Decode::Fit { max_w, max_h } => {
            let img = image::open(path).with_context(|| format!("loading {}", path.display()))?;
            let img = if img.width() > max_w || img.height() > max_h {
                img.resize(max_w, max_h, image::imageops::FilterType::Triangle)
            } else {
                img
            };
            let rgba = img.to_rgba8();
            let (width, height) = rgba.dimensions();
            let mut out = Image {
                width,
                height,
                data: rgba.into_raw(),
            };
            out.premultiply();
            Ok(out)
        }
    }
}

impl<K: Send + Clone + 'static> ImageLoader<K> {
    /// Starts `threads` workers (at least one).
    pub fn new(threads: usize) -> Self {
        let shared = Arc::new(Shared {
            jobs: Mutex::new(Vec::new()),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let (tx, results) = mpsc::channel();
        for i in 0..threads.max(1) {
            let shared = Arc::clone(&shared);
            let tx = tx.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("image-loader-{i}"))
                .spawn(move || loop {
                    let job = {
                        let mut jobs = shared.jobs.lock().expect("image job lock");
                        loop {
                            if shared.stop.load(Ordering::Relaxed) {
                                return;
                            }
                            if let Some(j) = jobs.pop() {
                                break j;
                            }
                            jobs = shared.wake.wait(jobs).expect("image job lock");
                        }
                    };
                    let res = decode_file(&job.path, job.decode);
                    if tx.send((job.key, res)).is_err() {
                        return;
                    }
                });
            if let Err(e) = spawned {
                log::warn!("image loader thread: {e}");
            }
        }
        ImageLoader { shared, results }
    }

    /// Replaces the pending jobs. The last job is decoded first.
    pub fn set_jobs(&self, jobs: Vec<Job<K>>) {
        let mut q = self.shared.jobs.lock().expect("image job lock");
        *q = jobs;
        drop(q);
        self.shared.wake.notify_all();
    }

    /// Finished images since the last call.
    pub fn finished(&self) -> Vec<(K, Result<Image>)> {
        self.results.try_iter().collect()
    }
}

impl<K: Send + 'static> Drop for ImageLoader<K> {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Ok(mut q) = self.shared.jobs.lock() {
            q.clear();
        }
        self.shared.wake.notify_all();
    }
}

struct Entry {
    texture: TextureId,
    size: [u32; 2],
    last_used: u64,
}

/// Uploaded textures by key, least recently used freed past `capacity`.
pub struct TextureCache<K> {
    entries: HashMap<K, Entry>,
    /// Keys whose image failed to load (not retried).
    failed: HashSet<K>,
    capacity: usize,
    tick: u64,
}

impl<K: Eq + Hash + Clone> TextureCache<K> {
    pub fn new(capacity: usize) -> Self {
        TextureCache {
            entries: HashMap::new(),
            failed: HashSet::new(),
            capacity: capacity.max(1),
            tick: 0,
        }
    }

    /// Call once per frame before drawing; entries touched this frame are
    /// never evicted.
    pub fn next_frame(&mut self) {
        self.tick += 1;
    }

    /// The texture and its size, marking it used.
    pub fn get(&mut self, key: &K) -> Option<(TextureId, [u32; 2])> {
        let tick = self.tick;
        self.entries.get_mut(key).map(|e| {
            e.last_used = tick;
            (e.texture, e.size)
        })
    }

    /// The texture and its size without marking it used (for drawing).
    pub fn peek(&self, key: &K) -> Option<(TextureId, [u32; 2])> {
        self.entries.get(key).map(|e| (e.texture, e.size))
    }

    /// True if loaded or known to fail: no need to request it.
    pub fn settled(&self, key: &K) -> bool {
        self.entries.contains_key(key) || self.failed.contains(key)
    }

    pub fn mark_failed(&mut self, key: K) {
        self.failed.insert(key);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Uploads `image` under `key`, then frees least recently used
    /// textures until within capacity.
    pub fn insert(&mut self, renderer: &mut Renderer, key: K, image: &Image) {
        let texture = renderer.create_texture(image);
        if let Some(old) = self.entries.insert(
            key,
            Entry {
                texture,
                size: [image.width, image.height],
                last_used: self.tick,
            },
        ) {
            renderer.free_texture(old.texture);
        }
        while self.entries.len() > self.capacity {
            let Some(victim) = self
                .entries
                .iter()
                .filter(|(_, e)| e.last_used < self.tick)
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(e) = self.entries.remove(&victim) {
                renderer.free_texture(e.texture);
            }
        }
    }

    /// Frees every texture.
    pub fn clear(&mut self, renderer: &mut Renderer) {
        for (_, e) in self.entries.drain() {
            renderer.free_texture(e.texture);
        }
        self.failed.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, Rgba, RgbaImage};

    /// 32x16: red left half, blue right half.
    fn halves() -> RgbaImage {
        RgbaImage::from_fn(32, 16, |x, _| {
            if x < 16 {
                Rgba([220, 30, 40, 255])
            } else {
                Rgba([30, 60, 220, 255])
            }
        })
    }

    fn fit() -> Decode {
        Decode::Fit {
            max_w: 1024,
            max_h: 300,
        }
    }

    /// Pixel (x, y) of a premultiplied opaque image.
    fn px(img: &Image, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * img.width + x) * 4) as usize;
        img.data[i..i + 4].try_into().unwrap()
    }

    fn near(a: [u8; 4], b: [u8; 3], tol: i32) -> bool {
        (0..3).all(|k| (i32::from(a[k]) - i32::from(b[k])).abs() <= tol)
    }

    #[test]
    fn lossless_webp_banner_is_found_and_decoded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song-banner.webp");
        let img = halves();
        let mut bytes = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)
            .write_image(img.as_raw(), 32, 16, image::ExtendedColorType::Rgba8)
            .unwrap();
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(crate::songart::find_banner(dir.path()), Some(path.clone()));
        let out = decode_file(&path, fit()).unwrap();
        assert_eq!((out.width, out.height), (32, 16));
        assert_eq!(px(&out, 2, 2), [220, 30, 40, 255]);
        assert_eq!(px(&out, 30, 10), [30, 60, 220, 255]);
        // Backgrounds load through the same decoder (darkened).
        let bg = crate::background::load(&path, 0.5).unwrap();
        assert_eq!((bg.width, bg.height), (32, 16));
    }

    #[test]
    fn lossy_webp_decodes() {
        // Made with libwebp (quality 80) from the same red / blue halves.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bg.webp");
        std::fs::write(&path, include_bytes!("../tests/fixtures/lossy.webp")).unwrap();
        let out = decode_file(&path, fit()).unwrap();
        assert_eq!((out.width, out.height), (32, 16));
        assert!(
            near(px(&out, 3, 8), [220, 30, 40], 24),
            "{:?}",
            px(&out, 3, 8)
        );
        assert!(
            near(px(&out, 28, 8), [30, 60, 220], 24),
            "{:?}",
            px(&out, 28, 8)
        );
    }

    #[test]
    fn jpeg_gif_and_bmp_decode() {
        let dir = tempfile::tempdir().unwrap();
        let img = image::DynamicImage::ImageRgba8(halves());
        for (name, fmt) in [
            ("a-bn.jpeg", image::ImageFormat::Jpeg),
            ("b.jpg", image::ImageFormat::Jpeg),
            ("c.gif", image::ImageFormat::Gif),
            ("d.bmp", image::ImageFormat::Bmp),
        ] {
            let path = dir.path().join(name);
            let rgb = image::DynamicImage::ImageRgb8(img.to_rgb8());
            let src = if fmt == image::ImageFormat::Jpeg {
                &rgb
            } else {
                &img
            };
            src.save_with_format(&path, fmt).unwrap();
            let out = decode_file(&path, fit()).unwrap();
            assert_eq!((out.width, out.height), (32, 16), "{name}");
            assert!(
                near(px(&out, 3, 8), [220, 30, 40], 40),
                "{name} {:?}",
                px(&out, 3, 8)
            );
        }
        // ".jpeg" counts as a banner image too.
        let found = crate::songart::find_banner(dir.path()).unwrap();
        assert_eq!(found.file_name().unwrap(), "a-bn.jpeg");
    }
}
