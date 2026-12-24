//! Pause / exit / quit rules (the table in docs/SPEC.md "Gameplay"):
//!
//! | Input          | Menus / wheel | During a song | Paused        |
//! |----------------|---------------|---------------|---------------|
//! | Tap Start      | Play song     | Pause         | Unpause       |
//! | Hold Start 3 s | -             | Exit to wheel | Exit to wheel |
//! | Tap Back       | Back          | -             | Exit to wheel |
//! | Hold Back 1 s  | Quit game     | -             | (exited)      |
//! | Hold Back 3 s  | -             | Exit to wheel | (exited)      |
//! | Back + Start   | Quit game     | Quit game     | Quit game     |
//!
//! [`Screen::Idle`] is the pause the game makes by itself when nobody has
//! stepped for a while. The player may be far from the buttons or lean on
//! one, so Back must be held (as in a song) to exit, and Start continues on
//! the press (the caller lets every other button do the same).
//!
//! Start acts on release (so a tap can be told from a hold); Back acts on
//! press. On menus a lone Back is [`FlowCommand::Back`] (the screen decides:
//! back to the launcher, undo a pick, or nothing) and holding it quits, so
//! a tap of Esc never quits by accident. In a song Back must be held (3 s by
//! default) to exit, so a stray press can't end it; paused, a tap exits.
//! Pressing the second button of Back + Start while the first is down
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
    /// Paused because nobody was stepping.
    Idle,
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
    /// A lone Back press on a menu (see the module docs).
    Back,
}

/// Tuning.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlowConfig {
    /// How long Start must be held in a song to exit.
    pub hold_to_exit_seconds: f64,
    /// How long Back must be held on a menu to quit the game.
    pub hold_to_quit_seconds: f64,
    /// How long Back must be held in a playing song to exit it.
    pub hold_back_exit_seconds: f64,
}

