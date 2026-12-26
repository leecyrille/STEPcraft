//! Nonstop runs: songs back to back, picked for the players (Lee, Dec 20).
//!
//! The modes are groups at the top of the wheel's group list:
//! * **Cruise**: steady songs in the middle of Solid.
//! * **Redline**: every song near the player's best performance this run
//!   (their profile level at the start), eased by fatigue.
//! * **Intervals**: Comfy, Solid, Comfy, Spicy, looping; when a player is
//!   over 60% tired an extra Comfy "+REST" song goes in (never two rests in
//!   a row), then the pattern carries on.
//!
//! Each song's target level is the player's learned Overall minus their
//! fatigue offset (up to 1.5 levels at 100%, see
//! [`stepcraft_gameplay::fatigue`]) plus the mode's offset. With 2-4
//! players the song is picked for the most advanced player and the others
//! play their chart closest to their own target. Songs aren't repeated in a
//! run. Between songs Results counts down 8 s; Back ends the run.
//!
//! Skill counting: while a player is fresh a Nonstop song counts normally;
//! once tired (15% or more) only clearly strong results (0.75 levels above
//! expectation) count, so a tired dip never lowers the profile.
//!
//! Review history: the design is from the Dec 2026 rating review (Claude
//! Fable 5.2); this planner and its offsets are Claude Opus 5.5, Dec 2026.

use std::collections::HashSet;

use stepcraft_config::{Launcher, Profile};
use stepcraft_gameplay::fatigue::{Fatigue, FRESH, REST_AT};
use stepcraft_gameplay::skill::{Fit, Skill};
use stepcraft_gameplay::{ChartStyle, ChartSummary, SongSummary};

/// Seconds Results waits before the next song.
pub const COUNTDOWN: f64 = 8.0;

/// Only results this far above expectation count while tired (levels)...
pub const TIRED_COUNTS_ABOVE: f64 = 0.75;
/// ...or so far below it that fatigue can't explain it: more than the
/// fatigue offset (1.5 levels at 100%, from minutes and intensity only)
/// plus this margin. Added Dec 20, 2026 (Claude Opus 5.5) after a run that
/// started too high: its fails made the player "tired", so nothing after
/// them could lower the estimate.
pub const TIRED_EXPLAINS_MARGIN: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Cruise,
    Redline,
    Intervals,
}

impl Mode {
    /// In the wheel's `NONSTOP` order.
    pub const ALL: [Mode; 3] = [Mode::Cruise, Mode::Redline, Mode::Intervals];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Cruise => "CRUISE",
            Mode::Redline => "REDLINE",
            Mode::Intervals => "INTERVALS",
        }
    }
}

/// Intervals' pattern as offsets from the target (Comfy, Solid, Comfy,
/// Spicy: the middles of the bands).
const INTERVALS: [f64; 4] = [-2.5, -0.5, -2.5, 1.5];
/// Cruise sits in the middle of Solid.
const CRUISE: f64 = -0.5;
/// A rest song: the middle of Comfy.
const REST: f64 = -2.5;

/// One player in a run.
#[derive(Debug, Clone)]
pub struct RunPlayer {
    pub name: String,
    /// A Guest: songs are picked for the others, and the run learns nothing
    /// from how they play.
    pub guest: bool,
    /// Learned skill (from the start of the run, updated after each song
    /// that counts).
    pub skill: Skill,
    /// Playing on a keyboard: no fatigue.
    pub keyboard: bool,
    pub fatigue: Fatigue,
    /// The level each song this run was played at.
    pub perf: Vec<f64>,
}

impl RunPlayer {
    /// Fatigue 0-1 now (always 0 on a keyboard).
    pub fn tired(&self, now: f64) -> f64 {
        if self.keyboard || self.guest {
            0.0
        } else {
            self.fatigue.level(now)
        }
    }

    /// The level to aim this player's next song at, before the mode's
    /// offset.
    fn base(&self, mode: Mode, now: f64) -> f64 {
        let offset = 1.5 * self.tired(now);
        match mode {
            Mode::Redline => {
                // Near the best of the last three songs (the profile level
                // to start), a little above it while fresh.
                let best = self
                    .perf
                    .iter()
                    .rev()
                    .take(3)
                    .copied()
                    .fold(self.skill.overall, f64::max);
                best + 0.5 - offset
            }
            _ => self.skill.overall - offset,
        }
    }
}

