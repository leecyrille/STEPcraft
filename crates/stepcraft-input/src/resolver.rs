//! Binding resolution: raw device events → player actions.
//!
//! The [`Resolver`] indexes a [`BindingTable`] for the current [`PlayMode`]
//! and [`BindingLayer`], then turns each [`RawEvent`] into zero or more
//! [`ActionEvent`]s:
//!
//! * Each binding's mapping slot goes through [`PlayMode::route`] to get the
//!   player and pad side; slots unused by the mode are ignored.
//! * The menu layer falls back to game bindings per action
//!   ([`BindingTable::for_action`]).
//! * Several bindings can drive the same `(player, side, action)` (e.g. arrow
//!   key and D-pad, or every slot in SOLO). The action is pressed when the
//!   first of them goes down and released when the last one comes up.
//! * HID bindings without an `instance` match every device with that VID/PID,
//!   except a device that some binding names by instance ("pinned"): once a
//!   pad is pinned, generic bindings no longer apply to it. This is what keeps
//!   two identical pads apart in DOUBLES.
//! * A DirectInput gamepad (HID key, [`Control::Pad`] buttons) that no binding
//!   names by its VID/PID yet plays as the gamepad of the player the registry
//!   assigned it (P1, or the first player no dance pad holds), so a new pad
//!   works out of the box; once any binding names its VID/PID, only those
//!   apply.
//! * A held control remembers what it pressed, so its release always undoes
//!   exactly that, even if the layer, mode or table changed in between.

use std::collections::{HashMap, HashSet};

use stepcraft_config::bindings::{
    Action, BindingLayer, BindingTable, Control, DeviceKey, PlayMode,
};

use crate::event::{ActionEvent, RawEvent};
use crate::time::Timestamp;

/// Every action, for indexing. (Mirrors `stepcraft_config::bindings::Action`.)
pub const ALL_ACTIONS: [Action; 14] = [
    Action::Left,
    Action::Down,
    Action::Up,
    Action::Right,
    Action::Start,
    Action::Back,
    Action::PrevGroup,
    Action::NextGroup,
    Action::Random,
    Action::ToggleFilter,
    Action::RangeDown,
    Action::RangeUp,
    Action::Search,
    Action::Favorite,
];

/// Where a binding sends its input: a player, a pad side and an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Target {
    pub player: u8,
    pub side: u8,
    pub action: Action,
}

type ControlKey = (DeviceKey, Control);

/// Resolves raw events to action events. See the module docs.
#[derive(Debug, Clone)]
pub struct Resolver {
    table: BindingTable,
    mode: PlayMode,
    layer: BindingLayer,
    /// (device key as bound, control) → targets.
    index: HashMap<ControlKey, Vec<Target>>,
    /// HID keys named with an explicit instance somewhere in the table.
    pinned: HashSet<DeviceKey>,
    /// VID/PIDs named by any HID binding (bound DirectInput devices).
    bound_hid: HashSet<(u16, u16)>,
    /// The XInput binding slot each unbound DirectInput gamepad plays as
    /// (from [`crate::DeviceRegistry::gamepad_slots`]; default slot 0, P1).
    gamepad_slots: HashMap<DeviceKey, u8>,
    /// Held control → the targets its press activated.
    held: HashMap<ControlKey, Vec<Target>>,
    /// How many held controls keep each target down.
    counts: HashMap<Target, u32>,
}

impl Resolver {
    pub fn new(table: BindingTable, mode: PlayMode) -> Self {
        let mut r = Resolver {
            table,
            mode,
            layer: BindingLayer::Game,
            index: HashMap::new(),
            pinned: HashSet::new(),
            bound_hid: HashSet::new(),
            gamepad_slots: HashMap::new(),
            held: HashMap::new(),
            counts: HashMap::new(),
        };
        r.rebuild();
        r
    }

    pub fn table(&self) -> &BindingTable {
        &self.table
    }

    pub fn mode(&self) -> PlayMode {
        self.mode
    }

    pub fn layer(&self) -> BindingLayer {
        self.layer
    }

    /// Replaces the bindings. Held controls still release what they pressed.
    pub fn set_table(&mut self, table: BindingTable) {
        self.table = table;
        self.rebuild();
    }

    pub fn set_mode(&mut self, mode: PlayMode) {
        if mode != self.mode {
            self.mode = mode;
            self.rebuild();
        }
    }

