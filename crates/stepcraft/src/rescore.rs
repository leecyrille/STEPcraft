//! Scores a play under another timing (Settings > Game & menus "Timing") from
//! its judged events: every play is saved under all of them, and the bests
//! from before that are worked out from the play log once.
//!
//! Each step is judged again by its offset. Holds, rolls and mines count as
//! they went in the play, as do misses: which presses a wider window would
//! have caught isn't known from the events.

use std::collections::BTreeMap;

use stepcraft_config::{ConfigStore, JudgeTiming, PlayStyle, Score, ScoreKey, SpeedTier};
use stepcraft_gameplay::{
    ChartTotals, GradeConfig, HoldResult, JudgeEvent, ScoreKeeper, ScoreWeights, TapJudgment,
    TimingWindows,
};

use crate::moments::{self, Judged, Rates};
use crate::playlog::StepLog;

/// The windows of a timing.
pub fn windows(t: JudgeTiming) -> TimingWindows {
    match t {
        JudgeTiming::Itg => TimingWindows::ITG,
        JudgeTiming::Ddr => TimingWindows::DDR,
        JudgeTiming::Stepmania => TimingWindows::STEPMANIA,
    }
}

/// A play's judged events, ready to be scored.
#[derive(Debug, Clone, Default)]
pub struct Played {
    /// Each row's steps, in order.
    rows: Vec<Vec<Judged>>,
    holds: Vec<HoldResult>,
    mines: usize,
}

impl Played {
    /// `events` as `(event, k, t)` in [`StepLog`]'s terms; `windows` are the
    /// real-time ones it was played with.
    fn new<'a>(
        steps: &[Judged],
        others: impl Iterator<Item = &'a str>,
        rates: &Rates,
        windows: &TimingWindows,
    ) -> Played {
        let rows = moments::rows(steps, rates, windows.boo_window());
        let mut p = Played {
            rows: rows
                .into_values()
                .map(|r| r.into_iter().map(|(_, j)| j).collect())
                .collect(),
            ..Played::default()
        };
        for k in others {
            match k {
                "OK" | "RollOK" => p.holds.push(HoldResult::Held),
                "NG" | "RollNG" => p.holds.push(HoldResult::LetGo),
                "HoldMiss" | "RollMiss" => p.holds.push(HoldResult::Missed),
                "Mine" => p.mines += 1,
                _ => {}
            }
        }
        p
    }

    /// The events up to song time `end`.
    pub fn of(events: &[StepLog], end: f64, rates: &Rates, windows: &TimingWindows) -> Played {
        let events = || events.iter().filter(|e| f64::from(e.t) <= end);
        let steps: Vec<Judged> = events().filter_map(Judged::of).collect();
        Played::new(&steps, events().map(|e| e.k), rates, windows)
    }

    /// The score under `windows`, or as it was judged.
    fn keep(&self, windows: Option<&TimingWindows>) -> ScoreKeeper {
        let judge = |s: &Judged| match (windows, s.offset) {
            (Some(w), Some(ms)) => w.judge(ms / 1000.0).unwrap_or(TapJudgment::Boo),
            _ => s.judgment,
        };
        // Everything was judged, so what was judged is the whole chart.
        let totals = ChartTotals {
            step_rows: self.rows.len() as u32,
            steps: self.rows.iter().map(|r| r.len() as u32).sum(),
            holds: self.holds.len() as u32,
            rolls: 0,
            mines: self.mines as u32,
        };
        let mut k = ScoreKeeper::new(totals, ScoreWeights::default(), GradeConfig::default());
        for row in &self.rows {
            // A miss, or judged by the last step.
            let judgment = if row.iter().any(|s| s.judgment == TapJudgment::Miss) {
                TapJudgment::Miss
            } else {
                row.iter()
                    .max_by(|a, b| a.offset.unwrap_or(0.0).total_cmp(&b.offset.unwrap_or(0.0)))
                    .map_or(TapJudgment::Miss, judge)
            };
            k.apply(&JudgeEvent::Row {
                time: 0.0,
                row: 0,
                judgment,
                notes: row.len() as u32,
            });
        }
        for &result in &self.holds {
            k.apply(&JudgeEvent::Hold {
                time: 0.0,
                column: 0,
                row: 0,
                roll: false,
                result,
            });
        }
        for _ in 0..self.mines {
            k.apply(&JudgeEvent::Mine {
                time: 0.0,
                column: 0,
                row: 0,
                hit: true,
            });
        }
        k
    }

    /// What a score of `accuracy` (0-1) becomes under `windows`: the points
    /// gained or lost, out of as many as that score was (a song that stopped
    /// at a fail counts its unplayed steps).
    pub fn accuracy(&self, accuracy: f64, windows: &TimingWindows) -> f64 {
        self.moved(accuracy, &self.keep(Some(windows)))
    }

    fn moved(&self, accuracy: f64, now: &ScoreKeeper) -> f64 {
        let was = self.keep(None);
        let points = was.dance_points() as f64;
        let possible = if accuracy > 0.0 && points > 0.0 {
            points / accuracy
        } else {
            was.possible_dance_points() as f64
        };
        if possible <= 0.0 {
            return accuracy;
        }
        (accuracy + (now.dance_points() as f64 - points) / possible).clamp(0.0, 1.0)
    }

    /// `score` as it would have been under `windows`.
    pub fn score(&self, score: &Score, windows: &TimingWindows) -> Score {
        let k = self.keep(Some(windows));
        let c = k.counts();
        Score {
            percent: self.moved(score.percent / 100.0, &k) * 100.0,
            marvelous: c.marvelous,
            perfect: c.perfect,
            great: c.great,
            good: c.good,
            boo: c.boo,
            miss: c.miss,
            max_combo: k.max_combo(),
            grade: k.grade(score.failed).label().to_string(),
            ..score.clone()
        }
    }
}

