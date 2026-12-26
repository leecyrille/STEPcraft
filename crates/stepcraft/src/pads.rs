//! How many pads the machine has (`--pads`): which play modes there are to
//! choose from. See docs/SPEC.md "Launchers for one and two pads" and "Kiosk".

use stepcraft_config::bindings::PlayMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum Pads {
    #[value(name = "1")]
    One,
    #[value(name = "2")]
    Two,
    #[default]
    All,
}

impl Pads {
    pub fn modes(self) -> &'static [PlayMode] {
        match self {
            Pads::One => &[PlayMode::Solo],
            Pads::Two => &[PlayMode::Solo, PlayMode::Doubles, PlayMode::TwoPlayer],
            Pads::All => &PlayMode::ALL,
        }
    }

    /// The modes out of `wanted` these pads can play; all of theirs if that
    /// leaves none.
    pub fn of(self, wanted: &[PlayMode]) -> Vec<PlayMode> {
        let some: Vec<PlayMode> = self
            .modes()
            .iter()
            .copied()
            .filter(|m| wanted.contains(m))
            .collect();
        if some.is_empty() {
            self.modes().to_vec()
        } else {
            some
        }
    }

    /// Players 1 to this many have settings; the rest are hidden.
    pub fn players(self) -> u8 {
        match self {
            Pads::One | Pads::Two => 2,
            Pads::All => 4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_decide_the_play_modes() {
        assert_eq!(Pads::One.of(&PlayMode::ALL), [PlayMode::Solo]);
        assert_eq!(
            Pads::Two.of(&PlayMode::ALL),
            [PlayMode::Solo, PlayMode::Doubles, PlayMode::TwoPlayer]
        );
        assert_eq!(Pads::All.of(&PlayMode::ALL), PlayMode::ALL);
        // Modes hidden in Settings stay hidden, unless none would be left.
        assert_eq!(
            Pads::Two.of(&[PlayMode::TwoPlayer, PlayMode::FourPlayer]),
            [PlayMode::TwoPlayer]
        );
        assert_eq!(Pads::One.of(&[PlayMode::FourPlayer]), [PlayMode::Solo]);
    }
}
