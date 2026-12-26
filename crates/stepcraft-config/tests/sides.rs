//! One profile with a dance pad side and a keyboard side.

use std::path::Path;

use serde_json::{json, Map, Value};
use stepcraft_config::{
    ConfigStore, Filed, JudgeTiming, Launcher, Moment, Moments, PlayStyle, Score, ScoreKey,
    SkillPlay, SpeedMod, SKILL_PLAYS,
};
use PlayStyle::{Keyboard, Pad};

fn open(dir: &Path) -> ConfigStore {
    ConfigStore::open_with_platform(dir, "windows").unwrap()
}

fn patch(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn key(song: &str) -> ScoreKey {
    ScoreKey {
        song: song.into(),
        style: "dance-single".into(),
        difficulty: "Hard".into(),
        ..ScoreKey::default()
    }
}

fn on(song: &str, side: PlayStyle) -> ScoreKey {
    ScoreKey {
        side: Some(side),
        ..key(song)
    }
}

fn score(percent: f64, achieved: u64) -> Score {
    Score {
        percent,
        achieved,
        speed_mod: Some("C450".into()),
        ..Score::default()
    }
}

fn play(at: u64, song: &str, keyboard: bool) -> SkillPlay {
    SkillPlay {
        at,
        chart: format!("{song}|dance-single|Hard"),
        keyboard,
        weight: 1.0,
        moments: Some(
            Moments {
                moments: vec![Moment(5.0, 0.9, 20)],
                ..Moments::default()
            }
            .into(),
        ),
        ..SkillPlay::default()
    }
}

fn every(s: &Score) -> Vec<(JudgeTiming, Score)> {
    JudgeTiming::ALL.map(|t| (t, s.clone())).to_vec()
}

/// "Sam-Pad" (C450) and "Sam Keyboard" (C700) with a song each, and training.
fn two_profiles(dir: &Path) -> ConfigStore {
    let mut s = open(dir);
    let c = |name: &str, speed, n| Launcher::new(name, SpeedMod::C(speed), n - 1, n, n + 1);
    s.launcher_create(c("Sam-Pad", 450, 6)).unwrap();
    s.launcher_create(Launcher {
        play_style: Keyboard,
        ..c("Sam Keyboard", 700, 11)
    })
    .unwrap();
    s.set("settings.launcher.default_preset", json!("Sam Keyboard"))
        .unwrap();
    for (name, keys, percent, at) in [
        ("Sam-Pad", false, 80.0, 100_000),
        ("Sam Keyboard", true, 95.0, 200_000),
    ] {
        s.record_skill_play(name, play(at, "P/a", keys)).unwrap();
        s.record_timed_scores(name, key("P/a"), every(&score(percent, at)))
            .unwrap();
        s.update_training(name, keys, |t| t.runs = 3).unwrap();
        s.record_player_play(name, "2026-12-26", 100).unwrap();
    }
    s
}

#[test]
fn each_side_has_its_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    let sam = Launcher::new("Sam", SpeedMod::C(450), 4, 5, 6);
    s.launcher_create(sam.clone()).unwrap();
    // A new side starts as a copy.
    let l = s.use_side("Sam", Keyboard).unwrap();
    assert_eq!(
        (l.play_style, l.speed_mod, l.nominal),
        (Keyboard, sam.speed_mod, 5)
    );
    let p = json!({"speed_mod": "C700", "max": 12, "nominal": 10, "mods": ["Mirror"]});
    s.launcher_update("Sam", &patch(p)).unwrap();
    // Together with a change of side the fields are the new side's.
    let p = json!({"nominal": 6, "play_style": "pad"});
    let l = s.launcher_update("Sam", &patch(p)).unwrap();
    assert_eq!((l.speed_mod, l.nominal, l.max), (sam.speed_mod, 6, 6));
    assert!(l.mods.is_default());
    let l = open(dir.path()).launchers().get("Sam").unwrap().clone();
    assert_eq!(l.on(Pad), l);
    let keys = l.on(Keyboard);
    assert_eq!((keys.speed_mod, keys.nominal), (SpeedMod::C(700), 10));
    assert_eq!(keys.on(Pad), l);
    let v = s.get("launchers.Sam.other_side.mods").unwrap();
    assert_eq!(v, json!(["Mirror"]));
    // Both sides are checked.
    let mut bad = keys;
    bad.nominal = 99;
    assert!(bad
        .on(Pad)
        .validate()
        .unwrap_err()
        .contains("keyboard side"));
}