impl Default for FlowConfig {
    fn default() -> Self {
        Self {
            hold_to_exit_seconds: 3.0,
            hold_to_quit_seconds: 1.0,
            hold_back_exit_seconds: 3.0,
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
                // Idle, the press itself continues.
                let idle = screen == Screen::Idle;
                b.start = Some(Down {
                    since: time,
                    screen,
                    consumed: idle,
                });
                idle.then_some(FlowCommand::Unpause)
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
                    // On menus a hold quits and in a song a hold exits (see
                    // `update`); paused, the tap itself exits.
                    consumed: screen == Screen::Paused,
                });
                match screen {
                    Screen::Wheel => Some(FlowCommand::Back),
                    Screen::Playing | Screen::Idle => None,
                    Screen::Paused => Some(FlowCommand::ExitToWheel),
                }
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
                    Screen::Paused | Screen::Idle => FlowCommand::Unpause,
                })
            }
            (Action::Back, false) => {
                b.back = None;
                None
            }
            _ => None,
        }
    }

    /// Per-frame tick: fires [`FlowCommand::ExitToWheel`] once Start (or, in
    /// a playing or idle song, Back) has been held long enough in a song, and
    /// [`FlowCommand::QuitGame`] once Back has been held long enough on a
    /// menu.
    pub fn update(&mut self, screen: Screen, time: f64) -> Option<FlowCommand> {
        if screen == Screen::Wheel {
            let hold = self.config.hold_to_quit_seconds;
            for b in &mut self.players {
                if let Some(d) = b.back.as_mut() {
                    if !d.consumed && d.screen == screen && time - d.since >= hold {
                        d.consumed = true;
                        return Some(FlowCommand::QuitGame);
                    }
                }
            }
            return None;
        }
        let hold = self.config.hold_to_exit_seconds;
        let back_hold = self.config.hold_back_exit_seconds;
        for b in &mut self.players {
            if let Some(d) = b.start.as_mut() {
                if !d.consumed && d.screen == screen && time - d.since >= hold {
                    d.consumed = true;
                    return Some(FlowCommand::ExitToWheel);
                }
            }
            if let Some(d) = b.back.as_mut() {
                if !d.consumed
                    && d.screen == screen
                    && matches!(screen, Screen::Playing | Screen::Idle)
                    && time - d.since >= back_hold
                {
                    d.consumed = true;
                    return Some(FlowCommand::ExitToWheel);
                }
            }
        }
        None
    }

    /// Fill of the "Keep holding to exit song" bar while Back is held in a
    /// playing or idle song, `0.0..=1.0`.
    pub fn back_exit_progress(&self, screen: Screen, time: f64) -> f32 {
        if !matches!(screen, Screen::Playing | Screen::Idle) {
            return 0.0;
        }
        let hold = self.config.hold_back_exit_seconds;
        self.players
            .iter()
            .filter_map(|b| b.back)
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

    /// Fill of the "Hold Back to quit" bar on a menu, `0.0..=1.0`.
    pub fn quit_progress(&self, time: f64) -> f32 {
        let hold = self.config.hold_to_quit_seconds;
        self.players
            .iter()
            .filter_map(|b| b.back)
            .filter(|d| !d.consumed && d.screen == Screen::Wheel)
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
    use Action::Start;
    use FlowCommand::*;
    const BACK: Action = Action::Back;
    use Screen::*;

    #[test]
    fn wheel_tap_start_plays_hold_back_quits() {
        let mut f = FlowController::default();
        assert_eq!(f.input(Wheel, 1, Start, true, 0.0), None);
        assert_eq!(f.input(Wheel, 1, Start, false, 0.1), Some(PlaySong));
        // A tap of Back is just Back.
        assert_eq!(f.input(Wheel, 1, BACK, true, 1.0), Some(Back));
        assert_eq!(f.update(Wheel, 1.5), None);
        assert!((f.quit_progress(1.5) - 0.5).abs() < 1e-6);
        assert_eq!(f.input(Wheel, 1, BACK, false, 1.6), None);
        assert_eq!(f.update(Wheel, 3.0), None);
        // Held for a second, it quits (once).
        f.input(Wheel, 2, BACK, true, 4.0);
        assert_eq!(f.update(Wheel, 5.0), Some(QuitGame));
        assert_eq!(f.update(Wheel, 5.5), None);
        assert_eq!(f.quit_progress(5.5), 0.0);
        assert_eq!(f.input(Wheel, 2, BACK, false, 5.6), None);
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
    fn back_held_three_seconds_exits_song() {
        let mut f = FlowController::default();
        // A tap mid-song does nothing.
        assert_eq!(f.input(Playing, 1, BACK, true, 0.0), None);
        assert_eq!(f.update(Playing, 0.1), None);
        f.input(Playing, 1, BACK, false, 0.1);
        assert_eq!(f.update(Playing, 9.0), None);
        // Held: the bar fills, then the song exits once.
        f.input(Playing, 1, BACK, true, 10.0);
        assert!((f.back_exit_progress(Playing, 11.5) - 0.5).abs() < 1e-6);
        assert_eq!(f.update(Playing, 12.9), None);
        assert_eq!(f.update(Playing, 13.0), Some(ExitToWheel));
        assert_eq!(f.update(Playing, 13.1), None);
        assert_eq!(f.back_exit_progress(Playing, 13.1), 0.0);
        // Still held on the wheel: no quit, no Back.
        assert_eq!(f.update(Wheel, 17.0), None);
        // Paused, a tap exits.
        let mut f = FlowController::default();
        assert_eq!(f.input(Paused, 3, BACK, true, 0.0), Some(ExitToWheel));
    }

    #[test]
    fn idle_start_continues_and_back_must_be_held() {
        let mut f = FlowController::default();
        assert_eq!(f.input(Idle, 1, Start, true, 0.0), Some(Unpause));
        // Letting go doesn't pause again.
        assert_eq!(f.input(Playing, 1, Start, false, 0.1), None);
        // A tap of Back does nothing, a hold exits.
        assert_eq!(f.input(Idle, 1, BACK, true, 1.0), None);
        assert_eq!(f.input(Idle, 1, BACK, false, 1.2), None);
        assert_eq!(f.update(Idle, 9.0), None);
        f.input(Idle, 1, BACK, true, 10.0);
        assert!((f.back_exit_progress(Idle, 11.5) - 0.5).abs() < 1e-6);
        assert_eq!(f.update(Idle, 13.0), Some(ExitToWheel));
    }

    #[test]
    fn back_plus_start_quits_everywhere() {
        for screen in [Wheel, Playing, Paused] {
            let mut f = FlowController::default();
            f.input(screen, 1, Start, true, 0.0);
            assert_eq!(f.input(screen, 1, BACK, true, 0.1), Some(QuitGame));
            // Releases after a combo do nothing.
            assert_eq!(f.input(screen, 1, Start, false, 0.2), None);
            assert_eq!(f.input(screen, 1, BACK, false, 0.2), None);
        }
        // Back first: Start (Back still down) quits.
        let mut f = FlowController::default();
        assert_eq!(f.input(Playing, 1, BACK, true, 0.0), None);
        assert_eq!(f.input(Playing, 1, Start, true, 0.1), Some(QuitGame));
        assert_eq!(f.input(Wheel, 1, Start, false, 0.2), None);
        let mut f = FlowController::default();
        assert_eq!(f.input(Paused, 1, BACK, true, 0.0), Some(ExitToWheel));
        assert_eq!(f.input(Wheel, 1, Start, true, 0.1), Some(QuitGame));
        assert_eq!(f.input(Wheel, 1, Start, false, 0.2), None);
    }

    #[test]
    fn combos_are_per_player_and_screen_changes_cancel_taps() {
        let mut f = FlowController::default();
        f.input(Playing, 1, Start, true, 0.0);
        assert_eq!(f.input(Paused, 2, BACK, true, 0.1), Some(ExitToWheel));
        // P1's Start went down during the song; releasing on the wheel does nothing.
        assert_eq!(f.input(Wheel, 1, Start, false, 0.3), None);
        assert_eq!(f.input(Wheel, 9, Start, true, 0.3), None);
        f.input(Playing, 1, Start, true, 1.0);
        f.reset();
        assert_eq!(f.input(Playing, 1, Start, false, 1.1), None);
    }
}
