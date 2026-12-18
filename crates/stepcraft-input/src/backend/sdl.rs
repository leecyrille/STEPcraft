//! SDL3 backend: joysticks, gamepads and keyboard (feature `sdl`).
//!
//! SDL's event pump belongs to the window loop, so this backend does not own
//! it: feed every SDL event to [`SdlBackend::handle_event`] and call
//! [`InputBackend::poll`] once per frame to collect the [`RawEvent`]s.
//!
//! Device classes:
//! * Devices in the known-device table (e.g. the L-TEK pad) are always raw
//!   HID: [`Control::Button`] numbered 1-based as Windows shows them, even if
//!   SDL has a gamepad mapping for them.
//! * Real XInput controllers (SDL reaches them through Windows' XInput, so
//!   their path or name says so) are XInput-class: [`Control::Pad`] with
//!   `slot` = the XInput user index. XInput controllers keep their own player
//!   order: the first is P1, the second P2 and so on, whatever else is
//!   plugged in.
//! * Other devices SDL recognises as gamepads (DirectInput pads, 8BitDo sticks
//!   in Switch / DInput mode, PlayStation pads, ...) are matched by USB VID and
//!   PID like any DirectInput device, never by plug-in order: they report
//!   [`Control::Pad`] buttons on a HID key and never take an XInput slot.
//! * Everything else is raw HID buttons. Devices whose path marks them as the
//!   HID face of an XInput controller (`IG_` / `XInput#`) are reported with
//!   `is_xinput` and so suppressed by the registry.
//!
//! Timestamps are SDL event timestamps (nanoseconds of `SDL_GetTicksNS`)
//! converted to microseconds; [`SdlBackend::now`] reads the same clock.
//! Joystick axes and hats are ignored for now (pads are buttons-only).
//! TODO: map hats of non-gamepad joysticks once `Control` has a hat variant.

use std::collections::HashMap;

use sdl3::event::Event;
use sdl3::gamepad::{Axis, Button, Gamepad};
use sdl3::joystick::{Joystick, JoystickId};
use sdl3::{GamepadSubsystem, JoystickSubsystem, Sdl};
use stepcraft_config::bindings::{Control, PadButton};

use super::{HeldControls, InputBackend};
use crate::event::RawEvent;
use crate::known::known_device;
use crate::registry::{BackendId, DescriptorKind, DeviceDescriptor, DeviceRegistry};
use crate::time::Timestamp;

/// Backend id used for the keyboard (SDL joystick ids are 32-bit).
const KEYBOARD_ID: BackendId = u64::MAX;
/// Trigger travel (of 32767) that counts as pressed / released (hysteresis).
const TRIGGER_PRESS: i16 = 16_000;
const TRIGGER_RELEASE: i16 = 8_000;

