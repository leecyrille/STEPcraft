//! What comes next: the Intro and the lessons (the Assessment is in
//! [`assess`](super::assess)).
//!
//! The game asks [`Plan::next`] a few seconds before the current phrase
//! ends, with the log so far (the current phrase about half judged), and
//! plays what comes back straight after it. Phrases and [`Log::phrases`]
//! go one to one, talk and all.

use std::collections::{btree_map::Entry, BTreeMap};

use super::assess::{often, USUAL_MIX};
use super::footwork::fault;
use super::pattern::{tempo_for, GRIDS, TEMPO};
use super::{Belief, Foot, Lesson, Log, Outcome, Part, Pattern, Rng, Stance, Step};
use crate::moments::level_of_load;

/// What the music does under a phrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Calm,
    Groove,
    Build,
    Drop,
    Break,
    Outro,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PhraseKind {
    /// Words only.
    Talk,
    /// Press these arrows, in order, with no hurry: the phrase lasts until
    /// it is done.
    Try(Vec<u8>),
    /// The first half is shown by the feet on the pad, the second half is
    /// the player's.
    Show,
    Drill,
    /// The last test of a lesson.
    Boss,
    /// Steps made from the music's own notes.
    Song {
        min_gap: f64,
        holds: bool,
        jumps: bool,
    },
    /// The run is over; the game shows how it went.
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Phrase {
    pub kind: PhraseKind,
    pub lesson: Option<Lesson>,
    pub bars: u32,
    pub bpm: f64,
    pub section: Section,
    /// The player's steps, beats from the start of the phrase.
    pub steps: Pattern,
    /// Steps the feet show first.
    pub shown: Pattern,
    /// Until this beat the feet show how *not* to do it: back to the middle
    /// after every step.
    pub wrong_until: f64,
    /// Steps a second.
    pub speed: f64,
    /// What each stretch of it measures (the Assessment).
    pub parts: Vec<Part>,
    /// The coach's moments, best first (it may leave some out).
    pub say: Vec<String>,
    pub title: String,
    pub text: String,
    /// How far the lesson (or stage) has come, 0-1: the music fills out and
    /// lifts with it.
    pub stage: f64,
    /// Something new to shake things up: the music changes with it.
    pub shake: bool,
    /// The player just got past what they were stuck on, or beat their best.
    pub through: bool,
}

impl Phrase {
    pub(super) fn new(kind: PhraseKind, bars: u32, bpm: f64, section: Section) -> Self {
        Phrase {
            kind,
            lesson: None,
            bars,
            bpm,
            section,
            steps: Pattern::default(),
            shown: Pattern::default(),
            wrong_until: 0.0,
            speed: 0.0,
            parts: Vec::new(),
            say: Vec::new(),
            title: String::new(),
            text: String::new(),
            stage: 0.0,
            shake: false,
            through: false,
        }
    }

    pub(super) fn say(mut self, m: impl Into<String>) -> Self {
        self.say.push(m.into());
        self
    }

    pub(super) fn words(mut self, title: impl Into<String>, text: impl Into<String>) -> Self {
        self.title = title.into();
        self.text = text.into();
        self
    }

    pub fn beats(&self) -> f64 {
        f64::from(self.bars) * 4.0
    }

    /// The log entry it starts with.
    pub fn outcome(&self) -> Outcome {
        Outcome {
            lesson: self.lesson,
            speed: self.speed,
            total: self.steps.steps.len() as u32,
            parts: self.parts.clone(),
            ..Default::default()
        }
    }
}

/// Decides the phrases of a run.
pub trait Plan {
    fn next(&mut self, log: &Log) -> Phrase;
    /// Leave out the rest of what is being taught now.
    fn skip(&mut self);
    /// How far along the run is, 0-1.
    fn progress(&self) -> f32;
}

// ---- Intro ------------------------------------------------------------------

struct Stage {
    id: &'static str,
    title: &'static str,
    text: &'static str,
    /// Steps per beat, one phrase after the other.
    ladder: &'static [f64],
}

const STAGES: [Stage; 8] = [
    Stage {
        id: "beat",
        title: "STEP ON THE BEAT",
        text: "Step when the arrow fills its outline",
        ladder: &[0.5],
    },
    Stage {
        id: "sides",
        title: "LEFT AND RIGHT",
        text: "One foot for each side",
        ladder: &[0.5, 1.0],
    },
    Stage {
        id: "four",
        title: "ALL FOUR",
        text: "Front and back join in",
        ladder: &[0.5],
    },
    Stage {
        id: "stay",
        title: "STAY WHERE YOU LAND",
        text: "Leave your foot on the arrow until it's needed again",
        ladder: &[0.5, 1.0],
    },
    Stage {
        id: "alternate",
        title: "ONE FOOT, THEN THE OTHER",
        text: "Small steps: toes for the front arrow, heel for the back",
        ladder: &[1.0],
    },
    Stage {
        id: "jump",
        title: "JUMPS",
        text: "Two arrows at once: land on both together",
        ladder: &[0.5],
    },
    Stage {
        id: "hold",
        title: "HOLDS",
        text: "Stay on the long ones until the tail runs out",
        ladder: &[0.5, 1.0],
    },
    Stage {
        id: "double_time",
        title: "TWICE AS FAST",
        text: "Two steps in the time of one",
        // The step up to half beats is where many get stuck: one quick
        // pair a bar, then two, then a run.
        ladder: &[2.0, 2.0, 2.0],
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IntroAt {
    Welcome,
    Try,
    Read,
    /// Stage, and where in it.
    Show(usize),
    Drill(usize, usize),
    Song(u32),
    Done,
    End,
}

/// The Intro: from standing on the pad to a first whole song.
pub struct Intro {
    at: IntroAt,
    keys: bool,
    bpm: f64,
    rng: Rng,
    /// Log entries of the stage being taught.
    from: usize,
    helped: bool,
    /// Stages passed without a slip, in a row.
    easy: u32,
    song_from: usize,
    /// Changed things up in this stage, and the phrase after that.
    shaken: bool,
    /// It was hard going in this stage.
    stuck: bool,
    /// Phrases of this stage spent hammering the arrows.
    mashed: u32,
    /// Stages set aside, not learned yet, in order.
    open: Vec<usize>,
    /// Stages gone back to (each once), and whether it is at one now.
    returned: Vec<usize>,
    back: bool,
    /// What to say to someone who isn't on a dance pad.
    aside: Option<&'static str>,
}

/// Stages it goes back to at most, the first ones first: everything after
/// them builds on those, and nobody should be kept from their song.
const RETURNS: usize = 3;
/// Tries when it goes back to a stage.
const RETRIES: usize = 4;
/// Share of the holds to keep to its end before holds are learned.
const HOLDS_KEPT: f64 = 0.7;

const SONG_PHRASES: u32 = 5;
const INTRO_BPM: (f64, f64) = (92.0, 126.0);

impl Intro {
    pub fn new(keys: bool, seed: u64) -> Self {
        Intro {
            at: IntroAt::Welcome,
            keys,
            bpm: 104.0,
            rng: Rng::new(seed),
            from: 0,
            helped: false,
            easy: 0,
            song_from: 0,
            shaken: false,
            stuck: false,
            mashed: 0,
            open: Vec::new(),
            returned: Vec::new(),
            back: false,
            aside: keys.then_some("intro.keys"),
        }
    }

    /// For a gamepad: like the pad, with a word about its buttons.
    pub fn on_gamepad(mut self) -> Self {
        self.aside = Some("intro.gamepad");
        self
    }

    /// The parts not learned yet: id and title.
    pub fn unfinished(&self) -> Vec<(&'static str, &'static str)> {
        let of = |k: &usize| (STAGES[*k].id, STAGES[*k].title);
        self.open.iter().map(of).collect()
    }

    /// The titles of parts by id, as [`unfinished`](Self::unfinished) gives
    /// them.
    pub fn titles(ids: &[String]) -> Vec<&'static str> {
        let all = STAGES.iter();
        all.filter(|s| ids.iter().any(|i| i == s.id))
            .map(|s| s.title)
            .collect()
    }

    fn is_open(&self, id: &str) -> bool {
        self.open.iter().any(|k| STAGES[*k].id == id)
    }

    /// Another take on a stage that didn't work the first time: less at once.
    fn easier(stage: usize) -> Option<Pattern> {
        // Beat, arrows, beats held; so many bars of it, then again.
        type Row = (f64, &'static [u8], f64);
        let (bars, rows): (f64, &'static [Row]) = match STAGES[stage].id {
            // One side twice, then the other.
            "sides" => (
                2.0,
                &[
                    (0.0, &[0], 0.0),
                    (2.0, &[0], 0.0),
                    (4.0, &[3], 0.0),
                    (6.0, &[3], 0.0),
                ],
            ),
            // Every arrow twice.
            "four" => (
                4.0,
                &[
                    (0.0, &[0], 0.0),
                    (2.0, &[0], 0.0),
                    (4.0, &[2], 0.0),
                    (6.0, &[2], 0.0),
                    (8.0, &[1], 0.0),
                    (10.0, &[1], 0.0),
                    (12.0, &[3], 0.0),
                    (14.0, &[3], 0.0),
                ],
            ),
            // Always the same jump.
            "jump" => (1.0, &[(0.0, &[0, 3], 0.0)]),
            // Only the hold: nothing for the other foot meanwhile.
            "hold" => (2.0, &[(0.0, &[0], 3.0), (4.0, &[3], 3.0)]),
            // One quick step between two slow ones, from side to side.
            "double_time" => (
                2.0,
                &[
                    (0.0, &[0], 0.0),
                    (0.5, &[3], 0.0),
                    (2.0, &[0], 0.0),
                    (4.0, &[3], 0.0),
                    (4.5, &[0], 0.0),
                    (6.0, &[3], 0.0),
                ],
            ),
            _ => return None,
        };
        let side = |a: u8| if a < 2 { Foot::Left } else { Foot::Right };
        let step = |&(beat, arrows, hold): &Row| Step {
            beat,
            // Left and back with the left foot, front and right with the other.
            arrows: arrows.iter().map(|a| (*a, side(*a))).collect(),
            hold,
            quick: true,
        };
        let one = Pattern {
            steps: rows.iter().map(step).collect(),
            ..Pattern::default()
        };
        let mut p = one.clone();
        for i in 1..(4.0 / bars) as usize {
            p = p.and(one.moved(4.0 * bars * i as f64));
        }
        Some(p)
    }

    fn pattern(
        &mut self,
        stage: usize,
        rung: usize,
        beats: f64,
        grid: f64,
        feet: Stance,
    ) -> Pattern {
        let from = 0.0;
        if self.back {
            if let Some(mut p) = Self::easier(stage) {
                p.steps.retain(|s| s.beat < beats - 1e-6);
                return p;
            }
        }
        let one = |arrows: &[(u8, Foot)]| {
            let mut p = Pattern::default();
            let n = (beats * grid).round() as usize;
            for i in 0..n {
                p.steps.push(Step {
                    beat: from + i as f64 / grid,
                    arrows: vec![arrows[i % arrows.len()]],
                    hold: 0.0,
                    quick: true,
                });
            }
            p
        };
        let (l, r) = (Foot::Left, Foot::Right);
        let rng = &mut self.rng;
        match STAGES[stage].id {
            "beat" => one(&[(0, l)]),
            "sides" => one(&[(0, l), (3, r)]),
            // Front and back with either foot.
            "four" => one(&[
                (0, l),
                (2, r),
                (1, l),
                (3, r),
                (2, l),
                (1, r),
                (0, l),
                (3, r),
            ]),
            "jump" => Pattern::drill(Lesson::Jumps, from, beats, grid, 0.0, feet, rng),
            "hold" => Pattern::drill(Lesson::Holds, from, beats, grid.max(1.0), 0.0, feet, rng),
            "double_time" => {
                let mut p = Pattern::drill(Lesson::Streams, from, beats, grid, 0.0, feet, rng);
                p.steps.retain(|s| {
                    let half = ((s.beat - from) * 2.0).round() as i64 % 8;
                    match rung {
                        // One and-two, three.
                        0 => [0, 1, 4].contains(&half),
                        1 => [0, 1, 4, 5].contains(&half),
                        _ => half <= 4,
                    }
                });
                // One foot after the other still.
                p.walk_again(feet, rng);
                p
            }
            _ => Pattern::drill(Lesson::Streams, from, beats, grid, 0.0, feet, rng),
        }
    }

    fn show(&mut self, k: usize, help: bool, feet: Stance) -> Phrase {
        let s = &STAGES[k];
        let grid = s.ladder[0];
        let bpm = self.bpm;
        let mut p = Phrase::new(PhraseKind::Show, 4, bpm, Section::Groove);
        // Seen and done are the same steps.
        let a = twice(feet, 8.0, 60.0 / bpm, |feet| {
            self.pattern(k, 0, 8.0, grid, feet)
        });
        p.steps = a.moved(8.0);
        p.shown = a;
        p.speed = grid * bpm / 60.0;
        if s.id == "stay" {
            p.wrong_until = 4.0;
        }
        let m = if help { ".help" } else { "" };
        p.say(format!("intro.{}{m}", s.id)).words(s.title, s.text)
    }

    fn drill(&mut self, k: usize, rung: usize, feet: Stance) -> Phrase {
        let s = &STAGES[k];
        let grid = s.ladder[rung.min(s.ladder.len() - 1)];
        let mut p = Phrase::new(PhraseKind::Drill, 4, self.bpm, Section::Groove);
        p.stage = (rung + 1) as f64 / s.ladder.len() as f64;
        p.steps = self.pattern(k, rung, 16.0, grid, feet);
        p.speed = grid * self.bpm / 60.0;
        p.words(s.title, s.text)
    }

    fn enter(&mut self, k: usize, log: &Log) -> Phrase {
        self.helped = false;
        self.shaken = false;
        self.stuck = false;
        self.mashed = 0;
        self.from = log.phrases.len();
        self.at = IntroAt::Show(k);
        self.show(k, self.back, log.feet)
    }

    /// On from stage `k`: to the next one, then back to those that weren't
    /// learned, then to the song.
    fn on_from(&mut self, k: usize, learned: bool, log: &Log) -> Phrase {
        let was_back = self.back;
        if learned {
            self.open.retain(|x| *x != k);
        } else if !self.open.contains(&k) {
            self.open.push(k);
        }
        if !self.back && k + 1 < STAGES.len() {
            let mut p = self.enter(k + 1, log);
            if !learned {
                p.say.insert(0, "intro.later".into());
            }
            return p;
        }
        self.back = true;
        let again = (self.open.iter().copied())
            .find(|x| self.returned.len() < RETURNS && !self.returned.contains(x));
        let mut p = match again {
            Some(j) => {
                self.returned.push(j);
                self.easy = 0;
                self.bpm = (self.bpm - 10.0).max(INTRO_BPM.0);
                let mut p = self.enter(j, log);
                p.say.insert(0, "intro.again".into());
                p
            }
            None => {
                self.back = false;
                self.at = IntroAt::Song(0);
                self.song_from = log.phrases.len();
                self.song(0).say("intro.song")
            }
        };
        if was_back && learned {
            p.say.insert(0, "intro.got_it".into());
        }
        p
    }

    fn song(&mut self, n: u32) -> Phrase {
        let section = match n {
            0 => Section::Calm,
            1 => Section::Groove,
            2 => Section::Build,
            n if n + 1 < SONG_PHRASES => Section::Drop,
            _ => Section::Drop,
        };
        let min_gap = match (n, self.easy) {
            (0, _) => 2.0,
            (_, e) if e >= 3 && n >= 3 && !self.is_open("double_time") => 0.5,
            _ => 1.0,
        };
        let kind = PhraseKind::Song {
            min_gap,
            // Only what they know.
            holds: n >= 1 && !self.is_open("hold"),
            jumps: n >= 2 && !self.is_open("jump"),
        };
        let mut p = Phrase::new(kind, 4, self.bpm, section);
        p.speed = self.bpm / 60.0 / min_gap;
        p.words("YOUR FIRST SONG", "Everything you've learned")
    }

    /// Stuck on a stage: something else for a moment. One easy arrow at a
    /// time over the biggest music there is, slower, and then back to it.
    fn shake(&mut self) -> Phrase {
        self.shaken = true;
        self.stuck = true;
        self.easy = 0;
        self.bpm = (self.bpm - 8.0).max(INTRO_BPM.0);
        let mut p = Phrase::new(PhraseKind::Drill, 4, self.bpm, Section::Drop);
        let (l, r) = (Foot::Left, Foot::Right);
        // Two of one, two of the other: nothing to read, only the beat.
        let of = [(0, l), (0, l), (3, r), (3, r)];
        for i in 0..8 {
            p.steps.steps.push(Step {
                beat: i as f64 * 2.0,
                arrows: vec![of[i % 4]],
                hold: 0.0,
                quick: true,
            });
        }
        p.speed = 0.5 * self.bpm / 60.0;
        p.shake = true;
        p.say("struggle")
            .words("JUST THE BEAT", "Forget the rest: two left, two right")
    }

    /// How the stage is going: its last two phrases together. Holds that are
    /// let go count for more than the steps on them.
    fn going(&self, k: usize, log: &Log) -> Option<(f64, f64)> {
        let recent: Vec<&Outcome> = log.phrases[self.from.min(log.phrases.len())..]
            .iter()
            .rev()
            .filter(|o| !o.mashing())
            .take(2)
            .collect();
        let due: u32 = recent.iter().map(|o| o.due).sum();
        (due >= 3).then(|| {
            let share = |f: fn(&Outcome) -> f64| {
                recent.iter().map(|o| f(o) * f64::from(o.due)).sum::<f64>() / f64::from(due)
            };
            let mut clean = share(Outcome::clean);
            let holds: u32 = recent.iter().map(|o| o.holds).sum();
            if STAGES[k].id == "hold" && holds > 0 {
                let dropped: u32 = recent.iter().map(|o| o.holds_dropped).sum();
                let kept = 1.0 - f64::from(dropped) / f64::from(holds);
                if kept < HOLDS_KEPT {
                    clean = clean.min(kept);
                }
            }
            (clean, share(Outcome::sharp))
        })
    }
}

impl Plan for Intro {
    fn next(&mut self, log: &Log) -> Phrase {
        match self.at {
            IntroAt::Welcome => {
                self.at = IntroAt::Try;
                // Short: people want to step, not to wait.
                Phrase::new(PhraseKind::Talk, 2, self.bpm, Section::Calm)
                    .say("intro.welcome")
                    .words("WELCOME", "Four arrows, one beat")
            }
            IntroAt::Try => {
                self.at = IntroAt::Read;
                let mut p = Phrase::new(
                    PhraseKind::Try(vec![0, 3, 2, 1]),
                    4,
                    self.bpm,
                    Section::Calm,
                )
                .say("intro.stand")
                .words(
                    "MEET THE ARROWS",
                    "Stand in the middle, a foot on either side",
                );
                p.say.splice(0..0, self.aside.map(String::from));
                p
            }
            IntroAt::Read => {
                let mut p = self.enter(0, log);
                p.say.insert(0, "intro.read".into());
                p
            }
            IntroAt::Show(k) => {
                self.at = IntroAt::Drill(k, 0);
                self.drill(k, 0, log.feet)
            }
            IntroAt::Drill(k, rung) => {
                // Hammering the arrows doesn't get anyone further. It asks
                // for the same again, and shows it again now and then.
                let skipped = self.from == usize::MAX;
                if !skipped && log.last().is_some_and(Outcome::mashing) {
                    self.mashed += 1;
                    if self.mashed.is_multiple_of(3) {
                        self.at = IntroAt::Show(k);
                        return self.show(k, true, log.feet);
                    }
                    return self.drill(k, rung, log.feet).say("mash");
                }
                let (clean, sharp) = self.going(k, log).unwrap_or((0.8, 0.0));
                let tried = log.phrases[self.from.min(log.phrases.len())..]
                    .iter()
                    .filter(|o| !o.mashing())
                    .count();
                // Back at it: a few tries at an easier take, then the song.
                if self.back {
                    let learned = !skipped && clean >= 0.78;
                    if !skipped && !learned && tried < RETRIES {
                        return self.drill(k, 0, log.feet);
                    }
                    let mut p = self.on_from(k, learned, log);
                    p.through = learned;
                    return p;
                }
                // Going back to the middle between steps: shown once more
                // how it's done, whatever was hit.
                let returns = STAGES[k].id == "stay"
                    && !self.keys
                    && log.phrases[self.from.min(log.phrases.len())..]
                        .iter()
                        .any(Outcome::returns);
                if returns && !self.helped {
                    self.helped = true;
                    self.at = IntroAt::Show(k);
                    return self.show(k, true, log.feet);
                }
                if clean < 0.6 && !self.helped && tried < 5 {
                    self.helped = true;
                    self.easy = 0;
                    self.bpm = (self.bpm - 6.0).max(INTRO_BPM.0);
                    self.at = IntroAt::Show(k);
                    return self.show(k, true, log.feet);
                }
                if clean < 0.7 && !self.shaken && tried >= 3 {
                    return self.shake();
                }
                if clean < 0.78 && self.shaken && tried < 6 {
                    // Back to it, as slow as it goes.
                    self.stuck = true;
                    return self.drill(k, 0, log.feet);
                }
                // Never stuck: after a few tries something else comes.
                if clean < 0.78 && tried < 4 {
                    self.stuck = true;
                    return self.drill(k, rung, log.feet).say("struggle");
                }
                let last = rung + 1 >= STAGES[k].ladder.len();
                if clean >= 0.95 && sharp >= 0.5 {
                    self.easy += 1;
                    self.bpm = (self.bpm + 5.0).min(INTRO_BPM.1);
                } else if clean >= 0.78 {
                    self.bpm = (self.bpm + 2.0).min(INTRO_BPM.1);
                }
                let through = self.stuck && clean >= 0.78;
                self.stuck = false;
                if !last && clean >= 0.78 {
                    self.at = IntroAt::Drill(k, rung + 1);
                    let mut p = self.drill(k, rung + 1, log.feet).say("praise.good");
                    p.through = through;
                    return p;
                }
                // Not learned: set aside for now, and back to it later.
                let mut p = self.on_from(k, clean >= 0.78, log);
                p.through = through;
                p
            }
            IntroAt::Song(n) if n + 1 < SONG_PHRASES => {
                self.at = IntroAt::Song(n + 1);
                self.song(n + 1)
            }
            IntroAt::Song(_) => {
                self.at = IntroAt::Done;
                let song = &log.phrases[self.song_from.min(log.phrases.len())..];
                let due: u32 = song.iter().map(|o| o.due).sum();
                let lost: u32 = song.iter().map(|o| o.lost).sum();
                let hit = 1.0 - f64::from(lost) / f64::from(due.max(1));
                let how = match hit {
                    h if h >= 0.9 => "great",
                    h if h >= 0.7 => "good",
                    _ => "ok",
                };
                Phrase::new(PhraseKind::Talk, 4, self.bpm, Section::Outro)
                    .say(format!("intro.done.{how}"))
                    .words(
                        "THAT'S A SONG",
                        format!("{:.0}% of the steps hit", hit * 100.0),
                    )
            }
            IntroAt::Done | IntroAt::End => {
                self.at = IntroAt::End;
                let say = if self.open.is_empty() {
                    "intro.next"
                } else {
                    "intro.unfinished"
                };
                Phrase::new(PhraseKind::End, 4, self.bpm, Section::Outro).say(say)
            }
        }
    }

    fn skip(&mut self) {
        self.at = match self.at {
            IntroAt::Welcome | IntroAt::Try => IntroAt::Read,
            IntroAt::Show(k) | IntroAt::Drill(k, _) => {
                // Straight past: as if every rung was done.
                self.from = usize::MAX;
                self.helped = true;
                IntroAt::Drill(k, usize::MAX - 1)
            }
            other => other,
        };
    }

    fn progress(&self) -> f32 {
        let n = STAGES.len() as f32 + 3.0;
        if let (true, IntroAt::Show(_) | IntroAt::Drill(..)) = (self.back, self.at) {
            return (n - 2.0 - 0.5 / self.returned.len().max(1) as f32) / n;
        }
        match self.at {
            IntroAt::Welcome => 0.0,
            IntroAt::Try => 0.3 / n,
            IntroAt::Read => 1.0 / n,
            IntroAt::Show(k) => (k as f32 + 1.0) / n,
            IntroAt::Drill(k, _) => (k as f32 + 1.5) / n,
            IntroAt::Song(k) => (n - 2.0 + 2.0 * k as f32 / SONG_PHRASES as f32) / n,
            IntroAt::Done | IntroAt::End => 1.0,
        }
    }
}

// ---- What is known of a player ------------------------------------------------

/// Speed limits by lesson, from songs, the assessment and lessons.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Know {
    /// Limit (steps a second), how unsure (doublings), and lessons done.
    pub limits: BTreeMap<Lesson, (f64, f64)>,
    /// How far the hits spread (ms).
    pub spread_ms: Option<f64>,
    /// Lessons done lately, newest last.
    pub recent: Vec<Lesson>,
    /// The fastest that went well per lesson, ever.
    pub best: BTreeMap<Lesson, f64>,
    /// How often quick groups may come: steps a second, the breaks between
    /// them included, and how unsure. `limits` says how close their steps are.
    pub often: BTreeMap<Lesson, (f64, f64)>,
    /// The share of the limits that is left when everything is mixed.
    pub mix: Option<f64>,
    /// The stream limit to go by while none was measured: from the
    /// [`Level`] a Guest picked, then corrected by what they do.
    pub said: Option<(f64, f64)>,
    pub keys: bool,
}

/// What a Guest says of themselves before a lesson, for lack of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Beginner,
    Intermediate,
    Advanced,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Beginner, Level::Intermediate, Level::Advanced];

    pub fn name(self) -> &'static str {
        match self {
            Level::Beginner => "Beginner",
            Level::Intermediate => "Intermediate",
            Level::Advanced => "Advanced",
        }
    }

    /// The stream limit it stands for and how unsure that is, as in
    /// [`Know::said`]: about song levels 3, 7 and 10.
    pub fn streams(self, keys: bool) -> (f64, f64) {
        let (pad, sd) = match self {
            Level::Beginner => (2.0, 0.4),
            Level::Intermediate => (3.8, 0.5),
            Level::Advanced => (7.0, 0.4),
        };
        // Fingers are quicker by as much as in `usual`.
        let more = if keys {
            usual(true).0 / usual(false).0
        } else {
            1.0
        };
        (pad * more, sd)
    }
}

