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
//!   the XInput user index as the hardware slot; the registry then gives
//!   each its player (pads first, PactoTech encoders in their own order,
//!   gamepads on the first free player; see `DeviceRegistry`).
//! * Other devices SDL recognises as gamepads (DirectInput pads, 8BitDo sticks
//!   in Switch / DInput mode, PlayStation pads, ...) are matched by USB VID and
//!   PID like any DirectInput device, never by plug-in order: they report
//!   [`Control::Pad`] buttons on a HID key and never take an XInput slot.
//! * Everything else is raw HID buttons. Devices whose path marks them as the
//!   HID face of an XInput controller (`IG_` / `XInput#`) are reported with
//!   `is_xinput` and so suppressed by the registry.
//!
//! With the `rawhid` feature, [`SdlBackend::set_raw_hid`] runs the Windows
//! raw HID reader inside this backend, sharing its registry: raw HID takes
//! button devices (known pads, unmapped joysticks, devices SDL doesn't list)
//! and SDL keeps XInput and mapped gamepads, so no device is reported twice
//! (see [`super::rawhid`]).
//!
//! Timestamps are SDL event timestamps (nanoseconds of `SDL_GetTicksNS`)
//! converted to microseconds; [`SdlBackend::now`] reads the same clock.
//! [`SdlBackend::set_own_thread`] makes them exact on Windows: SDL reads the
//! keyboard through Raw Input on a thread of its own, and [`super::poller`]
//! reads the controllers between frames.
//! Joystick axes and hats are ignored for now (pads are buttons-only).
//! TODO: map hats of non-gamepad joysticks once `Control` has a hat variant.

use std::collections::HashMap;

use sdl3::event::Event;
use sdl3::gamepad::{Axis, Button, Gamepad};
use sdl3::joystick::{Joystick, JoystickId};
use sdl3::{GamepadSubsystem, JoystickSubsystem, Sdl};
use stepcraft_config::bindings::{Control, DeviceKey, PadButton};

use super::poller::Poller;
#[cfg(feature = "rawhid")]
use super::rawhid::{ForeignDevice, HidMessage, HidSource, RawHidCore, Sink};
use super::{looks_like_xinput, HeldControls, InputBackend};
use crate::event::{RawEvent, Stamp};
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
    /// Reads the controllers between frames. First, so that it ends before
    /// they are closed.
    poller: Option<Poller>,
    /// The last key came from SDL's Raw Input thread.
    raw_key: bool,
    joystick: JoystickSubsystem,
    gamepad: GamepadSubsystem,
    registry: DeviceRegistry,
    held: HeldControls,
    open: HashMap<u32, Opened>,
    queue: Vec<RawEvent>,
    #[cfg(feature = "rawhid")]
    raw: Option<RawHid>,
    /// What each open device is, for the raw HID ownership rule.
    #[cfg(feature = "rawhid")]
    facts: HashMap<u32, ForeignDevice>,
    /// Joysticks left to raw HID (not opened while raw HID lists them).
    #[cfg(feature = "rawhid")]
    left_to_raw: Vec<JoystickId>,
}

/// The raw HID reader and its state, when enabled.
#[cfg(feature = "rawhid")]
struct RawHid {
    source: Box<dyn HidSource>,
    core: RawHidCore,
    scratch: Vec<HidMessage>,
}

