//! Song art for the wheel: finding a song's banner (logo), the row colour
//! taken from the banner's left edge, a readable text colour for it, and
//! per-chart step counts. All of it is computed once at scan time and kept in
//! the song cache (see `library.rs`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use stepcraft_chart::{Note, NoteKind};

/// Image extensions the game can load.
pub const IMAGE_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "bmp", "gif", "webp"];

/// Fraction of the banner's width (from the left) averaged for the row colour.
pub const LEFT_FRACTION: f32 = 0.2;

/// WCAG AA contrast for normal text.
pub const MIN_CONTRAST: f32 = 4.5;

/// Near-black text for light rows.
pub const DARK_TEXT: [u8; 3] = [0x0A, 0x0A, 0x0E];
pub const LIGHT_TEXT: [u8; 3] = [0xFF, 0xFF, 0xFF];

fn is_image(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

fn stem_lower(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Image files in `dir`, sorted by name.
fn images_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_image(p))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// StepMania-style banner fallback when the simfile names none: an image
/// whose name contains "banner", else one whose name contains "bn"
/// (`song-bn.png`, `bn.jpg`), else one shaped like a banner.
pub fn find_banner(dir: &Path) -> Option<PathBuf> {
    let imgs = images_in(dir);
    imgs.iter()
        .find(|p| stem_lower(p).contains("banner"))
        .or_else(|| imgs.iter().find(|p| stem_lower(p).contains("bn")))
        .or_else(|| imgs.iter().find(|p| is_banner_shaped(p)))
        .cloned()
}

/// True for an image shaped like a banner (2:1 to 4.5:1) whose name doesn't
/// say it is something else. Catches packs that name the banner after the
/// song ("Song.png" beside "Song-bg.png"), as ZIv contest downloads do.
fn is_banner_shaped(p: &Path) -> bool {
    let s = stem_lower(p);
    if ["bg", "background", "jacket", "cdtitle", "cd", "disc"]
        .iter()
        .any(|k| s.contains(k))
    {
        return false;
    }
    image::image_dimensions(p).is_ok_and(|(w, h)| {
        let a = w as f32 / h.max(1) as f32;
        (2.0..=4.5).contains(&a)
    })
}

/// A pack's own banner, StepMania style: an image in the pack folder (one
/// named "banner" or "bn" first, then one shaped like a banner, then any
/// image), else an image beside the folder named after it
/// (`Songs/My Pack.png`).
pub fn find_pack_banner(pack_dir: &Path) -> Option<PathBuf> {
    let imgs = images_in(pack_dir);
    imgs.iter()
        .find(|p| stem_lower(p).contains("banner"))
        .or_else(|| imgs.iter().find(|p| stem_lower(p).contains("bn")))
        .or_else(|| imgs.iter().find(|p| is_banner_shaped(p)))
        .or_else(|| imgs.first())
        .cloned()
        .or_else(|| {
            let name = pack_dir.file_name()?.to_string_lossy().to_lowercase();
            images_in(pack_dir.parent()?)
                .into_iter()
                .find(|p| stem_lower(p) == name)
        })
}

/// Jacket (square cover art) fallback: an image whose name contains "jacket".
pub fn find_jacket(dir: &Path) -> Option<PathBuf> {
    images_in(dir)
        .into_iter()
        .find(|p| stem_lower(p).contains("jacket"))
}

/// Background fallback when the simfile names none: an image whose name
/// contains "background" or "bg" and isn't the banner.
pub fn find_background(dir: &Path, banner: Option<&Path>) -> Option<PathBuf> {
    let imgs = images_in(dir);
    imgs.into_iter()
        .filter(|p| Some(p.as_path()) != banner)
        .find(|p| {
            let s = stem_lower(p);
            s.contains("background") || s.contains("bg")
        })
}

/// Average colour of the left `fraction` of an RGBA image, weighted by
/// alpha so fully transparent pixels are ignored. `None` if that part is
/// fully transparent.
pub fn left_average(img: &image::RgbaImage, fraction: f32) -> Option<[u8; 3]> {
    let (w, h) = img.dimensions();
    let cols = ((w as f32 * fraction).ceil() as u32).clamp(1, w.max(1));
    let mut sum = [0f64; 3];
    let mut weight = 0f64;
    for y in 0..h {
        for x in 0..cols.min(w) {
            let p = img.get_pixel(x, y).0;
            let a = f64::from(p[3]) / 255.0;
            if a <= 0.0 {
                continue;
            }
            for k in 0..3 {
                sum[k] += f64::from(p[k]) * a;
            }
            weight += a;
        }
    }
    (weight > 0.0).then(|| {
        [
            (sum[0] / weight).round() as u8,
            (sum[1] / weight).round() as u8,
            (sum[2] / weight).round() as u8,
        ]
    })
}

fn lin(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG relative luminance.
pub fn luminance(c: [u8; 3]) -> f32 {
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// WCAG contrast ratio (1..=21).
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn rgb_to_hsl(c: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = c.map(|v| f32::from(v) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    if (max - min).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let f = |n: f32| {
        let k = (n + h * 12.0).rem_euclid(12.0);
        let a = s * l.min(1.0 - l);
        let v = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    [f(0.0), f(8.0), f(4.0)]
}

/// Text colour for a row of colour `bg`: a complementary tint (opposite hue,
/// pushed light on dark rows and dark on light rows) when it reaches WCAG AA
/// 4.5:1, else white or near-black, whichever contrasts more.
pub fn text_color_for(bg: [u8; 3]) -> [u8; 3] {
    let (h, s, _) = rgb_to_hsl(bg);
    let dark_bg = contrast(bg, LIGHT_TEXT) >= contrast(bg, DARK_TEXT);
    if s > 0.15 {
        let tint = hsl_to_rgb(
            (h + 0.5).fract(),
            s.min(0.85),
            if dark_bg { 0.86 } else { 0.14 },
        );
        if contrast(bg, tint) >= MIN_CONTRAST {
            return tint;
        }
    }
    if dark_bg {
        LIGHT_TEXT
    } else {
        DARK_TEXT
    }
}

/// Row and text colours for a row whose banner averages `bg` on the left.
/// The text colour comes from [`text_color_for`]; in the rare mid-tone case
/// where even white or near-black misses 4.5:1, the row colour is nudged
/// darker (or lighter) just enough to pass.
pub fn row_colors(bg: [u8; 3]) -> ([u8; 3], [u8; 3]) {
    let mut row = bg;
    for _ in 0..64 {
        let text = text_color_for(row);
        if contrast(row, text) >= MIN_CONTRAST {
            return (row, text);
        }
        let darken = text == LIGHT_TEXT;
        row = row.map(|c| {
            if darken {
                (f32::from(c) * 0.94) as u8
            } else {
                (255.0 - (255.0 - f32::from(c)) * 0.94) as u8
            }
        });
    }
    (row, text_color_for(row))
}

/// Row and text colours from a banner file. `None` if it can't be read or is
/// fully transparent on the left.
pub fn banner_colors(path: &Path) -> Option<([u8; 3], [u8; 3])> {
    let img = image::open(path).ok()?;
    // A small copy is plenty for an average.
    let img = if img.width() > 256 {
        img.thumbnail(256, 256)
    } else {
        img
    };
    let bg = left_average(&img.to_rgba8(), LEFT_FRACTION)?;
    Some(row_colors(bg))
}

/// Step counts of one chart, shown on the wheel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepStats {
    /// Notes to step on: taps plus hold and roll heads.
    pub taps: u32,
    /// Rows with two or more notes at once.
    pub jumps: u32,
    pub holds: u32,
    pub mines: u32,
    /// Rows needing three or more panels at once (held holds count).
    pub hands: u32,
    pub rolls: u32,
    pub lifts: u32,
    pub fakes: u32,
}

impl StepStats {
    /// Counts `notes` (sorted by row, as the parser returns them).
    pub fn from_notes(notes: &[Note]) -> Self {
        let mut s = StepStats::default();
        // End rows of holds/rolls still held, per column.
        let mut held: Vec<(u8, i32)> = Vec::new();
        let mut i = 0;
        while i < notes.len() {
            let row = notes[i].row;
            let mut j = i;
            let mut heads = 0u32;
            while j < notes.len() && notes[j].row == row {
                let n = &notes[j];
                match n.kind {
                    NoteKind::Tap => {
                        s.taps += 1;
                        heads += 1;
                    }
                    NoteKind::Hold => {
                        s.taps += 1;
                        s.holds += 1;
                        heads += 1;
                    }
                    NoteKind::Roll => {
                        s.taps += 1;
                        s.rolls += 1;
                        heads += 1;
                    }
                    NoteKind::Lift => {
                        s.lifts += 1;
                        heads += 1;
                    }
                    NoteKind::Mine => s.mines += 1,
                    NoteKind::Fake => s.fakes += 1,
                }
                j += 1;
            }
            held.retain(|&(_, end)| end > row);
            let busy = heads
                + held
                    .iter()
                    .filter(|(c, _)| !notes[i..j].iter().any(|n| n.column == *c))
                    .count() as u32;
            if heads >= 2 {
                s.jumps += 1;
            }
            if heads > 0 && busy >= 3 {
                s.hands += 1;
            }
            for n in &notes[i..j] {
                if let (true, Some(end)) = (n.kind.has_tail(), n.end_row) {
                    held.push((n.column, end));
                }
            }
            i = j;
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_math() {
        assert!((contrast([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 0.01);
        assert!((contrast([10, 20, 30], [10, 20, 30]) - 1.0).abs() < 1e-4);
        // Every result passes AA.
        for bg in [
            [0, 0, 0],
            [255, 255, 255],
            [128, 128, 128],
            [236, 0, 140],
            [255, 220, 0],
            [0, 90, 200],
            [118, 118, 118],
            [20, 160, 80],
        ] {
            let (row, t) = row_colors(bg);
            assert!(contrast(row, t) >= MIN_CONTRAST, "{bg:?} -> {row:?} {t:?}");
            // Rows change only when they must, and only a little.
            let moved: i32 = (0..3)
                .map(|k| (i32::from(row[k]) - i32::from(bg[k])).abs())
                .sum();
            assert!(moved < 60, "{bg:?} -> {row:?}");
        }
        // Mid grey: neither white nor black reaches 4.5 on #777, so the row
        // is nudged.
        let (row, t) = row_colors([0x77, 0x77, 0x77]);
        assert!(contrast(row, t) >= MIN_CONTRAST);
        assert_eq!(text_color_for([250, 250, 250]), DARK_TEXT);
        assert_eq!(text_color_for([5, 5, 5]), LIGHT_TEXT);
        // A saturated dark blue gets a warm (complementary) light tint.
        let t = text_color_for([20, 40, 160]);
        assert!(t[0] > t[2], "{t:?}");
    }

    #[test]
    fn left_average_ignores_transparent() {
        let mut img = image::RgbaImage::from_pixel(100, 10, image::Rgba([0, 0, 255, 255]));
        for y in 0..10 {
            for x in 0..20 {
                img.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
            // Transparent pixels on the far left don't count.
            img.put_pixel(0, y, image::Rgba([0, 255, 0, 0]));
        }
        assert_eq!(left_average(&img, 0.2), Some([255, 0, 0]));
        let clear = image::RgbaImage::from_pixel(10, 10, image::Rgba([9, 9, 9, 0]));
        assert_eq!(left_average(&clear, 0.2), None);
    }

    #[test]
    fn banner_fallback_names() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        for f in ["bg.png", "song-bn.PNG", "notes.txt", "jacket.jpg"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        assert_eq!(find_banner(d).unwrap().file_name().unwrap(), "song-bn.PNG");
        std::fs::write(d.join("My Banner.jpg"), b"x").unwrap();
        assert_eq!(
            find_banner(d).unwrap().file_name().unwrap(),
            "My Banner.jpg"
        );
        let bn = find_banner(d);
        assert_eq!(
            find_background(d, bn.as_deref())
                .unwrap()
                .file_name()
                .unwrap(),
            "bg.png"
        );
        let empty = tempfile::tempdir().unwrap();
        assert!(find_banner(empty.path()).is_none());
    }

    #[test]
    fn step_stats() {
        let n = |row, column, kind, end_row| Note {
            row,
            column,
            kind,
            end_row,
        };
        let notes = vec![
            n(0, 0, NoteKind::Tap, None),
            n(0, 3, NoteKind::Tap, None), // jump
            n(48, 1, NoteKind::Hold, Some(192)),
            n(96, 0, NoteKind::Tap, None),
            n(96, 3, NoteKind::Tap, None), // jump + held hold = hand
            n(144, 2, NoteKind::Mine, None),
            n(240, 2, NoteKind::Roll, Some(300)),
            n(336, 0, NoteKind::Lift, None),
            n(384, 1, NoteKind::Fake, None),
        ];
        let s = StepStats::from_notes(&notes);
        assert_eq!(
            s,
            StepStats {
                taps: 6,
                jumps: 2,
                holds: 1,
                mines: 1,
                hands: 1,
                rolls: 1,
                lifts: 1,
                fakes: 1,
            }
        );
    }

    #[test]
    fn banner_found_by_shape() {
        let dir = std::env::temp_dir().join(format!("sc-bnshape-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        image::RgbaImage::new(256, 80)
            .save(dir.join("Song.png"))
            .unwrap();
        image::RgbaImage::new(160, 90)
            .save(dir.join("Song-bg.png"))
            .unwrap();
        image::RgbaImage::new(64, 64)
            .save(dir.join("Song-jacket.png"))
            .unwrap();
        assert_eq!(find_banner(&dir), Some(dir.join("Song.png")));
        assert_eq!(find_jacket(&dir), Some(dir.join("Song-jacket.png")));
        std::fs::remove_file(dir.join("Song.png")).unwrap();
        assert_eq!(find_banner(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pack_banner_in_folder_or_beside_it() {
        let root = std::env::temp_dir().join(format!("sc-packbn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pack = root.join("My Pack");
        std::fs::create_dir_all(pack.join("Song")).unwrap();
        assert_eq!(find_pack_banner(&pack), None);
        image::RgbaImage::new(30, 10)
            .save(root.join("my pack.png"))
            .unwrap();
        assert_eq!(find_pack_banner(&pack), Some(root.join("my pack.png")));
        image::RgbaImage::new(64, 64)
            .save(pack.join("cover.png"))
            .unwrap();
        assert_eq!(find_pack_banner(&pack), Some(pack.join("cover.png")));
        image::RgbaImage::new(256, 80)
            .save(pack.join("logo.png"))
            .unwrap();
        assert_eq!(find_pack_banner(&pack), Some(pack.join("logo.png")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
