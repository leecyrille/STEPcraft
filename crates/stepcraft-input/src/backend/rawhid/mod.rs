//! Raw HID backend (feature `rawhid`): HID joysticks and gamepads read
//! straight from Windows Raw Input (`WM_INPUT`, `RIDEV_INPUTSINK`, HID usage
//! page 1, usages 4 joystick and 5 gamepad), for pads SDL doesn't expose or
//! can't tell apart.
//!
//! * **Same types as SDL.** Devices are registered with a
//!   [`DeviceDescriptor`] in a [`DeviceRegistry`] and report
//!   [`Control::Button`] numbered by HID button usage (usage 1 = button 1,
//!   as Windows' Game Controllers panel and the SDL backend count them), so
//!   bindings move between the backends unchanged.
//! * **Timestamps at receipt.** The reader thread stamps each report with the
//!   game's input clock (the function given to it; the game passes SDL's
//!   tick clock) the moment `GetMessageW` hands it over.
//! * **Stable instances.** The instance of a raw HID key is its device
//!   interface path, normalized by [`instance_id`]
//!   (`HID#VID_03EB&PID_8041#7&2A3B4C5D&0&0000`): it names the USB port, so
//!   two identical pads keep their own bindings whatever order they are
//!   plugged in. (Serial numbers are not used: cheap identical pads often
//!   share one.) A lone pad still binds without an instance (see
//!   [`DeviceRegistry::binding_key`]).
//! * **XInput faces suppressed.** A path with `IG_` is the HID face of an
//!   XInput controller; it is registered with `is_xinput`, so the registry
//!   hides it like the SDL backend does (and normally SDL keeps it anyway,
//!   see below).
//!
//! ## Ownership: never both
//!
//! When raw HID runs next to SDL ([`crate::backend::sdl::SdlBackend`] with
//! raw HID enabled) every device is reported by exactly one of them:
//!
//! * **SDL keeps** XInput controllers (and their `IG_` HID faces) and every
//!   gamepad SDL has a mapping for (DirectInput pads, PlayStation pads,
//!   8BitDo in DInput mode): they report standard [`Control::Pad`] buttons,
//!   which raw HID can't produce.
//! * **Raw HID takes** every other HID joystick / gamepad: known dance pads
//!   and the joysticks SDL would report as plain buttons (whose button
//!   numbers are the same either way), plus devices SDL doesn't list at all.
//!   SDL skips (or, when it opened the device first, closes) a button
//!   device while raw HID lists it.
//!
//! The two sides match a device by normalized interface path (SDL's
//! DirectInput and HIDAPI paths are the same `\\?\HID#...` path), or by
//! VID/PID when SDL has no such path (e.g. `XInput#0`). [`RawHidCore::arbitrate`]
//! re-applies the rule every poll, so hot-plug order doesn't matter: a raw
//! device whose SDL gamepad twin appears is dropped (its held buttons
//! released), and taken back when that twin goes. SDL's own Raw Input
//! joystick driver (`SDL_JOYSTICK_RAWINPUT`) is off by default and StepStream
//! never turns it on, so the two never compete for the Raw Input
//! registration either.
//!
//! The platform-free part ([`RawHidCore`], [`ButtonLayout`], [`instance_id`],
//! the ownership rule) is plain logic tested on every OS; the Windows reader
//! ([`windows::WinRawHid`], cfg(windows)) only moves bytes: it asks
//! `HidP_GetUsages` (with the device's preparsed data) which buttons a
//! report holds and `HidP_GetButtonCaps` which buttons each report ID
//! carries.

use stepcraft_config::bindings::{Control, DeviceKey};

use super::{looks_like_xinput, HeldControls, InputBackend};
use crate::event::RawEvent;
use crate::registry::{BackendId, DescriptorKind, DeviceDescriptor, DeviceRegistry};
use crate::time::Timestamp;

#[cfg(windows)]
pub mod windows;

/// Backend ids of raw HID devices: this tag plus the Raw Input handle's low
/// 32 bits (SDL joystick ids are 32-bit, the SDL keyboard is `u64::MAX`).
pub const RAW_HID_ID_TAG: BackendId = 0x5248_0000_0000_0000;

/// The backend id for a Raw Input device handle.
pub fn backend_id(handle: u64) -> BackendId {
    RAW_HID_ID_TAG | (handle & 0xFFFF_FFFF)
}

