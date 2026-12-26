//! Opens a window and autoplays a scrolling fake chart so the renderer can be eyeballed.
//!
//! ```text
//! cargo run --release -p stepcraft-render --example notefield_demo
//! ```
//! Keys: 1 SOLO, 2 DOUBLES, 3 2P, 4 3P, 5 4P, 6 2P DOUBLE; arrows light the P1
//! receptors; V toggles vsync; +/- change scroll speed; F12 saves `screenshot.png`;
//! Esc quits.
//!
//! Options: `--gl` / `--vulkan` / `--dx12` force a backend, `--mode N` starts in mode N
//! (1-6 as above), `--shot SECS` saves `screenshot.png` after SECS seconds and exits.

use std::sync::Arc;
use std::time::Instant;

use stepcraft_render::*;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

const BPM: f64 = 150.0;
const CANVAS: [f32; 2] = [1920.0, 1080.0];
const RECEPTOR_Y: f32 = 170.0;

/// One chart note: time in beats.
#[derive(Clone, Copy)]
struct ChartNote {
    beat: f64,
    column: u8,
    kind: NoteKind,
    length_beats: f64,
}

/// A deterministic pseudo-random chart over `columns` columns.
fn fake_chart(columns: u8) -> Vec<ChartNote> {
    let mut seed = 0x5EED_u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut notes = Vec::new();
    let mut busy_until = vec![0.0f64; columns as usize];
    let mut beat = 4.0;
    while beat < 600.0 {
        let r = rnd();
        let col = (r % columns as u32) as u8;
        let section = (beat / 16.0) as u32 % 4;
        if busy_until[col as usize] <= beat {
            let (kind, len) = match r % 23 {
                0 | 1 => (NoteKind::Hold, 1.0 + (r % 3) as f64),
                2 => (NoteKind::Roll, 2.0),
                3 => (NoteKind::Mine, 0.0),
                _ => (NoteKind::Tap, 0.0),
            };
            busy_until[col as usize] = beat + len + 0.25;
            notes.push(ChartNote {
                beat,
                column: col,
                kind,
                length_beats: len,
            });
        }
        // Mix of 8ths, 12ths and 16ths by section so every quant colour shows up.
        beat += match section {
            0 => 0.5,
            1 => 1.0 / 3.0,
            2 => 0.25,
            _ => [0.5, 0.25, 1.0 / 6.0, 0.125][(r >> 8) as usize % 4],
        };
    }
    notes
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Solo,
    Doubles,
    Versus(usize),
    VersusDouble,
}

impl Mode {
    fn fields_and_columns(self) -> (usize, usize) {
        match self {
            Mode::Solo => (1, 4),
            Mode::Doubles => (1, 8),
            Mode::Versus(n) => (n, 4),
            Mode::VersusDouble => (2, 8),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Mode::Solo => "SOLO",
            Mode::Doubles => "DOUBLES",
            Mode::Versus(2) => "2P",
            Mode::Versus(3) => "3P",
            Mode::Versus(_) => "4P",
            Mode::VersusDouble => "2P DOUBLE",
        }
    }
}

struct State {
    window: Arc<Window>,
    renderer: Renderer,
    font: Option<FontId>,
    /// The StepStream logo (brand/out/StepStream-logo.png).
    logo: Option<TextureId>,
    start: Instant,
    mode: Mode,
    chart4: Vec<ChartNote>,
    chart8: Vec<ChartNote>,
    /// Per field: lanes (glow/flash state persists between frames).
    lanes: Vec<Vec<LaneView>>,
    notes: Vec<NoteView>,
    pressed: [bool; 4],
    speed: f32,
    last_frame: Instant,
    fps: f32,
    judgment_until: f64,
    shot_at: Option<f64>,
}

