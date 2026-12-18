//! Raw HID next to SDL: the ownership rule end to end, with SDL virtual
//! joysticks standing in for the devices SDL sees and a channel standing in
//! for the Windows Raw Input reader. Runs headless on any OS. Only built
//! with `--features sdl,rawhid`.
#![cfg(all(feature = "sdl", feature = "rawhid"))]

use std::sync::mpsc;
use std::time::Duration;

use sdl3::joystick::{Joystick, JoystickId};
use sdl3::sys::joystick as sys;
use sdl3::EventPump;
use stepcraft_config::bindings::{Control, DeviceKey};
use stepcraft_input::backend::rawhid::{
    backend_id, ButtonLayout, HidDeviceInfo, HidMessage, USAGE_GAMEPAD, USAGE_JOYSTICK,
};
use stepcraft_input::backend::sdl::SdlBackend;
use stepcraft_input::{InputBackend, RawEvent, Timestamp};

fn attach(
    name: &'static std::ffi::CStr,
    kind: sys::SDL_JoystickType,
    vid: u16,
    pid: u16,
) -> JoystickId {
    let desc = sys::SDL_VirtualJoystickDesc {
        r#type: kind.0 as u16,
        vendor_id: vid,
        product_id: pid,
        nbuttons: 16,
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

fn hid(handle: u64, vid: u16, pid: u16, usage: u16, path: &str) -> HidDeviceInfo {
    HidDeviceInfo {
        handle,
        vid,
        pid,
        usage_page: 1,
        usage,
        path: path.into(),
        name: Some("Raw device".into()),
        layout: ButtonLayout::simple(16),
    }
}

fn presses(raw: &[RawEvent]) -> Vec<(u64, Control, bool)> {
    raw.iter()
        .map(|e| {
            let tag = match &e.device {
                DeviceKey::Hid { vid, .. } => u64::from(*vid),
                _ => 0,
            };
            (tag, e.control.clone(), e.pressed)
        })
        .collect()
}

#[test]
fn raw_hid_and_sdl_never_both_report() {
    SdlBackend::allow_background_events();
    let sdl = sdl3::init().expect("sdl init");
    let joy = sdl.joystick().expect("joystick subsystem");
    let mut backend = SdlBackend::new(&sdl).expect("backend");
    let mut events = sdl.event_pump().expect("event pump");

    // SDL sees the L-TEK first and reads it.
    let pad_id = attach(
        c"Virtual Dance Pad",
        sys::SDL_JOYSTICK_TYPE_UNKNOWN,
        0x03EB,
        0x8041,
    );
    assert!(pump(&mut events, &mut backend).is_empty());
    let pad = joy.open(pad_id).expect("open pad");
    set(&pad, 0, true);
    assert_eq!(
        presses(&pump(&mut events, &mut backend)),
        vec![(0x03EB, Control::Button(1), true)]
    );

    // Raw HID starts and lists the same pad: SDL hands it over (releasing
    // what SDL held) and the raw reader reports it from now on.
    let (tx, rx) = mpsc::channel();
    backend.set_raw_hid_source(Box::new(rx));
    tx.send(HidMessage::Arrived(hid(
        0x77,
        0x03EB,
        0x8041,
        USAGE_JOYSTICK,
        r"\\?\HID#VID_03EB&PID_8041#7&2a3b4c5d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
    )))
    .unwrap();
    assert_eq!(
        presses(&pump(&mut events, &mut backend)),
        vec![(0x03EB, Control::Button(1), false)]
    );
    let pads: Vec<_> = backend
        .devices()
        .devices()
        .filter(|d| d.vid == 0x03EB)
        .cloned()
        .collect();
    assert_eq!(pads.len(), 1, "{pads:?}");
    assert_eq!(pads[0].backend_id, backend_id(0x77));
    assert_eq!(pads[0].name, "L-TEK Dance Pad PRO");

    // SDL's copy is silent; the raw reports come through, stamped by the
    // reader.
    set(&pad, 0, false);
    set(&pad, 2, true);
    tx.send(HidMessage::Report {
        handle: 0x77,
        report_id: 0,
        pressed: vec![3],
        timestamp: Timestamp::from_millis(5),
    })
    .unwrap();
    let raw = pump(&mut events, &mut backend);
    assert_eq!(presses(&raw), vec![(0x03EB, Control::Button(3), true)]);
    assert_eq!(raw[0].timestamp, Timestamp::from_millis(5));

    // A gamepad SDL maps stays with SDL even though raw HID can read it.
    let gp_id = attach(
        c"Virtual PS Pad",
        sys::SDL_JOYSTICK_TYPE_GAMEPAD,
        0x054C,
        0x09CC,
    );
    tx.send(HidMessage::Arrived(hid(
        0x78,
        0x054C,
        0x09CC,
        USAGE_GAMEPAD,
        r"\\?\HID#VID_054C&PID_09CC#8&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
    )))
    .unwrap();
    pump(&mut events, &mut backend);
    let ps: Vec<_> = backend
        .devices()
        .all_devices()
        .iter()
        .filter(|d| d.vid == 0x054C)
        .cloned()
        .collect();
    assert_eq!(ps.len(), 1, "{ps:?}");
    assert_ne!(ps[0].backend_id, backend_id(0x78), "SDL keeps the gamepad");
    tx.send(HidMessage::Report {
        handle: 0x78,
        report_id: 0,
        pressed: vec![1],
        timestamp: Timestamp::from_millis(6),
    })
    .unwrap();
    assert!(pump(&mut events, &mut backend).is_empty());

    // Raw HID off: its pad is released and SDL reads the pad again.
    backend.set_raw_hid(false).unwrap();
    let raw = pump(&mut events, &mut backend);
    assert_eq!(presses(&raw), vec![(0x03EB, Control::Button(3), false)]);
    let pads: Vec<_> = backend
        .devices()
        .devices()
        .filter(|d| d.vid == 0x03EB)
        .cloned()
        .collect();
    assert_eq!(pads.len(), 1);
    assert_ne!(pads[0].backend_id, backend_id(0x77));
    set(&pad, 2, false);
    set(&pad, 1, true);
    let raw = pump(&mut events, &mut backend);
    assert!(
        presses(&raw).contains(&(0x03EB, Control::Button(2), true)),
        "{raw:?}"
    );

    drop(pad);
    // SAFETY: plain calls with ids SDL gave us.
    unsafe {
        sys::SDL_DetachVirtualJoystick(pad_id.into());
        sys::SDL_DetachVirtualJoystick(gp_id.into());
    }
}
