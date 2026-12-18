//! Connected-device registry: stable keys, XInput dedupe, identical-device
//! instances.
//!
//! Backends describe each device they see with a [`DeviceDescriptor`] and a
//! backend-local id, and translate their native events through
//! [`DeviceRegistry::key_for`]. The registry decides the device's
//! [`DeviceKey`] and enforces two rules:
//!
//! * **XInput dedupe.** A controller that is XInput is never also listed as a
//!   HID/DirectInput device. A HID descriptor the backend flags as an XInput
//!   controller, or one with the same VID/PID as a connected XInput device, is
//!   *suppressed*: it stays known to the registry but [`key_for`] returns `None`
//!   for it, so its events never reach the resolver. Known dance pads
//!   ([`crate::KNOWN_DEVICES`]) are never suppressed by a VID/PID twin.
//! * **XInput and DirectInput never mix.** XInput controllers are matched by
//!   slot and ignore DirectInput dance pads and keyboard mappings, and the
//!   other way round: slots are picked among XInput devices only, HID
//!   instances among HID devices only, and an XInput binding never resolves
//!   for a HID key (or the reverse). Plugging in XInput controllers or arcade
//!   encoders never displaces a dance pad mapped by DirectInput (VID/PID) or
//!   keyboard. Don't put dance pads in XInput mode. (Tested in
//!   `tests/xinput_isolation.rs`.)
//! * **Identical devices.** HID keys carry an `instance` taken from the serial
//!   number, or from the port path when the serial is missing or shared with a
//!   connected twin. Bindings without an instance match every instance (see
//!   [`crate::Resolver`]); [`DeviceRegistry::binding_key`] gives the key to save
//!   when the player binds a control.
//!
//! [`key_for`]: DeviceRegistry::key_for

use std::fmt;

use stepcraft_config::bindings::{Control, DeviceKey};

use crate::known::{known_device, KnownDevice};
use crate::mouse::MouseInfo;
use crate::names::control_id;

/// Backend-local device id (e.g. an SDL joystick instance id).
pub type BackendId = u64;

/// What kind of device a backend found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DescriptorKind {
    /// The system keyboard.
    Keyboard,
    /// An XInput-class gamepad. `slot` is the XInput user index (or SDL player
    /// index) if the backend knows it; otherwise the registry picks the lowest
    /// free slot.
    XInput { slot: Option<u8> },
    /// A raw HID / DirectInput button device. `is_xinput` means the backend
    /// knows this is the HID face of an XInput controller (e.g. a Windows
    /// device path containing `IG_`); it is then suppressed.
    Hid { is_xinput: bool },
}

/// A device as a backend describes it on connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceDescriptor {
    pub backend_id: BackendId,
    /// Product name as the OS reports it.
    pub name: String,
    pub vid: u16,
    pub pid: u16,
    pub serial: Option<String>,
    /// OS device / port path, stable while plugged into the same port.
    pub path: Option<String>,
    pub kind: DescriptorKind,
}

impl DeviceDescriptor {
    /// Descriptor for the system keyboard.
    pub fn keyboard(backend_id: BackendId) -> Self {
        DeviceDescriptor {
            backend_id,
            name: "Keyboard".into(),
            vid: 0,
            pid: 0,
            serial: None,
            path: None,
            kind: DescriptorKind::Keyboard,
        }
    }
}

/// A device known to the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// The key used in [`RawEvent`](crate::RawEvent)s from this device.
    pub key: DeviceKey,
    /// Friendly name: the known-device name if any, else the OS name.
    pub name: String,
    /// Name as the OS reported it.
    pub os_name: String,
    pub vid: u16,
    pub pid: u16,
    pub serial: Option<String>,
    pub path: Option<String>,
    pub backend_id: BackendId,
    /// True when hidden as a duplicate of an XInput controller.
    pub suppressed: bool,
}

