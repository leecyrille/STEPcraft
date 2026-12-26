//! The player's city: one tower per skill, as tall as the song level that
//! skill is good for. It stands on the stage's horizon and grows after a
//! lesson, live. Lights in the windows are steps danced; the beacons on a
//! roof are the medal of its last test.

use stepcraft_config::Trained;
use stepcraft_gameplay::training::{Know, Lesson};
use stepcraft_render::{Align, Blend, Color, Frame, Rect, Shape};

use crate::theme::Fonts;
use crate::ui;

/// Where the stage's horizon is on the canvas.
pub const HORIZON_Y: f32 = 508.0;

/// The towers from left to right: the ones everything else rests on in the
/// middle.
pub const ORDER: [Lesson; 12] = [
    Lesson::Bombs,
    Lesson::Offbeat,
    Lesson::Holds,
    Lesson::Jumps,
    Lesson::Repeats,
    Lesson::Timing,
    Lesson::Streams,
    Lesson::Doubles,
    Lesson::Triples,
    Lesson::Bursts,
    Lesson::Crossovers,
    Lesson::Stamina,
];

/// Pixels per level at full size, and a tower's ground floor.
const FLOOR: f32 = 19.0;
const GROUND: f32 = 26.0;

const GOLD: Color = Color::hex(0xFFD24A);
const NIGHT: Color = Color::hex(0x0A0618);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tower {
    pub lesson: Lesson,
    /// The song level it reaches; `None` is a building site.
    pub level: Option<f64>,
    /// 0-3.
    pub medal: u8,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct City {
    pub towers: Vec<Tower>,
    /// Share of the windows lit, 0-1.
    pub lit: f32,
}

impl City {
    pub fn new(know: &Know, t: Option<&Trained>) -> City {
        let steps = t.map_or(0, |t| t.steps) as f32;
        City {
            towers: ORDER
                .iter()
                .map(|&lesson| Tower {
                    lesson,
                    level: know.reaches(lesson),
                    medal: t
                        .and_then(|t| t.medals.get(lesson.id()))
                        .copied()
                        .unwrap_or(0),
                })
                .collect(),
            // A third after a first evening, all of them after months.
            lit: (0.12 + 0.88 * (1.0 - (-steps / 30_000.0).exp())).min(1.0),
        }
    }

    /// Between two states of the same city: `k` 0 is `self`, 1 is `to`.
    pub fn toward(&self, to: &City, k: f32) -> City {
        let k = k.clamp(0.0, 1.0);
        City {
            towers: self
                .towers
                .iter()
                .zip(&to.towers)
                .map(|(a, b)| Tower {
                    level: match (a.level, b.level) {
                        (Some(a), Some(b)) => Some(a + (b - a) * f64::from(k)),
                        (None, Some(b)) if k > 0.02 => Some(b * f64::from(k)),
                        (l, _) => l,
                    },
                    medal: if k >= 1.0 { b.medal } else { a.medal },
                    ..*b
                })
                .collect(),
            lit: self.lit + (to.lit - self.lit) * k,
        }
    }
}

/// How it is drawn.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// The middle of the city on the canvas; its bottom is on the horizon.
    pub x: f32,
    /// 1: from edge to edge of the hub.
    pub size: f32,
    pub alpha: f32,
    pub beat: f32,
    /// How loud the music is, 0-1.
    pub energy: f32,
    pub time: f32,
    /// Names and levels.
    pub names: bool,
    /// The tower to point out.
    pub focus: Option<Lesson>,
}

fn noise(a: u32, b: u32, c: u32) -> f32 {
    let mut h = a
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(b.wrapping_mul(0x85EB_CA77))
        .wrapping_add(c.wrapping_mul(0xC2B2_AE3D));
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65_535.0
}

impl City {
    /// Middle of a tower and the height of its roof.
    pub fn place(&self, i: usize, l: &Look) -> ([f32; 2], f32) {
        let step = 134.0 * l.size;
        let x = l.x + (i as f32 - (ORDER.len() as f32 - 1.0) * 0.5) * step;
        let h = match self.towers[i].level {
            Some(v) => GROUND + FLOOR * v.max(0.5) as f32,
            None => GROUND,
        };
        ([x, HORIZON_Y - h * l.size], h * l.size)
    }

