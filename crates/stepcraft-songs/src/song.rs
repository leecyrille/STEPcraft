//! Songs as note data: tracks, patterns and automation, and the mixer that
//! turns them into audio.
//!
//! A pattern is sixteen steps a bar and may be any number of bars long; a list
//! of patterns is played in turn. Bars count from 0.
//!
//! * drums: `x` hit, `o` softer, `g` ghost
//! * bass: `0` root, `8` octave, `5` fifth, `7` minor seventh, `3` minor third, `4`
//!   fourth, `2` second, `l` the octave below, `<` a semitone under the next chord's
//!   root, `-` hold
//! * arp: digits climb the chord's tones from the track's centre, `-` hold
//! * chords: `x` strike, `o` softer, `-` hold
//! * melodies: `note:beats`; `note` is a name such as `F#4`, `-` is a rest, a leading `~`
//!   slides from the note before, a trailing `'` is softer. Bars are split by `|`.

use crate::dsp::*;
use crate::instruments::{self as ins, BassTone, LeadTone, PadTone, Voice};
use crate::synth::{self as syn, Kick, Pick, Saws};
use std::collections::BTreeMap;
use std::sync::Mutex;

pub const SR: f32 = 48_000.0;
/// Silence before beat 0, seconds.
pub const LEAD_IN: f64 = 0.1;

