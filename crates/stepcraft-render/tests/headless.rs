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
