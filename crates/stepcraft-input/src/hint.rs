//! The song wheel's quit hint, built from live bindings.

use stepcraft_config::bindings::{
    Action, Binding, BindingLayer, BindingTable, Control, DeviceKey, PlayMode,
};

use crate::names::{control_name, key_display_name};
use crate::registry::{DeviceInfo, DeviceRegistry};

/// Builds the wheel footer, e.g. `Quit: Hold Esc  |  Pad/XInput: Back + Start`.
///
/// Uses the menu layer (falling back to game bindings) of every mapping slot
/// the mode uses. The keyboard part lists the keys bound to Back, held ("Hold Esc"). Then, for
/// each connected pad or gamepad that has both Back and Start bound, the
/// combo is named the way that device labels it: known-device names for HID
/// pads ("Back + Start" on the L-TEK), Xbox names for XInput ("View + Menu"),
/// otherwise "Button 11 + Button 12". Device classes with the same combo are
/// merged ("Pad/XInput").
pub fn footer_hint(table: &BindingTable, mode: PlayMode, devices: &DeviceRegistry) -> String {
    let slots: Vec<u8> = (1..=4).filter(|s| mode.route(*s).is_some()).collect();
    let bindings = |action: Action| -> Vec<&Binding> {
        slots
            .iter()
            .flat_map(|s| table.for_action(*s, BindingLayer::Menu, action))
            .collect()
    };
    let back = bindings(Action::Back);
    let start = bindings(Action::Start);

    let mut keys: Vec<&str> = Vec::new();
    for b in &back {
        if let (DeviceKey::Keyboard, Control::Key(k)) = (&b.device, &b.control) {
            let k = key_display_name(k);
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
    }

    // (class labels, combo) in first-seen order.
    let mut combos: Vec<(Vec<&'static str>, String)> = Vec::new();
    for dev in devices.devices() {
        let class = match dev.key {
            DeviceKey::Keyboard => continue,
            DeviceKey::Hid { .. } => "Pad",
            DeviceKey::XInput { .. } => "XInput",
        };
        let (Some(b), Some(s)) = (first_for(dev, &back), first_for(dev, &start)) else {
            continue;
        };
        let combo = format!(
            "{} + {}",
            control_name(&dev.key, b),
            control_name(&dev.key, s)
        );
        match combos.iter_mut().find(|(_, c)| *c == combo) {
            Some((labels, _)) => {
                if !labels.contains(&class) {
                    labels.push(class);
                }
            }
            None => combos.push((vec![class], combo)),
        }
    }

    let mut parts: Vec<String> = Vec::new();
    if !keys.is_empty() {
        parts.push(format!("Hold {}", keys.join(" / ")));
    }
    for (labels, combo) in combos {
        parts.push(format!("{}: {combo}", labels.join("/")));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("Quit: {}", parts.join("  |  "))
    }
}

/// The first control in `bindings` that applies to this connected device
/// (instance-less HID bindings match any instance).
fn first_for<'a>(dev: &DeviceInfo, bindings: &[&'a Binding]) -> Option<&'a Control> {
    bindings
        .iter()
        .find(|b| binding_matches(&b.device, &dev.key))
        .map(|b| &b.control)
}

