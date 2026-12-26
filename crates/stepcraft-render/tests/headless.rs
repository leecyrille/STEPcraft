//! Renders a notefield and text offscreen and checks the pixels.
//! Skips (passes) when the machine has no GPU adapter (CI containers).

use stepcraft_render::*;

fn renderer() -> Option<Renderer> {
    let config = RenderConfig {
        canvas: [640, 360],
        ..RenderConfig::default()
    };
    match Renderer::new_headless(config) {
        Ok(r) => Some(r),
        Err(RenderError::NoAdapter(e)) => {
            eprintln!("skipping headless render test: {e}");
            None
        }
        Err(e) => panic!("renderer init failed: {e}"),
    }
}

#[test]
fn headless_notefield_and_text_screenshot() {
    let Some(mut r) = renderer() else { return };
    let font = r
        .load_font(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../brand/fonts/TitanOne-Regular.ttf"
        ))
        .unwrap();
    let layout = layout_fields(640.0, 1, 4, 64.0, 0.0);
    let lanes = layout.lanes(0, 4);
    let notes = [
        NoteView::tap(0, 200.0, Quant::Q4),
        NoteView::tap(3, 200.0, Quant::Q8),
        NoteView {
            kind: NoteKind::Hold,
            hold_length: 80.0,
            ..NoteView::tap(1, 150.0, Quant::Q16)
        },
        NoteView {
            kind: NoteKind::Mine,
            ..NoteView::tap(2, 280.0, Quant::Q4)
        },
    ];
    let view = NotefieldView {
        lanes: &lanes,
        receptor_y: 60.0,
        note_size: 64.0,
        notes: &notes,
        beat_pulse: 0.0,
        beat: 0.0,
        alpha: 1.0,
        skin: NoteSkin::Classic,
        accent: Color::WHITE,
        hold_path: &[],
    };

    r.request_screenshot();
    let mut frame = r.begin_frame();
    frame.rect(Rect::new(0.0, 330.0, 640.0, 30.0), Color::hex(0x00FF00));
    frame.notefield(&view);
    frame.text(
        font,
        "7  8  9",
        [320.0, 300.0],
        &TextStyle::new(24.0).align(Align::Center),
    );
    let stats = frame.end().unwrap();
    assert!(stats.presented);
    assert!(stats.draw_calls <= 2, "draw calls: {}", stats.draw_calls);

    let shot = r.take_screenshot().expect("screenshot");
    assert_eq!((shot.width, shot.height), (640, 360));
    let px = |x: f32, y: f32| shot.pixel(x as u32, y as u32);
    // Green footer bar.
    assert_eq!(px(10.0, 345.0), [0, 255, 0, 255]);
    // Red 4th note in the left lane, blue 8th in the right lane.
    let red = px(lanes[0].x, 200.0);
    assert!(
        red[0] > 150 && red[1] < 120 && red[2] < 120,
        "red note: {red:?}"
    );
    let blue = px(lanes[3].x, 200.0);
    assert!(blue[2] > 150 && blue[0] < 120, "blue note: {blue:?}");
    // Empty canvas is the clear colour.
    assert_eq!(px(5.0, 5.0), [0, 0, 0, 255]);
    // Text drew something white-ish around the centre.
    let lit = (290..350).any(|x| (300..330).any(|y| shot.pixel(x, y)[0] > 200));
    assert!(lit, "text not visible");
    if let Ok(dir) = std::env::var("STEPCRAFT_SCREENSHOT_DIR") {
        shot.save_png(std::path::Path::new(&dir).join("headless.png"))
            .unwrap();
    }
}

#[test]
fn headless_textures_and_background_dim() {
    let Some(mut r) = renderer() else { return };
    let mut img = Image::new(2, 2);
    img.data.fill(255);
    let tex = r.create_texture(&img);
    assert_eq!(r.texture_size(tex), Some([2, 2]));
    r.request_screenshot();
    let mut frame = r.begin_frame();
    frame.background(tex, 0.5);
    frame.end().unwrap();
    let shot = r.take_screenshot().unwrap();
    let p = shot.pixel(320, 180);
    assert!((p[0] as i32 - 128).abs() <= 2, "dimmed background: {p:?}");
    r.free_texture(tex);
    assert_eq!(r.texture_size(tex), None);
}

