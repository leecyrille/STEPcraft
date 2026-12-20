//! The play log: every play by every player, in full detail, one JSON
//! object per line in `<config>/plays/YYYY-MM.jsonl` (Lee, Dec 20: "keep
//! super detailed stats which can help us develop algo later").
//!
//! It is raw material for tuning the chart rating, the skill rating,
//! fatigue and the outlier checks later, so it keeps what was measured,
//! not conclusions: the chart and how it was played (mods, rate, speed,
//! offsets), every step's judgment and offset, holds, mines, and life over
//! the song. Autoplay isn't logged. Nothing is ever rewritten; a new
//! format bumps `v`.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use stepcraft_gameplay::{HoldResult, TapJudgment};

/// Format version of a [`PlayRecord`] line.
/// v2: `setup.fail` is the "When you fail" setting by name; results add
/// `dropped_to` (the meter finished on after a Drop level fail).
pub const VERSION: u32 = 2;

/// One judged event in a song.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StepLog {
    /// Song time (chart seconds) of the note.
    pub t: f32,
    /// Column (0-based; 4-7 is the right pad in doubles).
    pub c: u8,
    /// `W1`..`W5` (Marvelous..Boo), `Miss`, `OK` / `NG` / `HoldMiss` for
    /// holds (`RollOK` / `RollNG` / `RollMiss` for rolls), `Mine` for a
    /// mine hit.
    pub k: &'static str,
    /// Step time minus note time in real milliseconds (taps hit only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub o: Option<f32>,
}

impl StepLog {
    pub fn tap(t: f64, c: u8, j: TapJudgment, offset_ms: Option<f32>) -> Self {
        let k = match j {
            TapJudgment::Marvelous => "W1",
            TapJudgment::Perfect => "W2",
            TapJudgment::Great => "W3",
            TapJudgment::Good => "W4",
            TapJudgment::Boo => "W5",
            TapJudgment::Miss => "Miss",
        };
        StepLog {
            t: t as f32,
            c,
            k,
            o: offset_ms.map(|o| (o * 10.0).round() / 10.0),
        }
    }

    pub fn hold(t: f64, c: u8, roll: bool, r: HoldResult) -> Self {
        let k = match (roll, r) {
            (false, HoldResult::Held) => "OK",
            (false, HoldResult::LetGo) => "NG",
            (false, HoldResult::Missed) => "HoldMiss",
            (true, HoldResult::Held) => "RollOK",
            (true, HoldResult::LetGo) => "RollNG",
            (true, HoldResult::Missed) => "RollMiss",
        };
        StepLog {
            t: t as f32,
            c,
            k,
            o: None,
        }
    }

    pub fn mine(t: f64, c: u8) -> Self {
        StepLog {
            t: t as f32,
            c,
            k: "Mine",
            o: None,
        }
    }
}

/// The song and chart played.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ChartLog {
    /// Song id (path under its song folder).
    pub song: String,
    pub title: String,
    pub artist: String,
    pub pack: String,
    /// Simfile content hash (changes when the chart file changes).
    pub hash: String,
    /// Song length, seconds.
    pub length: f64,
    /// `dance-single` / `dance-double`.
    pub style: String,
    pub difficulty: String,
    pub meter: i32,
    /// Index of the chart in the simfile.
    pub chart: usize,
    /// Taps, jumps, holds, mines, hands, rolls, lifts, fakes.
    pub counts: crate::songart::StepStats,
}

/// How it was played.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SetupLog {
    /// Play mode (`SOLO`, `2P`, ...), this player and how many played.
    pub mode: String,
    pub player: u8,
    pub players: u8,
    pub speed_mod: String,
    /// The player's modifiers (as in launchers.toml).
    pub mods: serde_json::Value,
    pub music_rate: f64,
    /// When you fail: "drop_level", "at_end", "immediately" or "off".
    pub fail: String,
    pub global_offset_ms: f64,
    pub visual_offset_ms: f64,
}