/// Two estimates of the same speed: the surer one counts more.
pub fn together(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let (wa, wb) = (a.1.powi(-2), b.1.powi(-2));
    (
        ((a.0.log2() * wa + b.0.log2() * wb) / (wa + wb)).exp2(),
        (wa + wb).powf(-0.5),
    )
}

/// A first guess at the stream limit.
fn usual(keys: bool) -> (f64, f64) {
    if keys {
        (6.0, 0.8)
    } else {
        (3.8, 0.8)
    }
}

impl Know {
    /// Where to start with `lesson`: what is known, else what is usual next
    /// to the player's streams.
    pub fn belief(&self, lesson: Lesson) -> Belief {
        if let Some((limit, sd)) = self.limits.get(&lesson) {
            // People change from day to day.
            return Belief::around(*limit, sd.hypot(0.12));
        }
        let (streams, sd) = self
            .limits
            .get(&Lesson::Streams)
            .copied()
            .or(self.said)
            .unwrap_or_else(|| usual(self.keys));
        Belief::around(streams * lesson.usual_share(), sd.hypot(0.3))
    }

    pub fn streams(&self) -> f64 {
        self.belief(Lesson::Streams).limit()
    }

    /// Enough to suggest lessons without an assessment.
    pub fn enough(&self) -> bool {
        self.limits
            .get(&Lesson::Streams)
            .is_some_and(|l| l.1 < 0.35)
            && self.limits.values().filter(|l| l.1 < 0.45).count() >= 3
    }

