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
use stepcraft_gameplay::{HoldResult, TapJudgment, TimingWindows};
use stepcraft_sync::check::Fix;

/// Format version of a [`PlayRecord`] line.
/// v2: `setup.fail` is the "When you fail" setting by name; results add
/// `dropped_to` (the meter finished on after a Drop level fail).
/// v3 (Lee, Dec 20: "include the early and late stats per note ... help
/// you recognize patterns which people fail more often"): every event adds
/// its chart row `r` (so its quantization and the pattern around it can be
/// rebuilt), and the record adds `rating` (StepStream's chart rating with
/// the rater's model inputs), `skill` (the prediction before the song and
/// whether it counted), `nonstop` (run and fatigue) and `setup.play_style`.
/// v4 (Lee, Dec 24: abandoned songs): results add `away` and `abandoned`.
/// v5 (Lee, Dec 24: keyboard and dance pad timing are "quite different"):
/// `setup` adds `input` (what the arrows were really pressed on),
/// `song_fix_ms`, `audio_device` and `audio_latency_ms`.
/// v6 (Lee, Dec 24: change difficulty from the pause card): results may add
/// `level_changes`.
/// v7 (Lee, Dec 25: song speed for training): results may add
/// `rate_changes`; `setup.music_rate` is the speed the song started at.
/// v8 (Lee, Dec 25: learn from the parts that were played): songs left before
/// their end are logged too, with `result.left_early`.
/// v9 (Lee, Dec 26: save complete play data): `replay` (every press and
/// release, see [`ReplayLog`]), `chart.steps`, `chart.groovestats`,
/// `game`, and in `setup` `devices`, `windows`, `debounce_ms`, `noteskin` and
/// `background_brightness`. Songs left before their end are logged however
/// little was played.
/// Also v9 (ITG timing, with DDR and StepMania to choose from): `setup.timing`;
/// lines without it were judged by StepMania's. `skill.expected` stays on
/// StepMania timing, as the skill rating does.
/// v10 (Dec 26: presses timed on their own thread): `setup.devices` adds `stamp`.
/// No installed game wrote v9: its fields and this one came together.
/// v11 (Lee, Dec 26: one profile with both modes): `setup` adds `side`;
/// `input` and `devices` are this player's alone, not everyone's.
pub const VERSION: u32 = 11;

/// One judged event in a song.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StepLog {
    /// Song time (chart seconds) it was judged at: a tap's note was due
    /// `o` real ms earlier, a missed one as long as the last window.
    pub t: f32,
    /// The note's row in the chart, 48 per beat (StepMania rows): beat is
    /// `r / 48`, quantization is `r % 48` (0 = 4th, 24 = 8th, 16/32 =
    /// 12th, 12/36 = 16th...), and the pattern around it can be rebuilt
    /// from the chart (`chart.hash`).
    pub r: i32,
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
    pub fn tap(t: f64, r: i32, c: u8, j: TapJudgment, offset_ms: Option<f32>) -> Self {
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
            r,
            c,
            k,
            o: offset_ms.map(|o| (o * 10.0).round() / 10.0),
        }
    }

    /// A hold or roll's result.
    pub fn hold(t: f64, r: i32, c: u8, roll: bool, result: HoldResult) -> Self {
        let k = match (roll, result) {
            (false, HoldResult::Held) => "OK",
            (false, HoldResult::LetGo) => "NG",
            (false, HoldResult::Missed) => "HoldMiss",
            (true, HoldResult::Held) => "RollOK",
            (true, HoldResult::LetGo) => "RollNG",
            (true, HoldResult::Missed) => "RollMiss",
        };
        StepLog {
            t: t as f32,
            r,
            c,
            k,
            o: None,
        }
    }

    pub fn mine(t: f64, r: i32, c: u8) -> Self {
        StepLog {
            t: t as f32,
            r,
            c,
            k: "Mine",
            o: None,
        }
    }
}

