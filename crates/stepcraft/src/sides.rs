//! Which side of a profile is in use, dance pad or keyboard
//! ([`stepcraft_config::sides`]).
//!
//! The player picks it: a profile with two sides is in the player list twice
//! ([`stepcraft_config::Launcher::entries`]). The game never switches by itself (Lee, Dec 26,
//! 2026, found it "very confusing" when it followed what was pressed). A
//! song's result goes where it was really played
//! ([`crate::pressed::PressedOn::side`]), and Results offers the switch.

use stepcraft_config::bindings::DeviceKey;
use stepcraft_config::PlayStyle;
use stepcraft_input::{DeviceInfo, Role};

use crate::app::{Ctx, RawPress};
use crate::pressed::device_id;

/// How a device counts, for [`device_id`].
pub fn kind_of(key: &DeviceKey, role: Option<Role>) -> &'static str {
    match (key, role) {
        (DeviceKey::Keyboard, _) => "keyboard",
        (_, Some(Role::Pad)) => "pad",
        (_, Some(Role::Encoder)) => "encoder",
        _ => "gamepad",
    }
}

fn id_of(info: &DeviceInfo) -> String {
    format!("{:04X}:{:04X}", info.vid, info.pid)
}

impl Ctx {
    /// The side a press in a menu speaks for, if any.
    fn side_of_press(&self, press: &RawPress) -> Option<PlayStyle> {
        let info = self.devices.iter().find(|d| d.key == press.device);
        let kind = kind_of(&press.device, info.map(|d| d.role));
        if kind == "pad" {
            return Some(PlayStyle::Pad);
        }
        let (id, name) = match info {
            Some(d) if kind != "keyboard" => (id_of(d), d.name.as_str()),
            _ => (String::new(), ""),
        };
        let answers = &self.store.profile().sides;
        let pad_here = self.devices.iter().any(|d| d.role == Role::Pad);
        let doubt = answers.pads.contains_key(&device_id(kind, &id, name));
        (!pad_here && !doubt).then_some(PlayStyle::Keyboard)
    }

    /// Remembers what each player pressed last (for a new profile's side).
    pub fn note_presses(&mut self) {
        for i in 0..self.raw.len() {
            if let Some(side) = self.side_of_press(&self.raw[i]) {
                for p in self.raw[i].players.clone() {
                    if let Some(at) = self.hands.get_mut(usize::from(p).wrapping_sub(1)) {
                        *at = Some(side);
                    }
                }
            }
        }
    }

    /// Puts `side` of player `p`'s (0-based) profile in use, now and from
    /// here on.
    pub fn use_side(&mut self, p: usize, side: PlayStyle) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let Some(l) = s.presets.get_mut(p).filter(|l| l.play_style != side) else {
            return;
        };
        if s.traditional {
            // Nothing to save: made up from this run's options.
            l.play_style = side;
            self.player_options[p.min(3)].side = side;
            return;
        }
        if l.guest() {
            return;
        }
        let name = l.name.clone();
        *l = match self.store.use_side(&name, side) {
            // An adaptive profile's levels follow the skill of that side.
            Ok(saved) => crate::skill::effective(self.store.profile(), &saved),
            Err(e) => {
                log::warn!("{name}: can't save the {} side: {e}", side.key());
                l.on(side)
            }
        };
        log::info!("{name}: {} side", side.key());
        self.wheel_memory.range = None;
        self.launchers_changed = true;
    }

    /// Whether a press speaks for a dance pad: in training, where the words
    /// and the picture follow it.
    pub fn pad_press(&self, press: &RawPress) -> bool {
        let info = self.devices.iter().find(|d| d.key == press.device);
        kind_of(&press.device, info.map(|d| d.role)) == "pad"
    }

    /// Gives player `p`'s (0-based) profile `side`, where a result is saved
    /// to. What they play on doesn't change.
    pub fn add_side(&mut self, p: usize, side: PlayStyle) {
        let Some(s) = self.session.as_mut().filter(|s| !s.traditional) else {
            return;
        };
        let Some(l) = s.presets.get_mut(p).filter(|l| !l.guest()) else {
            return;
        };
        if let Err(e) = self.store.add_side(&l.name, side) {
            log::warn!("{}: can't add the {} side: {e}", l.name, side.key());
        }
        if let Some(saved) = self.store.saved(l) {
            l.other_side = saved.other_side;
        }
    }
}
