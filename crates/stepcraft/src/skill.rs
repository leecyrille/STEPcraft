//! The game's side of the adaptive skill rating
//! ([`stepcraft_gameplay::skill`]): chart ratings for plays, which plays
//! count, and each profile's learned skill.
//!
//! Review history: see `stepcraft_gameplay::skill` (the model) and
//! `stepcraft_chart::rating` (chart ratings).

use stepcraft_chart::{Chart, Song};
use stepcraft_config::profile::SESSION_GAP_SECS;
use stepcraft_config::{Launcher, Moments, PlayStyle, Profile, SkillPlay};
use stepcraft_gameplay::skill::{self, Estimate, Options, Skill};
use stepcraft_gameplay::{ChartSummary, TimingWindows};

use crate::moments;
use crate::playlog::StepLog;

/// A chart's (Overall, Fitness, Technical): STEPcraft's own rating, else
/// the pack meter for all three.
pub fn chart_rating(song: &Song, chart: &Chart) -> (f64, f64, f64) {
    match stepcraft_chart::rating::rate(song, chart) {
        Some(r) => (r.overall, r.fitness, r.technical),
        None => {
            let m = f64::from(chart.meter.max(1));
            (m, m, m)
        }
    }
}

/// A rating at music rate `rate`: about 3.5 levels per 1.5x (6 levels per
/// doubling), the same on every axis.
pub fn at_rate(r: (f64, f64, f64), rate: f64) -> (f64, f64, f64) {
    if (rate - 1.0).abs() < 1e-6 || rate <= 0.0 {
        return r;
    }
    let d = 6.0 * rate.log2();
    (r.0 + d, r.1 + d, r.2 + d)
}

/// A chart as the song pickers see it at music rate `rate`: STEPcraft's
/// rating moved like [`at_rate`], the pack's meter as it is.
pub fn chart_at(c: &ChartSummary, rate: f64) -> ChartSummary {
    let moved = |x10: i32| {
        let o = f64::from(x10) / 10.0;
        (at_rate((o, o, o), rate).0 * 10.0).round() as i32
    };
    ChartSummary {
        rating_x10: c.rating_x10.map(moved),
        ..c.clone()
    }
}

/// How much a play at music rate `rate` counts toward the skill: a slowed
/// song half, a faster one in full, as the harder song it is (Lee, Dec 25,
/// 2026: "playing a song faster should actually increase the ranking too";
/// until then half as well).
pub fn rate_weight(rate: f64) -> f32 {
    if rate < 1.0 - 1e-6 {
        0.5
    } else {
        1.0
    }
}

/// The plays a profile's skill learns from: all of them, or for a
/// session-only profile ("Guest - Beginner") only this session's, none
/// once it has been idle for 2 hours.
pub fn plays_for<'a>(profile: &'a Profile, l: &Launcher, now: u64) -> &'a [SkillPlay] {
    let plays = profile
        .players
        .get(&l.name)
        .map_or(&[][..], |d| d.skill.as_slice());
    if !l.session_only() {
        return plays;
    }
    let Some(last) = plays.last() else {
        return plays;
    };
    if now.saturating_sub(last.at) > SESSION_GAP_SECS {
        return &[];
    }
    let start = plays
        .windows(2)
        .rposition(|w| w[1].at.saturating_sub(w[0].at) > SESSION_GAP_SECS)
        .map_or(0, |i| i + 1);
    &plays[start..]
}

/// Whether the profile's skill is its keyboard or its dance pad one now:
/// whichever its last song was played on (what the profile is set to while
/// it has none).
pub fn on_keyboard(profile: &Profile, l: &Launcher) -> bool {
    plays_for(profile, l, stepcraft_config::now_unix())
        .iter()
        .rev()
        .find(|p| p.verdict >= 0)
        .map_or(l.play_style == PlayStyle::Keyboard, |p| p.keyboard)
}

/// Songs up to which the level found in training is the starting level, and
/// from which it has no say any more.
const TRAINED_SONGS: (f64, f64) = (5.0, 20.0);
/// How far under the level measured in training a profile starts: short
/// drills are easier than whole songs.
const TRAINED_UNDER: f64 = 0.5;

