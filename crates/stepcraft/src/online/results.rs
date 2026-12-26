//! A player's results on their other PCs (docs/ONLINE.md "Results").
//!
//! What is new since the last time goes to the server as one small item;
//! the items other PCs sent are taken in here. Each item is taken in once,
//! and a play that is in two of them counts once.

use serde::{Deserialize, Serialize};
use stepcraft_config::{
    sides::trim_skill_plays, JudgeTiming, Moments, Profile, ScoreEntry, ScoreKey, SkillPlay,
    Trained,
};

use super::account::Sent;

/// An item is at most about this long (the server takes 60,000).
const ITEM_BYTES: usize = 40_000;

/// What was added to a profile's results.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    #[serde(skip_serializing_if = "is_zero")]
    pub plays: u32,
    #[serde(skip_serializing_if = "is_zero")]
    pub sessions: u32,
    #[serde(skip_serializing_if = "is_zero")]
    pub steps: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub last_play: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skill: Vec<Learned>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scores: Vec<Best>,
    /// Pad, then keyboard.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub training: Option<[Option<Trained>; 2]>,
}

fn is_zero<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// A play the skill rating learned from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Learned {
    pub play: SkillPlay,
    #[serde(default)]
    pub moments: Option<Moments>,
}

/// A best under one timing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Best {
    pub timing: String,
    pub key: ScoreKey,
    pub score: stepcraft_config::Score,
}

