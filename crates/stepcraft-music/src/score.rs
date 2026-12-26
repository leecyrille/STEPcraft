//! From track data to notes: which sound plays what, on which beat. The same
//! notes drive the synths and the step hints, so steps made from the hints
//! always match the music.

use crate::instruments::{BassTone, LeadTone, PadTone};
use crate::tracks::{Part, Track};

/// What a section is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SectionKind {
    /// Sparse opening: pulse, bells, pad.
    Intro,
    /// The groove, with room to think.
    Verse,
    /// Rises to a stop on its last beat. Follow it with a [`Drop`](Self::Drop).
    Build,
    /// Everything, with the main melody.
    Drop,
    /// Half-time and dark, for a breather or an explanation.
    Breakdown,
    /// Winds down; the last bar rings out.
    Outro,
}

impl SectionKind {
    pub const ALL: [Self; 6] = [
        Self::Intro,
        Self::Verse,
        Self::Build,
        Self::Drop,
        Self::Breakdown,
        Self::Outro,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Intro => "intro",
            Self::Verse => "verse",
            Self::Build => "build",
            Self::Drop => "drop",
            Self::Breakdown => "breakdown",
            Self::Outro => "outro",
        }
    }
}

/// One layer of the arrangement, mixed live.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Layer {
    Kick,
    Snare,
    Hats,
    /// Busier drums: rides, toms, extra kicks.
    Perc,
    Bass,
    /// The distorted bass on top.
    Heavy,
    Arp,
    Pad,
    /// Double-tracked power chords.
    Guitar,
    Lead,
    /// Risers, crashes, impacts.
    Fx,
}

/// Number of layers.
pub const LAYERS: usize = 11;

impl Layer {
    /// Every layer, in the order they are rendered: the pulse first.
    pub const ALL: [Self; LAYERS] = [
        Self::Kick,
        Self::Snare,
        Self::Hats,
        Self::Perc,
        Self::Bass,
        Self::Heavy,
        Self::Arp,
        Self::Pad,
        Self::Guitar,
        Self::Lead,
        Self::Fx,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Kick => "kick",
            Self::Snare => "snare",
            Self::Hats => "hats",
            Self::Perc => "perc",
            Self::Bass => "bass",
            Self::Heavy => "heavy bass",
            Self::Arp => "arp",
            Self::Pad => "pad",
            Self::Guitar => "guitar",
            Self::Lead => "lead",
            Self::Fx => "fx",
        }
    }
    /// How much of this layer is heard (0..1) at an intensity (0..1).
    pub fn gain(self, intensity: f32) -> f32 {
        let (from, full, floor) = match self {
            Self::Kick => (0.0, 0.15, 0.75),
            Self::Pad => (0.0, 0.1, 0.8),
            Self::Fx => (0.0, 0.3, 0.45),
            Self::Bass => (0.08, 0.2, 0.0),
            Self::Snare => (0.2, 0.3, 0.0),
            Self::Hats => (0.28, 0.4, 0.0),
            Self::Arp => (0.36, 0.5, 0.0),
            Self::Heavy => (0.5, 0.62, 0.0),
            Self::Lead => (0.6, 0.7, 0.0),
            Self::Perc => (0.7, 0.8, 0.0),
            Self::Guitar => (0.78, 0.9, 0.0),
        };
        let x = ((intensity - from) / (full - from)).clamp(0.0, 1.0);
        floor + (1.0 - floor) * x * x * (3.0 - 2.0 * x)
    }
}

/// A pitched note. Beats count from the section's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub beat: f64,
    pub len: f64,
    /// MIDI note number.
    pub note: u8,
    pub vel: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drum {
    Kick,
    Snare,
    Clap,
    HatClosed,
    HatOpen,
    /// High, middle, low.
    Tom(u8),
    Crash,
    Impact,
    /// Rises for this many beats.
    Riser(u8),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub beat: f64,
    pub drum: Drum,
    pub vel: f32,
}

/// What a step hint comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Kick,
    Snare,
    Bass,
    Lead,
    /// A guitar accent.
    Stab,
    Arp,
}