#[test]
fn an_untouched_copy_of_a_side_goes_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = two_profiles(dir.path());
    let both = |s: &ConfigStore| s.launchers().get("Sam-Pad").unwrap().other_side.is_some();
    s.use_side("Sam-Pad", Keyboard).unwrap();
    // The side in use has a copy's settings, the other one a song.
    s.drop_unplayed_side("Sam-Pad").unwrap();
    assert!(both(&s));
    s.use_side("Sam-Pad", Pad).unwrap();
    s.drop_unplayed_side("Sam-Pad").unwrap();
    assert!(!both(&s));
    // Settings of its own are kept.
    let p = json!({"play_style": "keyboard", "speed_mod": "C700"});
    s.launcher_update("Sam-Pad", &patch(p)).unwrap();
    s.use_side("Sam-Pad", Pad).unwrap();
    s.drop_unplayed_side("Sam-Pad").unwrap();
    assert!(both(&s));
}

#[test]
fn old_bests_go_to_the_side_they_were_played_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    let mut sam = Launcher::new("Sam", SpeedMod::C(450), 4, 5, 6);
    sam.play_style = Keyboard;
    s.launcher_create(sam).unwrap();
    s.record_skill_play("Sam", play(500_000, "P/a", false))
        .unwrap();
    for (song, at) in [("P/a", 500_001), ("P/b", 510_000), ("P/c", 9_000_000)] {
        s.record_timed_scores("Sam", key(song), every(&score(90.0, at)))
            .unwrap();
    }
    // As the version before sides wrote it.
    for f in ["profile.toml", "timing-scores.json"] {
        let path = dir.path().join(f);
        let text = std::fs::read_to_string(&path).unwrap();
        let text = text
            .replace("side = \"keyboard\"\n", "")
            .replace(",\"side\":\"keyboard\"", "");
        assert!(!text.contains("side"), "{text}");
        std::fs::write(path, text).unwrap();
    }
    let s = open(dir.path());
    let p = s.profile();
    // Played on a pad, soon after that, and who knows when.
    for (song, side) in [("P/a", Pad), ("P/b", Pad), ("P/c", Keyboard)] {
        assert!(p.best_for("Sam", &on(song, side)).is_some(), "{song}");
        assert!(p.best_for("Sam", &on(song, side.other())).is_none());
    }
    assert_eq!((p.scores.len(), p.timed.ddr.len()), (3, 3));
    // The files as they were are kept, once.
    let backups = || {
        std::fs::read_dir(dir.path().join("backups"))
            .unwrap()
            .count()
    };
    assert_eq!(backups(), 1);
    drop(s);
    open(dir.path());
    assert_eq!(backups(), 1);
}