#[derive(Clone, Copy)]
pub enum Inst {
    /// From the training music.
    Bass(BassTone, f32),
    Guitar,
    Lead(LeadTone),
    Arp(f32),
    Bells,
    Pad(PadTone, f32),
    /// Written for the pack.
    Reese {
        wob: f32,
        drive: f32,
    },
    Growl(f32),
    Roll(f32),
    Organ(f32),
    Donk,
    Saw(Saws),
    Acid(f32),
    Piano,
    Pluck,
    Steel(Pick, u32),
    WoodBass,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Drum {
    Kick,
    Snare,
    Clap,
    Hat,
    Open,
    Shaker,
    Ride,
    Rim,
    Conga,
    CongaLow,
    Cowbell,
    Tom1,
    Tom2,
    Tom3,
    Thump,
    Slap,
    Crash,
    Impact,
    Swell,
}

/// Which kick and snare a song uses.
#[derive(Clone, Copy)]
pub enum SnareSound {
    Gated,
    Tight(f32, f32),
}

pub struct Kit {
    pub kick: Kick,
    pub snare: SnareSound,
}

#[derive(Clone, Copy)]
pub struct Note {
    pub beat: f64,
    pub len: f64,
    pub note: f32,
    pub vel: f32,
    pub from: Option<f32>,
}

/// Mix settings of a track.
#[derive(Clone, Copy)]
pub struct Mix {
    /// Loudness while it plays, dB (roughly K-weighted).
    pub db: f32,
    /// How far it makes way for the kick, 0..1.
    pub duck: f32,
    pub room: f32,
    pub hall: f32,
    pub echo: f32,
    /// -1 left .. 1 right.
    pub pan: f32,
    pub width: f32,
    /// Everything below this is cut, Hz.
    pub cut: f32,
}

pub const MIX: Mix = Mix {
    db: -20.0,
    duck: 0.4,
    room: 0.0,
    hall: 0.0,
    echo: 0.0,
    pan: 0.0,
    width: 1.0,
    cut: 0.0,
};

pub struct Track {
    pub name: &'static str,
    pub inst: Inst,
    pub mix: Mix,
    pub notes: Vec<Note>,
    /// (beat, Hz): a low-pass that moves between points.
    lpf: Vec<(f64, f32)>,
}

/// A song under construction. Track handles are indexes.
pub struct Song {
    pub id: &'static str,
    pub title: &'static str,
    pub genre: &'static str,
    pub bpm: f64,
    pub kit: Kit,
    pub tracks: Vec<Track>,
    pub hits: Vec<(Drum, f64, f32)>,
    /// Loudness of each drum against the default.
    pub drum_db: BTreeMap<Drum, f32>,
    pub risers: Vec<(f64, f64, f32)>,
    /// (bar, name, energy 1 to 10): the shape of the song, for steps to follow.
    pub sections: Vec<(usize, &'static str, u8)>,
    /// Bars that loop cleanly, for menus: first, and one past the last.
    pub menu_loop: Option<(usize, usize)>,
    pub bars: usize,
    /// Where the wheel's preview starts, bars.
    pub sample: usize,
    /// How late every second sixteenth of the cymbals is, as a share of a sixteenth.
    pub swing: f64,
    /// (beat, Hz): a high-pass over the drums, for breaks and builds.
    drum_hpf: Vec<(f64, f32)>,
}

fn name_to_midi(s: &str) -> f32 {
    let b = s.as_bytes();
    let mut n = match b[0] {
        b'C' => 0,
        b'D' => 2,
        b'E' => 4,
        b'F' => 5,
        b'G' => 7,
        b'A' => 9,
        b'B' => 11,
        _ => panic!("bad note {s}"),
    };
    let mut rest = &s[1..];
    if let Some(r) = rest.strip_prefix('#') {
        n += 1;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('b') {
        n -= 1;
        rest = r;
    }
    let oct: i32 = rest.parse().unwrap_or_else(|_| panic!("bad note {s}"));
    (n + 12 * (oct + 1)) as f32
}

/// Root and bass pitch classes, and the intervals over the root.
fn chord(s: &str) -> (i32, i32, Vec<i32>) {
    let (c, bass) = s.split_once('/').unwrap_or((s, ""));
    let k = if c[1..].starts_with(['#', 'b']) { 2 } else { 1 };
    let pc = |n: &str| name_to_midi(&format!("{n}4")) as i32 % 12;
    let root = pc(&c[..k]);
    let iv: &[i32] = match &c[k..] {
        "" => &[0, 4, 7],
        "m" => &[0, 3, 7],
        "5" => &[0, 7],
        "7" => &[0, 4, 7, 10],
        "m7" => &[0, 3, 7, 10],
        "maj7" => &[0, 4, 7, 11],
        "m9" => &[0, 3, 7, 10, 14],
        "maj9" => &[0, 4, 7, 11, 14],
        "add9" => &[0, 4, 7, 14],
        "madd9" => &[0, 3, 7, 14],
        "sus2" => &[0, 2, 7],
        "sus4" => &[0, 5, 7],
        "6" => &[0, 4, 7, 9],
        "m6" => &[0, 3, 7, 9],
        "dim" => &[0, 3, 6],
        q => panic!("unknown chord {q}"),
    };
    (
        root,
        if bass.is_empty() { root } else { pc(bass) },
        iv.to_vec(),
    )
}

/// The chord for each bar, repeating.
fn at_bar(chords: &str, bar: usize) -> &str {
    let v: Vec<&str> = chords.split_whitespace().collect();
    v[bar % v.len()]
}

/// The chord's tones from `centre` down a sixth or up: the lowest inversion near it.
fn ladder(ch: &str, from: f32) -> Vec<f32> {
    let (root, _, iv) = chord(ch);
    let set: Vec<i32> = iv.iter().map(|i| (root + i) % 12).collect();
    (from as i32 - 5..from as i32 + 40)
        .filter(|n| set.contains(&(n % 12)))
        .map(|n| n as f32)
        .collect()
}

fn low_note(pc: i32, floor: i32) -> f32 {
    (floor + (pc - floor).rem_euclid(12)) as f32
}

impl Song {
    pub fn new(
        id: &'static str,
        title: &'static str,
        genre: &'static str,
        bpm: f64,
        kit: Kit,
    ) -> Self {
        Self {
            id,
            title,
            genre,
            bpm,
            kit,
            tracks: Vec::new(),
            hits: Vec::new(),
            drum_db: BTreeMap::new(),
            risers: Vec::new(),
            sections: Vec::new(),
            menu_loop: None,
            bars: 0,
            sample: 0,
            swing: 0.0,
            drum_hpf: Vec::new(),
        }
    }

    pub fn track(&mut self, name: &'static str, inst: Inst, mix: Mix) -> usize {
        self.tracks.push(Track {
            name,
            inst,
            mix,
            notes: Vec::new(),
            lpf: Vec::new(),
        });
        self.tracks.len() - 1
    }

    /// Start a section of `bars` bars and return its first bar.
    pub fn section(&mut self, name: &'static str, bars: usize, energy: u8) -> usize {
        self.sections.push((self.bars, name, energy));
        self.bars += bars;
        self.bars - bars
    }

    /// Low-pass a track: (bar, Hz) points.
    pub fn filter(&mut self, tr: usize, points: &[(f64, f32)]) {
        self.tracks[tr]
            .lpf
            .extend(points.iter().map(|p| (p.0 * 4.0, p.1)));
    }
    pub fn thin_drums(&mut self, points: &[(f64, f32)]) {
        self.drum_hpf
            .extend(points.iter().map(|p| (p.0 * 4.0, p.1)));
    }

    /// Every step of a run of bars: (absolute step, character, steps held after it).
    fn steps(bar: usize, bars: usize, pats: &[&str]) -> Vec<(usize, char, usize)> {
        let all: Vec<char> = pats
            .iter()
            .flat_map(|p| {
                assert!(
                    p.len().is_multiple_of(16),
                    "pattern {p:?} is {} steps",
                    p.len()
                );
                p.chars()
            })
            .collect();
        let n = bars * 16;
        (0..n)
            .filter_map(|i| {
                let c = all[i % all.len()];
                let held = (i + 1..n).take_while(|j| all[j % all.len()] == '-').count();
                (c != '.' && c != '-').then_some((bar * 16 + i, c, held))
            })
            .collect()
    }

    pub fn drum(&mut self, d: Drum, bar: usize, bars: usize, pats: &[&str]) {
        let late = matches!(d, Drum::Hat | Drum::Open | Drum::Shaker);
        for (s, c, _) in Self::steps(bar, bars, pats) {
            let vel = match c {
                'x' => 1.0,
                'o' => 0.7,
                'g' => 0.38,
                _ => panic!("drum step {c}"),
            };
            let swing = if (late || c == 'g') && s % 2 == 1 {
                self.swing
            } else {
                0.0
            };
            self.hits.push((d, (s as f64 + swing) * 0.25, vel));
        }
    }

    /// One hit on a beat of a bar.
    pub fn hit(&mut self, d: Drum, bar: usize, beat: f64, vel: f32) {
        self.hits.push((d, bar as f64 * 4.0 + beat, vel));
    }

    /// A roll that grows: `per` hits a beat.
    pub fn roll(&mut self, d: Drum, bar: usize, beat: f64, beats: f64, per: f64, v: (f32, f32)) {
        let n = (beats * per).round() as usize;
        for i in 0..n {
            let x = i as f32 / n.max(2) as f32;
            self.hit(d, bar, beat + i as f64 / per, v.0 + (v.1 - v.0) * x);
        }
    }

    /// The usual snare build: quarters, eighths, then sixteenths, over `bars` bars.
    pub fn build(&mut self, d: Drum, bar: usize, bars: usize) {
        let b = bars as f64 * 4.0;
        self.roll(d, bar, 0.0, b * 0.5, 1.0, (0.3, 0.5));
        self.roll(d, bar, b * 0.5, b * 0.25, 2.0, (0.5, 0.65));
        self.roll(d, bar, b * 0.75, b * 0.25 - 1.0, 4.0, (0.6, 0.95));
    }

    /// Remove drum hits from a beat on: a dead stop before a drop.
    pub fn cut_drums(&mut self, bar: usize, beat: f64, beats: f64) {
        let a = bar as f64 * 4.0 + beat;
        self.hits
            .retain(|h| h.1 < a - 1e-6 || h.1 >= a + beats - 1e-6);
    }
    /// Silence every track for a while: notes there are dropped, held ones cut.
    pub fn stop(&mut self, bar: usize, beat: f64, beats: f64) {
        self.cut_drums(bar, beat, beats);
        let a = bar as f64 * 4.0 + beat;
        for t in &mut self.tracks {
            t.notes
                .retain(|n| n.beat < a - 1e-6 || n.beat >= a + beats - 1e-6);
            for n in &mut t.notes {
                if n.beat < a && n.beat + n.len > a {
                    n.len = a - n.beat;
                }
            }
        }
    }

    pub fn riser(&mut self, bar: usize, bars: f64, note: f32) {
        self.risers.push((bar as f64 * 4.0, bars * 4.0, note));
    }

    /// Mark a drop: crash and impact on its first beat, and a swell into it.
    pub fn land(&mut self, bar: usize, vel: f32) {
        self.hit(Drum::Crash, bar, 0.0, vel);
        self.hit(Drum::Impact, bar, 0.0, vel);
        if bar > 0 {
            self.hit(Drum::Swell, bar, 0.0, vel);
        }
    }

    fn push(&mut self, tr: usize, step: usize, steps: f64, note: f32, vel: f32) {
        self.tracks[tr].notes.push(Note {
            beat: step as f64 * 0.25,
            len: steps * 0.25,
            note,
            vel,
            from: None,
        });
    }

    /// Notes from the chords' roots; `floor` is the lowest note used for a root.
    pub fn bass(
        &mut self,
        tr: usize,
        bar: usize,
        bars: usize,
        chords: &str,
        pats: &[&str],
        floor: &str,
    ) {
        let floor = name_to_midi(floor) as i32;
        for (s, c, held) in Self::steps(bar, bars, pats) {
            let b = s / 16 - bar;
            let root = low_note(chord(at_bar(chords, b)).1, floor);
            let up = match c {
                '0' => 0.0,
                'l' => -12.0,
                '2' => 2.0,
                '3' => 3.0,
                '4' => 5.0,
                '5' => 7.0,
                '7' => 10.0,
                '8' => 12.0,
                '<' => low_note(chord(at_bar(chords, b + 1)).1, floor) - 1.0 - root,
                _ => panic!("bass step {c}"),
            };
            let vel = if s % 4 == 0 { 1.0 } else { 0.86 };
            self.push(tr, s, held as f64 + 0.9, root + up, vel);
        }
    }

    /// Power chord roots for the distorted guitar: `x` palm mute, `X` ring.
    pub fn riff(
        &mut self,
        tr: usize,
        bar: usize,
        bars: usize,
        chords: &str,
        pats: &[&str],
        floor: &str,
    ) {
        let floor = name_to_midi(floor) as i32;
        for (s, c, held) in Self::steps(bar, bars, pats) {
            let root = low_note(chord(at_bar(chords, s / 16 - bar)).1, floor);
            let vel = if c == 'X' { 1.0 } else { 0.7 };
            self.push(tr, s, held as f64 + 0.92, root, vel);
        }
    }

    pub fn arp(
        &mut self,
        tr: usize,
        bar: usize,
        bars: usize,
        chords: &str,
        pats: &[&str],
        centre: &str,
    ) {
        let centre = name_to_midi(centre);
        for (s, c, held) in Self::steps(bar, bars, pats) {
            let l = ladder(at_bar(chords, s / 16 - bar), centre);
            let i = c.to_digit(10).expect("arp step") as usize;
            let vel = if s % 4 == 0 {
                1.0
            } else if s % 2 == 0 {
                0.85
            } else {
                0.72
            };
            self.push(tr, s, held as f64 + 0.95, l[i], vel);
        }
    }

    /// Whole chords; `voices` tones up from `centre`.
    #[allow(clippy::too_many_arguments)]
    pub fn chords(
        &mut self,
        tr: usize,
        bar: usize,
        bars: usize,
        chords: &str,
        pats: &[&str],
        centre: &str,
        voices: usize,
    ) {
        let centre = name_to_midi(centre);
        for (s, c, held) in Self::steps(bar, bars, pats) {
            let l = ladder(at_bar(chords, s / 16 - bar), centre);
            let vel = if c == 'x' { 1.0 } else { 0.65 };
            for n in &l[..voices] {
                self.push(tr, s, held as f64 + 0.92, *n, vel);
            }
        }
    }

    /// Chords held a bar each, joined where they repeat.
    pub fn hold(
        &mut self,
        tr: usize,
        bar: usize,
        bars: usize,
        chords: &str,
        centre: &str,
        voices: usize,
    ) {
        let mut b = 0;
        while b < bars {
            let c = at_bar(chords, b);
            let same = (b + 1..bars)
                .take_while(|x| at_bar(chords, *x) == c)
                .count();
            for n in &ladder(c, name_to_midi(centre))[..voices] {
                self.push(
                    tr,
                    (bar + b) * 16,
                    (same as f64 + 1.0) * 16.0 - 0.3,
                    *n,
                    0.85,
                );
            }
            b += same + 1;
        }
    }

    pub fn melody(&mut self, tr: usize, bar: usize, up: f32, text: &str) {
        let mut beat = bar as f64 * 4.0;
        let mut last = None;
        for (i, b) in text.split('|').enumerate() {
            let start = beat;
            for tok in b.split_whitespace() {
                let (n, len) = tok.split_once(':').expect("note:beats");
                let len: f64 = len.parse().expect("beats");
                if n != "-" {
                    let glide = n.starts_with('~');
                    let soft = n.ends_with('\'');
                    let note = name_to_midi(n.trim_matches(['~', '\''])) + up;
                    self.tracks[tr].notes.push(Note {
                        beat,
                        len: len * 0.94,
                        note,
                        vel: if soft { 0.6 } else { 0.95 },
                        from: if glide { last } else { None },
                    });
                    last = Some(note);
                }
                beat += len;
            }
            assert!(
                (beat - start - 4.0).abs() < 1e-9,
                "{}: bar {i} of {text:?} has {} beats",
                self.id,
                beat - start
            );
        }
    }

    /// Copy a track's notes in a run of bars onto another, moved by `up` semitones.
    pub fn double(&mut self, from: usize, to: usize, bar: usize, bars: usize, up: f32, vel: f32) {
        let (a, z) = (bar as f64 * 4.0, (bar + bars) as f64 * 4.0);
        let v: Vec<Note> = self.tracks[from]
            .notes
            .iter()
            .filter(|n| n.beat >= a - 1e-6 && n.beat < z - 1e-6)
            .map(|n| Note {
                note: n.note + up,
                vel: n.vel * vel,
                from: n.from.map(|f| f + up),
                ..*n
            })
            .collect();
        self.tracks[to].notes.extend(v);
    }

    /// A second voice a diatonic third (or so) under a melody: the chord tone below it.
    pub fn harmony(
        &mut self,
        from: usize,
        to: usize,
        bar: usize,
        bars: usize,
        chords: &str,
        vel: f32,
    ) {
        let (a, z) = (bar as f64 * 4.0, (bar + bars) as f64 * 4.0);
        let v: Vec<Note> = self.tracks[from]
            .notes
            .iter()
            .filter(|n| n.beat >= a - 1e-6 && n.beat < z - 1e-6)
            .map(|n| {
                let l = ladder(at_bar(chords, (n.beat / 4.0) as usize - bar), n.note - 19.0);
                let under = l.into_iter().rfind(|x| *x <= n.note - 3.0);
                Note {
                    note: under.expect("a chord tone below"),
                    vel: n.vel * vel,
                    from: None,
                    ..*n
                }
            })
            .collect();
        self.tracks[to].notes.extend(v);
    }

    pub fn seconds(&self) -> f64 {
        self.bars as f64 * 240.0 / self.bpm
    }

    // ---- rendering ---------------------------------------------------------------------

    fn frame(&self, beat: f64) -> usize {
        ((LEAD_IN + beat * 60.0 / self.bpm) * SR as f64).round() as usize
    }

    fn total(&self) -> usize {
        self.frame(self.bars as f64 * 4.0) + (3.0 * SR) as usize
    }

    fn render_track(&self, t: &Track, duck: &[f32]) -> Stereo {
        let n = self.total();
        let beat = (60.0 / self.bpm) as f32;
        let mut notes = t.notes.clone();
        notes.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        let v: Vec<Voice> = notes
            .iter()
            .map(|x| Voice {
                at: self.frame(x.beat),
                gate: ((x.len * 60.0 / self.bpm) * SR as f64) as usize,
                note: x.note,
                vel: x.vel,
                from: x.from,
            })
            .collect();
        let mut b = match t.inst {
            Inst::Bass(tone, drive) => ins::bass(&v, n, SR, tone, drive),
            Inst::Guitar => ins::guitar(&v, n, SR),
            Inst::Lead(tone) => ins::lead(&v, n, SR, tone),
            Inst::Arp(bright) => ins::arp(&v, n, SR, bright),
            Inst::Bells => ins::bell_keys(&v, n, SR),
            Inst::Pad(tone, open) => {
                let mut b = ins::pad(&v, n, SR, tone, open);
                chorus(&mut b, 2.5, 0.37, 0.7, SR);
                b
            }
            Inst::Reese { wob, drive } => syn::reese(&v, n, SR, beat, wob, drive),
            Inst::Growl(rate) => syn::growl(&v, n, SR, beat, rate),
            Inst::Roll(bite) => syn::roll(&v, n, SR, bite),
            Inst::Organ(hold) => syn::organ(&v, n, SR, hold),
            Inst::Donk => syn::donk(&v, n, SR),
            Inst::Saw(s) => syn::supersaw(&v, n, SR, s),
            Inst::Acid(open) => syn::acid(&v, n, SR, open),
            Inst::Piano => syn::piano(&v, n, SR),
            Inst::Pluck => syn::pluck(&v, n, SR),
            Inst::Steel(pick, seed) => syn::steel(&v, n, SR, pick, seed),
            Inst::WoodBass => syn::wood_bass(&v, n, SR),
        };
        if t.mix.cut > 0.0 {
            b.each(|c| highpass(c, t.mix.cut, 0.7, SR));
        }
        if t.mix.width != 1.0 {
            b.width(t.mix.width);
        }
        // Level first, so a filter that closes also makes it quieter.
        b.gain(db(t.mix.db - loudness(&b)));
        if !t.lpf.is_empty() {
            self.sweep(&mut b, &t.lpf, false);
        }
        let (gl, gr) = ((1.0 - t.mix.pan).min(1.0), (1.0 + t.mix.pan).min(1.0));
        for (i, d) in duck.iter().enumerate() {
            let g = 1.0 - t.mix.duck * d;
            b.l[i] *= g * gl;
            b.r[i] *= g * gr;
        }
        b
    }

    fn beat_at(&self, frame: usize) -> f64 {
        (frame as f64 / SR as f64 - LEAD_IN) * self.bpm / 60.0
    }

    /// A moving filter, its cutoff gliding evenly in pitch between points.
    fn sweep(&self, b: &mut Stereo, points: &[(f64, f32)], high: bool) {
        let logs: Vec<(f64, f32)> = points.iter().map(|p| (p.0, p.1.ln())).collect();
        let p = Points::new(&logs);
        let open = |fc: f32| if high { fc <= 25.0 } else { fc >= 19_000.0 };
        for ch in [&mut b.l, &mut b.r] {
            let mut f = Svf::default();
            let mut fc = 1000.0;
            for (i, s) in ch.iter_mut().enumerate() {
                if i.is_multiple_of(32) {
                    fc = p.at(self.beat_at(i)).exp();
                }
                let y = f.tick(*s, fc, 0.9, SR);
                if !open(fc) {
                    *s = if high { y.high } else { y.low };
                }
            }
        }
    }

    fn duck_curve(&self) -> Vec<f32> {
        let mut out = vec![0.0f32; self.total()];
        let release = (60.0 / self.bpm as f32 * 0.6).min(0.28);
        let mut kicks: Vec<f64> = self
            .hits
            .iter()
            .filter(|h| h.0 == Drum::Kick && h.2 > 0.65)
            .map(|h| h.1)
            .collect();
        kicks.sort_by(f64::total_cmp);
        for k in kicks {
            let at = self.frame(k);
            let from = at.saturating_sub((0.004 * SR) as usize);
            let to = (at + ((0.03 + release) * SR) as usize).min(out.len());
            for (i, o) in out[from..to].iter_mut().enumerate() {
                let t = (from + i) as f32 / SR - at as f32 / SR;
                let x = if t < 0.0 {
                    1.0 + t / 0.004
                } else if t < 0.03 {
                    1.0
                } else {
                    0.5 + 0.5 * ((t - 0.03) / release * std::f32::consts::PI).cos()
                };
                *o = o.max(x);
            }
        }
        out
    }

    fn drum_sound(&self, d: Drum) -> Stereo {
        let gate = (30.0 / self.bpm as f32 * 0.95).clamp(0.14, 0.26);
        match d {
            Drum::Kick => syn::kick(SR, self.kit.kick),
            Drum::Snare => match self.kit.snare {
                SnareSound::Gated => ins::snare(SR, gate),
                SnareSound::Tight(tune, len) => syn::snare(SR, tune, len),
            },
            Drum::Clap => ins::clap(SR),
            Drum::Hat => ins::hat(SR, false),
            Drum::Open => ins::hat(SR, true),
            Drum::Shaker => syn::tick(SR, 401, 5200.0, 0.012, 42.0, 0.11),
            Drum::Ride => syn::ride(SR),
            Drum::Rim => syn::tuned(SR, 820.0, 0.3, 75.0, 1.0, 0.2),
            Drum::Conga => syn::tuned(SR, 310.0, 0.25, 17.0, 0.6, 0.35),
            Drum::CongaLow => syn::tuned(SR, 205.0, 0.25, 14.0, 0.5, -0.35),
            Drum::Cowbell => syn::bell_block(SR),
            Drum::Tom1 => ins::tom(SR, 165.0, -0.45),
            Drum::Tom2 => ins::tom(SR, 118.0, 0.0),
            Drum::Tom3 => ins::tom(SR, 82.0, 0.45),
            Drum::Thump => syn::thump(SR),
            Drum::Slap => syn::slap(SR),
            Drum::Crash => ins::crash(SR),
            Drum::Impact => ins::impact(SR),
            Drum::Swell => syn::reversed(ins::crash(SR)),
        }
    }

    /// All the drums on one bus, and what they send to the room.
    fn render_drums(&self) -> (Stereo, Stereo) {
        let n = self.total();
        let (mut low, mut out, mut room) = (Stereo::new(n), Stereo::new(n), Stereo::new(n));
        let mut kinds: Vec<Drum> = self.hits.iter().map(|h| h.0).collect();
        kinds.sort();
        kinds.dedup();
        for d in kinds {
            let mut one = self.drum_sound(d);
            // Peak levels: the kick is the reference.
            let (level, send) = match d {
                Drum::Kick => (-7.0, 0.0),
                Drum::Snare => (-4.0, 0.16),
                Drum::Clap => (-7.5, 0.16),
                Drum::Hat => (-14.5, 0.02),
                Drum::Open => (-14.0, 0.04),
                Drum::Shaker => (-18.5, 0.05),
                Drum::Ride => (-15.5, 0.04),
                Drum::Rim => (-13.0, 0.2),
                Drum::Conga | Drum::CongaLow => (-13.0, 0.18),
                Drum::Cowbell => (-16.0, 0.12),
                Drum::Tom1 | Drum::Tom2 | Drum::Tom3 => (-6.0, 0.12),
                Drum::Thump => (-9.0, 0.06),
                Drum::Slap => (-13.5, 0.1),
                Drum::Crash => (-12.0, 0.1),
                Drum::Impact => (-8.5, 0.0),
                Drum::Swell => (-18.0, 0.1),
            };
            let peak = one
                .l
                .iter()
                .chain(&one.r)
                .fold(0.0f32, |m, s| m.max(s.abs()));
            let level = level + self.drum_db.get(&d).copied().unwrap_or(0.0);
            one.gain(db(level) / peak.max(1e-6));
            let mut rng = Rng::new(17);
            for h in self.hits.iter().filter(|h| h.0 == d) {
                let v = h.2 * (0.95 + 0.1 * rng.unit());
                let at = self.frame(h.1);
                if d == Drum::Swell {
                    // Ends on the beat.
                    let skip = one.len().saturating_sub(at);
                    let part = Stereo {
                        l: one.l[skip..].to_vec(),
                        r: one.r[skip..].to_vec(),
                    };
                    out.add(&part, at - part.len(), v);
                } else {
                    let bus = if matches!(d, Drum::Kick | Drum::Impact) {
                        &mut low
                    } else {
                        &mut out
                    };
                    bus.add(&one, at, v);
                    if send > 0.0 {
                        room.add(&one, at, v * send);
                    }
                }
            }
        }
        for (beat, beats, note) in &self.risers {
            let (a, z) = (self.frame(*beat), self.frame(beat + beats));
            let mut r = ins::riser(SR, z - a, *note);
            r.gain(db(-21.0 - loudness(&r)));
            out.add(&r, a, 1.0);
            room.add(&r, a, 0.15);
        }
        if !self.drum_hpf.is_empty() {
            self.sweep(&mut out, &self.drum_hpf, true);
            self.sweep(&mut low, &self.drum_hpf, true);
        }
        out.add(&low, 0, 1.0);
        (out, room)
    }

    /// The finished stereo mix at 48 kHz.
    pub fn render(&self) -> Stereo {
        let n = self.total();
        let duck = self.duck_curve();
        let jobs: Vec<usize> = (0..self.tracks.len())
            .filter(|i| !self.tracks[*i].notes.is_empty())
            .collect();
        let next = Mutex::new(jobs.into_iter());
        // Dry mix, room, hall, echo.
        let buses = Mutex::new([
            Stereo::new(n),
            Stereo::new(n),
            Stereo::new(n),
            Stereo::new(n),
        ]);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| loop {
                    let job = next.lock().unwrap().next();
                    let Some(i) = job else { break };
                    let t = &self.tracks[i];
                    let b = self.render_track(t, &duck);
                    let mut m = buses.lock().unwrap();
                    for (bus, g) in m.iter_mut().zip([1.0, t.mix.room, t.mix.hall, t.mix.echo]) {
                        if g > 0.0 {
                            bus.add(&b, 0, g);
                        }
                    }
                });
            }
        });
        let [mut mix, mut room, mut hall, mut echo] = buses.into_inner().unwrap();
        let (drums, drum_room) = self.render_drums();
        mix.add(&drums, 0, 1.0);
        room.add(&drum_room, 0, 1.0);
        let beat = 60.0 / self.bpm as f32 * SR;
        let wet = |b: &mut Stereo, v: Verb| {
            let dry = b.clone();
            reverb(b, v, SR);
            b.add(&dry, 0, -1.0);
        };
        std::thread::scope(|s| {
            s.spawn(|| {
                wet(
                    &mut room,
                    Verb {
                        time: 0.7,
                        predelay: 0.004,
                        tone: 5500.0,
                        wet: 1.0,
                    },
                );
            });
            s.spawn(|| {
                // Echoes ring into the hall a little too.
                let dry = echo.clone();
                ping_pong(&mut echo, (beat * 0.75) as usize, 0.4, 1.0, 4200.0, SR);
                echo.add(&dry, 0, -1.0);
                hall.add(&echo, 0, 0.25);
                wet(
                    &mut hall,
                    Verb {
                        time: 2.4,
                        predelay: 0.022,
                        tone: 5000.0,
                        wet: 1.0,
                    },
                );
            });
        });
        for (i, d) in duck.iter().enumerate().take(n) {
            // The hall makes way for the kick as well.
            let g = 1.0 - 0.5 * d;
            mix.l[i] += room.l[i] + (hall.l[i] + echo.l[i]) * g;
            mix.r[i] += room.r[i] + (hall.r[i] + echo.r[i]) * g;
        }
        // The song climbs: each section sits a little under the ones with more energy,
        // changing just before its first beat.
        let mut climb: Vec<(f64, f32)> = Vec::new();
        for (bar, _, energy) in &self.sections {
            let (at, g) = (*bar as f64 * 4.0, (*energy as f32 - 10.0) * 0.35);
            let before = climb.last().map_or(g, |p| p.1);
            climb.extend([((at - 0.05).max(0.0), before), (at, g)]);
        }
        let climb = Points::new(&climb);
        for i in 0..n {
            let g = db(climb.at(self.beat_at(i)));
            mix.l[i] *= g;
            mix.r[i] *= g;
        }
        master(&mut mix);
        mix
    }

    /// Everything that is played, for making steps from: JSON.
    pub fn notes_json(&self) -> String {
        let mut o = format!(
            "{{\n\"title\": \"{}\",\n\"genre\": \"{}\",\n\"sample_beat\": {},\n\"bpm\": {},\n\"beat0_seconds\": {LEAD_IN},\n\"bars\": {},\n\"sections\": [",
            self.title, self.genre, self.sample * 4, self.bpm, self.bars
        );
        let list: Vec<String> = self
            .sections
            .iter()
            .map(|(b, n, e)| {
                format!(
                    "{{\"beat\": {}, \"name\": \"{n}\", \"energy\": {e}}}",
                    b * 4
                )
            })
            .collect();
        o += &list.join(", ");
        if let Some((a, z)) = self.menu_loop {
            o += &format!("],\n\"menu_loop_beats\": [{}, {}", a * 4, z * 4);
        }
        o += &("],\n".to_owned() + "\"drums\": {\n");
        let mut kinds: Vec<Drum> = self.hits.iter().map(|h| h.0).collect();
        kinds.sort();
        kinds.dedup();
        let rows: Vec<String> = kinds
            .iter()
            .map(|d| {
                let mut v: Vec<(f64, f32)> = self
                    .hits
                    .iter()
                    .filter(|h| h.0 == *d)
                    .map(|h| (h.1, h.2))
                    .collect();
                v.sort_by(|a, b| a.0.total_cmp(&b.0));
                let v: Vec<String> = v
                    .iter()
                    .map(|(b, v)| format!("[{},{v:.2}]", num(*b)))
                    .collect();
                format!("\"{d:?}\": [{}]", v.join(","))
            })
            .collect();
        o += &(rows.join(",\n") + "\n},\n\"notes\": {\n");
        let rows: Vec<String> = self
            .tracks
            .iter()
            .filter(|t| !t.notes.is_empty())
            .map(|t| {
                let mut v = t.notes.clone();
                v.sort_by(|a, b| a.beat.total_cmp(&b.beat));
                let v: Vec<String> = v
                    .iter()
                    .map(|n| format!("[{},{},{},{:.2}]", num(n.beat), num(n.len), n.note, n.vel))
                    .collect();
                format!("\"{}\": [{}]", t.name, v.join(","))
            })
            .collect();
        o + &rows.join(",\n") + "\n}\n}\n"
    }
}

