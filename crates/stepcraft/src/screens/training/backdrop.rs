//! What moves behind a run (docs/SPEC.md "Behind the lessons"): the music
//! visualizer, playing along with the lesson. It is dim while the coach
//! talks and brightens as steps land, every hit gives it a push the way the
//! arrow points, and each new part of a lesson brings another pattern and
//! other colours. Missing never flashes or punishes: the light settles back.
//!
//! Where projectM can't run, the synthwave stage and the line backdrop take
//! turns, lit and coloured by the same rules.

use std::sync::Arc;

use stepcraft_gameplay::training::{PhraseKind, Section};
use stepcraft_gameplay::TapJudgment;
use stepcraft_render::{Frame, LogoTint, Rect, Shades, TextureId, ToneMap, LOGO_SLOTS};

use super::run::{Cue, Run};
use crate::screens::gameplay::gold_glow;
use crate::theme::{self, H, W};
use crate::ui;
use crate::visualizer;
use crate::visualizer::presets::{Energy, Picks};

type Palette = [[f32; 3]; 3];

/// Colours of the parts of a run, one after the other. Neighbours are far
/// apart, so a new part looks new.
const PALETTES: [Palette; 8] = [
    // Pink, violet, cyan.
    [[1.0, 0.18, 0.55], [0.45, 0.16, 0.95], [0.10, 0.85, 1.0]],
    // Teal, blue, lime.
    [[0.08, 0.90, 0.68], [0.08, 0.36, 0.98], [0.72, 1.0, 0.22]],
    // Orange, crimson, gold.
    [[1.0, 0.42, 0.10], [0.86, 0.08, 0.26], [1.0, 0.80, 0.24]],
    // Blue, indigo, ice.
    [[0.14, 0.48, 1.0], [0.34, 0.14, 0.92], [0.55, 0.92, 1.0]],
    // Magenta, purple, amber.
    [[0.96, 0.14, 0.84], [0.48, 0.10, 0.86], [1.0, 0.66, 0.18]],
    // Green, teal, yellow.
    [[0.20, 0.92, 0.36], [0.04, 0.52, 0.62], [0.98, 0.92, 0.26]],
    // Coral, blue, aqua.
    [[1.0, 0.36, 0.34], [0.20, 0.24, 0.94], [0.24, 0.94, 0.90]],
    // Red, plum, orange.
    [[1.0, 0.13, 0.20], [0.55, 0.07, 0.46], [1.0, 0.55, 0.16]],
];

/// How much of the picture's own colour the palette replaces.
const TINT: f32 = 0.85;
/// A pattern stays at least this long (s): blending takes 2.5 of them.
const STAY_MIN: f64 = 8.0;
/// After this long the next phrase brings another one anyway.
const STAY_MAX: f64 = 40.0;
/// Seconds the light takes to follow up and down.
const RISE_S: f32 = 0.9;
const SETTLE_S: f32 = 1.6;
/// Seconds a hit's pulse and its push take to fade.
const PULSE_S: f32 = 0.16;
const PUSH_S: f32 = 0.45;
/// How much brighter a hit makes it. Small: at ten steps a second it has to
/// read as a glow, never as a strobe.
const PULSE_GAIN: f32 = 0.16;
/// How far a hit turns the colours round the screen (radians), and zooms.
const PUSH_TURN: f32 = 0.55;
const PUSH_ZOOM: f32 = 0.022;
/// How far it leans the synthwave stage (radians).
const PUSH_LEAN: f32 = 0.012;
/// Always a little zoomed in, so a push can go both ways.
const ZOOM: f32 = 1.03;
/// How long a streak's or breakthrough's light lasts (s), and its gold.
const BURST_S: f64 = 1.6;
const GOLD: f32 = 0.30;

/// What there is to see behind a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Visualizer(TextureId, [u32; 2]),
    /// The synthwave stage (no projectM).
    Stage,
    /// The line backdrop (no projectM).
    Lines,
}

pub struct Backdrop {
    picks: Arc<Picks>,
    /// The phrase it last looked at: its start and title.
    start: f64,
    title: String,
    energy: Energy,
    /// Counts the parts (colours), and the patterns.
    part: usize,
    pattern: usize,
    /// When the pattern changed (app clock).
    since: f64,
    /// A preset to ask for.
    next: Option<Energy>,
    /// Brightness (1: as in a song) and colour.
    level: f32,
    colour: f32,
    pulse: f32,
    /// Across (right is positive) and in (up is positive).
    push: [f32; 2],
    burst: Option<f64>,
    drift: f32,
}