#[test]
fn mipmapped_texture_minifies_smoothly() {
    let Some(mut r) = renderer() else { return };
    // Level 0: a 1 px black / white checker; smaller levels: its average.
    let size = [64u32, 64];
    let levels: Vec<Image> = (0..mip_count(size))
        .map(|l| {
            let [w, h] = mip_size(size, l);
            let mut img = Image::new(w, h);
            for (i, p) in img.data.chunks_mut(4).enumerate() {
                let (x, y) = (i as u32 % w, i as u32 / w);
                let v = if l == 0 {
                    if (x + y) % 2 == 0 {
                        255
                    } else {
                        0
                    }
                } else {
                    128
                };
                p.copy_from_slice(&[v, v, v, 255]);
            }
            img
        })
        .collect();
    assert_eq!(levels.len(), 7);
    let tex = r.create_texture_mipmapped(&levels);
    assert_eq!(r.texture_size(tex), Some([64, 64]));
    r.request_screenshot();
    let mut frame = r.begin_frame();
    frame.sprite(&Sprite::new(tex, [100.0, 100.0], [8.0, 8.0]));
    frame.end().unwrap();
    let shot = r.take_screenshot().unwrap();
    let p = shot.pixel(100, 100);
    assert!((p[0] as i32 - 128).abs() <= 8, "minified checker: {p:?}");
}

#[test]
fn tone_layer_darkens_like_the_cpu_tone_map() {
    let Some(mut r) = renderer() else { return };
    let tone = ToneMap::for_brightness(0.5);
    let colour = [200u8, 90, 40];
    r.request_screenshot();
    let mut frame = r.begin_frame();
    // Left half: the layer (one colour); right half: same colour, untouched.
    frame.rect(Rect::new(320.0, 0.0, 320.0, 360.0), Color::hex(0xC8_5A_28));
    frame.begin_tone_layer(tone);
    frame.rect(Rect::new(0.0, 0.0, 320.0, 360.0), Color::hex(0xC8_5A_28));
    frame.end_tone_layer();
    // Drawn after the composite: stays on top, not tone-mapped.
    frame.rect(Rect::new(0.0, 0.0, 20.0, 20.0), Color::hex(0x00FF00));
    frame.end().unwrap();
    let shot = r.take_screenshot().unwrap();
    let want = tone.apply_srgb8(colour);
    let got = shot.pixel(160, 180);
    for k in 0..3 {
        assert!(
            (got[k] as i32 - want[k] as i32).abs() <= 3,
            "layer pixel {got:?}, CPU tone map {want:?}"
        );
    }
    let plain = shot.pixel(480, 180);
    assert_eq!(&plain[..3], &colour[..]);
    assert_eq!(shot.pixel(5, 5), [0, 255, 0, 255]);
    // Uncovered parts of the layer are transparent (no black box).
    r.request_screenshot();
    let mut frame = r.begin_frame();
    frame.rect(Rect::new(0.0, 0.0, 640.0, 360.0), Color::hex(0xC8_5A_28));
    frame.begin_tone_layer(tone);
    frame.rect(Rect::new(0.0, 0.0, 10.0, 10.0), Color::WHITE);
    frame.end_tone_layer();
    frame.end().unwrap();
    let shot = r.take_screenshot().unwrap();
    assert_eq!(&shot.pixel(320, 180)[..3], &colour[..]);
}

