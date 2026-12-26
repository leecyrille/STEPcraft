//! A question on a card over a screen: a few buttons side by side, chosen with
//! Left / Right and Start or with the mouse. What Back means is up to whoever
//! asks.

use stepcraft_config::bindings::Action;
use stepcraft_config::PlayStyle;
use stepcraft_render::{Align, Color, Frame, Rect};

use super::menu::look;
use crate::app::Ctx;
use crate::theme::{pal, H, W};
use crate::ui;

const CARD_W: f32 = 1040.0;
/// Room for the text inside it.
const TEXT_W: f32 = CARD_W - 120.0;
const BUTTON_H: f32 = 76.0;
const BUTTON_GAP: f32 = 22.0;
const LINE_H: f32 = 40.0;

/// What the card says.
pub struct Card<'a> {
    /// Pictured on top: what it is about.
    pub sides: &'a [PlayStyle],
    pub title: &'a str,
    pub text: &'a str,
    /// The first one is painted as the usual answer.
    pub buttons: &'a [&'a str],
    pub focus: usize,
    pub color: Color,
}

/// Where the `n` buttons are.
fn buttons(n: usize) -> impl Iterator<Item = Rect> {
    let w = (TEXT_W + BUTTON_GAP) / n as f32 - BUTTON_GAP;
    (0..n).map(move |k| {
        let x = (W - TEXT_W) * 0.5 + k as f32 * (w + BUTTON_GAP);
        Rect::new(x, H * 0.5 + 142.0, w, BUTTON_H)
    })
}

/// The button of `n` a click landed on. Takes every click: nothing behind the
/// card gets one.
pub fn clicked(ctx: &mut Ctx, n: usize) -> Option<usize> {
    let click = ctx.pointer.take_click();
    buttons(n).position(|b| ui::hit(click, b))
}

/// Moves `focus` along the `n` buttons, and returns it on Start.
pub fn pressed(focus: &mut usize, n: usize, action: Action) -> Option<usize> {
    match action {
        Action::Left | Action::Up => *focus = focus.saturating_sub(1),
        Action::Right | Action::Down => *focus = (*focus + 1).min(n - 1),
        Action::Start => return Some(*focus),
        _ => {}
    }
    None
}

pub fn draw(ctx: &Ctx, frame: &mut Frame<'_>, c: &Card<'_>) {
    let f = &ctx.fonts;
    frame.rect(Rect::new(0.0, 0.0, W, H), pal().background.with_alpha(0.85));
    let card = Rect::new((W - CARD_W) * 0.5, H * 0.5 - 280.0, CARD_W, 550.0);
    ui::card(frame, card, 36.0, pal().card, c.color, 4.0);
    let (icon, y) = (54.0, card.y + 76.0);
    let x = (W - look::play_icons_w(c.sides, icon)) * 0.5;
    look::play_icons(frame, c.sides, x, y, icon, c.color);
    let mut line = |font, text: &str, y: f32, px: f32| {
        let px = px * (TEXT_W / frame.measure_text(font, text, px)[0]).min(1.0);
        ui::label(frame, font, text, W * 0.5, y, px, pal().text, Align::Center);
    };
    line(f.bold, c.title, card.y + 158.0, 44.0);
    let px = 28.0;
    let lines = ui::wrap(frame, f.body, c.text, px, TEXT_W);
    for (k, text) in lines.iter().enumerate() {
        let y = card.y + 222.0 + k as f32 * LINE_H;
        let color = pal().text;
        ui::label(frame, f.body, text, W * 0.5, y, px, color, Align::Center);
    }
    for (k, (b, text)) in buttons(c.buttons.len()).zip(c.buttons).enumerate() {
        let over = ui::hit(ctx.pointer.pos, b);
        ui::text_button(frame, f, b, text, 28.0, k == 0, c.focus == k, over);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_focus_stays_on_the_buttons() {
        let mut at = 0;
        assert_eq!(pressed(&mut at, 3, Action::Left), None);
        assert_eq!(at, 0);
        for _ in 0..5 {
            pressed(&mut at, 3, Action::Right);
        }
        assert_eq!(pressed(&mut at, 3, Action::Start), Some(2));
        let b: Vec<Rect> = buttons(3).collect();
        assert!(b[0].x + b[0].w < b[1].x);
        assert!(b[2].x + b[2].w <= (W + CARD_W) * 0.5);
    }
}