/// The outcome.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ResultLog {
    pub percent: f64,
    pub grade: String,
    pub failed: bool,
    /// Song time (seconds) the player failed at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_at: Option<f64>,
    /// "Drop level": the meter of the easier chart the song finished on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dropped_to: Option<i32>,
    /// Marvelous, Perfect, Great, Good, Boo, Miss (rows, as scored).
    pub judgments: [u32; 6],
    pub holds_ok: u32,
    pub holds_ng: u32,
    pub max_combo: u32,
    /// Arrows hit.
    pub steps_hit: u32,
    pub mean_offset_ms: f32,
    pub median_abs_offset_ms: f32,
    /// Score not saved (chart-changing mods).
    pub unsaved: bool,
}

/// One player's play: a line of the log.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PlayRecord {
    pub v: u32,
    /// Unix seconds at the end of the song.
    pub time: u64,
    /// The local play day (rolls over at 4 AM).
    pub day: String,
    /// Player profile (the preset's name).
    pub profile: String,
    /// The profile's session number (a new one after 2 h without a play).
    pub session: u32,
    pub chart: ChartLog,
    pub setup: SetupLog,
    pub result: ResultLog,
    /// Life (0-1) every half second of song time.
    pub life: Vec<f32>,
    /// Every judged step, hold and mine hit, in order.
    pub events: Vec<StepLog>,
}

/// `<config>/plays/YYYY-MM.jsonl` for `day` (`YYYY-MM-DD`).
pub fn file_for(config_dir: &Path, day: &str) -> PathBuf {
    let month = day.get(..7).unwrap_or("unknown");
    config_dir.join("plays").join(format!("{month}.jsonl"))
}

/// Appends `records` to the month's log file.
pub fn append(config_dir: &Path, day: &str, records: &[PlayRecord]) -> std::io::Result<PathBuf> {
    let path = file_for(config_dir, day);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut text = String::new();
    for r in records {
        let mut r = r.clone();
        // Three decimals are plenty for life.
        for l in &mut r.life {
            *l = (*l * 1000.0).round() / 1000.0;
        }
        text.push_str(&serde_json::to_string(&r).map_err(std::io::Error::other)?);
        text.push('\n');
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    f.write_all(text.as_bytes())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_json_lines() {
        let dir = tempfile::tempdir().unwrap();
        let rec = PlayRecord {
            v: VERSION,
            time: 1,
            day: "2026-12-20".into(),
            profile: "Lee".into(),
            session: 3,
            chart: ChartLog {
                song: "Pack/Song".into(),
                title: "Song".into(),
                artist: "A".into(),
                pack: "Pack".into(),
                hash: "h".into(),
                length: 100.0,
                style: "dance-single".into(),
                difficulty: "Hard".into(),
                meter: 9,
                chart: 3,
                counts: Default::default(),
            },
            setup: SetupLog {
                mode: "SOLO".into(),
                player: 1,
                players: 1,
                speed_mod: "C450".into(),
                mods: serde_json::json!({}),
                music_rate: 1.0,
                fail: "drop_level".into(),
                global_offset_ms: 0.0,
                visual_offset_ms: 0.0,
            },
            result: ResultLog {
                percent: 95.5,
                grade: "AA".into(),
                failed: false,
                failed_at: None,
                dropped_to: None,
                judgments: [1, 2, 3, 4, 5, 6],
                holds_ok: 1,
                holds_ng: 0,
                max_combo: 9,
                steps_hit: 15,
                mean_offset_ms: 3.0,
                median_abs_offset_ms: 9.0,
                unsaved: false,
            },
            life: vec![0.5, 0.51234],
            events: vec![
                StepLog::tap(1.0, 0, TapJudgment::Perfect, Some(12.345)),
                StepLog::tap(1.5, 1, TapJudgment::Miss, None),
                StepLog::hold(2.0, 2, false, HoldResult::Held),
                StepLog::mine(3.0, 3),
            ],
        };
        let path = append(dir.path(), "2026-12-20", std::slice::from_ref(&rec)).unwrap();
        append(dir.path(), "2026-12-21", &[rec]).unwrap();
        assert!(path.ends_with("plays/2026-12.jsonl"));
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        let v: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(v["events"][0]["k"], "W2");
        assert_eq!(v["events"][0]["o"], 12.3);
        assert!(v["events"][1].get("o").is_none());
        assert_eq!(v["life"][1], 0.512);
        assert_eq!(v["chart"]["meter"], 9);
    }
}