    /// How far `lesson` lags the player's streams, in doublings (positive:
    /// a weakness).
    pub fn behind(&self, lesson: Lesson) -> Option<f64> {
        if lesson == Lesson::Timing {
            // 25 ms is good; every doubling from there counts half.
            return self.spread_ms.map(|s| 0.5 * (s / 25.0).log2());
        }
        let (limit, _) = self.limits.get(&lesson)?;
        let (streams, _) = self.limits.get(&Lesson::Streams)?;
        Some((streams * lesson.usual_share() / limit).log2())
    }

    /// What helps most next: the weakest thing worth training, new things
    /// before known ones, not the same one again.
    pub fn suggest(&self, skip: &[Lesson]) -> Vec<Lesson> {
        let streams = self.streams();
        let mut all: Vec<(f64, Lesson)> = Lesson::ALL
            .into_iter()
            .filter(|l| l.from_speed() <= streams && !skip.contains(l))
            // Nothing to dodge with on a keyboard.
            .filter(|l| !(self.keys && matches!(l, Lesson::Bombs | Lesson::Crossovers)))
            .map(|l| {
                let behind = self.behind(l).unwrap_or(0.1);
                let ago = self.recent.iter().rev().position(|r| *r == l);
                let again = ago.map_or(0.0, |k| 0.6 / (1.0 + k as f64));
                // Streams carry everything else.
                let core = if l == Lesson::Streams { 0.15 } else { 0.0 };
                // With only a level to go by, what is new at that level
                // comes before the basics.
                let fits = match self.said {
                    Some(_) if !self.limits.contains_key(&l) => 0.03 * l.from_speed(),
                    _ => 0.0,
                };
                (behind + core + fits - again, l)
            })
            .collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.into_iter().map(|(_, l)| l).collect()
    }

