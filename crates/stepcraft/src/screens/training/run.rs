//! A run of training as it is played: asks the plan for the next phrase
//! while the music plays on, lays its steps on the music's beats, judges
//! them and keeps the log the plan goes by. Knows nothing about drawing or
//! the audio device, so it can be played by a simulated player in tests.

use std::collections::{BTreeMap, VecDeque};

use stepcraft_chart::{Note, NoteKind};
use stepcraft_gameplay::training::{
    dance, lost_at, Assess, Auto, Finished, Foot, Hint, Intro, Know, Lesson, Log, Pattern, Phrase,
    PhraseKind, Plan, Rng, Section, Stance,
};
use stepcraft_gameplay::{HoldResult, Judge, JudgeEvent, TapJudgment, TimingWindows};
use stepcraft_music::{Role, SectionKind, Segment, Session, Stream, Track};
use stepcraft_render::Quant;

use super::feet::{Feet, Move};
use crate::screens::uncounted::{counted, nearest};

/// Silence before the first beat (s).
pub const LEAD_IN: f64 = 2.0;
/// The next phrase is chosen this long before the current one ends (s).
const LEAD: f64 = 3.5;
/// The same while waiting for arrows to be found: there the next steps
/// can't be known early.
const TRY_LEAD: f64 = 2.2;
/// Seconds of missed steps (or of nothing pressed while waiting) before the
/// run pauses.
const IDLE_STEPS: f64 = 10.0;
const IDLE_WAIT: f64 = 60.0;
/// Presses closer together than this are in a hurry (s).
const HURRY: f64 = 0.35;
/// How far back it looks for hammering (s).
const MASH: f64 = 1.5;
/// Steps this near make a press count as a try (s).
const NEAR: f64 = 1.5;
/// This long after the player's last step (s) a press is no longer one more
/// step but one while there is nothing to hit.
const STEPPING: f64 = 1.5;
/// Combos worth a word.
const STREAKS: [u32; 3] = [25, 50, 100];

/// What is being played.
pub enum Course {
    Intro(Intro),
    Assess(Assess),
    Lessons(Auto),
}

impl Course {
    fn plan(&mut self) -> &mut dyn Plan {
        match self {
            Course::Intro(p) => p,
            Course::Assess(p) => p,
            Course::Lessons(p) => p,
        }
    }

    fn track(&self) -> &'static str {
        match self {
            Course::Intro(_) => "power-on",
            Course::Assess(_) => "red-line",
            Course::Lessons(_) => "afterglow",
        }
    }
}

/// Something the screen should react to.
#[derive(Debug, Clone, PartialEq)]
pub enum Cue {
    /// A moment for the coach.
    Say(String),
    /// A row was judged (its columns).
    Row(TapJudgment, Vec<u8>),
    /// A hold was kept (or let go).
    Hold(bool, u8),
    Bomb(u8),
    /// A press while there is nothing to hit: its arrow, and how far off it
    /// was from a step only shown, or from the beat.
    Uncounted(u8, Option<f64>),
    /// One of the arrows to find was found.
    Found(u8),
    /// All of them were.
    AllFound,
    /// Past what was hard, or faster than ever.
    Through,
    /// Something else comes now.
    Shake,
    /// Hammering the arrows began: nothing counts until it stops.
    Mash,
    /// A combo worth lights.
    Streak(u32),
}

/// A step on the timeline, as drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrow {
    pub time: f64,
    pub end: f64,
    pub column: u8,
    pub kind: NoteKind,
    pub quant: Quant,
    /// Shown by the feet; the player only watches.
    pub shown: bool,
    pub foot: Option<Foot>,
    /// The judge's row (player's steps).
    pub row: i32,
    /// Index into the log.
    pub phrase: usize,
}

/// A phrase on the timeline.
pub struct Live {
    pub phrase: Phrase,
    pub start: f64,
    pub end: f64,
    /// Arrows still to find ([`PhraseKind::Try`]).
    pub left: VecDeque<u8>,
    /// When the last one was found, and if help was given since.
    since: f64,
    helped: bool,
    begun: bool,
}

impl Live {
    /// When it's the player's turn, for a demonstration.
    pub fn turn(&self) -> Option<f64> {
        (self.phrase.kind == PhraseKind::Show).then_some(0.5 * (self.start + self.end))
    }
}

struct Row {
    phrase: usize,
    quick: bool,
    /// From the start of the phrase.
    beat: f64,
    columns: Vec<u8>,
    /// The first foot's offset (jumps).
    first: Option<f64>,
}

pub struct Run {
    pub course: Course,
    pub log: Log,
    pub judge: Judge,
    pub music: Session,
    stream: Option<Stream>,
    pub feet: Feet,
    pub arrows: Vec<Arrow>,
    pub lives: Vec<Live>,
    segments: Vec<Segment>,
    rows: BTreeMap<i32, Row>,
    next_row: i32,
    /// Moments before slow steps when a foot should be on an arrow:
    /// time, phrase.
    waits: VecDeque<(f64, usize)>,
    pub cues: Vec<Cue>,
    keys: bool,
    rate: u32,
    windows: TimingWindows,
    rng: Rng,
    /// How well it goes, 0-1, slowly.
    pub form: f32,
    /// How badly, 0-1, quicker.
    pub trouble: f32,
    /// Hits since the last bad patch, while recovering.
    mending: Option<u32>,
    pub combo: u32,
    pub best_combo: u32,
    idle: f64,
    last_miss: Option<f64>,
    last_press: f64,
    /// The latest presses: when, which arrow, and whether it was for
    /// nothing.
    recent: VecDeque<(f64, u8, bool)>,
    mashing: bool,
    pub time: f64,
    /// Played up to here before a pause; it is on its way back there.
    pub back_to: Option<f64>,
}

/// How far a run goes back after a pause (s), as a song does.
pub const REWIND: f64 = 3.0;

impl Run {
    pub fn new(course: Course, keys: bool, windows: TimingWindows, rate: u32, seed: u64) -> Self {
        let track = Track::by_id(course.track()).unwrap_or(Track::all()[0]);
        let (music, stream) = Session::new(track, rate);
        let mut run = Run {
            course,
            log: Log::default(),
            judge: Judge::empty(4, windows.clone()),
            music,
            stream: Some(stream),
            feet: Feet::default(),
            arrows: Vec::new(),
            lives: Vec::new(),
            segments: Vec::new(),
            rows: BTreeMap::new(),
            next_row: 0,
            waits: VecDeque::new(),
            cues: Vec::new(),
            keys,
            rate,
            windows,
            rng: Rng::new(seed ^ 0x57E9),
            form: 0.4,
            trouble: 0.0,
            mending: None,
            combo: 0,
            best_combo: 0,
            idle: 0.0,
            last_miss: None,
            last_press: 0.0,
            recent: VecDeque::new(),
            mashing: false,
            time: -LEAD_IN,
            back_to: None,
        };
        run.go_on();
        run
    }