fn num(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

struct Points<'a>(&'a [(f64, f32)]);

impl<'a> Points<'a> {
    fn new(p: &'a [(f64, f32)]) -> Self {
        assert!(
            p.windows(2).all(|w| w[0].0 <= w[1].0),
            "automation out of order: {p:?}"
        );
        Self(p)
    }
    fn at(&self, beat: f64) -> f32 {
        let p = self.0;
        let i = p.partition_point(|q| q.0 <= beat);
        if i == 0 {
            return p[0].1;
        }
        if i == p.len() {
            return p[i - 1].1;
        }
        let (a, b) = (p[i - 1], p[i]);
        a.1 + (b.1 - a.1) * ((beat - a.0) / (b.0 - a.0)) as f32
    }
}

/// Loudness of the parts where something plays, dB: 400 ms blocks, roughly
/// K-weighted, gated 10 dB under their mean.
pub fn loudness(b: &Stereo) -> f32 {
    let size = (0.4 * SR) as usize;
    let mut blocks = vec![0.0f32; b.len().div_ceil(size).max(1)];
    for ch in [&b.l, &b.r] {
        let (mut hp, mut sh) = (Svf::default(), Svf::default());
        for (i, s) in ch.iter().enumerate() {
            let x = hp.tick(*s, 45.0, 0.5, SR).high;
            let y = x + 0.58 * sh.tick(x, 1500.0, 0.7, SR).high;
            blocks[i / size] += y * y / size as f32;
        }
    }
    let mean = |floor: f32| {
        let v: Vec<f32> = blocks.iter().copied().filter(|e| *e > floor).collect();
        v.iter().sum::<f32>() / v.len().max(1) as f32
    };
    let first = mean(1e-7);
    10.0 * mean(first * 0.1).max(1e-9).log10() - 0.7
}