/// StepStream's rating of the chart as written (before mods).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RatingLog {
    /// `stepcraft_chart::rating::ALGORITHM_VERSION`.
    pub algorithm: u32,
    pub overall: f64,
    pub fitness: f64,
    pub technical: f64,
    /// The rater's model inputs by name (`rating::FEATURE_NAMES`, already
    /// transformed), so the rating can be refit from play results alone.
    pub features: serde_json::Map<String, serde_json::Value>,
}

impl RatingLog {
    pub fn new(rating: (f64, f64, f64), features: Option<&[f64]>) -> Self {
        let r2 = |x: f64| (x * 100.0).round() / 100.0;
        let features = features
            .map(|f| {
                stepcraft_chart::rating::FEATURE_NAMES
                    .iter()
                    .zip(f)
                    .map(|(k, v)| {
                        let v = (v * 10_000.0).round() / 10_000.0;
                        (k.to_string(), serde_json::json!(v))
                    })
                    .collect()
            })
            .unwrap_or_default();
        RatingLog {
            algorithm: stepcraft_chart::rating::ALGORITHM_VERSION,
            overall: r2(rating.0),
            fitness: r2(rating.1),
            technical: r2(rating.2),
            features,
        }
    }
}

/// The skill prediction for this play.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SkillLog {
    /// The profile's learned skill before the song.
    pub overall: f64,
    pub fitness: f64,
    pub technical: f64,
    /// Plays it had learned from.
    pub songs: u32,
    /// Predicted accuracy (0-1) on this chart and the fit label shown.
    pub expected: f64,
    pub fit: String,
    /// Whether the play taught the skill rating (not: abandoned, tired in
    /// Nonstop, chart-changing mods, autoplay).
    pub counted: bool,
    /// Held as "someone else played?".
    pub held: bool,
}

/// The Nonstop run the song was part of.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NonstopLog {
    /// `Cruise`, `Redline` or `Intervals`.
    pub mode: String,
    /// Song number in the run (1 = first).
    pub song: u32,
    /// The group the run plays in, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Fatigue after the song (0-1): all of it, and the part from minutes
    /// and intensity alone.
    pub fatigue: f64,
    pub fatigue_load: f64,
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
    /// Hash of only the steps and their timing (`stepcraft_chart::ChartHashes`):
    /// the same for a renamed song, another for edited steps.
    pub steps: String,
    /// The id GrooveStats knows the chart by.
    pub groovestats: String,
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

/// A device the player used in the song.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DeviceLog {
    /// `keyboard`, `pad`, `encoder` or `gamepad`.
    pub kind: String,
    pub name: String,
    /// USB vendor and product, `03EB:8041`.
    pub id: String,
    /// Buttons pressed on it, also those that aren't arrows.
    pub presses: u32,
    /// How its presses were timed: `arrival`, `polled` (every ms), `system`,
    /// `message` (Windows' message time, up to 16 ms early) or `frame` (up to
    /// a frame late). Logs before v10 don't say: on Windows the keyboard was
    /// `message`, and a controller `frame` unless raw HID read it.
    pub stamp: String,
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
    /// When you fail: "drop_level", "slow_down", "at_end", "immediately" or "off".
    pub fail: String,
    pub global_offset_ms: f64,
    pub visual_offset_ms: f64,
    /// The side the profile was on before the song: `pad` or `keyboard`.
    pub play_style: String,
    /// Whose timing steps were judged by: `itg`, `ddr` or `stepmania`
    /// (what lines without it were).
    pub timing: String,
    /// What the arrows were pressed on: `keyboard`, `pad`, `encoder`,
    /// `gamepad`, `mixed`, or empty when unknown.
    pub input: String,
    /// The side of the profile the play was filed under when the song ended:
    /// `pad` or `keyboard`.
    pub side: String,
    pub devices: Vec<DeviceLog>,
    /// ms the song timing correction moved the steps, mid-song (0: none).
    pub song_fix_ms: f64,
    /// Where the sound went, and the latency it reported: another output
    /// can shift every hit of a session.
    pub audio_device: String,
    pub audio_latency_ms: f64,
    /// The judge's timing windows, seconds.
    pub windows: TimingWindows,
    /// Releases shorter than this are taken for contact chatter.
    pub debounce_ms: u32,
    pub noteskin: String,
    pub background_brightness: f32,
}