enum Opened {
    /// XInput-class device opened through the gamepad API.
    Gamepad(#[allow(dead_code)] Gamepad),
    /// Raw HID button device.
    Joystick(#[allow(dead_code)] Joystick),
}

/// SDL3 input backend. See the module docs.
pub struct SdlBackend {
    joystick: JoystickSubsystem,
    gamepad: GamepadSubsystem,
    registry: DeviceRegistry,
    held: HeldControls,
    open: HashMap<u32, Opened>,
    queue: Vec<RawEvent>,
}

impl SdlBackend {
    /// Initialises the joystick and gamepad subsystems and opens every
    /// connected device. Call [`SdlBackend::allow_background_events`] before
    /// `sdl3::init()` if input must work without a focused window.
    pub fn new(sdl: &Sdl) -> Result<Self, String> {
        let joystick = sdl.joystick().map_err(|e| e.to_string())?;
        let gamepad = sdl.gamepad().map_err(|e| e.to_string())?;
        let mut b = SdlBackend {
            joystick,
            gamepad,
            registry: DeviceRegistry::new(),
            held: HeldControls::default(),
            open: HashMap::new(),
            queue: Vec::new(),
        };
        b.registry.connect(DeviceDescriptor::keyboard(KEYBOARD_ID));
        for id in b.joystick.joysticks().map_err(|e| e.to_string())? {
            b.add_device(id);
        }
        Ok(b)
    }

    /// Sets the SDL hint that keeps joystick events flowing when no window has
    /// focus (needed by the console probe). Call before `sdl3::init()`.
    pub fn allow_background_events() {
        sdl3::hint::set("SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", "1");
    }

    /// The backend clock: SDL's monotonic tick counter, in microseconds.
    pub fn now() -> Timestamp {
        // SAFETY: SDL_GetTicksNS takes no arguments, has no preconditions and
        // may be called at any time, even before SDL_Init.
        Timestamp::from_nanos(unsafe { sdl3::sys::timer::SDL_GetTicksNS() })
    }

    /// Feeds one SDL event. Returns true if it was an input event this
    /// backend consumed (device add/remove, button, trigger or key).
    pub fn handle_event(&mut self, event: &Event) -> bool {
        match event {
            Event::JoyDeviceAdded { which, .. } => {
                self.add_device(*which);
                true
            }
            Event::JoyDeviceRemoved { which, timestamp } => {
                self.remove_device(*which, Timestamp::from_nanos(*timestamp));
                true
            }
            Event::JoyButtonDown {
                which,
                button_idx,
                timestamp,
            } => self.joy_button(*which, *button_idx, true, *timestamp),
            Event::JoyButtonUp {
                which,
                button_idx,
                timestamp,
            } => self.joy_button(*which, *button_idx, false, *timestamp),
            Event::GamepadButtonDown {
                which,
                button,
                timestamp,
            } => self.pad_button(*which, *button, true, *timestamp),
            Event::GamepadButtonUp {
                which,
                button,
                timestamp,
            } => self.pad_button(*which, *button, false, *timestamp),
            Event::GamepadAxisMotion {
                which,
                axis,
                value,
                timestamp,
            } => self.pad_axis(*which, *axis, *value, *timestamp),
            Event::KeyDown {
                keycode: Some(k),
                repeat: false,
                timestamp,
                ..
            } => {
                self.key(k.name(), true, *timestamp);
                true
            }
            Event::KeyUp {
                keycode: Some(k),
                timestamp,
                ..
            } => {
                self.key(k.name(), false, *timestamp);
                true
            }
            _ => false,
        }
    }

    fn add_device(&mut self, id: JoystickId) {
        let raw = id.raw();
        if self.open.contains_key(&raw) {
            return; // SDL also reports devices present at startup as added
        }
        let vid = self.gamepad.vendor_for_id(id).unwrap_or(0);
        let pid = self.gamepad.product_for_id(id).unwrap_or(0);
        let as_gamepad = known_device(vid, pid).is_none() && self.gamepad.is_gamepad(id);
        let (desc, opened) = if as_gamepad {
            let pad = match self.gamepad.open(id) {
                Ok(p) => p,
                Err(e) => return log::warn!("cannot open gamepad {raw}: {e}"),
            };
            let name = pad.name().unwrap_or_else(|| "Gamepad".into());
            let path = pad.path();
            let xinput = is_xinput_gamepad(&name, path.as_deref());
            log::debug!(
                "gamepad {name:?} {vid:04X}:{pid:04X} path {path:?} player {:?}: {}",
                pad.player_index(),
                if xinput { "XInput" } else { "DirectInput" }
            );
            let kind = if xinput {
                DescriptorKind::XInput {
                    slot: pad.player_index().and_then(|i| u8::try_from(i).ok()),
                }
            } else {
                // A DirectInput gamepad: matched by VID/PID, never by order.
                DescriptorKind::Hid { is_xinput: false }
            };
            let desc = DeviceDescriptor {
                backend_id: raw.into(),
                name,
                vid,
                pid,
                serial: pad.serial_number(),
                path,
                kind,
            };
            (desc, Opened::Gamepad(pad))
        } else {
            let joy = match self.joystick.open(id) {
                Ok(j) => j,
                Err(e) => return log::warn!("cannot open joystick {raw}: {e}"),
            };
            let ptr = joy.raw();
            // SAFETY: `ptr` comes from a successfully opened `Joystick` that
            // outlives these calls; the getters only read device info and
            // return NULL-able strings owned by SDL, copied out immediately.
            let (serial, path) = unsafe {
                (
                    cstr(sdl3::sys::joystick::SDL_GetJoystickSerial(ptr)),
                    cstr(sdl3::sys::joystick::SDL_GetJoystickPath(ptr)),
                )
            };
            let is_xinput = path.as_deref().is_some_and(looks_like_xinput);
            let desc = DeviceDescriptor {
                backend_id: raw.into(),
                name: joy.name(),
                vid,
                pid,
                serial,
                path,
                kind: DescriptorKind::Hid { is_xinput },
            };
            (desc, Opened::Joystick(joy))
        };
        self.registry.connect(desc);
        self.open.insert(raw, opened);
    }

    fn remove_device(&mut self, id: JoystickId, ts: Timestamp) {
        let backend_id = BackendId::from(id.raw());
        if let Some(key) = self.registry.key_for(backend_id).cloned() {
            self.held.release_device(&key, ts, &mut self.queue);
        }
        self.registry.disconnect(backend_id);
        self.open.remove(&id.raw());
    }

    fn joy_button(&mut self, id: JoystickId, idx: u8, pressed: bool, ns: u64) -> bool {
        // Gamepad-class devices also emit joystick events; use only theirs.
        if !matches!(self.open.get(&id.raw()), Some(Opened::Joystick(_))) {
            return false;
        }
        self.emit(
            id.raw().into(),
            Control::Button(u16::from(idx) + 1),
            pressed,
            ns,
        );
        true
    }

    fn pad_button(&mut self, id: JoystickId, button: Button, pressed: bool, ns: u64) -> bool {
        if !matches!(self.open.get(&id.raw()), Some(Opened::Gamepad(_))) {
            return false;
        }
        let Some(b) = pad_button(button) else {
            return false;
        };
        self.emit(id.raw().into(), Control::Pad(b), pressed, ns);
        true
    }

    fn pad_axis(&mut self, id: JoystickId, axis: Axis, value: i16, ns: u64) -> bool {
        if !matches!(self.open.get(&id.raw()), Some(Opened::Gamepad(_))) {
            return false;
        }
        let b = match axis {
            Axis::TriggerLeft => PadButton::LeftTrigger,
            Axis::TriggerRight => PadButton::RightTrigger,
            _ => return false,
        };
        if value >= TRIGGER_PRESS {
            self.emit(id.raw().into(), Control::Pad(b), true, ns);
        } else if value <= TRIGGER_RELEASE {
            self.emit(id.raw().into(), Control::Pad(b), false, ns);
        }
        true
    }

    fn key(&mut self, name: String, pressed: bool, ns: u64) {
        if !name.is_empty() {
            self.emit(KEYBOARD_ID, Control::Key(name), pressed, ns);
        }
    }

    fn emit(&mut self, backend_id: BackendId, control: Control, pressed: bool, ns: u64) {
        let Some(device) = self.registry.key_for(backend_id).cloned() else {
            return;
        };
        if self.held.update(&device, &control, pressed) {
            self.queue.push(RawEvent {
                device,
                control,
                pressed,
                timestamp: Timestamp::from_nanos(ns),
            });
        }
    }
}

impl SdlBackend {
    /// The registry, to update the mouse list from a [`crate::MouseSource`].
    pub fn registry_mut(&mut self) -> &mut DeviceRegistry {
        &mut self.registry
    }

    /// Mice SDL knows about: (SDL mouse id, name). On Windows the id is the
    /// raw-input handle, the same id [`crate::mouse::MouseInfo::backend_id`]
    /// uses there, so names can be matched up.
    pub fn sdl_mice() -> Vec<(u64, String)> {
        let mut out = Vec::new();
        let mut count: std::ffi::c_int = 0;
        // SAFETY: SDL_GetMice returns NULL or an SDL-allocated array of
        // `count` ids, which we copy and free with SDL_free; the names are
        // SDL-owned strings copied out immediately by `cstr`.
        unsafe {
            let ids = sdl3::sys::mouse::SDL_GetMice(&mut count);
            if ids.is_null() {
                return out;
            }
            for i in 0..usize::try_from(count).unwrap_or(0) {
                let id = *ids.add(i);
                let name = cstr(sdl3::sys::mouse::SDL_GetMouseNameForID(id))
                    .unwrap_or_else(|| "Mouse".into());
                out.push((u64::from(id.0), name));
            }
            sdl3::sys::stdinc::SDL_free(ids.cast());
        }
        out
    }
}

impl InputBackend for SdlBackend {
    fn name(&self) -> &str {
        "sdl"
    }

    fn poll(&mut self, out: &mut Vec<RawEvent>) {
        // Keep the queue in time order even if SDL interleaves sources.
        self.queue.sort_by_key(|e| e.timestamp);
        out.append(&mut self.queue);
    }

    fn devices(&self) -> &DeviceRegistry {
        &self.registry
    }
}

/// A gamepad SDL reaches through Windows' XInput: its path marks it as XInput
/// (`IG_` HID collection or SDL's `XInput#N`), or SDL's XInput driver named it.
fn is_xinput_gamepad(name: &str, path: Option<&str>) -> bool {
    path.is_some_and(looks_like_xinput) || name.starts_with("XInput Controller")
}

/// Windows marks the HID face of an XInput controller with `IG_` in its
/// device path; SDL's own XInput driver uses paths starting `XInput#`.
fn looks_like_xinput(path: &str) -> bool {
    let p = path.to_ascii_uppercase();
    p.contains("&IG_") || p.starts_with("XINPUT#")
}

/// Copies a NULL-able, SDL-owned C string.
///
/// # Safety
/// `p` must be NULL or point to a valid NUL-terminated string.
unsafe fn cstr(p: *const std::ffi::c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: non-null and NUL-terminated per this function's contract.
    let s = unsafe { std::ffi::CStr::from_ptr(p) }
        .to_string_lossy()
        .into_owned();
    (!s.is_empty()).then_some(s)
}

fn pad_button(b: Button) -> Option<PadButton> {
    Some(match b {
        Button::DPadLeft => PadButton::DpadLeft,
        Button::DPadDown => PadButton::DpadDown,
        Button::DPadUp => PadButton::DpadUp,
        Button::DPadRight => PadButton::DpadRight,
        Button::West => PadButton::West,
        Button::South => PadButton::South,
        Button::East => PadButton::East,
        Button::North => PadButton::North,
        Button::Start => PadButton::Start,
        Button::Back => PadButton::Back,
        Button::LeftShoulder => PadButton::LeftShoulder,
        Button::RightShoulder => PadButton::RightShoulder,
        Button::LeftStick => PadButton::LeftStick,
        Button::RightStick => PadButton::RightStick,
        Button::Guide => PadButton::Guide,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xinput_gamepads_by_path_or_name() {
        assert!(is_xinput_gamepad("Controller", Some("XInput#2")));
        assert!(is_xinput_gamepad(
            "4000T",
            Some(r"\\?\HID#VID_1209&PID_50C7&IG_06#9&abc")
        ));
        assert!(is_xinput_gamepad("XInput Controller #1", None));
        assert!(!is_xinput_gamepad(
            "8BitDo Pro 2",
            Some(r"\\?\HID#VID_2DC8&PID_6006#8&def")
        ));
        assert!(!is_xinput_gamepad("PS4 Controller", None));
    }

    #[test]
    fn xinput_paths() {
        assert!(looks_like_xinput(r"\\?\HID#VID_045E&PID_028E&IG_00#7&1234"));
        assert!(looks_like_xinput("XInput#0"));
        assert!(!looks_like_xinput(r"\\?\HID#VID_03EB&PID_8041#6&abc"));
        assert!(!looks_like_xinput("/dev/input/event5"));
    }

    #[test]
    fn button_map() {
        assert_eq!(pad_button(Button::South), Some(PadButton::South));
        assert_eq!(pad_button(Button::Misc1), None);
    }
}