/// Glue, loudness and a limiter: one setting for the whole pack, so the songs sit together.
fn master(b: &mut Stereo) {
    b.each(|c| highpass(c, 28.0, 0.7, SR));
    // The bottom in the middle.
    let mut side: Vec<f32> = b.l.iter().zip(&b.r).map(|(l, r)| (l - r) * 0.5).collect();
    highpass(&mut side, 130.0, 0.7, SR);
    for (i, s) in side.iter().enumerate() {
        let m = (b.l[i] + b.r[i]) * 0.5;
        b.l[i] = m + s;
        b.r[i] = m - s;
    }
    b.gain(db(-13.0 - loudness(b)));
    // Slow 2:1 compression above the average level.
    let (up, down) = (
        1.0 - (-1.0 / (0.02 * SR)).exp(),
        1.0 - (-1.0 / (0.18 * SR)).exp(),
    );
    let mut env = 0.0f32;
    for i in 0..b.len() {
        let x = b.l[i].abs().max(b.r[i].abs());
        env += (x - env) * if x > env { up } else { down };
        let over = (20.0 * env.max(1e-6).log10() + 12.0).max(0.0);
        let g = db(-over * 0.4);
        b.l[i] *= g;
        b.r[i] *= g;
    }
    for _ in 0..2 {
        b.gain(db(-10.3 - loudness(b)));
        b.each(|c| shape(c, clip));
    }
    limit(b, db(-1.2));
}

