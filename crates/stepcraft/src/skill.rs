//! The game's side of the adaptive skill rating
//! ([`stepcraft_gameplay::skill`]): chart ratings for plays, which plays
//! count, and each profile's learned skill.
//!
//! Review history: see `stepcraft_gameplay::skill` (the model) and
//! `stepcraft_chart::rating` (chart ratings).

use stepcraft_chart::{Chart, Song};
use stepcraft_config::profile::SESSION_GAP_SECS;
use stepcraft_config::{Launcher, PlayStyle, Profile, SkillPlay};
use stepcraft_gameplay::skill::{self, Estimate, Options, Skill};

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

/// What the model makes of a profile's plays now. Fixed profiles learn
/// too (the launcher shows it); only adaptive ones follow it.
pub fn estimate(profile: &Profile, l: &Launcher) -> Estimate {
    let now = stepcraft_config::now_unix();
    skill::estimate(
        plays_for(profile, l, now),
        &Options {
            start: f64::from(l.nominal),
            now,
            utc_offset: crate::localtime::utc_offset_secs(),
        },
    )
}

/// The profile's Overall after each of its last `n` plays, oldest first
/// (discarded and abandoned plays are left out).
pub fn overall_history(profile: &Profile, l: &Launcher, n: usize) -> Vec<f64> {
    let now = stepcraft_config::now_unix();
    let plays: Vec<SkillPlay> = plays_for(profile, l, now)
        .iter()
        .filter(|p| p.verdict >= 0)
        .cloned()
        .collect();
    let o = Options {
        start: f64::from(l.nominal),
        now,
        utc_offset: crate::localtime::utc_offset_secs(),
    };
    (plays.len().saturating_sub(n) + 1..=plays.len())
        .map(|k| skill::estimate(&plays[..k], &o).skill.overall)
        .collect()
}

/// A profile's learned skill.
pub fn skill_of(profile: &Profile, l: &Launcher) -> Skill {
    estimate(profile, l).skill
}

/// The preset as played: an adaptive profile past its first 5 songs gets
/// its range from its skill; everything else is as set.
pub fn effective(profile: &Profile, l: &Launcher) -> Launcher {
    if !l.adaptive() {
        return l.clone();
    }
    let s = skill_of(profile, l);
    if s.learning() {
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
/// chart-changing mods). Half weight at a music rate or away from the
/// profile's speed.
pub fn play_record(
    l: &Launcher,
    chart_key: String,
    rating: (f64, f64, f64),
    accuracy: f64,
    failed: bool,
    played_speed: &str,
    music_rate: f64,
) -> SkillPlay {
    let (o, f, t) = at_rate(rating, music_rate);
    let mut weight = 1.0f32;
    if (music_rate - 1.0).abs() > 1e-6 {
        weight *= 0.5;
    }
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
        keyboard: l.play_style == PlayStyle::Keyboard,
        weight,
        verdict: 0,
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
        assert_eq!(overall_history(&prof, &l, 15).len(), 2);
    }

    #[test]
    fn rate_mods_rate_higher() {
        let r = at_rate((10.0, 9.0, 11.0), 1.5);
        assert!((r.0 - 13.5).abs() < 0.05);
        assert_eq!(at_rate((10.0, 9.0, 11.0), 1.0), (10.0, 9.0, 11.0));
    }
}
