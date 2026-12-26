//! How exact a controller's press times are, read once a frame and on a
//! thread of its own (`SdlBackend::set_own_thread`): an SDL virtual joystick
//! pressed at known times while frames go by at 60 a second. Runs headless on
//! any OS; `--nocapture` prints the numbers. Only built with `--features sdl`.
#![cfg(feature = "sdl")]

use std::time::Duration;

use sdl3::sys::joystick as sys;
use sdl3::EventPump;
use stepcraft_input::backend::sdl::SdlBackend;
use stepcraft_input::{InputBackend, Stamp};

const PRESSES: u64 = 60;
const FRAME: Duration = Duration::from_micros(16_667);

/// How late each press was stamped, ms, smallest first.
fn lateness(events: &mut EventPump, backend: &mut SdlBackend, joystick: u32) -> Vec<f64> {
    let presser = std::thread::spawn(move || {
        let mut at = Vec::new();
        for n in 0..PRESSES {
            // Uneven gaps, so presses fall anywhere in a frame.
            std::thread::sleep(Duration::from_micros(17_000 + n * 7_919 % 16_667));
            for down in [true, false] {
                // SAFETY: SDL looks the joystick up under its own lock, and
                // both calls may come from any thread.
                let set = unsafe {
                    let j = sys::SDL_GetJoystickFromID(sys::SDL_JoystickID(joystick));
                    sys::SDL_SetJoystickVirtualButton(j, 0, down)
                };
                assert!(set, "{}", sdl3::get_error());
                if down {
                    at.push(SdlBackend::now().as_micros());
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
        at
    });
    let mut out = Vec::new();
    while !presser.is_finished() {
        std::thread::sleep(FRAME);
        for e in events.poll_iter() {
            backend.handle_event(&e);
        }
        backend.poll(&mut out);
    }
    let pressed = presser.join().expect("presser");
    let stamped: Vec<u64> = out
        .iter()
        .filter(|e| e.pressed)
        .map(|e| e.timestamp.as_micros())
        .collect();
    assert_eq!(stamped.len(), pressed.len(), "every press arrives once");
    let mut late: Vec<f64> = pressed
        .iter()
        .zip(&stamped)
        .map(|(p, s)| (*s as f64 - *p as f64) / 1000.0)
        .collect();
    late.sort_by(f64::total_cmp);
    late
}

#[test]
fn own_thread_stamps_controllers_when_pressed() {
    SdlBackend::allow_background_events();
    let sdl = sdl3::init().expect("sdl init");
    let mut backend = SdlBackend::new(&sdl).expect("backend");
    let mut events = sdl.event_pump().expect("event pump");
    let desc = sys::SDL_VirtualJoystickDesc {
        r#type: sys::SDL_JOYSTICK_TYPE_UNKNOWN.0 as u16,
        vendor_id: 0x03EB,
        product_id: 0x8041,
        nbuttons: 16,
        name: c"Virtual Dance Pad".as_ptr(),
        ..Default::default()
    };
    // SAFETY: `desc` is fully initialised and its name is 'static; SDL copies
    // what it needs.
    let id = unsafe { sys::SDL_AttachVirtualJoystick(&desc) };
    assert_ne!(id.0, 0, "attach: {}", sdl3::get_error());
    for e in events.poll_iter() {
        backend.handle_event(&e);
    }
    let pad = backend.devices().by_backend_id(id.0.into());
    let pad = pad.expect("pad").key.clone();

    let frame = lateness(&mut events, &mut backend, id.0);
    backend.set_own_thread(true).expect("own thread");
    if !cfg!(target_os = "linux") {
        assert_eq!(backend.stamp(&pad), Stamp::Polled);
    }
    let own = lateness(&mut events, &mut backend, id.0);
    let show = |name: &str, l: &[f64]| {
        let mean = l.iter().sum::<f64>() / l.len() as f64;
        println!(
            "{name}: mean {mean:.2} ms, median {:.2}, 95% under {:.2}, most {:.2}",
            l[l.len() / 2],
            l[l.len() * 95 / 100],
            l[l.len() - 1]
        );
        l[l.len() / 2]
    };
    let (before, after) = (show("once a frame", &frame), show("own thread", &own));
    assert!(after < before / 2.0, "{after} ms against {before} ms");
}
