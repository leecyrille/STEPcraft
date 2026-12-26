//! Live modifier previews: a tiny notefield, drawn by the real renderer with
//! the real note skin and modifier code, playing a short built-in pattern on
//! a loop under autoplay (the Modifiers screen's explainer cards). Muted, no
//! stored video: a preview costs a few dozen sprites a frame.
//!
//! Each [`Pattern`] is built to show off one kind of option: Remove gets a
//! busy chart (16ths, jumps, hands, a quad, holds, a roll, mines), Insert a
//! sparse one, Speed a stream whose tempo doubles and halves again so X, C
//! and M visibly part ways. The busiest part of a real chart loops the same
//! way (see [`crate::busiest`]).

use stepcraft_chart::{BeatValue, Note, NoteKind, TimingData, TimingSegments, ROWS_PER_BEAT};
use stepcraft_gameplay::mods::{self, ArrowEffects, Modifiers};
use stepcraft_gameplay::{Judge, SpeedMod, TimingWindows};
use stepcraft_render::{
    Color, Frame, LaneView, NoteSkin, NoteView, NotefieldView, PathPoint, Rect,
};

use crate::autoplay::{self, AutoPlayer};
use crate::notes::{self, FieldGeom, FieldNote};

/// The built-in loops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    /// An eighth-note stream with a staircase, jumps and a hold (most rows).
    Stream,
    /// Everything Remove can take out.
    Busy,
    /// Quarter notes with room for Insert to add steps.
    Sparse,
    /// Holds in every column (Holds to rolls).
    Holds,
    /// The stream at 150 BPM, then 300, then back (Speed).
    Tempo,
}

/// Times the pattern repeats before the loop restarts.
const REPEATS: i32 = 6;
/// Seconds of approach before the first note and after the last.
const LEAD: f64 = 1.6;
const TAIL: f64 = 0.6;

fn row(beat: f64) -> i32 {
    (beat * f64::from(ROWS_PER_BEAT)).round() as i32
}

fn tap(beat: f64, column: u8) -> Note {
    Note {
        row: row(beat),
        column,
        kind: NoteKind::Tap,
        end_row: None,
    }
}

fn mine(beat: f64, column: u8) -> Note {
    Note {
        row: row(beat),
        column,
        kind: NoteKind::Mine,
        end_row: None,
    }
}

fn long(beat: f64, column: u8, len: f64, kind: NoteKind) -> Note {
    Note {
        row: row(beat),
        column,
        kind,
        end_row: Some(row(beat + len)),
    }
}

impl Pattern {
    /// Beats in one pass.
    fn beats(self) -> f64 {
        match self {
            Pattern::Tempo => 24.0,
            Pattern::Busy => 16.0,
            _ => 8.0,
        }
    }

    /// One pass starting at `b`.
    fn pass(self, b: f64, out: &mut Vec<Note>) {
        match self {
            Pattern::Stream | Pattern::Tempo => {
                let stair = [0u8, 1, 2, 3, 2, 1, 0, 3];
                let n = (self.beats() * 2.0) as usize;
                for i in 0..n {
                    let beat = b + i as f64 * 0.5;
                    let c = stair[i % stair.len()];
                    if i % 8 == 6 {
                        out.push(tap(beat, 0));
                        out.push(tap(beat, 3));
                    } else if i % 16 == 3 {
                        out.push(long(beat, c, 1.0, NoteKind::Hold));
                    } else {
                        out.push(tap(beat, c));
                    }
                }
            }
            Pattern::Busy => {
                // Two beats apart, so each thing stands out at slow speeds.
                // 16th run (Little keeps only the eighths).
                for (i, c) in [0u8, 1, 2, 3, 2, 1, 0, 3].into_iter().enumerate() {
                    out.push(tap(b + i as f64 * 0.25, c));
                }
                out.push(tap(b + 3.0, 0)); // stretch jump L+R
                out.push(tap(b + 3.0, 3));
                out.push(tap(b + 4.0, 1)); // jump D+U
                out.push(tap(b + 4.0, 2));
                for c in [0u8, 1, 3] {
                    out.push(tap(b + 5.0, c)); // hand
                }
                out.push(mine(b + 6.0, 2));
                for c in 0u8..4 {
                    out.push(tap(b + 7.0, c)); // quad
                }
                out.push(long(b + 8.5, 1, 1.5, NoteKind::Hold));
                out.push(tap(b + 9.0, 3));
                out.push(long(b + 10.5, 2, 1.5, NoteKind::Roll));
                out.push(tap(b + 11.0, 0));
                out.push(mine(b + 12.5, 3));
                out.push(mine(b + 13.0, 0));
                out.push(tap(b + 14.0, 1));
            }
            Pattern::Sparse => {
                for (i, c) in [0u8, 3, 1, 2, 3, 0, 2, 1].into_iter().enumerate() {
                    let beat = b + i as f64;
                    if i == 4 {
                        out.push(long(beat, c, 1.0, NoteKind::Hold));
                    } else {
                        out.push(tap(beat, c));
                    }
                }
            }
            Pattern::Holds => {
                for (i, c) in [0u8, 3, 1, 2].into_iter().enumerate() {
                    out.push(long(b + i as f64 * 2.0, c, 1.5, NoteKind::Hold));
                }
            }
        }
    }