/// What the run plans next.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// Index into the song library.
    pub song: usize,
    /// Simfile chart per player.
    pub charts: Vec<usize>,
    /// How it fits the player it was picked for.
    pub fit: Fit,
    /// An Intervals rest song.
    pub rest: bool,
}

/// A Nonstop run in progress.
#[derive(Debug, Clone)]
pub struct Run {
    pub mode: Mode,
    pub players: Vec<RunPlayer>,
    /// Song ids played this run.
    pub played: Vec<String>,
    /// Songs finished.
    pub songs: u32,
    /// Position in the Intervals pattern.
    step: usize,
    /// The song now playing (or about to) is a rest song.
    pub rest_now: bool,
    /// The last planned song was a rest (no two in a row).
    last_rest: bool,
    /// Play only this group's songs (Lee, Dec 20: Nonstop inside a group
    /// or subgroup). `None` = the whole library.
    pub scope: Option<Scope>,
}

/// The songs a Nonstop run is limited to.
#[derive(Debug, Clone, PartialEq)]
pub struct Scope {
    /// The group's name, shown in the run's titles.
    pub name: String,
    /// Song ids.
    pub songs: HashSet<String>,
}

impl Run {
    pub fn new(mode: Mode, profile: &Profile, presets: &[Launcher], now: f64) -> Self {
        let players = presets
            .iter()
            .map(|l| RunPlayer {
                name: l.name.clone(),
                guest: l.guest(),
                skill: crate::skill::skill_of(profile, l),
                keyboard: crate::skill::on_keyboard(profile, l),
                fatigue: Fatigue::new(now),
                perf: Vec::new(),
            })
            .collect();
        Run {
            mode,
            players,
            played: Vec::new(),
            songs: 0,
            step: 0,
            rest_now: false,
            last_rest: false,
            scope: None,
        }
    }

    /// The run's title: the mode, plus the group when limited to one
    /// ("CRUISE IN SUMMER CONTEST 2019").
    pub fn title(&self) -> String {
        let mode = self.mode.name().to_uppercase();
        match &self.scope {
            Some(s) => format!("{mode} IN {}", s.name.to_uppercase()),
            None => mode,
        }
    }

    /// The player songs are picked for: the highest learned Overall, a Guest
    /// only among Guests.
    pub fn lead(&self) -> usize {
        (0..self.players.len())
            .max_by(|&a, &b| {
                let guest = |p: usize| self.players[p].guest;
                let known = guest(b).cmp(&guest(a));
                let level = self.players[a]
                    .skill
                    .overall
                    .total_cmp(&self.players[b].skill.overall);
                known.then(level).then(b.cmp(&a))
            })
            .unwrap_or(0)
    }

    /// Whether the next song should be a rest (Intervals, someone over
    /// 60% tired, and the last song wasn't one).
    fn wants_rest(&self, now: f64) -> bool {
        self.mode == Mode::Intervals
            && !self.last_rest
            && self.players.iter().any(|p| p.tired(now) > REST_AT)
    }

    /// Target levels per player for the next song, and whether it's a rest.
    pub fn targets(&self, now: f64) -> (Vec<f64>, bool) {
        let rest = self.wants_rest(now);
        let off = if rest {
            REST
        } else {
            match self.mode {
                Mode::Cruise => CRUISE,
                Mode::Redline => 0.0,
                Mode::Intervals => INTERVALS[self.step % INTERVALS.len()],
            }
        };
        (
            self.players
                .iter()
                .map(|p| p.base(self.mode, now) + off)
                .collect(),
            rest,
        )
    }