    /// The music, once: hand it to the audio engine, starting at
    /// -[`LEAD_IN`]. There is a new one after [`skip`](Self::skip).
    pub fn take_stream(&mut self) -> Option<Stream> {
        self.stream.take()
    }

    // ---- the timeline ---------------------------------------------------------

    /// Puts the plan's next phrase after what is queued.
    fn go_on(&mut self) {
        let mut phrase = self.course.plan().next(&self.log);
        if let Some(t) = self.track_for(&phrase) {
            if t.id != self.music.track().id {
                self.music.set_track(t);
            }
        }
        // The music climbs with the lesson: two steps up in its second half,
        // two more for the end.
        self.music.set_key(match phrase.stage {
            s if s >= 0.95 && !matches!(self.course, Course::Assess(_)) => 4,
            s if s > 0.5 => 2,
            _ => 0,
        });
        let bars = if matches!(phrase.kind, PhraseKind::Try(_)) {
            1
        } else {
            phrase.bars.clamp(1, 16)
        };
        let seg = self.music.queue(section(phrase.section), phrase.bpm, bars);
        if let PhraseKind::Song {
            min_gap,
            holds,
            jumps,
        } = phrase.kind
        {
            let hints: Vec<Hint> = seg
                .hints()
                .iter()
                .map(|h| Hint {
                    beat: h.beat,
                    strength: f64::from(h.strength),
                    melody: matches!(h.role, Role::Lead | Role::Arp),
                    pitch: i8::try_from(h.pitch).unwrap_or(i8::MAX),
                    length: h.length_beats,
                })
                .collect();
            phrase.steps =
                Pattern::from_hints(&hints, min_gap, holds, jumps, self.log.feet, &mut self.rng);
        }
        if phrase.section == Section::Build {
            // The music holds its breath there.
            let beats = phrase.beats();
            phrase.steps.breathe(beats);
        }
        // Whatever the plan asks for, the feet get the best way there is, and
        // the next phrase starts from where they end up.
        let beat = 60.0 / phrase.bpm;
        let mut feet = self.log.feet;
        for steps in [&mut phrase.shown, &mut phrase.steps] {
            feet = dance(steps, feet, beat).0;
        }
        if let PhraseKind::Try(arrows) = &phrase.kind {
            for &a in arrows {
                feet.put(finds(a), a);
            }
        }
        self.log.feet = feet.after(phrase.beats() * beat);
        let k = self.log.phrases.len();
        self.log.phrases.push(phrase.outcome());
        self.place(&phrase, &seg, k);
        let left = match &phrase.kind {
            PhraseKind::Try(a) => a.iter().copied().collect(),
            _ => VecDeque::new(),
        };
        self.lives.push(Live {
            phrase,
            start: seg.start_time,
            end: seg.end_time(),
            left,
            since: seg.start_time,
            helped: false,
            begun: false,
        });
        self.segments.push(seg);
    }