/// A moment in the music worth stepping on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepHint {
    /// Beats from the section's start.
    pub beat: f64,
    /// 0..1: how strongly the music marks it. Filter by it for density.
    pub strength: f32,
    /// The most prominent sound there.
    pub role: Role,
    /// That sound's MIDI note (0 for drums): its contour can pick directions.
    pub pitch: u8,
    /// How long it rings, in beats: long ones make holds.
    pub length_beats: f64,
}

/// All the notes of a section.
#[derive(Clone, Debug)]
pub struct Score {
    pub kind: SectionKind,
    pub bpm: f64,
    pub bars: u32,
    /// Drum hits of [`Layer::Kick`], [`Layer::Snare`], [`Layer::Hats`],
    /// [`Layer::Perc`] and [`Layer::Fx`].
    pub hits: Vec<(Layer, Hit)>,
    pub notes: Vec<(Layer, Note)>,
    pub(crate) bells: bool,
    pub(crate) pad: PadTone,
    pub(crate) open: f32,
    pub(crate) bass: BassTone,
    pub(crate) heavy: BassTone,
    pub(crate) lead: LeadTone,
    /// Where the riser starts from.
    pub(crate) root: u8,
    /// The track's keynote.
    pub(crate) tonic: u8,
}

struct Chord {
    root: u8,
    tones: Vec<u8>,
}

pub(crate) fn pitch_class(s: &str) -> (u8, &str) {
    let b = s.as_bytes();
    let base = match b[0] {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        c => panic!("bad note letter {}", c as char),
    };
    match b.get(1) {
        Some(b'#') => ((base + 1) % 12, &s[2..]),
        Some(b'b') => ((base + 11) % 12, &s[2..]),
        _ => (base, &s[1..]),
    }
}

fn chord(s: &str) -> Chord {
    let (root, kind) = pitch_class(s);
    let iv: &[u8] = match kind {
        "" => &[0, 4, 7],
        "m" => &[0, 3, 7],
        "7" => &[0, 4, 7, 10],
        "m7" => &[0, 3, 7, 10],
        "dim" => &[0, 3, 6],
        k => panic!("bad chord {k}"),
    };
    Chord {
        root,
        tones: iv.iter().map(|i| (root + i) % 12).collect(),
    }
}

/// Lowest note at or above `floor` with this pitch class.
fn at_least(pc: u8, floor: u8) -> u8 {
    floor + (pc + 12 - floor % 12) % 12
}

/// "E5:1.5 G5:.5 -:1 | ..." to notes per bar (`-` is a rest).
fn melody(s: &str) -> Vec<Vec<(f64, f64, u8)>> {
    s.split('|')
        .map(|bar| {
            let mut at = 0.0;
            let mut out = Vec::new();
            for tok in bar.split_whitespace() {
                let (n, len) = tok.split_once(':').expect("note:length");
                let len: f64 = len.parse().expect("length");
                if n != "-" {
                    let (pc, oct) = pitch_class(n);
                    let oct: u8 = oct.parse().expect("octave");
                    out.push((at, len, 12 * (oct + 1) + pc));
                }
                at += len;
            }
            assert!((at - 4.0).abs() < 1e-9, "bar {bar:?} is {at} beats");
            out
        })
        .collect()
}

/// Length in steps of the event at `i`: itself plus the `-`s after it.
fn held(p: &[u8], i: usize) -> usize {
    1 + p[i + 1..].iter().take_while(|c| **c == b'-').count()
}

fn accent(step: usize) -> f32 {
    match step % 4 {
        0 => 1.0,
        2 => 0.88,
        _ => 0.78,
    }
}

