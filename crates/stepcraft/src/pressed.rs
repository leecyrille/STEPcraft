//! What the arrows are really pressed on during a song. A profile's
//! `play_style` is only what someone chose; keyboard and dance pad scores
//! are "quite different" (Lee, Dec 24), so the skill rating goes by this.

use stepcraft_config::bindings::DeviceKey;
use stepcraft_input::{DeviceInfo, Role};

use crate::app::RawPress;

/// Counts what the arrows are pressed on during a song.
#[derive(Debug, Clone, Default)]
pub struct PressedOn {
    keyboard: usize,
    pad: usize,
    encoder: usize,
    gamepad: usize,
}

impl PressedOn {
    pub fn count(&mut self, presses: &[RawPress], devices: &[DeviceInfo]) {
        for p in presses {
            if p.device == DeviceKey::Keyboard {
                self.keyboard += 1;
                continue;
            }
            match devices.iter().find(|d| d.key == p.device).map(|d| d.role) {
                Some(Role::Pad) => self.pad += 1,
                Some(Role::Encoder) => self.encoder += 1,
                _ => self.gamepad += 1,
            }
        }
    }

    /// The kind with nearly all presses (a stray Start on another device
    /// doesn't matter), `mixed`, or empty when nothing was pressed.
    pub fn name(&self) -> &'static str {
        let kinds = [
            (self.keyboard, "keyboard"),
            (self.pad, "pad"),
            (self.encoder, "encoder"),
            (self.gamepad, "gamepad"),
        ];
        let total: usize = kinds.iter().map(|k| k.0).sum();
        if total == 0 {
            return "";
        }
        kinds
            .iter()
            .find(|k| k.0 * 10 >= total * 9)
            .map_or("mixed", |k| k.1)
    }

    /// Whether the song was played on a keyboard. When the presses don't
    /// say (another kind of controller, or players on different devices),
    /// it is what the profile is set to.
    pub fn on_keyboard(&self, set_to_keyboard: bool) -> bool {
        match self.name() {
            "keyboard" => true,
            "pad" => false,
            _ => set_to_keyboard,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_kind_ignores_strays() {
        let on = |keyboard, pad| PressedOn {
            keyboard,
            pad,
            ..PressedOn::default()
        };
        assert_eq!(on(0, 0).name(), "");
        assert_eq!(on(1, 300).name(), "pad");
        assert_eq!(on(300, 0).name(), "keyboard");
        assert_eq!(on(150, 150).name(), "mixed");
    }

    #[test]
    fn the_real_input_beats_the_setting() {
        let keys = PressedOn {
            keyboard: 200,
            pad: 2,
            ..PressedOn::default()
        };
        assert!(keys.on_keyboard(false));
        let pad = PressedOn {
            pad: 200,
            ..PressedOn::default()
        };
        assert!(!pad.on_keyboard(true));
        let encoder = PressedOn {
            encoder: 200,
            ..PressedOn::default()
        };
        assert!(encoder.on_keyboard(true) && !encoder.on_keyboard(false));
    }
}