    /// Lessons change their music with what is going on in them.
    fn track_for(&self, p: &Phrase) -> Option<&'static Track> {
        // Something else than what has been going on.
        if p.shake {
            return Track::by_id(match self.music.track().id {
                "power-on" => "red-line",
                "red-line" => "afterglow",
                "afterglow" => "overclock",
                _ => "power-on",
            });
        }
        if !matches!(self.course, Course::Lessons(_)) {
            return Track::by_id(self.course.track());
        }
        Track::by_id(match p.kind {
            PhraseKind::Boss => "red-line",
            PhraseKind::Drill if p.bpm >= 148.0 => "overclock",
            PhraseKind::Talk if self.music.track().id == "red-line" => "red-line",
            _ => "afterglow",
        })
    }

    fn place(&mut self, p: &Phrase, seg: &Segment, k: usize) {
        for (pattern, shown) in [(&p.shown, true), (&p.steps, false)] {
            let mut last: Option<f64> = None;
            let mut bombs = pattern.bombs.iter().peekable();
            let mut moves = Vec::new();
            // Steps and bombs in time order, as the judge wants them.
            let mut steps = pattern.steps.iter().peekable();
            loop {
                let bomb_first = match (steps.peek(), bombs.peek()) {
                    (Some(s), Some(b)) => b.0 < s.beat - 1e-9,
                    (None, Some(_)) => true,
                    (Some(_), None) => false,
                    (None, None) => break,
                };
                let row = self.next_row;
                self.next_row += 1;
                if bomb_first {
                    let Some(&(beat, column)) = bombs.next() else {
                        break;
                    };
                    let time = seg.time_of(beat);
                    self.arrow(Arrow {
                        time,
                        end: time,
                        column,
                        kind: NoteKind::Mine,
                        quant: Quant::from_beat(beat),
                        shown,
                        foot: None,
                        row,
                        phrase: k,
                    });
                    continue;
                }
                let Some(s) = steps.next() else {
                    break;
                };
                let time = seg.time_of(s.beat);
                let end = seg.time_of(s.beat + s.hold);
                for &(column, foot) in &s.arrows {
                    self.arrow(Arrow {
                        time,
                        end,
                        column,
                        kind: if s.hold > 0.0 {
                            NoteKind::Hold
                        } else {
                            NoteKind::Tap
                        },
                        quant: Quant::from_beat(s.beat),
                        shown,
                        foot: Some(foot),
                        row,
                        phrase: k,
                    });
                }
                moves.push(Move {
                    time,
                    end,
                    arrows: s.arrows.clone(),
                });
                if !shown {
                    self.rows.insert(
                        row,
                        Row {
                            phrase: k,
                            quick: s.quick,
                            beat: s.beat,
                            columns: s.arrows.iter().map(|a| a.0).collect(),
                            first: None,
                        },
                    );
                    if !self.keys && last.is_some_and(|l| time - l > 0.55) {
                        self.waits.push_back((time - 0.16, k));
                    }
                    last = Some(time);
                }
            }
            let bombs: Vec<(f64, u8)> = pattern
                .bombs
                .iter()
                .map(|b| (seg.time_of(b.0), b.1))
                .collect();
            let wrong = if shown && p.wrong_until > 0.0 {
                seg.time_of(p.wrong_until)
            } else {
                f64::NEG_INFINITY
            };
            self.feet.add(&moves, &bombs, wrong);
        }
    }

    fn arrow(&mut self, a: Arrow) {
        if !a.shown {
            let note = Note {
                row: a.row,
                column: a.column,
                kind: a.kind,
                end_row: None,
            };
            self.judge.append(note, a.time, a.end);
        }
        self.arrows.push(a);
    }

    /// Leaves out the rest of what is being taught: the music starts afresh
    /// with what comes after it (take the new [`stream`](Self::take_stream)).
    pub fn skip(&mut self) {
        self.course.plan().skip();
        let (music, stream) = Session::new(self.music.track(), self.rate);
        self.music = music;
        self.stream = Some(stream);
        self.judge = Judge::empty(4, self.windows.clone());
        self.feet = Feet::default();
        self.log.feet = Stance::default();
        self.arrows.clear();
        self.lives.clear();
        self.segments.clear();
        self.rows.clear();
        self.waits.clear();
        self.last_miss = None;
        self.combo = 0;
        self.trouble = 0.0;
        self.time = -LEAD_IN;
        self.back_to = None;
        self.last_press = 0.0;
        self.recent.clear();
        self.mashing = false;
        self.go_on();
    }

    /// The phrase playing at `t` (the first one during the lead-in).
    pub fn at(&self, t: f64) -> Option<&Live> {
        let i = self.lives.partition_point(|l| l.start <= t).max(1);
        self.lives.get(i - 1)
    }

    /// Music beats at `t`, counted through the whole run.
    pub fn beat(&self, t: f64) -> f64 {
        let i = self.segments.partition_point(|s| s.start_time <= t).max(1);
        self.segments
            .get(i - 1)
            .map_or(0.0, |s| s.start_beat + (t - s.start_time) * s.bpm / 60.0)
    }

    /// The run is over: the last music has begun.
    pub fn over(&self) -> bool {
        self.at(self.time)
            .is_some_and(|l| l.phrase.kind == PhraseKind::End && l.begun)
    }

    pub fn progress(&mut self) -> f32 {
        self.course.plan().progress()
    }

    /// The arrow to find now.
    pub fn wanted(&self) -> Option<u8> {
        self.at(self.time)?.left.front().copied()
    }

    /// Nobody has stepped for a while.
    pub fn is_idle(&self) -> bool {
        self.idle >= IDLE_STEPS
    }

    /// After a pause: goes back a little if the player was stepping, to
    /// give time to get in position. Returns where the music plays from.
    pub fn rewind(&mut self) -> Option<f64> {
        let at = self.back_to.unwrap_or(self.time);
        let stepping = self
            .arrows
            .iter()
            .any(|a| !a.shown && a.time < at + 1.5 && a.end > at - 1.5);
        if !stepping {
            return None;
        }
        let from = (at - REWIND).max(-LEAD_IN);
        let ev = self.judge.rewind(from);
        self.take(ev);
        self.cues.clear();
        self.back_to = Some(at);
        self.time = from;
        Some(from)
    }

    /// A step that is only shown again, on the way back to a pause.
    pub fn is_replayed(&self, a: &Arrow) -> bool {
        self.back_to.is_some() && !a.shown && self.judge.is_open(a.row, a.column) != Some(true)
    }

    pub fn wake(&mut self) {
        self.idle = 0.0;
        self.last_miss = None;
        self.last_press = self.time;
    }

    /// Every frame, at song time `t`.
    pub fn update(&mut self, t: f64) {
        self.time = t;
        if self.back_to.is_some_and(|at| t >= at) {
            self.back_to = None;
        }
        while let Some(&(when, k)) = self.waits.front().filter(|w| w.0 <= t) {
            self.waits.pop_front();
            let held = (0..4).any(|c| self.judge.is_held(c));
            // Only while playing along.
            if when - self.last_press < 3.0 {
                let o = &mut self.log.phrases[k];
                o.waits += 1;
                o.empty += u32::from(!held);
            }
        }
        self.mashing &= self.hammered(t);
        let ev = self.judge.update(t);
        self.take(ev);
        self.begin(t);
        self.find(t);
        // The next phrase, once this one is nearly over.
        for _ in 0..4 {
            let Some(last) = self.lives.last() else {
                break;
            };
            if last.phrase.kind == PhraseKind::End {
                break;
            }
            let waiting = !last.left.is_empty();
            let trying = matches!(last.phrase.kind, PhraseKind::Try(_));
            let lead = if trying { TRY_LEAD } else { LEAD };
            if self.music.end_time() - t > lead {
                break;
            }
            if waiting {
                let seg = self
                    .music
                    .queue(section(last.phrase.section), last.phrase.bpm, 1);
                if let Some(l) = self.lives.last_mut() {
                    l.end = seg.end_time();
                }
                self.segments.push(seg);
            } else {
                self.go_on();
            }
        }
        // Only after a long stall: the music went on by itself.
        if let Some(extra) = self.music.update(t) {
            self.segments.push(extra);
        }
        self.music.set_intensity(self.intensity());
        let talk = self
            .at(t)
            .is_some_and(|l| l.phrase.kind == PhraseKind::Talk && t >= 0.0);
        self.music.set_muffle(if talk { 0.3 } else { 0.0 });
        if self.wanted().is_some() && t - self.last_press > IDLE_WAIT {
            self.idle = IDLE_STEPS;
        }
        // What has gone by is not needed any more.
        let gone = self
            .arrows
            .iter()
            .take_while(|a| a.end.max(a.time) < t - 4.0)
            .count();
        if gone > 64 {
            self.arrows.drain(..gone);
        }
    }

    /// Words that go with a phrase, as it starts.
    fn begin(&mut self, t: f64) {
        for i in 0..self.lives.len() {
            if self.lives[i].begun || self.lives[i].start - 0.1 > t {
                continue;
            }
            self.lives[i].begun = true;
            if self.lives[i].phrase.through {
                self.music.breakthrough();
                self.cues.push(Cue::Through);
            }
            if self.lives[i].phrase.shake {
                self.cues.push(Cue::Shake);
            }
            let mut say = self.lives[i].phrase.say.clone();
            // How the one before went, when there is nothing else to say.
            let base = self.log.phrases.len() - self.lives.len();
            let before = i.checked_sub(1).map(|b| &self.log.phrases[base + b]);
            if say.is_empty() {
                if let Some(o) = before {
                    if o.due >= 6 && o.clean() >= 0.99 {
                        say.push(
                            match o.sharp() {
                                s if s >= 0.95 => "praise.perfect",
                                s if s >= 0.7 => "praise.great",
                                _ => "praise.good",
                            }
                            .into(),
                        );
                    }
                }
            }
            self.cues.extend(say.into_iter().map(Cue::Say));
        }
    }

    /// Looking for the arrows, one after the other, with no hurry.
    fn find(&mut self, t: f64) {
        let i = self.lives.partition_point(|l| l.start <= t);
        let Some(l) = i.checked_sub(1).and_then(|i| self.lives.get_mut(i)) else {
            return;
        };
        if !l.left.is_empty() && !l.helped && t - l.since > 10.0 {
            l.helped = true;
            self.cues.push(Cue::Say("intro.try.help".into()));
        }
    }

    /// How big the stage should look, 0-1.
    pub fn energy(&self) -> f32 {
        self.intensity()
    }

    fn intensity(&self) -> f32 {
        let (lo, hi) = match self
            .at(self.time)
            .map(|l| (&l.phrase.kind, l.phrase.section))
        {
            // The first song deserves the whole band.
            Some((PhraseKind::Song { .. }, Section::Calm)) => (0.55, 0.7),
            Some((PhraseKind::Song { .. }, _)) => (0.8, 1.0),
            Some((PhraseKind::Boss, _)) => (0.9, 1.0),
            Some((_, Section::Calm)) => (0.12, 0.4),
            Some((_, Section::Groove)) => (0.32, 0.88),
            Some((_, Section::Build)) => (0.45, 0.85),
            Some((_, Section::Drop)) => (0.7, 1.0),
            Some((_, Section::Break)) => (0.25, 0.5),
            Some((_, Section::Outro)) => (0.6, 0.8),
            None => (0.1, 0.1),
        };
        // Every stage of a lesson starts from a fuller band.
        let stage = self
            .at(self.time)
            .map_or(0.0, |l| l.phrase.stage.clamp(0.0, 1.0) as f32);
        let lo = lo + (hi - lo) * 0.55 * stage;
        (lo + (hi - lo) * self.form).clamp(0.1, 1.0)
    }

    // ---- stepping -------------------------------------------------------------

    pub fn press(&mut self, column: u8, t: f64) {
        self.idle = 0.0;
        self.last_miss = None;
        self.last_press = t;
        if self.back_to.is_some() {
            // Getting in position: only steps still open count.
            return self.hit(column, t, true);
        }
        let mut finding = false;
        let i = self.lives.partition_point(|l| l.start <= t);
        if let Some(k) = i.checked_sub(1) {
            // The offsets count for the phrase the press falls in.
            let base = self.log.phrases.len() - self.lives.len();
            self.log.phrases[base + k].presses += 1;
            let wanted = self.lives[k].left.front() == Some(&column);
            let looking = !self.lives[k].left.is_empty();
            // One arrow at a time, on purpose.
            let lately = |s: f64| self.recent.iter().filter(move |p| t - p.0 < s);
            let calm = lately(HURRY).all(|p| p.1 == column) && lately(MASH).count() < 4;
            if looking && !calm && lately(MASH).count() >= 5 {
                self.cues.push(Cue::Say("mash".into()));
            }
            let l = &mut self.lives[k];
            // An arrow found, or another one than the one looked for.
            finding = looking;
            if wanted && calm {
                l.left.pop_front();
                l.since = t;
                l.helped = false;
                self.cues.push(Cue::Found(column));
                if let Some(&next) = l.left.front() {
                    let foot = finds(next);
                    self.feet.add(
                        &[Move {
                            time: t + 1.1,
                            end: t + 1.1,
                            arrows: vec![(next, foot)],
                        }],
                        &[],
                        f64::NEG_INFINITY,
                    );
                    let name = ["left", "down", "up", "right"][usize::from(next)];
                    self.cues.push(Cue::Say(format!("intro.try.{name}")));
                } else {
                    self.cues.push(Cue::Say("intro.try.done".into()));
                    self.cues.push(Cue::AllFound);
                    self.form = self.form.max(0.7);
                }
            }
        }
        self.hit(column, t, !finding);
    }

    /// The press goes to the judge. One that hits nothing while nothing can
    /// be hit is answered too, if `answer`; the log doesn't hear of it.
    fn hit(&mut self, column: u8, t: f64, answer: bool) {
        let ev = self.judge.press(column, t);
        // Getting back in position isn't hammering.
        if self.back_to.is_none() {
            self.watch(column, t, &ev);
        }
        if answer && !counted(&ev, column) && !self.stepping(t) {
            self.cues
                .push(Cue::Uncounted(column, self.off_beat(column, t)));
        }
        self.take(ev);
    }

    /// Looks out for hammering: is this press for a step, or one of many for
    /// nothing?
    fn watch(&mut self, column: u8, t: f64, ev: &[JudgeEvent]) {
        let hit = ev.iter().any(|e| {
            matches!(e, JudgeEvent::Tap { column: c, judgment, .. }
                if *c == column && *judgment != TapJudgment::Miss)
        });
        let before = self.recent.back().copied();
        let hurried = before.is_some_and(|b| t - b.0 < HURRY);
        // A foot that bounces once after its step.
        let bounce = !hit && hurried && before.is_some_and(|b| b.1 == column && !b.2);
        let stray = !hit && hurried && !bounce;
        // `true` for a bounce too: the next one is no bounce any more.
        self.recent.push_back((t, column, !hit));
        while self.recent.front().is_some_and(|p| t - p.0 > MASH) {
            self.recent.pop_front();
        }
        // Only while there are steps to do: anyone may stamp along with a
        // demonstration.
        let near = self
            .arrows
            .iter()
            .find(|a| !a.shown && a.kind != NoteKind::Mine && (a.time - t).abs() < NEAR)
            .map(|a| a.phrase);
        let Some(k) = near else {
            return;
        };
        let o = &mut self.log.phrases[k];
        o.tries += u32::from(!bounce);
        o.stray += u32::from(stray);
        if !self.mashing && self.hammered(t) {
            self.mashing = true;
            self.cues.push(Cue::Mash);
        }
    }

    /// The last moments were far more presses than steps, mostly for nothing.
    fn hammered(&self, t: f64) -> bool {
        let of = || self.recent.iter().filter(|p| t - p.0 < MASH);
        let asked = self
            .arrows
            .iter()
            .filter(|a| !a.shown && a.kind != NoteKind::Mine)
            .filter(|a| a.time > t - MASH && a.time <= t)
            .count();
        of().filter(|p| p.2).count() >= 5 && of().count() as f64 >= 1.6 * asked as f64 + 2.0
    }

    /// The player has steps to hit about now.
    fn stepping(&self, t: f64) -> bool {
        let window = self.windows.boo_window();
        self.back_to.is_none()
            && self.arrows.iter().any(|a| {
                !a.shown
                    && a.kind != NoteKind::Mine
                    && a.time <= t + window
                    && a.end >= t - STEPPING
            })
    }

    /// How far a press at `t` is off a step going by in its column that
    /// isn't to be hit, or with no steps around off the music's beat.
    fn off_beat(&self, column: u8, t: f64) -> Option<f64> {
        let window = self.windows.boo_window();
        let steps = || self.arrows.iter().filter(|a| a.kind != NoteKind::Mine);
        if self.back_to.is_some() || steps().any(|a| (a.time - t).abs() < 1.0) {
            let lane = steps().filter(|a| a.column == column).map(|a| a.time);
            return nearest(lane, t, window);
        }
        let s = &self.segments;
        let i = s.partition_point(|s| s.start_time <= t).max(1);
        let s = s.get(i - 1)?;
        let beat = 60.0 / s.bpm;
        let k = ((t - s.start_time) / beat).round();
        // Before the music there is no beat to be on.
        (k >= 0.0)
            .then_some(t - (s.start_time + k * beat))
            .filter(|o| o.abs() <= window)
    }

    pub fn release(&mut self, column: u8, t: f64) {
        let ev = self.judge.release(column, t);
        self.take(ev);
    }

    fn take(&mut self, events: Vec<JudgeEvent>) {
        for e in events {
            match e {
                JudgeEvent::Tap {
                    column,
                    row,
                    judgment,
                    offset,
                    ..
                } => {
                    let Some(r) = self.rows.get_mut(&row) else {
                        continue;
                    };
                    let o = &mut self.log.phrases[r.phrase];
                    let c = usize::from(column);
                    o.arrow_due[c] += 1;
                    o.arrow_lost[c] += u32::from(lost(judgment));
                    if judgment != TapJudgment::Miss && !self.mashing {
                        o.offsets.push((offset * 1000.0) as f32);
                        match r.first {
                            Some(f) => o.jump_gaps.push(((offset - f).abs() * 1000.0) as f32),
                            None => r.first = Some(offset),
                        }
                    }
                }
                JudgeEvent::Row {
                    time,
                    row,
                    judgment,
                    ..
                } => {
                    let Some(r) = self.rows.remove(&row) else {
                        continue;
                    };
                    let o = &mut self.log.phrases[r.phrase];
                    // Hammering hits some of them: that is luck.
                    let luck = self.mashing && judgment != TapJudgment::Miss;
                    let judgment = if luck { TapJudgment::Miss } else { judgment };
                    let bad = lost(judgment);
                    o.due += 1;
                    o.lost += u32::from(bad);
                    o.great += u32::from(judgment.at_least(TapJudgment::Great));
                    o.perfect += u32::from(judgment.at_least(TapJudgment::Perfect));
                    if r.quick {
                        o.quick_row(r.beat, bad);
                    }
                    self.row(time, judgment);
                    if !luck {
                        self.cues.push(Cue::Row(judgment, r.columns));
                    }
                }
                JudgeEvent::Hold {
                    column,
                    row,
                    result,
                    ..
                } => {
                    if result == HoldResult::Missed {
                        continue;
                    }
                    let kept = result == HoldResult::Held;
                    if let Some(k) = self.phrase_of(row) {
                        let o = &mut self.log.phrases[k];
                        o.holds += 1;
                        o.holds_dropped += u32::from(!kept);
                    }
                    self.cues.push(Cue::Hold(kept, column));
                }
                JudgeEvent::Mine {
                    column, row, hit, ..
                } => {
                    if let Some(k) = self.phrase_of(row) {
                        let o = &mut self.log.phrases[k];
                        o.bombs += 1;
                        o.bombs_hit += u32::from(hit);
                    }
                    if hit {
                        self.combo = 0;
                        self.trouble = (self.trouble + 0.3).min(1.0);
                        self.cues.push(Cue::Bomb(column));
                    }
                }
            }
        }
    }

    fn phrase_of(&self, row: i32) -> Option<usize> {
        self.arrows.iter().find(|a| a.row == row).map(|a| a.phrase)
    }

    /// Combo, form and the moments that hang on them.
    fn row(&mut self, time: f64, j: TapJudgment) {
        let good = match j {
            TapJudgment::Marvelous | TapJudgment::Perfect => 1.0,
            TapJudgment::Great => 0.8,
            TapJudgment::Good => 0.4,
            _ => 0.0,
        };
        self.form += (good - self.form) * 0.12;
        if good > 0.0 {
            self.trouble *= 0.8;
        } else {
            self.trouble += (1.0 - self.trouble) * 0.22;
        }
        if j.at_least(TapJudgment::Great) {
            self.combo += 1;
            self.best_combo = self.best_combo.max(self.combo);
            if STREAKS.contains(&self.combo) || (self.combo > 100 && self.combo.is_multiple_of(100))
            {
                self.cues.push(Cue::Streak(self.combo));
                self.cues.push(Cue::Say(format!("streak.{}", self.combo)));
            }
        } else {
            self.combo = 0;
        }
        if self.trouble > 0.55 {
            self.mending = Some(0);
        } else if let Some(n) = self.mending.filter(|_| good > 0.5) {
            self.mending = Some(n + 1).filter(|n| *n < 8);
            if self.mending.is_none() {
                self.cues.push(Cue::Say("recover".into()));
            }
        }
        if j == TapJudgment::Miss {
            if let Some(l) = self.last_miss {
                self.idle += (time - l).clamp(0.0, 2.5);
            }
            self.last_miss = Some(time);
        }
    }

    // ---- afterwards -----------------------------------------------------------

    /// What is known of the player after this run.
    pub fn know(&self, before: &Know) -> Know {
        let mut k = before.clone();
        k.learn(&self.log);
        k
    }

    /// The lessons with enough steps in this run to say something.
    pub fn measured(&self) -> Vec<Lesson> {
        Lesson::ALL
            .into_iter()
            .filter(|l| {
                let of = || self.log.phrases.iter().filter(|o| o.counts());
                let own = of().filter(|o| o.lesson == Some(*l) && o.parts.is_empty());
                let parts = of().flat_map(|o| &o.parts).filter(|p| p.what.lesson == *l);
                own.map(|o| o.quick).sum::<u32>() + parts.map(|p| p.due).sum::<u32>() >= 12
            })
            .collect()
    }

    /// Parts of the Intro that weren't learned yet: id and title.
    pub fn unfinished(&self) -> Vec<(&'static str, &'static str)> {
        match &self.course {
            Course::Intro(i) => i.unfinished(),
            _ => Vec::new(),
        }
    }

    pub fn finished(&self) -> &[Finished] {
        match &self.course {
            Course::Lessons(a) => &a.finished,
            _ => &[],
        }
    }
}