/// HID usage page 1 (generic desktop) usages read: joystick and gamepad.
pub const USAGE_PAGE_GENERIC: u16 = 0x01;
pub const USAGE_JOYSTICK: u16 = 0x04;
pub const USAGE_GAMEPAD: u16 = 0x05;
/// HID usage page 9: buttons (usage n = button n).
pub const USAGE_PAGE_BUTTON: u16 = 0x09;

/// Normalizes a Windows device interface path into a stable instance id:
/// upper case, without the `\\?\` prefix and the interface class GUID, so
/// Raw Input's `\\?\HID#VID_03EB&PID_8041#7&2a3b&0&0000#{4d1e55b2-...}` and
/// DirectInput's upper-case spelling of it give the same id. Other paths
/// are only trimmed and upper-cased.
pub fn instance_id(path: &str) -> String {
    let mut p = path.trim().to_ascii_uppercase();
    for prefix in [r"\\?\", r"\\.\", r"\??\"] {
        if let Some(rest) = p.strip_prefix(prefix) {
            p = rest.to_string();
            break;
        }
    }
    if let Some(i) = p.rfind("#{") {
        if p.ends_with('}') {
            p.truncate(i);
        }
    }
    p
}

/// True for a Windows HID device interface path (in any spelling).
fn is_hid_path(path: &str) -> bool {
    instance_id(path).starts_with("HID#")
}

/// Which buttons (HID usages on the button page) each input report ID
/// carries, from `HidP_GetButtonCaps`. A report only updates the buttons of
/// its own report ID; buttons in other reports keep their state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ButtonLayout {
    /// (report ID, first usage, last usage), inclusive.
    pub ranges: Vec<(u8, u16, u16)>,
}

impl ButtonLayout {
    /// A layout with one report (ID 0, no report IDs) of buttons 1..=n.
    pub fn simple(n: u16) -> Self {
        ButtonLayout {
            ranges: vec![(0, 1, n)],
        }
    }

    /// True if a report with `report_id` carries button `usage`. An empty
    /// layout (caps unknown) carries every button in every report.
    pub fn covers(&self, report_id: u8, usage: u16) -> bool {
        self.ranges.is_empty()
            || self
                .ranges
                .iter()
                .any(|&(id, lo, hi)| id == report_id && (lo..=hi).contains(&usage))
    }

    /// True if any report carries buttons.
    pub fn has_buttons(&self) -> bool {
        self.ranges.is_empty() || self.ranges.iter().any(|&(_, lo, hi)| lo <= hi)
    }
}

/// A HID game controller as the reader found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidDeviceInfo {
    /// Raw Input device handle (as a number).
    pub handle: u64,
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    /// Device interface path (`RIDI_DEVICENAME`).
    pub path: String,
    /// Product string, if the device has one.
    pub name: Option<String>,
    pub layout: ButtonLayout,
}

impl HidDeviceInfo {
    /// True for the generic-desktop joystick / gamepad collections this
    /// backend reads.
    pub fn is_game_controller(&self) -> bool {
        self.usage_page == USAGE_PAGE_GENERIC
            && matches!(self.usage, USAGE_JOYSTICK | USAGE_GAMEPAD)
    }

    fn descriptor(&self) -> DeviceDescriptor {
        DeviceDescriptor {
            backend_id: backend_id(self.handle),
            name: self
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| "HID game controller".into()),
            vid: self.vid,
            pid: self.pid,
            // Path, not serial: see the module docs ("Stable instances").
            serial: None,
            path: Some(instance_id(&self.path)),
            kind: DescriptorKind::Hid {
                is_xinput: looks_like_xinput(&self.path),
            },
        }
    }
}

/// What the reader sends: devices coming and going, and input reports with
/// the buttons they hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HidMessage {
    Arrived(HidDeviceInfo),
    Removed {
        handle: u64,
        timestamp: Timestamp,
    },
    Report {
        handle: u64,
        /// The report's first byte (0 when the device has no report IDs).
        report_id: u8,
        /// Button usages that are down in this report (`HidP_GetUsages`).
        pressed: Vec<u16>,
        timestamp: Timestamp,
    },
}

/// A source of [`HidMessage`]s (the Windows reader thread, or a test).
pub trait HidSource {
    /// Appends every message received since the last call, in order.
    fn drain(&mut self, out: &mut Vec<HidMessage>);
}