#[test]
fn logo_colours_match_the_cpu_ones() {
    let Some(mut r) = renderer() else { return };
    let shades = |d, l| Shades::new(d, l).unwrap();
    let orange = shades([0.6, 0.05, 0.0], [1.0, 0.5, 0.05]);
    let blue = shades([0.0, 0.05, 0.4], [0.1, 0.6, 1.0]);
    let tone = ToneMap {
        logo: Some(LogoTint {
            slots: [orange, orange, orange, blue, blue, blue],
            strength: 0.9,
            phase: 0.7,
        }),
        ..ToneMap::for_brightness(0.6)
    };
    r.request_screenshot();
    let mut frame = r.begin_frame();
    frame.begin_tone_layer(tone);
    frame.rect(Rect::new(0.0, 0.0, 640.0, 180.0), Color::hex(0xC8_5A_28));
    frame.rect(Rect::new(0.0, 180.0, 640.0, 180.0), Color::hex(0xB0_B0_B0));
    frame.end_tone_layer();
    frame.end().unwrap();
    let shot = r.take_screenshot().unwrap();
    for (y, colour) in [(90u32, [0xC8u8, 0x5A, 0x28]), (270, [0xB0; 3])] {
        for x in [20u32, 160, 320, 480, 620] {
            let uv = [(x as f32 + 0.5) / 640.0, (y as f32 + 0.5) / 360.0];
            let linear = colour.map(|v| srgb_to_linear(f32::from(v) / 255.0));
            let want = tone
                .apply_linear_at(linear, uv)
                .map(|v| (linear_to_srgb(v) * 255.0 + 0.5) as i32);
            let got = shot.pixel(x, y);
            for k in 0..3 {
                assert!(
                    (got[k] as i32 - want[k]).abs() <= 4,
                    "at {x},{y}: {got:?}, CPU {want:?}"
                );
            }
        }
    }
}

#[test]
fn write_texture_pixels_replaces_pixels() {
    let Some(mut r) = renderer() else { return };
    let mut img = Image::new(4, 4);
    for p in img.data.chunks_exact_mut(4) {
        p.copy_from_slice(&[255, 0, 0, 255]);
    }
    let t = r.create_texture(&img);
    let blue: Vec<u8> = [0u8, 0, 255, 255].repeat(16);
    assert!(r.write_texture_pixels(t, &blue));
    assert!(
        !r.write_texture_pixels(t, &blue[..8]),
        "wrong size is refused"
    );
    assert!(!r.write_texture_pixels(TextureId::ATLAS, &blue));
    r.request_screenshot();
    let mut frame = r.begin_frame();
    frame.background(t, 1.0);
    frame.end().unwrap();
    let shot = r.take_screenshot().unwrap();
    assert_eq!(shot.pixel(320, 180), [0, 0, 255, 255]);
}

#[test]
fn update_texture_replaces_pixels() {
    let Some(mut r) = renderer() else { return };
    let mut img = Image::new(4, 4);
    img.data.fill(255);
    let tex = r.create_texture(&img);
    for p in img.data.chunks_mut(4) {
        p.copy_from_slice(&[0, 0, 255, 255]);
    }
    assert!(r.update_texture(tex, &img));
    let draw = |r: &mut Renderer| {
        r.request_screenshot();
        let mut frame = r.begin_frame();
        frame.sprite(&Sprite::new(tex, [320.0, 180.0], [640.0, 360.0]));
        frame.end().unwrap();
        r.take_screenshot().unwrap().pixel(320, 180)
    };
    assert_eq!(draw(&mut r), [0, 0, 255, 255]);
    // A new size re-creates it under the same id.
    let mut big = Image::new(8, 2);
    for p in big.data.chunks_mut(4) {
        p.copy_from_slice(&[255, 0, 0, 255]);
    }
    assert!(r.update_texture(tex, &big));
    assert_eq!(r.texture_size(tex), Some([8, 2]));
    assert_eq!(draw(&mut r), [255, 0, 0, 255]);
    assert!(!r.update_texture(TextureId::ATLAS, &big));
}