impl State {
    fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        let (fields, cols) = mode.fields_and_columns();
        let layout = layout_fields(CANVAS[0], fields, cols, 128.0, 32.0);
        self.lanes = (0..fields).map(|f| layout.lanes(f, cols)).collect();
    }

    fn draw(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        self.fps = self.fps * 0.95 + (1.0 / dt.max(1e-4)) * 0.05;
        let time = now.duration_since(self.start).as_secs_f64();
        let beat_now = time * BPM / 60.0;
        let (_, cols) = self.mode.fields_and_columns();
        let note_size = layout_fields(CANVAS[0], self.lanes.len(), cols, 128.0, 32.0).spacing;
        let px_per_beat = note_size * self.speed;

        // Decay glows and flashes; autoplay hits light the receptors.
        let decay = (dt * 4.0).min(1.0);
        let chart = if cols == 8 {
            &self.chart8
        } else {
            &self.chart4
        };
        let prev_beat = beat_now - dt as f64 * BPM / 60.0;
        for lanes in &mut self.lanes {
            for (i, lane) in lanes.iter_mut().enumerate() {
                lane.flash = (lane.flash - decay).max(0.0);
                lane.glow = (lane.glow - decay * 2.0).max(0.0);
                if i < 4 && self.pressed[i] {
                    lane.glow = 1.0;
                }
            }
            for n in chart
                .iter()
                .filter(|n| n.beat > prev_beat && n.beat <= beat_now && n.kind != NoteKind::Mine)
            {
                let lane = &mut lanes[n.column as usize];
                lane.flash = 1.0;
                lane.flash_color = Color::hex(0xA0E8FF);
                lane.glow = 1.0;
                self.judgment_until = time + 0.4;
            }
        }

        let vsync = self.renderer.config().vsync;
        let exit_after_shot = self.shot_at.is_some_and(|t| time >= t);
        if exit_after_shot {
            self.renderer.request_screenshot();
        }
        let mut frame = self.renderer.begin_frame();
        // Backdrop gradient-ish stripes (stand-in for a dimmed song background).
        for i in 0..12 {
            let y = i as f32 * 90.0;
            let c = 0.05 + 0.02 * ((i as f32 + beat_now as f32).sin() * 0.5 + 0.5);
            frame.rect(
                Rect::new(0.0, y, CANVAS[0], 90.0),
                Color::rgb(c * 0.6, c * 0.7, c),
            );
        }

        for lanes in &self.lanes {
            self.notes.clear();
            for n in chart {
                let y = RECEPTOR_Y + ((n.beat - beat_now) as f32) * px_per_beat;
                let tail = n.length_beats as f32 * px_per_beat;
                if y > CANVAS[1] + note_size {
                    break;
                }
                let ends = if n.kind == NoteKind::Hold || n.kind == NoteKind::Roll {
                    y + tail
                } else {
                    y
                };
                if ends < RECEPTOR_Y - note_size {
                    continue;
                }
                // Autoplay: heads stick to the receptor while held; taps vanish when hit.
                let (y, len, state) = if n.beat <= beat_now {
                    match n.kind {
                        NoteKind::Hold | NoteKind::Roll => {
                            (RECEPTOR_Y, ends - RECEPTOR_Y, HoldState::Held)
                        }
                        NoteKind::Mine => (y, 0.0, HoldState::Pending),
                        NoteKind::Tap => continue,
                    }
                } else {
                    (y, tail, HoldState::Pending)
                };
                self.notes.push(NoteView {
                    column: n.column,
                    y,
                    quant: Quant::from_beat(n.beat),
                    kind: n.kind,
                    hold_length: len,
                    hold_state: state,
                    alpha: 1.0,
                    dx: 0.0,
                    zoom: 1.0,
                    spin: 0.0,
                    glow: 0.0,
                    path: Default::default(),
                    grey: false,
                });
            }
            let pulse = (1.0 - beat_now.fract() as f32).powi(3);
            frame.notefield(&NotefieldView {
                lanes,
                receptor_y: RECEPTOR_Y,
                note_size,
                notes: &self.notes,
                beat_pulse: pulse,
                beat: 0.0,
                alpha: 1.0,
                skin: NoteSkin::Flat,
                accent: Color::WHITE,
                hold_path: &[],
            });
        }

        if let Some(font) = self.font {
            let footer = TextStyle::new(30.0)
                .color(Color::hex(0xC8C8D0))
                .align(Align::Center)
                .outline(Color::BLACK, 2.0);
            frame.text(
                font,
                "1 SOLO  2 DOUBLES  3 2P  4 3P  5 4P  6 2P DOUBLE  |  V vsync  +/- speed  F12 screenshot  Esc quit",
                [CANVAS[0] * 0.5, CANVAS[1] - 50.0],
                &footer,
            );
            let info = format!(
                "{}   {:.0} fps   x{:.2}   vsync {}",
                self.mode.name(),
                self.fps,
                self.speed,
                if vsync { "on" } else { "off" }
            );
            frame.text(
                font,
                &info,
                [24.0, 16.0],
                &TextStyle::new(32.0).outline(Color::BLACK, 2.0),
            );
            // Big nominal meter with small min / max either side, like the song wheel.
            let band = TextStyle::new(160.0)
                .align(Align::Center)
                .outline(Color::BLACK, 4.0);
            frame.text(font, "8", [CANVAS[0] - 200.0, 640.0], &band);
            let small = TextStyle::new(64.0)
                .align(Align::Center)
                .color(Color::hex(0xB0B0B8))
                .outline(Color::BLACK, 3.0);
            frame.text(font, "7", [CANVAS[0] - 300.0, 720.0], &small);
            frame.text(font, "9", [CANVAS[0] - 100.0, 720.0], &small);
            if time < self.judgment_until {
                let a = ((self.judgment_until - time) / 0.4) as f32;
                let j = TextStyle::new(72.0)
                    .align(Align::Center)
                    .color(Color::hex(0xA0E8FF).with_alpha(a))
                    .outline(Color::BLACK.with_alpha(a), 3.0);
                for c in &self.lanes {
                    let mid = (c[0].x + c[c.len() - 1].x) * 0.5;
                    frame.text(font, "MARVELOUS", [mid, 520.0], &j);
                }
            }
        }
        if let Some(logo) = self.logo {
            let (w, h) = (240.0, 240.0 * 992.0 / 1987.0);
            frame.sprite(&Sprite::new(
                logo,
                [CANVAS[0] - 24.0 - w * 0.5, 16.0 + h * 0.5],
                [w, h],
            ));
        }
        if let Err(e) = frame.end() {
            eprintln!("frame error: {e}");
        }
        if let Some(shot) = self.renderer.take_screenshot() {
            match shot.save_png("screenshot.png") {
                Ok(()) => println!("saved screenshot.png"),
                Err(e) => eprintln!("screenshot failed: {e}"),
            }
        }
        if exit_after_shot {
            std::process::exit(0);
        }
    }
}

