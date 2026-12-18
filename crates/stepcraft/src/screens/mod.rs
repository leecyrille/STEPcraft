//! Screens and the transitions between them.
//!
//! ```text
//! (no --profile) Menu --Start--> Wheel --Start--> Gameplay --end--> Results --Start--> Wheel
//!                                  ^                 |  Back / hold Start 3 s   |
//!                                  +-----------------+--------------------------+
//! Back on the menu or wheel, or Back + Start anywhere: quit.
//! ```

pub mod gameplay;
pub mod menu;
pub mod results;
pub mod wheel;

use stepcraft_config::bindings::{BindingLayer, PlayMode};
use stepcraft_render::{Frame, Renderer};

use crate::app::{Ctx, Input};

pub use gameplay::{GameplayScreen, PlayRequest};
pub use menu::MenuScreen;
pub use results::{ResultsData, ResultsScreen};
pub use wheel::WheelScreen;

/// What a screen wants after an update.
#[derive(Debug)]
pub enum Next {
    Stay,
    Menu,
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
            Next::Wheel | Next::Stay | Next::Quit => Self::wheel(ctx),
            Next::Play(req) => match GameplayScreen::new(ctx, renderer, req) {
                Ok(g) => Screen::Gameplay(Box::new(g)),
                Err(e) => {
                    log::error!("cannot start song: {e:#}");
                    Self::wheel(ctx)
                }
            },
            Next::Results(data) => Screen::Results(Box::new(ResultsScreen::new(ctx, *data))),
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
        }
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        match self {
            Screen::Menu(s) => s.draw(ctx, frame),
            Screen::Wheel(s) => s.draw(ctx, frame),
            Screen::Gameplay(s) => s.draw(ctx, frame),
            Screen::Results(s) => s.draw(ctx, frame),
        }
    }

    /// Called before switching away: stop sounds, free textures.
    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        match self {
            Screen::Wheel(s) => s.leave(ctx, renderer),
            Screen::Gameplay(s) => s.leave(ctx, renderer),
            Screen::Results(_) | Screen::Menu(_) => {}
        }
    }
}