/// The song level training found for this profile (docs/TRAINING.md,
/// "Skill"). A guest's only counts for the session.
fn trained_level(profile: &Profile, l: &Launcher, keyboard: bool, now: u64) -> Option<f64> {
    let t = profile.training.of(&l.name, keyboard)?;
    if l.session_only() && now.saturating_sub(t.level_at) > SESSION_GAP_SECS {
        return None;
    }
    t.level.filter(|v| v.is_finite())
}

/// Where the skill starts before any song: the profile's set level, or the
/// one found in training (Lee, Dec 25, 2026: training should give "decent
/// ball park recommendations", and matter little to someone with lots of
/// songs). It fades with the songs played: from 20 on the skill is exactly
/// what the songs say.
fn trained_start(set: f64, trained: Option<f64>, songs: usize) -> f64 {
    let Some(level) = trained else {
        return set;
    };
    let (full, none) = TRAINED_SONGS;
    let w = ((none - songs as f64) / (none - full)).clamp(0.0, 1.0);
    set + ((level - TRAINED_UNDER).clamp(1.0, 20.0) - set) * w
}

/// The plays on a keyboard, or the others, and the model's options.
fn plays_on(profile: &Profile, l: &Launcher, keyboard: bool) -> (Vec<SkillPlay>, Options) {
    let now = stepcraft_config::now_unix();
    let plays: Vec<SkillPlay> = plays_for(profile, l, now)
        .iter()
        .filter(|p| p.keyboard == keyboard)
        .cloned()
        .collect();
    let start = trained_start(
        f64::from(l.nominal),
        trained_level(profile, l, keyboard, now),
        plays.len(),
    );
    let o = Options {
        start,
        now,
        utc_offset: crate::localtime::utc_offset_secs(),
    };
    (plays, o)
}

/// What the model makes of a profile's plays on a keyboard, or of those on
/// a dance pad (they are learned apart). Fixed profiles learn too (the
/// launcher shows it); only adaptive ones follow it.
pub fn estimate(profile: &Profile, l: &Launcher, keyboard: bool) -> Estimate {
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::sync::{LazyLock, Mutex};
    /// Estimates already made, by what went into them: the wheel and the
    /// launcher ask for the same ones over and over.
    static MADE: LazyLock<Mutex<std::collections::HashMap<u64, Estimate>>> =
        LazyLock::new(Mutex::default);
    let (plays, o) = plays_on(profile, l, keyboard);
    let mut h = DefaultHasher::new();
    for p in &plays {
        (p.at, p.verdict, p.overall.to_bits()).hash(&mut h);
        (p.accuracy.to_bits(), p.weight.to_bits()).hash(&mut h);
        p.moments.as_ref().map(|m| m.moments.len()).hash(&mut h);
    }
    // The time only matters after days away.
    (plays.len(), o.start.to_bits(), o.utc_offset, o.now / 3600).hash(&mut h);
    let key = h.finish();
    let lock = || MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = lock().get(&key) {
        return e.clone();
    }
    let e = skill::estimate(&plays, &o);
    let mut made = lock();
    if made.len() > 200 {
        made.clear();
    }
    made.insert(key, e.clone());
    e
}

/// The profile's Overall after each of its last `n` plays that counted on
/// that input, oldest first.
pub fn overall_history(profile: &Profile, l: &Launcher, keyboard: bool, n: usize) -> Vec<f64> {
    let mut h = estimate(profile, l, keyboard).history;
    h.split_off(h.len().saturating_sub(n))
}

/// A profile's learned skill on what it was last played on.
pub fn skill_of(profile: &Profile, l: &Launcher) -> Skill {
    estimate(profile, l, on_keyboard(profile, l)).skill
}

