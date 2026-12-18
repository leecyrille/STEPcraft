//! End-to-end SDL backend test with SDL virtual joysticks: a fake L-TEK pad
//! (raw HID buttons) and a fake XInput-style gamepad, live at the same time.
//! Runs headless (no video). Only built with `--features sdl`.
#![cfg(feature = "sdl")]

use std::time::Duration;

use sdl3::joystick::{Joystick, JoystickId};
use sdl3::sys::joystick as sys;
use sdl3::EventPump;
use stepcraft_config::bindings::{Action, BindingTable, Control, DeviceKey, PadButton, PlayMode};
use stepcraft_input::backend::sdl::SdlBackend;
use stepcraft_input::{ActionEvent, InputBackend, InputPipeline, RawEvent};

fn attach(
    name: &'static std::ffi::CStr,
    kind: sys::SDL_JoystickType,
    vid: u16,
    pid: u16,
    buttons: u16,
) -> JoystickId {
    let desc = sys::SDL_VirtualJoystickDesc {
        r#type: kind.0 as u16,
        vendor_id: vid,
        product_id: pid,
        nbuttons: buttons,
        name: name.as_ptr(),
        ..Default::default()
    };
    // SAFETY: `desc` is fully initialised (version set by Default) and `name`
    // is a 'static NUL-terminated string; SDL copies what it needs.
    let id = unsafe { sys::SDL_AttachVirtualJoystick(&desc) };
    assert_ne!(id.0, 0, "attach virtual joystick: {}", sdl3::get_error());
    JoystickId::from(id)
}

fn pump(pump: &mut EventPump, backend: &mut SdlBackend) -> Vec<RawEvent> {
    for _ in 0..5 {
        pump.pump_events();
        while let Some(ev) = pump.poll_event() {
            backend.handle_event(&ev);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let mut out = vec![];
    backend.poll(&mut out);
    out
}

fn set(j: &Joystick, button: u32, down: bool) {
    j.set_virtual_button(button, down)
        .expect("set virtual button");
}

#[test]
fn ltek_and_gamepad_through_sdl() {
    SdlBackend::allow_background_events();
    let sdl = sdl3::init().expect("sdl init");
    let joy = sdl.joystick().expect("joystick subsystem");
    let mut backend = SdlBackend::new(&sdl).expect("backend");
    let mut events = sdl.event_pump().expect("event pump");

    let pad_id = attach(
        c"Virtual Dance Pad",
        sys::SDL_JOYSTICK_TYPE_UNKNOWN,
        0x03EB,
        0x8041,
        16,
    );
    let gp_id = attach(
        // Named like SDL's XInput driver names real XInput pads, so it is
        // XInput-class (other gamepads are matched by VID/PID instead).
        c"XInput Controller #1",
        sys::SDL_JOYSTICK_TYPE_GAMEPAD,
        0x045E,
        0x028E,
        15,
    );
    assert!(pump(&mut events, &mut backend).is_empty());

    let ltek = backend
        .devices()
        .devices()
        .find(|d| d.vid == 0x03EB)
        .expect("L-TEK registered")
        .clone();
    assert_eq!(ltek.name, "L-TEK Dance Pad PRO");
    assert!(matches!(
        ltek.key,
        DeviceKey::Hid {
            vid: 0x03EB,
            pid: 0x8041,
            ..
        }
    ));
    let gp = backend
        .devices()
        .devices()
        .find(|d| d.vid == 0x045E)
        .expect("gamepad registered")
        .clone();
    let DeviceKey::XInput { slot } = gp.key else {
        panic!("gamepad should be XInput-class: {gp:?}")
    };

    let pad = joy.open(pad_id).expect("open pad");
    let stick = joy.open(gp_id).expect("open gamepad");
    let mut pipeline = InputPipeline::new(BindingTable::defaults(), PlayMode::Solo);
    let mut actions: Vec<ActionEvent> = vec![];

    // Pad button 1 (index 0) = Left; gamepad South (A) = Down.
    set(&pad, 0, true);
    set(&stick, 0, true);
    let raw = pump(&mut events, &mut backend);
    assert!(raw
        .iter()
        .any(|e| e.device == ltek.key && e.control == Control::Button(1) && e.pressed));
    assert!(raw
        .iter()
        .any(|e| e.device == (DeviceKey::XInput { slot })
            && e.control == Control::Pad(PadButton::South)));
    assert!(
        !raw.iter()
            .any(|e| e.device == gp.key && matches!(e.control, Control::Button(_))),
        "gamepad must not also report raw joystick buttons"
    );
    pipeline.push(&raw, &mut actions);
    let pressed: Vec<_> = actions
        .iter()
        .map(|a| (a.player, a.action, a.pressed))
        .collect();
    assert!(pressed.contains(&(1, Action::Left, true)), "{pressed:?}");
    // Defaults bind XInput slot N to mapping P(N+1); SOLO routes all to P1.
    assert!(
        pressed.contains(&(1, Action::Down, true)),
        "slot {slot}: {pressed:?}"
    );

    // Unplugging the pad releases its held button.
    drop(pad);
    // SAFETY: plain call with an id SDL gave us.
    assert!(unsafe { sys::SDL_DetachVirtualJoystick(pad_id.into()) });
    let raw = pump(&mut events, &mut backend);
    assert!(raw
        .iter()
        .any(|e| e.device == ltek.key && e.control == Control::Button(1) && !e.pressed));
    assert!(backend.devices().get(&ltek.key).is_none());
    drop(stick);
}
