//! Raw device events and resolved action events.

use stepcraft_config::bindings::{Action, Control, DeviceKey};

use crate::time::Timestamp;

/// One control changing state on one device, as reported by a backend.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RawEvent {
    pub device: DeviceKey,
    pub control: Control,
    pub pressed: bool,
    pub timestamp: Timestamp,
}

impl RawEvent {
    pub fn press(device: DeviceKey, control: Control, timestamp: Timestamp) -> Self {
        RawEvent {
            device,
            control,
            pressed: true,
            timestamp,
        }
    }

    pub fn release(device: DeviceKey, control: Control, timestamp: Timestamp) -> Self {
        RawEvent {
            device,
            control,
            pressed: false,
            timestamp,
        }
    }
}

/// A player action starting or ending, after binding resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActionEvent {
    /// The person playing (1-based), after [`PlayMode::route`](stepcraft_config::bindings::PlayMode::route).
    pub player: u8,
    /// Pad side for doubles: 0 = left pad, 1 = right pad. Always 0 otherwise.
    pub side: u8,
    pub action: Action,
    pub pressed: bool,
    pub timestamp: Timestamp,
}

impl ActionEvent {
    /// The note column this event hits, if it is an arrow. See [`column`].
    pub fn column(&self) -> Option<u8> {
        column(self.action, self.side)
    }
}

/// Note column for an arrow action: Left/Down/Up/Right = 0..3 on side 0 and
/// 4..7 on side 1 (dance-double columns 5-8). `None` for non-arrow actions.
pub fn column(action: Action, side: u8) -> Option<u8> {
    let base = match action {
        Action::Left => 0,
        Action::Down => 1,
        Action::Up => 2,
        Action::Right => 3,
        _ => return None,
    };
    Some(base + 4 * side)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns() {
        assert_eq!(column(Action::Left, 0), Some(0));
        assert_eq!(column(Action::Right, 0), Some(3));
        assert_eq!(column(Action::Left, 1), Some(4));
        assert_eq!(column(Action::Down, 1), Some(5));
        assert_eq!(column(Action::Right, 1), Some(7));
        assert_eq!(column(Action::Start, 0), None);
        let e = ActionEvent {
            player: 1,
            side: 1,
            action: Action::Up,
            pressed: true,
            timestamp: Timestamp::ZERO,
        };
        assert_eq!(e.column(), Some(6));
    }
}