impl DeviceInfo {
    /// The built-in profile for this device, if any.
    pub fn known(&self) -> Option<&'static KnownDevice> {
        match self.key {
            DeviceKey::Hid { .. } => known_device(self.vid, self.pid),
            _ => None,
        }
    }

    /// XInput slot, if this is an XInput-class device.
    pub fn xinput_slot(&self) -> Option<u8> {
        match self.key {
            DeviceKey::XInput { slot } => Some(slot),
            _ => None,
        }
    }

    /// e.g. `L-TEK Dance Pad PRO 03EB:8041 button 1`, `Xbox Controller (XInput 0) pad A`.
    pub fn describe_control(&self, control: &Control) -> String {
        format!("{self} {}", control_id(control))
    }
}

impl fmt::Display for DeviceInfo {
    /// `L-TEK Dance Pad PRO 03EB:8041`, `Xbox Controller (XInput 0)`, `Keyboard`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.key {
            DeviceKey::Keyboard => write!(f, "{}", self.name),
            DeviceKey::XInput { slot } => write!(f, "{} (XInput {slot})", self.name),
            DeviceKey::Hid { vid, pid, .. } => write!(f, "{} {vid:04X}:{pid:04X}", self.name),
        }
    }
}

/// The set of connected devices. See the module docs.
#[derive(Debug, Default, Clone)]
pub struct DeviceRegistry {
    devices: Vec<DeviceInfo>,
    /// Mice and trackballs with their stable VID/PID identity (from the
    /// platform mouse reader, see [`crate::mouse`]). Kept apart from button
    /// devices: they never produce bindable controls.
    mice: Vec<MouseInfo>,
}