    fn notes(self) -> Vec<Note> {
        let mut out = Vec::new();
        for k in 0..REPEATS {
            self.pass(f64::from(k) * self.beats(), &mut out);
        }
        out.sort_by_key(|n| (n.row, n.column));
        out
    }

    fn timing(self) -> TimingData {
        let mut bpms = vec![BeatValue::new(0.0, 150.0)];
        if self == Pattern::Tempo {
            for k in 0..REPEATS {
                let b = f64::from(k) * self.beats();
                bpms.push(BeatValue::new(b + 8.0, 300.0));
                bpms.push(BeatValue::new(b + 16.0, 150.0));
            }
        }
        // Beat 0 lands LEAD seconds in, so notes scroll in from off screen.
        TimingData::new(TimingSegments {
            offset: -LEAD,
            bpms,
            ..Default::default()
        })
    }
}

/// What a preview shows: the pattern, the modifiers, the speed.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewSpec {
    pub pattern: Pattern,
    pub mods: Modifiers,
    pub speed: SpeedMod,
}

/// Steps to loop: a built-in pattern, or part of a real chart.
pub struct LoopSpec {
    /// Any transforms (Turn, Remove, Insert) already applied.
    pub notes: Vec<Note>,
    pub timing: TimingData,
    pub columns: u8,
    /// Arrow effects.
    pub mods: Modifiers,
    /// As [`SpeedMod::for_song_at_rate`] gives it.
    pub speed: SpeedMod,
    /// Song time the loop starts at.
    pub from: f64,
    /// Song seconds in the loop.
    pub length: f64,
    /// Song seconds per real second.
    pub rate: f64,
}

/// One looping preview.
pub struct ModPreview {
    raw: Vec<Note>,
    notes: Vec<FieldNote>,
    timing: TimingData,
    columns: u8,
    fx: ArrowEffects,
    judge: Judge,
    auto: AutoPlayer,
    /// App time the current loop started.
    start: f64,
    from: f64,
    length: f64,
    rate: f64,
    /// Last press per column (song time), for the receptor flash.
    pressed: Vec<f64>,
    speed: SpeedMod,
}

const COLUMNS: u8 = 4;
/// Room beside the lanes and from the top edge to the receptors' centre, in
/// arrow sizes.
pub const SIDE_ROOM: f32 = 0.6;
pub const TOP_ROOM: f32 = 0.8;

impl ModPreview {
    /// A built-in pattern (the explainer cards).
    pub fn new(spec: PreviewSpec, now: f64) -> Self {
        let timing = spec.pattern.timing();
        let mut raw = spec.pattern.notes();
        mods::transform_notes(&mut raw, COLUMNS, &spec.mods, 0x5EED);
        let last = notes::prepare(&raw, &timing, COLUMNS)
            .iter()
            .map(|n| n.end_time)
            .fold(0.0f64, f64::max)
            .max(timing.time_at_beat(spec.pattern.beats() * f64::from(REPEATS)));
        let spec = LoopSpec {
            notes: raw,
            columns: COLUMNS,
            // M turned into its X for this pattern.
            speed: spec.speed.for_song(&timing),
            timing,
            mods: spec.mods,
            from: 0.0,
            length: last + TAIL,
            rate: 1.0,
        };
        ModPreview::looping(spec, now)
    }