/// A level changed to from the pause card, mid-song: from `t` (song time) on
/// the events' rows are those of simfile chart `chart`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct LevelChange {
    pub t: f64,
    pub chart: usize,
    pub meter: i32,
}

/// The song played at another speed (music rate) from `t` (song time) on:
/// the "Slow down" fail option, or the pause card. Offsets stay real
/// milliseconds.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RateChange {
    pub t: f64,
    pub rate: f64,
}

/// What a panel did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressKind {
    Up = 0,
    Down = 1,
    /// While the song was paused: the panel's state changed, no step.
    PausedUp = 2,
    PausedDown = 3,
}

/// One press or release, written as `[t, column, kind]` or, when the judge
/// took it for later than it was, `[t, column, kind, by]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PressLog {
    /// Song time (chart seconds) of the device's own time stamp.
    pub t: f64,
    pub column: u8,
    pub kind: PressKind,
    /// The judge doesn't go back in time: a press stamped before the last
    /// frame counts as made at that frame, this much later (chart seconds).
    pub late: f64,
}

impl PressLog {
    pub fn new(t: f64, column: u8, kind: PressKind, late: f64) -> Self {
        PressLog {
            t: r5(t),
            column,
            kind,
            late: r5(late.max(0.0)),
        }
    }
}

/// To 10 microseconds.
fn r5(x: f64) -> f64 {
    (x * 1e5).round() / 1e5
}

impl Serialize for PressLog {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (t, c, k) = (self.t, self.column, self.kind as u8);
        if self.late > 0.0 {
            (t, c, k, self.late).serialize(s)
        } else {
            (t, c, k).serialize(s)
        }
    }
}

/// A chart that was played, from `t` on.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ChartPlayed {
    /// Song time its first notes could come at; absent: from the start.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<f64>,
    /// Index in the simfile.
    pub chart: usize,
    /// As [`ChartLog::steps`] and [`ChartLog::groovestats`].
    pub steps: String,
    pub groovestats: String,
    /// The simfile's `#OFFSET`, seconds.
    pub offset: f64,
    /// The song timing correction on top: a note at `t` was due at
    /// `t + shift + stretch * t`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
    /// What the shuffle modifiers were made with (hex, 64 bits).
    pub seed: String,
}

impl ChartPlayed {
    pub fn new(t: Option<f64>, chart: usize, seed: u64) -> Self {
        ChartPlayed {
            t: t.map(r5),
            chart,
            seed: format!("{seed:016x}"),
            ..Default::default()
        }
    }
}

/// The song went back after a pause.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct PauseLog {
    /// The first of `presses` after it.
    pub i: usize,
    /// Song time it was paused at, and went on from.
    pub t: f64,
    pub to: f64,
    /// Real seconds it stayed paused.
    pub seconds: f64,
}

impl PauseLog {
    pub fn new(i: usize, t: f64, to: f64, seconds: f64) -> Self {
        PauseLog {
            i,
            t: r5(t),
            to: r5(to),
            seconds: (seconds * 10.0).round() / 10.0,
        }
    }
}