impl DeviceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the mouse list. Names from `sdl_names` (id, name), when an
    /// id matches, replace a generic "Mouse". Returns true if it changed.
    pub fn set_mice(&mut self, mice: &[MouseInfo], sdl_names: &[(u64, String)]) -> bool {
        let mut new: Vec<MouseInfo> = mice.to_vec();
        for m in &mut new {
            if let Some((_, n)) = sdl_names.iter().find(|(id, _)| *id == m.backend_id) {
                if m.name == "Mouse" || m.name.is_empty() {
                    m.name = n.clone();
                }
            }
        }
        if new == self.mice {
            return false;
        }
        self.mice = new;
        true
    }

    /// Connected mice.
    pub fn mice(&self) -> &[MouseInfo] {
        &self.mice
    }

    /// The mouse a motion came from.
    pub fn mouse(&self, backend_id: u64) -> Option<&MouseInfo> {
        self.mice.iter().find(|m| m.backend_id == backend_id)
    }

    /// Registers a device. Returns its key, or `None` if it is suppressed as
    /// the HID face of an XInput controller. Connecting an XInput device
    /// suppresses already-connected HID devices with the same VID/PID.
    /// Re-connecting a known `backend_id` replaces the old entry.
    pub fn connect(&mut self, desc: DeviceDescriptor) -> Option<DeviceKey> {
        self.disconnect(desc.backend_id);
        let (key, suppressed) = match desc.kind {
            DescriptorKind::Keyboard => (DeviceKey::Keyboard, false),
            DescriptorKind::XInput { slot } => {
                let slot = self.pick_slot(slot);
                for d in &mut self.devices {
                    if is_hid(&d.key)
                        && d.vid == desc.vid
                        && d.pid == desc.pid
                        && desc.vid != 0
                        && known_device(d.vid, d.pid).is_none()
                    {
                        if !d.suppressed {
                            log::info!("hiding {d}: it is also XInput slot {slot}");
                        }
                        d.suppressed = true;
                    }
                }
                (DeviceKey::XInput { slot }, false)
            }
            DescriptorKind::Hid { is_xinput } => {
                // A known dance pad is never the HID face of an XInput
                // controller, whatever else shares its VID/PID.
                let twin_xinput = desc.vid != 0
                    && known_device(desc.vid, desc.pid).is_none()
                    && self.devices.iter().any(|d| {
                        matches!(d.key, DeviceKey::XInput { .. })
                            && d.vid == desc.vid
                            && d.pid == desc.pid
                    });
                let key = DeviceKey::Hid {
                    vid: desc.vid,
                    pid: desc.pid,
                    instance: self.pick_instance(&desc),
                };
                (key, is_xinput || twin_xinput)
            }
        };
        let name = match (&key, known_device(desc.vid, desc.pid)) {
            (DeviceKey::Hid { .. }, Some(k)) => k.name.to_string(),
            _ => desc.name.clone(),
        };
        let info = DeviceInfo {
            key: key.clone(),
            name,
            os_name: desc.name,
            vid: desc.vid,
            pid: desc.pid,
            serial: desc.serial,
            path: desc.path,
            backend_id: desc.backend_id,
            suppressed,
        };
        if suppressed {
            log::info!("hiding {info}: it is an XInput controller");
        } else {
            log::info!("connected {info}");
        }
        self.devices.push(info);
        (!suppressed).then_some(key)
    }

    /// Removes a device. Disconnecting the last XInput device with a given
    /// VID/PID un-hides HID devices it suppressed (unless flagged XInput by the
    /// backend, which the registry no longer knows, so they stay hidden only if
    /// another XInput twin remains).
    pub fn disconnect(&mut self, backend_id: BackendId) -> Option<DeviceInfo> {
        let pos = self
            .devices
            .iter()
            .position(|d| d.backend_id == backend_id)?;
        let gone = self.devices.remove(pos);
        if matches!(gone.key, DeviceKey::XInput { .. }) && gone.vid != 0 {
            let twin_left = self.devices.iter().any(|d| {
                matches!(d.key, DeviceKey::XInput { .. }) && d.vid == gone.vid && d.pid == gone.pid
            });
            if !twin_left {
                // HID faces of XInput pads disappear together with the pad in
                // practice; anything still here is a genuine DirectInput device.
                for d in &mut self.devices {
                    if is_hid(&d.key) && d.vid == gone.vid && d.pid == gone.pid && d.suppressed {
                        d.suppressed = false;
                        log::info!("showing {d} again");
                    }
                }
            }
        }
        log::info!("disconnected {gone}");
        Some(gone)
    }

    /// The event key for a backend device, or `None` if unknown or suppressed.
    pub fn key_for(&self, backend_id: BackendId) -> Option<&DeviceKey> {
        self.devices
            .iter()
            .find(|d| d.backend_id == backend_id && !d.suppressed)
            .map(|d| &d.key)
    }

    /// Connected, non-suppressed devices in connection order.
    pub fn devices(&self) -> impl Iterator<Item = &DeviceInfo> {
        self.devices.iter().filter(|d| !d.suppressed)
    }

    /// Every device including suppressed ones (for diagnostics).
    pub fn all_devices(&self) -> &[DeviceInfo] {
        &self.devices
    }

    /// Looks a device up by its event key.
    pub fn get(&self, key: &DeviceKey) -> Option<&DeviceInfo> {
        self.devices.iter().find(|d| &d.key == key && !d.suppressed)
    }

    /// Looks a device up by backend id (including suppressed devices).
    pub fn by_backend_id(&self, backend_id: BackendId) -> Option<&DeviceInfo> {
        self.devices.iter().find(|d| d.backend_id == backend_id)
    }

    /// The key to store when the player binds a control on `key`: HID
    /// instances are dropped unless an identical device (same VID/PID) is
    /// connected, so a single pad's bindings survive moving USB ports.
    pub fn binding_key(&self, key: &DeviceKey) -> DeviceKey {
        match key {
            DeviceKey::Hid {
                vid,
                pid,
                instance: Some(_),
            } => {
                let twins = self
                    .devices()
                    .filter(|d| matches!(d.key, DeviceKey::Hid { vid: v, pid: p, .. } if v == *vid && p == *pid))
                    .count();
                if twins > 1 {
                    key.clone()
                } else {
                    DeviceKey::Hid {
                        vid: *vid,
                        pid: *pid,
                        instance: None,
                    }
                }
            }
            other => other.clone(),
        }
    }

    /// Human-readable name for any key, connected or not.
    pub fn describe(&self, key: &DeviceKey) -> String {
        if let Some(d) = self.get(key) {
            return d.to_string();
        }
        match key {
            DeviceKey::Keyboard => "Keyboard".into(),
            DeviceKey::XInput { slot } => format!("XInput controller {slot}"),
            DeviceKey::Hid { vid, pid, .. } => {
                let name = known_device(*vid, *pid).map_or("HID device", |k| k.name);
                format!("{name} {vid:04X}:{pid:04X}")
            }
        }
    }

    fn pick_slot(&self, wanted: Option<u8>) -> u8 {
        let taken = |s: u8| {
            self.devices
                .iter()
                .any(|d| d.key == DeviceKey::XInput { slot: s })
        };
        match wanted {
            Some(s) if !taken(s) => s,
            _ => (0..=u8::MAX).find(|s| !taken(*s)).unwrap_or(u8::MAX),
        }
    }

    fn pick_instance(&self, desc: &DeviceDescriptor) -> Option<String> {
        let used = |inst: &str| {
            self.devices.iter().any(|d| {
                matches!(&d.key, DeviceKey::Hid { vid, pid, instance: Some(i) }
                    if *vid == desc.vid && *pid == desc.pid && i == inst)
            })
        };
        let candidates = [desc.serial.as_deref(), desc.path.as_deref()];
        for c in candidates.into_iter().flatten() {
            let c = c.trim();
            if !c.is_empty() && !used(c) {
                return Some(c.to_string());
            }
        }
        // No usable serial or path (or both collide): fall back to an ordinal
        // so the twins stay distinguishable for this session.
        if candidates
            .iter()
            .all(|c| !matches!(c, Some(s) if !s.trim().is_empty()))
            && !self
                .devices
                .iter()
                .any(|d| d.vid == desc.vid && d.pid == desc.pid && is_hid(&d.key))
        {
            return None;
        }
        (2..).map(|n| format!("#{n}")).find(|c| !used(c))
    }
}

