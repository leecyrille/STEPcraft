//! XInput controllers are matched by slot and ignore DirectInput dance pads
//! and keyboard mappings, and the other way round. Plugging in XInput
//! controllers or arcade encoders never displaces a dance pad mapped by
//! DirectInput (VID/PID) or keyboard. Gamepads take the first player no
//! dance pad holds (Lee, Dec 20), so with two pads the first XInput
//! gamepad plays as P3 (slot 2).

use stepcraft_config::bindings::{
    Action, Binding, BindingLayer, BindingTable, Control, DeviceKey, PadButton, PlayMode,
};
use stepcraft_input::{
    ActionEvent, DescriptorKind, DeviceDescriptor, DeviceRegistry, RawEvent, Resolver, Timestamp,
};

const LTEK_VID: u16 = 0x03EB;
const LTEK_PID: u16 = 0x8041;

fn hid(id: u64, vid: u16, pid: u16, serial: &str) -> DeviceDescriptor {
    DeviceDescriptor {
        backend_id: id,
        name: "pad".into(),
        vid,
        pid,
        serial: Some(serial.into()),
        path: Some(format!("usb-{id}")),
        kind: DescriptorKind::Hid { is_xinput: false },
    }
}

fn xinput(id: u64, vid: u16, pid: u16, slot: Option<u8>) -> DeviceDescriptor {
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

/// P1 = dance pad A, P2 = dance pad B (identical, pinned by serial),
/// P3 = keyboard, P4 = XInput slot 2.
fn table() -> BindingTable {
    let mut t = BindingTable::default();
    let pad = |serial: &str| DeviceKey::Hid {
        vid: LTEK_VID,
        pid: LTEK_PID,
        instance: Some(serial.into()),
    };
    for (player, dev) in [(1, pad("A")), (2, pad("B"))] {
        t.add(
            player,
            BindingLayer::Game,
            Action::Left,
            Binding {
                device: dev,
                control: Control::Button(1),
            },
        );
    }
    t.add(
        3,
        BindingLayer::Game,
        Action::Left,
        Binding {
            device: DeviceKey::Keyboard,
            control: Control::Key("Left".into()),
        },
    );
    t.add(
        4,
        BindingLayer::Game,
        Action::Left,
        Binding {
            device: DeviceKey::XInput { slot: 2 },
            control: Control::Pad(PadButton::DpadLeft),
        },
    );
    t
}

/// Presses then releases `control` on backend device `id`; returns the
/// players whose Left went down.
fn press(reg: &DeviceRegistry, r: &mut Resolver, id: u64, control: Control) -> Vec<u8> {
    let Some(key) = reg.key_for(id) else {
        return vec![];
    };
    let mut out: Vec<ActionEvent> = vec![];
    for pressed in [true, false] {
        r.resolve(
            &RawEvent {
                device: key.clone(),
                control: control.clone(),
                pressed,
                timestamp: Timestamp::from_millis(0),
            },
            &mut out,
        );
    }
    out.iter()
        .filter(|e| e.pressed && e.action == Action::Left)
        .map(|e| e.player)
        .collect()
}

#[test]
fn xinput_controllers_never_displace_dance_pads_or_keyboard() {
    let mut reg = DeviceRegistry::new();
    let mut r = Resolver::new(table(), PlayMode::FourPlayer);
    reg.connect(DeviceDescriptor::keyboard(100));
    let pad_a = reg.connect(hid(1, LTEK_VID, LTEK_PID, "A")).unwrap();
    let pad_b = reg.connect(hid(2, LTEK_VID, LTEK_PID, "B")).unwrap();
    let check = |reg: &DeviceRegistry, r: &mut Resolver| {
        assert_eq!(reg.key_for(1), Some(&pad_a));
        assert_eq!(reg.key_for(2), Some(&pad_b));
        assert_eq!(press(reg, r, 1, Control::Button(1)), vec![1]);
        assert_eq!(press(reg, r, 2, Control::Button(1)), vec![2]);
        assert_eq!(press(reg, r, 100, Control::Key("Left".into())), vec![3]);
    };
    check(&reg, &mut r);

    // XInput gamepads skip the players the two pads hold.
    assert_eq!(
        reg.connect(xinput(10, 0x045E, 0x028E, None)),
        Some(DeviceKey::XInput { slot: 2 })
    );
    check(&reg, &mut r);
    assert_eq!(
        press(&reg, &mut r, 10, Control::Pad(PadButton::DpadLeft)),
        vec![4]
    );

    // An arcade encoder in XInput mode, even one reporting the pad's own
    // VID/PID, takes the next free player and leaves the DirectInput pads
    // alone; with every player taken the next one shares.
    assert_eq!(
        reg.connect(xinput(11, LTEK_VID, LTEK_PID, None)),
        Some(DeviceKey::XInput { slot: 3 })
    );
    assert_eq!(
        reg.connect(xinput(12, 0x16C0, 0x05E1, Some(3))),
        Some(DeviceKey::XInput { slot: 2 })
    );
    check(&reg, &mut r);
    // The encoder's buttons never reach the pads' players (button numbers
    // are not XInput controls, and slot 3 has no binding here).
    assert!(press(&reg, &mut r, 11, Control::Button(1)).is_empty());
    assert!(press(&reg, &mut r, 11, Control::Pad(PadButton::DpadLeft)).is_empty());

    // Unplug and replug in another order: still the same keys.
    reg.disconnect(10);
    reg.disconnect(11);
    reg.disconnect(1);
    assert_eq!(
        reg.connect(hid(1, LTEK_VID, LTEK_PID, "A")),
        Some(pad_a.clone())
    );
    check(&reg, &mut r);
    assert_eq!(
        reg.connect(xinput(13, 0x045E, 0x028E, None)),
        Some(DeviceKey::XInput { slot: 2 })
    );
    check(&reg, &mut r);
}

#[test]
fn dance_pads_never_take_xinput_slots() {
    let mut reg = DeviceRegistry::new();
    assert_eq!(
        reg.connect(xinput(10, 0x045E, 0x028E, None)),
        Some(DeviceKey::XInput { slot: 0 })
    );
    // Pads and an unknown DirectInput encoder plugged in afterwards get HID
    // keys; the gamepad steps aside to P2 for the pad, not for the encoder.
    assert!(matches!(
        reg.connect(hid(1, LTEK_VID, LTEK_PID, "A")),
        Some(DeviceKey::Hid { .. })
    ));
    assert!(matches!(
        reg.connect(hid(2, 0xD209, 0x0501, "enc")),
        Some(DeviceKey::Hid { .. })
    ));
    assert_eq!(reg.key_for(10), Some(&DeviceKey::XInput { slot: 1 }));
    assert_eq!(
        reg.connect(xinput(11, 0x045E, 0x028E, None)),
        Some(DeviceKey::XInput { slot: 2 })
    );
}