/// Straight up to half scale, then rounded off to one.
fn clip(x: f32) -> f32 {
    let a = x.abs();
    if a < 0.6 {
        x
    } else {
        x.signum() * (0.6 + 0.4 * soft((a - 0.6) / 0.4 * 0.95))
    }
}

/// Look-ahead peak limiter.
fn limit(b: &mut Stereo, top: f32) {
    let look = (0.003 * SR) as usize;
    let n = b.len();
    let need: Vec<f32> = (0..n)
        .map(|i| (top / b.l[i].abs().max(b.r[i].abs()).max(1e-9)).min(1.0))
        .collect();
    // The least gain over the next few milliseconds, released slowly, then averaged.
    let mut held = vec![1.0f32; n + look];
    let rel = 1.0 - (-1.0 / (0.06 * SR)).exp();
    let mut q: std::collections::VecDeque<usize> = Default::default();
    let mut g = 1.0f32;
    for i in 0..n + look {
        if i < n {
            while q.back().is_some_and(|j| need[*j] >= need[i]) {
                q.pop_back();
            }
            q.push_back(i);
        }
        while q.front().is_some_and(|j| j + look < i) {
            q.pop_front();
        }
        let m = q.front().map_or(1.0, |j| need[*j]);
        g = if m < g { m } else { g + (m - g) * rel };
        held[i] = g;
    }
    let mut sum: f64 = held[..look].iter().map(|v| *v as f64).sum();
    for i in 0..n {
        sum += held[i + look] as f64 - held[i] as f64;
        let g = (sum / look as f64) as f32;
        b.l[i] = (b.l[i] * g).clamp(-top, top);
        b.r[i] = (b.r[i] * g).clamp(-top, top);
    }
}
