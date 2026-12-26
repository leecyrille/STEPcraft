//! Renders every note skin headless into one PNG (Cyber from assets/noteskins/cyber): arrows in all nine
//! quantizations, receptors (StepStream skins tint them P1-P4; StepMania skins such
//! as Cyber never take the player colour), a hold, a roll and a mine.
//! Extra StepMania note skin folders given after the output path get a row
//! each (loaded like the game does, Cyber as the last fallback).
//!
//! ```text
//! cargo run -p stepcraft-render --example noteskin_sheet -- docs/screenshots/noteskin.png [SKIN_DIR...]
//! ```

use stepcraft_render::*;

const W: f32 = 1920.0;

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "noteskin.png".into());
    let extra: Vec<std::path::PathBuf> = std::env::args().skip(2).map(Into::into).collect();
    let h = 1560.0 + 515.0 * extra.len() as f32;
    let mut r = Renderer::new_headless(RenderConfig {
        canvas: [W as u32, h as u32],
        clear_color: Color::hex(0x3A3A46),
        ..RenderConfig::default()
    })
    .expect("headless renderer");
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let cyber = skin::SkinImages::load(&skin::cyber_dir_in(&assets), &[], None, skin::TILE)
        .expect("assets/noteskins/cyber");
    let cyber = r.install_skin(cyber);
    let cyber_dir = skin::cyber_dir_in(&assets);
    let mut rows: Vec<(NoteSkin, String)> = vec![
        (
            NoteSkin::Textured(cyber),
            "cyber by LightningXCE (default)".into(),
        ),
        (NoteSkin::Flat, "flat".into()),
        (NoteSkin::Classic, "classic".into()),
    ];
    for dir in &extra {
        let roots: Vec<std::path::PathBuf> = dir.parent().into_iter().map(Into::into).collect();
        let imgs = skin::SkinImages::load(dir, &roots, Some(&cyber_dir), skin::TILE)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        for w in &imgs.table.warnings {
            eprintln!("{}: {w}", dir.display());
        }
        let name = imgs.table.name.clone();
        rows.push((NoteSkin::Textured(r.install_skin(imgs)), name));
    }
    let font = r
        .load_font(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../brand/fonts/TitanOne-Regular.ttf"
        ))
        .expect("font");
    let players = [0xEC008C, 0x3BC6F3, 0xA6E64A, 0xFFB547].map(Color::hex);
    let labels = [
        "4th", "8th", "12th", "16th", "24th", "32nd", "48th", "64th", "192nd",
    ];
    let size = 120.0;
    let step = 150.0;
    let x0 = (W - step * 8.0) * 0.5;

    r.request_screenshot();
    let mut frame = r.begin_frame();
    for (row, (skin, name)) in rows.into_iter().enumerate() {
        let top = 24.0 + row as f32 * 515.0;
        frame.text(
            font,
            &name,
            [60.0, top],
            &TextStyle::new(40.0).color(Color::WHITE),
        );
        // Arrows: every quantization, pointing down like the Down lane.
        let lanes: Vec<LaneView> = (0..9)
            .map(|i| LaneView::new(x0 + i as f32 * step, dance_rotation(1)))
            .collect();
        let notes: Vec<NoteView> = Quant::ALL
            .iter()
            .enumerate()
            .map(|(i, q)| NoteView::tap(i as u8, top + 140.0, *q))
            .collect();
        draw(
            &mut frame,
            &lanes,
            &notes,
            size,
            -1000.0,
            skin,
            Color::WHITE,
        );
        for (i, l) in labels.iter().enumerate() {
            frame.text(
                font,
                l,
                [x0 + i as f32 * step, top + 218.0],
                &TextStyle::new(26.0)
                    .align(Align::Center)
                    .color(Color::hex(0xA9A9B6)),
            );
        }
        // Receptors (one per player colour, L D U R), then hold, roll, mine.
        let ry = top + 385.0;
        for (p, c) in players.iter().enumerate() {
            let lanes = [LaneView::new(x0 + p as f32 * step, dance_rotation(p))];
            draw(&mut frame, &lanes, &[], size, ry, skin, *c);
            frame.text(
                font,
                &format!("P{}", p + 1),
                [x0 + p as f32 * step, ry + 75.0],
                &TextStyle::new(26.0).align(Align::Center).color(*c),
            );
        }
        let lanes: Vec<LaneView> = (4..9)
            .map(|i| LaneView::new(x0 + i as f32 * step, dance_rotation(i)))
            .collect();
        let notes = [
            NoteView {
                kind: NoteKind::Hold,
                hold_length: 115.0,
                ..NoteView::tap(0, ry - 40.0, Quant::Q4)
            },
            NoteView {
                kind: NoteKind::Hold,
                hold_length: 115.0,
                hold_state: HoldState::Held,
                ..NoteView::tap(1, ry - 40.0, Quant::Q8)
            },
            NoteView {
                kind: NoteKind::Roll,
                hold_length: 115.0,
                ..NoteView::tap(2, ry - 40.0, Quant::Q16)
            },
            NoteView {
                kind: NoteKind::Mine,
                ..NoteView::tap(3, ry, Quant::Q4)
            },
            NoteView {
                hold_state: HoldState::Dropped,
                kind: NoteKind::Hold,
                hold_length: 115.0,
                ..NoteView::tap(4, ry - 40.0, Quant::Q12)
            },
        ];
        draw(
            &mut frame,
            &lanes,
            &notes,
            size,
            -1000.0,
            skin,
            Color::WHITE,
        );
    }
    frame.end().expect("frame");
    let shot = r.take_screenshot().expect("screenshot");
    shot.save_png(&out).expect("save");
    println!("wrote {out}");
}

fn draw(
    frame: &mut Frame<'_>,
    lanes: &[LaneView],
    notes: &[NoteView],
    size: f32,
    receptor_y: f32,
    skin: NoteSkin,
    accent: Color,
) {
    frame.notefield(&NotefieldView {
        lanes,
        receptor_y,
        note_size: size,
        notes,
        beat_pulse: 0.0,
        beat: 0.0,
        alpha: 1.0,
        skin,
        accent,
        hold_path: &[],
    });
}
