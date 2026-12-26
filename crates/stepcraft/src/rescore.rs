//! Scores a play under another timing (Settings > Game & menus "Timing") from
//! its judged events: every play is saved under all of them, and the bests
//! from before that are worked out from the play log once.
//!
//! Each step is judged again by its offset. Holds, rolls and mines count as
//! they went in the play, as do misses: which presses a wider window would
//! have caught isn't known from the events.

use std::collections::{BTreeMap, HashMap};

use stepcraft_config::{
    ConfigStore, JudgeTiming, PlayStyle, Score, ScoreEntry, ScoreKey, SpeedTier,
};
use stepcraft_gameplay::{
    ChartTotals, GradeConfig, HoldResult, JudgeEvent, ScoreKeeper, ScoreWeights, TapJudgment,
    TimingWindows,
};

use crate::library::{SongLibrary, SongMeta};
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
#[derive(Clone)]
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
            // Not in lines from before Dec 26, 2026.
            steps: text(&chart["steps"]).unwrap_or_default(),
        },
        scores: under_all(&score, timing, &played),
    })
}

impl Logged {
    fn at(&self) -> u64 {
        self.scores[0].1.achieved
    }

    /// The play that made best `e`.
    fn made(&self, e: &ScoreEntry) -> bool {
        self.profile == e.profile
            && self.at().abs_diff(e.score.achieved) <= 2
            && self.same_level(&e.key)
    }

    /// On the same level of the same song, whatever its steps were.
    fn same_level(&self, k: &ScoreKey) -> bool {
        let l = &self.key;
        l.song == k.song && l.style == k.style && l.difficulty == k.difficulty
    }

    /// Counts for the same best as `e`, whatever the steps were.
    fn same_best(&self, e: &ScoreEntry) -> bool {
        let (l, k) = (&self.key, &e.key);
        self.profile == e.profile
            && self.same_level(k)
            && l.rate_mod == k.rate_mod
            && l.side == k.side
    }
}

/// Every play in the log that was saved, under the names and sides of today.
fn read_logs(store: &ConfigStore) -> Vec<Logged> {
    let mut logged: Vec<Logged> = Vec::new();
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
        let at = l.at();
        if let Some(s) = plays.iter().find(|s| s.at.abs_diff(at) <= 2) {
            l.key.side = Some(PlayStyle::of(s.keyboard));
        }
    }
    logged
}

