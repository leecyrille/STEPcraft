//! Human-readable names for keys, buttons and controls.

use stepcraft_config::bindings::{Control, DeviceKey, PadButton};

use crate::known::known_device;

/// Short display name for an SDL key name: "Escape" → "Esc", "Return" → "Enter".
pub fn key_display_name(key: &str) -> &str {
    match key {
        "Escape" => "Esc",
        "Return" => "Enter",
        "Backspace" => "Bksp",
        other => other,
    }
}

/// Xbox-layout name of a gamepad button ("A", "View", "Menu", ...).
pub fn pad_button_name(button: PadButton) -> &'static str {
    use PadButton::*;
    match button {
        DpadLeft => "D-pad Left",
        DpadDown => "D-pad Down",
        DpadUp => "D-pad Up",
        DpadRight => "D-pad Right",
        West => "X",
        South => "A",
        East => "B",
        North => "Y",
        Start => "Menu",
        Back => "View",
        LeftShoulder => "LB",
        RightShoulder => "RB",
        LeftTrigger => "LT",
        RightTrigger => "RT",
        LeftStick => "LS",
        RightStick => "RS",
        Guide => "Xbox",
    }
}

/// Name of a control as the player sees it: key names for the keyboard, Xbox
/// names for gamepads, known-device labels for HID pads, else "Button N".
pub fn control_name(device: &DeviceKey, control: &Control) -> String {
    match control {
        Control::Key(k) => key_display_name(k).to_string(),
        Control::Pad(b) => pad_button_name(*b).to_string(),
        Control::Button(n) => {
            let known = match device {
                DeviceKey::Hid { vid, pid, .. } => known_device(*vid, *pid),
                _ => None,
            };
            match known.and_then(|d| d.button_name(*n)) {
                Some(name) => name.to_string(),
                None => format!("Button {n}"),
            }
        }
    }
}

/// Technical description of a control, e.g. "button 1", "key Escape", "pad A".
pub fn control_id(control: &Control) -> String {
    match control {
        Control::Key(k) => format!("key {k}"),
        Control::Button(n) => format!("button {n}"),
        Control::Pad(b) => format!("pad {}", pad_button_name(*b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let ltek = DeviceKey::Hid {
            vid: 0x03EB,
            pid: 0x8041,
            instance: None,
        };
        let other = DeviceKey::Hid {
            vid: 0x1234,
            pid: 0x5678,
            instance: None,
        };
        assert_eq!(control_name(&ltek, &Control::Button(11)), "Back");
        assert_eq!(control_name(&other, &Control::Button(11)), "Button 11");
        assert_eq!(
            control_name(
                &DeviceKey::XInput { slot: 0 },
                &Control::Pad(PadButton::Back)
            ),
            "View"
        );
        assert_eq!(
            control_name(&DeviceKey::Keyboard, &Control::Key("Escape".into())),
            "Esc"
        );
        assert_eq!(control_id(&Control::Button(3)), "button 3");
    }
}