/// A play's accuracy with its steady offset (the median of its hits) taken
/// out: hitting a whole song 30 ms late is a matter of sync or setup, not
/// of skill. Never lower than `accuracy`, the score as played (up to
/// `failed_at`, song seconds, on a fail). `windows` are the real-time ones
/// (not scaled to a music rate), like the logged offsets.
pub fn steady_accuracy(
    events: &[StepLog],
    failed_at: Option<f64>,
    windows: &TimingWindows,
    accuracy: f64,
) -> f64 {
    // Each row's hits (`None`: missed), and the number of holds.
    let mut rows: std::collections::BTreeMap<i32, Option<Vec<f64>>> = Default::default();
    let mut holds = 0usize;
    let end = failed_at.unwrap_or(f64::INFINITY);
    for e in events.iter().filter(|e| f64::from(e.t) <= end) {
        match (e.k, e.o) {
            ("Mine", _) => {}
            ("Miss", _) => {
                rows.insert(e.r, None);
            }
            (_, Some(o)) => {
                if let Some(hits) = rows.entry(e.r).or_insert_with(|| Some(Vec::new())) {
                    hits.push(f64::from(o));
                }
            }
            _ => holds += 1,
        }
    }
    let mut hits: Vec<f64> = rows.values().flatten().flatten().copied().collect();
    if hits.len() < moments::STEADY_MIN_HITS {
        return accuracy;
    }
    hits.sort_by(f64::total_cmp);
    let steady = hits[hits.len() / 2].clamp(-moments::STEADY_MAX_MS, moments::STEADY_MAX_MS);
    let points = |ms: f64| moments::points(ms, windows);
    // A row is judged by its last step.
    let gain: f64 = rows
        .values()
        .flatten()
        .map(|h| h.iter().copied().fold(f64::MIN, f64::max))
        .map(|o| points(o - steady) - points(o))
        .sum();
    let possible = 3.0 * (rows.len() + holds) as f64;
    (accuracy + (gain / possible).max(0.0)).min(1.0)
}

/// The preset as played: an adaptive profile past its first 5 songs gets
/// its range from its skill; everything else is as set.
pub fn effective(profile: &Profile, l: &Launcher) -> Launcher {
    if !l.adaptive() {
        return l.clone();
    }
    let s = skill_of(profile, l);
    // Until it knows some songs: the range as set, unless training has found
    // the player's level.
    let trained = || {
        let now = stepcraft_config::now_unix();
        trained_level(profile, l, on_keyboard(profile, l), now).is_some()
    };
    if s.learning() && !trained() {
        return l.clone();
    }
    let (min, nom, max) = s.range();
    let mut out = l.clone();
    out.min = min.clamp(1, 99) as u8;
    out.nominal = nom.clamp(1, 99) as u8;
    out.max = max.clamp(1, 99) as u8;
    out
}

