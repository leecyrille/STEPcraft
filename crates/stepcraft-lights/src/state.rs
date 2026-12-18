//! The light state: what is lit right now.

use serde::Serialize;
use stepcraft_config::LIGHT_NAMES;

/// Cabinet light indices (StepMania's `CabinetLight` order).
pub mod cabinet {
    pub const MARQUEE_UL: usize = 0;
    pub const MARQUEE_UR: usize = 1;
    pub const MARQUEE_LL: usize = 2;
    pub const MARQUEE_LR: usize = 3;
    pub const BASS_L: usize = 4;
    pub const BASS_R: usize = 5;
}

/// Pad button indices.
pub mod button {
    pub const LEFT: usize = 0;
    pub const DOWN: usize = 1;
    pub const UP: usize = 2;
    pub const RIGHT: usize = 3;
    pub const START: usize = 4;
}

/// Every light on or off: the cabinet's marquee and bass lamps and four
/// pads' arrows and Start. Doubles uses pads 1 and 2.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize)]
pub struct LightState {
    /// [`cabinet`] lamps.
    pub cabinet: [bool; 6],
    /// Pads 1-4, each [`button`] Left, Down, Up, Right, Start.
    pub pads: [[bool; 5]; 4],
}

/// Number of lights, in [`LIGHT_NAMES`] order.
pub const LIGHT_COUNT: usize = 26;

impl LightState {
    /// Everything off.
    pub const OFF: LightState = LightState {
        cabinet: [false; 6],
        pads: [[false; 5]; 4],
    };

    /// Everything on.
    pub const ALL: LightState = LightState {
        cabinet: [true; 6],
        pads: [[true; 5]; 4],
    };

    /// Light `i` in [`LIGHT_NAMES`] order.
    pub fn get(&self, i: usize) -> bool {
        match i {
            0..=5 => self.cabinet[i],
            6..=25 => self.pads[(i - 6) / 5][(i - 6) % 5],
            _ => false,
        }
    }

    /// Set light `i` in [`LIGHT_NAMES`] order.
    pub fn set(&mut self, i: usize, on: bool) {
        match i {
            0..=5 => self.cabinet[i] = on,
            6..=25 => self.pads[(i - 6) / 5][(i - 6) % 5] = on,
            _ => {}
        }
    }

    /// Lights on in either.
    pub fn union(mut self, other: &LightState) -> LightState {
        for i in 0..LIGHT_COUNT {
            if other.get(i) {
                self.set(i, true);
            }
        }
        self
    }

    /// The names of the lights that are on.
    pub fn lit(&self) -> Vec<&'static str> {
        (0..LIGHT_COUNT)
            .filter(|&i| self.get(i))
            .map(|i| LIGHT_NAMES[i])
            .collect()
    }
}

/// Index of a light name (case-insensitive) in [`LIGHT_NAMES`].
pub fn light_index(name: &str) -> Option<usize> {
    LIGHT_NAMES
        .iter()
        .position(|n| n.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_follow_the_names() {
        let mut s = LightState::OFF;
        s.set(light_index("p2_up").unwrap(), true);
        assert!(s.pads[1][button::UP]);
        s.set(light_index("bass_r").unwrap(), true);
        assert!(s.cabinet[cabinet::BASS_R]);
        assert_eq!(s.lit(), vec!["bass_r", "p2_up"]);
        assert_eq!(LightState::ALL.lit().len(), LIGHT_COUNT);
    }
}