    /// The chart level where streams at the limit sit, everything else
    /// pulling it a little.
    pub fn level(&self) -> f64 {
        let streams = self.streams();
        let (mut sum, mut n) = (streams.log2() * 3.0, 3.0);
        for l in [
            Lesson::Jumps,
            Lesson::Doubles,
            Lesson::Triples,
            Lesson::Repeats,
            Lesson::Bursts,
            Lesson::Crossovers,
        ] {
            // How often the groups come makes a song hard, more than how
            // close their steps are (Lee, Dec 26).
            if let Some((limit, _)) = self.often.get(&l) {
                sum += (limit / often(l).usual_share()).log2();
                n += 1.0;
            } else if let Some((limit, _)) = self.limits.get(&l) {
                sum += (limit / l.usual_share()).log2();
                n += 1.0;
            }
        }
        // Songs mix everything: what that costs this player more or less than
        // others counts as much as the streams.
        if let Some(mix) = self.mix {
            sum += (streams * mix / USUAL_MIX.0).log2() * 3.0;
            n += 3.0;
        }
        level_of_load((sum / n).exp2(), 4).clamp(1.0, 20.0)
    }

    /// The level of songs that `lesson` is good for now, `None` while it
    /// was never measured.
    pub fn reaches(&self, lesson: Lesson) -> Option<f64> {
        let level = if lesson == Lesson::Timing {
            // 100 ms is all over the place, 25 is good, 12 is as good as it
            // gets.
            1.0 + 4.7 * (100.0 / self.spread_ms?.max(5.0)).log2()
        } else {
            let close = self.limits.get(&lesson)?.0 / lesson.usual_share();
            // Quick groups by both their limits.
            let load = self.often.get(&lesson).map_or(close, |o| {
                (close * o.0 / often(lesson).usual_share()).sqrt()
            });
            level_of_load(load, 4)
        };
        Some(level.clamp(1.0, 20.0))
    }

