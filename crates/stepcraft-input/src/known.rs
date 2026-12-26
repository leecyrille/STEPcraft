//! Built-in table of known devices (VID/PID → friendly name and button names).
//!
//! Known devices are always treated as raw HID button devices, even when SDL
//! has a gamepad mapping for them, so their buttons keep stable numbers.

/// A device StepStream knows by USB VID/PID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownDevice {
    pub vid: u16,
    pub pid: u16,
    /// Friendly name shown in menus and the input probe.
    pub name: &'static str,
    /// 1-based HID button number → label.
    pub buttons: &'static [(u16, &'static str)],
}

impl KnownDevice {
    /// The label of a 1-based HID button, if the table names it.
    pub fn button_name(&self, button: u16) -> Option<&'static str> {
        self.buttons
            .iter()
            .find(|(n, _)| *n == button)
            .map(|(_, name)| *name)
    }
}

/// All known devices.
pub const KNOWN_DEVICES: &[KnownDevice] = &[KnownDevice {
    // L-TEK EX PRO 2. Start and Down chatter ~1 ms; the release debounce hides it.
    vid: 0x03EB,
    pid: 0x8041,
    name: "L-TEK Dance Pad PRO",
    buttons: &[
        (1, "Left"),
        (2, "Right"),
        (3, "Up"),
        (4, "Down"),
        (11, "Back"),
        (12, "Start"),
    ],
}];

/// Looks up a device by USB VID/PID.
pub fn known_device(vid: u16, pid: u16) -> Option<&'static KnownDevice> {
    KNOWN_DEVICES.iter().find(|d| d.vid == vid && d.pid == pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ltek() {
        let d = known_device(0x03EB, 0x8041).unwrap();
        assert_eq!(d.name, "L-TEK Dance Pad PRO");
        assert_eq!(d.button_name(11), Some("Back"));
        assert_eq!(d.button_name(12), Some("Start"));
        assert_eq!(d.button_name(5), None);
        assert!(known_device(0x045E, 0x028E).is_none());
    }
}