    /// Switches between menu and game bindings.
    pub fn set_layer(&mut self, layer: BindingLayer) {
        if layer != self.layer {
            self.layer = layer;
            self.rebuild();
        }
    }

    /// Which player's gamepad bindings each unbound DirectInput gamepad
    /// uses (as a 0-based XInput slot). Held controls still release what
    /// they pressed.
    pub fn set_gamepad_slots(&mut self, slots: &[(DeviceKey, u8)]) {
        if slots.len() == self.gamepad_slots.len()
            && slots
                .iter()
                .all(|(k, s)| self.gamepad_slots.get(k) == Some(s))
        {
            return;
        }
        self.gamepad_slots = slots.iter().cloned().collect();
    }

    /// The targets a control would drive right now (for binding UIs and the probe).
    pub fn targets(&self, device: &DeviceKey, control: &Control) -> Vec<Target> {
        let mut out: Vec<Target> = Vec::new();
        let mut add = |key: &DeviceKey| {
            if let Some(ts) = self.index.get(&(key.clone(), control.clone())) {
                for t in ts {
                    if !out.contains(t) {
                        out.push(*t);
                    }
                }
            }
        };
        add(device);
        if let DeviceKey::Hid {
            vid,
            pid,
            instance: Some(_),
        } = device
        {
            if !self.pinned.contains(device) {
                add(&DeviceKey::Hid {
                    vid: *vid,
                    pid: *pid,
                    instance: None,
                });
            }
        }
        // An unbound DirectInput gamepad plays as its assigned player's
        // gamepad (P1 unless a pad holds it).
        if let (DeviceKey::Hid { vid, pid, .. }, Control::Pad(_)) = (device, control) {
            if !self.bound_hid.contains(&(*vid, *pid)) {
                let slot = self.gamepad_slots.get(device).copied().unwrap_or(0);
                add(&DeviceKey::XInput { slot });
            }
        }
        out
    }

    /// Resolves one (debounced) raw event, appending action events to `out`.
    pub fn resolve(&mut self, ev: &RawEvent, out: &mut Vec<ActionEvent>) {
        let key = (ev.device.clone(), ev.control.clone());
        if ev.pressed {
            if self.held.contains_key(&key) {
                return; // already down
            }
            let targets = self.targets(&ev.device, &ev.control);
            for t in &targets {
                let n = self.counts.entry(*t).or_insert(0);
                *n += 1;
                if *n == 1 {
                    out.push(action_event(*t, true, ev.timestamp));
                }
            }
            self.held.insert(key, targets);
        } else if let Some(targets) = self.held.remove(&key) {
            self.release_targets(&targets, ev.timestamp, out);
        }
    }

    /// Releases everything held by one device (e.g. it was unplugged).
    pub fn release_device(
        &mut self,
        device: &DeviceKey,
        timestamp: Timestamp,
        out: &mut Vec<ActionEvent>,
    ) {
        let keys: Vec<ControlKey> = self
            .held
            .keys()
            .filter(|(d, _)| d == device)
            .cloned()
            .collect();
        for k in keys {
            if let Some(targets) = self.held.remove(&k) {
                self.release_targets(&targets, timestamp, out);
            }
        }
    }

    /// Releases everything (e.g. window lost focus).
    pub fn release_all(&mut self, timestamp: Timestamp, out: &mut Vec<ActionEvent>) {
        let mut targets: Vec<Target> = self.counts.keys().copied().collect();
        targets.sort();
        for t in targets {
            out.push(action_event(t, false, timestamp));
        }
        self.held.clear();
        self.counts.clear();
    }

    /// Whether an action is currently down for a player and side.
    pub fn is_down(&self, player: u8, side: u8, action: Action) -> bool {
        self.counts.contains_key(&Target {
            player,
            side,
            action,
        })
    }

    fn release_targets(
        &mut self,
        targets: &[Target],
        timestamp: Timestamp,
        out: &mut Vec<ActionEvent>,
    ) {
        for t in targets {
            if let Some(n) = self.counts.get_mut(t) {
                *n -= 1;
                if *n == 0 {
                    self.counts.remove(t);
                    out.push(action_event(*t, false, timestamp));
                }
            }
        }
    }