#[test]
fn a_play_moves_to_the_other_side() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    s.launcher_create(Launcher::new("Sam", SpeedMod::C(450), 4, 5, 6))
        .unwrap();
    s.record_timed_scores("Sam", on("P/a", Keyboard), every(&score(70.0, 10)))
        .unwrap();
    let k = on("P/a", Keyboard);
    let before = s.profile().chart_bests("Sam", &k);
    let scores = every(&score(85.0, 20));
    s.record_timed_scores("Sam", k.clone(), scores.clone())
        .unwrap();
    s.record_skill_play("Sam", play(20, "P/a", true)).unwrap();
    let mut f = Filed {
        player: "Sam".into(),
        key: k,
        scores,
        skill_at: Some(20),
        before,
    };
    let best = |s: &ConfigStore, side| {
        let b = s.profile().best_for("Sam", &on("P/a", side));
        b.map(|b| b.percent)
    };
    assert_eq!((best(&s, Keyboard), best(&s, Pad)), (Some(85.0), None));
    s.refile_play(&mut f, Pad).unwrap();
    assert_eq!(
        (best(&s, Keyboard), best(&s, Pad)),
        (Some(70.0), Some(85.0))
    );
    assert!(!s.profile().players["Sam"].skill[0].keyboard);
    s.refile_play(&mut f, Keyboard).unwrap();
    let s = open(dir.path());
    assert_eq!((best(&s, Keyboard), best(&s, Pad)), (Some(85.0), None));
    assert!(s.profile().players["Sam"].skill[0].keyboard);
}

#[test]
fn each_side_keeps_its_skill_plays() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    s.update_skill_plays(|p| {
        let d = p.entry("Sam".into()).or_default();
        d.skill = (0..SKILL_PLAYS as u64)
            .map(|i| play(i, "a", false))
            .collect();
    })
    .unwrap();
    for i in 1000..1003 {
        s.record_skill_play("Sam", play(i, "a", true)).unwrap();
    }
    assert_eq!(s.profile().players["Sam"].skill.len(), SKILL_PLAYS + 3);
    s.record_skill_play("Sam", play(2000, "a", false)).unwrap();
    let plays = &s.profile().players["Sam"].skill;
    assert_eq!((plays.len(), plays[0].at), (SKILL_PLAYS + 3, 1));
}

#[test]
fn two_profiles_become_one_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = two_profiles(dir.path());
    let pairs = s.likely_pairs();
    assert_eq!(pairs.len(), 1);
    assert_eq!(
        (pairs[0].pad.as_str(), pairs[0].name.as_str()),
        ("Sam-Pad", "Sam")
    );
    // Nothing happens without being asked for, and once is enough.
    let pair = ("Sam-Pad".to_string(), "Sam Keyboard".to_string());
    s.answer_sides(|a| a.apart.extend([pair])).unwrap();
    assert!(open(dir.path()).likely_pairs().is_empty());
    assert_eq!(s.launchers().own().count(), 4);
    let folder = s.join_profiles("Sam Keyboard", "Sam-Pad", "Sam").unwrap();
    assert!(folder.join("launchers.toml").is_file() && folder.join("training.json").is_file());

    let mut s = open(dir.path());
    assert!(s.likely_pairs().is_empty());
    let l = s.launchers().find("Sam-Pad").unwrap().clone();
    assert_eq!(l.name, "Sam");
    assert_eq!((l.on(Pad).nominal, l.on(Keyboard).nominal), (6, 11));
    assert_eq!(l.on(Keyboard).speed_mod, SpeedMod::C(700));
    assert_eq!(s.default_launcher().name, "Sam");
    let p = s.profile();
    for (side, percent) in [(Pad, 80.0), (Keyboard, 95.0)] {
        assert_eq!(
            p.best_for("Sam", &on("P/a", side)).unwrap().percent,
            percent
        );
        assert!(p.training.of("Sam", side.is_keyboard()).is_some());
    }
    assert_eq!(p.timed.itg.len(), 2);
    let d = &p.players["Sam"];
    assert_eq!((d.plays_total, d.steps_today, d.skill.len()), (2, 200, 2));
    assert!(d.skill.iter().all(|p| p.moments.is_some()));
    assert!(!p.players.contains_key("Sam-Pad"));

    let l = s.use_side("Sam", Keyboard).unwrap();
    assert_eq!(l.nominal, 11);
    s.split_profile("Sam", "Sam-Pad").unwrap();
    let s = open(dir.path());
    let (keys, pad) = (
        s.launchers().get("Sam").unwrap(),
        s.launchers().get("Sam-Pad").unwrap(),
    );
    assert_eq!(
        (keys.play_style, keys.nominal, &keys.other_side),
        (Keyboard, 11, &None)
    );
    assert_eq!(
        (pad.play_style, pad.nominal, &pad.other_side),
        (Pad, 6, &None)
    );
    let p = s.profile();
    assert!(p.best_for("Sam-Pad", &on("P/a", Pad)).is_some());
    assert!(p.best_for("Sam", &on("P/a", Pad)).is_none());
    assert_eq!(
        (
            p.players["Sam"].skill.len(),
            p.players["Sam-Pad"].skill.len()
        ),
        (1, 1)
    );
    assert!(p.training.of("Sam-Pad", false).is_some());
}