/// `score`, made under `timing`, and what it is under the others.
pub fn under_all(score: &Score, timing: JudgeTiming, played: &Played) -> Vec<(JudgeTiming, Score)> {
    JudgeTiming::ALL
        .into_iter()
        .map(|t| {
            let s = if t == timing {
                score.clone()
            } else {
                played.score(score, &windows(t))
            };
            (t, s)
        })
        .collect()
}

/// A saved play in the log: whose, on what, its StepMania score and what it
/// is under each timing.
struct Logged {
    profile: String,
    key: ScoreKey,
    scores: Vec<(JudgeTiming, Score)>,
}

fn read(line: &str) -> Option<Logged> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let (chart, setup, result) = (&v["chart"], &v["setup"], &v["result"]);
    let n = |v: &serde_json::Value| v.as_u64().unwrap_or(0) as u32;
    let changed = result["level_changes"]
        .as_array()
        .is_some_and(|c| !c.is_empty());
    if result["unsaved"].as_bool().unwrap_or(false) || !result["left_early"].is_null() || changed {
        return None;
    }
    let events = v["events"].as_array()?;
    let steps: Vec<Judged> = events.iter().filter_map(Judged::from_json).collect();
    let rates = moments::rates_of(&v);
    let played_with = moments::windows_of(&v);
    let others = events.iter().filter_map(|e| e["k"].as_str());
    let played = Played::new(&steps, others, &rates, &played_with);
    let rate = moments::average_rate(&steps, &rates);
    let rate_mod = rates.len() > 1 || !crate::speed::is_normal(rate);
    let j = |k: usize| n(&result["judgments"][k]);
    let score = Score {
        percent: result["percent"].as_f64()?.clamp(0.0, 100.0),
        marvelous: j(0),
        perfect: j(1),
        great: j(2),
        good: j(3),
        boo: j(4),
        miss: j(5),
        ok: n(&result["holds_ok"]),
        ng: n(&result["holds_ng"]),
        max_combo: n(&result["max_combo"]),
        failed: result["failed"].as_bool().unwrap_or(false),
        grade: result["grade"].as_str().unwrap_or_default().to_string(),
        speed_mod: setup["speed_mod"].as_str().map(str::to_string),
        music_rate: rate_mod.then_some(rate as f32),
        achieved: v["time"].as_u64()?,
    };
    let timing = moments::timing_of(&v);
    let text = |v: &serde_json::Value| v.as_str().map(str::to_string);
    Some(Logged {
        profile: text(&v["profile"])?,
        key: ScoreKey {
            song: text(&chart["song"])?,
            style: text(&chart["style"])?,
            difficulty: text(&chart["difficulty"])?,
            rate_mod,
            speed: SpeedTier::Any,
            side: Some(moments::side_of(&v)),
        },
        scores: under_all(&score, timing, &played),
    })
}

fn skill_plays<'a>(store: &'a ConfigStore, player: &str) -> &'a [stepcraft_config::SkillPlay] {
    let of = store.profile().players.get(player);
    of.map_or(&[], |d| &d.skill)
}

