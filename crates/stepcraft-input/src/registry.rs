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
use stepcraft_config::{DeviceRole, DeviceRule};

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
    /// A DirectInput gamepad (SDL maps it, but it isn't reached through
    /// XInput): a HID key matched by VID/PID that reports standard gamepad
    /// buttons. Until a binding names it, it plays as the gamepad of the
    /// player [`DeviceRegistry`] assigns it.
    Gamepad,
}

/// How a connected device claims a player (the automatic role or the one
/// from its [`DeviceRule`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A dance pad: P1, P2, ... in order.
    Pad,
    /// An arcade encoder: its controllers keep their XInput order and share
    /// players with pads.
    Encoder,
    /// A gamepad: the first player no pad or encoder holds.
    Gamepad,
    /// The keyboard, or a HID device that only its bindings place.
    Bindings,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Pad => "Dance pad",
            Role::Encoder => "Encoder",
            Role::Gamepad => "Gamepad",
            Role::Bindings => "By bindings",
        }
    }
}

/// A PactoTech arcade encoder: they enumerate as Xbox 360 controllers and
/// carry the board in their USB product name ("PactoTech-2000T ...").
pub fn is_pacto_encoder(name: &str) -> bool {
    name.to_ascii_lowercase().contains("pactotech")
}

/// Most players a device can be given.
pub const MAX_PLAYERS: u8 = 4;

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
    /// XInput user index as the system numbers it (the key's slot is the
    /// assigned player's slot instead).
    pub hw_slot: Option<u8>,
    /// A DirectInput gamepad (see [`DescriptorKind::Gamepad`]).
    pub gamepad: bool,
    /// How it claims a player.
    pub role: Role,
    /// The player (1-based) it plays as by default: XInput controllers and
    /// unbound gamepads drive this player's bindings; for a dance pad it is
    /// the player its place in order suggests (its bindings decide).
    pub player: Option<u8>,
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
            DeviceKey::XInput { slot } => {
                write!(f, "{} (XInput {})", self.name, self.hw_slot.unwrap_or(slot))
            }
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
    /// Per-device player overrides (`settings.input.devices`).
    rules: Vec<DeviceRule>,
    /// Keys that changed since the backend last asked; whatever they held
    /// must be released.
    rekeyed: Vec<DeviceKey>,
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
                let slot = self.pick_hw_slot(slot);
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
            DescriptorKind::Hid { .. } | DescriptorKind::Gamepad => {
                let is_xinput = matches!(desc.kind, DescriptorKind::Hid { is_xinput: true });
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
            hw_slot: match (&desc.kind, &key) {
                (DescriptorKind::XInput { .. }, DeviceKey::XInput { slot }) => Some(*slot),
                _ => None,
            },
            gamepad: desc.kind == DescriptorKind::Gamepad,
            role: Role::Bindings,
            player: None,
        };
        if suppressed {
            log::info!("hiding {info}: it is an XInput controller");
        } else {
            log::info!("connected {info}");
        }
        self.devices.push(info);
        self.assign_players();
        let backend_id = self.devices.last().map(|d| d.backend_id);
        self.devices
            .iter()
            .find(|d| Some(d.backend_id) == backend_id && !d.suppressed)
            .map(|d| d.key.clone())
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
        self.assign_players();
        Some(gone)
    }

    /// Sets the per-device player overrides and re-assigns players.
    /// Returns true if they changed.
    pub fn set_rules(&mut self, rules: &[DeviceRule]) -> bool {
        if self.rules == rules {
            return false;
        }
        self.rules = rules.to_vec();
        self.assign_players();
        true
    }

    /// Keys whose meaning changed (a controller moved to another player)
    /// since the last call: release whatever they held.
    pub fn take_rekeyed(&mut self) -> Vec<DeviceKey> {
        std::mem::take(&mut self.rekeyed)
    }

    /// The player each unbound DirectInput gamepad plays as, by key (as a
    /// 0-based XInput binding slot).
    pub fn gamepad_slots(&self) -> Vec<(DeviceKey, u8)> {
        self.devices()
            .filter(|d| d.gamepad)
            .filter_map(|d| Some((d.key.clone(), d.player? - 1)))
            .collect()
    }

    /// The role a device plays: its rule's, else the automatic one.
    fn role_of(&self, d: &DeviceInfo) -> (Role, Option<u8>) {
        let rule = self
            .rules
            .iter()
            .find(|r| r.matches(d.vid, d.pid, &d.os_name));
        let pin = rule
            .and_then(|r| r.player)
            .filter(|p| (1..=MAX_PLAYERS).contains(p));
        let xinput = matches!(d.key, DeviceKey::XInput { .. });
        let auto = match d.key {
            DeviceKey::Keyboard => Role::Bindings,
            DeviceKey::XInput { .. } if is_pacto_encoder(&d.os_name) => Role::Encoder,
            DeviceKey::XInput { .. } => Role::Gamepad,
            DeviceKey::Hid { .. } if d.known().is_some() => Role::Pad,
            DeviceKey::Hid { .. } if d.gamepad => Role::Gamepad,
            DeviceKey::Hid { .. } => Role::Bindings,
        };
        let role = match rule.map_or(DeviceRole::Auto, |r| r.role) {
            _ if d.key == DeviceKey::Keyboard => Role::Bindings,
            DeviceRole::Auto => auto,
            DeviceRole::Pad => Role::Pad,
            // Only XInput controllers and gamepads can be moved; other HID
            // devices are placed by their bindings.
            DeviceRole::Encoder if xinput => Role::Encoder,
            DeviceRole::Gamepad if xinput || d.gamepad => Role::Gamepad,
            DeviceRole::Encoder | DeviceRole::Gamepad => Role::Bindings,
        };
        (role, pin)
    }

    /// Gives every controller its player (Lee, Dec 20):
    /// * dance pads claim P1, P2, ... in order (HID pads first; their
    ///   bindings place them, this only counts them);
    /// * encoders keep their XInput order and share players with pads
    ///   (a 2000T's two controllers are P1 and P2 whatever pads are in);
    /// * gamepads take the first player no pad, encoder or pinned device
    ///   holds, so a gamepad next to a pad on P1 is P2.
    ///
    /// A rule's `player` pins a device (an encoder's first controller).
    fn assign_players(&mut self) {
        let roles: Vec<(Role, Option<u8>)> = self.devices.iter().map(|d| self.role_of(d)).collect();
        let mut player: Vec<Option<u8>> = vec![None; self.devices.len()];
        let live = |i: usize| !self.devices[i].suppressed;
        // XInput controllers in system order, then the rest in connect order.
        let mut order: Vec<usize> = (0..self.devices.len()).filter(|&i| live(i)).collect();
        order.sort_by_key(|&i| {
            let d = &self.devices[i];
            (d.hw_slot.is_some(), d.hw_slot.unwrap_or(0))
        });
        let mut held = [false; MAX_PLAYERS as usize];
        let hold = |p: u8, held: &mut [bool; MAX_PLAYERS as usize]| {
            if let Some(h) = held.get_mut(usize::from(p) - 1) {
                *h = true;
            }
        };
        // Pinned devices first (encoders count up from their pin).
        let mut encoder_from: Vec<(u8, u8)> = Vec::new(); // (pin, next)
        for &i in &order {
            let (role, pin) = roles[i];
            let Some(pin) = pin else { continue };
            if role == Role::Bindings {
                continue;
            }
            let p = if role == Role::Encoder {
                let e = match encoder_from.iter_mut().find(|e| e.0 == pin) {
                    Some(e) => e,
                    None => {
                        encoder_from.push((pin, pin));
                        encoder_from.last_mut().expect("just pushed")
                    }
                };
                e.1 += 1;
                e.1 - 1
            } else {
                pin
            };
            player[i] = Some(p);
            hold(p, &mut held);
        }
        // Dance pads in order, HID pads first.
        let mut next_pad = 1u8;
        let mut pads: Vec<usize> = order
            .iter()
            .copied()
            .filter(|&i| roles[i].0 == Role::Pad && player[i].is_none())
            .collect();
        pads.sort_by_key(|&i| self.devices[i].hw_slot.is_some());
        for i in pads {
            player[i] = Some(next_pad);
            hold(next_pad, &mut held);
            next_pad = next_pad.saturating_add(1);
        }
        // Encoders in XInput order.
        let mut next_enc = 1u8;
        for &i in &order {
            if roles[i].0 == Role::Encoder && player[i].is_none() {
                player[i] = Some(next_enc);
                hold(next_enc, &mut held);
                next_enc = next_enc.saturating_add(1);
            }
        }
        // Gamepads take free players.
        let mut rank = 0u8;
        for &i in &order {
            if roles[i].0 != Role::Gamepad || player[i].is_some() {
                continue;
            }
            let p = match held.iter().position(|h| !h) {
                Some(free) => free as u8 + 1,
                // Every player is taken: share in order.
                None => rank % MAX_PLAYERS + 1,
            };
            rank += 1;
            player[i] = Some(p);
            hold(p, &mut held);
        }
        for (i, d) in self.devices.iter_mut().enumerate() {
            d.role = roles[i].0;
            d.player = player[i];
            if let (DeviceKey::XInput { slot }, Some(hw)) = (&d.key, d.hw_slot) {
                // An XInput controller with no player (a "bindings" rule)
                // keeps its system slot.
                let want = d.player.map_or(hw, |p| p - 1);
                if *slot != want {
                    log::info!("{} plays as P{}", d.name, want + 1);
                    if !d.suppressed {
                        self.rekeyed.push(d.key.clone());
                    }
                    d.key = DeviceKey::XInput { slot: want };
                }
            }
        }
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

    fn pick_hw_slot(&self, wanted: Option<u8>) -> u8 {
        let taken = |s: u8| self.devices.iter().any(|d| d.hw_slot == Some(s));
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

    fn hw(r: &DeviceRegistry, id: BackendId) -> Option<u8> {
        r.by_backend_id(id).and_then(|d| d.hw_slot)
    }

    fn slot(r: &DeviceRegistry, id: BackendId) -> Option<u8> {
        r.key_for(id).and_then(|k| match k {
            DeviceKey::XInput { slot } => Some(*slot),
            _ => None,
        })
    }

    fn named(id: BackendId, name: &str, hw: u8) -> DeviceDescriptor {
        DeviceDescriptor {
            name: name.into(),
            ..xinput(id, 0x045E, 0x028E, Some(hw))
        }
    }

    fn ltek(id: BackendId) -> DeviceDescriptor {
        hid(id, 0x03EB, 0x8041, None, Some(&format!("usb-{id}")))
    }

    #[test]
    fn xinput_hardware_slots() {
        let mut r = DeviceRegistry::new();
        r.connect(xinput(1, 0x045E, 0x028E, Some(1)));
        // Unknown slot: lowest free.
        r.connect(xinput(2, 0x045E, 0x028E, None));
        // Wanted slot taken: lowest free.
        r.connect(xinput(3, 0x045E, 0x028E, Some(0)));
        assert_eq!(
            (hw(&r, 1), hw(&r, 2), hw(&r, 3)),
            (Some(1), Some(0), Some(2))
        );
        // Gamepads play in system order.
        assert_eq!(
            (slot(&r, 2), slot(&r, 1), slot(&r, 3)),
            (Some(0), Some(1), Some(2))
        );
        assert_eq!(
            r.get(&DeviceKey::XInput { slot: 2 }).unwrap().hw_slot,
            Some(2)
        );
    }

    #[test]
    fn gamepads_skip_the_dance_pad_player() {
        let mut r = DeviceRegistry::new();
        r.connect(xinput(2, 0x045E, 0x028E, Some(0)));
        assert_eq!(slot(&r, 2), Some(0), "alone, a gamepad is P1");
        r.connect(ltek(1));
        assert_eq!(slot(&r, 2), Some(1), "with a pad on P1 it moves to P2");
        assert_eq!(r.take_rekeyed(), vec![DeviceKey::XInput { slot: 0 }]);
        assert_eq!(r.by_backend_id(1).unwrap().role, Role::Pad);
        assert_eq!(r.by_backend_id(1).unwrap().player, Some(1));
        r.connect(xinput(3, 0x045E, 0x028E, Some(1)));
        assert_eq!(slot(&r, 3), Some(2));
        // Two pads: gamepads start at P3.
        r.connect(ltek(4));
        assert_eq!((slot(&r, 2), slot(&r, 3)), (Some(2), Some(3)));
        r.disconnect(1);
        r.disconnect(4);
        assert_eq!((slot(&r, 2), slot(&r, 3)), (Some(0), Some(1)));
    }

    #[test]
    fn pacto_encoders_keep_xinput_order_and_share_with_pads() {
        for (board, n) in [
            ("1000T", 1u8),
            ("2000T", 2),
            ("2000H", 2),
            ("4000T", 4),
            ("4000H", 4),
        ] {
            let mut r = DeviceRegistry::new();
            r.connect(ltek(1));
            let name = format!("PactoTech-{board}-FW 20260701 0040");
            for i in 0..n {
                r.connect(named(10 + u64::from(i), &name, i));
            }
            for i in 0..n {
                assert_eq!(
                    slot(&r, 10 + u64::from(i)),
                    Some(i),
                    "{board} controller {i}"
                );
                assert_eq!(
                    r.by_backend_id(10 + u64::from(i)).unwrap().role,
                    Role::Encoder
                );
            }
            // A gamepad takes the first player neither holds.
            r.connect(named(20, "Xbox Controller", n));
            assert_eq!(slot(&r, 20), Some(n % MAX_PLAYERS), "{board} + gamepad");
        }
    }

    #[test]
    fn rules_pin_and_change_roles() {
        let mut r = DeviceRegistry::new();
        r.connect(ltek(1));
        r.connect(named(2, "Xbox Controller", 0));
        assert_eq!(slot(&r, 2), Some(1));
        let rule = |name: &str, role, player| DeviceRule {
            vid: 0x045E,
            pid: 0x028E,
            name: name.into(),
            role,
            player,
        };
        // Pinned to P4.
        assert!(r.set_rules(&[rule("", DeviceRole::Auto, Some(4))]));
        assert_eq!(slot(&r, 2), Some(3));
        // An XInput dance pad counts after the HID one.
        r.set_rules(&[rule("xbox", DeviceRole::Pad, None)]);
        assert_eq!(slot(&r, 2), Some(1));
        assert_eq!(r.by_backend_id(2).unwrap().role, Role::Pad);
        // Treated as an encoder it shares P1 with the pad.
        r.set_rules(&[rule("XBOX", DeviceRole::Encoder, None)]);
        assert_eq!(slot(&r, 2), Some(0));
        // A rule for another name doesn't apply.
        r.set_rules(&[rule("8BitDo", DeviceRole::Encoder, None)]);
        assert_eq!(slot(&r, 2), Some(1));
    }

    #[test]
    fn direct_input_gamepads_get_a_player_too() {
        let mut r = DeviceRegistry::new();
        let pad = r
            .connect(DeviceDescriptor {
                kind: DescriptorKind::Gamepad,
                ..hid(2, 0x054C, 0x09CC, None, None)
            })
            .unwrap();
        assert_eq!(r.gamepad_slots(), vec![(pad.clone(), 0)]);
        r.connect(ltek(1));
        assert_eq!(r.gamepad_slots(), vec![(pad, 1)]);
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