    fn rebuild(&mut self) {
        self.index.clear();
        self.pinned = self
            .table
            .bindings
            .iter()
            .map(|b| &b.binding.device)
            .filter(|d| {
                matches!(
                    d,
                    DeviceKey::Hid {
                        instance: Some(_),
                        ..
                    }
                )
            })
            .cloned()
            .collect();
        self.bound_hid = self
            .table
            .bindings
            .iter()
            .filter_map(|b| match &b.binding.device {
                DeviceKey::Hid { vid, pid, .. } => Some((*vid, *pid)),
                _ => None,
            })
            .collect();
        let mut slots: Vec<u8> = self.table.bindings.iter().map(|b| b.player).collect();
        slots.sort_unstable();
        slots.dedup();
        for slot in slots {
            let Some((player, side)) = self.mode.route(slot) else {
                continue;
            };
            for action in ALL_ACTIONS {
                for b in self.table.for_action(slot, self.layer, action) {
                    let t = Target {
                        player,
                        side,
                        action,
                    };
                    let v = self
                        .index
                        .entry((b.device.clone(), b.control.clone()))
                        .or_default();
                    if !v.contains(&t) {
                        v.push(t);
                    }
                }
            }
        }
    }
}

fn action_event(t: Target, pressed: bool, timestamp: Timestamp) -> ActionEvent {
    ActionEvent {
        player: t.player,
        side: t.side,
        action: t.action,
        pressed,
        timestamp,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::bindings::{Binding, PadButton};

    const LTEK: DeviceKey = DeviceKey::Hid {
        vid: 0x03EB,
        pid: 0x8041,
        instance: None,
    };

    fn ltek(inst: &str) -> DeviceKey {
        DeviceKey::Hid {
            vid: 0x03EB,
            pid: 0x8041,
            instance: Some(inst.into()),
        }
    }

    fn raw(device: &DeviceKey, control: Control, pressed: bool, ms: u64) -> RawEvent {
        RawEvent {
            device: device.clone(),
            control,
            pressed,
            timestamp: Timestamp::from_millis(ms),
        }
    }

    fn act(player: u8, side: u8, action: Action, pressed: bool, ms: u64) -> ActionEvent {
        ActionEvent {
            player,
            side,
            action,
            pressed,
            timestamp: Timestamp::from_millis(ms),
        }
    }

    fn run(r: &mut Resolver, evs: &[RawEvent]) -> Vec<ActionEvent> {
        let mut out = vec![];
        for e in evs {
            r.resolve(e, &mut out);
        }
        out
    }

    #[test]
    fn solo_defaults_ltek_keyboard_and_xinput_all_drive_p1() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::Solo);
        let x1 = DeviceKey::XInput { slot: 1 };
        let out = run(
            &mut r,
            &[
                raw(&ltek("SER1"), Control::Button(1), true, 0),
                raw(&DeviceKey::Keyboard, Control::Key("Up".into()), true, 1),
                raw(&x1, Control::Pad(PadButton::South), true, 2),
                raw(&x1, Control::Pad(PadButton::Start), true, 3),
            ],
        );
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Left, true, 0),
                act(1, 0, Action::Up, true, 1),
                act(1, 0, Action::Down, true, 2),
                act(1, 0, Action::Start, true, 3),
            ]
        );
    }

    #[test]
    fn press_on_first_down_release_on_last_up() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::Solo);
        let kb = DeviceKey::Keyboard;
        let out = run(
            &mut r,
            &[
                raw(&kb, Control::Key("Left".into()), true, 0),
                raw(&kb, Control::Key("A".into()), true, 1),
                raw(&LTEK, Control::Button(1), true, 2),
                raw(&kb, Control::Key("Left".into()), false, 3),
                raw(&kb, Control::Key("Left".into()), true, 4),
                raw(&kb, Control::Key("A".into()), false, 5),
                raw(&LTEK, Control::Button(1), true, 6), // repeated press: ignored
                raw(&LTEK, Control::Button(1), false, 7),
                raw(&kb, Control::Key("Left".into()), false, 8),
                raw(&kb, Control::Key("Left".into()), false, 9), // stray release: ignored
            ],
        );
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Left, true, 0),
                act(1, 0, Action::Left, false, 8)
            ]
        );
        assert!(!r.is_down(1, 0, Action::Left));
    }

    #[test]
    fn two_player_routes_xinput_slots() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::TwoPlayer);
        let out = run(
            &mut r,
            &[
                raw(
                    &DeviceKey::XInput { slot: 0 },
                    Control::Pad(PadButton::DpadLeft),
                    true,
                    0,
                ),
                raw(
                    &DeviceKey::XInput { slot: 1 },
                    Control::Pad(PadButton::DpadLeft),
                    true,
                    1,
                ),
                // Slot 2 drives mapping P3, unused in 2P.
                raw(
                    &DeviceKey::XInput { slot: 2 },
                    Control::Pad(PadButton::DpadLeft),
                    true,
                    2,
                ),
            ],
        );
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Left, true, 0),
                act(2, 0, Action::Left, true, 1)
            ]
        );
    }

    fn doubles_table() -> BindingTable {
        // Two identical L-TEKs: P1 mapping = pad A (left), P2 mapping = pad B (right).
        let mut t = BindingTable::default();
        for (slot, inst) in [(1, "A"), (2, "B")] {
            for (a, n) in [
                (Action::Left, 1),
                (Action::Right, 2),
                (Action::Up, 3),
                (Action::Down, 4),
            ] {
                t.add(
                    slot,
                    BindingLayer::Game,
                    a,
                    Binding {
                        device: ltek(inst),
                        control: Control::Button(n),
                    },
                );
            }
        }
        // A generic (instance-less) binding as left by the defaults.
        t.add(
            1,
            BindingLayer::Game,
            Action::Start,
            Binding {
                device: LTEK,
                control: Control::Button(12),
            },
        );
        t
    }

    #[test]
    fn doubles_two_identical_pads() {
        let mut r = Resolver::new(doubles_table(), PlayMode::Doubles);
        let out = run(
            &mut r,
            &[
                raw(&ltek("A"), Control::Button(1), true, 0),
                raw(&ltek("B"), Control::Button(1), true, 1),
                raw(&ltek("B"), Control::Button(2), true, 2),
                // Pinned pads ignore the generic Start binding...
                raw(&ltek("B"), Control::Button(12), true, 3),
                // ...but an unpinned third pad gets it.
                raw(&ltek("C"), Control::Button(12), true, 4),
            ],
        );
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Left, true, 0),
                act(1, 1, Action::Left, true, 1),
                act(1, 1, Action::Right, true, 2),
                act(1, 0, Action::Start, true, 4),
            ]
        );
        assert_eq!(out[1].column(), Some(4));
        assert_eq!(out[2].column(), Some(7));
    }

    #[test]
    fn two_player_double_routes_four_slots() {
        let mut t = BindingTable::default();
        for slot in 1..=4u8 {
            t.add(
                slot,
                BindingLayer::Game,
                Action::Down,
                Binding {
                    device: DeviceKey::XInput { slot: slot - 1 },
                    control: Control::Pad(PadButton::South),
                },
            );
        }
        let mut r = Resolver::new(t, PlayMode::TwoPlayerDouble);
        let evs: Vec<_> = (0..4u8)
            .map(|s| {
                raw(
                    &DeviceKey::XInput { slot: s },
                    Control::Pad(PadButton::South),
                    true,
                    s.into(),
                )
            })
            .collect();
        let out = run(&mut r, &evs);
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Down, true, 0),
                act(1, 1, Action::Down, true, 1),
                act(2, 0, Action::Down, true, 2),
                act(2, 1, Action::Down, true, 3),
            ]
        );
    }

    #[test]
    fn menu_layer_overrides_and_falls_back() {
        let mut t = BindingTable::defaults();
        // In menus, Space is Start; Back has no menu binding and falls back.
        t.add(
            1,
            BindingLayer::Menu,
            Action::Start,
            Binding {
                device: DeviceKey::Keyboard,
                control: Control::Key("Space".into()),
            },
        );
        let mut r = Resolver::new(t, PlayMode::Solo);
        r.set_layer(BindingLayer::Menu);
        assert_eq!(r.layer(), BindingLayer::Menu);
        let kb = DeviceKey::Keyboard;
        let out = run(
            &mut r,
            &[
                raw(&kb, Control::Key("Return".into()), true, 0),
                raw(&kb, Control::Key("Space".into()), true, 1),
                raw(&kb, Control::Key("Escape".into()), true, 2),
            ],
        );
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Start, true, 1),
                act(1, 0, Action::Back, true, 2)
            ]
        );
    }

    #[test]
    fn release_survives_layer_and_mode_changes() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::TwoPlayer);
        let pad = DeviceKey::XInput { slot: 1 };
        let mut out = run(
            &mut r,
            &[raw(&pad, Control::Pad(PadButton::Start), true, 0)],
        );
        r.set_mode(PlayMode::Solo);
        r.set_layer(BindingLayer::Menu);
        r.resolve(
            &raw(&pad, Control::Pad(PadButton::Start), false, 5),
            &mut out,
        );
        assert_eq!(
            out,
            vec![
                act(2, 0, Action::Start, true, 0),
                act(2, 0, Action::Start, false, 5)
            ]
        );
    }

    #[test]
    fn release_device_and_all() {
        let mut r = Resolver::new(BindingTable::defaults(), PlayMode::Solo);
        let mut out = run(
            &mut r,
            &[
                raw(&LTEK, Control::Button(1), true, 0),
                raw(&LTEK, Control::Button(4), true, 0),
                raw(&DeviceKey::Keyboard, Control::Key("Left".into()), true, 0),
                raw(&DeviceKey::Keyboard, Control::Key("Up".into()), true, 0),
            ],
        );
        out.clear();
        r.release_device(&LTEK, Timestamp::from_millis(9), &mut out);
        assert_eq!(
            out,
            vec![act(1, 0, Action::Down, false, 9)],
            "Left still held by the keyboard"
        );
        out.clear();
        r.release_all(Timestamp::from_millis(10), &mut out);
        assert_eq!(
            out,
            vec![
                act(1, 0, Action::Left, false, 10),
                act(1, 0, Action::Up, false, 10)
            ]
        );
        assert!(!r.is_down(1, 0, Action::Left));
    }

    /// A DirectInput gamepad is matched by VID/PID: once bound, it drives
    /// its own player whatever its plug-in order, and unbound ones play P1.
    #[test]
    fn directinput_gamepads_by_vid_pid() {
        let ps = |inst: &str| DeviceKey::Hid {
            vid: 0x054C,
            pid: 0x09CC,
            instance: Some(inst.into()),
        };
        let other = DeviceKey::Hid {
            vid: 0x2DC8,
            pid: 0x6006,
            instance: None,
        };
        let mut t = BindingTable::defaults();
        t.add(
            3,
            BindingLayer::Game,
            Action::Left,
            Binding {
                device: DeviceKey::Hid {
                    vid: 0x054C,
                    pid: 0x09CC,
                    instance: None,
                },
                control: Control::Pad(PadButton::DpadLeft),
            },
        );
        let mut r = Resolver::new(t, PlayMode::FourPlayer);
        let out = run(
            &mut r,
            &[
                raw(&ps("A"), Control::Pad(PadButton::DpadLeft), true, 0),
                // Bound by VID/PID: its other buttons do nothing (not P1).
                raw(&ps("A"), Control::Pad(PadButton::DpadRight), true, 1),
                // Unbound DirectInput gamepad: plays as P1's gamepad.
                raw(&other, Control::Pad(PadButton::DpadRight), true, 2),
                // XInput slot 1 is still P2, untouched by DirectInput pads.
                raw(
                    &DeviceKey::XInput { slot: 1 },
                    Control::Pad(PadButton::DpadUp),
                    true,
                    3,
                ),
            ],
        );
        assert_eq!(
            out,
            vec![
                act(3, 0, Action::Left, true, 0),
                act(1, 0, Action::Right, true, 2),
                act(2, 0, Action::Up, true, 3),
            ]
        );
    }

    #[test]
    fn same_control_bound_twice_in_solo_is_one_target() {
        let mut t = BindingTable::default();
        let b = Binding {
            device: DeviceKey::Keyboard,
            control: Control::Key("J".into()),
        };
        t.add(1, BindingLayer::Game, Action::Left, b.clone());
        t.add(2, BindingLayer::Game, Action::Left, b);
        let r = Resolver::new(t, PlayMode::Solo);
        assert_eq!(
            r.targets(&DeviceKey::Keyboard, &Control::Key("J".into())),
            vec![Target {
                player: 1,
                side: 0,
                action: Action::Left
            }]
        );
    }
}