/// How bright and how colourful it should be, 1 as in a song.
fn aim(kind: &PhraseKind, watching: bool, speaking: bool, form: f32, trouble: f32) -> [f32; 2] {
    let (level, colour) = match kind {
        PhraseKind::Talk => return [0.75, 0.85],
        PhraseKind::Show if watching => (0.85, 0.9),
        PhraseKind::Try(_) => (0.95, 1.0),
        PhraseKind::Show | PhraseKind::Drill => (0.95 + 0.45 * form, 0.95 + 0.2 * form),
        PhraseKind::Boss | PhraseKind::Song { .. } => (1.15 + 0.45 * form, 1.0 + 0.2 * form),
        PhraseKind::End => (1.4, 1.1),
    };
    let hush = if speaking { 0.8 } else { 1.0 };
    [level * hush * (1.0 - 0.25 * trouble), colour]
}

fn energy(kind: &PhraseKind, section: Section) -> Energy {
    match kind {
        PhraseKind::Boss | PhraseKind::Song { .. } => Energy::Big,
        _ if section == Section::Drop => Energy::Big,
        PhraseKind::Talk | PhraseKind::Try(_) => Energy::Calm,
        _ => Energy::Steady,
    }
}

impl Backdrop {
    /// `names` are [`Picks::lessons`]; a first-timer sees them in the order
    /// listed, best first.
    pub fn new(names: Vec<(String, Energy)>, first_time: bool, seed: u64) -> Self {
        Backdrop {
            picks: Arc::new(Picks {
                names,
                shuffle: !first_time,
            }),
            start: f64::NEG_INFINITY,
            title: String::new(),
            energy: Energy::Calm,
            part: if first_time {
                0
            } else {
                (seed % PALETTES.len() as u64) as usize
            },
            pattern: 0,
            since: f64::NEG_INFINITY,
            next: None,
            level: 0.4,
            colour: 0.8,
            pulse: 0.0,
            push: [0.0; 2],
            burst: None,
            drift: 0.0,
        }
    }

    pub fn picks(&self) -> Arc<Picks> {
        self.picks.clone()
    }

    /// The colours of this part, for everything on screen.
    pub fn palette(&self) -> Palette {
        PALETTES[self.part % PALETTES.len()]
    }

    /// The kind of preset to go on to now, if any.
    pub fn take_next(&mut self) -> Option<Energy> {
        self.next.take()
    }

    fn change(&mut self, now: f64) {
        self.pattern += 1;
        self.since = now;
        self.next = Some(self.energy);
    }

    /// Something happened in the run.
    pub fn react(&mut self, cue: &Cue, now: f64) {
        match cue {
            Cue::Row(j, columns) if *j != TapJudgment::Miss => {
                let k = if j.at_least(TapJudgment::Great) {
                    1.0
                } else {
                    0.6
                };
                self.hit(columns, k);
            }
            Cue::Hold(true, c) | Cue::Found(c) => self.hit(&[*c], 1.0),
            Cue::Streak(n) => {
                self.burst = Some(now);
                if *n >= 50 {
                    self.change(now);
                }
            }
            Cue::AllFound => self.burst = Some(now),
            Cue::Through => {
                self.burst = Some(now);
                self.change(now);
            }
            Cue::Shake => {
                self.part += 1;
                self.change(now);
            }
            _ => {}
        }
    }

    fn hit(&mut self, columns: &[u8], k: f32) {
        self.pulse = self.pulse.max(k);
        // The two arrows of a jump to the sides cancel out: only a pulse.
        let mut push = [0.0f32; 2];
        for c in columns {
            match c % 4 {
                0 => push[0] -= k,
                1 => push[1] -= k,
                2 => push[1] += k,
                _ => push[0] += k,
            }
        }
        for (v, p) in self.push.iter_mut().zip(push) {
            *v = (*v + p).clamp(-1.0, 1.0);
        }
    }

