//! Measures plays up close for the skill rating and the player's abilities
//! ([`stepcraft_gameplay::moments`]): the song just played, and once the ones
//! already in the play log.
//!
//! Both go through the same judged events, so a play measures the same from
//! memory as from its log line.

use std::collections::BTreeMap;
use std::path::Path;

use stepcraft_config::{ConfigStore, Modifiers, Moments, SkillPlay};
use stepcraft_gameplay::moments::{measure, Step};
use stepcraft_gameplay::{ChartStyle, TimingWindows};

use crate::playlog::StepLog;

/// Hits needed before a song's steady offset can be told.
pub const STEADY_MIN_HITS: usize = 20;
/// The largest steady offset taken out (ms).
pub const STEADY_MAX_MS: f64 = 50.0;
/// Fewer moments than this say too little about a song left early.
pub const LEFT_EARLY_MOMENTS: usize = 5;

/// A judged step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Judged {
    /// Song time it was judged at.
    pub t: f64,
    /// Its chart row (`None` in the oldest log lines).
    pub row: Option<i32>,
    pub col: u8,
    /// Boo or missed.
    pub lost: bool,
    /// Its offset in real ms, `None` when missed.
    pub offset: Option<f64>,
}

impl Judged {
    /// `k` as in [`StepLog::k`]; `None` for holds and mines.
    fn new(t: f64, row: Option<i32>, col: u8, k: &str, offset: Option<f64>) -> Option<Judged> {
        let miss = k == "Miss";
        let tap = miss || matches!(k, "W1" | "W2" | "W3" | "W4" | "W5");
        tap.then_some(Judged {
            t,
            row,
            col,
            lost: miss || k == "W5",
            offset: offset.filter(|_| !miss),
        })
    }

    pub fn of(e: &StepLog) -> Option<Judged> {
        Judged::new(f64::from(e.t), Some(e.r), e.c, e.k, e.o.map(f64::from))
    }
}

/// The song's speed over the song: `(from song time, music rate)`, in order.
pub type Rates = [(f64, f64)];

fn rate_at(rates: &Rates, t: f64) -> f64 {
    rates
        .iter()
        .rev()
        .find(|r| r.0 <= t)
        .or(rates.first())
        .map_or(1.0, |r| r.1.max(0.1))
}

/// Real seconds from song time 0 to `t`.
pub fn real_time(rates: &Rates, t: f64) -> f64 {
    let Some(first) = rates.first() else {
        return t;
    };
    // The first speed holds before its time, too.
    let (mut at, mut rate, mut real) = (first.0, first.1.max(0.1), first.0 / first.1.max(0.1));
    for &(from, next) in &rates[1..] {
        if from >= t {
            break;
        }
        real += (from - at) / rate;
        (at, rate) = (from, next.max(0.1));
    }
    real + (t - at) / rate
}

/// The rows of a play as the model reads them: when each was due, its share
/// of the points and its offset, the song's steady offset (the median of its
/// hits) taken out. `windows` are the real-time ones.
pub fn steps(events: &[Judged], rates: &Rates, windows: &TimingWindows) -> Vec<Step> {
    // When each step was due. A miss is judged as the last window closes.
    let miss = windows.boo + windows.add;
    let due = |e: &Judged| e.t - e.offset.map_or(miss, |o| o / 1000.0) * rate_at(rates, e.t);
    let mut events: Vec<(f64, &Judged)> = events.iter().map(|e| (due(e), e)).collect();
    events.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Rows, by number, or by time where the log has none.
    let mut rows: BTreeMap<i32, Vec<(f64, &Judged)>> = BTreeMap::new();
    let (mut n, mut last) = (0, f64::MIN);
    for (t, e) in events {
        if t - last > if e.offset.is_none() { 0.03 } else { 0.008 } {
            n += 1;
            last = t;
        }
        rows.entry(e.row.unwrap_or(n)).or_default().push((t, e));
    }
    let mut hits: Vec<f64> = rows.values().flatten().filter_map(|e| e.1.offset).collect();
    hits.sort_by(f64::total_cmp);
    let steady = if hits.len() < STEADY_MIN_HITS {
        0.0
    } else {
        hits[hits.len() / 2].clamp(-STEADY_MAX_MS, STEADY_MAX_MS)
    };
    let mut out: Vec<Step> = rows
        .values()
        .map(|row| {
            let missed = row.iter().any(|e| e.1.offset.is_none());
            // Judged by its last step.
            let last = row
                .iter()
                .filter_map(|e| e.1.offset)
                .fold(f64::MIN, f64::max);
            let offset = (!missed).then_some(last - steady);
            Step {
                time: real_time(rates, row[0].0),
                cols: row.iter().fold(0, |c, e| c | 1 << (e.1.col & 31)),
                points: offset.map_or(0.0, |o| points(o, windows) / 3.0),
                lost: row.iter().any(|e| e.1.lost),
                offset,
            }
        })
        .collect();
    out.sort_by(|a, b| a.time.total_cmp(&b.time));
    out
}