fn is_hid(key: &DeviceKey) -> bool {
    matches!(key, DeviceKey::Hid { .. })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hid(
        id: BackendId,
        vid: u16,
        pid: u16,
        serial: Option<&str>,
        path: Option<&str>,
    ) -> DeviceDescriptor {
        DeviceDescriptor {
            backend_id: id,
            name: "Generic".into(),
            vid,
            pid,
            serial: serial.map(Into::into),
            path: path.map(Into::into),
            kind: DescriptorKind::Hid { is_xinput: false },
        }
    }

    fn xinput(id: BackendId, vid: u16, pid: u16, slot: Option<u8>) -> DeviceDescriptor {
        DeviceDescriptor {
            backend_id: id,
            name: "Xbox Controller".into(),
            vid,
            pid,
            serial: None,
            path: None,
            kind: DescriptorKind::XInput { slot },
        }
    }

    #[test]
    fn ltek_gets_known_name_and_serial_instance() {
        let mut r = DeviceRegistry::new();
        let k = r
            .connect(hid(1, 0x03EB, 0x8041, Some("ABC"), Some("usb-1")))
            .unwrap();
        assert_eq!(
            k,
            DeviceKey::Hid {
                vid: 0x03EB,
                pid: 0x8041,
                instance: Some("ABC".into())
            }
        );
        let d = r.get(&k).unwrap();
        assert_eq!(d.name, "L-TEK Dance Pad PRO");
        assert_eq!(d.os_name, "Generic");
        assert_eq!(d.to_string(), "L-TEK Dance Pad PRO 03EB:8041");
        assert_eq!(
            d.describe_control(&Control::Button(1)),
            "L-TEK Dance Pad PRO 03EB:8041 button 1"
        );
        assert!(d.known().is_some());
    }

    #[test]
    fn identical_devices_get_distinct_instances() {
        let mut r = DeviceRegistry::new();
        // Same (cheap, duplicated) serial: the second falls back to its path.
        let a = r
            .connect(hid(1, 0x03EB, 0x8041, Some("0001"), Some("usb-1")))
            .unwrap();
        let b = r
            .connect(hid(2, 0x03EB, 0x8041, Some("0001"), Some("usb-2")))
            .unwrap();
        assert_ne!(a, b);
        assert!(matches!(&b, DeviceKey::Hid { instance: Some(i), .. } if i == "usb-2"));
        // Neither serial nor path: ordinal.
        let c = r.connect(hid(3, 0x03EB, 0x8041, None, None)).unwrap();
        assert!(matches!(&c, DeviceKey::Hid { instance: Some(i), .. } if i == "#2"));
        let d = r.connect(hid(4, 0x03EB, 0x8041, None, Some(" "))).unwrap();
        assert!(matches!(&d, DeviceKey::Hid { instance: Some(i), .. } if i == "#3"));
        assert_eq!(r.devices().count(), 4);
        // Binding keys keep the instance only while twins are connected.
        assert_eq!(r.binding_key(&a), a);
        for id in 2..=4 {
            r.disconnect(id);
        }
        assert_eq!(
            r.binding_key(&a),
            DeviceKey::Hid {
                vid: 0x03EB,
                pid: 0x8041,
                instance: None
            }
        );
    }

    #[test]
    fn lone_device_without_ids_has_no_instance() {
        let mut r = DeviceRegistry::new();
        let k = r.connect(hid(1, 1, 2, None, None)).unwrap();
        assert_eq!(
            k,
            DeviceKey::Hid {
                vid: 1,
                pid: 2,
                instance: None
            }
        );
    }

    #[test]
    fn xinput_slots() {
        let mut r = DeviceRegistry::new();
        assert_eq!(
            r.connect(xinput(1, 0x045E, 0x028E, Some(1))),
            Some(DeviceKey::XInput { slot: 1 })
        );
        // Unknown slot: lowest free.
        assert_eq!(
            r.connect(xinput(2, 0x045E, 0x028E, None)),
            Some(DeviceKey::XInput { slot: 0 })
        );
        // Wanted slot taken: lowest free.
        assert_eq!(
            r.connect(xinput(3, 0x045E, 0x028E, Some(0))),
            Some(DeviceKey::XInput { slot: 2 })
        );
        assert_eq!(
            r.get(&DeviceKey::XInput { slot: 2 }).unwrap().xinput_slot(),
            Some(2)
        );
    }

    #[test]
    fn xinput_hides_its_hid_face() {
        let mut r = DeviceRegistry::new();
        // HID face reported first, then the XInput device: HID gets hidden.
        assert!(r
            .connect(hid(1, 0x2DC8, 0x3106, None, Some("hid#1")))
            .is_some());
        assert!(r.key_for(1).is_some());
        assert!(r.connect(xinput(2, 0x2DC8, 0x3106, Some(0))).is_some());
        assert!(
            r.key_for(1).is_none(),
            "HID twin of an XInput pad must be hidden"
        );
        assert_eq!(r.devices().count(), 1);
        assert_eq!(r.all_devices().len(), 2);
        // HID face arriving after the XInput device is hidden on arrival.
        assert!(r
            .connect(hid(3, 0x2DC8, 0x3106, None, Some("hid#2")))
            .is_none());
        // Backend-flagged XInput HID faces are hidden even without a twin.
        let mut flagged = hid(
            4,
            0x1111,
            0x2222,
            None,
            Some(r"\\?\HID#VID_1111&PID_2222&IG_00"),
        );
        flagged.kind = DescriptorKind::Hid { is_xinput: true };
        assert!(r.connect(flagged).is_none());
        // The dance pad is unaffected.
        assert!(r.connect(hid(5, 0x03EB, 0x8041, None, None)).is_some());
        // Last XInput twin gone: the HID device shows again.
        r.disconnect(2);
        assert!(r.key_for(1).is_some());
        assert!(r.key_for(4).is_none());
    }

    #[test]
    fn keyboard_and_reconnect() {
        let mut r = DeviceRegistry::new();
        assert_eq!(
            r.connect(DeviceDescriptor::keyboard(0)),
            Some(DeviceKey::Keyboard)
        );
        assert_eq!(
            r.connect(DeviceDescriptor::keyboard(0)),
            Some(DeviceKey::Keyboard)
        );
        assert_eq!(r.devices().count(), 1);
        assert_eq!(r.describe(&DeviceKey::Keyboard), "Keyboard");
        assert_eq!(
            r.describe(&DeviceKey::XInput { slot: 3 }),
            "XInput controller 3"
        );
        assert!(r.disconnect(0).is_some());
        assert!(r.disconnect(0).is_none());
    }
}