/// Works out the bests under ITG and DDR timing where they are missing: the
/// first time, and for plays an older version of the game has added since.
/// The StepMania ones in `profile.toml` aren't touched, and only charts that
/// have one get one. Plays are scored again from the play log; a best that
/// isn't in it is estimated ([`crate::skill::under`]). Returns whether there
/// was anything to do.
pub fn fill_saved(store: &mut ConfigStore) -> bool {
    let p = store.profile();
    let id = |e: &stepcraft_config::ScoreEntry| (e.profile.clone(), e.key.clone());
    let stepmania: BTreeMap<_, _> = p.scores.iter().map(|e| (id(e), &e.score)).collect();
    let has = |of: &[stepcraft_config::ScoreEntry]| {
        let have: std::collections::BTreeSet<_> = of.iter().map(id).collect();
        stepmania.keys().all(|k| have.contains(k))
    };
    let newer = stepmania.values().any(|s| s.achieved > p.timed.seen);
    if !newer && has(&p.timed.itg) && has(&p.timed.ddr) {
        return false;
    }
    let started = std::time::Instant::now();
    let mut logged = Vec::new();
    for path in moments::log_files(store.dir()) {
        match std::fs::read_to_string(&path) {
            Ok(text) => logged.extend(text.lines().filter_map(read)),
            Err(e) => log::warn!("can't read {}: {e}", path.display()),
        }
    }
    for l in &mut logged {
        l.profile = store.launchers().current_name(&l.profile).to_string();
        // Moved to the other side after the song.
        let plays = skill_plays(store, &l.profile);
        let at = l.scores[0].1.achieved;
        if let Some(s) = plays.iter().find(|s| s.at.abs_diff(at) <= 2) {
            l.key.side = Some(PlayStyle::of(s.keyboard));
        }
    }
    let (mut scored, mut estimated) = (0, 0);
    let saved = store.update_timed_scores(|p| {
        let known: Vec<_> = p.scores.clone();
        let on = |l: &Logged, e: &stepcraft_config::ScoreEntry| {
            let any = ScoreKey {
                speed: SpeedTier::Any,
                ..e.key.clone()
            };
            e.profile == l.profile && any == l.key
        };
        for l in logged {
            if !known.iter().any(|e| on(&l, e)) {
                continue;
            }
            scored += 1;
            for (t, s) in l.scores {
                if t != JudgeTiming::Stepmania {
                    p.under(t, |p| p.record_score_tiers(&l.profile, l.key.clone(), s));
                }
            }
        }
        for t in [JudgeTiming::Itg, JudgeTiming::Ddr] {
            p.under(t, |p| {
                for e in &known {
                    if p.best_for(&e.profile, &e.key).is_none() {
                        estimated += 1;
                        let percent = e.score.percent / 100.0;
                        let score = Score {
                            percent: crate::skill::under(percent, &windows(t)) * 100.0,
                            ..e.score.clone()
                        };
                        p.record_score(&e.profile, e.key.clone(), score);
                    }
                }
            });
        }
        let last = known.iter().map(|e| e.score.achieved).max().unwrap_or(0);
        p.timed.seen = p.timed.seen.max(last);
    });
    match saved {
        Ok(()) => log::info!(
            "bests under ITG and DDR timing: {scored} plays from the play log, {estimated} estimated, {:.0?}",
            started.elapsed()
        ),
        Err(e) => log::warn!("bests under ITG and DDR timing: {e}"),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(r: i32, c: u8, k: &'static str, o: f32) -> StepLog {
        StepLog {
            t: r as f32 / 48.0,
            r,
            c,
            k,
            o: (k != "Miss").then_some(o),
        }
    }

    /// Judged by StepMania's timing: 8 of 18 points.
    fn song() -> Vec<StepLog> {
        vec![
            tap(48, 0, "W1", 23.5),
            // A jump goes by its later step.
            tap(96, 1, "W1", -5.0),
            tap(96, 2, "W4", 100.0),
            tap(144, 3, "W2", 45.0),
            tap(192, 0, "Miss", 0.0),
            StepLog::hold(4.5, 200, 1, false, HoldResult::Held),
            tap(240, 0, "W5", 170.0),
        ]
    }

    fn score() -> Score {
        Score {
            percent: 8.0 / 18.0 * 100.0,
            speed_mod: Some("1X".into()),
            achieved: 100,
            ok: 1,
            ..Score::default()
        }
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    }

    #[test]
    fn a_play_is_judged_again_by_its_offsets() {
        let windows = TimingWindows::STEPMANIA;
        let p = Played::of(&song(), f64::INFINITY, &[(0.0, 1.0)], &windows);
        let all = under_all(&score(), JudgeTiming::Stepmania, &p);
        let of = |t| &all.iter().find(|(x, _)| *x == t).unwrap().1;
        assert_eq!(*of(JudgeTiming::Stepmania), score());
        let itg = of(JudgeTiming::Itg);
        // Perfect 2, Great 1 (100 ms), Great 1 (45 ms), Miss, OK 3, Boo.
        close(itg.percent, 7.0 / 18.0 * 100.0);
        assert_eq!((itg.marvelous, itg.perfect, itg.great), (0, 1, 2));
        assert_eq!((itg.boo, itg.miss, itg.max_combo), (1, 1, 4));
        assert_eq!((itg.ok, itg.achieved), (1, 100));
        let ddr = of(JudgeTiming::Ddr);
        close(ddr.percent, 7.0 / 18.0 * 100.0 - 100.0 / 18.0);
        assert_eq!((ddr.perfect, ddr.great, ddr.good), (1, 1, 1));
        // A song that stopped at a fail: 8 points of 36.
        close(p.accuracy(8.0 / 36.0, &TimingWindows::ITG), 7.0 / 36.0);
    }

    #[test]
    fn old_bests_are_scored_again_from_the_log_once() {
        let dir = tempfile::tempdir().unwrap();
        let open = || ConfigStore::open_with_platform(dir.path(), "windows").unwrap();
        let key = |song: &str| ScoreKey {
            song: song.into(),
            style: "dance-single".into(),
            difficulty: "Hard".into(),
            rate_mod: false,
            speed: SpeedTier::Any,
            side: Some(PlayStyle::Pad),
        };
        let mut store = open();
        store
            .set("settings.gameplay.timing", serde_json::json!("stepmania"))
            .unwrap();
        for song in ["P/logged", "P/lost"] {
            store.record_score("Ann", key(song), score()).unwrap();
        }
        // The profile as an older version of the game leaves it.
        std::fs::remove_file(dir.path().join("timing-scores.json")).unwrap();
        let line = |id: &str, time: u64| {
            let events = serde_json::to_string(&song()).unwrap();
            format!(
                r#"{{"v":8,"time":{time},"profile":"Ann","chart":{{"song":"{id}","style":"dance-single","difficulty":"Hard"}},"setup":{{"speed_mod":"1X","music_rate":1.0}},"result":{{"percent":44.44,"failed":false,"unsaved":false,"judgments":[1,1,0,1,1,1],"holds_ok":1,"holds_ng":0,"max_combo":1}},"events":{events}}}"#
            )
        };
        std::fs::create_dir_all(dir.path().join("plays")).unwrap();
        // The last one has no best saved (deleted since): it gets none.
        let log = [line("P/logged", 100), line("P/gone", 90), "no line".into()];
        std::fs::write(dir.path().join("plays/2026-12.jsonl"), log.join("\n")).unwrap();
        // Fills the speed tiers first, as any start does.
        open();
        let saved = std::fs::read(dir.path().join("profile.toml")).unwrap();

        let mut store = open();
        assert!(fill_saved(&mut store));
        assert!(!fill_saved(&mut store));
        assert!(std::fs::read(dir.path().join("profile.toml")).unwrap() == saved);
        let mut store = open();
        assert!(!fill_saved(&mut store));
        let best = |store: &ConfigStore, song: &str| {
            let p = store.profile();
            p.best_for("Ann", &key(song)).map(|s| s.percent)
        };
        assert_eq!(best(&store, "P/logged"), Some(score().percent));
        store
            .set("settings.gameplay.timing", serde_json::json!("itg"))
            .unwrap();
        assert!((best(&store, "P/logged").unwrap() - 7.0 / 18.0 * 100.0).abs() < 0.01);
        let one_x = ScoreKey {
            speed: SpeedTier::OneX,
            ..key("P/logged")
        };
        assert!(store.profile().best_for("Ann", &one_x).is_some());
        // Not in the log: estimated.
        let lost = best(&store, "P/lost").unwrap();
        assert!((lost - score().percent).abs() < 2.0 && lost != score().percent);
        assert_eq!(best(&store, "P/gone"), None);
    }
}
