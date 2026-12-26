//! Offset tester: a metronome you tap along to. The mean tap error suggests
//! a global offset; Apply stores it in `settings.audio.global_offset_ms`.
//!
//! Taps are measured against the audio clock with the current offset applied,
//! so the suggestion is `current + mean error` and re-testing after Apply
//! should average near zero.

use serde_json::json;
use stepcraft_audio::Metronome;
use stepcraft_config::bindings::Action;
use stepcraft_render::{Align, Frame, Rect};

use super::settings::Tab;
use super::Next;
use crate::app::{Ctx, Input, Request};
use crate::theme::{pal, H, W};
use crate::ui::{self, hit, Dir};

const BPM: f64 = 100.0;
/// Taps further than this from a beat are ignored.
const MAX_ERROR: f64 = 0.25;
/// Taps kept for the average.
const KEEP: usize = 16;
/// Taps needed before a suggestion is shown.
const NEED: usize = 8;
/// Hold Start this long to apply.
const HOLD_APPLY: f64 = 1.0;
/// Lead-in before the first click.
const LEAD_IN: f64 = 0.6;

pub struct OffsetScreen {
    /// Errors in seconds (tap - beat), newest last.
    taps: Vec<f64>,
    /// The last tap: when (app clock), and what was wrong with it if it
    /// doesn't count.
    last: Option<(f64, Option<&'static str>)>,
    current_ms: f64,
    start_down: Option<f64>,
    applied: Option<f64>,
    now: f64,
}

impl OffsetScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        ctx.audio.play(None, 0.0);
        ctx.audio.set_metronome(Some(Metronome {
            bpm: BPM,
            beats_per_bar: 4,
            first_beat: LEAD_IN,
            volume: 0.8,
        }));
        OffsetScreen {
            taps: Vec::new(),
            last: None,
            current_ms: ctx.store.machine().audio.global_offset_ms,
            start_down: None,
            applied: None,
            now: ctx.now,
        }
    }

    pub fn leave(&mut self, ctx: &mut Ctx) {
        ctx.audio.set_metronome(None);
        ctx.audio.stop();
    }

    fn period() -> f64 {
        60.0 / BPM
    }

    /// Error of a tap at song time `t` against the nearest beat, if close enough.
    fn error(t: f64) -> Option<f64> {
        let p = Self::period();
        let k = ((t - LEAD_IN) / p).round();
        if k < 0.0 {
            return None;
        }
        let e = t - (LEAD_IN + k * p);
        (e.abs() <= MAX_ERROR).then_some(e)
    }

    fn tap(&mut self, song_time: f64) {
        let e = Self::error(song_time);
        self.last = Some((self.now, Self::why_not(song_time)));
        if let Some(e) = e {
            self.taps.push(e);
            if self.taps.len() > KEEP {
                self.taps.remove(0);
            }
        }
    }

    /// What to say to a tap that doesn't count.
    fn why_not(t: f64) -> Option<&'static str> {
        if Self::error(t).is_some() {
            None
        } else if t < LEAD_IN {
            Some("NOT COUNTED YET: WAIT FOR THE FIRST CLICK")
        } else {
            Some("NOT COUNTED: TOO FAR FROM A CLICK")
        }
    }

    fn mean_ms(&self) -> Option<f64> {
        (!self.taps.is_empty())
            .then(|| self.taps.iter().sum::<f64>() / self.taps.len() as f64 * 1000.0)
    }

    /// Suggested global offset in ms (rounded), once enough taps are in.
    fn suggestion(&self) -> Option<f64> {
        if self.taps.len() < NEED {
            return None;
        }
        self.mean_ms().map(|m| (self.current_ms + m).round())
    }

    fn apply(&mut self, ctx: &mut Ctx) {
        let Some(s) = self.suggestion() else { return };
        match ctx.store.set("settings.audio.global_offset_ms", json!(s)) {
            Ok(_) => {
                ctx.requests.push(Request::ApplyAudio);
                ctx.audio.set_global_offset(-s / 1000.0);
                self.current_ms = s;
                self.applied = Some(self.now);
                self.taps.clear();
            }
            Err(e) => log::warn!("cannot store offset: {e:#}"),
        }
    }

    fn back_button() -> Rect {
        Rect::new(80.0, 40.0, 150.0, 50.0)
    }

    fn apply_button() -> Rect {
        Rect::new(W * 0.5 - 170.0, 820.0, 340.0, 76.0)
    }

    fn tap_area() -> Rect {
        Rect::new(W * 0.5 - 420.0, 300.0, 840.0, 380.0)
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        self.now = ctx.now;
        let song_now = ctx.audio.song_time();
        for i in inputs {
            match (i.action, i.pressed) {
                (Action::Back, true) => return Next::SettingsTab(Tab::Offset),
                (Action::Start, true) => {
                    self.tap(song_now - i.age);
                    self.start_down = Some(ctx.now);
                }
                (Action::Start, false) => self.start_down = None,
                (Action::Left | Action::Right | Action::Up | Action::Down, true) => {
                    self.tap(song_now - i.age)
                }
                _ => {}
            }
        }
        if let Some(t) = self.start_down {
            if ctx.now - t >= HOLD_APPLY {
                self.start_down = None;
                self.apply(ctx);
            }
        }
        if ctx.pointer.right_click {
            ctx.pointer.right_click = false;
            return Next::SettingsTab(Tab::Offset);
        }
        if let Some(p) = ctx.pointer.click {
            if hit(Some(p), Self::back_button()) {
                ctx.pointer.click = None;
                return Next::SettingsTab(Tab::Offset);
            }
            if hit(Some(p), Self::apply_button()) && self.suggestion().is_some() {
                ctx.pointer.click = None;
                self.apply(ctx);
            } else if hit(Some(p), Self::tap_area()) {
                ctx.pointer.click = None;
                self.tap(song_now);
            }
        }
        Next::Stay
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().menu_background);
        let bb = Self::back_button();
        let hot = hit(ctx.pointer.pos, bb);
        ui::card(
            frame,
            bb,
            12.0,
            if hot {
                pal().card
            } else {
                pal().menu_background
            },
            if hot { pal().text } else { pal().border },
            2.0,
        );
        ui::chevron(
            frame,
            [bb.x + 26.0, bb.y + 25.0],
            16.0,
            Dir::Left,
            pal().text,
            3.0,
        );
        ui::label(
            frame,
            f.bold,
            "Back",
            bb.x + 44.0,
            bb.y + 25.0,
            20.0,
            pal().text,
            Align::Left,
        );
        frame.text(
            f.bold,
            "Offset tester",
            [270.0, 34.0],
            &ui::ts(52.0, pal().text, Align::Left),
        );

        ui::label(
            frame,
            f.body,
            "Tap Start or any arrow on every click. Use the pad you play on.",
            W * 0.5,
            220.0,
            28.0,
            pal().label,
            Align::Center,
        );

        // Beat lamp: four boxes, the current beat lit.
        let song = ctx.audio.song_time() - ctx.audio.global_offset();
        let area = Self::tap_area();
        let hot = hit(ctx.pointer.pos, area);
        ui::card(
            frame,
            area,
            24.0,
            if hot {
                pal().card
            } else {
                pal().card.scale_rgb(0.82)
            },
            pal().border,
            2.0,
        );
        // Every tap is answered; one that doesn't count in grey.
        if let Some((at, why)) = self.last {
            let edge = (1.0 - (ctx.now - at) / 0.25).clamp(0.0, 1.0) as f32;
            let color = if why.is_some() {
                pal().muted
            } else {
                pal().text
            };
            if edge > 0.0 {
                frame.round_border(area, 24.0, 6.0, color.with_alpha(edge));
            }
            let words = (1.0 - (ctx.now - at - 0.8) / 0.4).clamp(0.0, 1.0) as f32;
            if let Some(why) = why.filter(|_| words > 0.0) {
                ui::label(
                    frame,
                    f.bold,
                    why,
                    area.x + area.w * 0.5,
                    area.y + 235.0,
                    22.0,
                    pal().muted.with_alpha(words),
                    Align::Center,
                );
            }
        }
        let beat = ((song - LEAD_IN) / Self::period()).floor();
        let phase = ((song - LEAD_IN) / Self::period()) - beat;
        let lit = if beat >= 0.0 {
            (beat as i64).rem_euclid(4) as usize
        } else {
            usize::MAX
        };
        for k in 0..4 {
            let r = Rect::new(
                area.x + 90.0 + k as f32 * 175.0,
                area.y + 60.0,
                140.0,
                140.0,
            );
            let c = if k == lit {
                pal()
                    .accent
                    .lerp(pal().selection, (phase as f32 * 1.6).min(1.0))
            } else {
                pal().card_selected
            };
            frame.round_rect(r, 18.0, c);
        }

        // Error scale: -100..+100 ms with recent taps.
        let sx = area.x + 90.0;
        let sw = area.w - 180.0;
        let sy = area.y + 290.0;
        frame.rect(Rect::new(sx, sy, sw, 3.0), pal().border);
        frame.rect(
            Rect::new(sx + sw * 0.5 - 1.5, sy - 22.0, 3.0, 47.0),
            pal().muted,
        );
        for (v, t) in [(-100.0, "-100 ms  early"), (100.0, "late  +100 ms")] {
            let x = sx + sw * (0.5 + v as f32 / 200.0);
            let al = if v < 0.0 { Align::Left } else { Align::Right };
            ui::label(frame, f.body, t, x, sy + 46.0, 20.0, pal().faint, al);
        }
        let n = self.taps.len();
        for (i, e) in self.taps.iter().enumerate() {
            let ms = (e * 1000.0).clamp(-100.0, 100.0) as f32;
            let x = sx + sw * (0.5 + ms / 200.0);
            let fade = 0.25 + 0.75 * (i + 1) as f32 / n as f32;
            frame.round_rect(
                Rect::new(x - 5.0, sy - 16.0, 10.0, 35.0),
                4.0,
                pal().text.with_alpha(fade),
            );
        }

        // Numbers.
        let y = 740.0;
        let mean = match self.mean_ms() {
            Some(m) => format!("{m:+.0} ms"),
            None => "--".into(),
        };
        let sugg = match self.suggestion() {
            Some(s) => format!("{s:+.0} ms"),
            None => format!("{}/{NEED} taps", n.min(NEED)),
        };
        for (i, (k, v)) in [
            ("CURRENT", format!("{:+.0} ms", self.current_ms)),
            ("AVERAGE ERROR", mean),
            ("SUGGESTED", sugg),
        ]
        .iter()
        .enumerate()
        {
            let cx = W * 0.5 + (i as f32 - 1.0) * 380.0;
            ui::spaced(
                frame,
                f.bold,
                k,
                cx,
                y - 26.0,
                15.0,
                3.0,
                pal().muted,
                Align::Center,
            );
            ui::label(
                frame,
                f.heavy,
                v,
                cx,
                y + 16.0,
                38.0,
                if i == 2 { pal().accent } else { pal().text },
                Align::Center,
            );
        }

        let ab = Self::apply_button();
        let ready = self.suggestion().is_some();
        if ready {
            ui::text_button(
                frame,
                f,
                ab,
                "Apply",
                28.0,
                true,
                false,
                hit(ctx.pointer.pos, ab),
            );
            if let Some(t) = self.start_down {
                let k = ((ctx.now - t) / HOLD_APPLY).clamp(0.0, 1.0) as f32;
                frame.rect(
                    Rect::new(ab.x, ab.y + ab.h + 10.0, ab.w * k, 5.0),
                    pal().text,
                );
            }
        }
        let foot = if self.applied.is_some_and(|t| ctx.now - t < 4.0) {
            "Saved. Keep tapping to check: the average should sit near 0."
        } else if ready {
            "Hold Start or click Apply to save the suggestion   Back: settings"
        } else {
            "Back: settings"
        };
        frame.rect(Rect::new(0.0, H - 72.0, W, 72.0), pal().background);
        ui::label(
            frame,
            f.body,
            foot,
            W * 0.5,
            H - 36.0,
            24.0,
            pal().muted,
            Align::Center,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_snap_to_the_nearest_beat() {
        let p = OffsetScreen::period();
        let e = OffsetScreen::error(LEAD_IN + 3.0 * p + 0.03).unwrap();
        assert!((e - 0.03).abs() < 1e-9);
        let e = OffsetScreen::error(LEAD_IN + 5.0 * p - 0.02).unwrap();
        assert!((e + 0.02).abs() < 1e-9);
        assert!(OffsetScreen::error(LEAD_IN + 2.5 * p).is_none());
        assert!(OffsetScreen::error(0.0).is_none());
        // Those two say why; a tap that counts has nothing to say.
        assert!(OffsetScreen::why_not(LEAD_IN + 2.5 * p).is_some());
        assert!(OffsetScreen::why_not(0.0).is_some_and(|w| w.contains("YET")));
        assert!(OffsetScreen::why_not(LEAD_IN).is_none());
    }
}