/// The percent score's points for a step (Marvelous 3, Perfect 2, Great 1).
pub fn points(offset_ms: f64, windows: &TimingWindows) -> f64 {
    let s = offset_ms.abs() / 1000.0 - windows.add;
    [windows.marvelous, windows.perfect, windows.great]
        .iter()
        .filter(|w| s <= **w)
        .count() as f64
}

/// The accuracy (0-1) over the rows played.
pub fn accuracy(steps: &[Step]) -> f64 {
    steps.iter().map(|s| s.points).sum::<f64>() / steps.len().max(1) as f64
}

/// A play in the log, as far as it is needed here.
struct Logged {
    time: u64,
    play: SkillPlay,
    /// The level or speed was changed on the way: the skill didn't learn from it
    /// before moments.
    changed: bool,
}

/// Reads one line of the play log.
fn read(line: &str, windows: &TimingWindows) -> Option<(String, Logged)> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let f = |v: &serde_json::Value| v.as_f64();
    let events: Vec<Judged> = v["events"]
        .as_array()?
        .iter()
        .filter_map(|e| {
            Judged::new(
                f(&e["t"])?,
                e["r"].as_i64().map(|r| r as i32),
                e["c"].as_u64()? as u8,
                e["k"].as_str()?,
                f(&e["o"]),
            )
        })
        .collect();
    let (chart, setup, result) = (&v["chart"], &v["setup"], &v["result"]);
    let style = chart["style"].as_str()?;
    let columns = if style == "dance-double" { 8 } else { 4 };
    let rate = f(&setup["music_rate"]).unwrap_or(1.0);
    let list = |k: &str| result[k].as_array().map_or(&[][..], Vec::as_slice);
    let mut rates = vec![(0.0, rate)];
    let changes = list("rate_changes").iter();
    rates.extend(changes.filter_map(|c| Some((f(&c["t"])?, f(&c["rate"])?))));
    let steps = steps(&events, &rates, windows);
    // As the game rates it: at the average speed over the steps.
    let rate = match events.len() {
        0 => rate,
        n if rates.len() > 1 => {
            crate::speed::tidy(events.iter().map(|e| rate_at(&rates, e.t)).sum::<f64>() / n as f64)
        }
        _ => rate,
    };
    let time = v["time"].as_u64()?;
    let mods: Modifiers = serde_json::from_value(setup["mods"].clone()).unwrap_or_default();
    let moments: stepcraft_config::Moments = measure(&steps, columns);
    // Left after a few steps: logged, but too little to learn from.
    let enough = result["left_early"].is_null() || moments.moments.len() >= LEFT_EARLY_MOMENTS;
    let changed = (rates.len() > 1 || !list("level_changes").is_empty())
        && enough
        && !result["abandoned"].as_bool().unwrap_or(false)
        && !mods.changes_difficulty();
    let axis = |k: &str| f(&v["rating"][k]).or(f(&chart["meter"])).unwrap_or(0.0);
    let (o, fi, t) =
        crate::skill::at_rate((axis("overall"), axis("fitness"), axis("technical")), rate);
    let on = |k: &str| setup[k].as_str().unwrap_or_default();
    let play = SkillPlay {
        at: time,
        chart: format!(
            "{}|{style}|{}",
            chart["song"].as_str()?,
            chart["difficulty"].as_str()?
        ),
        overall: o as f32,
        fitness: fi as f32,
        technical: t as f32,
        accuracy: accuracy(&steps) as f32,
        failed: result["failed"].as_bool().unwrap_or(false),
        keyboard: match on("input") {
            "keyboard" => true,
            "pad" => false,
            _ => on("play_style") == "keyboard",
        },
        weight: crate::skill::rate_weight(rate),
        moments: Some(moments.into()),
        ..SkillPlay::default()
    };
    let name = v["profile"].as_str()?.to_string();
    Some((
        name,
        Logged {
            time,
            play,
            changed,
        },
    ))
}