    /// Takes in what a run showed.
    pub fn learn(&mut self, log: &Log) {
        let mut measured = Vec::new();
        for lesson in Lesson::ALL {
            let of: Vec<&Outcome> = log
                .phrases
                .iter()
                .filter(|o| o.lesson == Some(lesson) && o.parts.is_empty() && o.counts())
                .collect();
            if of.iter().map(|o| o.quick).sum::<u32>() < 12 {
                continue;
            }
            let b = seen(self.belief(lesson), &of);
            self.limits.insert(lesson, (b.limit(), b.sd()));
            measured.push(lesson);
        }
        // Each thing done says something about the level that was picked.
        if let Some(mut said) = self.said {
            for l in measured {
                let (limit, sd) = self.limits[&l];
                said = together(said, (limit / l.usual_share(), sd.hypot(0.3)));
            }
            self.said = Some(said);
        }
        // After the Intro alone, the fastest that went well says roughly
        // where the player is.
        if let Entry::Vacant(streams) = self.limits.entry(Lesson::Streams) {
            let best = log
                .phrases
                .iter()
                .filter(|o| o.lesson.is_none() && o.due >= 6 && o.counts() && o.clean() >= 0.85)
                .map(|o| o.speed)
                .fold(0.0, f64::max);
            if best > 0.0 {
                streams.insert((best * 1.2, 0.5));
            }
        }
        self.learn_spread(log);
    }

    /// How far the hits spread.
    pub(super) fn learn_spread(&mut self, log: &Log) {
        let mut spreads: Vec<f64> = log
            .phrases
            .iter()
            .filter(|o| o.counts())
            .filter_map(Outcome::spread)
            .collect();
        if spreads.len() >= 3 {
            spreads.sort_by(f64::total_cmp);
            let s = spreads[spreads.len() / 2];
            self.spread_ms = Some(self.spread_ms.map_or(s, |old| 0.5 * (old + s)));
        }
    }
}

/// `b` after these phrases.
fn seen(mut b: Belief, of: &[&Outcome]) -> Belief {
    for o in of {
        b.observe(o.speed, o.quick, o.quick_lost);
    }
    b
}

/// Steps per beat and tempo that ask for `speed` in `lesson`.
fn pace(lesson: Lesson, speed: f64, now: f64) -> (f64, f64) {
    match lesson {
        // Written in half beats.
        Lesson::Offbeat => ((speed * 30.0).clamp(TEMPO.0, TEMPO.1), 2.0),
        // Holds need the other foot on whole or half beats.
        Lesson::Holds => {
            let grid = if speed * 60.0 > TEMPO.1 { 2.0 } else { 1.0 };
            ((speed * 60.0 / grid).clamp(TEMPO.0, TEMPO.1), grid)
        }
        // Quick groups need at least two steps a beat to stand out.
        Lesson::Doubles | Lesson::Triples | Lesson::Bursts => {
            let speed = speed.max(2.0 * TEMPO.0 / 60.0);
            let g = GRIDS
                .into_iter()
                .filter(|g| *g >= 2.0 && (*g != 3.0 || lesson == Lesson::Triples))
                .map(|g| (speed * 60.0 / g, g))
                .min_by(|a, b| {
                    let c = |x: f64| {
                        8.0 * (x / x.clamp(TEMPO.0, TEMPO.1)).log2().abs() + (x / now).log2().abs()
                    };
                    c(a.0).total_cmp(&c(b.0))
                })
                .unwrap_or((now, 2.0));
            (g.0.clamp(TEMPO.0, TEMPO.1), g.1)
        }
        _ => tempo_for(speed, now, false),
    }
}

pub(super) fn drill(
    kind: PhraseKind,
    lesson: Lesson,
    speed: f64,
    bars: u32,
    busy: f64,
    // The tempo and the feet as they are.
    (now, feet): (f64, Stance),
    rng: &mut Rng,
) -> Phrase {
    let (bpm, grid) = pace(lesson, speed, now);
    let mut p = Phrase::new(kind, bars, bpm, Section::Groove);
    p.lesson = Some(lesson);
    p.speed = grid * bpm / 60.0;
    let beats = p.beats();
    if p.kind == PhraseKind::Show {
        let half = beats / 2.0;
        let a = twice(feet, half, 60.0 / bpm, |feet| {
            Pattern::drill(lesson, 0.0, half, grid, busy, feet, rng)
        });
        p.steps = a.moved(half);
        p.shown = a;
    } else {
        p.steps = Pattern::drill(lesson, 0.0, beats, grid, busy, feet, rng);
    }
    p
}

/// Steps of `beats` beats that can be danced twice over: the feet end where
/// they can start again.
fn twice(feet: Stance, beats: f64, beat: f64, mut make: impl FnMut(Stance) -> Pattern) -> Pattern {
    let mut p = make(feet);
    for _ in 0..60 {
        let whole = p.clone().and(p.moved(beats));
        if fault(&whole, feet, beat).is_none() {
            break;
        }
        p = make(feet);
    }
    p
}

pub(super) fn speed_text(speed: f64) -> String {
    format!("{speed:.1} steps a second")
}

// ---- Lessons --------------------------------------------------------------------

/// Phrases of climbing in a lesson.
const CLIMB: u32 = 8;
/// Lessons in a row before it stops to ask.
const ROUND: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LessonAt {
    Choose,
    Warm,
    Climb(u32),
    Boss,
    Wrap,
    End,
}

/// A lesson that was finished.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finished {
    pub lesson: Lesson,
    /// The speed limit before and after (steps a second).
    pub before: f64,
    pub after: f64,
    /// Steps of the last test that were hit, 0-1.
    pub boss: f64,
    /// The fastest that went well (steps a second), and if it is a record.
    pub best: f64,
    pub record: bool,
}

impl Finished {
    /// 0 to 3 for the last test.
    pub fn medal(&self) -> u8 {
        match self.boss {
            b if b >= 0.97 => 3,
            b if b >= 0.9 => 2,
            b if b >= 0.8 => 1,
            _ => 0,
        }
    }
}

/// Lessons, one after the other: chosen for the player, or just one.
pub struct Auto {
    know: Know,
    /// What this lesson starts from: `know`, with the level a Guest picked
    /// corrected by the lessons before it.
    basis: Box<Know>,
    only: Option<Lesson>,
    at: LessonAt,
    lesson: Lesson,
    /// Log entries of this lesson start here.
    from: usize,
    boss_at: usize,
    before: f64,
    speed: f64,
    /// The fastest phrase that went well.
    best: f64,
    slowed: u32,
    rested: bool,
    /// The log entries already acted on.
    told: bool,
    /// Phrases in a row that didn't go well.
    stuck: u32,
    /// Times it changed things up in this lesson.
    shaken: u32,
    /// The lesson's record (steps a second), and if it was beaten now.
    record: f64,
    beaten: bool,
    bpm: f64,
    rng: Rng,
    pub finished: Vec<Finished>,
}

impl Auto {
    pub fn new(know: Know, only: Option<Lesson>, seed: u64) -> Self {
        Auto {
            basis: Box::new(know.clone()),
            know,
            only,
            at: LessonAt::Choose,
            lesson: Lesson::Streams,
            from: 0,
            boss_at: 0,
            before: 0.0,
            speed: 2.0,
            best: 0.0,
            slowed: 0,
            rested: false,
            told: false,
            stuck: 0,
            shaken: 0,
            record: 0.0,
            beaten: false,
            bpm: 120.0,
            rng: Rng::new(seed),
            finished: Vec::new(),
        }
    }