impl Score {
    /// `from_bar` is where in the eight-bar phrase this section starts, and
    /// `variation` picks the melody, fills and patterns.
    pub fn new(
        track: &Track,
        kind: SectionKind,
        bpm: f64,
        bars: u32,
        from_bar: u32,
        variation: u32,
    ) -> Self {
        let p: &Part = track.part(kind);
        let alt = variation % 2 == 1;
        let chords: Vec<Chord> = p.chords[alt as usize]
            .split_whitespace()
            .map(chord)
            .collect();
        assert_eq!(chords.len(), 8);
        let tune = melody(p.lead[alt as usize]);
        let mut s = Self {
            kind,
            bpm,
            bars,
            hits: Vec::new(),
            notes: Vec::new(),
            bells: p.bells,
            pad: p.pad,
            open: p.open,
            bass: track.bass,
            heavy: track.heavy,
            lead: track.lead,
            root: at_least(chords[0].root, 40),
            tonic: at_least(track.tonic(), 57),
        };
        let build = kind == SectionKind::Build;
        for bar in 0..bars {
            let src = ((from_bar + bar) % 8) as usize;
            let ch = &chords[src];
            let next = &chords[(src + 1) % 8];
            let t0 = bar as f64 * 4.0;
            let last = bar + 1 == bars;
            // Halfway fills only make sense in longer sections.
            let fill = match kind {
                SectionKind::Verse | SectionKind::Drop if last && bars >= 2 => 2,
                SectionKind::Verse | SectionKind::Drop if bars >= 8 && bar % 4 == 3 => 1,
                _ => 0,
            };
            s.drums(p, bar, src, t0, fill, variation);
            s.pitched(p, src, t0, ch, next);
            if let Some(b) = tune.get(src) {
                s.melody(b, t0, ch, alt);
            }
            if kind == SectionKind::Outro && last {
                // One last chord, and let it ring.
                s.hits.retain(|(_, h)| h.beat <= t0);
                s.notes.retain(|(l, n)| n.beat <= t0 || *l == Layer::Pad);
                for (_, n) in s.notes.iter_mut().filter(|(_, n)| n.beat == t0) {
                    n.len = 3.5;
                }
            }
        }
        let end = bars as f64 * 4.0;
        if build {
            let len = end.min(16.0) as u8;
            s.fx(end - 1.0 - (len - 1) as f64, Drum::Riser(len - 1), 1.0);
            // Dead stop on the last beat: the drop lands harder.
            s.hits.retain(|(_, h)| h.beat < end - 1.0);
            s.notes.retain_mut(|(_, n)| {
                n.len = n.len.min(end - 1.0 - n.beat);
                n.beat < end - 1.0
            });
        }
        if from_bar.is_multiple_of(8) || kind == SectionKind::Drop {
            match kind {
                SectionKind::Drop => {
                    s.fx(0.0, Drum::Crash, 1.0);
                    s.fx(0.0, Drum::Impact, 1.0);
                }
                SectionKind::Verse | SectionKind::Outro => s.fx(0.0, Drum::Crash, 0.7),
                SectionKind::Breakdown => s.fx(0.0, Drum::Impact, 0.8),
                _ => {}
            }
        }
        if kind == SectionKind::Drop && bars >= 8 {
            s.fx(16.0, Drum::Crash, 0.7);
        }
        s.hits.sort_by(|a, b| a.1.beat.total_cmp(&b.1.beat));
        s.notes.sort_by(|a, b| a.1.beat.total_cmp(&b.1.beat));
        s
    }

    /// Move every note by this many semitones.
    pub(crate) fn transpose(&mut self, semitones: i8) {
        for (_, n) in &mut self.notes {
            n.note = n.note.saturating_add_signed(semitones);
        }
        self.root = self.root.saturating_add_signed(semitones);
        self.tonic = self.tonic.saturating_add_signed(semitones);
    }

    /// Open with an impact, if it doesn't already.
    pub(crate) fn entrance(&mut self) {
        for drum in [Drum::Impact, Drum::Crash] {
            if !self
                .hits
                .iter()
                .any(|(_, h)| h.beat == 0.0 && h.drum == drum)
            {
                self.fx(0.0, drum, 1.0);
            }
        }
        self.hits.sort_by(|a, b| a.1.beat.total_cmp(&b.1.beat));
    }

    /// Beats in the section.
    pub fn beats(&self) -> f64 {
        self.bars as f64 * 4.0
    }

    fn hit(&mut self, layer: Layer, beat: f64, drum: Drum, vel: f32) {
        self.hits.push((layer, Hit { beat, drum, vel }));
    }

    fn fx(&mut self, beat: f64, drum: Drum, vel: f32) {
        self.hit(Layer::Fx, beat, drum, vel);
    }

