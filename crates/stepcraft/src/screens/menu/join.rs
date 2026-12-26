//! "Is this the same person?": two profiles that look like one person's, one
//! on a dance pad and one on a keyboard, are offered to become the two sides
//! of a single profile ([`stepcraft_config::sides`]). Asked once per start of
//! the game until there is an answer, and nothing is joined without a yes.

use stepcraft_config::bindings::Action;
use stepcraft_config::sides::Pair;
use stepcraft_config::PlayStyle;
use stepcraft_render::Frame;

use super::MenuScreen;
use crate::app::{Ctx, Input};
use crate::screens::question;
use crate::theme::pal;

const BUTTONS: [&str; 3] = ["Join them", "Not now", "Keep them apart"];

pub struct Offer {
    pair: Pair,
    /// There are results under the new name from before.
    older: bool,
    focus: usize,
}

impl Offer {
    pub fn new(ctx: &mut Ctx) -> Option<Offer> {
        if std::mem::replace(&mut ctx.join_offered, true) {
            return None;
        }
        let pair = ctx.store.likely_pairs().into_iter().next()?;
        let new = pair.name != pair.pad && pair.name != pair.keyboard;
        Some(Offer {
            older: new && ctx.store.profile().knows(&pair.name),
            pair,
            // A Start pressed too early shouldn't join anything.
            focus: 1,
        })
    }

    fn text(&self) -> String {
        let mut text = format!(
            "They can be one profile called {}, with a dance pad side and a keyboard side. \
             Each side keeps its own skill, bests, speed and levels. You pick the side in \
             the player list. Your files are backed up first, and you can split them again.",
            self.pair.name
        );
        if self.older {
            text += &format!(" Older results saved as {} come along.", self.pair.name);
        }
        text
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let Pair { pad, keyboard, .. } = &self.pair;
        let card = question::Card {
            sides: &[PlayStyle::Pad, PlayStyle::Keyboard],
            title: &format!("Are {pad} and {keyboard} the same person?"),
            text: &self.text(),
            buttons: &BUTTONS,
            focus: self.focus,
            color: pal().accent,
        };
        question::draw(ctx, frame, &card);
    }
}

impl MenuScreen {
    pub(super) fn update_join(&mut self, ctx: &mut Ctx, inputs: &[Input]) {
        let Some(offer) = self.join.as_mut() else {
            return;
        };
        let mut answer = question::clicked(ctx, BUTTONS.len());
        if ctx.pointer.take_right_click() {
            answer = Some(1);
        }
        for i in inputs.iter().filter(|i| i.pressed) {
            answer = answer.or(match i.action {
                Action::Back => Some(1),
                a => question::pressed(&mut offer.focus, BUTTONS.len(), a),
            });
        }
        let Some(answer) = answer else { return };
        let Pair {
            pad,
            keyboard,
            name,
        } = offer.pair.clone();
        self.join = None;
        match answer {
            0 => match ctx.store.join_profiles(&pad, &keyboard, &name) {
                Ok(backup) => {
                    log::info!("{pad} + {keyboard} = {name}; backup: {}", backup.display());
                    self.toast(format!("{pad} and {keyboard} are now {name}"));
                    ctx.session = None;
                    self.reload(ctx);
                    if let Some(i) = self.presets.iter().position(|l| l.name == name) {
                        self.pos = i as i32;
                        self.reel = self.pos as f32;
                    }
                }
                Err(e) => self.toast(format!("Couldn\u{2019}t join them: {e}")),
            },
            1 => {}
            _ => {
                let saved = ctx.store.answer_sides(|a| {
                    a.apart.insert((pad, keyboard));
                });
                if let Err(e) = saved {
                    log::warn!("the answer about joining: {e}");
                }
            }
        }
    }
}
