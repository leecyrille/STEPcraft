//! stepcraft-input-probe: lists input devices and prints every resolved press.
//!
//! ```text
//! stepcraft-input-probe [--mode solo|doubles|2p|3p|4p|2p-double] [--menu]
//!                       [--debounce MS] [--raw] [--no-window] [--raw-hid]
//! ```
//!
//! `--raw-hid` (Windows, feature `rawhid`) also reads pads through Raw Input,
//! as the game does with `settings.input.raw_hid` on.
//!
//! Uses the default bindings. Each press prints like
//! `P1 Left (L-TEK Dance Pad PRO 03EB:8041 button 1)`. A small window is
//! opened to receive keyboard input (joysticks work without focus).

use std::process::ExitCode;
use std::time::Duration;

use sdl3::event::{Event, WindowEvent};
use stepcraft_config::bindings::{BindingLayer, BindingTable, PlayMode};
use stepcraft_input::backend::sdl::SdlBackend;
use stepcraft_input::{footer_hint, ActionEvent, InputBackend, InputPipeline, RawEvent};

struct Args {
    mode: PlayMode,
    menu: bool,
    debounce_ms: u64,
    raw: bool,
    window: bool,
    raw_hid: bool,
}

fn parse_mode(s: &str) -> Option<PlayMode> {
    Some(
        match s.to_ascii_lowercase().replace(['_', ' '], "-").as_str() {
            "solo" | "single" => PlayMode::Solo,
            "doubles" | "double" => PlayMode::Doubles,
            "2p" | "two" => PlayMode::TwoPlayer,
            "3p" => PlayMode::ThreePlayer,
            "4p" => PlayMode::FourPlayer,
            "2p-double" | "2p-doubles" | "2pd" => PlayMode::TwoPlayerDouble,
            _ => return None,
        },
    )
}

const USAGE: &str =
    "usage: stepcraft-input-probe [--mode solo|doubles|2p|3p|4p|2p-double] [--menu] \
[--debounce MS] [--raw] [--no-window] [--raw-hid]";

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        mode: PlayMode::Solo,
        menu: false,
        debounce_ms: 20,
        raw: false,
        window: true,
        raw_hid: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) => (f.to_string(), Some(v.to_string())),
            None => (arg.clone(), None),
        };
        let mut value = |name: &str| {
            inline
                .clone()
                .or_else(|| it.next())
                .ok_or(format!("{name} needs a value"))
        };
        match flag.as_str() {
            "--mode" | "-m" => {
                let v = value("--mode")?;
                a.mode = parse_mode(&v).ok_or(format!("unknown mode {v:?}"))?;
            }
            "--doubles" => a.mode = PlayMode::Doubles,
            "--menu" => a.menu = true,
            "--debounce" => {
                let v = value("--debounce")?;
                a.debounce_ms = v.parse().map_err(|_| format!("bad --debounce {v:?}"))?;
            }
            "--raw" => a.raw = true,
            "--no-window" => a.window = false,
            "--raw-hid" => a.raw_hid = true,
            "-h" | "--help" => return Err(USAGE.into()),
            other => return Err(format!("unknown argument {other:?}\n{USAGE}")),
        }
    }
    Ok(a)
}