    fn drums(&mut self, p: &Part, bar: u32, src: usize, t0: f64, fill: u8, variation: u32) {
        let odd = src % 2;
        // Steps from here on belong to the fill.
        let cut = match fill {
            2 => 8,
            1 => 12,
            _ => 16,
        };
        let step = |i: usize| t0 + i as f64 * 0.25;
        for (i, c) in p.kick[odd].bytes().enumerate() {
            let vel = match c {
                b'x' => 1.0,
                b'g' => 0.7,
                b'q' => 0.35,
                _ => continue,
            };
            self.hit(Layer::Kick, step(i), Drum::Kick, vel);
        }
        if self.kind == SectionKind::Build {
            // The roll: quarters, eighths, sixteenths.
            let x = bar as f32 / self.bars as f32;
            let every = match x {
                x if x < 0.5 => 4,
                x if x < 0.75 => 2,
                _ => 1,
            };
            for i in (0..16).step_by(every) {
                let v = 0.4 + 0.5 * (x + i as f32 / 16.0 / self.bars as f32);
                self.hit(Layer::Snare, step(i), Drum::Snare, v);
            }
        } else {
            for (i, c) in p.snare[odd].bytes().enumerate().take(cut) {
                match c {
                    b'x' => {
                        self.hit(Layer::Snare, step(i), Drum::Snare, 1.0);
                        self.hit(Layer::Snare, step(i), Drum::Clap, 0.5);
                    }
                    b'c' => self.hit(Layer::Snare, step(i), Drum::Clap, 0.9),
                    b'g' => self.hit(Layer::Snare, step(i), Drum::Snare, 0.3),
                    _ => {}
                }
            }
        }
        for (layer, pat) in [(Layer::Hats, p.hats[odd]), (Layer::Perc, p.perc[odd])] {
            for (i, c) in pat.bytes().enumerate().take(cut) {
                let a = accent(i);
                match c {
                    b'x' => self.hit(layer, step(i), Drum::HatClosed, 0.8 * a),
                    b'g' => self.hit(layer, step(i), Drum::HatClosed, 0.4),
                    b'o' => self.hit(layer, step(i), Drum::HatOpen, 0.8),
                    b'k' => self.hit(layer, step(i), Drum::Kick, 0.75),
                    b's' => self.hit(layer, step(i), Drum::Snare, 0.35),
                    b'1'..=b'3' => self.hit(layer, step(i), Drum::Tom(c - b'1'), 0.8),
                    _ => {}
                }
            }
        }
        const BIG: [&str; 4] = [
            "s.s.1122", // toms down
            "1.12.233", "ss1ss2s3", "s..s..ss",
        ];
        const SMALL: [&str; 3] = ["s.12", "..ss", "s123"];
        let text = match fill {
            2 => BIG[(variation as usize + src / 4) % BIG.len()],
            1 => SMALL[variation as usize % SMALL.len()],
            _ => "",
        };
        for (k, c) in text.bytes().enumerate() {
            let b = step(cut + k);
            let v = 0.7 + 0.3 * k as f32 / 8.0;
            match c {
                b's' => self.hit(Layer::Snare, b, Drum::Snare, v),
                b'1'..=b'3' => self.hit(Layer::Snare, b, Drum::Tom(c - b'1'), v),
                _ => {}
            }
        }
    }