/// Looks up which steps the bests from before Dec 26, 2026 were made on, for
/// the songs in `library`: what the play log says, else the steps the chart
/// had when it was next played, else the ones it has now. Where a chart was
/// edited since its best, the plays after that get their best from the log.
/// Returns whether there was anything to do.
pub fn stamp_steps(store: &mut ConfigStore, library: &SongLibrary) -> bool {
    let songs: HashMap<&str, &SongMeta> = library
        .songs
        .iter()
        .map(|m| (m.summary.id.as_str(), m))
        .collect();
    let now = |k: &ScoreKey| {
        let m = songs.get(k.song.as_str())?;
        let steps = m.steps_on(&k.style, &k.difficulty).next();
        steps.map(str::to_string)
    };
    let p = store.profile();
    let old: Vec<ScoreEntry> = [&p.scores, &p.timed.itg, &p.timed.ddr]
        .into_iter()
        .flatten()
        .filter(|e| e.key.steps.is_empty() && now(&e.key).is_some())
        .cloned()
        .collect();
    if old.is_empty() {
        return false;
    }
    let mut logged = read_logs(store);
    logged.retain(|l| !l.key.steps.is_empty() && old.iter().any(|e| l.same_level(&e.key)));
    let steps = |e: &ScoreEntry| {
        let current = now(&e.key)?;
        let made = logged.iter().find(|l| l.made(e));
        let next = || {
            let later = logged
                .iter()
                .filter(|l| l.same_level(&e.key) && l.at() >= e.score.achieved);
            later.min_by_key(|l| l.at())
        };
        let known = made.or_else(next).map(|l| l.key.steps.clone());
        Some(known.unwrap_or(current))
    };
    let saved = store.update_results(|p| {
        p.stamp_steps(steps);
        for l in &logged {
            if old.iter().any(|e| l.same_best(e)) {
                p.record_timed_scores(&l.profile, l.key.clone(), l.scores.clone());
            }
        }
    });
    match saved {
        Ok(()) => log::info!("looked up the steps of {} bests", old.len()),
        Err(e) => log::warn!("the steps of the bests: {e}"),
    }
    true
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
    let id = |e: &ScoreEntry| (e.profile.clone(), e.key.clone());
    let stepmania: BTreeMap<_, _> = p.scores.iter().map(|e| (id(e), &e.score)).collect();
    let has = |of: &[ScoreEntry]| {
        let have: std::collections::BTreeSet<_> = of.iter().map(id).collect();
        stepmania.keys().all(|k| have.contains(k))
    };
    let newer = stepmania.values().any(|s| s.achieved > p.timed.seen);
    if !newer && has(&p.timed.itg) && has(&p.timed.ddr) {
        return false;
    }
    let started = std::time::Instant::now();
    let logged = read_logs(store);
    let (mut scored, mut estimated) = (0, 0);
    let saved = store.update_timed_scores(|p| {
        let known: Vec<_> = p.scores.clone();
        for mut l in logged {
            // The log or the best may not say which steps it was.
            let of = known
                .iter()
                .filter(|e| l.same_best(e))
                .find(|e| e.key.steps == l.key.steps || e.key.steps.is_empty() || l.made(e));
            let Some(e) = of else { continue };
            l.key.steps.clone_from(&e.key.steps);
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
            steps: String::new(),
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

    /// A best goes to the steps it was made on, and edited steps start with
    /// only the plays made on them.
    #[test]
    fn edited_steps_start_fresh() {
        let dir = tempfile::tempdir().unwrap();
        let songs = dir.path().join("songs/P/S");
        std::fs::create_dir_all(&songs).unwrap();
        let file = |title: &str, hard: &str, easy: &str| {
            let chart = |d: &str, n: &str| format!("#NOTES:dance-single::{d}:5::{n};");
            let text = format!(
                "#TITLE:{title};#OFFSET:0;#BPMS:0=120;{}{}",
                chart("Hard", hard),
                chart("Easy", easy)
            );
            std::fs::write(songs.join("s.sm"), text).unwrap();
            SongLibrary::scan(&[dir.path().join("songs")], None)
        };
        let library = file("A", "1000\n0100\n0010\n0001", "1000\n0000\n0000\n0000");
        let was = library.songs[0].steps.clone();
        let library = file("A", "1000\n0100\n0010\n1001", "1000\n0000\n0000\n0000");
        let is = library.songs[0].steps.clone();
        assert!(was[0] != is[0] && was[1] == is[1]);

        let config = dir.path().join("config");
        let mut store = ConfigStore::open_with_platform(&config, "windows").unwrap();
        store
            .set("settings.gameplay.timing", serde_json::json!("stepmania"))
            .unwrap();
        let key = |difficulty: &str, steps: &str| ScoreKey {
            song: "P/S".into(),
            style: "dance-single".into(),
            difficulty: difficulty.into(),
            rate_mod: false,
            speed: SpeedTier::Any,
            side: Some(PlayStyle::Pad),
            steps: steps.into(),
        };
        let at = |percent: f64, achieved: u64| Score {
            percent,
            achieved,
            ..score()
        };
        // Saved before bests said which steps they are of: the play on the
        // new steps wasn't better than the one on the old.
        for (d, s) in [("Hard", at(44.44, 100)), ("Easy", at(70.0, 50))] {
            store.record_score("Ann", key(d, ""), s).unwrap();
        }
        let line = |steps: &str, time: u64, percent: f64| {
            let events = serde_json::to_string(&song()).unwrap();
            format!(
                r#"{{"v":10,"time":{time},"profile":"Ann","chart":{{"song":"P/S","style":"dance-single","difficulty":"Hard","steps":"{steps}"}},"setup":{{"speed_mod":"1X","music_rate":1.0}},"result":{{"percent":{percent},"failed":false,"unsaved":false,"judgments":[1,1,0,1,1,1],"holds_ok":1,"holds_ng":0,"max_combo":1}},"events":{events}}}"#
            )
        };
        std::fs::create_dir_all(config.join("plays")).unwrap();
        let log = [line(&was[0], 100, 44.44), line(&is[0], 200, 30.0)];
        std::fs::write(config.join("plays/2026-12.jsonl"), log.join("\n")).unwrap();

        assert!(stamp_steps(&mut store, &library));
        assert!(!stamp_steps(&mut store, &library));
        let best = |store: &ConfigStore, d: &str, steps: &str| {
            let p = store.profile();
            p.best_for("Ann", &key(d, steps)).map(|s| s.percent)
        };
        assert_eq!(best(&store, "Hard", &was[0]), Some(44.44));
        assert_eq!(best(&store, "Hard", &is[0]), Some(30.0));
        // Steps that didn't change keep their best.
        assert_eq!(best(&store, "Easy", &is[1]), Some(70.0));

        // Edited again: nothing yet, and the first play is a best. Another
        // title changes nothing.
        let library = file("A", "0100\n0100\n0010\n1001", "1000\n0000\n0000\n0000");
        let new = library.songs[0].steps[0].clone();
        assert_eq!(best(&store, "Hard", &new), None);
        assert!(store.profile().record(&key("Hard", &new)).is_none());
        let o = store.record_score("Ann", key("Hard", &new), at(10.0, 300));
        let o = o.unwrap();
        assert!(o.new_best && o.new_record && o.previous_best.is_none());
        let library = file("B", "0100\n0100\n0010\n1001", "1000\n0000\n0000\n0000");
        assert_eq!(library.songs[0].steps[0], new);

        // It all survives a restart.
        let store = ConfigStore::open_with_platform(&config, "windows").unwrap();
        assert_eq!(best(&store, "Hard", &was[0]), Some(44.44));
        assert_eq!(best(&store, "Hard", &new), Some(10.0));
    }
}