/// Measures the saved skill plays that have no moments yet from the play
/// log: all of them the first time (and after the measuring changed), then
/// only plays an older version of the game has added since. The first time,
/// songs whose level or speed was changed on the way join in, too: they had no
/// score to learn from, but they have moments. Returns whether anything changed.
pub fn measure_saved(store: &mut ConfigStore) -> bool {
    let first = !store.has_moments();
    let lacking = store.profile().players.values().any(|d| {
        let known = d.skill.iter().rposition(|s| s.moments.is_some());
        d.skill.len() > known.map_or(0, |k| k + 1)
    });
    if !lacking {
        return false;
    }
    let started = std::time::Instant::now();
    let windows = windows_of(store);
    let mut logged: BTreeMap<String, Vec<Logged>> = BTreeMap::new();
    let oldest = store
        .profile()
        .players
        .values()
        .flat_map(|d| &d.skill)
        .filter(|s| s.moments.is_none())
        .map(|s| s.at)
        .min()
        .unwrap_or(0);
    for path in log_files(store.dir()) {
        // A month's file is last written after its last play.
        let written = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(u64::MAX, |d| d.as_secs());
        if written.saturating_add(86_400) < oldest {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            log::warn!("can't read {}", path.display());
            continue;
        };
        for (name, l) in text.lines().filter_map(|l| read(l, &windows)) {
            logged.entry(name).or_default().push(l);
        }
    }
    let (mut measured, mut added) = (0, 0);
    let saved = store.update_skill_plays(|players| {
        for (name, d) in players {
            let Some(logs) = logged.get(name) else {
                continue;
            };
            for s in d.skill.iter_mut().filter(|s| s.moments.is_none()) {
                if let Some(l) = logs.iter().find(|l| l.time.abs_diff(s.at) <= 2) {
                    s.moments = l.play.moments.clone();
                    measured += 1;
                }
            }
            if first {
                for l in logs.iter().filter(|l| l.changed) {
                    if d.skill.iter().all(|s| l.time.abs_diff(s.at) > 2) {
                        d.skill.push(l.play.clone());
                        added += 1;
                    }
                }
                d.skill.sort_by_key(|s| s.at);
                let cut = d.skill.len().saturating_sub(stepcraft_config::SKILL_PLAYS);
                d.skill.drain(..cut);
            }
        }
    });
    match saved {
        Ok(()) => log::info!(
            "skill: measured {measured} plays from the play log, added {added} (level changed mid-song), {:.0?}",
            started.elapsed()
        ),
        Err(e) => log::warn!("skill moments: {e}"),
    }
    true
}