/// Everything needed to judge the play again by other rules, with the
/// chart that `steps` names (docs/SPEC.md "Replays").
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ReplayLog {
    /// The chart played and any switched to mid-song, in order.
    pub charts: Vec<ChartPlayed>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pauses: Vec<PauseLog>,
    /// Every press and release of an arrow, in the order the judge got them,
    /// also those that hit nothing.
    pub presses: Vec<PressLog>,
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
    /// Share (0-1) of the steps that went by in long stretches with no
    /// arrow pressed, and whether that made the play abandoned (kept out of
    /// the skill rating; `stepcraft_gameplay::away`).
    pub away: f64,
    pub abandoned: bool,
    /// Song time (seconds) the song was left at, before its end; the rest of
    /// the result is up to there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_early: Option<f64>,
    /// "Drop level": the meter of the easier chart the song finished on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dropped_to: Option<i32>,
    /// Levels changed to on the pause card (the result is then `unsaved`
    /// and says nothing about the chart in `chart`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub level_changes: Vec<LevelChange>,
    /// Changes of the song's speed after steps were judged (the score is
    /// then saved for their average speed).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rate_changes: Vec<RateChange>,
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
    /// The game's version: the rules and constants it judged and scored by.
    pub game: String,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<RatingLog>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<SkillLog>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nonstop: Option<NonstopLog>,
    /// Life (0-1) every half second of song time.
    pub life: Vec<f32>,
    /// Every judged step, hold and mine hit, in order.
    pub events: Vec<StepLog>,
    pub replay: ReplayLog,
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
            game: "1".into(),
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
                steps: "s1:0".into(),
                groovestats: "0".into(),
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
                play_style: "pad".into(),
                side: "pad".into(),
                timing: "itg".into(),
                input: "keyboard".into(),
                devices: Vec::new(),
                song_fix_ms: 0.0,
                audio_device: "Speakers".into(),
                audio_latency_ms: 20.0,
                windows: TimingWindows::default(),
                debounce_ms: 20,
                noteskin: "cyber".into(),
                background_brightness: 0.5,
            },
            result: ResultLog {
                percent: 95.5,
                grade: "AA".into(),
                failed: false,
                failed_at: None,
                away: 0.0,
                abandoned: false,
                left_early: None,
                dropped_to: None,
                level_changes: Vec::new(),
                rate_changes: Vec::new(),
                judgments: [1, 2, 3, 4, 5, 6],
                holds_ok: 1,
                holds_ng: 0,
                max_combo: 9,
                steps_hit: 15,
                mean_offset_ms: 3.0,
                median_abs_offset_ms: 9.0,
                unsaved: false,
            },
            rating: Some(RatingLog::new(
                (9.123, 8.5, 9.0),
                Some(&[0.5; stepcraft_chart::rating::N_FEATURES]),
            )),
            skill: None,
            nonstop: None,
            life: vec![0.5, 0.51234],
            events: vec![
                StepLog::tap(1.0, 96, 0, TapJudgment::Perfect, Some(12.345)),
                StepLog::tap(1.5, 108, 1, TapJudgment::Miss, None),
                StepLog::hold(2.0, 144, 2, false, HoldResult::Held),
                StepLog::mine(3.0, 208, 3),
            ],
            replay: ReplayLog {
                charts: vec![ChartPlayed::new(None, 3, 255)],
                pauses: vec![PauseLog::new(2, 9.0, 6.0, 12.34)],
                presses: vec![
                    PressLog::new(1.0123456, 0, PressKind::Down, -0.5),
                    PressLog::new(1.1, 0, PressKind::Up, 0.0123),
                    PressLog::new(9.0, 2, PressKind::PausedDown, 0.0),
                ],
            },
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
        assert_eq!(v["events"][1]["r"], 108);
        assert_eq!(v["rating"]["overall"], 9.12);
        assert_eq!(v["rating"]["features"]["ln_load_p90"], 0.5);
        assert_eq!(v["setup"]["play_style"], "pad");
        assert_eq!(
            v["replay"],
            serde_json::json!({
                "charts": [{
                    "chart": 3, "steps": "", "groovestats": "", "offset": 0.0,
                    "seed": "00000000000000ff"
                }],
                "pauses": [{"i": 2, "t": 9.0, "to": 6.0, "seconds": 12.3}],
                "presses": [[1.01235, 0, 1], [1.1, 0, 0, 0.0123], [9.0, 2, 3]]
            })
        );
    }
}
