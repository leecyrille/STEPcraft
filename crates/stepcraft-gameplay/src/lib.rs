//! stepcraft-gameplay: pure gameplay logic (no IO, no rendering).
//! See docs/SPEC.md.
//!
//! - [`judge`]: timing windows and note judging (taps, holds, rolls, mines, lifts).
//! - [`score`]: SM5 percent score, grades, combo and judgment counts.
//! - [`life`]: SM5 "Normal" life bar with fail on/off.
//! - [`session`]: one player's judge + score + life wired together.
//! - [`mods`]: modifiers: chart transforms and arrow effects.
//! - [`speed`]: xN / CN speed mods and note scroll positions.
//! - [`wheel`]: difficulty range (min / nominal / max), chart pick, groups and the song wheel.
//! - [`flow`]: pause / exit / quit state machine.
//! - [`skill`]: the adaptive player skill rating (Fitness, Technical, Overall) and fit labels.
//! - [`moments`]: a play cut into a few seconds at a time, what the skill learns from.
//! - [`abilities`]: how fast a player can go, pattern by pattern.
//! - [`fatigue`]: fatigue during a Nonstop run, from play only.
//! - [`training`]: the Intro, Assessment and Lessons, phrase by phrase.
//!
//! Defaults follow StepMania 5 (MIT licensed); see each module for credits.

pub mod abilities;
pub mod away;
pub mod fatigue;
pub mod flow;
pub mod judge;
pub mod life;
pub mod mods;
pub mod moments;
pub mod score;
pub mod session;
pub mod skill;
pub mod speed;
pub mod training;
pub mod wheel;

pub use flow::{FlowCommand, FlowConfig, FlowController, Screen};
pub use judge::{ChartTotals, HoldResult, Judge, JudgeEvent, TapJudgment, TimingWindows};
pub use life::{FailMode, LifeConfig, LifeMeter};
pub use score::{Grade, GradeConfig, JudgmentCounts, ScoreKeeper, ScoreWeights};
pub use session::{GameplayConfig, PlayerSession};
pub use speed::{scroll_offset, SpeedMod, SpeedModError};
pub use wheel::{
    charts_by_meter, nearest_chart, pick_chart, ChartStyle, ChartSummary, Collection,
    DifficultyRange, DoubleTap, GroupKind, Library, RangeError, SongSummary, Wheel, WheelConfig,
    WheelEntry,
};