impl HidSource for std::sync::mpsc::Receiver<HidMessage> {
    fn drain(&mut self, out: &mut Vec<HidMessage>) {
        while let Ok(m) = self.try_recv() {
            out.push(m);
        }
    }
}

/// A device as another backend (SDL) reports it, for the ownership rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignDevice {
    pub vid: u16,
    pub pid: u16,
    pub path: Option<String>,
    /// SDL reports it as a gamepad (XInput or a mapped DirectInput pad), so
    /// SDL keeps it.
    pub gamepad: bool,
}

/// True if the raw device and the other backend's device are the same
/// physical device: same normalized interface path, or, when the other
/// side has no HID path, the same (non-zero) VID/PID.
pub fn same_device(raw_vid: u16, raw_pid: u16, raw_path: &str, other: &ForeignDevice) -> bool {
    match other.path.as_deref() {
        Some(p) if is_hid_path(p) => instance_id(p) == instance_id(raw_path),
        _ => other.vid != 0 && other.vid == raw_vid && other.pid == raw_pid,
    }
}

/// The ownership rule (module docs): SDL keeps a device it reports as a
/// gamepad; raw HID takes everything else it can read.
pub fn sdl_keeps(raw: &HidDeviceInfo, foreign: &[ForeignDevice]) -> bool {
    foreign
        .iter()
        .any(|f| f.gamepad && same_device(raw.vid, raw.pid, &raw.path, f))
}

/// Where a backend's registry changes and events go.
pub struct Sink<'a> {
    pub registry: &'a mut DeviceRegistry,
    pub held: &'a mut HeldControls,
    pub queue: &'a mut Vec<RawEvent>,
}

#[derive(Debug, Clone)]
struct Dev {
    info: HidDeviceInfo,
    /// Registered and reporting (raw HID owns it).
    active: bool,
    /// Button usages down, sorted.
    down: Vec<u16>,
}

/// The platform-free raw HID state: present devices, which of them raw HID
/// owns, button state. See the module docs.
#[derive(Debug, Clone, Default)]
pub struct RawHidCore {
    devs: Vec<Dev>,
}

impl RawHidCore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Present game controllers (owned or not).
    pub fn present(&self) -> impl Iterator<Item = &HidDeviceInfo> {
        self.devs.iter().map(|d| &d.info)
    }

    /// True if raw HID lists a device matching another backend's device
    /// (SDL then leaves a button device to raw HID).
    pub fn lists(&self, other: &ForeignDevice) -> bool {
        self.devs
            .iter()
            .any(|d| same_device(d.info.vid, d.info.pid, &d.info.path, other))
    }

    /// Applies one message. `foreign` is what SDL reports right now.
    pub fn handle(&mut self, msg: HidMessage, foreign: &[ForeignDevice], sink: &mut Sink<'_>) {
        match msg {
            HidMessage::Arrived(info) => {
                if !info.is_game_controller() || !info.layout.has_buttons() {
                    return;
                }
                if let Some(d) = self.devs.iter_mut().find(|d| d.info.handle == info.handle) {
                    // Windows repeats arrivals (enumeration, then
                    // RIDEV_DEVNOTIFY): keep the state, refresh the facts.
                    d.info = info;
                    return;
                }
                let mut d = Dev {
                    info,
                    active: false,
                    down: Vec::new(),
                };
                if !sdl_keeps(&d.info, foreign) {
                    activate(&mut d, sink);
                }
                self.devs.push(d);
            }
            HidMessage::Removed { handle, timestamp } => {
                if let Some(i) = self.devs.iter().position(|d| d.info.handle == handle) {
                    let mut d = self.devs.remove(i);
                    deactivate(&mut d, timestamp, sink);
                }
            }
            HidMessage::Report {
                handle,
                report_id,
                pressed,
                timestamp,
            } => {
                let Some(d) = self.devs.iter_mut().find(|d| d.info.handle == handle) else {
                    return;
                };
                apply_report(d, report_id, &pressed, timestamp, sink);
            }
        }
    }

    /// Re-applies the ownership rule against what SDL reports now:
    /// devices SDL now keeps are dropped (held buttons released at `now`),
    /// devices SDL gave up are taken.
    pub fn arbitrate(&mut self, foreign: &[ForeignDevice], now: Timestamp, sink: &mut Sink<'_>) {
        for d in &mut self.devs {
            let want = !sdl_keeps(&d.info, foreign);
            if want && !d.active {
                activate(d, sink);
            } else if !want && d.active {
                deactivate(d, now, sink);
            }
        }
    }

    /// Forgets every device (raw HID switched off), releasing held buttons.
    pub fn clear(&mut self, now: Timestamp, sink: &mut Sink<'_>) {
        for mut d in self.devs.drain(..) {
            deactivate(&mut d, now, sink);
        }
    }
}

