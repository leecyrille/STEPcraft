//! Lights wiring: which pad a player's presses belong to, held buttons,
//! the menus' attract chase, keeping the lights runtime configured from
//! `settings.lights` and the theme colours, and the Pacto Game Signals
//! (screen, held panels, music levels, menu moves) sent every frame.

use std::path::Path;

use stepcraft_audio::MusicMeter;
use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::{LightsSettings, ThemeSettings};
use stepcraft_lights::pgs::{Event, GameScreen};
use stepcraft_lights::{button, pattern, GameSignals, LightState, Lights, Palette};

use crate::app::{Ctx, Input};
use crate::screens::Screen;

/// The pad (0-3) for a player (1-based) and side in a play mode: SOLO
/// is pad 1, DOUBLES pads 1-2, 2P-4P one pad each, 2P DOUBLE two each.
pub fn pad_of(mode: PlayMode, player: u8, side: u8) -> Option<usize> {
    let p = usize::from(player.max(1) - 1);
    let s = usize::from(side.min(1));
    let pad = match mode {
        PlayMode::Solo => 0,
        PlayMode::Doubles => s,
        PlayMode::TwoPlayer | PlayMode::ThreePlayer | PlayMode::FourPlayer => p,
        PlayMode::TwoPlayerDouble => 2 * p + s,
    };
    (pad < 4).then_some(pad)
}

/// Pads in use in a mode.
pub fn pads_in(mode: PlayMode) -> usize {
    match mode {
        PlayMode::Solo => 1,
        PlayMode::Doubles | PlayMode::TwoPlayer => 2,
        PlayMode::ThreePlayer => 3,
        PlayMode::FourPlayer | PlayMode::TwoPlayerDouble => 4,
    }
}

/// The pad button an action lights.
pub fn button_of(a: Action) -> Option<usize> {
    Some(match a {
        Action::Left => button::LEFT,
        Action::Down => button::DOWN,
        Action::Up => button::UP,
        Action::Right => button::RIGHT,
        Action::Start => button::START,
        _ => return None,
    })
}

/// Buttons held right now (from the routed inputs).
#[derive(Debug, Default)]
pub struct Held {
    pads: [[bool; 5]; 4],
}

impl Held {
    /// Apply this frame's presses and releases.
    pub fn apply(&mut self, mode: PlayMode, inputs: &[Input]) {
        for i in inputs {
            if let (Some(pad), Some(b)) = (pad_of(mode, i.player, i.side), button_of(i.action)) {
                self.pads[pad][b] = i.pressed;
            }
        }
    }

    /// Forget everything (screen changes, text input).
    pub fn clear(&mut self) {
        self.pads = [[false; 5]; 4];
    }

    /// The held buttons as lights.
    pub fn state(&self) -> LightState {
        LightState {
            cabinet: [false; 6],
            pads: self.pads,
        }
    }
}

/// Menus: the marquee chase at 120 BPM with the Start buttons of the
/// mode's pads blinking.
pub fn menu_state(now: f64, mode: PlayMode) -> LightState {
    let n = pads_in(mode);
    pattern::attract(now * 2.0, std::array::from_fn(|p| p < n))
}

/// Keeps the runtime configured: re-sends settings when they change.
#[derive(Default)]
pub struct Configured {
    last: Option<(LightsSettings, Palette)>,
}

impl Configured {
    /// Configure `lights` if the settings or colours changed.
    pub fn sync(
        &mut self,
        lights: &Lights,
        settings: LightsSettings,
        theme: &ThemeSettings,
        base: &Path,
    ) {
        let palette = Palette::from_theme(theme);
        if self
            .last
            .as_ref()
            .is_some_and(|(s, p)| *s == settings && *p == palette)
        {
            return;
        }
        lights.configure(&settings, palette, base);
        self.last = Some((settings, palette));
    }
}

/// Sends the Pacto Game Signals each frame: the screen (with a `screen`
/// event when it changes), held panels, the music analyser's levels,
/// gameplay's own signals, and `menu_move` / `menu_pick` for arrow and
/// Start presses outside gameplay.
#[derive(Default)]
pub struct Signals {
    meter: MusicMeter,
    screen: Option<GameScreen>,
}

impl Signals {
    pub fn update(&mut self, ctx: &mut Ctx, screen: &Screen, held: &Held, inputs: &[Input]) {
        self.meter.update(ctx.dt as f32, &ctx.audio.levels());
        let kind = screen.signal_screen();
        let mut s = GameSignals {
            screen: Some(kind),
            held: held.state().pads,
            ..GameSignals::default()
        };
        if self.meter.live() {
            s.music.bands = Some(self.meter.bands());
            s.music.level = Some(self.meter.level());
        }
        screen.signals(&mut s);
        ctx.lights.signals(s);
        if self.screen != Some(kind) {
            self.screen = Some(kind);
            ctx.lights.event(Event::Screen { screen: kind });
        }
        if kind != GameScreen::Gameplay && !ctx.text_active {
            for e in inputs.iter().filter(|i| i.pressed).filter_map(menu_event) {
                ctx.lights.event(e);
            }
        }
    }
}

/// A menu press as a signal: arrows move, Start picks.
fn menu_event(i: &Input) -> Option<Event> {
    let player = i.player.max(1);
    match i.action {
        Action::Left | Action::Down | Action::Up | Action::Right => {
            Some(Event::MenuMove { player })
        }
        Action::Start => Some(Event::MenuPick { player }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_presses_become_signals() {
        let input = |action| Input {
            player: 2,
            side: 0,
            action,
            pressed: true,
            time: 0.0,
            age: 0.0,
        };
        assert_eq!(
            menu_event(&input(Action::Up)),
            Some(Event::MenuMove { player: 2 })
        );
        assert_eq!(
            menu_event(&input(Action::Start)),
            Some(Event::MenuPick { player: 2 })
        );
        assert_eq!(menu_event(&input(Action::Back)), None);
    }

    #[test]
    fn pads_by_mode() {
        assert_eq!(pad_of(PlayMode::Solo, 1, 0), Some(0));
        assert_eq!(pad_of(PlayMode::Doubles, 1, 1), Some(1));
        assert_eq!(pad_of(PlayMode::ThreePlayer, 3, 0), Some(2));
        assert_eq!(pad_of(PlayMode::TwoPlayerDouble, 2, 1), Some(3));
        assert_eq!(pad_of(PlayMode::FourPlayer, 5, 0), None);
    }

    #[test]
    fn held_buttons() {
        let mut h = Held::default();
        let input = |player, side, action, pressed| Input {
            player,
            side,
            action,
            pressed,
            time: 0.0,
            age: 0.0,
        };
        h.apply(
            PlayMode::TwoPlayer,
            &[
                input(2, 0, Action::Up, true),
                input(1, 0, Action::Start, true),
            ],
        );
        assert_eq!(h.state().lit(), vec!["p1_start", "p2_up"]);
        h.apply(PlayMode::TwoPlayer, &[input(2, 0, Action::Up, false)]);
        assert_eq!(h.state().lit(), vec!["p1_start"]);
    }
}
