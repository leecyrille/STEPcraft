//! Which side of a profile is in use, dance pad or keyboard
//! ([`stepcraft_config::sides`]), as the game goes along:
//!
//! - It opens on the side used last.
//! - In the one-player picker and on the song wheel it follows what is pressed
//!   ([`Ctx::follow_presses`]). A dance pad always says so. A keyboard or
//!   controller is also what people choose songs with before they step on
//!   their pad, so it only counts while no dance pad is connected, and only
//!   for a profile that has a keyboard side.
//! - A click on the icon in the picker decides until the next song
//!   ([`Ctx::choose_side`]).
//! - A song's result goes where it was really played
//!   ([`crate::pressed::PressedOn::side`]), and that side stays in use.

use stepcraft_config::bindings::DeviceKey;
use stepcraft_config::{Launcher, PlayStyle};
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

    /// Remembers what each player pressed last.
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

    /// The side player `p` (0-based) plays `l` on, going by what they
    /// pressed.
    pub fn side_for(&self, p: usize, l: &Launcher) -> PlayStyle {
        let chosen = self.chosen_sides.contains(&l.name);
        let side = self.hands.get(p).copied().flatten();
        side.filter(|s| !chosen && l.has_side(*s))
            .unwrap_or(l.play_style)
    }

    /// The song wheel: moves everyone to the side they press on. Returns
    /// whether anybody moved.
    pub fn follow_presses(&mut self) -> bool {
        if self.raw.is_empty() {
            return false;
        }
        let presets = match &self.session {
            Some(s) if !s.traditional => s.presets.clone(),
            _ => return false,
        };
        let mut moved = false;
        for (p, l) in presets.iter().enumerate() {
            let side = self.side_for(p, l);
            if !l.guest() && side != l.play_style {
                self.use_side(p, side);
                moved = true;
            }
        }
        moved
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

    /// Profile `l` as player `p` (0-based) starts with it: on the side of what
    /// they pressed.
    pub fn start_on(&mut self, p: usize, l: &Launcher) -> Launcher {
        let side = self.side_for(p, l);
        let saved = self.store.launchers().get(&l.name);
        if l.guest() || saved.is_none_or(|s| s.play_style == side) {
            return l.on(side);
        }
        match self.store.use_side(&l.name, side) {
            Ok(saved) => crate::skill::effective(self.store.profile(), &saved),
            Err(e) => {
                log::warn!("{}: can't save the {} side: {e}", l.name, side.key());
                l.on(side)
            }
        }
    }

    /// Puts `side` of profile `name` in use by hand: presses in the menus
    /// don't change it back.
    pub fn choose_side(&mut self, name: &str, side: PlayStyle) {
        if self.store.launchers().get(name).is_none_or(Launcher::guest) {
            return;
        }
        if let Err(e) = self.store.use_side(name, side) {
            log::warn!("{name}: can't save the {} side: {e}", side.key());
            return;
        }
        self.chosen_sides.insert(name.to_string());
        self.launchers_changed = true;
    }
}
