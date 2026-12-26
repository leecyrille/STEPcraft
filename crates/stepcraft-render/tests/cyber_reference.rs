//! The bundled Cyber note skin against a screenshot of the real thing
//! (`tests/data/cyber-reference.png`: ITGmania's Cyber receptors for Left,
//! Down, Up, Right on top, 4th / 8th / 12th / 16th taps below, 96 px per
//! arrow on a transparent background).
//!
//! The sheet is drawn by the game's renderer over white and over black and
//! compared with the reference composited the same way, so both colour and
//! transparency count. Skips (passes) when the machine has no GPU adapter.
//!
//! Set `STEPCRAFT_SCREENSHOT_DIR` to also write `cyber-compare.png`
//! (reference | StepStream, on white and on black, 3x).

use std::path::Path;

use stepcraft_render::*;

const CELL: f32 = 96.0;

/// Opaque RGB pixels, row-major.
type Pixels = Vec<[f32; 3]>;

fn reference() -> Image {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/cyber-reference.png"
    ))
    .unwrap();
    Image::from_png(&bytes).unwrap()
}

/// The sheet drawn over `bg` (opaque RGBA8 screenshot).
fn render(r: &mut Renderer, skin: NoteSkin, bg: Color) -> Image {
    r.request_screenshot();
    let mut frame = r.begin_frame();
    frame.rect(Rect::new(0.0, 0.0, 4.0 * CELL, 2.0 * CELL), bg);
    let lanes: Vec<LaneView> = (0..4)
        .map(|i| LaneView::new((i as f32 + 0.5) * CELL, dance_rotation(i)))
        .collect();
    let notes: Vec<NoteView> = [Quant::Q4, Quant::Q8, Quant::Q12, Quant::Q16]
        .iter()
        .enumerate()
        .map(|(i, q)| NoteView::tap(i as u8, 1.5 * CELL, *q))
        .collect();
    frame.notefield(&NotefieldView {
        lanes: &lanes,
        receptor_y: 0.5 * CELL,
        note_size: CELL,
        notes: &notes,
        beat_pulse: 0.0,
        beat: 0.0,
        alpha: 1.0,
        skin,
        accent: Color::hex(0xEC008C),
        hold_path: &[],
    });
    frame.end().unwrap();
    r.take_screenshot().expect("screenshot")
}

/// `img` (premultiplied) over an opaque `bg`.
fn over(img: &Image, bg: [u8; 3]) -> Pixels {
    (0..img.height)
        .flat_map(|y| (0..img.width).map(move |x| (x, y)))
        .map(|(x, y)| {
            let p = img.pixel(x, y);
            let a = f32::from(p[3]) / 255.0;
            std::array::from_fn(|i| f32::from(p[i]) + f32::from(bg[i]) * (1.0 - a))
        })
        .collect()
}

fn opaque(img: &Image) -> Pixels {
    (0..img.height)
        .flat_map(|y| (0..img.width).map(move |x| (x, y)))
        .map(|(x, y)| {
            let p = img.pixel(x, y);
            [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])]
        })
        .collect()
}

/// Mean absolute difference (0..255) per 96 px cell, row-major.
fn cell_errors(a: &[[f32; 3]], b: &[[f32; 3]], w: usize) -> Vec<f32> {
    let mut sums = [0.0f32; 8];
    for (i, (p, q)) in a.iter().zip(b).enumerate() {
        let (x, y) = (i % w, i / w);
        let cell = (y / CELL as usize) * 4 + x / CELL as usize;
        sums[cell] += (0..3).map(|k| (p[k] - q[k]).abs()).sum::<f32>() / 3.0;
    }
    sums.iter().map(|s| s / (CELL * CELL)).collect()
}

fn save_compare(dir: &Path, rows: &[(Pixels, Pixels)]) {
    let (w, h) = (384usize, 192usize);
    let k = 3usize;
    let mut out = Image::new((2 * w * k) as u32, (rows.len() * h * k) as u32);
    for (r, (a, b)) in rows.iter().enumerate() {
        for (col, src) in [a, b].iter().enumerate() {
            for (i, p) in src.iter().enumerate() {
                let (x, y) = (i % w, i / w);
                for dy in 0..k {
                    for dx in 0..k {
                        let ox = (col * w + x) * k + dx;
                        let oy = (r * h + y) * k + dy;
                        let o = (oy * out.width as usize + ox) * 4;
                        out.data[o] = p[0] as u8;
                        out.data[o + 1] = p[1] as u8;
                        out.data[o + 2] = p[2] as u8;
                        out.data[o + 3] = 255;
                    }
                }
            }
        }
    }
    out.save_png(dir.join("cyber-compare.png")).unwrap();
}

#[test]
fn cyber_matches_the_reference_screenshot() {
    let config = RenderConfig {
        canvas: [384, 192],
        ..RenderConfig::default()
    };
    let mut r = match Renderer::new_headless(config) {
        Ok(r) => r,
        Err(RenderError::NoAdapter(e)) => {
            eprintln!("skipping: {e}");
            return;
        }
        Err(e) => panic!("renderer init failed: {e}"),
    };
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let imgs = skin::SkinImages::load(&skin::cyber_dir_in(&assets), &[], None, skin::TILE)
        .expect("assets/noteskins/cyber");
    let skin = NoteSkin::Textured(r.install_skin(imgs));
    let reference = reference();
    assert_eq!((reference.width, reference.height), (384, 192));
    let mut rows = Vec::new();
    let mut bad = Vec::new();
    for bg in [[255u8, 255, 255], [0, 0, 0]] {
        let shot = render(
            &mut r,
            skin,
            Color::hex(u32::from_be_bytes([0, bg[0], bg[1], bg[2]])),
        );
        let ours = opaque(&shot);
        let theirs = over(&reference, bg);
        let errs = cell_errors(&ours, &theirs, 384);
        eprintln!("background {bg:?}: per-cell mean error {errs:.1?}");
        for (i, e) in errs.iter().enumerate() {
            let what = if i < 4 { "receptor" } else { "tap" };
            if *e >= 6.0 {
                bad.push(format!("{what} {i} differs: {e:.1} on {bg:?}"));
            }
        }
        rows.push((theirs, ours));
    }
    if let Ok(dir) = std::env::var("STEPCRAFT_SCREENSHOT_DIR") {
        save_compare(Path::new(&dir), &rows);
    }
    assert!(bad.is_empty(), "{bad:?}");
}