/// Everything is drawn for the screen's own pixels: a screen twice the
/// canvas size shows what a canvas twice the size would (Lee, Dec 24: the
/// PAUSED title looked rough on a 4K display).
#[test]
fn text_and_shapes_use_the_screens_resolution() {
    let draw = |canvas: [u32; 2], k: f32| {
        let mut r = match Renderer::new_headless(RenderConfig {
            canvas,
            headless_size: Some([1280, 720]),
            ..RenderConfig::default()
        }) {
            Ok(r) => r,
            Err(RenderError::NoAdapter(_)) => return None,
            Err(e) => panic!("renderer init failed: {e}"),
        };
        assert_eq!(r.screen_scale(), 1280.0 / canvas[0] as f32);
        let font = r
            .load_font(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../brand/fonts/Inter-Black.otf"
            ))
            .unwrap();
        r.request_screenshot();
        let mut f = r.begin_frame();
        let style = TextStyle::new(64.0 * k).align(Align::Center);
        f.text(font, "PAUSED", [320.0 * k, 60.0 * k], &style);
        let card = Rect::new(40.0 * k, 180.0 * k, 200.0 * k, 120.0 * k);
        f.round_rect(card, 18.0 * k, Color::rgba(1.0, 0.0, 0.5, 0.5));
        f.round_border(card, 18.0 * k, 3.0 * k, Color::WHITE);
        f.triangle(
            [
                [300.0 * k, 200.0 * k],
                [360.0 * k, 230.0 * k],
                [300.0 * k, 260.0 * k],
            ],
            Color::WHITE,
        );
        let (bar, at) = ([90.0 * k, 5.0 * k], [450.0 * k, 230.0 * k]);
        f.shape(Shape::White, at, bar, 0.7, Color::WHITE, Blend::Alpha);
        f.end().unwrap();
        r.take_screenshot()
    };
    let (Some(small), Some(big)) = (draw([640, 360], 1.0), draw([1280, 720], 2.0)) else {
        return;
    };
    assert_eq!((small.width, small.height), (1280, 720));
    let off = small
        .data
        .iter()
        .zip(&big.data)
        .filter(|(a, b)| a.abs_diff(**b) > 8)
        .count();
    if let Ok(dir) = std::env::var("STEPCRAFT_SCREENSHOT_DIR") {
        small
            .save_png(std::path::Path::new(&dir).join("screen-scale.png"))
            .unwrap();
    }
    assert!(off < 200, "{off} of {} values differ", big.data.len());
    // The card's fill, its border, the outside of its rounded corner, and
    // the insides of the triangle and the bar.
    // Half-covered values land on either side of the rounding, by GPU.
    let fill = small.pixel(280, 480);
    for (got, want) in fill.iter().zip([128u8, 0, 64, 255]) {
        assert!(got.abs_diff(want) <= 1, "{fill:?}");
    }
    assert_eq!(small.pixel(280, 362), [255; 4]);
    assert_eq!(small.pixel(82, 362), [0, 0, 0, 255]);
    assert_eq!(small.pixel(630, 460), [255; 4]);
    assert_eq!(small.pixel(900, 460), [255; 4]);
}

#[test]
fn slant_leans_right_going_up() {
    let Some(mut r) = renderer() else { return };
    r.request_screenshot();
    let mut f = r.begin_frame();
    // 100 wide, 200 high, 0.5 px right per pixel up: its left edge runs
    // from x = 250 at the top to x = 150 at the bottom.
    f.slant(Rect::new(200.0, 80.0, 100.0, 200.0), 0.5, Color::WHITE);
    f.end().unwrap();
    let shot = r.take_screenshot().expect("screenshot");
    for (x, y, lit) in [
        (250, 180, true),
        (255, 85, true),
        (240, 85, false),
        (340, 85, true),
        (160, 275, true),
        (145, 275, false),
        (255, 275, false),
        (250, 70, false),
        (200, 290, false),
    ] {
        let p = shot.pixel(x, y);
        assert_eq!(p[0] > 128, lit, "at {x}, {y}: {p:?}");
    }
}

/// The largest difference between two pictures, and how many values differ
/// by more than 3.
fn difference(a: &Image, b: &Image) -> (u8, usize) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let d = || a.data.iter().zip(&b.data).map(|(a, b)| a.abs_diff(*b));
    (d().max().unwrap_or(0), d().filter(|d| *d > 3).count())
}