    /// Any steps.
    pub fn looping(spec: LoopSpec, now: f64) -> Self {
        let columns = spec.columns;
        let mut p = ModPreview {
            judge: Judge::new(&spec.notes, &spec.timing, columns, TimingWindows::default()),
            auto: AutoPlayer::default(),
            notes: notes::prepare(&spec.notes, &spec.timing, columns),
            raw: spec.notes,
            fx: ArrowEffects::new(&spec.mods, usize::from(columns)),
            start: now,
            from: spec.from,
            length: spec.length,
            rate: spec.rate,
            pressed: Vec::new(),
            speed: spec.speed,
            timing: spec.timing,
            columns,
        };
        p.restart(now);
        p
    }

    fn restart(&mut self, now: f64) {
        self.start = now;
        self.judge = Judge::new(
            &self.raw,
            &self.timing,
            self.columns,
            TimingWindows::default(),
        );
        self.auto = AutoPlayer::new(autoplay::script(&self.raw, &self.timing, self.columns));
        self.pressed = vec![f64::NEG_INFINITY; usize::from(self.columns)];
    }

    /// Plays the autoplay script up to app time `now`.
    pub fn update(&mut self, now: f64) {
        let real = self.length / self.rate;
        if now - self.start > real {
            // In whole passes, so music looping beside it stays with it.
            let passes = ((now - self.start) / real).floor();
            self.restart(self.start + passes * real);
        }
        let t = self.time(now);
        let due: Vec<_> = self.auto.due(t).to_vec();
        for i in due {
            if i.pressed {
                self.judge.press(i.column, i.time);
                if let Some(p) = self.pressed.get_mut(usize::from(i.column)) {
                    *p = i.time;
                }
            } else {
                self.judge.release(i.column, i.time);
            }
        }
        self.judge.update(t);
    }

    /// Song time of the loop at app time `now`.
    fn time(&self, now: f64) -> f64 {
        self.from + ((now - self.start) * self.rate).clamp(0.0, self.length)
    }