    pub fn update(&mut self, run: &Run, watching: bool, speaking: bool, now: f64, dt: f32) {
        let Some(live) = run.at(run.time) else {
            return;
        };
        let p = &live.phrase;
        if live.start != self.start {
            let first = self.start == f64::NEG_INFINITY;
            self.start = live.start;
            let e = energy(&p.kind, p.section);
            let bigger = e == Energy::Big && self.energy != Energy::Big;
            self.energy = e;
            let new_part = p.title != self.title;
            if new_part {
                self.title.clone_from(&p.title);
            }
            if first {
                // What starts showing by itself.
                self.since = now;
            } else {
                self.part += usize::from(new_part);
                let shown = now - self.since;
                if ((new_part || bigger) && shown >= STAY_MIN) || shown >= STAY_MAX {
                    self.change(now);
                }
            }
        }
        let [level, colour] = aim(&p.kind, watching, speaking, run.form, run.trouble);
        let slow = if level > self.level { RISE_S } else { SETTLE_S };
        let ease = |tau: f32| 1.0 - (-dt / tau).exp();
        self.level += (level - self.level) * ease(slow);
        self.colour += (colour - self.colour) * ease(SETTLE_S);
        self.pulse *= (-dt / PULSE_S).exp();
        for v in &mut self.push {
            *v *= (-dt / PUSH_S).exp();
        }
        // A turn of the colours every 100 s, so nothing stands still.
        self.drift = (self.drift + dt * 0.063) % std::f32::consts::TAU;
    }

    /// The light of a streak or a breakthrough, 0-1.
    fn burst(&self, now: f64) -> f32 {
        self.burst.map_or(0.0, |at| {
            let t = now - at;
            if (0.0..BURST_S).contains(&t) {
                // In within 0.12 s, not from one frame to the next.
                ((t / 0.12).min(1.0) * (1.0 - t / BURST_S).powi(2)) as f32
            } else {
                0.0
            }
        })
    }

    pub fn kind(&self, frame: Option<(TextureId, [u32; 2])>) -> Kind {
        match frame {
            Some((t, size)) => Kind::Visualizer(t, size),
            None if self.pattern.is_multiple_of(2) => Kind::Stage,
            None => Kind::Lines,
        }
    }

    /// `brightness` is the profile's for backgrounds, `colors` the stage's
    /// as they are now (they ease from part to part).
    fn tone(&self, kind: Kind, brightness: f32, colors: &Palette, now: f64) -> ToneMap {
        let light = self.light(now);
        let mut tone = match kind {
            Kind::Visualizer(..) => visualizer::projectm_tone(brightness * light),
            Kind::Stage | Kind::Lines => {
                let mut t = visualizer::stand_in_tone(brightness);
                t.exposure *= light;
                t
            }
        };
        tone.saturation *= self.colour;
        tone.logo = tint(colors, self.drift + PUSH_TURN * self.push[0]);
        tone
    }

    fn light(&self, now: f64) -> f32 {
        self.level * (1.0 + PULSE_GAIN * self.pulse) + 0.35 * self.burst(now)
    }

    /// How far a hit leans the synthwave stage (radians): it is drawn in
    /// the part's colours already, so there is nothing to turn.
    pub fn lean(&self) -> f32 {
        PUSH_LEAN * self.push[0]
    }

    /// Draws it over the whole canvas; `stage` draws the synthwave stage in
    /// a rectangle, that opaque.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        frame: &mut Frame<'_>,
        kind: Kind,
        brightness: f32,
        colors: &Palette,
        beat: f64,
        now: f64,
        stage: impl FnOnce(&mut Frame<'_>, Rect, f32),
    ) {
        theme::backdrop(frame);
        let zoom = ZOOM + PUSH_ZOOM * self.push[1] + 0.006 * self.pulse;
        if kind == Kind::Stage {
            // No tone layer: the stage can't be drawn into one.
            let (w, h) = (W * zoom, H * zoom);
            let r = Rect::new((W - w) * 0.5, (H - h) * 0.5, w, h);
            stage(frame, r, (0.35 + 0.65 * self.light(now)).min(1.0));
            gold_glow(frame, GOLD * self.burst(now));
            return;
        }
        frame.begin_tone_layer(self.tone(kind, brightness, colors, now));
        match kind {
            Kind::Visualizer(tex, size) => visualizer::draw_frame(frame, tex, size, 1.0),
            Kind::Stage | Kind::Lines => {
                let drift = (beat * 0.05).sin() as f32 * 40.0;
                ui::visualizer_lines(
                    frame,
                    [960.0 + drift, 560.0],
                    1.46 * (1.0 + 0.04 * self.pulse),
                    [900.0, 210.0],
                );
            }
        }
        frame.end_tone_layer_with(stepcraft_render::Color::WHITE, zoom);
        gold_glow(frame, GOLD * self.burst(now));
    }
}

