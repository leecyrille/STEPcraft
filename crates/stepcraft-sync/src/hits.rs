//! A second opinion from the play log: does a player hit this song earlier
//! or later than they usually do?
//!
//! Hits alone can't tell a badly timed song from a player who drags, and the
//! usual lateness is quite different on a keyboard, a dance pad or other
//! speakers. So a play is only compared with other songs of the same player,
//! in the same session, on the same kind of input.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

/// Hits a play needs to count.
const MIN_HITS: usize = 50;
/// Other songs in the same session needed for a baseline.
const MIN_OTHERS: usize = 2;

/// How a song was hit against the players' usual timing.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Hits {
    /// ms later (positive) or earlier than usual, with any correction the
    /// song was played with added back: comparable to `Check::lag_ms`.
    pub late_ms: f64,
    pub plays: usize,
}

#[derive(Deserialize)]
struct Play {
    profile: String,
    #[serde(default)]
    session: u32,
    chart: PlayChart,
    #[serde(default)]
    setup: PlaySetup,
    #[serde(default)]
    events: Vec<PlayEvent>,
}

#[derive(Deserialize)]
struct PlayChart {
    #[serde(default)]
    hash: String,
}

#[derive(Deserialize, Default)]
struct PlaySetup {
    #[serde(default)]
    input: String,
    #[serde(default)]
    song_fix_ms: f64,
}

#[derive(Deserialize)]
struct PlayEvent {
    #[serde(default)]
    o: Option<f64>,
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// Reads the play logs (`<config>/plays/*.jsonl`): hits by simfile hash.
pub fn read(config_dir: &Path) -> HashMap<String, Hits> {
    let mut lines = String::new();
    for e in std::fs::read_dir(config_dir.join("plays"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if e.path().extension().is_some_and(|x| x == "jsonl") {
            lines.push_str(&std::fs::read_to_string(e.path()).unwrap_or_default());
            lines.push('\n');
        }
    }
    from_lines(&lines)
}

fn from_lines(lines: &str) -> HashMap<String, Hits> {
    // (hash, how late the song was hit) per player, session and input.
    let mut sittings: HashMap<(String, u32, String), Vec<(String, f64)>> = HashMap::new();
    for play in lines
        .lines()
        .filter_map(|l| serde_json::from_str::<Play>(l).ok())
    {
        let hits: Vec<f64> = play.events.iter().filter_map(|e| e.o).collect();
        if hits.len() < MIN_HITS || play.chart.hash.is_empty() {
            continue;
        }
        sittings
            .entry((play.profile, play.session, play.setup.input))
            .or_default()
            .push((play.chart.hash, median(hits) + play.setup.song_fix_ms));
    }
    let mut late: HashMap<String, Vec<f64>> = HashMap::new();
    for plays in sittings.values() {
        for (hash, ms) in plays {
            let others: Vec<f64> = plays.iter().filter(|p| p.0 != *hash).map(|p| p.1).collect();
            if others.len() >= MIN_OTHERS {
                late.entry(hash.clone())
                    .or_default()
                    .push(ms - median(others));
            }
        }
    }
    late.into_iter()
        .map(|(hash, v)| {
            let plays = v.len();
            let hits = Hits {
                late_ms: (median(v) * 10.0).round() / 10.0,
                plays,
            };
            (hash, hits)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(hash: &str, session: u32, input: &str, ms: f64, fix: f64) -> String {
        let events: Vec<_> = (0..60).map(|_| serde_json::json!({ "o": ms })).collect();
        serde_json::json!({
            "profile": "P", "session": session, "chart": { "hash": hash },
            "setup": { "input": input, "song_fix_ms": fix }, "events": events,
        })
        .to_string()
    }

    #[test]
    fn compares_only_within_a_sitting_and_input() {
        let log = [
            play("a", 1, "keyboard", -10.0, 0.0),
            play("b", 1, "keyboard", -12.0, 0.0),
            play("off", 1, "keyboard", 25.0, 0.0),
            // Everything late in this session: that's the pad, not the songs.
            play("a", 2, "pad", 35.0, 0.0),
            play("b", 2, "pad", 35.0, 0.0),
            play("c", 2, "pad", 36.0, 0.0),
            // Alone on its input: nothing to compare with.
            play("d", 2, "keyboard", 90.0, 0.0),
            // Already corrected by 30 ms when played.
            play("e", 1, "keyboard", -10.0, 30.0),
        ]
        .join("\n");
        let h = from_lines(&log);
        assert!(h["off"].late_ms > 25.0);
        assert!(h["c"].late_ms.abs() < 2.0);
        assert!(!h.contains_key("d"));
        assert!(h["e"].late_ms > 25.0);
    }
}