    /// Picks the next song from `songs` (index, summary, playable), not one
    /// played this run or in `skip`. `seed` varies the pick among the songs
    /// that fit about as well as the best.
    pub fn plan<'a, I>(
        &mut self,
        songs: I,
        style: ChartStyle,
        skip: &HashSet<&str>,
        seed: u64,
        now: f64,
    ) -> Option<Planned>
    where
        I: IntoIterator<Item = (usize, &'a SongSummary)>,
    {
        let (targets, rest) = self.targets(now);
        let lead = self.lead();
        let lead_target = targets[lead];
        let played: HashSet<&str> = self.played.iter().map(String::as_str).collect();
        let in_scope =
            |s: &SongSummary| self.scope.as_ref().is_none_or(|g| g.songs.contains(&s.id));
        let all: Vec<(f64, usize, &'a SongSummary, usize)> = songs
            .into_iter()
            .filter(|(_, s)| in_scope(s))
            .filter_map(|(i, s)| {
                let c = closest(&s.charts, style, lead_target)?;
                Some(((c.level() - lead_target).abs(), i, s, c.index))
            })
            .collect();
        let fresh = |c: &&(f64, usize, &'a SongSummary, usize)| {
            !played.contains(c.2.id.as_str()) && !skip.contains(c.2.id.as_str())
        };
        let mut cands: Vec<_> = all.iter().filter(fresh).copied().collect();
        if cands.is_empty() && self.scope.is_some() && skip.is_empty() {
            // A group played through: go round it again (not the song
            // just played, unless it's the only one).
            let last = self.played.last().map(String::as_str);
            cands = all
                .iter()
                .filter(|c| Some(c.2.id.as_str()) != last)
                .copied()
                .collect();
            if cands.is_empty() {
                cands = all.clone();
            }
        }
        if cands.is_empty() {
            // Ran out: allow songs played before this run.
            return None;
        }
        cands.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let best = cands[0].0;
        let near: Vec<_> = cands
            .iter()
            .take_while(|c| c.0 <= best + 0.5)
            .take(8)
            .collect();
        let (_, song, summary, lead_chart) = *near[(seed % near.len() as u64) as usize];
        let charts = targets
            .iter()
            .enumerate()
            .map(|(p, t)| {
                if p == lead {
                    lead_chart
                } else {
                    closest(&summary.charts, style, *t).map_or(lead_chart, |c| c.index)
                }
            })
            .collect();
        let level = summary
            .charts
            .iter()
            .find(|c| c.index == lead_chart)
            .map_or(lead_target, ChartSummary::level);
        self.rest_now = rest;
        Some(Planned {
            song,
            charts,
            fit: Fit::of(level - self.players[lead].skill.overall),
            rest,
        })
    }

    /// The planned song starts: remember it and move the pattern on.
    pub fn start(&mut self, id: &str) {
        self.played.push(id.to_string());
        if self.rest_now {
            self.last_rest = true;
        } else {
            self.last_rest = false;
            self.step += 1;
        }
    }

    /// Player `p` finished a song (ended at `now`, `seconds` long) on a
    /// chart rated `(overall, fitness)`, scoring `accuracy`. Returns
    /// whether the play may count toward their profile skill.
    pub fn finish(
        &mut self,
        p: usize,
        now: f64,
        seconds: f64,
        chart: (f64, f64),
        accuracy: f64,
    ) -> bool {
        let Some(pl) = self.players.get_mut(p).filter(|pl| !pl.guest) else {
            return true;
        };
        let load = if pl.keyboard {
            0.0
        } else {
            pl.fatigue.load_level(now - seconds)
        };
        let tired = load >= FRESH;
        let residual = pl.skill.residual(chart.0, accuracy);
        pl.perf.push(pl.skill.overall + residual);
        if !pl.keyboard {
            // Scores only say something about fatigue on Solid-or-harder
            // charts.
            let solid_up = chart.0 - pl.skill.overall >= -1.5;
            pl.fatigue.add_song(
                now,
                seconds,
                chart.1,
                pl.skill.fitness,
                solid_up.then_some(residual),
            );
        }
        !tired || residual > TIRED_COUNTS_ABOVE || residual < -(1.5 * load + TIRED_EXPLAINS_MARGIN)
    }

    /// Whether player `p` wasn't tired yet at `at` (when the song started).
    pub fn rested(&self, p: usize, at: f64) -> bool {
        self.players
            .get(p)
            .is_none_or(|pl| pl.keyboard || pl.fatigue.load_level(at) < FRESH)
    }

    /// Player `p` played a song whose score says nothing (the level was
    /// changed mid-song): it only tires them. `fitness` is the chart's.
    pub fn tire(&mut self, p: usize, now: f64, seconds: f64, fitness: f64) {
        if let Some(pl) = self.players.get_mut(p).filter(|pl| !pl.keyboard) {
            pl.fatigue
                .add_song(now, seconds, fitness, pl.skill.fitness, None);
        }
    }

    /// Player `p`'s profile skill after a counted song: later picks aim at
    /// it (a run that started too high comes down at once). `keyboard`: what
    /// the song was really played on.
    pub fn relearn(&mut self, p: usize, skill: Skill, keyboard: bool) {
        if let Some(pl) = self.players.get_mut(p) {
            pl.skill = skill;
            pl.keyboard = keyboard;
        }
    }

    /// Run header text: mode, song number and each pad player's fatigue.
    pub fn header(&self, now: f64) -> String {
        let head = format!("{} \u{b7} SONG {}", self.title(), self.songs + 1);
        match self.status(now) {
            s if s.is_empty() => head,
            s => format!("{head} \u{b7} {s}"),
        }
    }

    /// Whether the next song is a rest, and each pad player's fatigue.
    pub fn status(&self, now: f64) -> String {
        let mut parts = Vec::new();
        if self.rest_now {
            parts.push("+REST".to_string());
        }
        for p in self.players.iter().filter(|p| !p.keyboard && !p.guest) {
            let t = p.tired(now);
            if t < FRESH {
                parts.push(format!("{} FRESH", p.name.to_uppercase()));
            } else {
                parts.push(format!(
                    "{} TIRED {:.0}% \u{b7} fresh ~{} min",
                    p.name.to_uppercase(),
                    t * 100.0,
                    p.fatigue.minutes_to_fresh(now)
                ));
            }
        }
        parts.join(" \u{b7} ")
    }
}

/// The `style` chart whose level is closest to `target` (ties: easier).
fn closest(charts: &[ChartSummary], style: ChartStyle, target: f64) -> Option<&ChartSummary> {
    charts.iter().filter(|c| c.style == style).min_by(|a, b| {
        (a.level() - target)
            .abs()
            .total_cmp(&(b.level() - target).abs())
            .then(a.meter.cmp(&b.meter))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_chart::Difficulty;

    fn song(id: &str, levels: &[f64]) -> SongSummary {
        SongSummary {
            id: id.into(),
            title: id.into(),
            artist: String::new(),
            pack: String::new(),
            parent: String::new(),
            charts: levels
                .iter()
                .enumerate()
                .map(|(i, l)| ChartSummary {
                    index: i,
                    style: ChartStyle::Single,
                    difficulty: Difficulty::Medium,
                    meter: l.round() as i32,
                    rating_x10: Some((l * 10.0).round() as i32),
                })
                .collect(),
        }
    }

    fn player(overall: f64) -> RunPlayer {
        RunPlayer {
            name: "Lee".into(),
            guest: false,
            skill: Skill::starting(overall),
            keyboard: false,
            fatigue: Fatigue::new(0.0),
            perf: Vec::new(),
        }
    }

    fn run(mode: Mode, players: Vec<RunPlayer>) -> Run {
        Run {
            mode,
            players,
            played: Vec::new(),
            songs: 0,
            step: 0,
            rest_now: false,
            last_rest: false,
            scope: None,
        }
    }

    fn library() -> Vec<SongSummary> {
        (1..=14)
            .map(|l| song(&format!("s{l}"), &[f64::from(l)]))
            .collect()
    }

    fn plan(r: &mut Run, lib: &[SongSummary], now: f64) -> Planned {
        let p = r
            .plan(
                lib.iter().enumerate(),
                ChartStyle::Single,
                &HashSet::new(),
                0,
                now,
            )
            .unwrap();
        r.start(&lib[p.song].id);
        p
    }

    #[test]
    fn intervals_follow_the_pattern_and_never_repeat() {
        let lib = library();
        let mut r = run(Mode::Intervals, vec![player(9.0)]);
        let levels: Vec<i32> = (0..4)
            .map(|_| lib[plan(&mut r, &lib, 0.0).song].charts[0].meter)
            .collect();
        // Comfy 6.5 -> 6, Solid 8.5 -> 8, Comfy again -> 7 (6 is played), Spicy 10.5 -> 10.
        assert_eq!(levels, vec![6, 8, 7, 10]);
        assert_eq!(r.played.len(), 4);
    }

    #[test]
    fn a_run_in_a_group_stays_in_it_and_goes_round_again() {
        let lib = library();
        let mut r = run(Mode::Cruise, vec![player(9.0)]);
        r.scope = Some(Scope {
            name: "Pack".into(),
            songs: ["s2", "s3"].iter().map(|s| s.to_string()).collect(),
        });
        assert_eq!(r.title(), "CRUISE IN PACK");
        let ids: Vec<&str> = (0..4)
            .map(|_| lib[plan(&mut r, &lib, 0.0).song].id.as_str())
            .collect();
        // Only the group's songs, never the same one twice in a row.
        assert!(ids.iter().all(|i| *i == "s2" || *i == "s3"), "{ids:?}");
        assert!(ids.windows(2).all(|w| w[0] != w[1]), "{ids:?}");
    }

    #[test]
    fn tired_players_get_easier_songs_and_a_rest() {
        let lib = library();
        let mut r = run(Mode::Intervals, vec![player(9.0)]);
        // Heavy load: well over 60%.
        for k in 0..6 {
            r.players[0]
                .fatigue
                .add_song(240.0 * f64::from(k + 1), 240.0, 10.0, 9.0, None);
        }
        let now = 240.0 * 6.0;
        assert!(r.players[0].tired(now) > REST_AT);
        let p = plan(&mut r, &lib, now);
        assert!(p.rest);
        // Never two rests in a row.
        let q = plan(&mut r, &lib, now);
        assert!(!q.rest);
    }

    #[test]
    fn cruise_aims_at_solid_and_multiplayer_at_the_lead() {
        let lib = vec![
            song("a", &[4.0, 6.0, 8.0, 9.0, 11.0]),
            song("b", &[3.0, 12.0]),
        ];
        let mut r = run(Mode::Cruise, vec![player(5.0), player(9.0)]);
        assert_eq!(r.lead(), 1);
        let p = plan(&mut r, &lib, 0.0);
        assert_eq!(p.song, 0);
        // Lead: 8.5 -> 8 (or 9); P1: 4.5 -> 4.
        assert_eq!(p.charts[0], 0);
        assert!(p.charts[1] == 2 || p.charts[1] == 3);
        assert_eq!(p.fit, Fit::Solid);
    }

    #[test]
    fn redline_follows_the_best_recent_performance() {
        let lib = library();
        let mut r = run(Mode::Redline, vec![player(9.0)]);
        // Profile 9 + 0.5 -> 9 (ties go easier).
        assert_eq!(lib[plan(&mut r, &lib, 0.0).song].charts[0].meter, 9);
        r.players[0].perf.push(11.0);
        assert!(lib[plan(&mut r, &lib, 0.0).song].charts[0].meter >= 11);
    }

    #[test]
    fn tired_dips_dont_count_but_clear_highs_do() {
        let mut r = run(Mode::Cruise, vec![player(9.0)]);
        // Fresh: anything counts.
        assert!(r.finish(0, 240.0, 240.0, (9.0, 9.0), 0.70));
        for k in 0..4 {
            r.players[0]
                .fatigue
                .add_song(480.0 + 240.0 * f64::from(k), 240.0, 10.0, 9.0, None);
        }
        let now = 480.0 + 240.0 * 4.0 + 240.0;
        assert!(!r.finish(0, now, 240.0, (9.0, 9.0), 0.80));
        assert!(r.finish(0, now + 240.0, 240.0, (9.0, 9.0), 0.985));
    }

    #[test]
    fn a_tired_miss_too_big_for_fatigue_counts() {
        let mut r = run(Mode::Cruise, vec![player(11.0)]);
        assert!(r.finish(0, 240.0, 240.0, (10.5, 10.5), 0.50));
        // Two big misses: the second is tired by load, but the shortfall
        // (about 4 levels) is far more than fatigue explains.
        assert!(r.finish(0, 488.0, 240.0, (10.5, 10.5), 0.50));
        // A small dip while tired still doesn't count.
        assert!(!r.finish(0, 736.0, 240.0, (10.5, 10.5), 0.85));
    }
}