struct App {
    state: Option<State>,
    backend: BackendChoice,
    mode: Mode,
    shot_at: Option<f64>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("StepStream notefield demo")
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        let size = window.inner_size();
        let config = RenderConfig {
            backend: self.backend,
            ..RenderConfig::default()
        };
        let mut renderer =
            Renderer::new(window.clone(), [size.width, size.height], config).expect("renderer");
        println!("GPU: {:?}", renderer.adapter_info());
        let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../../brand/fonts/");
        let font = renderer
            .load_font(format!("{fonts}TitanOne-Regular.ttf"))
            .ok();
        let logo = renderer
            .load_png(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../brand/out/StepStream-logo.png"
            ))
            .ok();
        let now = Instant::now();
        let mut state = State {
            window,
            renderer,
            font,
            logo,
            start: now,
            mode: Mode::Solo,
            chart4: fake_chart(4),
            chart8: fake_chart(8),
            lanes: Vec::new(),
            notes: Vec::with_capacity(512),
            pressed: [false; 4],
            speed: 2.0,
            last_frame: now,
            fps: 60.0,
            judgment_until: 0.0,
            shot_at: self.shot_at,
        };
        state.set_mode(self.mode);
        self.state = Some(state);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => state.renderer.resize(size.width, size.height),
            WindowEvent::RedrawRequested => {
                state.draw();
                state.window.request_redraw();
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        state: key_state,
                        ..
                    },
                ..
            } => {
                let down = key_state == ElementState::Pressed;
                let lane = match &logical_key {
                    Key::Named(NamedKey::ArrowLeft) => Some(0),
                    Key::Named(NamedKey::ArrowDown) => Some(1),
                    Key::Named(NamedKey::ArrowUp) => Some(2),
                    Key::Named(NamedKey::ArrowRight) => Some(3),
                    _ => None,
                };
                if let Some(l) = lane {
                    state.pressed[l] = down;
                }
                if !down {
                    return;
                }
                match &logical_key {
                    Key::Named(NamedKey::Escape) => event_loop.exit(),
                    Key::Named(NamedKey::F12) => state.renderer.request_screenshot(),
                    Key::Character(c) => match c.as_str() {
                        "1" => state.set_mode(Mode::Solo),
                        "2" => state.set_mode(Mode::Doubles),
                        "3" => state.set_mode(Mode::Versus(2)),
                        "4" => state.set_mode(Mode::Versus(3)),
                        "5" => state.set_mode(Mode::Versus(4)),
                        "6" => state.set_mode(Mode::VersusDouble),
                        "v" | "V" => {
                            let v = !state.renderer.config().vsync;
                            state.renderer.set_vsync(v);
                        }
                        "+" | "=" => state.speed = (state.speed + 0.25).min(8.0),
                        "-" => state.speed = (state.speed - 0.25).max(0.5),
                        _ => {}
                    },
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(s) = &self.state {
            s.window.request_redraw();
        }
    }
}

fn main() {
    let mut backend = BackendChoice::Auto;
    let mut mode = Mode::Solo;
    let mut shot_at = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--gl" => backend = BackendChoice::Gl,
            "--vulkan" => backend = BackendChoice::Vulkan,
            "--dx12" => backend = BackendChoice::Dx12,
            "--mode" => {
                mode = match args.next().as_deref() {
                    Some("2") => Mode::Doubles,
                    Some("3") => Mode::Versus(2),
                    Some("4") => Mode::Versus(3),
                    Some("5") => Mode::Versus(4),
                    Some("6") => Mode::VersusDouble,
                    _ => Mode::Solo,
                }
            }
            "--shot" => shot_at = args.next().and_then(|s| s.parse().ok()),
            other => eprintln!("ignoring unknown option {other}"),
        }
    }
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = App {
        state: None,
        backend,
        mode,
        shot_at,
    };
    event_loop.run_app(&mut app).expect("run");
}
