//! Training mode: Intro, Assessment and Lessons (docs/TRAINING.md).
//!
//! A run is a chain of [`Phrase`]s, a few bars each. A [`Plan`] picks the
//! next one while the current one plays, from the [`Log`] of how it is going,
//! so the music and the steps never stop to wait. Pure logic: the game's
//! training screen plays the phrases and fills in the log.
//!
//! - [`pattern`]: the steps, with the foot each one is for.
//! - [`footwork`]: the best way for both feet through them, within what a body
//!   can do.
//! - [`belief`]: how fast a player can go at one thing, learned step by step.
//! - [`log`]: what happened in each phrase and what it shows.
//! - [`plan`]: what comes next, in the Intro and in lessons.
//! - [`assess`]: the same in the Assessment, and what it finds.
//!
//! The pacing and the speed limits are estimates by Claude Opus 5.6,
//! December 2026; see AGENTS.md about offering a re-review.

pub mod assess;
pub mod belief;
pub mod footwork;
pub mod log;
pub mod pattern;
pub mod plan;

pub use assess::{Assess, Measure};
pub use belief::{lost_at, Belief};
pub use footwork::{dance, fault, Stance};
pub use log::{Finding, Log, Outcome, Part};
pub use pattern::{Foot, Hint, Pattern, Step};
pub use plan::{together, Auto, Finished, Intro, Know, Level, Phrase, PhraseKind, Plan, Section};

use crate::abilities::Ability;

/// Something a player can train.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lesson {
    Timing,
    Streams,
    Jumps,
    Holds,
    Offbeat,
    Doubles,
    Triples,
    Repeats,
    Bursts,
    Crossovers,
    Stamina,
    Bombs,
}

impl Lesson {
    /// Easiest first, as they are listed.
    pub const ALL: [Lesson; 12] = [
        Lesson::Timing,
        Lesson::Streams,
        Lesson::Jumps,
        Lesson::Holds,
        Lesson::Offbeat,
        Lesson::Doubles,
        Lesson::Triples,
        Lesson::Repeats,
        Lesson::Bursts,
        Lesson::Crossovers,
        Lesson::Stamina,
        Lesson::Bombs,
    ];

    /// As the coach's lines and the saved progress name it.
    pub fn id(self) -> &'static str {
        match self {
            Lesson::Timing => "timing",
            Lesson::Streams => "streams",
            Lesson::Jumps => "jumps",
            Lesson::Holds => "holds",
            Lesson::Offbeat => "offbeat",
            Lesson::Doubles => "doubles",
            Lesson::Triples => "triples",
            Lesson::Repeats => "repeats",
            Lesson::Bursts => "bursts",
            Lesson::Crossovers => "crossovers",
            Lesson::Stamina => "stamina",
            Lesson::Bombs => "bombs",
        }
    }

    pub fn from_id(id: &str) -> Option<Lesson> {
        Lesson::ALL.into_iter().find(|l| l.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Lesson::Timing => "Timing",
            Lesson::Streams => "Streams",
            Lesson::Jumps => "Jumps",
            Lesson::Holds => "Holds",
            Lesson::Offbeat => "Offbeats",
            Lesson::Doubles => "Doubles",
            Lesson::Triples => "Triples",
            Lesson::Repeats => "Repeats",
            Lesson::Bursts => "Bursts",
            Lesson::Crossovers => "Crossovers",
            Lesson::Stamina => "Stamina",
            Lesson::Bombs => "Bombs",
        }
    }

    /// One line for the lesson list.
    pub fn about(self) -> &'static str {
        match self {
            Lesson::Timing => "Land every step right on the beat",
            Lesson::Streams => "One foot, then the other, without stopping",
            Lesson::Jumps => "Two arrows at once, feet landing together",
            Lesson::Holds => "Keep one foot down while the other works",
            Lesson::Offbeat => "Steps between the beats",
            Lesson::Doubles => "Two quick steps",
            Lesson::Triples => "Three quick steps",
            Lesson::Repeats => "The same arrow again and again",
            Lesson::Bursts => "Five quick steps, then a breath",
            Lesson::Crossovers => "Turn your hips and cross your feet",
            Lesson::Stamina => "Long runs without tensing up",
            Lesson::Bombs => "Get off the arrow before it blows",
        }
    }

    /// The ability the songs measure for it.
    pub fn ability(self) -> Option<Ability> {
        Some(match self {
            Lesson::Streams => Ability::Streams,
            Lesson::Jumps => Ability::Jumps,
            Lesson::Doubles => Ability::Doubles,
            Lesson::Triples => Ability::Triples,
            Lesson::Repeats => Ability::Repeats,
            Lesson::Bursts => Ability::Bursts,
            Lesson::Crossovers => Ability::Crossovers,
            _ => return None,
        })
    }

    /// How its speed limit usually compares with the one in streams.
    pub fn usual_share(self) -> f64 {
        match self {
            Lesson::Timing => 0.6,
            Lesson::Streams => 1.0,
            Lesson::Jumps => 0.45,
            Lesson::Holds => 0.5,
            Lesson::Offbeat => 0.7,
            Lesson::Doubles => 1.15,
            Lesson::Triples => 1.1,
            Lesson::Repeats => 0.65,
            Lesson::Bursts => 1.1,
            Lesson::Crossovers => 0.85,
            Lesson::Stamina => 0.85,
            Lesson::Bombs => 0.5,
        }
    }

    /// The stream speed limit (steps a second) from which it is worth
    /// training.
    pub fn from_speed(self) -> f64 {
        match self {
            Lesson::Timing | Lesson::Streams | Lesson::Jumps | Lesson::Holds => 0.0,
            Lesson::Offbeat => 2.5,
            Lesson::Doubles | Lesson::Repeats => 3.0,
            Lesson::Triples => 3.5,
            Lesson::Stamina | Lesson::Bombs => 4.0,
            Lesson::Crossovers => 4.5,
            Lesson::Bursts => 5.0,
        }
    }
}

/// A small repeatable random source.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn bits(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// 0 up to 1.
    pub fn unit(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }

    pub fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f64) as usize).min(n.saturating_sub(1))
    }
}