/// Draws on a 720p screen, smaller than the canvas.
fn on_720p(draw: impl Fn(&mut stepcraft_render::Frame<'_>)) -> Option<Image> {
    let mut r = match Renderer::new_headless(RenderConfig {
        headless_size: Some([1280, 720]),
        ..RenderConfig::default()
    }) {
        Ok(r) => r,
        Err(RenderError::NoAdapter(_)) => return None,
        Err(e) => panic!("renderer init failed: {e}"),
    };
    r.request_screen_screenshot();
    let mut f = r.begin_frame();
    f.rect(
        Rect::new(0.0, 0.0, 1920.0, 1080.0),
        Color::rgb(0.1, 0.1, 0.2),
    );
    draw(&mut f);
    f.end().unwrap();
    r.take_screenshot()
}

/// A tone layer that changes nothing isn't drawn, and one of plain shapes
/// has its colours toned instead of every pixel. Neither may be seen.
#[test]
fn a_cheaper_tone_layer_looks_the_same() {
    use stepcraft_render::ToneMap;
    for tone in [ToneMap::IDENTITY, ToneMap::for_brightness(0.4)] {
        let draw = |zoom: f32| {
            on_720p(|f| {
                f.begin_tone_layer(tone);
                f.round_rect(
                    Rect::new(300.0, 200.0, 900.0, 600.0),
                    80.0,
                    Color::rgba(0.9, 0.3, 0.6, 0.8),
                );
                f.end_tone_layer_with(Color::rgb(1.0, 0.9, 1.0), zoom);
                f.rect(Rect::new(1000.0, 0.0, 200.0, 1080.0), Color::WHITE);
            })
        };
        // A zoom too small to see still takes the whole way round.
        let (Some(short), Some(long)) = (draw(1.0), draw(1.000_001)) else {
            return;
        };
        let (worst, _) = difference(&short, &long);
        assert!(worst <= 8, "{worst}");
    }
}

/// A big rounded box is drawn in pieces: no seams, no doubled edges.
#[test]
fn a_big_card_shows_no_seams() {
    let card = Rect::new(300.3, 200.7, 900.0, 600.0);
    let color = Color::rgba(1.0, 0.0, 0.5, 0.5);
    let pieces = on_720p(|f| f.round_rect(card, 40.0, color));
    // A border thicker than the box fills it, with smooth edges everywhere.
    let whole = on_720p(|f| f.round_border(card, 40.0, 900.0, color));
    let (Some(pieces), Some(whole)) = (pieces, whole) else {
        return;
    };
    // (A hair of rounding is fine.)
    let (worst, _) = difference(&pieces, &whole);
    assert!(worst <= 1, "{worst}");
}

/// A leaning panel is filled to its edges, which fade over one screen pixel.
#[test]
fn a_leaning_panel_has_smooth_edges() {
    let (r, lean) = (Rect::new(500.3, 120.2, 420.0, 800.0), 0.2_f32);
    let black = Color::rgb(0.0, 0.0, 0.0);
    let Some(shot) = on_720p(|f| {
        f.rect(Rect::new(0.0, 0.0, 1920.0, 1080.0), black);
        f.slant(r, lean, Color::WHITE);
    }) else {
        return;
    };
    let [cx, cy] = r.center();
    for y in 0..720 {
        for x in 0..1280 {
            let (px, py) = ((x as f32 + 0.5) * 1.5 - cx, (y as f32 + 0.5) * 1.5 - cy);
            let side = ((px + py * lean).abs() - r.w * 0.5) / (1.0 + lean * lean).sqrt();
            let d = side.max(py.abs() - r.h * 0.5) / 1.5;
            let want = (0.5 - d).clamp(0.0, 1.0) * 255.0;
            let got = f32::from(shot.pixel(x, y)[0]);
            assert!((got - want).abs() <= 3.0, "at {x}, {y}: {got}, not {want}");
        }
    }
}