/// An item's id: the same for the same item, whichever copy of this folder
/// sends it, and never the same for another. So an item that is sent twice (a
/// crash in between, or a PC set up from another's files) counts once.
/// `before`: what had been sent when it was made.
pub fn id(user: u64, before: &Sent, item: &Item, n: usize) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let totals = (before.plays, before.sessions, before.steps, before.training);
    let made = serde_json::to_vec(&(user, totals, n, item)).unwrap_or_default();
    let mut out = String::new();
    for b in &Sha256::digest(made)[..16] {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// What `name` did since `sent`, cut into items, and `sent` moved on.
pub fn news(p: &Profile, name: &str, sent: &mut Sent) -> Vec<Item> {
    let mut first = Item::default();
    let mut skill = Vec::new();
    if let Some(d) = p.players.get(name) {
        first.plays = d.plays_total.saturating_sub(sent.plays);
        first.sessions = d.sessions_total.saturating_sub(sent.sessions);
        first.steps = d.steps_total.saturating_sub(sent.steps);
        if first.plays > 0 {
            first.last_play = d.last_play;
        }
        sent.plays += first.plays;
        sent.sessions += first.sessions;
        sent.steps += first.steps;
        skill.extend(
            d.skill
                .iter()
                .filter(|s| s.at > sent.skill_to)
                .map(|s| Learned {
                    play: s.clone(),
                    moments: s.moments.as_deref().cloned(),
                }),
        );
    }
    let of = |timing: JudgeTiming, list: &[ScoreEntry]| -> Vec<Best> {
        list.iter()
            .filter(|e| e.profile == name && e.score.achieved > sent.scores_to)
            .map(|e| Best {
                timing: timing.key().into(),
                key: e.key.clone(),
                score: e.score.clone(),
            })
            .collect()
    };
    let mut scores = of(JudgeTiming::Stepmania, &p.scores);
    scores.extend(of(JudgeTiming::Itg, &p.timed.itg));
    scores.extend(of(JudgeTiming::Ddr, &p.timed.ddr));
    let trained = [false, true].map(|keys| p.training.of(name, keys).cloned());
    let done = trained
        .iter()
        .flatten()
        .fold((0, 0), |(r, s), t| (r + u64::from(t.runs), s + t.steps));
    if done > sent.training {
        first.training = Some(trained);
        sent.training = done;
    }
    let newest = |a: u64, b: u64| a.max(b);
    sent.skill_to = skill.iter().map(|s| s.play.at).fold(sent.skill_to, newest);
    sent.scores_to = scores
        .iter()
        .map(|s| s.score.achieved)
        .fold(sent.scores_to, newest);

    let mut items = vec![first];
    let mut size = 2_000;
    let mut room = |items: &mut Vec<Item>, bytes: usize| {
        if size + bytes > ITEM_BYTES {
            items.push(Item::default());
            size = 0;
        }
        size += bytes;
    };
    let length = |v: serde_json::Result<String>| v.map_or(0, |s| s.len());
    for s in skill {
        room(&mut items, length(serde_json::to_string(&s)));
        items.last_mut().expect("one at least").skill.push(s);
    }
    for s in scores {
        room(&mut items, length(serde_json::to_string(&s)));
        items.last_mut().expect("one at least").scores.push(s);
    }
    items.retain(|i| !is_zero(i));
    items
}

/// Adds another PC's `item` to `name`'s results. Everything new here was sent
/// before ([`news`]), so what comes in isn't sent back.
pub fn take_in(p: &mut Profile, name: &str, item: Item, sent: &mut Sent) {
    let d = p.players.entry(name.to_string()).or_default();
    d.plays_total = d.plays_total.saturating_add(item.plays);
    d.sessions_total = d.sessions_total.saturating_add(item.sessions);
    d.steps_total = d.steps_total.saturating_add(item.steps);
    d.last_play = d.last_play.max(item.last_play);
    sent.plays = sent.plays.saturating_add(item.plays);
    sent.sessions = sent.sessions.saturating_add(item.sessions);
    sent.steps = sent.steps.saturating_add(item.steps);
    // A PC whose clock is ahead mustn't hold back what is played here.
    let now = stepcraft_config::now_unix();
    for l in item.skill {
        sent.skill_to = sent.skill_to.max(l.play.at.min(now));
        let same = |s: &SkillPlay| s.at == l.play.at && s.chart == l.play.chart;
        if d.skill.iter().any(same) {
            continue;
        }
        let at = d.skill.partition_point(|s| s.at <= l.play.at);
        let mut play = l.play;
        play.moments = l.moments.map(Into::into);
        d.skill.insert(at, play);
    }
    trim_skill_plays(&mut d.skill);
    for b in item.scores {
        let Some(timing) = JudgeTiming::from_key(&b.timing) else {
            continue;
        };
        if !(0.0..=100.0).contains(&b.score.percent) {
            continue;
        }
        sent.scores_to = sent.scores_to.max(b.score.achieved.min(now));
        // Not to be taken for one an older version of the game saved.
        p.timed.seen = p.timed.seen.max(b.score.achieved);
        p.under(timing, |p| p.record_score(name, b.key, b.score));
    }
    for (keys, t) in [false, true]
        .into_iter()
        .zip(item.training.unwrap_or_default())
    {
        if let Some(t) = t {
            p.training.of_mut(name, keys).merge(&t);
        }
    }
    let done = [false, true]
        .iter()
        .filter_map(|k| p.training.of(name, *k))
        .fold((0, 0), |(r, s), t| (r + u64::from(t.runs), s + t.steps));
    sent.training = sent.training.max(done);
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::{Moment, Score, SpeedTier};

    fn play(p: &mut Profile, name: &str, at: u64, percent: f64) {
        p.record_player_play(name, "2026-12-26", at, 100);
        p.players.get_mut(name).unwrap().skill.push(SkillPlay {
            at,
            chart: "Pack/Song|dance-single|Hard".into(),
            overall: 9.3,
            accuracy: 0.9,
            weight: 1.0,
            moments: Some(
                Moments {
                    moments: vec![Moment(9.0, 0.9, 40)],
                    tallies: vec![],
                }
                .into(),
            ),
            ..Default::default()
        });
        let key = ScoreKey {
            song: "Pack/Song".into(),
            style: "dance-single".into(),
            difficulty: "Hard".into(),
            rate_mod: false,
            speed: SpeedTier::Any,
            side: Some(Default::default()),
            steps: String::new(),
        };
        let s = Score {
            percent,
            achieved: at,
            ..Default::default()
        };
        let all = JudgeTiming::ALL.map(|t| (t, s.clone())).to_vec();
        p.record_timed_scores(name, key, all);
    }

    /// As it goes over the wire.
    fn send(from: &Profile, name: &str, sent: &mut Sent) -> Vec<Item> {
        news(from, name, sent)
            .iter()
            .map(|i| serde_json::from_str(&serde_json::to_string(i).unwrap()).unwrap())
            .collect()
    }

    fn best(p: &mut Profile, name: &str) -> f64 {
        let key = p.scores[0].key.clone();
        p.under(JudgeTiming::Itg, |p| {
            p.best_for(name, &key).unwrap().percent
        })
    }

    #[test]
    fn two_pcs_end_up_the_same() {
        let (mut a, mut b) = (Profile::default(), Profile::default());
        let (mut sa, mut sb) = (Sent::default(), Sent::default());
        // Both have plays from before.
        play(&mut a, "C450", 1_000, 80.0);
        play(&mut a, "C450", 1_100, 70.0);
        play(&mut b, "Lee", 9_000, 85.0);
        a.training.of_mut("C450", false).runs = 3;
        a.training
            .of_mut("C450", false)
            .medals
            .insert("x".into(), 2);
        let from_a = send(&a, "C450", &mut sa);
        let from_b = send(&b, "Lee", &mut sb);
        assert_eq!((from_a.len(), from_a[0].plays), (1, 2));
        for i in from_a {
            take_in(&mut b, "Lee", i, &mut sb);
        }
        for i in from_b {
            take_in(&mut a, "C450", i, &mut sa);
        }
        for (p, name, sent) in [(&mut a, "C450", &mut sa), (&mut b, "Lee", &mut sb)] {
            let d = p.players[name].clone();
            assert_eq!((d.plays_total, d.steps_total, d.last_play), (3, 300, 9_000));
            let at: Vec<u64> = d.skill.iter().map(|s| s.at).collect();
            assert_eq!(at, [1_000, 1_100, 9_000]);
            assert!(d.skill.iter().all(|s| s.moments.is_some()));
            assert_eq!(best(p, name), 85.0);
            assert_eq!(p.training.of(name, false).unwrap().medals["x"], 2);
            // Totals aren't sent round in circles.
            assert!(news(p, name, sent).iter().all(|i| i.plays == 0));
            assert!(news(p, name, sent).is_empty());
        }
        // The next play is all that is new.
        play(&mut a, "C450", 9_500, 90.0);
        let n = send(&a, "C450", &mut sa);
        assert_eq!((n.len(), n[0].plays, n[0].skill.len()), (1, 1, 1));
        take_in(&mut b, "Lee", n[0].clone(), &mut sb);
        assert_eq!(best(&mut b, "Lee"), 90.0);
    }

    #[test]
    fn a_long_history_is_cut_up() {
        let mut a = Profile::default();
        for k in 0..stepcraft_config::SKILL_PLAYS as u64 {
            play(&mut a, "C450", 1_000 + k * 100, 50.0);
        }
        for s in &mut a.players.get_mut("C450").unwrap().skill {
            s.moments = Some(
                Moments {
                    moments: vec![Moment(9.123, 0.912, 40); 40],
                    tallies: vec![],
                }
                .into(),
            );
        }
        let mut sent = Sent::default();
        let items = send(&a, "C450", &mut sent);
        assert!(items.len() > 1);
        assert_eq!(items.iter().map(|i| i.plays).sum::<u32>(), 150);
        assert_eq!(items.iter().map(|i| i.skill.len()).sum::<usize>(), 150);
        for i in &items {
            assert!(serde_json::to_string(i).unwrap().len() < 60_000);
        }
    }
}