    pub fn know(&self, log: &Log) -> Know {
        let mut k = self.know.clone();
        k.learn(log);
        for f in &self.finished {
            k.recent.push(f.lesson);
        }
        let old = k.recent.len().saturating_sub(12);
        k.recent.drain(..old);
        k
    }

    fn belief(&self, log: &Log) -> Belief {
        let of: Vec<&Outcome> = log.phrases[self.from.min(log.phrases.len())..]
            .iter()
            .filter(|o| o.lesson == Some(self.lesson) && o.counts())
            .collect();
        seen(self.basis.belief(self.lesson), &of)
    }

    /// How well a phrase went, for this lesson.
    fn went(&self, o: &Outcome) -> f64 {
        if self.lesson == Lesson::Timing {
            // On the beat is what counts here.
            0.4 * o.clean() + 0.6 * (o.sharp() * 1.25).min(1.0)
        } else {
            o.clean()
        }
    }

    fn phrase(&mut self, kind: PhraseKind, bars: u32, busy: f64, log: &Log) -> Phrase {
        let mut p = drill(
            kind,
            self.lesson,
            self.speed,
            bars,
            busy,
            (self.bpm, log.feet),
            &mut self.rng,
        );
        self.bpm = p.bpm;
        let text = speed_text(p.speed);
        p = p.words(self.lesson.name().to_uppercase(), text);
        p
    }

    fn choose(&mut self, log: &Log) -> Phrase {
        let done: Vec<Lesson> = self.finished.iter().map(|f| f.lesson).collect();
        self.lesson = self
            .only
            .or_else(|| self.know(log).suggest(&done).first().copied())
            .unwrap_or(Lesson::Streams);
        self.from = log.phrases.len();
        if self.know.said.is_some() {
            let now = self.know(log);
            self.basis.said = now.limits.get(&Lesson::Streams).copied().or(now.said);
        }
        let b = self.basis.belief(self.lesson);
        self.before = b.limit();
        self.speed = (b.limit() * 0.7).max(1.0);
        self.best = self.speed;
        self.slowed = 0;
        self.rested = false;
        self.told = false;
        self.stuck = 0;
        self.shaken = 0;
        self.beaten = false;
        self.record = self.know.best.get(&self.lesson).copied().unwrap_or(0.0);
        self.at = LessonAt::Warm;
        let mut p = self.phrase(PhraseKind::Show, 4, 0.2, log);
        p.text = self.lesson.about().into();
        p.section = Section::Break;
        p.say(format!("lesson.{}.intro", self.lesson.id()))
    }

    /// Stuck: first another way of doing the same (sparser and slower),
    /// then something it is built on.
    fn shake(&mut self, log: &Log) -> Phrase {
        self.shaken += 1;
        self.slowed += 1;
        self.speed *= 0.8;
        let other = match self.lesson {
            Lesson::Streams | Lesson::Timing => Lesson::Offbeat,
            Lesson::Jumps | Lesson::Holds | Lesson::Bombs => Lesson::Timing,
            Lesson::Doubles | Lesson::Triples | Lesson::Bursts => Lesson::Repeats,
            _ => Lesson::Streams,
        };
        let mut p = if self.shaken == 1 {
            self.phrase(PhraseKind::Drill, 4, 0.0, log)
        } else {
            let speed = (self.basis.belief(other).limit() * 0.7).max(1.0);
            let mut p = drill(
                PhraseKind::Drill,
                other,
                speed,
                4,
                0.3,
                (self.bpm, log.feet),
                &mut self.rng,
            );
            self.bpm = p.bpm;
            let text = speed_text(p.speed);
            p = p.words(other.name().to_uppercase(), text);
            p
        };
        p.section = Section::Drop;
        p.shake = true;
        p.title = format!("CHANGE OF SCENE \u{b7} {}", p.title);
        p.say("struggle")
    }

    fn boss(&mut self, log: &Log) -> Phrase {
        self.at = LessonAt::Boss;
        self.boss_at = log.phrases.len();
        self.speed = self.best.max(self.belief(log).limit() * 0.95);
        let mut p = self.phrase(PhraseKind::Boss, 8, 1.0, log);
        p.section = Section::Drop;
        p.stage = 1.0;
        p.title = format!("{} \u{b7} LAST TEST", self.lesson.name().to_uppercase());
        p.say("drill.boss")
    }
}

impl Plan for Auto {
    fn next(&mut self, log: &Log) -> Phrase {
        match self.at {
            LessonAt::Choose => self.choose(log),
            LessonAt::Warm => {
                self.at = LessonAt::Climb(0);
                self.speed = (self.before * 0.8).max(1.0);
                self.phrase(PhraseKind::Drill, 4, 0.3, log)
                    .say(format!("lesson.{}.tip", self.lesson.id()))
            }
            LessonAt::Climb(_) if log.last().is_some_and(Outcome::mashing) => {
                // That showed nothing: the same again.
                self.phrase(PhraseKind::Drill, 4, 0.3, log).say("mash")
            }
            LessonAt::Climb(n) => {
                let last = log.phrases.iter().rev().find(|o| o.enough() && !o.away());
                let went = last.map_or(0.85, |o| self.went(o));
                let mut say = Vec::new();
                let mut through = false;
                if went < 0.75 {
                    self.stuck += 1;
                } else {
                    through = went >= 0.85 && self.stuck >= 2;
                    self.stuck = 0;
                }
                // The same thing again and again doesn't help: something
                // else, over other music, and then back.
                if self.stuck >= 2 && self.shaken < 2 && n < CLIMB {
                    self.at = LessonAt::Climb(n + 1);
                    return self.shake(log);
                }
                if went >= 0.92 {
                    self.best = self.best.max(self.speed);
                    if self.record > 0.0 && self.best > self.record * 1.01 && !self.beaten {
                        self.beaten = true;
                        through = true;
                    }
                    let sure = last.is_some_and(|o| o.sharp() > 0.6 && o.clean() > 0.97);
                    // Climb quickly while far below where they should be.
                    let far = self.speed < 0.92 * self.belief(log).limit();
                    self.speed *= if sure && far { 1.16 } else { 1.08 };
                    say.push("drill.speed_up".to_string());
                } else if went < 0.75 {
                    self.slowed += 1;
                    self.speed *= 0.86;
                    say.push("drill.slow_down".into());
                } else {
                    self.best = self.best.max(self.speed * 0.96);
                }
                // One thing to fix, when it is clear; else a tip on how.
                let found = last.and_then(Outcome::finding).filter(|_| !self.told);
                self.told = found.is_some();
                if let Some(f) = found {
                    say.insert(0, f.moment().into());
                } else if n % 2 == 1 {
                    say.push(format!("lesson.{}.tip", self.lesson.id()));
                }
                if n >= 4 && !self.rested && self.lesson != Lesson::Stamina {
                    self.rested = true;
                    let mut p = Phrase::new(PhraseKind::Talk, 4, self.bpm, Section::Break)
                        .say("drill.rest")
                        .words("BREATHE", "Shake it out");
                    p.lesson = None;
                    return p;
                }
                if n >= CLIMB || (self.slowed >= 2 && n >= 4) {
                    return self.boss(log);
                }
                self.at = LessonAt::Climb(n + 1);
                let busy = 0.3 + 0.7 * f64::from(n) / f64::from(CLIMB);
                let mut p = self.phrase(PhraseKind::Drill, 4, busy, log);
                p.section = match n % 4 {
                    2 => Section::Build,
                    3 => Section::Drop,
                    _ => Section::Groove,
                };
                p.say = say;
                p.stage = f64::from(n) / f64::from(CLIMB);
                p.through = through;
                p
            }
            LessonAt::Boss => {
                self.at = LessonAt::Wrap;
                let after = self.belief(log).limit();
                let boss = log.phrases.get(self.boss_at).map_or(0.0, |o| o.clean());
                self.finished.push(Finished {
                    lesson: self.lesson,
                    before: self.before,
                    after,
                    boss,
                    best: self.best,
                    record: self.best > self.record * 1.01,
                });
                let how = if boss >= 0.8 { "won" } else { "lost" };
                Phrase::new(PhraseKind::Talk, 4, self.bpm, Section::Break)
                    .say(format!("drill.boss.{how}"))
                    .say(format!("lesson.{}.done", self.lesson.id()))
                    .words(
                        format!("{} DONE", self.lesson.name().to_uppercase()),
                        format!("{:.0}% of the last test hit", boss * 100.0),
                    )
            }
            LessonAt::Wrap => {
                if self.only.is_some() || self.finished.len() >= ROUND {
                    self.at = LessonAt::End;
                    let up = self.finished.iter().any(|f| f.after > f.before * 1.02);
                    let how = if up { "up" } else { "same" };
                    return Phrase::new(PhraseKind::End, 4, self.bpm, Section::Outro)
                        .say(format!("lesson.summary.{how}"));
                }
                self.at = LessonAt::Choose;
                let mut p = self.choose(log);
                p.say.insert(0, "lesson.next".into());
                p
            }
            LessonAt::End => Phrase::new(PhraseKind::End, 4, self.bpm, Section::Outro),
        }
    }