/// One play for the skill history (the caller leaves out autoplay and
/// chart-changing mods), `accuracy` from [`steady_accuracy`], `keyboard` as
/// it was really played. Half weight on a slowed song
/// ([`rate_weight`]) or away from the profile's scroll speed.
#[allow(clippy::too_many_arguments)]
pub fn play_record(
    l: &Launcher,
    chart_key: String,
    rating: (f64, f64, f64),
    accuracy: f64,
    failed: bool,
    keyboard: bool,
    played_speed: &str,
    music_rate: f64,
    up_close: Moments,
) -> SkillPlay {
    let (o, f, t) = at_rate(rating, music_rate);
    let mut weight = rate_weight(music_rate);
    if !played_speed.eq_ignore_ascii_case(&l.speed_mod.to_string()) {
        weight *= 0.5;
    }
    SkillPlay {
        at: stepcraft_config::now_unix(),
        chart: chart_key,
        overall: o as f32,
        fitness: f as f32,
        technical: t as f32,
        accuracy: accuracy.clamp(0.0, 1.0) as f32,
        failed,
        keyboard,
        weight,
        verdict: 0,
        moments: Some(up_close.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::SpeedMod;

    fn p(at: u64) -> SkillPlay {
        SkillPlay {
            at,
            accuracy: 0.9,
            weight: 1.0,
            overall: 3.0,
            fitness: 3.0,
            technical: 3.0,
            ..SkillPlay::default()
        }
    }

    #[test]
    fn guest_beginner_learns_this_session_only() {
        let mut prof = Profile::default();
        let guest = stepcraft_config::Launchers::builtins()
            .into_iter()
            .find(|l| l.session_only())
            .unwrap();
        let d = prof.players.entry(guest.name.clone()).or_default();
        d.skill = vec![p(1_000), p(2_000), p(20_000), p(20_500)];
        assert_eq!(plays_for(&prof, &guest, 21_000).len(), 2);
        assert!(plays_for(&prof, &guest, 20_500 + SESSION_GAP_SECS + 1).is_empty());
        let fixed = Launcher::new("Lee", SpeedMod::C(450), 7, 9, 11);
        prof.players.entry("Lee".into()).or_default().skill = vec![p(1_000), p(20_000)];
        assert_eq!(plays_for(&prof, &fixed, 99_999_999).len(), 2);
    }

    #[test]
    fn abandoned_plays_stay_out_of_the_skill_and_its_history() {
        let mut prof = Profile::default();
        let l = Launcher::new("Lee", SpeedMod::C(450), 7, 9, 11);
        let d = prof.players.entry("Lee".into()).or_default();
        d.skill = vec![p(1_000), p(2_000)];
        let before = skill_of(&prof, &l);
        let abandoned = SkillPlay {
            accuracy: 0.0,
            failed: true,
            verdict: -1,
            ..p(3_000)
        };
        prof.players.get_mut("Lee").unwrap().skill.push(abandoned);
        assert_eq!(skill_of(&prof, &l), before);
        assert_eq!(overall_history(&prof, &l, false, 15).len(), 2);
    }

    #[test]
    fn keyboard_and_pad_are_learned_apart() {
        let mut prof = Profile::default();
        let mut l = Launcher::new("Lee", SpeedMod::C(450), 7, 9, 11);
        l.play_style = PlayStyle::Keyboard;
        assert!(on_keyboard(&prof, &l));
        let d = prof.players.entry("Lee".into()).or_default();
        d.skill = (0..6).map(|k| p(1_000 + k)).collect();
        // The last song decides, not the setting.
        assert!(!on_keyboard(&prof, &l));
        let pad = skill_of(&prof, &l);
        assert_eq!(pad.songs, 6);
        for k in 0..3 {
            let song = SkillPlay {
                accuracy: 0.4,
                keyboard: true,
                ..p(2_000 + k)
            };
            prof.players.get_mut("Lee").unwrap().skill.push(song);
        }
        assert!(on_keyboard(&prof, &l));
        assert_eq!(skill_of(&prof, &l).songs, 3);
        assert_eq!(estimate(&prof, &l, false).skill, pad);
    }

    #[test]
    fn a_steady_offset_is_taken_out_of_the_accuracy() {
        use stepcraft_gameplay::TapJudgment as J;
        let w = TimingWindows::default();
        // 40 steps, all 35 ms late give or take 10 (Perfects): 2 of 3 points.
        let song = |late: f32| -> Vec<StepLog> {
            (0..40)
                .map(|i| {
                    let o = late + if i % 2 == 0 { 10.0 } else { -10.0 };
                    StepLog::tap(f64::from(i), i * 48, 0, J::Perfect, Some(o))
                })
                .collect()
        };
        let late = steady_accuracy(&song(35.0), None, &w, 2.0 / 3.0);
        assert!(late > 0.99, "{late}");
        // On time already, or too few hits to tell: as played.
        assert_eq!(steady_accuracy(&song(0.0), None, &w, 0.9), 0.9);
        assert_eq!(steady_accuracy(&song(35.0)[..10], None, &w, 0.6), 0.6);
        // Misses stay misses: half the song missed, half the gain.
        let mut half = song(35.0);
        half.extend((40..80).map(|i| StepLog::tap(f64::from(i), i * 48, 0, J::Miss, None)));
        let got = steady_accuracy(&half, None, &w, 1.0 / 3.0);
        assert!((got - 0.5).abs() < 0.01, "{got}");
        // What came after a fail doesn't count.
        let failed = steady_accuracy(&half, Some(39.5), &w, 2.0 / 3.0);
        assert!(failed > 0.99, "{failed}");
    }

    #[test]
    fn rate_mods_rate_higher() {
        let r = at_rate((10.0, 9.0, 11.0), 1.5);
        assert!((r.0 - 13.5).abs() < 0.05);
        assert_eq!(at_rate((10.0, 9.0, 11.0), 1.0), (10.0, 9.0, 11.0));
        // Faster counts in full, slowed half.
        assert_eq!([0.8, 1.0, 1.2].map(rate_weight), [0.5, 1.0, 1.0]);
    }
}