fn list_devices(backend: &SdlBackend) {
    println!("Devices:");
    for d in backend.devices().all_devices() {
        let mut line = format!("  {d}");
        if d.vid != 0 || d.pid != 0 {
            line += &format!("  [{:04X}:{:04X}]", d.vid, d.pid);
        }
        if let Some(slot) = d.xinput_slot() {
            line += &format!("  XInput slot {slot}");
        }
        if let stepcraft_config::bindings::DeviceKey::Hid {
            instance: Some(i), ..
        } = &d.key
        {
            line += &format!("  instance {i}");
        }
        if d.suppressed {
            line += "  (hidden: XInput duplicate)";
        }
        println!("{line}");
    }
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    SdlBackend::allow_background_events();
    let sdl = match sdl3::init() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("SDL init failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    let _window = if args.window {
        let window = sdl.video().map_err(|e| e.to_string()).and_then(|v| {
            v.window("stepcraft-input-probe", 360, 120)
                .build()
                .map_err(|e| e.to_string())
        });
        match window {
            Ok(w) => Some(w),
            Err(e) => {
                eprintln!("no window ({e}); keyboard input disabled");
                None
            }
        }
    } else {
        None
    };
    let mut backend = match SdlBackend::new(&sdl) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("input init failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    if args.raw_hid {
        #[cfg(feature = "rawhid")]
        if let Err(e) = backend.set_raw_hid(true) {
            eprintln!("raw HID: {e}");
        }
        #[cfg(not(feature = "rawhid"))]
        eprintln!("raw HID: built without the `rawhid` feature");
    }
    let mut pump = match sdl.event_pump() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("event pump failed: {e}");
            return ExitCode::FAILURE;
        }
    };

    let table = BindingTable::defaults();
    let mut pipeline = InputPipeline::new(table.clone(), args.mode);
    pipeline
        .debouncer
        .set_window(Duration::from_millis(args.debounce_ms));
    if args.menu {
        pipeline.resolver.set_layer(BindingLayer::Menu);
    }

    println!(
        "Mode {} ({} layer), debounce {} ms. Press buttons; close the window or Ctrl+C to quit.",
        args.mode.label(),
        if args.menu { "menu" } else { "game" },
        args.debounce_ms
    );
    list_devices(&backend);
    println!(
        "Wheel footer: {}",
        footer_hint(&table, args.mode, backend.devices())
    );

    let mut raw = Vec::new();
    let mut actions = Vec::new();
    loop {
        let mut devices_changed = false;
        if let Some(ev) = pump.wait_event_timeout(Duration::from_millis(5)) {
            let mut next = Some(ev);
            while let Some(ev) = next {
                match &ev {
                    Event::Quit { .. } => return ExitCode::SUCCESS,
                    Event::Window {
                        win_event: WindowEvent::FocusLost,
                        ..
                    } => {
                        pipeline.release_all(SdlBackend::now(), &mut actions);
                    }
                    Event::JoyDeviceAdded { .. } | Event::JoyDeviceRemoved { .. } => {
                        devices_changed = true
                    }
                    _ => {}
                }
                backend.handle_event(&ev);
                next = pump.poll_event();
            }
        }
        let known = backend.devices().all_devices().len();
        backend.poll(&mut raw);
        if devices_changed || backend.devices().all_devices().len() != known {
            list_devices(&backend);
            println!(
                "Wheel footer: {}",
                footer_hint(&table, args.mode, backend.devices())
            );
        }

        for ev in &raw {
            if args.raw {
                print_raw(&backend, ev);
            }
            let before = actions.len();
            pipeline.push(std::slice::from_ref(ev), &mut actions);
            for a in &actions[before..] {
                print_action(&backend, a, Some(ev), args.mode);
            }
        }
        raw.clear();
        let before = actions.len();
        pipeline.poll(SdlBackend::now(), &mut actions);
        for a in &actions[before..] {
            print_action(&backend, a, None, args.mode);
        }
        actions.clear();
    }
}

fn print_raw(backend: &SdlBackend, ev: &RawEvent) {
    println!(
        "  raw {} {} {}",
        ev.timestamp,
        if ev.pressed { "down" } else { "up  " },
        backend.devices().get(&ev.device).map_or_else(
            || format!("{:?} {:?}", ev.device, ev.control),
            |d| d.describe_control(&ev.control)
        ),
    );
}

fn print_action(backend: &SdlBackend, a: &ActionEvent, cause: Option<&RawEvent>, mode: PlayMode) {
    let mut s = format!("P{} {:?}", a.player, a.action);
    if mode.is_double() {
        if let Some(c) = a.column() {
            s += &format!(
                " [{} pad, column {}]",
                if a.side == 0 { "left" } else { "right" },
                c + 1
            );
        }
    }
    if !a.pressed {
        s += " released";
    }
    if let Some(ev) = cause {
        let what = backend.devices().get(&ev.device).map_or_else(
            || format!("{:?}", ev.device),
            |d| d.describe_control(&ev.control),
        );
        s += &format!(" ({what})");
    }
    println!("{s}");
}
