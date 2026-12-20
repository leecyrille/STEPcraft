//! Fatigue during a Nonstop run, estimated from play only (no heart rate:
//! Lee, Dec 20).
//!
//! Review history (keep this; add a line when you review it again):
//! - Design: Claude Fable 5.2, Dec 2026 rating review
//!   (https://claude.ai/artifact/WPspus6XFCSD1swzPZKLip): fatigue is one value
//!   per player from minutes played, fitness load and scores on Solid-or-harder
//!   songs (the first song of a run is skipped), recovering while resting in
//!   three pools (fast ~30 s, medium ~15 min, slow ~90 min); "fresh" is below
//!   15%; keyboard play has no fatigue.
//! - Implementation and the constants below: Claude Opus 5.5, Dec 2026. They
//!   are first guesses, not fitted to data; offer the maintainer a
//!   reassessment when there is play data (see AGENTS.md).
//!
//! Load: each song adds `minutes x intensity`, where intensity is
//! `2^((chart Fitness - player Fitness) / 2)` (a chart two levels above the
//! player's Fitness counts double), to every pool. Pools decay with their
//! half-lives between and after songs. Fatigue is
//! `1 - exp(-(fast / 40 + medium / 25 + slow / 60))` plus a score term: how
//! far below expectation the player scored (in levels) on the last three
//! Solid-or-harder songs, a quarter per level, clamped to 0-1.
//!
//! Rough feel at intensity 1 with 8 s breaks: one 4-minute song ~28%, two
//! ~41%, three ~53%, four ~60% (Intervals' rest point), five ~67%.

/// Below this the player counts as fresh.
pub const FRESH: f64 = 0.15;
/// Above this Intervals inserts an extra Comfy "+REST" song.
pub const REST_AT: f64 = 0.6;

const HALF_FAST: f64 = 30.0;
const HALF_MEDIUM: f64 = 15.0 * 60.0;
const HALF_SLOW: f64 = 90.0 * 60.0;

/// One player's fatigue during a run. Times are seconds on any steady
/// clock (Unix time in the game).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fatigue {
    fast: f64,
    medium: f64,
    slow: f64,
    /// When the pools were last brought up to date.
    at: f64,
    /// Shortfalls (levels below expectation, >= 0) of recent Solid+ songs.
    shortfalls: Vec<f64>,
    songs: u32,
}

impl Fatigue {
    pub fn new(now: f64) -> Self {
        Fatigue {
            at: now,
            ..Fatigue::default()
        }
    }

    fn decay(&mut self, now: f64) {
        let dt = (now - self.at).max(0.0);
        self.fast *= 0.5f64.powf(dt / HALF_FAST);
        self.medium *= 0.5f64.powf(dt / HALF_MEDIUM);
        self.slow *= 0.5f64.powf(dt / HALF_SLOW);
        self.at = self.at.max(now);
    }

    /// A song that ended at `now`: `seconds` long, the chart's Fitness
    /// against the player's, and (for Solid-or-harder charts) how many
    /// levels above (+) or below (-) expectation the player scored.
    pub fn add_song(
        &mut self,
        now: f64,
        seconds: f64,
        chart_fitness: f64,
        player_fitness: f64,
        residual: Option<f64>,
    ) {
        // Load builds up over the song: decay to its start, add, then decay
        // the fast pool across the song's own length.
        self.decay(now - seconds.max(0.0));
        let intensity = 2f64
            .powf((chart_fitness - player_fitness) / 2.0)
            .clamp(0.25, 2.5);
        let load = seconds.max(0.0) / 60.0 * intensity;
        self.fast += load;
        self.medium += load;
        self.slow += load;
        self.at = now;
        // The first song of a run says little about fatigue.
        if self.songs > 0 {
            if let Some(r) = residual {
                self.shortfalls.push((-r).max(0.0));
                if self.shortfalls.len() > 3 {
                    self.shortfalls.remove(0);
                }
            }
        }
        self.songs += 1;
    }