/// The play log's files, oldest first.
fn log_files(config_dir: &Path) -> Vec<std::path::PathBuf> {
    let mut files: Vec<_> = std::fs::read_dir(config_dir.join("plays"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    files.sort();
    files
}

/// The timing windows the store's settings give.
fn windows_of(store: &ConfigStore) -> TimingWindows {
    crate::screens::gameplay::windows_from(&store.settings().gameplay.judge_windows)
}

/// The columns of a chart style.
pub fn columns_of(style: ChartStyle) -> u8 {
    match style {
        ChartStyle::Double => 8,
        ChartStyle::Single => 4,
    }
}

/// What a play looked like up close.
pub fn of_events(
    events: &[StepLog],
    rates: &Rates,
    windows: &TimingWindows,
    style: ChartStyle,
) -> (Vec<Step>, Moments) {
    let judged: Vec<Judged> = events.iter().filter_map(Judged::of).collect();
    let steps = steps(&judged, rates, windows);
    let moments = measure(&steps, columns_of(style));
    (steps, moments)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    }

    fn windows() -> TimingWindows {
        let dir = tempfile::tempdir().unwrap();
        windows_of(&ConfigStore::open_with_platform(dir.path(), "windows").unwrap())
    }

    #[test]
    fn real_time_follows_the_speed() {
        close(real_time(&[(0.0, 1.0)], 12.0), 12.0);
        close(real_time(&[(0.0, 0.5)], 12.0), 24.0);
        close(real_time(&[(0.0, 0.5)], -1.0), -2.0);
        let slowed = [(0.0, 1.0), (10.0, 0.8), (18.0, 0.5)];
        close(real_time(&slowed, 5.0), 5.0);
        close(real_time(&slowed, 14.0), 15.0);
        close(real_time(&slowed, 19.0), 22.0);
        close(rate_at(&slowed, 10.0), 0.8);
        close(rate_at(&slowed, 9.9), 1.0);
    }

    #[test]
    fn steps_come_from_judged_events() {
        let w = windows();
        let miss = w.boo + w.add;
        let ev = |t, row, col, k: &str, o| Judged::new(t, Some(row), col, k, o);
        assert!(ev(1.0, 0, 0, "Held", None).is_none());
        let events = [
            ev(1.0 + 0.005, 48, 0, "W1", Some(5.0)),
            // A jump, judged by its later step.
            ev(2.0, 96, 1, "W1", Some(0.0)),
            ev(2.0 + 0.160, 96, 2, "W5", Some(160.0)),
            // Missed: judged late, due at 3.
            ev(3.0 + miss, 144, 3, "Miss", None),
            // Hit before the miss was noticed.
            ev(3.1, 149, 0, "W1", Some(0.0)),
        ]
        .map(Option::unwrap);
        let s = steps(&events, &[(0.0, 1.0)], &w);
        assert_eq!(s.len(), 4);
        for (s, t) in s.iter().zip([1.0, 2.0, 3.0, 3.1]) {
            close(s.time, t);
        }
        assert_eq!(s[1].cols, 0b110);
        assert!(s[1].lost && s[1].points == 0.0);
        assert!(s[2].lost && s[2].offset.is_none());
        close(s[0].points, 1.0);
        close(accuracy(&s), 0.5);
        // The oldest log lines have no row numbers.
        let old = events.map(|e| Judged { row: None, ..e });
        assert_eq!(steps(&old, &[(0.0, 1.0)], &w), s);
    }

    /// A log line of a steady stream, `gap` song seconds apart.
    fn line(time: u64, setup: &str, result: &str, gap: f64) -> String {
        let events: Vec<String> = (0..200)
            .map(|i| {
                let t = 1.0 + f64::from(i) * gap;
                format!(r#"{{"t":{t:.3},"r":{i},"c":{},"k":"W2","o":0.0}}"#, i % 4)
            })
            .collect();
        format!(
            r#"{{"v":7,"time":{time},"profile":"Ann","chart":{{"song":"P/S{time}","style":"dance-single","difficulty":"Hard","meter":9}},"rating":{{"overall":8.0,"fitness":7.0,"technical":6.0}},"setup":{{{setup}}},"result":{{"failed":false{result}}},"events":[{}]}}"#,
            events.join(",")
        )
    }

    #[test]
    fn a_speed_change_counts_from_its_time() {
        let w = windows();
        let level = |setup: &str, result: &str| {
            let (name, l) = read(&line(100, setup, result, 0.125), &w).unwrap();
            assert_eq!(name, "Ann");
            let m = l.play.moments.unwrap();
            let levels: Vec<f32> = m.moments.iter().map(|m| m.0).collect();
            (l.changed, levels)
        };
        let (changed, full) = level(r#""music_rate":1.0"#, "");
        assert!(!changed);
        let (_, half) = level(r#""music_rate":0.5"#, "");
        let slowed = r#","rate_changes":[{"t":13.0,"rate":0.5}]"#;
        let (changed, mixed) = level(r#""music_rate":1.0"#, slowed);
        assert!(changed);
        // Rated as a song at the average speed.
        let of = |result: &str| {
            let l = read(&line(100, "", result, 0.125), &w).unwrap().1;
            l.play.overall
        };
        assert!(of(slowed) < of("") - 1.0);
        let (first, last) = (mixed[0], *mixed.last().unwrap());
        assert!((first - full[0]).abs() < 0.3, "{first} {full:?}");
        assert!(
            (last - *half.last().unwrap()).abs() < 0.3,
            "{last} {half:?}"
        );
        assert!(first > last + 2.0);
    }

    #[test]
    fn saved_plays_are_measured_from_the_log_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConfigStore::open_with_platform(dir.path(), "windows").unwrap();
        for at in [100, 300, 500] {
            let play = SkillPlay {
                at,
                overall: 8.0,
                accuracy: 0.7,
                ..SkillPlay::default()
            };
            store.record_skill_play("Ann", play).unwrap();
        }
        // As an older version of the game leaves it.
        std::fs::remove_file(dir.path().join("skill-moments.json")).unwrap();
        let changed = r#","level_changes":[{"t":9.0,"chart":1,"meter":7}]"#;
        let log = [
            line(101, "", "", 0.2),
            line(200, "", changed, 0.2),
            line(300, "", "", 0.2),
            "not a line".to_string(),
        ];
        std::fs::create_dir_all(dir.path().join("plays")).unwrap();
        std::fs::write(dir.path().join("plays/2026-12.jsonl"), log.join("\n")).unwrap();

        let mut store = ConfigStore::open_with_platform(dir.path(), "windows").unwrap();
        assert!(measure_saved(&mut store));
        let store = ConfigStore::open_with_platform(dir.path(), "windows").unwrap();
        let plays = &store.profile().players["Ann"].skill;
        let at: Vec<u64> = plays.iter().map(|s| s.at).collect();
        assert_eq!(at, [100, 200, 300, 500]);
        let known: Vec<bool> = plays.iter().map(|s| s.moments.is_some()).collect();
        assert_eq!(known, [true, true, true, false]);
        // The score it was saved with stays.
        assert_eq!(plays[0].accuracy, 0.7);
        assert_eq!(plays[1].chart, "P/S200|dance-single|Hard");
    }
}