fn lost(j: TapJudgment) -> bool {
    matches!(j, TapJudgment::Boo | TapJudgment::Miss)
}

fn section(s: Section) -> SectionKind {
    match s {
        Section::Calm => SectionKind::Intro,
        Section::Groove => SectionKind::Verse,
        Section::Build => SectionKind::Build,
        Section::Drop => SectionKind::Drop,
        Section::Break => SectionKind::Breakdown,
        Section::Outro => SectionKind::Outro,
    }
}

// ---- a player who isn't there --------------------------------------------------

/// Plays along, for autoplay, pictures and tests.
pub struct Robot {
    /// Limit in streams, steps a second (infinite: never misses).
    limit: f64,
    /// How far off its hits land (ms).
    spread: f64,
    rng: Rng,
    /// Presses and releases to come: time, column, pressed.
    planned: Vec<(f64, u8, bool)>,
    /// Rows already looked at.
    row: i32,
    found: Option<(u8, f64)>,
}

impl Robot {
    pub fn new(limit: f64, spread: f64, seed: u64) -> Self {
        Robot {
            limit,
            spread,
            rng: Rng::new(seed),
            planned: Vec::new(),
            row: -1,
            found: None,
        }
    }

    pub fn due(&mut self, run: &Run, t: f64) -> Vec<(f64, u8, bool)> {
        let fresh: Vec<&Arrow> = run
            .arrows
            .iter()
            .filter(|a| !a.shown && a.row > self.row && a.kind != NoteKind::Mine)
            .filter(|a| a.time > t - 0.2 && a.time < t + 0.5)
            .collect();
        for a in &fresh {
            let o = &run.log.phrases[a.phrase];
            let beat = run.rows.get(&a.row).map_or(0.0, |r| r.beat);
            let part = (o.parts.iter()).find(|p| (p.from..p.to).contains(&beat));
            let (speed, share) = match (part, o.lesson) {
                (Some(p), _) => (p.speed, p.what.usual_share()),
                (None, l) => (o.speed, l.map_or(1.0, |l| l.usual_share())),
            };
            let miss = lost_at(speed, self.limit * share);
            if self.limit.is_finite() && self.rng.chance(miss) {
                continue;
            }
            // Roughly normal.
            let n: f64 = (0..6).map(|_| self.rng.unit() - 0.5).sum::<f64>() * 1.41;
            let at = a.time + n * self.spread / 1000.0;
            // Stay there until that foot is needed again.
            let next = run
                .arrows
                .iter()
                .find(|b| b.time > a.end + 0.01 && b.foot.is_some() && b.foot == a.foot)
                .map_or(a.end + 0.6, |b| (b.time - 0.12).min(a.end + 1.5));
            self.planned.push((at, a.column, true));
            self.planned
                .push((next.max(a.end + 0.03).max(at + 0.04), a.column, false));
        }
        if let Some(r) = fresh.iter().map(|a| a.row).max() {
            self.row = r;
        }
        match (run.wanted(), self.found) {
            (Some(a), Some((b, since))) if a == b => {
                if t - since > 1.6 {
                    self.planned.push((t, a, true));
                    self.planned.push((t + 0.5, a, false));
                    self.found = None;
                }
            }
            (Some(a), _) if t >= 0.0 => self.found = Some((a, t)),
            _ => {}
        }
        let (mut now, later): (Vec<_>, Vec<_>) = self.planned.drain(..).partition(|p| p.0 <= t);
        self.planned = later;
        now.sort_by(|a, b| a.0.total_cmp(&b.0));
        now
    }

