//! Replays a profile's saved plays through the skill rating: what it said
//! before each song, how the song went, and the abilities at the end. For
//! checking changes to `stepcraft_gameplay::skill` against real plays.
//!
//! `cargo run --release -p stepcraft --example skill_replay -- <copy of a
//! config folder> <profile> [pad]` (it writes `skill-moments.json` there).

use stepcraft_config::ConfigStore;
use stepcraft_gameplay::{abilities, skill};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, name, rest @ ..] = &args[..] else {
        anyhow::bail!("give a config folder and a profile");
    };
    let mut store = ConfigStore::open(dir)?;
    let started = std::time::Instant::now();
    stepcraft::moments::measure_saved(&mut store);
    println!("measured in {:.0?}", started.elapsed());
    let l = store
        .launchers()
        .get(name)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("no such profile"))?;
    let plays: Vec<_> = stepcraft::skill::plays_for(store.profile(), &l, u64::MAX)
        .iter()
        .filter(|p| p.keyboard == rest.is_empty())
        .cloned()
        .collect();
    let (mut off, mut n) = ([0.0; 2], [0.0; 2]);
    for i in 0..=plays.len() {
        let o = skill::Options {
            start: f64::from(l.nominal),
            now: plays.last().map_or(0, |p| p.at),
            utc_offset: 0,
        };
        let started = std::time::Instant::now();
        let e = skill::estimate(&plays[..i], &o);
        let took = started.elapsed();
        let s = e.skill;
        let Some(p) = plays.get(i) else {
            println!("{s:.2?}\nestimated in {took:.0?}");
            break;
        };
        let level = f64::from(p.overall);
        let expected = s.expected(level) * 100.0;
        let got = f64::from(p.accuracy) * 100.0;
        if !s.learning() && p.verdict >= 0 {
            let hard = usize::from(level >= 9.0);
            off[hard] += (got - expected).abs();
            n[hard] += 1.0;
        }
        println!(
            "{:5.2} top {:.2} | {level:5.2} {:9} expected {expected:3.0} got {got:3.0}{} {:3} moments {}",
            s.overall,
            s.top,
            s.fit(level).label(),
            if p.failed { " FAILED" } else { "       " },
            p.moments.as_ref().map_or(0, |m| m.moments.len()),
            p.chart,
        );
    }
    println!(
        "off by {:.1} points below 9, {:.1} from 9 up",
        off[0] / n[0],
        off[1] / n[1]
    );
    for a in abilities::read(
        plays
            .iter()
            .filter(|p| p.verdict >= 0)
            .filter_map(|p| p.moments.as_deref()),
    ) {
        println!(
            "{:10} {:?}{} {:.1}/s ({:.1}-{:.1}), {:.0} ms, {} rows in {} plays",
            a.ability.label(),
            a.known,
            if a.untested { ", not reached" } else { "" },
            a.limit,
            a.range.0,
            a.range.1,
            a.spread_ms.unwrap_or(0.0),
            a.rows,
            a.plays,
        );
    }
    Ok(())
}