fn activate(d: &mut Dev, sink: &mut Sink<'_>) {
    d.active = true;
    d.down.clear();
    sink.registry.connect(d.info.descriptor());
}

fn deactivate(d: &mut Dev, now: Timestamp, sink: &mut Sink<'_>) {
    if !d.active {
        return;
    }
    d.active = false;
    d.down.clear();
    let id = backend_id(d.info.handle);
    if let Some(key) = sink.registry.by_backend_id(id).map(|i| i.key.clone()) {
        sink.held.release_device(&key, now, sink.queue);
    }
    sink.registry.disconnect(id);
}

/// Diffs one report against the device's buttons: only the buttons this
/// report ID carries change. Releases and presses come out in button order.
fn apply_report(d: &mut Dev, report_id: u8, pressed: &[u16], ts: Timestamp, sink: &mut Sink<'_>) {
    if !d.active {
        return;
    }
    let layout = &d.info.layout;
    let mut now_down: Vec<u16> = d
        .down
        .iter()
        .copied()
        .filter(|&b| !layout.covers(report_id, b))
        .collect();
    now_down.extend(
        pressed
            .iter()
            .copied()
            .filter(|&b| b != 0 && layout.covers(report_id, b)),
    );
    now_down.sort_unstable();
    now_down.dedup();
    if now_down == d.down {
        return;
    }
    let key: Option<DeviceKey> = sink.registry.key_for(backend_id(d.info.handle)).cloned();
    let mut changes: Vec<(u16, bool)> = d
        .down
        .iter()
        .filter(|b| now_down.binary_search(b).is_err())
        .map(|&b| (b, false))
        .chain(
            now_down
                .iter()
                .filter(|b| d.down.binary_search(b).is_err())
                .map(|&b| (b, true)),
        )
        .collect();
    changes.sort_unstable();
    d.down = now_down;
    // Suppressed (XInput face) devices have no key: state only.
    let Some(key) = key else {
        return;
    };
    for (b, pressed) in changes {
        let control = Control::Button(b);
        if sink.held.update(&key, &control, pressed) {
            sink.queue.push(RawEvent {
                device: key.clone(),
                control,
                pressed,
                timestamp: ts,
            });
        }
    }
}

/// Raw HID on its own, as an [`InputBackend`] with its own registry (the
/// game runs it inside the SDL backend instead, sharing SDL's registry; see
/// `SdlBackend::set_raw_hid`).
pub struct RawHidBackend<S: HidSource> {
    source: S,
    core: RawHidCore,
    registry: DeviceRegistry,
    held: HeldControls,
    queue: Vec<RawEvent>,
    foreign: Vec<ForeignDevice>,
    scratch: Vec<HidMessage>,
    clock: fn() -> Timestamp,
}

impl<S: HidSource> RawHidBackend<S> {
    /// A backend reading `source`; `clock` stamps releases made when a
    /// device is dropped.
    pub fn with_source(source: S, clock: fn() -> Timestamp) -> Self {
        RawHidBackend {
            source,
            core: RawHidCore::new(),
            registry: DeviceRegistry::new(),
            held: HeldControls::default(),
            queue: Vec::new(),
            foreign: Vec::new(),
            scratch: Vec::new(),
            clock,
        }
    }

    /// What another backend reports, for the ownership rule (applied at
    /// the next poll).
    pub fn set_foreign(&mut self, foreign: Vec<ForeignDevice>) {
        self.foreign = foreign;
    }

    pub fn core(&self) -> &RawHidCore {
        &self.core
    }
}

#[cfg(windows)]
impl RawHidBackend<windows::WinRawHid> {
    /// Starts the Windows Raw Input reader.
    pub fn start(clock: fn() -> Timestamp) -> Result<Self, String> {
        Ok(Self::with_source(windows::WinRawHid::start(clock)?, clock))
    }
}