    fn pitched(&mut self, p: &Part, src: usize, t0: f64, ch: &Chord, next: &Chord) {
        let odd = src % 2;
        let root = at_least(ch.root, 28);
        let up = at_least(next.root, 28);
        for (layer, pat) in [(Layer::Bass, p.bass[odd]), (Layer::Heavy, p.heavy[odd])] {
            let b = pat.as_bytes();
            for i in 0..b.len() {
                let note = match b[i] {
                    b'0' => root,
                    b'8' => root + 12,
                    b'5' => root + 7,
                    b'7' => root + 10,
                    // Third of the chord.
                    b'3' => root + (ch.tones[1] + 12 - ch.root) % 12,
                    // Lead into the next chord from a semitone below.
                    b'<' => up.saturating_sub(1).max(27),
                    _ => continue,
                };
                let len = held(b, i) as f64 * 0.25 * 0.88;
                self.notes.push((
                    layer,
                    Note {
                        beat: t0 + i as f64 * 0.25,
                        len,
                        note,
                        vel: accent(i),
                    },
                ));
            }
        }
        // Arpeggio: digits climb the chord tones from the middle of the keyboard.
        let ladder: Vec<u8> = (57..104).filter(|n| ch.tones.contains(&(n % 12))).collect();
        let b = p.arp[odd].as_bytes();
        for i in 0..b.len() {
            if let Some(d) = (b[i] as char).to_digit(10) {
                self.notes.push((
                    Layer::Arp,
                    Note {
                        beat: t0 + i as f64 * 0.25,
                        len: held(b, i) as f64 * 0.25 * 0.8,
                        note: ladder[d as usize],
                        vel: accent(i),
                    },
                ));
            }
        }
        // Pad: close voicing in one octave, so chords move as little as possible.
        for (k, t) in ch.tones.iter().enumerate() {
            let note = at_least(*t, 57);
            self.notes.push((
                Layer::Pad,
                Note {
                    beat: t0,
                    len: 3.95,
                    note,
                    vel: if k == 0 { 1.0 } else { 0.85 },
                },
            ));
        }
        self.notes.push((
            Layer::Pad,
            Note {
                beat: t0,
                len: 3.95,
                note: at_least(ch.root, 45),
                vel: 0.8,
            },
        ));
        let g = p.guitar[odd].as_bytes();
        for i in 0..g.len() {
            let (vel, note) = match g[i] {
                b'X' => (1.0, at_least(ch.root, 40)),
                b'x' => (0.7, at_least(ch.root, 40)),
                // Push into the next chord early.
                b'N' => (1.0, at_least(next.root, 40)),
                _ => continue,
            };
            self.notes.push((
                Layer::Guitar,
                Note {
                    beat: t0 + i as f64 * 0.25,
                    len: held(g, i) as f64 * 0.25 * if vel < 0.75 { 0.6 } else { 0.95 },
                    note,
                    vel,
                },
            ));
        }
    }

    fn melody(&mut self, bar: &[(f64, f64, u8)], t0: f64, ch: &Chord, harmony: bool) {
        for (at, len, note) in bar {
            let n = Note {
                beat: t0 + at,
                len: len * 0.95,
                note: *note,
                vel: if at.fract() == 0.0 { 1.0 } else { 0.88 },
            };
            self.notes.push((Layer::Lead, n));
            // The second melody gets a harmony: the next chord tone down.
            if harmony {
                let low = (note.saturating_sub(12)..=note.saturating_sub(3))
                    .rev()
                    .find(|n| ch.tones.contains(&(n % 12)));
                if let Some(low) = low {
                    self.notes.push((
                        Layer::Lead,
                        Note {
                            note: low,
                            vel: 0.55,
                            ..n
                        },
                    ));
                }
            }
        }
    }

    /// Moments to step on with every layer playing.
    pub fn hints(&self) -> Vec<StepHint> {
        self.hints_at(1.0)
    }

