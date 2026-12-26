//! Kiosk mode (`--kiosk`): a public cabinet where whoever walks up plays as
//! Guest. See docs/SPEC.md "Kiosk".
//!
//! The game opens on "How many players?" and goes from there straight to the
//! song wheel, everyone a fresh Guest. Nothing on a pad or controller closes
//! it: what quits elsewhere starts over here. When nobody touches anything
//! for a while ([`Idle`]) it goes back to the start by itself.

use stepcraft_render::{Align, Color, Frame, Rect};

use crate::app::{Ctx, WheelMemory};
use crate::theme::{pal, Fonts, H, W};
use crate::ui;

/// The countdown shows for this long before starting over, seconds.
const WARNING: f64 = 10.0;
/// Songs pause by themselves when nobody steps, and then the usual time
/// counts. Should one ever not, it still ends after this long without a
/// single press, seconds.
const BUSY_LIMIT: f64 = 300.0;

/// What the idle clock says this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Idle {
    /// Somebody is here.
    Here,
    /// Starting over in this many seconds.
    Warning(f64),
    /// Nobody is: start over.
    Gone,
}

/// Watches for nobody being there.
#[derive(Debug, Clone, Copy)]
pub struct Watch {
    last_press: f64,
    last_active: f64,
}

impl Watch {
    pub fn new(now: f64) -> Self {
        Watch {
            last_press: now,
            last_active: now,
        }
    }

    /// `pressed`: any button, key or the mouse this frame. `busy`: a song is
    /// running. `after`: seconds until it starts over (0: never).
    pub fn update(&mut self, now: f64, pressed: bool, busy: bool, after: f64) -> Idle {
        if pressed {
            self.last_press = now;
        }
        if pressed || busy {
            self.last_active = now;
        }
        if after <= 0.0 {
            return Idle::Here;
        }
        let left = (self.last_active + after).min(self.last_press + after.max(BUSY_LIMIT)) - now;
        if left <= 0.0 {
            Idle::Gone
        } else if left <= WARNING.min(after * 0.5) {
            Idle::Warning(left)
        } else {
            Idle::Here
        }
    }
}

/// Forgets the last players: fresh Guests, normal speed, the wheel from the
/// top.
pub fn start_over(ctx: &mut Ctx) {
    ctx.fresh_guests();
    ctx.session = None;
    ctx.menu_memory = None;
    ctx.wheel_memory = WheelMemory::default();
    ctx.played.clear();
    ctx.nonstop = None;
    ctx.stage = 0;
    ctx.song_speed = crate::speed::NORMAL;
    ctx.practice_clap = false;
    ctx.notice = None;
}

/// The countdown over whatever is on screen.
pub fn draw_warning(frame: &mut Frame<'_>, fonts: &Fonts, left: f64) {
    frame.rect(Rect::new(0.0, 0.0, W, H), Color::BLACK.with_alpha(0.7));
    let r = Rect::new(W * 0.5 - 430.0, H * 0.5 - 170.0, 860.0, 340.0);
    ui::card(frame, r, 20.0, pal().card, pal().accent, 3.0);
    let mut line = |font, text: &str, y: f32, px: f32| {
        ui::label(
            frame,
            font,
            text,
            W * 0.5,
            r.y + y,
            px,
            pal().text,
            Align::Center,
        );
    };
    line(fonts.xbold, "STILL THERE?", 62.0, 48.0);
    line(fonts.heavy, &format!("{:.0}", left.ceil()), 168.0, 120.0);
    line(fonts.semi, "Press any button to keep playing", 282.0, 32.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_over_when_nobody_is_there() {
        let mut w = Watch::new(0.0);
        assert_eq!(w.update(49.0, false, false, 60.0), Idle::Here);
        assert_eq!(w.update(55.0, false, false, 60.0), Idle::Warning(5.0));
        // A press keeps it going.
        assert_eq!(w.update(56.0, true, false, 60.0), Idle::Here);
        assert_eq!(w.update(115.0, false, false, 60.0), Idle::Warning(1.0));
        assert_eq!(w.update(116.0, false, false, 60.0), Idle::Gone);
        // Off.
        assert_eq!(w.update(9000.0, false, false, 0.0), Idle::Here);
    }

    #[test]
    fn a_song_is_not_nobody() {
        let mut w = Watch::new(0.0);
        assert_eq!(w.update(200.0, false, true, 60.0), Idle::Here);
        // The time counts from its end (or pause).
        assert_eq!(w.update(240.0, false, false, 60.0), Idle::Here);
        assert_eq!(w.update(260.0, false, false, 60.0), Idle::Gone);
        // Not one press in five minutes: nobody is playing it.
        let mut w = Watch::new(0.0);
        assert_eq!(w.update(299.0, false, true, 60.0), Idle::Warning(1.0));
        assert_eq!(w.update(300.0, false, true, 60.0), Idle::Gone);
        // A longer time set by the owner counts there too.
        let mut w = Watch::new(0.0);
        assert_eq!(w.update(400.0, false, true, 600.0), Idle::Here);
    }
}
