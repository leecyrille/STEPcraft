//! Screens and the transitions between them.
//!
//! ```text
//! (no --profile) Menu --Start--> Wheel --Start--> Gameplay --end--> Results --Start--> Wheel
//!                 ^                |  ^              |  Back / hold Start 3 s   |
//!                 +------Back------+  +--------------+--------------------------+
//! Unlocked: Menu -> Preset (new / edit) -> Menu; Menu -> Settings <-> Offset tester.
//! Back on the menu (or on the wheel without a menu), or Back + Start anywhere: quit.
//! ```

pub mod gameplay;
pub mod menu;
pub mod offset;
pub mod preset;
pub mod results;
pub mod settings;
pub mod wheel;

use stepcraft_config::bindings::{BindingLayer, PlayMode};
use stepcraft_render::{Frame, Renderer};

use crate::app::{Ctx, Input};

pub use gameplay::{GameplayScreen, PlayRequest};
pub use menu::MenuScreen;
pub use offset::OffsetScreen;
pub use preset::PresetScreen;
pub use results::{ResultsData, ResultsScreen};
pub use settings::{SettingsScreen, Tab};
pub use wheel::WheelScreen;

/// What a screen wants after an update.
#[derive(Debug)]
pub enum Next {
    Stay,
    Menu,
    /// Preset editor: None = new preset, Some(name) = edit.
    EditPreset(Option<String>),
    Settings,
    /// Settings, opened on a tab.
    SettingsTab(Tab),
    Offset,
    Wheel,
    Play(PlayRequest),
    Results(Box<ResultsData>),
    Quit,
}

/// The current screen.
pub enum Screen {
    Menu(Box<MenuScreen>),
    Wheel(Box<WheelScreen>),
    Gameplay(Box<GameplayScreen>),
    Results(Box<ResultsScreen>),
    Preset(Box<PresetScreen>),
    Settings(Box<SettingsScreen>),
    Offset(Box<OffsetScreen>),
}

impl Screen {
    pub fn menu(ctx: &mut Ctx) -> Self {
        Screen::Menu(Box::new(MenuScreen::new(ctx)))
    }

    pub fn wheel(ctx: &mut Ctx) -> Self {
        Screen::Wheel(Box::new(WheelScreen::new(ctx)))
    }

    /// Builds the screen a transition asks for.
    pub fn enter(next: Next, ctx: &mut Ctx, renderer: &mut Renderer) -> Self {
        match next {
            Next::Menu => Self::menu(ctx),
            Next::EditPreset(name) => Screen::Preset(Box::new(PresetScreen::new(ctx, name))),
            Next::Settings => Screen::Settings(Box::new(SettingsScreen::new(ctx, None))),
            Next::SettingsTab(t) => Screen::Settings(Box::new(SettingsScreen::new(ctx, Some(t)))),
            Next::Offset => Screen::Offset(Box::new(OffsetScreen::new(ctx))),
            Next::Wheel | Next::Stay | Next::Quit => Self::wheel(ctx),
            Next::Play(req) => match GameplayScreen::new(ctx, renderer, req) {
                Ok(g) => Screen::Gameplay(Box::new(g)),
                Err(e) => {
                    log::error!("cannot start song: {e:#}");
                    if !ctx.notice.as_ref().is_some_and(|n| n.until > ctx.now) {
                        ctx.notice = Some(crate::app::Notice {
                            title: "Couldn't start this song".into(),
                            detail: format!("{e:#}"),
                            until: ctx.now + crate::app::Notice::SECONDS,
                        });
                    }
                    Self::wheel(ctx)
                }
            },
            Next::Results(data) => {
                Screen::Results(Box::new(ResultsScreen::new(ctx, renderer, *data)))
            }
        }
    }

    /// How inputs are routed to players: the menu decides while players pick
    /// presets; everything else uses the session's mode.
    pub fn input_mode(&self, ctx: &Ctx) -> PlayMode {
        match self {
            Screen::Menu(m) => m.input_mode(),
            _ => ctx.mode(),
        }
    }

    /// Menu click sounds play here: every menu, but never in a song (or its
    /// pause screen) or the offset tester (its metronome must stay clean).
    pub fn menu_sounds(&self) -> bool {
        !matches!(self, Screen::Gameplay(_) | Screen::Offset(_))
    }

    /// Menu bindings on menus, game bindings while playing.
    pub fn layer(&self) -> BindingLayer {
        match self {
            Screen::Gameplay(_) => BindingLayer::Game,
            _ => BindingLayer::Menu,
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], renderer: &mut Renderer) -> Next {
        match self {
            Screen::Menu(s) => s.update(ctx, inputs),
            Screen::Wheel(s) => s.update(ctx, inputs, renderer),
            Screen::Gameplay(s) => s.update(ctx, inputs, renderer),
            Screen::Results(s) => s.update(ctx, inputs),
            Screen::Preset(s) => s.update(ctx, inputs),
            Screen::Settings(s) => s.update(ctx, inputs),
            Screen::Offset(s) => s.update(ctx, inputs),
        }
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        match self {
            Screen::Menu(s) => s.draw(ctx, frame),
            Screen::Wheel(s) => s.draw(ctx, frame),
            Screen::Gameplay(s) => s.draw(ctx, frame),
            Screen::Results(s) => s.draw(ctx, frame),
            Screen::Preset(s) => s.draw(ctx, frame),
            Screen::Settings(s) => s.draw(ctx, frame),
            Screen::Offset(s) => s.draw(ctx, frame),
        }
    }

    /// The lights this screen drives itself (gameplay); `None` = the menu
    /// chase.
    pub fn lights(&self, ctx: &Ctx) -> Option<stepcraft_lights::LightState> {
        match self {
            Screen::Gameplay(s) => Some(s.lights(ctx)),
            _ => None,
        }
    }

    /// Called before switching away: stop sounds, free textures.
    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        match self {
            Screen::Wheel(s) => s.leave(ctx, renderer),
            Screen::Gameplay(s) => s.leave(ctx, renderer),
            Screen::Offset(s) => s.leave(ctx),
            Screen::Results(s) => s.leave(ctx, renderer),
            Screen::Menu(_) | Screen::Preset(_) | Screen::Settings(_) => {}
        }
    }
}