/// The palette as colours for the picture, each a gradient from deep to
/// bright.
fn tint(colors: &Palette, phase: f32) -> Option<LogoTint> {
    let mut shades = [Shades::new([1.0; 3], [1.0; 3])?; 3];
    for (s, c) in shades.iter_mut().zip(colors) {
        // The palette is display colour; deeper means more of its own hue.
        let light = c.map(stepcraft_render::srgb_to_linear);
        *s = Shades::new(light.map(|v| v * v), light)?;
    }
    Some(LogoTint {
        slots: std::array::from_fn(|i| shades[i * shades.len() / LOGO_SLOTS]),
        strength: TINT,
        phase,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new() -> Backdrop {
        Backdrop::new(Vec::new(), true, 0)
    }

    #[test]
    fn dim_for_words_bright_for_steps() {
        let [talk, _] = aim(&PhraseKind::Talk, false, true, 1.0, 0.0);
        let [watch, _] = aim(&PhraseKind::Show, true, false, 1.0, 0.0);
        let [poor, _] = aim(&PhraseKind::Drill, false, false, 0.0, 1.0);
        let [good, _] = aim(&PhraseKind::Drill, false, false, 1.0, 0.0);
        let [hushed, _] = aim(&PhraseKind::Drill, false, true, 1.0, 0.0);
        let [boss, _] = aim(&PhraseKind::Boss, false, false, 1.0, 0.0);
        assert!(talk < watch && watch < good && good < boss);
        assert!(poor < good && hushed < good);
        assert!(poor >= 0.5, "a rough patch doesn't go dark: {poor}");
    }

    #[test]
    fn a_miss_is_not_answered() {
        let mut b = new();
        b.react(&Cue::Row(TapJudgment::Miss, vec![0]), 1.0);
        b.react(&Cue::Hold(false, 1), 1.0);
        assert_eq!((b.pulse, b.push, b.next), (0.0, [0.0; 2], None));
        assert_eq!(b.burst(1.1), 0.0);
    }

    #[test]
    fn steps_push_the_way_they_point() {
        let mut b = new();
        b.react(&Cue::Row(TapJudgment::Perfect, vec![0]), 1.0);
        assert!(b.push[0] < 0.0 && b.push[1] == 0.0 && b.pulse > 0.0);
        let mut b = new();
        b.react(&Cue::Row(TapJudgment::Perfect, vec![2]), 1.0);
        assert!(b.push[1] > 0.0);
        let mut b = new();
        b.react(&Cue::Row(TapJudgment::Perfect, vec![0, 3]), 1.0);
        assert_eq!(b.push, [0.0; 2]);
        // However many there are, it stays in bounds.
        for _ in 0..50 {
            b.react(&Cue::Row(TapJudgment::Perfect, vec![1]), 1.0);
        }
        assert!(ZOOM + PUSH_ZOOM * b.push[1] >= 1.0, "no edge shows");
    }

    #[test]
    fn big_moments_bring_a_new_picture() {
        let mut b = new();
        b.react(&Cue::Streak(25), 1.0);
        assert!(b.burst(1.2) > 0.5 && b.take_next().is_none());
        b.react(&Cue::Through, 2.0);
        assert_eq!(b.take_next(), Some(Energy::Calm));
        let before = b.palette();
        b.react(&Cue::Shake, 3.0);
        assert!(b.take_next().is_some());
        assert_ne!(b.palette(), before);
        assert_eq!(b.burst(2.0 + BURST_S), 0.0);
    }

    #[test]
    fn without_projectm_two_backdrops_take_turns() {
        let mut b = new();
        assert_eq!(b.kind(None), Kind::Stage);
        b.react(&Cue::Through, 2.0);
        assert_eq!(b.kind(None), Kind::Lines);
    }

    #[test]
    fn every_palette_makes_a_tint() {
        for p in &PALETTES {
            assert!(tint(p, 0.0).is_some());
        }
    }
}