fn binding_matches(bound: &DeviceKey, device: &DeviceKey) -> bool {
    match (bound, device) {
        (
            DeviceKey::Hid {
                vid,
                pid,
                instance: None,
            },
            DeviceKey::Hid { vid: v, pid: p, .. },
        ) => vid == v && pid == p,
        _ => bound == device,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{DescriptorKind, DeviceDescriptor};

    fn registry(ltek: bool, xinput: bool, generic: bool) -> DeviceRegistry {
        let mut r = DeviceRegistry::new();
        r.connect(DeviceDescriptor::keyboard(0));
        let mk = |id, vid, pid, kind| DeviceDescriptor {
            backend_id: id,
            name: "Dev".into(),
            vid,
            pid,
            serial: None,
            path: None,
            kind,
        };
        if ltek {
            r.connect(mk(
                1,
                0x03EB,
                0x8041,
                DescriptorKind::Hid { is_xinput: false },
            ));
        }
        if xinput {
            r.connect(mk(
                2,
                0x045E,
                0x028E,
                DescriptorKind::XInput { slot: Some(0) },
            ));
        }
        if generic {
            r.connect(mk(
                3,
                0x1234,
                0x0001,
                DescriptorKind::Hid { is_xinput: false },
            ));
        }
        r
    }

    #[test]
    fn keyboard_only() {
        let t = BindingTable::defaults();
        assert_eq!(
            footer_hint(&t, PlayMode::Solo, &registry(false, false, false)),
            "Quit: Hold Esc"
        );
    }

    #[test]
    fn ltek_and_xbox() {
        let t = BindingTable::defaults();
        assert_eq!(
            footer_hint(&t, PlayMode::Solo, &registry(true, true, false)),
            "Quit: Hold Esc  |  Pad: Back + Start  |  XInput: View + Menu"
        );
    }

    #[test]
    fn identical_combos_merge_and_generic_buttons() {
        let mut t = BindingTable::defaults();
        // Generic HID pad with Back=11 Start=12, and an L-TEK whose labels say Back/Start.
        for (a, n) in [(Action::Back, 11), (Action::Start, 12)] {
            t.add(
                1,
                BindingLayer::Game,
                a,
                Binding {
                    device: DeviceKey::Hid {
                        vid: 0x1234,
                        pid: 0x0001,
                        instance: None,
                    },
                    control: Control::Button(n),
                },
            );
        }
        assert_eq!(
            footer_hint(&t, PlayMode::Solo, &registry(false, false, true)),
            "Quit: Hold Esc  |  Pad: Button 11 + Button 12"
        );
        // Two identical pads with the same combo are listed once.
        let mut t2 = BindingTable::defaults();
        t2.bindings
            .retain(|b| !matches!(b.binding.device, DeviceKey::XInput { .. }));
        let mut r = registry(true, false, false);
        r.connect(DeviceDescriptor {
            backend_id: 9,
            name: "Pad".into(),
            vid: 0x03EB,
            pid: 0x8041,
            serial: Some("2".into()),
            path: None,
            kind: DescriptorKind::Hid { is_xinput: false },
        });
        assert_eq!(
            footer_hint(&t2, PlayMode::Solo, &r),
            "Quit: Hold Esc  |  Pad: Back + Start"
        );
    }

    #[test]
    fn unused_slots_ignored() {
        // In 2P, an XInput pad pinned to P3 does not count.
        let t = BindingTable::defaults();
        let mut r = DeviceRegistry::new();
        r.connect(DeviceDescriptor {
            backend_id: 1,
            name: "Xbox".into(),
            vid: 0x045E,
            pid: 0x028E,
            serial: None,
            path: None,
            kind: DescriptorKind::XInput { slot: Some(2) },
        });
        r.set_rules(&[stepcraft_config::DeviceRule {
            vid: 0x045E,
            pid: 0x028E,
            name: String::new(),
            role: stepcraft_config::DeviceRole::Auto,
            player: Some(3),
        }]);
        assert_eq!(footer_hint(&t, PlayMode::TwoPlayer, &r), "Quit: Hold Esc");
        assert_eq!(
            footer_hint(&t, PlayMode::FourPlayer, &r),
            "Quit: Hold Esc  |  XInput: View + Menu"
        );
        assert_eq!(
            footer_hint(&BindingTable::default(), PlayMode::Solo, &r),
            ""
        );
    }

    #[test]
    fn no_keyboard_back() {
        let mut t = BindingTable::defaults();
        t.bindings
            .retain(|b| b.binding.device != DeviceKey::Keyboard);
        let r = registry(true, true, false);
        let s = footer_hint(&t, PlayMode::Solo, &r);
        assert_eq!(s, "Quit: Pad: Back + Start  |  XInput: View + Menu");
    }
}
