//! Pause / exit / quit rules (the table in docs/SPEC.md "Gameplay"):
//!
//! | Input          | Song wheel | During a song | Paused        |
//! |----------------|------------|---------------|---------------|
//! | Tap Start      | Play song  | Pause         | Unpause       |
//! | Hold Start 3 s | -          | Exit to wheel | Exit to wheel |
//! | Back           | Quit game  | Exit to wheel | Exit to wheel |
//! | Back + Start   | Quit game  | Quit game     | Quit game     |
//!
//! Start acts on release (so a tap can be told from a hold); Back acts on
//! press. Pressing the second button of Back + Start while the first is down
//! quits, whichever came first (if Back came first it has already exited to
//! the wheel, and Back + Start on the wheel quits too). Buttons are tracked
//! per player; a combo needs both buttons from the same player.

use serde::{Deserialize, Serialize};
use stepcraft_config::bindings::Action;

/// Where the game is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Screen {
    Wheel,
    Playing,
    Paused,
}

/// What the game should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowCommand {
    PlaySong,
    Pause,
    Unpause,
    ExitToWheel,
    QuitGame,
}

/// Tuning.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlowConfig {
    /// How long Start must be held in a song to exit.
    pub hold_to_exit_seconds: f64,
}

impl Default for FlowConfig {
    fn default() -> Self {
        Self {
            hold_to_exit_seconds: 3.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Down {
    since: f64,
    screen: Screen,
    /// Already used by a combo or a completed hold: release does nothing.
    consumed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Buttons {
    start: Option<Down>,
    back: Option<Down>,
}

/// Number of players tracked (P1-P4).
const PLAYERS: usize = 4;

/// The pause/exit state machine. Feed it every Start/Back press and release
/// plus a per-frame [`FlowController::update`]; act on returned commands.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FlowController {
    config: FlowConfig,
    players: [Buttons; PLAYERS],
}

impl FlowController {
    pub fn new(config: FlowConfig) -> Self {
        Self {
            config,
            players: Default::default(),
        }
    }

    fn slot(&mut self, player: u8) -> Option<&mut Buttons> {
        self.players.get_mut(usize::from(player).checked_sub(1)?)
    }

    /// A button event from `player` (1-4) at `time` seconds on `screen`.
    /// Actions other than Start and Back are ignored.
    pub fn input(
        &mut self,
        screen: Screen,
        player: u8,
        action: Action,
        pressed: bool,
        time: f64,
    ) -> Option<FlowCommand> {
        let hold = self.config.hold_to_exit_seconds;
        let b = self.slot(player)?;
        match (action, pressed) {
            (Action::Start, true) => {
                if let Some(back) = b.back.as_mut() {
                    back.consumed = true;
                    b.start = Some(Down {
                        since: time,
                        screen,
                        consumed: true,
                    });
                    return Some(FlowCommand::QuitGame);
                }
                b.start = Some(Down {
                    since: time,
                    screen,
                    consumed: false,
                });
                None
            }
            (Action::Back, true) => {
                if let Some(start) = b.start.as_mut() {
                    start.consumed = true;
                    b.back = Some(Down {
                        since: time,
                        screen,
                        consumed: true,
                    });
                    return Some(FlowCommand::QuitGame);
                }
                b.back = Some(Down {
                    since: time,
                    screen,
                    consumed: true,
                });
                Some(match screen {
                    Screen::Wheel => FlowCommand::QuitGame,
                    Screen::Playing | Screen::Paused => FlowCommand::ExitToWheel,
                })
            }
            (Action::Start, false) => {
                let down = b.start.take()?;
                if down.consumed || down.screen != screen {
                    return None;
                }
                Some(match screen {
                    Screen::Wheel => FlowCommand::PlaySong,
                    _ if time - down.since >= hold => FlowCommand::ExitToWheel,
                    Screen::Playing => FlowCommand::Pause,
                    Screen::Paused => FlowCommand::Unpause,
                })
            }
            (Action::Back, false) => {
                b.back = None;
                None
            }
            _ => None,
        }
    }

    /// Per-frame tick: fires [`FlowCommand::ExitToWheel`] once Start has been
    /// held long enough in a song.
    pub fn update(&mut self, screen: Screen, time: f64) -> Option<FlowCommand> {
        if screen == Screen::Wheel {
            return None;
        }
        let hold = self.config.hold_to_exit_seconds;
        for b in &mut self.players {
            if let Some(d) = b.start.as_mut() {
                if !d.consumed && d.screen == screen && time - d.since >= hold {
                    d.consumed = true;
                    return Some(FlowCommand::ExitToWheel);
                }
            }
        }
        None
    }

    /// Fill of the "Hold Start to exit song" bar, `0.0..=1.0` (the furthest
    /// along of all players). Always 0 on the wheel.
    pub fn hold_progress(&self, screen: Screen, time: f64) -> f32 {
        if screen == Screen::Wheel {
            return 0.0;
        }
        let hold = self.config.hold_to_exit_seconds;
        self.players
            .iter()
            .filter_map(|b| b.start)
            .filter(|d| !d.consumed && d.screen == screen)
            .map(|d| {
                if hold <= 0.0 {
                    1.0
                } else {
                    ((time - d.since) / hold).clamp(0.0, 1.0) as f32
                }
            })
            .fold(0.0, f32::max)
    }

    /// Forgets all held buttons (e.g. after a screen change the caller made).
    pub fn reset(&mut self) {
        self.players = Default::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::{Back, Start};
    use FlowCommand::*;
    use Screen::*;

    #[test]
    fn wheel_tap_start_plays_back_quits() {
        let mut f = FlowController::default();
        assert_eq!(f.input(Wheel, 1, Start, true, 0.0), None);
        assert_eq!(f.input(Wheel, 1, Start, false, 0.1), Some(PlaySong));
        assert_eq!(f.input(Wheel, 1, Back, true, 1.0), Some(QuitGame));
        assert_eq!(f.input(Wheel, 1, Back, false, 1.1), None);
        // Holding Start on the wheel does nothing special.
        f.input(Wheel, 2, Start, true, 2.0);
        assert_eq!(f.update(Wheel, 6.0), None);
        assert_eq!(f.hold_progress(Wheel, 6.0), 0.0);
        assert_eq!(f.input(Wheel, 2, Start, false, 6.0), Some(PlaySong));
    }

    #[test]
    fn song_tap_start_pauses_and_unpauses() {
        let mut f = FlowController::default();
        f.input(Playing, 1, Start, true, 0.0);
        assert_eq!(f.input(Playing, 1, Start, false, 0.2), Some(Pause));
        f.input(Paused, 1, Start, true, 1.0);
        assert_eq!(f.input(Paused, 1, Start, false, 1.2), Some(Unpause));
    }

    #[test]
    fn hold_start_three_seconds_exits() {
        let mut f = FlowController::default();
        f.input(Paused, 1, Start, true, 10.0);
        assert_eq!(f.update(Paused, 11.5), None);
        assert!((f.hold_progress(Paused, 11.5) - 0.5).abs() < 1e-6);
        assert_eq!(f.update(Paused, 13.0), Some(ExitToWheel));
        assert_eq!(f.update(Paused, 13.1), None);
        assert_eq!(f.hold_progress(Paused, 13.1), 0.0);
        assert_eq!(f.input(Paused, 1, Start, false, 13.5), None);

        // Release after 3 s without an update in between still exits.
        f.input(Playing, 1, Start, true, 20.0);
        assert_eq!(f.input(Playing, 1, Start, false, 23.2), Some(ExitToWheel));
    }

    #[test]
    fn back_exits_song() {
        let mut f = FlowController::default();
        assert_eq!(f.input(Playing, 1, Back, true, 0.0), Some(ExitToWheel));
        f.input(Playing, 1, Back, false, 0.1);
        assert_eq!(f.input(Paused, 3, Back, true, 0.0), Some(ExitToWheel));
    }

    #[test]
    fn back_plus_start_quits_everywhere() {
        for screen in [Wheel, Playing, Paused] {
            let mut f = FlowController::default();
            f.input(screen, 1, Start, true, 0.0);
            assert_eq!(f.input(screen, 1, Back, true, 0.1), Some(QuitGame));
            // Releases after a combo do nothing.
            assert_eq!(f.input(screen, 1, Start, false, 0.2), None);
            assert_eq!(f.input(screen, 1, Back, false, 0.2), None);
        }
        // Back first: exits to the wheel, then Start (Back still down) quits.
        let mut f = FlowController::default();
        assert_eq!(f.input(Playing, 1, Back, true, 0.0), Some(ExitToWheel));
        assert_eq!(f.input(Wheel, 1, Start, true, 0.1), Some(QuitGame));
        assert_eq!(f.input(Wheel, 1, Start, false, 0.2), None);
    }

    #[test]
    fn combos_are_per_player_and_screen_changes_cancel_taps() {
        let mut f = FlowController::default();
        f.input(Playing, 1, Start, true, 0.0);
        assert_eq!(f.input(Playing, 2, Back, true, 0.1), Some(ExitToWheel));
        // P1's Start went down during the song; releasing on the wheel does nothing.
        assert_eq!(f.input(Wheel, 1, Start, false, 0.3), None);
        assert_eq!(f.input(Wheel, 9, Start, true, 0.3), None);
        f.input(Playing, 1, Start, true, 1.0);
        f.reset();
        assert_eq!(f.input(Playing, 1, Start, false, 1.1), None);
    }
}