    fn skip(&mut self) {
        self.at = match self.at {
            // Skipping a lesson goes to the next one, or ends a single one.
            LessonAt::Warm | LessonAt::Climb(_) | LessonAt::Boss => {
                if self.only.is_some() {
                    LessonAt::End
                } else {
                    // Not again in this run.
                    self.know.recent.push(self.lesson);
                    LessonAt::Choose
                }
            }
            other => other,
        };
    }

    fn progress(&self) -> f32 {
        let part = match self.at {
            LessonAt::Choose => 0.0,
            LessonAt::Warm => 0.05,
            LessonAt::Climb(n) => 0.1 + 0.75 * n as f32 / CLIMB as f32,
            LessonAt::Boss => 0.9,
            LessonAt::Wrap | LessonAt::End => return self.whole(),
        };
        let n = if self.only.is_some() { 1 } else { ROUND };
        (self.finished.len() as f32 + part) / n as f32
    }
}

impl Auto {
    fn whole(&self) -> f32 {
        let n = if self.only.is_some() { 1 } else { ROUND };
        (self.finished.len() as f32 / n as f32).min(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::belief::lost_at;
    use super::super::footwork::dance;
    use super::super::Assess;
    use super::*;

    /// Plays a plan with someone whose limit in each lesson is
    /// `limit x share`, seeing only `part` of the phrase when asked.
    fn play(plan: &mut dyn Plan, limit: f64, timing_ms: f32, seed: u64) -> (Log, Vec<Phrase>) {
        let mut rng = Rng::new(seed);
        let mut log = Log::default();
        let mut phrases: Vec<Phrase> = Vec::new();
        let mut half: Option<Outcome> = None;
        for _ in 0..200 {
            let p = plan.next(&log);
            // The rest of the phrase before it is judged by now.
            if let Some(full) = half.take() {
                *log.phrases.last_mut().unwrap() = full;
            }
            // Every step can be danced from where the feet are.
            let beat = 60.0 / p.bpm;
            for steps in [&p.shown, &p.steps] {
                assert_eq!(
                    fault(steps, log.feet, beat),
                    None,
                    "{} {:?}",
                    p.title,
                    p.kind
                );
                let mut same = steps.clone();
                let (feet, changed) = dance(&mut same, log.feet, beat);
                assert_eq!((changed, &same), (0, steps), "{}", p.title);
                log.feet = feet;
            }
            log.feet = log.feet.after(p.beats() * beat);
            let mut o = p.outcome();
            let mut mid = o.clone();
            let n = if matches!(p.kind, PhraseKind::Song { .. }) {
                (p.beats() / 60.0 * p.bpm / 2.0) as usize
            } else {
                p.steps.steps.len()
            };
            let share = p.lesson.map_or(1.0, |l| l.usual_share());
            for i in 0..n {
                let step = p.steps.steps.get(i);
                let quick = step.is_none_or(|s| s.quick);
                let beat = step.map_or(0.0, |s| s.beat);
                let part = p.parts.iter().find(|p| p.from <= beat && beat < p.to);
                let (speed, share) =
                    part.map_or((p.speed, share), |p| (p.speed, p.what.usual_share()));
                let lost = rng.chance(lost_at(speed, limit * share));
                o.due += 1;
                o.presses += 1;
                if quick {
                    o.quick_row(beat, lost);
                }
                if lost {
                    o.lost += 1;
                } else {
                    let off = (rng.unit() + rng.unit() - 1.0) as f32 * timing_ms;
                    o.offsets.push(off);
                    o.perfect += u32::from(off.abs() < 45.0);
                }
                if i == n / 2 {
                    mid = o.clone();
                }
            }
            half = Some(o);
            log.phrases.push(mid);
            let end = p.kind == PhraseKind::End;
            phrases.push(p);
            if end {
                return (log, phrases);
            }
        }
        panic!("never ends: {:?}", phrases.last());
    }

    fn seconds(p: &[Phrase]) -> f64 {
        p.iter().map(|p| p.beats() * 60.0 / p.bpm).sum()
    }

    #[test]
    fn a_picked_level_sets_the_start_and_play_corrects_it() {
        let at = |level: Level| Know {
            said: Some(level.streams(false)),
            ..Know::default()
        };
        let first = |level: Level| at(level).suggest(&[]);
        assert!(!first(Level::Beginner).contains(&Lesson::Bursts));
        assert!(first(Level::Advanced)[..4].contains(&Lesson::Bursts));
        let speeds = Level::ALL.map(|l| at(l).streams());
        assert!(speeds[0] < speeds[1] && speeds[1] < speeds[2], "{speeds:?}");
        // Said beginner, can do far more, and the other way round.
        for (level, limit) in [(Level::Beginner, 5.0), (Level::Advanced, 3.0)] {
            let mut plan = Auto::new(at(level), Some(Lesson::Jumps), 7);
            let (log, _) = play(&mut plan, limit, 30.0, 7);
            let k = plan.know(&log);
            let before = at(level).streams();
            let after = k.streams();
            assert!(!k.limits.contains_key(&Lesson::Streams));
            assert!(
                (after / limit).log2().abs() < 0.7 * (before / limit).log2().abs(),
                "{level:?}: {before:.1} to {after:.1}, can do {limit}"
            );
        }
        // Nothing changes for a profile.
        let mut plain = Auto::new(Know::default(), Some(Lesson::Jumps), 7);
        let (log, _) = play(&mut plain, 5.0, 30.0, 7);
        assert_eq!(plain.know(&log).said, None);
    }

    #[test]
    fn intro_takes_a_few_minutes_and_ends_in_a_song() {
        for (limit, seed) in [(0.8, 1), (1.6, 2), (2.5, 3), (5.0, 4), (9.0, 5)] {
            let mut plan = Intro::new(false, seed);
            let (_, p) = play(&mut plan, limit, 60.0, seed);
            let t = seconds(&p);
            assert!((150.0..660.0).contains(&t), "{limit}: {t}");
            assert!(p.iter().any(|p| matches!(p.kind, PhraseKind::Song { .. })));
            assert_eq!(plan.progress(), 1.0);
        }
    }

    /// The Intro with someone who hits every step but `can`not do one thing.
    fn without(seed: u64, can: impl Fn(&Phrase, bool) -> bool) -> (Intro, Vec<Phrase>) {
        let mut plan = Intro::new(false, seed);
        let mut log = Log::default();
        let mut all: Vec<Phrase> = Vec::new();
        loop {
            let p = plan.next(&log);
            let beat = 60.0 / p.bpm;
            for steps in [&p.shown, &p.steps] {
                assert_eq!(fault(steps, log.feet, beat), None, "{}", p.title);
                log.feet = dance(&mut steps.clone(), log.feet, beat).0;
            }
            log.feet = log.feet.after(p.beats() * beat);
            let ok = can(&p, plan.back);
            let mut o = p.outcome();
            for s in &p.steps.steps {
                let lost = !ok && s.arrows.len() > 1;
                o.due += 1;
                o.presses += 1;
                o.lost += u32::from(lost);
                o.perfect += u32::from(!lost);
                o.holds += u32::from(s.hold > 0.0);
                o.holds_dropped += u32::from(s.hold > 0.0 && !ok);
            }
            log.phrases.push(o);
            let end = p.kind == PhraseKind::End;
            all.push(p);
            assert!(all.len() < 80);
            if end {
                return (plan, all);
            }
        }
    }

    #[test]
    fn what_isnt_learned_is_set_aside_and_comes_back() {
        let said =
            |p: &[Phrase], what: &str| p.iter().position(|p| p.say.iter().any(|s| s == what));
        for (title, id) in [("HOLDS", "hold"), ("JUMPS", "jump")] {
            for seed in 0..8 {
                // Never.
                let (plan, p) = without(seed, |p, _| p.title != title);
                assert_eq!(plan.unfinished(), [(id, title)]);
                let (later, again, song) = (
                    said(&p, "intro.later").unwrap(),
                    said(&p, "intro.again").unwrap(),
                    said(&p, "intro.song").unwrap(),
                );
                assert!(later < again && again < song && song - again <= RETRIES);
                // Other parts come in between, the song leaves it out, and
                // it isn't told as done.
                assert_ne!(p[later].title, title);
                assert_eq!(p[again].title, title);
                assert!(p.iter().all(|p| match p.kind {
                    PhraseKind::Song { holds, jumps, .. } =>
                        !(id == "hold" && holds || id == "jump" && jumps),
                    _ => true,
                }));
                assert!(said(&p, "intro.unfinished").is_some());
                assert!(said(&p, "intro.next").is_none());
                // The second time round it works.
                let (plan, p) = without(seed, |p, back| back || p.title != title);
                assert!(plan.unfinished().is_empty());
                assert!(said(&p, "intro.got_it").is_some() && said(&p, "intro.next").is_some());
            }
        }
        let (plan, p) = without(1, |_, _| true);
        assert!(plan.unfinished().is_empty() && said(&p, "intro.later").is_none());
    }

    #[test]
    fn intro_goes_faster_for_someone_who_can_already_play() {
        let of = |limit| {
            (0..12)
                .map(|s| seconds(&play(&mut Intro::new(false, s), limit, 40.0, s).1))
                .sum::<f64>()
        };
        assert!(of(8.0) < of(1.5) * 0.9, "{} {}", of(8.0), of(1.5));
    }

    #[test]
    fn a_weakness_is_what_lessons_start_with() {
        let mut k = Know::default();
        for l in Lesson::ALL {
            k.limits.insert(l, (7.0 * l.usual_share(), 0.1));
        }
        k.spread_ms = Some(25.0);
        k.limits.insert(Lesson::Crossovers, (3.0, 0.1));
        assert_eq!(k.suggest(&[])[0], Lesson::Crossovers);
        assert!(k.enough());
        k.recent.push(Lesson::Crossovers);
        k.limits.insert(Lesson::Jumps, (1.6, 0.1));
        assert_eq!(k.suggest(&[])[0], Lesson::Jumps);
        // A beginner isn't sent into bursts.
        let new = Know::default();
        assert!(!new.suggest(&[]).contains(&Lesson::Bursts));
    }

    #[test]
    fn lessons_climb_to_the_limit_and_stay_mostly_hit() {
        for limit in [2.5, 5.0, 8.0] {
            for only in [None, Some(Lesson::Streams), Some(Lesson::Timing)] {
                let mut know = Know::default();
                know.limits.insert(Lesson::Streams, (limit * 0.9, 0.2));
                let mut plan = Auto::new(know, only, 7);
                let (log, p) = play(&mut plan, limit, 40.0, 11);
                let due: u32 = log.phrases.iter().map(|o| o.due).sum();
                let lost: u32 = log.phrases.iter().map(|o| o.lost).sum();
                let hit = 1.0 - f64::from(lost) / f64::from(due);
                assert!(hit > 0.75, "{limit} {only:?}: {hit}");
                assert_eq!(plan.finished.len(), if only.is_some() { 1 } else { ROUND });
                assert!(p.iter().any(|p| p.kind == PhraseKind::Boss));
                for w in p.windows(2) {
                    assert!((TEMPO.0..=TEMPO.1).contains(&w[1].bpm), "{}", w[1].bpm);
                }
            }
        }
    }

    /// Every lesson, for good and struggling players, step by step (checked
    /// in `play`).
    #[test]
    fn every_lesson_can_be_danced() {
        for lesson in Lesson::ALL {
            for limit in [1.5, 4.0, 9.0, 13.0] {
                for seed in 1..12 {
                    let mut know = Know::default();
                    for l in Lesson::ALL {
                        know.limits.insert(l, (limit * l.usual_share(), 0.1));
                    }
                    // As good as measured, or not at all.
                    let real = if seed % 3 == 0 { limit * 0.6 } else { limit };
                    play(&mut Auto::new(know, Some(lesson), seed), real, 25.0, seed);
                }
            }
        }
        for seed in 1..40 {
            let limit = 1.0 + seed as f64 * 0.3;
            play(&mut Intro::new(false, seed), limit, 25.0, seed);
            play(&mut Assess::new(Know::default(), seed), limit, 25.0, seed);
        }
    }

    #[test]
    fn being_stuck_changes_things() {
        // Way over their head: something else comes, with other music, and
        // the lesson still ends.
        let mut know = Know::default();
        for l in Lesson::ALL {
            know.limits.insert(l, (8.0 * l.usual_share(), 0.1));
        }
        let mut plan = Auto::new(know, Some(Lesson::Crossovers), 3);
        let (_, p) = play(&mut plan, 2.0, 40.0, 5);
        assert!(p.iter().any(|p| p.shake));
        assert!(p.iter().filter(|p| p.shake).count() <= 2);
        // In the Intro too; nobody is told the same thing over and over.
        let (_, p) = play(&mut Intro::new(false, 2), 0.7, 60.0, 4);
        assert!(p.iter().any(|p| p.shake));
        for w in p.windows(5) {
            assert!(
                w.iter()
                    .any(|x| x.title != w[0].title || x.speed != w[0].speed || x.shake),
                "{}",
                w[0].title
            );
        }
        // Someone who gets on isn't bothered with it.
        let (_, p) = play(&mut Intro::new(false, 2), 9.0, 30.0, 4);
        assert!(!p.iter().any(|p| p.shake));
    }

    #[test]
    fn beating_the_record_is_noticed() {
        let mut know = Know::default();
        know.limits.insert(Lesson::Streams, (5.0, 0.2));
        know.best.insert(Lesson::Streams, 4.0);
        let mut plan = Auto::new(know, Some(Lesson::Streams), 7);
        let (_, p) = play(&mut plan, 7.0, 40.0, 11);
        assert!(p.iter().any(|p| p.through));
        assert!(plan.finished[0].record && plan.finished[0].best > 4.0);
    }

    #[test]
    fn everything_can_be_skipped() {
        let k = Know::default;
        let plans: [Box<dyn Plan>; 3] = [
            Box::new(Intro::new(false, 1)),
            Box::new(Assess::new(k(), 1)),
            Box::new(Auto::new(k(), Some(Lesson::Jumps), 1)),
        ];
        for mut plan in plans {
            let mut log = Log::default();
            for i in 0.. {
                assert!(i < 40, "skipping never ends");
                let p = plan.next(&log);
                log.phrases.push(p.outcome());
                if p.kind == PhraseKind::End {
                    break;
                }
                plan.skip();
            }
        }
    }
}