    pub fn draw(&self, frame: &mut Frame<'_>, f: &Fonts, l: Look) {
        let kick = (1.0 - l.beat.rem_euclid(1.0)).powi(3) * l.energy;
        for (i, t) in self.towers.iter().enumerate() {
            let ([x, roof], h) = self.place(i, &l);
            // No two the same shape.
            let w = (78.0 + 30.0 * noise(i as u32, 7, 1)) * l.size;
            let on = l.focus == Some(t.lesson);
            let quiet = l.focus.is_some() && !on;
            let a = l.alpha * if quiet { 0.55 } else { 1.0 };
            let hue = ui::gradient_at(&ui::ring_hot(), i as f32 / 11.0);
            let edge = if on {
                Color::WHITE.lerp(hue, 0.35)
            } else {
                hue
            };
            if t.level.is_none() {
                site(frame, x, w, l.size, edge.with_alpha(0.75 * a), l.time);
            } else {
                let body = Rect::new(x - w * 0.5, roof, w, h);
                if on {
                    ui::glow(frame, body, 2.0, [0.0, 0.0], 46.0 * l.size, hue, 0.55 * a);
                }
                frame.rect(body, NIGHT.lerp(hue, 0.07).with_alpha(0.94 * l.alpha));
                // A setback near the top of the tall ones.
                let cap = Rect::new(x - w * 0.31, roof - 12.0 * l.size, w * 0.62, 12.0 * l.size);
                frame.rect(cap, NIGHT.lerp(hue, 0.12).with_alpha(0.94 * l.alpha));
                self.windows(frame, i, body, &l, hue, a, kick);
                let line = (2.0 * l.size).max(1.2);
                let e = edge.with_alpha((0.7 + 0.3 * kick) * a);
                for r in [
                    Rect::new(body.x, body.y, line, body.h),
                    Rect::new(body.x + body.w - line, body.y, line, body.h),
                    Rect::new(body.x, body.y, body.w, line),
                    Rect::new(cap.x, cap.y, cap.w, line),
                ] {
                    frame.rect(r, e);
                }
                // Its light on the floor in front.
                for (k, s) in [(0.10, 26.0), (0.05, 62.0)] {
                    frame.rect(
                        Rect::new(body.x, HORIZON_Y, body.w, s * l.size),
                        hue.with_alpha(k * a * (0.7 + kick)),
                    );
                }
                self.beacons(frame, t.medal, [x, cap.y], &l, a);
            }
            if l.names {
                let ink = Color::WHITE.with_alpha(if quiet { 0.5 } else { 0.95 } * l.alpha);
                let level = t.level.map_or(String::new(), |v| format!("{v:.1}"));
                let up = if t.medal > 0 { 50.0 } else { 34.0 } * l.size;
                let px = if on { 34.0 } else { 26.0 };
                ui::Neon::new(px, ink, hue).draw(frame, f.heavy, &level, [x, roof - up]);
                ui::spaced(
                    frame,
                    f.xbold,
                    &t.lesson.name().to_uppercase(),
                    x,
                    HORIZON_Y + 24.0,
                    15.0,
                    1.2,
                    ink,
                    Align::Center,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn windows(
        &self,
        frame: &mut Frame<'_>,
        i: usize,
        body: Rect,
        l: &Look,
        hue: Color,
        a: f32,
        kick: f32,
    ) {
        let cols = 5u32;
        let gap = body.w / (cols as f32 + 0.6);
        let row_h = FLOOR * 0.72 * l.size;
        let rows = ((body.h - 8.0 * l.size) / row_h).floor() as u32;
        let warm = Color::hex(0xFFD9A0);
        for row in 0..rows {
            for col in 0..cols {
                let n = noise(i as u32, row, col);
                // Lit ones stay lit as more come on; a few flicker.
                let on = n < self.lit;
                let slow = noise(i as u32 + 40, row, col);
                let blink = slow > 0.94 && ((l.time * (0.2 + slow)).sin() > 0.6);
                let c = if on && !blink {
                    let c = if slow < 0.3 { hue } else { warm };
                    c.with_alpha((0.5 + 0.35 * slow + 0.35 * kick).min(1.0) * a)
                } else {
                    Color::WHITE.with_alpha(0.045 * a)
                };
                frame.rect(
                    Rect::new(
                        body.x + gap * (col as f32 + 0.5),
                        body.y + body.h - row_h * (row as f32 + 1.0) - 2.0 * l.size,
                        gap * 0.58,
                        row_h * 0.52,
                    ),
                    c,
                );
            }
        }
    }

    /// One to three lights on the roof.
    fn beacons(&self, frame: &mut Frame<'_>, medal: u8, at: [f32; 2], l: &Look, a: f32) {
        for k in 0..medal {
            let x = at[0] + (f32::from(k) - f32::from(medal - 1) * 0.5) * 18.0 * l.size;
            let y = at[1] - 14.0 * l.size;
            frame.rect(
                Rect::new(x - 1.0, y, 2.0, 14.0 * l.size),
                GOLD.with_alpha(0.7 * a),
            );
            let pulse = 0.75 + 0.25 * (l.time * 2.2 + f32::from(k)).sin();
            frame.shape(
                Shape::Flash,
                [x, y],
                [44.0 * l.size * pulse, 44.0 * l.size * pulse],
                0.0,
                GOLD.with_alpha(0.8 * a),
                Blend::Additive,
            );
            let r = 3.4 * l.size;
            frame.round_rect(
                Rect::new(x - r, y - r, 2.0 * r, 2.0 * r),
                r,
                Color::WHITE.with_alpha(a),
            );
        }
    }
}

/// Nothing measured yet: a fence and a crane's outline, waiting.
fn site(frame: &mut Frame<'_>, x: f32, w: f32, size: f32, c: Color, time: f32) {
    let n = 5;
    let h = GROUND * size;
    for i in 0..n {
        let px = x - w * 0.5 + w * i as f32 / (n - 1) as f32;
        frame.rect(Rect::new(px - 1.0, HORIZON_Y - h * 0.6, 2.0, h * 0.6), c);
    }
    frame.rect(Rect::new(x - w * 0.5, HORIZON_Y - h * 0.6, w, 2.0), c);
    let top = HORIZON_Y - 74.0 * size;
    let mast = x - w * 0.18;
    frame.rect(Rect::new(mast, top, 2.0, HORIZON_Y - top), c);
    frame.rect(Rect::new(mast - 14.0 * size, top, w * 0.72, 2.0), c);
    // The hook goes up and down a little.
    let drop = (18.0 + 6.0 * (time * 0.8 + x).sin()) * size;
    frame.rect(Rect::new(mast + w * 0.4, top, 1.5, drop), c);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lesson_has_a_tower_and_grows() {
        for l in Lesson::ALL {
            assert!(ORDER.contains(&l));
        }
        let mut k = Know::default();
        let new = City::new(&k, None);
        assert!(new.towers.iter().all(|t| t.level.is_none()));
        k.limits.insert(Lesson::Jumps, (2.0, 0.1));
        let t = Trained {
            medals: [("jumps".to_string(), 2)].into(),
            steps: 5000,
            ..Trained::default()
        };
        let then = City::new(&k, Some(&t));
        let i = ORDER.iter().position(|l| *l == Lesson::Jumps).unwrap();
        let full = then.towers[i].level.unwrap();
        assert!(full > 3.0);
        let half = new.toward(&then, 0.5);
        assert!((half.towers[i].level.unwrap() - full * 0.5).abs() < 1e-6);
        assert_eq!(half.towers[i].medal, 0);
        assert_eq!(new.toward(&then, 1.0), then);
        assert!(then.lit > new.lit && then.lit < 0.5);
    }
}