    /// [`hints`](Self::hints) from only the layers heard at this intensity.
    pub fn hints_at(&self, intensity: f32) -> Vec<StepHint> {
        let mut all: Vec<StepHint> = Vec::new();
        let mut push = |beat: f64, role: Role, base: f32, vel: f32, pitch: u8, len: f64| {
            let q = (beat * 4.0).round() as i64;
            let grid = match q.rem_euclid(16) {
                0 => 1.0,
                8 => 0.92,
                4 | 12 => 0.88,
                n if n % 2 == 0 => 0.6,
                _ => 0.3,
            };
            all.push(StepHint {
                beat,
                strength: (0.5 * base * vel + 0.4 * grid).min(1.0),
                role,
                pitch,
                length_beats: len,
            });
        };
        let heard = |l: Layer| l.gain(intensity) > 0.3;
        for (l, h) in self.hits.iter().filter(|(l, _)| heard(*l)) {
            match h.drum {
                Drum::Kick if *l == Layer::Kick => push(h.beat, Role::Kick, 0.7, h.vel, 0, 0.25),
                Drum::Snare | Drum::Tom(_) if *l == Layer::Snare => {
                    push(h.beat, Role::Snare, 0.8, h.vel, 0, 0.25)
                }
                _ => {}
            }
        }
        for (l, n) in self.notes.iter().filter(|(l, _)| heard(*l)) {
            let (role, base) = match l {
                Layer::Lead if n.vel > 0.6 => (Role::Lead, 1.0),
                Layer::Guitar if n.vel > 0.75 => (Role::Stab, 0.9),
                Layer::Bass => (Role::Bass, 0.4),
                Layer::Arp => (Role::Arp, 0.25),
                _ => continue,
            };
            push(n.beat, role, base, n.vel, n.note, n.len);
        }
        all.sort_by(|a, b| {
            a.beat
                .total_cmp(&b.beat)
                .then(b.strength.total_cmp(&a.strength))
        });
        let mut out: Vec<StepHint> = Vec::new();
        for h in all {
            match out.last_mut() {
                // Sounds landing together add up.
                Some(o) if (o.beat - h.beat).abs() < 0.01 => {
                    o.strength = (o.strength + 0.08).min(1.0)
                }
                _ => out.push(h),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every() -> impl Iterator<Item = Score> {
        Track::all().iter().flat_map(|t| {
            SectionKind::ALL.into_iter().flat_map(move |k| {
                (0..4).flat_map(move |v| {
                    [(2, 0), (4, 0), (4, 4), (8, 0), (16, 0)]
                        .into_iter()
                        .map(move |(bars, from)| Score::new(t, k, 120.0, bars, from, v))
                })
            })
        })
    }

    #[test]
    fn every_section_of_every_track_is_well_formed() {
        for s in every() {
            let end = s.beats();
            for (l, n) in &s.notes {
                assert!(n.beat >= 0.0 && n.beat < end, "{l:?} {n:?}");
                assert!(n.len > 0.0 && n.beat + n.len <= end + 1e-9, "{l:?} {n:?}");
                assert!((27..=108).contains(&n.note), "{l:?} {n:?}");
            }
            for (l, h) in &s.hits {
                assert!(h.beat >= 0.0 && h.beat < end, "{l:?} {h:?}");
            }
        }
    }

    #[test]
    fn the_pulse_is_on_every_beat_even_at_rest() {
        for s in every() {
            let quiet = match s.kind {
                // The stop before the drop, and the last chord ringing out.
                SectionKind::Build => 1,
                SectionKind::Outro => 3,
                _ => 0,
            };
            for b in 0..s.beats() as usize - quiet {
                let on = s
                    .hits
                    .iter()
                    .any(|(l, h)| *l == Layer::Kick && h.beat == b as f64);
                assert!(on, "{:?} beat {b}", s.kind);
            }
        }
        assert!(Layer::Kick.gain(0.0) > 0.5);
    }

    #[test]
    fn hints_are_in_order_and_thin_out_by_strength() {
        for s in every() {
            let h = s.hints();
            assert!(h.windows(2).all(|w| w[0].beat < w[1].beat));
            assert!(h.iter().all(|h| (0.0..=1.0).contains(&h.strength)));
            // The strong ones are on the grid people can feel first.
            let on = |x: f32| h.iter().filter(|h| h.strength >= x).count();
            assert!(on(0.8) <= on(0.5) && on(0.5) <= h.len());
        }
        let drop = Score::new(Track::all()[0], SectionKind::Drop, 120.0, 8, 0, 0);
        let h = drop.hints();
        assert!(h
            .iter()
            .any(|h| h.role == Role::Lead && h.length_beats > 1.0));
        // With only the pulse playing, only the pulse is hinted at.
        assert!(drop.hints_at(0.0).iter().all(|h| h.role == Role::Kick));
    }

    #[test]
    fn a_build_stops_dead_before_the_drop() {
        for t in Track::all() {
            let s = Score::new(t, SectionKind::Build, 120.0, 4, 0, 0);
            assert!(s.hits.iter().all(|(_, h)| h.beat < 15.0));
            assert!(s.notes.iter().all(|(_, n)| n.beat + n.len <= 15.0));
        }
    }

    #[test]
    fn layers_come_in_one_by_one() {
        let heard = |x: f32| Layer::ALL.iter().filter(|l| l.gain(x) > 0.3).count();
        let steps: Vec<usize> = (0..=10).map(|i| heard(i as f32 / 10.0)).collect();
        assert!(steps.windows(2).all(|w| w[0] <= w[1]), "{steps:?}");
        assert!(steps[0] <= 3 && steps[10] == LAYERS, "{steps:?}");
    }
}