impl<S: HidSource> InputBackend for RawHidBackend<S> {
    fn name(&self) -> &str {
        "rawhid"
    }

    fn poll(&mut self, out: &mut Vec<RawEvent>) {
        self.source.drain(&mut self.scratch);
        let mut sink = Sink {
            registry: &mut self.registry,
            held: &mut self.held,
            queue: &mut self.queue,
        };
        self.core
            .arbitrate(&self.foreign, (self.clock)(), &mut sink);
        for m in self.scratch.drain(..) {
            self.core.handle(m, &self.foreign, &mut sink);
        }
        self.queue.sort_by_key(|e| e.timestamp);
        out.append(&mut self.queue);
    }

    fn devices(&self) -> &DeviceRegistry {
        &self.registry
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const LTEK_PATH: &str =
        r"\\?\HID#VID_03EB&PID_8041#7&2a3b4c5d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    const LTEK_PATH_2: &str =
        r"\\?\HID#VID_03EB&PID_8041#7&19e0f2aa&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";

    fn ms(v: u64) -> Timestamp {
        Timestamp::from_millis(v)
    }

    fn ltek(handle: u64, path: &str) -> HidDeviceInfo {
        HidDeviceInfo {
            handle,
            vid: 0x03EB,
            pid: 0x8041,
            usage_page: 1,
            usage: 4,
            path: path.into(),
            name: Some("L-TEK".into()),
            layout: ButtonLayout::simple(16),
        }
    }

    fn report(handle: u64, pressed: &[u16], t: u64) -> HidMessage {
        HidMessage::Report {
            handle,
            report_id: 0,
            pressed: pressed.to_vec(),
            timestamp: ms(t),
        }
    }

    fn clock() -> Timestamp {
        ms(999)
    }

    fn backend() -> (
        mpsc::Sender<HidMessage>,
        RawHidBackend<mpsc::Receiver<HidMessage>>,
    ) {
        let (tx, rx) = mpsc::channel();
        (tx, RawHidBackend::with_source(rx, clock))
    }

    fn polled<S: HidSource>(b: &mut RawHidBackend<S>) -> Vec<(Control, bool, u64)> {
        let mut out = Vec::new();
        b.poll(&mut out);
        out.into_iter()
            .map(|e| (e.control, e.pressed, e.timestamp.as_micros() / 1000))
            .collect()
    }

    #[test]
    fn instance_ids_from_interface_paths() {
        assert_eq!(
            instance_id(LTEK_PATH),
            "HID#VID_03EB&PID_8041#7&2A3B4C5D&0&0000"
        );
        // DirectInput's upper-case spelling of the same path matches.
        assert_eq!(
            instance_id(&LTEK_PATH.to_ascii_uppercase()),
            instance_id(LTEK_PATH)
        );
        assert_ne!(instance_id(LTEK_PATH), instance_id(LTEK_PATH_2));
        // Top-level collections stay apart.
        assert_eq!(
            instance_id(
                r"\\?\hid#vid_1234&pid_5678&col02#8&1&0&0001#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}"
            ),
            "HID#VID_1234&PID_5678&COL02#8&1&0&0001"
        );
        assert_eq!(instance_id(" /dev/hidraw3 "), "/DEV/HIDRAW3");
        assert!(is_hid_path(LTEK_PATH));
        assert!(!is_hid_path("XInput#0"));
    }

    #[test]
    fn button_layout_by_report_id() {
        let l = ButtonLayout {
            ranges: vec![(1, 1, 8), (2, 9, 16)],
        };
        assert!(l.covers(1, 8) && !l.covers(1, 9));
        assert!(l.covers(2, 9) && !l.covers(2, 1));
        assert!(ButtonLayout::default().covers(7, 300));
        assert!(!ButtonLayout {
            ranges: vec![(0, 1, 0)]
        }
        .has_buttons());
    }

    #[test]
    fn reports_become_presses_and_releases() {
        let (tx, mut b) = backend();
        tx.send(HidMessage::Arrived(ltek(0x1A2B, LTEK_PATH)))
            .unwrap();
        tx.send(report(0x1A2B, &[1], 10)).unwrap();
        tx.send(report(0x1A2B, &[1, 4], 11)).unwrap();
        tx.send(report(0x1A2B, &[1, 4], 12)).unwrap(); // no change
        tx.send(report(0x1A2B, &[12], 13)).unwrap();
        assert_eq!(
            polled(&mut b),
            vec![
                (Control::Button(1), true, 10),
                (Control::Button(4), true, 11),
                (Control::Button(1), false, 13),
                (Control::Button(4), false, 13),
                (Control::Button(12), true, 13),
            ]
        );
        let d = b.devices().devices().next().unwrap();
        assert_eq!(d.name, "L-TEK Dance Pad PRO");
        assert_eq!(
            d.key,
            DeviceKey::Hid {
                vid: 0x03EB,
                pid: 0x8041,
                instance: Some("HID#VID_03EB&PID_8041#7&2A3B4C5D&0&0000".into())
            }
        );
        // Unplugged with Start held: released at the removal time.
        tx.send(HidMessage::Removed {
            handle: 0x1A2B,
            timestamp: ms(20),
        })
        .unwrap();
        assert_eq!(polled(&mut b), vec![(Control::Button(12), false, 20)]);
        assert_eq!(b.devices().devices().count(), 0);
    }

    #[test]
    fn a_report_only_touches_its_own_buttons() {
        let (tx, mut b) = backend();
        let mut info = ltek(1, LTEK_PATH);
        info.layout = ButtonLayout {
            ranges: vec![(1, 1, 8), (2, 9, 16)],
        };
        tx.send(HidMessage::Arrived(info)).unwrap();
        for m in [
            HidMessage::Report {
                handle: 1,
                report_id: 1,
                pressed: vec![3],
                timestamp: ms(1),
            },
            // Report 2 holds buttons 9-16 only: button 3 stays down.
            HidMessage::Report {
                handle: 1,
                report_id: 2,
                pressed: vec![11],
                timestamp: ms(2),
            },
            HidMessage::Report {
                handle: 1,
                report_id: 1,
                pressed: vec![],
                timestamp: ms(3),
            },
        ] {
            tx.send(m).unwrap();
        }
        assert_eq!(
            polled(&mut b),
            vec![
                (Control::Button(3), true, 1),
                (Control::Button(11), true, 2),
                (Control::Button(3), false, 3),
            ]
        );
    }

    #[test]
    fn identical_pads_keep_port_instances() {
        let (tx, mut b) = backend();
        // Plugged in the "wrong" order: the instances follow the ports.
        tx.send(HidMessage::Arrived(ltek(2, LTEK_PATH_2))).unwrap();
        tx.send(HidMessage::Arrived(ltek(1, LTEK_PATH))).unwrap();
        tx.send(report(1, &[2], 5)).unwrap();
        tx.send(report(2, &[2], 6)).unwrap();
        let mut out = Vec::new();
        b.poll(&mut out);
        let inst = |e: &RawEvent| match &e.device {
            DeviceKey::Hid { instance, .. } => instance.clone().unwrap(),
            k => panic!("{k:?}"),
        };
        assert_eq!(inst(&out[0]), instance_id(LTEK_PATH));
        assert_eq!(inst(&out[1]), instance_id(LTEK_PATH_2));
        // Twins connected: bindings keep the instance.
        let k = out[0].device.clone();
        assert_eq!(b.devices().binding_key(&k), k);
    }

    #[test]
    fn xinput_faces_and_non_controllers_never_report() {
        let (tx, mut b) = backend();
        let mut face = ltek(
            5,
            r"\\?\HID#VID_045E&PID_028E&IG_00#3&abc&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
        );
        face.vid = 0x045E;
        face.pid = 0x028E;
        face.usage = USAGE_GAMEPAD;
        tx.send(HidMessage::Arrived(face)).unwrap();
        let mut kb = ltek(6, LTEK_PATH_2);
        kb.usage = 0x06; // keyboard collection
        tx.send(HidMessage::Arrived(kb)).unwrap();
        tx.send(report(5, &[1], 1)).unwrap();
        tx.send(report(6, &[1], 1)).unwrap();
        assert!(polled(&mut b).is_empty());
        assert_eq!(b.devices().devices().count(), 0);
        assert_eq!(b.devices().all_devices().len(), 1, "face kept, suppressed");
        assert!(b.devices().all_devices()[0].suppressed);
    }

    #[test]
    fn duplicate_arrivals_keep_state() {
        let (tx, mut b) = backend();
        tx.send(HidMessage::Arrived(ltek(1, LTEK_PATH))).unwrap();
        tx.send(report(1, &[3], 1)).unwrap();
        tx.send(HidMessage::Arrived(ltek(1, LTEK_PATH))).unwrap();
        tx.send(report(1, &[3], 2)).unwrap();
        assert_eq!(polled(&mut b), vec![(Control::Button(3), true, 1)]);
        assert_eq!(b.devices().all_devices().len(), 1);
    }

    #[test]
    fn sdl_gamepads_stay_with_sdl() {
        let (tx, mut b) = backend();
        // A PS4 pad: SDL maps it as a gamepad (same path) → SDL keeps it.
        let ps4_path =
            r"\\?\HID#VID_054C&PID_09CC&MI_03#8&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        let mut ps4 = ltek(7, ps4_path);
        ps4.vid = 0x054C;
        ps4.pid = 0x09CC;
        ps4.usage = USAGE_GAMEPAD;
        b.set_foreign(vec![ForeignDevice {
            vid: 0x054C,
            pid: 0x09CC,
            path: Some(ps4_path.to_ascii_uppercase()),
            gamepad: true,
        }]);
        tx.send(HidMessage::Arrived(ps4)).unwrap();
        tx.send(HidMessage::Arrived(ltek(1, LTEK_PATH))).unwrap();
        tx.send(report(7, &[1], 1)).unwrap();
        tx.send(report(1, &[1], 2)).unwrap();
        assert_eq!(polled(&mut b), vec![(Control::Button(1), true, 2)]);
        assert_eq!(b.devices().devices().count(), 1);
        assert!(b.core().lists(&ForeignDevice {
            vid: 0x03EB,
            pid: 0x8041,
            path: Some(LTEK_PATH.to_ascii_uppercase()),
            gamepad: false,
        }));

        // SDL starts reporting the L-TEK as a gamepad (say a user mapping):
        // raw HID drops it and releases what it held, then takes it back.
        let ltek_fd = ForeignDevice {
            vid: 0x03EB,
            pid: 0x8041,
            path: None,
            gamepad: true,
        };
        b.set_foreign(vec![ltek_fd]);
        assert_eq!(polled(&mut b), vec![(Control::Button(1), false, 999)]);
        assert_eq!(b.devices().devices().count(), 1, "the PS4 is now raw");
        tx.send(report(1, &[2], 1000)).unwrap();
        assert!(polled(&mut b)
            .iter()
            .all(|(c, ..)| *c != Control::Button(2)));
        b.set_foreign(Vec::new());
        tx.send(report(1, &[2], 1001)).unwrap();
        assert_eq!(polled(&mut b), vec![(Control::Button(2), true, 1001)]);
    }

    #[test]
    fn matching_rules() {
        let hid = |path: Option<&str>, gamepad| ForeignDevice {
            vid: 0x03EB,
            pid: 0x8041,
            path: path.map(Into::into),
            gamepad,
        };
        // Same path in another spelling.
        assert!(same_device(
            0x03EB,
            0x8041,
            LTEK_PATH,
            &hid(Some(&LTEK_PATH.to_ascii_uppercase()), false)
        ));
        // A twin on another port is another device.
        assert!(!same_device(
            0x03EB,
            0x8041,
            LTEK_PATH_2,
            &hid(Some(LTEK_PATH), false)
        ));
        // No HID path on the other side: VID/PID decides.
        assert!(same_device(0x03EB, 0x8041, LTEK_PATH, &hid(None, true)));
        assert!(same_device(
            0x03EB,
            0x8041,
            LTEK_PATH,
            &hid(Some("XInput#1"), true)
        ));
        assert!(!same_device(0x1234, 0x8041, LTEK_PATH, &hid(None, true)));
        let info = ltek(1, LTEK_PATH);
        assert!(!sdl_keeps(&info, &[hid(Some(LTEK_PATH), false)]));
        assert!(sdl_keeps(&info, &[hid(Some(LTEK_PATH), true)]));
    }

    #[test]
    fn backend_ids_are_tagged() {
        assert_eq!(backend_id(0x1A2B), RAW_HID_ID_TAG | 0x1A2B);
        assert_eq!(backend_id(0xFFFF_0000_0000_0005), RAW_HID_ID_TAG | 5);
        assert_ne!(backend_id(u64::MAX), u64::MAX);
    }
}