    /// The run started its clock again.
    pub fn restart(&mut self) {
        self.planned.clear();
        self.found = None;
    }
}

/// The foot that shows an arrow while they are being found.
fn finds(arrow: u8) -> Foot {
    if matches!(arrow, 0 | 1) {
        Foot::Left
    } else {
        Foot::Right
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_gameplay::training::fault;

    /// Plays a whole run; the longest gap between player's steps allowed is
    /// checked by the caller through the log.
    fn play(course: Course, mut robot: Robot, longest: f64) -> (Run, Vec<Cue>) {
        let mut run = Run::new(course, false, TimingWindows::default(), 8000, 3);
        let mut cues = Vec::new();
        let mut t = -LEAD_IN;
        while !run.over() {
            t += 1.0 / 30.0;
            for (at, c, down) in robot.due(&run, t) {
                if down {
                    run.press(c, at);
                } else {
                    run.release(c, at);
                }
            }
            run.update(t);
            cues.append(&mut run.cues);
            assert!(t < longest, "still going after {t:.0} s");
        }
        (run, cues)
    }

    fn said(cues: &[Cue], what: &str) -> bool {
        cues.iter().any(|c| matches!(c, Cue::Say(s) if s == what))
    }

    #[test]
    fn the_intro_from_start_to_end() {
        let robot = Robot::new(4.0, 20.0, 5);
        let (run, cues) = play(Course::Intro(Intro::new(false, 1)), robot, 500.0);
        assert!(cues.contains(&Cue::AllFound));
        assert!(said(&cues, "intro.welcome") && said(&cues, "intro.song"));
        // Someone who leaves their feet where they land isn't told to.
        assert!(!said(&cues, "intro.stay.help"));
        assert!(run.log.steps() > 100, "{}", run.log.steps());
        assert!(run.time > 120.0, "{}", run.time);
        // Songs too: every step possible from where the feet are.
        let mut feet: Option<Stance> = None;
        for l in &run.lives {
            let beat = 60.0 / l.phrase.bpm;
            for p in [&l.phrase.shown, &l.phrase.steps] {
                if p.steps.is_empty() {
                    continue;
                }
                let from = feet.unwrap_or_default();
                assert_eq!(fault(p, from, beat), None, "{}", l.phrase.title);
                feet = Some(dance(&mut p.clone(), from, beat).0);
            }
            feet = feet.map(|f| f.after(l.phrase.beats() * beat));
        }
        for w in run.lives.windows(2) {
            assert!(
                (w[0].end - w[1].start).abs() < 1e-3,
                "a hole after {:?} {}: {} {}",
                w[0].phrase.kind,
                w[0].phrase.title,
                w[0].end,
                w[1].start
            );
        }
        for (l, o) in run.lives.iter().zip(&run.log.phrases) {
            assert_eq!(o.due, o.total, "{}", l.phrase.title);
        }
    }

    #[test]
    fn the_assessment_finds_the_limit() {
        for limit in [3.0, 6.5] {
            let course = Course::Assess(Assess::new(Know::default(), 2));
            let (run, _) = play(course, Robot::new(limit, 25.0, 9), 400.0);
            let Course::Assess(a) = &run.course else {
                panic!("another course");
            };
            let k = a.know(&run.log);
            let off = (k.streams() / limit).log2().abs();
            assert!(off < 0.4, "{limit}: {}", k.streams());
            assert!(run.measured().contains(&Lesson::Streams) && k.mix.is_some());
        }
    }

    #[test]
    fn lessons_and_skipping() {
        let mut know = Know::default();
        for l in Lesson::ALL {
            know.limits.insert(l, (5.0 * l.usual_share(), 0.1));
        }
        let course = Course::Lessons(Auto::new(know, Some(Lesson::Jumps), 4));
        let (run, _) = play(course, Robot::new(5.0, 20.0, 1), 300.0);
        assert_eq!(run.finished().len(), 1);

        let mut run = Run::new(
            Course::Intro(Intro::new(true, 1)),
            true,
            TimingWindows::default(),
            8000,
            3,
        );
        assert!(run.take_stream().is_some());
        run.update(3.0);
        for n in 0..10 {
            run.skip();
            assert!(run.take_stream().is_some(), "{n}");
            run.update(0.5);
        }
        // Past every stage, at the song.
        assert!(matches!(run.lives[0].phrase.kind, PhraseKind::Song { .. }));
    }

    /// Plays `secs` seconds: the arrows are found properly, then `press` says
    /// what is pressed each thirtieth of a second.
    fn hammer(course: Course, secs: f64, mut press: impl FnMut(&Run, u32) -> Vec<u8>) -> Run {
        let mut run = Run::new(course, false, TimingWindows::ITG, 8000, 3);
        let mut robot = Robot::new(f64::INFINITY, 5.0, 1);
        let mut t = -LEAD_IN;
        for frame in 0.. {
            t += 1.0 / 30.0;
            if t > secs || run.over() {
                break;
            }
            let finding = run.at(t).is_some_and(|l| !l.left.is_empty());
            for (at, c, down) in robot.due(&run, t) {
                if finding && down {
                    run.press(c, at);
                    run.release(c, at);
                }
            }
            if !finding && t > 0.0 {
                for c in press(&run, frame) {
                    run.press(c, t);
                    run.release(c, t);
                }
            }
            run.update(t);
        }
        run
    }

    #[test]
    fn hammering_the_arrows_gets_nobody_further() {
        let mut rng = Rng::new(4);
        let any = |every: u32| {
            let mut rng = rng.clone();
            rng.unit();
            move |_: &Run, f: u32| {
                if f.is_multiple_of(every) {
                    vec![rng.below(4) as u8]
                } else {
                    vec![]
                }
            }
        };
        let intro = || Course::Intro(Intro::new(false, 1));
        for every in [3, 4, 5, 6] {
            let run = hammer(intro(), 240.0, any(every));
            let title = &run.at(run.time).unwrap().phrase.title;
            assert_eq!(title, "STEP ON THE BEAT", "every {every}");
            assert!(said(&run.cues, "mash") && run.cues.contains(&Cue::Mash));
            assert!(run.combo < 8 && run.know(&Know::default()).limits.is_empty());
        }
        // Only the arrow that is asked for, as fast as it goes, and all four
        // at once.
        let one = |_: &Run, f: u32| if f.is_multiple_of(4) { vec![0] } else { vec![] };
        let all = |_: &Run, f: u32| {
            if f.is_multiple_of(8) {
                vec![0, 1, 2, 3]
            } else {
                vec![]
            }
        };
        for run in [hammer(intro(), 200.0, one), hammer(intro(), 200.0, all)] {
            let title = &run.at(run.time).unwrap().phrase.title;
            assert_eq!(title, "STEP ON THE BEAT");
        }
        // It teaches the assessment and the lessons nothing either.
        let run = hammer(
            Course::Assess(Assess::new(Know::default(), 2)),
            120.0,
            any(4),
        );
        assert!(run.measured().is_empty(), "{:?}", run.measured());
        let mut know = Know::default();
        know.limits.insert(Lesson::Streams, (2.5, 0.2));
        let auto = Auto::new(know, Some(Lesson::Streams), 4);
        let run = hammer(Course::Lessons(auto), 120.0, any(4));
        assert!(run.measured().is_empty() && run.finished().is_empty());
        // Nor are the arrows found that way.
        let mut run = Run::new(intro(), false, TimingWindows::ITG, 8000, 3);
        for f in 0..1800u32 {
            let t = f64::from(f) / 30.0;
            if f.is_multiple_of(5) {
                run.press(rng.below(4) as u8, t);
            }
            run.update(t);
        }
        assert!(run.wanted().is_some() && said(&run.cues, "mash"));
    }

    #[test]
    fn holds_that_are_never_held_are_not_learned() {
        // Every step on time, and straight off again.
        let tap = |run: &Run, _: u32| -> Vec<u8> {
            let t = run.time + 1.0 / 30.0;
            let now = |a: &&Arrow| !a.shown && (0.0..1.0 / 30.0).contains(&(t - a.time));
            run.arrows.iter().filter(now).map(|a| a.column).collect()
        };
        let run = hammer(Course::Intro(Intro::new(false, 1)), 600.0, tap);
        assert!(run.over());
        assert_eq!(run.unfinished(), [("hold", "HOLDS")]);
        for moment in ["intro.later", "intro.again", "intro.unfinished"] {
            assert!(said(&run.cues, moment), "{moment}");
        }
        // Holding on, there is nothing to come back to.
        let robot = Robot::new(f64::INFINITY, 10.0, 5);
        let (run, _) = play(Course::Intro(Intro::new(false, 1)), robot, 500.0);
        assert!(run.unfinished().is_empty());
    }

    #[test]
    fn honest_beginners_are_not_taken_for_hammering() {
        // Every step twice, as a foot that bounces; and stamping along on the
        // beats between two steps.
        for (what, later) in [("bounces", 0.18), ("stamps", 0.55)] {
            let press = |run: &Run, _: u32| -> Vec<u8> {
                let t = run.time + 1.0 / 30.0;
                let at = |x: f64| (0.0..1.0 / 30.0).contains(&(t - x));
                let mine = || run.arrows.iter().filter(|a| !a.shown);
                let step = mine().find(|a| at(a.time));
                let more = mine()
                    .find(|a| at(a.time + later))
                    .filter(|a| !mine().any(|b| b.time > a.time && b.time < t + 0.4));
                step.or(more).map(|a| a.column).into_iter().collect()
            };
            let run = hammer(Course::Intro(Intro::new(false, 1)), 100.0, press);
            assert!(!run.cues.contains(&Cue::Mash), "{what}");
            assert!(!run.log.phrases.iter().any(|o| o.mashing()), "{what}");
            let title = &run.at(run.time).unwrap().phrase.title;
            assert_ne!(title, "STEP ON THE BEAT", "{what}");
        }
        // Way over their head, but trying.
        for limit in [0.8, 1.5, 3.0] {
            let robot = Robot::new(limit, 60.0, 5);
            let (run, cues) = play(Course::Intro(Intro::new(false, 1)), robot, 700.0);
            assert!(!cues.contains(&Cue::Mash), "{limit}");
            assert!(!run.log.phrases.iter().any(|o| o.mashing()), "{limit}");
        }
    }

    #[test]
    fn nobody_there() {
        let course = Course::Assess(Assess::new(Know::default(), 2));
        let mut run = Run::new(course, false, TimingWindows::default(), 8000, 3);
        let mut t = -LEAD_IN;
        while !run.is_idle() {
            t += 0.05;
            run.update(t);
            assert!(t < 60.0);
        }
        run.wake();
        assert!(!run.is_idle());
    }

    /// Presses while there is nothing to hit are answered, and change
    /// nothing but the count of presses.
    #[test]
    fn presses_before_the_first_step_are_answered_only() {
        let know = Know::default();
        let course = Course::Lessons(Auto::new(know, Some(Lesson::Timing), 1));
        let mut run = Run::new(course, false, TimingWindows::ITG, 8000, 3);
        let answers = |run: &mut Run| -> Vec<Cue> {
            let cues = std::mem::take(&mut run.cues);
            let is = |c: &Cue| matches!(c, Cue::Uncounted(..));
            cues.into_iter().filter(is).collect()
        };
        // Before the music: no beat to be timed by.
        run.update(-1.0);
        run.press(2, -1.0);
        run.release(2, -0.9);
        assert_eq!(answers(&mut run), [Cue::Uncounted(2, None)]);
        // The lesson begins with steps to watch: timed by those.
        let first = run.arrows.iter().find(|a| !a.shown).unwrap().time;
        let shown = run.arrows.iter().find(|a| a.shown).cloned().unwrap();
        assert!(shown.time < first - 1.0, "{} {first}", shown.time);
        run.update(shown.time);
        run.press(shown.column, shown.time + 0.02);
        let got = answers(&mut run);
        let [Cue::Uncounted(c, Some(off))] = got[..] else {
            panic!("{got:?}");
        };
        assert_eq!(c, shown.column);
        assert!((off - 0.02).abs() < 1e-6, "{off}");
        assert_eq!((run.log.steps(), run.combo), (0, 0));
        assert!(run.log.phrases.iter().all(|o| o.offsets.is_empty()));
        // The first step counts and isn't answered in grey; one more press
        // among the steps isn't either.
        let a = run.arrows.iter().find(|a| !a.shown).cloned().unwrap();
        let mut t = shown.time;
        while t < a.time - 0.05 {
            run.update(t);
            t += 1.0 / 30.0;
        }
        run.cues.clear();
        run.press(a.column, a.time);
        run.press((a.column + 1) % 4, a.time + 0.01);
        assert_eq!(answers(&mut run), []);
    }

    /// With no steps around at all, the music's beat is what there is.
    #[test]
    fn with_no_steps_around_the_beat_times_a_press() {
        let course = Course::Intro(Intro::new(false, 1));
        let mut run = Run::new(course, false, TimingWindows::ITG, 8000, 3);
        let beat = 60.0 / run.segments[0].bpm;
        assert!(run.arrows.iter().all(|a| a.time > beat + 1.0));
        run.update(beat);
        run.cues.clear();
        run.press(0, beat + 0.05);
        let [Cue::Uncounted(0, Some(off))] = run.cues[..] else {
            panic!("{:?}", run.cues);
        };
        assert!((off - 0.05).abs() < 1e-6, "{off}");
    }

    /// On the way back to a pause the grey steps are timed, not judged.
    #[test]
    fn grey_steps_are_timed_but_not_judged() {
        let know = Know::default();
        let course = Course::Lessons(Auto::new(know, Some(Lesson::Timing), 1));
        let mut run = Run::new(course, false, TimingWindows::ITG, 8000, 3);
        let first = run.arrows.iter().find(|a| !a.shown).cloned().unwrap();
        let mut t = -LEAD_IN;
        while t < first.time + 1.0 {
            t += 1.0 / 30.0;
            run.update(t);
        }
        let before = (run.log.phrases.clone(), run.combo, run.form);
        run.rewind().expect("it was stepping");
        run.update(first.time);
        run.cues.clear();
        run.press(first.column, first.time + 0.03);
        let [Cue::Uncounted(c, Some(off))] = run.cues[..] else {
            panic!("{:?}", run.cues);
        };
        assert_eq!(c, first.column);
        assert!((off - 0.03).abs() < 1e-6, "{off}");
        assert_eq!(before, (run.log.phrases.clone(), run.combo, run.form));
    }
}
