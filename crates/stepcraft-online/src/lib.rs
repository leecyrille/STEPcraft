//! What the game and the leaderboard server agree on (docs/ONLINE.md).
//!
//! The game sends what the player's feet did, never a score. The server
//! judges it again with this same code, compiled to WebAssembly
//! ([`wasm`]), so a score can't simply be typed in, and every play is
//! ranked by one set of rules ([`rules`]) whatever timing it was played by.

use serde::{Deserialize, Serialize};
use stepcraft_chart::{HashedChart, TimingData};
use stepcraft_gameplay::{
    FailMode, GameplayConfig, PlayerSession, ScoreWeights, TapJudgment, TimingWindows,
};

#[cfg(target_arch = "wasm32")]
pub mod wasm;

/// Version of the scoring rules, saved with every score.
pub const RULES: u32 = 1;

/// Limits on what is accepted: far above any real play.
pub const MAX_PRESSES: usize = 60_000;
pub const MAX_CHART_BYTES: usize = 1_000_000;

/// The rules all rankings use: ITG timing, and points, grades and life bar as
/// the game has them, so a play on ITG timing (the default) has the same
/// percent in both. Spelled out where a changed default would move the
/// rankings; a change here is a new [`RULES`].
pub fn rules() -> GameplayConfig {
    GameplayConfig {
        windows: TimingWindows::ITG,
        score: ScoreWeights::percent_defaults(),
        fail: FailMode::Off,
        ..Default::default()
    }
}

/// One panel press or release: `[ms/100, column, down]`, in units of 10
/// microseconds of chart time, beat 0 at 0 ([`on_hashed_time`]).
pub type Press = (i64, u8, u8);

/// Seconds to a press's time unit.
pub const UNITS: f64 = 1e5;

/// What is judged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Judged {
    /// Music rate, constant through the song.
    pub rate: f64,
    pub presses: Vec<Press>,
}

/// The server's result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scored {
    pub rules: u32,
    /// Percent times 10,000 (`952_345` = 95.2345%), rounded down.
    pub score: u32,
    pub grade: String,
    /// The life bar ran out on the way.
    pub failed: bool,
    /// Marvelous, Perfect, Great, Good, Boo, Miss.
    pub judgments: [u32; 6],
    pub holds: [u32; 2],
    pub mines_hit: u32,
    pub max_combo: u32,
    /// Every step Great or better and every hold held.
    pub full_combo: bool,
    /// Steps in the chart, and its length to the last note in real ms.
    pub steps: u32,
    pub length_ms: u32,
    /// Hits: how far off on average (ms, + is late) and how much that varies.
    pub mean_ms: f64,
    pub deviation_ms: f64,
}

/// Judges a play on the chart.
pub fn score(chart: &HashedChart, play: &Judged) -> Result<Scored, &'static str> {
    if !(0.1..=4.0).contains(&play.rate) {
        return Err("rate");
    }
    if play.presses.len() > MAX_PRESSES {
        return Err("too many presses");
    }
    let columns = chart.steps_type.columns().ok_or("steps type")?;
    let mut config = rules();
    config.windows = config.windows.scaled(play.rate);
    let mut s = PlayerSession::new(&chart.notes, &chart.timing, columns, &config);
    let steps = s.judge.totals().steps;
    if steps == 0 {
        return Err("no steps");
    }
    let mut offsets = Vec::new();
    let mut last = i64::MIN;
    for &(t, column, down) in &play.presses {
        if t < last || column >= columns || down > 1 {
            return Err("presses");
        }
        last = t;
        let t = t as f64 / UNITS;
        let events = if down == 1 {
            s.press(column, t)
        } else {
            s.release(column, t)
        };
        for e in events {
            if let stepcraft_gameplay::JudgeEvent::Tap {
                offset, judgment, ..
            } = e
            {
                if judgment != TapJudgment::Miss {
                    offsets.push(offset * 1000.0 / play.rate);
                }
            }
        }
    }
    let end = chart
        .notes
        .iter()
        .map(|n| chart.timing.time_at_row(n.end_row.unwrap_or(n.row)))
        .fold(0.0, f64::max);
    s.update(end.max(last as f64 / UNITS) + 10.0);
    let n = offsets.len().max(1) as f64;
    let mean = offsets.iter().sum::<f64>() / n;
    let var = offsets.iter().map(|o| (o - mean).powi(2)).sum::<f64>() / n;
    let r2 = |x: f64| (x * 100.0).round() / 100.0;
    let c = s.score.counts();
    Ok(Scored {
        rules: RULES,
        score: points(s.score.dance_points(), s.score.possible_dance_points()),
        grade: s.grade().label().into(),
        failed: s.life.is_failed(),
        judgments: [c.marvelous, c.perfect, c.great, c.good, c.boo, c.miss],
        holds: [c.held, c.let_go + c.missed_hold],
        mines_hit: c.mines_hit,
        max_combo: s.score.max_combo(),
        full_combo: c.full_combo_of(TapJudgment::Great),
        steps,
        length_ms: (end * 1000.0 / play.rate).max(0.0) as u32,
        mean_ms: r2(mean),
        deviation_ms: r2(var.sqrt()),
    })
}

/// In whole numbers, so that it is the same everywhere.
fn points(got: i64, possible: i64) -> u32 {
    if possible <= 0 {
        return 0;
    }
    (got.max(0) * 1_000_000 / possible).min(1_000_000) as u32
}

/// Moves chart time `t` of the song as played (its `#OFFSET`, any song
/// timing correction, BPMs to the last decimal) to the hashed chart's: the
/// same place between the notes. So copies of a song with another sync, or
/// saved by another editor, are judged alike.
pub fn on_hashed_time(played: &TimingData, hashed: &TimingData, t: f64) -> f64 {
    let beat = played.position_at(t).beat;
    hashed.time_at_beat(beat) + (t - played.time_at_beat(beat))
}

/// The presses in the form the server takes, from `(time, column, down)` in
/// the order the judge got them.
pub fn presses(
    played: &TimingData,
    hashed: &TimingData,
    list: impl IntoIterator<Item = (f64, u8, bool)>,
) -> Vec<Press> {
    let mut last = i64::MIN;
    list.into_iter()
        .map(|(t, column, down)| {
            let t = (on_hashed_time(played, hashed, t) * UNITS).round() as i64;
            last = last.max(t);
            (last, column, u8::from(down))
        })
        .collect()
}

/// [`score`] on the steps text and a [`Judged`] in JSON, as the server has
/// them.
pub fn score_json(chart: &[u8], play: &[u8]) -> Result<String, &'static str> {
    if chart.len() > MAX_CHART_BYTES {
        return Err("chart too long");
    }
    let chart = std::str::from_utf8(chart)
        .ok()
        .and_then(HashedChart::parse)
        .ok_or("chart")?;
    let play = serde_json::from_slice(play).map_err(|_| "play")?;
    serde_json::to_string(&score(&chart, &play)?).map_err(|_| "result")
}