    /// Fatigue from load alone (minutes and intensity, not scores), 0-1.
    /// Deciding whether a low score counts uses this: a shortfall can't be
    /// its own excuse.
    pub fn load_level(&self, now: f64) -> f64 {
        let mut f = self.clone();
        f.decay(now);
        let load = f.fast / 40.0 + f.medium / 25.0 + f.slow / 60.0;
        (1.0 - (-load).exp()).clamp(0.0, 1.0)
    }

    /// Fatigue 0 (fresh) to 1 at `now`.
    pub fn level(&self, now: f64) -> f64 {
        let mut f = self.clone();
        f.decay(now);
        let load = f.fast / 40.0 + f.medium / 25.0 + f.slow / 60.0;
        let score = if f.shortfalls.is_empty() {
            0.0
        } else {
            0.25 * f.shortfalls.iter().sum::<f64>() / f.shortfalls.len() as f64
        };
        (1.0 - (-load).exp() + score).clamp(0.0, 1.0)
    }

    /// How many levels easier songs should be: up to 1.5 at 100%.
    pub fn offset(&self, now: f64) -> f64 {
        1.5 * self.level(now)
    }

    /// Minutes of rest until fresh (below [`FRESH`]), in whole minutes
    /// (capped at 3 hours).
    pub fn minutes_to_fresh(&self, now: f64) -> u32 {
        (0..=180)
            .find(|m| self.level(now + f64::from(*m) * 60.0) < FRESH)
            .unwrap_or(180)
    }

    pub fn songs(&self) -> u32 {
        self.songs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(songs: u32) -> (Fatigue, f64) {
        let mut f = Fatigue::new(0.0);
        let mut t = 0.0;
        for _ in 0..songs {
            t += 240.0;
            f.add_song(t, 240.0, 9.0, 9.0, None);
            t += 8.0;
        }
        (f, t)
    }

    #[test]
    fn builds_up_song_by_song_and_recovers() {
        let levels: Vec<f64> = (1..=5).map(|n| run(n).0.level(run(n).1)).collect();
        assert!(levels.windows(2).all(|w| w[1] > w[0]), "{levels:?}");
        assert!(levels[0] > FRESH && levels[0] < 0.35, "{levels:?}");
        assert!(levels[2] > 0.45 && levels[2] < 0.65, "{levels:?}");
        let (f, t) = run(4);
        assert!(f.level(t + 30.0 * 60.0) < f.level(t) * 0.6);
        assert!(f.minutes_to_fresh(t) > 20);
        assert!(f.minutes_to_fresh(t) < 180);
    }

    #[test]
    fn harder_charts_tire_more_and_shortfalls_add() {
        let mut easy = Fatigue::new(0.0);
        easy.add_song(240.0, 240.0, 6.0, 9.0, None);
        let mut hard = Fatigue::new(0.0);
        hard.add_song(240.0, 240.0, 11.0, 9.0, None);
        assert!(hard.level(240.0) > 2.0 * easy.level(240.0));
        let (mut f, t) = run(2);
        let before = f.level(t);
        let mut g = f.clone();
        f.add_song(t + 240.0, 240.0, 9.0, 9.0, Some(-1.0));
        g.add_song(t + 240.0, 240.0, 9.0, 9.0, Some(0.5));
        assert!(f.level(t + 240.0) > g.level(t + 240.0) + 0.2);
        assert!(g.level(t + 240.0) > before);
    }

    #[test]
    fn first_song_scores_are_skipped() {
        let mut f = Fatigue::new(0.0);
        f.add_song(240.0, 240.0, 9.0, 9.0, Some(-3.0));
        let mut g = Fatigue::new(0.0);
        g.add_song(240.0, 240.0, 9.0, 9.0, None);
        assert_eq!(f.level(240.0), g.level(240.0));
    }
}
