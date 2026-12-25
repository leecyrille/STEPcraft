//! Draws training mode's pictures to PNG files, to look at while working on
//! `scene.wgsl`: `cargo run -p stepcraft-render --example scene_sheet -- DIR`.

use stepcraft_render::{Color, Rect, RenderConfig, Renderer, Scene, ScenePart};

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let mut r = Renderer::new_headless(RenderConfig::default()).expect("renderer");
    let feet = |s: &mut Scene| {
        s.left_color = [0.1, 0.85, 1.0, 1.0];
        s.right_color = [1.0, 0.35, 0.6, 1.0];
    };
    let mut calm = Scene {
        time: 3.0,
        beat: 7.2,
        intensity: 0.25,
        sun: 0.25,
        travel: 3.3,
        aim: [0.0, 0.0, 0.55, 0.0],
        press: [1.0, 0.0, 0.0, 1.0],
        ..Default::default()
    };
    feet(&mut calm);
    let mut full = Scene {
        time: 13.0,
        beat: 40.1,
        intensity: 1.0,
        grown: 1.0,
        layers: [0.9, 0.4, 0.7, 0.8],
        sun: 1.0,
        travel: 21.4,
        drop: 1.0,
        hit: 0.8,
        burst: [0.0, 0.8, 0.0, 0.0],
        press: [0.0, 1.0, 0.0, 0.0],
        left: [0.0, -1.0, 0.0, 0.2],
        right: [0.6, 0.55, 0.42, 0.25],
        ..calm
    };
    full.color_a = [1.0, 0.12, 0.30];
    let keys = Scene { keys: 1.0, ..calm };
    let wrong = Scene {
        wrong: 1.0,
        left: [-0.2, 0.0, 0.0, 0.0],
        right: [0.2, 0.0, 0.0, 0.0],
        press: [0.0; 4],
        ..calm
    };
    for (name, s) in [
        ("calm", calm),
        ("full", full),
        ("keys", keys),
        ("wrong", wrong),
    ] {
        r.request_screenshot();
        let mut f = r.begin_frame();
        f.set_scene(&s);
        f.scene(ScenePart::Stage, Rect::new(0.0, 0.0, 1920.0, 1080.0), 1.0);
        f.rect(
            Rect::new(150.0, 0.0, 540.0, 1080.0),
            Color::BLACK.with_alpha(0.5),
        );
        f.scene(ScenePart::Pad, Rect::new(900.0, 230.0, 960.0, 760.0), 1.0);
        f.end().expect("frame");
        let img = r.take_screenshot().expect("picture");
        img.save_png(format!("{dir}/{name}.png")).expect("png");
    }
}