    /// Draws the preview into `rect` (clipped to it). `dark` hides the
    /// receptors (the Dark option).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        frame: &mut Frame<'_>,
        rect: Rect,
        now: f64,
        skin: NoteSkin,
        accent: Color,
        dark: bool,
        scratch: &mut Scratch,
    ) {
        let t = self.time(now);
        // The lanes with a little room either side; the field is taller
        // than wide, so the width decides the arrow size.
        let lanes = f32::from(self.columns);
        let note = (rect.w / (lanes + SIDE_ROOM)).min(rect.h / 2.6).max(4.0);
        let geom = FieldGeom {
            center_x: rect.w * 0.5,
            receptor_y: note * TOP_ROOM,
            reverse_y: rect.h - note * TOP_ROOM,
            note_size: note,
            canvas: [rect.w, rect.h],
        };
        let mut fx = self.fx.clone();
        let beat = self.timing.beat_at_time(t);
        fx.set_clock(t as f32, beat as f32);
        let cam = geom.camera(&mut fx);
        let x0 = geom.center_x - note * lanes * 0.5;
        scratch.lanes.clear();
        scratch
            .lanes
            .extend((0..usize::from(self.columns)).map(|i| {
                LaneView::new(
                    x0 + (i as f32 + 0.5) * note,
                    stepcraft_render::dance_rotation(i),
                )
            }));
        notes::place_lanes(&fx, &cam, geom.receptor_y, dark, &mut scratch.lanes);
        notes::visible_notes_fx(
            &self.notes,
            &self.judge,
            &self.timing,
            t,
            self.speed,
            &fx,
            &cam,
            &scratch.lanes,
            None,
            &mut scratch.views,
            &mut scratch.paths,
        );
        // Into canvas space.
        for (c, l) in scratch.lanes.iter_mut().enumerate() {
            l.x += rect.x;
            let since = t - self.pressed[c];
            l.glow = if (0.0..0.15).contains(&since) {
                (1.0 - since / 0.15) as f32
            } else {
                0.0
            };
            l.holding = self.judge.is_held(c as u8);
        }
        for v in scratch.views.iter_mut() {
            v.y += rect.y;
        }
        for p in scratch.paths.iter_mut() {
            p.x += rect.x;
            p.y += rect.y;
        }
        let pulse = if beat >= 0.0 {
            (1.0 - beat.fract() as f32).powi(3)
        } else {
            0.0
        };
        frame.set_clip(Some(rect));
        frame.notefield(&NotefieldView {
            lanes: &scratch.lanes,
            receptor_y: rect.y + geom.receptor_y,
            note_size: note,
            notes: &scratch.views,
            beat_pulse: pulse,
            beat: beat as f32,
            alpha: 1.0,
            skin,
            accent,
            hold_path: &scratch.paths,
        });
        frame.set_clip(None);
    }

    /// The song beat now (for flashes drawn around the preview).
    pub fn beat(&self, now: f64) -> f64 {
        self.timing.beat_at_time(self.time(now))
    }

    /// Seconds since the last press in any column (for a judgment flash).
    pub fn since_press(&self, now: f64) -> f64 {
        let t = self.time(now);
        self.pressed
            .iter()
            .map(|p| t - p)
            .filter(|d| *d >= 0.0)
            .fold(f64::INFINITY, f64::min)
    }
}

/// Buffers reused between previews and frames.
#[derive(Default)]
pub struct Scratch {
    lanes: Vec<LaneView>,
    views: Vec<NoteView>,
    paths: Vec<PathPoint>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_gameplay::mods::Remove;

    #[test]
    fn patterns_have_notes_and_loop() {
        for p in [
            Pattern::Stream,
            Pattern::Busy,
            Pattern::Sparse,
            Pattern::Holds,
            Pattern::Tempo,
        ] {
            let pv = ModPreview::new(
                PreviewSpec {
                    pattern: p,
                    mods: Modifiers::default(),
                    speed: SpeedMod::C(300.0),
                },
                0.0,
            );
            assert!(!pv.notes.is_empty(), "{p:?}");
            assert!(pv.length > LEAD + 2.0, "{p:?}");
        }
    }

    #[test]
    fn removes_show_in_the_busy_pattern() {
        let notes = |m: Modifiers| {
            ModPreview::new(
                PreviewSpec {
                    pattern: Pattern::Busy,
                    mods: m,
                    speed: SpeedMod::C(300.0),
                },
                0.0,
            )
            .raw
        };
        let plain = notes(Modifiers::default());
        // No Stretch only acts on doubles charts (as in StepMania).
        for r in Remove::ALL.iter().filter(|r| **r != Remove::NoStretch) {
            let mut m = Modifiers::default();
            m.remove.insert(*r);
            assert_ne!(notes(m), plain, "{r:?} changed nothing");
        }
    }

    #[test]
    fn tempo_pattern_doubles() {
        let t = Pattern::Tempo.timing();
        let slow = t.time_at_beat(4.0) - t.time_at_beat(3.0);
        let fast = t.time_at_beat(12.0) - t.time_at_beat(11.0);
        assert!((slow - 2.0 * fast).abs() < 1e-6);
    }

    #[test]
    fn autoplay_runs_and_loops() {
        let mut pv = ModPreview::new(
            PreviewSpec {
                pattern: Pattern::Stream,
                mods: Modifiers::default(),
                speed: SpeedMod::C(300.0),
            },
            10.0,
        );
        pv.update(10.0 + LEAD + 1.0);
        assert!(pv.since_press(10.0 + LEAD + 1.0) < 0.5);
        let len = pv.length;
        pv.update(10.0 + len + 0.1);
        assert!(pv.start > 10.0, "restarted");
    }
}