#[test]
fn joining_needs_two_sides_and_a_free_name() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = two_profiles(dir.path());
    assert!(s.join_profiles("Sam-Pad", "C450", "Sam").is_err());
    assert!(s.join_profiles("Sam-Pad", "Sam Keyboard", "C450").is_err());
    assert!(s.join_profiles("Sam-Pad", "Guest", "Sam").is_err());
    assert_eq!(s.launchers().own().count(), 4);
    assert!(!dir.path().join("backups").exists());
    // One of the two names stays.
    s.join_profiles("Sam-Pad", "Sam Keyboard", "Sam Keyboard")
        .unwrap();
    let l = s.launchers().get("Sam Keyboard").unwrap();
    assert_eq!(l.joined, ["Sam-Pad"]);
    assert!(s.split_profile("C450", "x").is_err());
}

#[test]
fn a_device_denied_three_times_may_be_a_pad() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    let xbox = "gamepad 045E:028E";
    let may = |s: &ConfigStore| s.profile().sides.may_be_pad(xbox);
    for _ in 0..2 {
        s.answer_sides(|a| a.told(xbox, Pad)).unwrap();
    }
    assert!(!may(&s));
    s.answer_sides(|a| a.told(xbox, Pad)).unwrap();
    assert!(may(&open(dir.path())));
    s.answer_sides(|a| a.told(xbox, Keyboard)).unwrap();
    assert!(!may(&s));
    assert!(open(dir.path()).profile().sides.pads.is_empty());
}

#[test]
fn a_profile_is_listed_once_for_each_side() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    let name = s.launchers().own().next().unwrap().name.clone();
    s.use_side(&name, Pad).unwrap();
    s.launcher_update(&name, &patch(serde_json::json!({ "nominal": 8 })))
        .unwrap();
    let of = |s: &ConfigStore| s.launchers().get(&name).unwrap().clone();
    // Whichever side is in use, the dance pad comes first.
    for side in [Keyboard, Pad] {
        s.use_side(&name, side).unwrap();
        let sides: Vec<_> = of(&s).entries().iter().map(|l| l.play_style).collect();
        assert_eq!(sides, [Pad, Keyboard]);
    }
    // Settings go to the side they are played on, whichever was used last.
    let keys = of(&s).on(Keyboard);
    s.launcher_update(
        &name,
        &patch(serde_json::json!({ "play_style": "keyboard", "nominal": 10 })),
    )
    .unwrap();
    s.use_side(&name, Pad).unwrap();
    assert_eq!(s.saved(&keys).unwrap().nominal, 10);
    assert_eq!(of(&s).nominal, 8);
}

#[test]
fn a_new_side_leaves_the_one_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = open(dir.path());
    let l = s.launchers().own().next().unwrap().clone();
    assert_eq!(l.entries(), [l.clone()]);
    let new = l.play_style.other();
    s.add_side(&l.name, new).unwrap();
    let now = open(dir.path()).launchers().get(&l.name).unwrap().clone();
    assert!(now.has_side(new));
    assert_eq!(now.play_style, l.play_style);
    assert_eq!(now.entries().len(), 2);
}