impl SdlBackend {
    /// Initialises the joystick and gamepad subsystems and opens every
    /// connected device. Call [`SdlBackend::allow_background_events`] before
    /// `sdl3::init()` if input must work without a focused window.
    pub fn new(sdl: &Sdl) -> Result<Self, String> {
        let joystick = sdl.joystick().map_err(|e| e.to_string())?;
        let gamepad = sdl.gamepad().map_err(|e| e.to_string())?;
        let mut b = SdlBackend {
            poller: None,
            raw_key: false,
            joystick,
            gamepad,
            registry: DeviceRegistry::new(),
            held: HeldControls::default(),
            open: HashMap::new(),
            queue: Vec::new(),
            #[cfg(feature = "rawhid")]
            raw: None,
            #[cfg(feature = "rawhid")]
            facts: HashMap::new(),
            #[cfg(feature = "rawhid")]
            left_to_raw: Vec::new(),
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

    /// Reads the keyboard and the controllers on threads of their own
    /// (`settings.input.own_thread`), so presses are stamped when they
    /// happen. The keyboard part is Windows-only.
    pub fn set_own_thread(&mut self, enabled: bool) -> Result<(), String> {
        #[cfg(windows)]
        sdl3::hint::set("SDL_WINDOWS_RAW_KEYBOARD", if enabled { "1" } else { "0" });
        if !enabled {
            self.poller = None;
        } else if self.poller.is_none() {
            self.poller = Some(Poller::start()?);
            self.update_poller();
        }
        Ok(())
    }

    fn update_poller(&self) {
        if let Some(p) = &self.poller {
            p.set_active(!self.open.is_empty());
        }
    }

    /// How the presses of a device get their time (for the keyboard, how
    /// its last one did).
    pub fn stamp(&self, device: &DeviceKey) -> Stamp {
        if *device == DeviceKey::Keyboard {
            return match (cfg!(windows), self.raw_key) {
                (true, true) => Stamp::Arrival,
                (true, false) => Stamp::Message,
                _ => Stamp::Frame,
            };
        }
        let by_sdl = self
            .registry
            .get(device)
            .and_then(|d| u32::try_from(d.backend_id).ok())
            .is_some_and(|id| self.open.contains_key(&id));
        match (by_sdl, self.poller.is_some()) {
            (false, _) => Stamp::Arrival,
            (true, _) if cfg!(target_os = "linux") => Stamp::System,
            (true, true) => Stamp::Polled,
            (true, false) => Stamp::Frame,
        }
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
                which,
                ..
            } => {
                // Raw Input names the keyboard; window messages don't.
                self.raw_key = *which != 0;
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
        #[cfg(feature = "rawhid")]
        if !as_gamepad && self.raw_lists(&self.foreign_for_id(id, vid, pid, false)) {
            log::info!("{vid:04X}:{pid:04X} (SDL joystick {raw}) is read by raw HID");
            self.left_to_raw.push(id);
            return;
        }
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
                DescriptorKind::Gamepad
            };
            // PactoTech encoders look like Xbox 360 controllers; their USB
            // product name says what they are, so prefer it when SDL shows
            // a generic name.
            let name = match product_name(path.as_deref()) {
                Some(p) if crate::registry::is_pacto_encoder(&p) => p,
                _ => name,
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
        #[cfg(feature = "rawhid")]
        self.facts.insert(
            raw,
            ForeignDevice {
                vid,
                pid,
                path: desc.path.clone(),
                gamepad: matches!(opened, Opened::Gamepad(_)),
            },
        );
        self.registry.connect(desc);
        self.open.insert(raw, opened);
        self.update_poller();
    }

    fn remove_device(&mut self, id: JoystickId, ts: Timestamp) {
        let backend_id = BackendId::from(id.raw());
        if let Some(key) = self.registry.key_for(backend_id).cloned() {
            self.held.release_device(&key, ts, &mut self.queue);
        }
        self.registry.disconnect(backend_id);
        self.open.remove(&id.raw());
        self.update_poller();
        #[cfg(feature = "rawhid")]
        {
            self.facts.remove(&id.raw());
            self.left_to_raw.retain(|j| *j != id);
        }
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

#[cfg(feature = "rawhid")]
impl SdlBackend {
    /// Turns the raw HID reader on or off (`settings.input.raw_hid`). On
    /// Windows it starts the Raw Input reader; elsewhere turning it on fails
    /// (raw HID is Windows-only). Turning it off hands its devices back to
    /// SDL.
    pub fn set_raw_hid(&mut self, enabled: bool) -> Result<(), String> {
        if enabled == self.raw.is_some() {
            return Ok(());
        }
        if !enabled {
            self.stop_raw_hid();
            return Ok(());
        }
        #[cfg(windows)]
        {
            let source = super::rawhid::windows::WinRawHid::start(Self::now)?;
            self.set_raw_hid_source(Box::new(source));
            Ok(())
        }
        #[cfg(not(windows))]
        Err("raw HID input is Windows-only".into())
    }

    /// Runs raw HID from any message source (tests, other platforms).
    pub fn set_raw_hid_source(&mut self, source: Box<dyn HidSource>) {
        self.stop_raw_hid();
        self.raw = Some(RawHid {
            source,
            core: RawHidCore::new(),
            scratch: Vec::new(),
        });
    }

    /// True while raw HID runs.
    pub fn raw_hid_enabled(&self) -> bool {
        self.raw.is_some()
    }

    fn stop_raw_hid(&mut self) {
        let Some(mut raw) = self.raw.take() else {
            return;
        };
        let mut sink = Sink {
            registry: &mut self.registry,
            held: &mut self.held,
            queue: &mut self.queue,
        };
        raw.core.clear(Self::now(), &mut sink);
        for id in std::mem::take(&mut self.left_to_raw) {
            self.add_device(id);
        }
    }

    /// SDL's view of a device, for matching with raw HID.
    fn foreign_for_id(&self, id: JoystickId, vid: u16, pid: u16, gamepad: bool) -> ForeignDevice {
        // SAFETY: SDL_GetJoystickPathForID takes any id (unknown ones give
        // NULL) and returns an SDL-owned string, copied out at once.
        let path = unsafe {
            cstr(sdl3::sys::joystick::SDL_GetJoystickPathForID(
                sdl3::sys::joystick::SDL_JoystickID(id.raw()),
            ))
        };
        ForeignDevice {
            vid,
            pid,
            path,
            gamepad,
        }
    }

    fn raw_lists(&self, fd: &ForeignDevice) -> bool {
        self.raw.as_ref().is_some_and(|r| r.core.lists(fd))
    }

    /// Runs raw HID for one poll: SDL first hands over button devices raw
    /// HID now lists (including ones arriving in this batch), the ownership
    /// rule is re-applied, then the reports are read. Joysticks raw HID no
    /// longer lists are opened by SDL again.
    fn poll_raw_hid(&mut self) {
        let Some(raw) = self.raw.as_mut() else {
            return;
        };
        raw.source.drain(&mut raw.scratch);
        let now = Self::now();
        // 1. Hand over SDL joystick-class devices raw HID lists (counting
        // devices arriving in this batch).
        let arriving = raw
            .scratch
            .iter()
            .any(|m| matches!(m, HidMessage::Arrived(_)));
        let prospective = if arriving {
            let mut p = raw.core.clone();
            let mut scratch_registry = DeviceRegistry::new();
            let mut scratch_held = HeldControls::default();
            let mut scratch_queue = Vec::new();
            let mut sink = Sink {
                registry: &mut scratch_registry,
                held: &mut scratch_held,
                queue: &mut scratch_queue,
            };
            for m in raw
                .scratch
                .iter()
                .filter(|m| matches!(m, HidMessage::Arrived(_)))
            {
                p.handle(m.clone(), &[], &mut sink);
            }
            std::borrow::Cow::Owned(p)
        } else {
            std::borrow::Cow::Borrowed(&raw.core)
        };
        let yield_ids: Vec<u32> = self
            .facts
            .iter()
            .filter(|(id, fd)| {
                !fd.gamepad
                    && matches!(self.open.get(id), Some(Opened::Joystick(_)))
                    && prospective.lists(fd)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in yield_ids {
            let jid = JoystickId::from(sdl3::sys::joystick::SDL_JoystickID(id));
            log::info!("SDL joystick {id} is now read by raw HID");
            self.remove_device(jid, now);
            self.left_to_raw.push(jid);
        }
        // 2. Ownership against SDL's gamepads, then the messages.
        let foreign: Vec<ForeignDevice> =
            self.facts.values().filter(|f| f.gamepad).cloned().collect();
        let Some(raw) = self.raw.as_mut() else {
            return;
        };
        let mut sink = Sink {
            registry: &mut self.registry,
            held: &mut self.held,
            queue: &mut self.queue,
        };
        raw.core.arbitrate(&foreign, now, &mut sink);
        for m in raw.scratch.drain(..) {
            raw.core.handle(m, &foreign, &mut sink);
        }
        // 3. Joysticks raw HID let go of go back to SDL.
        let back: Vec<JoystickId> = self
            .left_to_raw
            .iter()
            .copied()
            .filter(|&id| {
                let vid = self.gamepad.vendor_for_id(id).unwrap_or(0);
                let pid = self.gamepad.product_for_id(id).unwrap_or(0);
                !self.raw_lists(&self.foreign_for_id(id, vid, pid, false))
            })
            .collect();
        for id in back {
            self.left_to_raw.retain(|j| *j != id);
            self.add_device(id);
        }
    }
}

impl InputBackend for SdlBackend {
    fn name(&self) -> &str {
        "sdl"
    }

    fn poll(&mut self, out: &mut Vec<RawEvent>) {
        #[cfg(feature = "rawhid")]
        self.poll_raw_hid();
        // Controllers that moved to another player let go of what they held.
        let rekeyed = self.registry.take_rekeyed();
        if !rekeyed.is_empty() {
            let now = Self::now();
            for key in rekeyed {
                self.held.release_device(&key, now, &mut self.queue);
            }
        }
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
/// The USB product string of a device by its HID path (Windows with the
/// `rawhid` feature; `None` elsewhere).
fn product_name(path: Option<&str>) -> Option<String> {
    #[cfg(all(windows, feature = "rawhid"))]
    {
        path.and_then(super::rawhid::windows::product_string)
    }
    #[cfg(not(all(windows, feature = "rawhid")))]
    {
        let _ = path;
        None
    }
}

fn is_xinput_gamepad(name: &str, path: Option<&str>) -> bool {
    path.is_some_and(looks_like_xinput) || name.starts_with("XInput Controller")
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
