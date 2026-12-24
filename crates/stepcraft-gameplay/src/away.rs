//! Abandoned songs: a player who stopped pressing anything for a good part
//! of a song says nothing about their skill, so the play is kept out of
//! their averages (Lee, Dec 24, 2026: "detect these and not add abandon
//! songs to averages, like if you don't input anything for a certain
//! percentage of the song").
//!
//! A stretch is *away* once steps have gone by missed for [`AWAY_SECONDS`]
//! without the player pressing a single arrow. A play is abandoned when away
//! stretches hold [`ABANDONED_SHARE`] of its steps. Trying and missing isn't
//! being away, however bad the score, and a player who failed first and only
//! then stopped still made a real attempt: it counts up to the fail.
//!
//! The thresholds are estimates (Claude Opus 5.6, December 2026) from the
//! first 30 logged plays: the two abandoned ones were 70% and 94% away, and
//! the longest pause in a real attempt was 13% (a child tiring at the end).
//! See AGENTS.md about offering a re-review.

/// Real seconds of missed steps without a press that make a stretch away.
pub const AWAY_SECONDS: f64 = 10.0;
/// The share of the steps in away stretches that makes a play abandoned.
pub const ABANDONED_SHARE: f64 = 0.25;
/// Between two missed steps at most this much counts toward
/// [`AWAY_SECONDS`]: a break in the chart isn't anyone being away.
const MAX_GAP: f64 = 2.0;
/// Someone who stopped at most this long (real seconds) before life ran out
/// stopped because of the fail, not the other way around.
const FAIL_GRACE: f64 = 1.0;

/// Follows one player through a song.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AwayWatch {
    /// Rows judged so far.
    rows: u32,
    /// Rows in finished away stretches.
    away: u32,
    /// Song time the first finished away stretch began.
    first: Option<f64>,
    /// The current stretch without a press.
    run: Run,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Run {
    start: f64,
    last: f64,
    rows: u32,
    /// Real seconds, long gaps cut to [`MAX_GAP`].
    seconds: f64,
}

impl Run {
    fn is_away(&self) -> bool {
        self.seconds >= AWAY_SECONDS
    }
}

impl AwayWatch {
    /// The player pressed an arrow (hitting something or not).
    pub fn press(&mut self) {
        if self.run.is_away() {
            self.away += self.run.rows;
            self.first.get_or_insert(self.run.start);
        }
        self.run = Run::default();
    }

    /// A row at song time `time` was judged.
    pub fn row(&mut self, time: f64, missed: bool, music_rate: f64) {
        self.rows += 1;
        if !missed {
            return;
        }
        let run = &mut self.run;
        if run.rows == 0 {
            run.start = time;
        } else {
            run.seconds += ((time - run.last) / music_rate).clamp(0.0, MAX_GAP);
        }
        run.last = time;
        run.rows += 1;
    }

    /// The share (0-1) of the rows judged so far that went by while away.
    pub fn share(&self) -> f64 {
        let open = if self.run.is_away() { self.run.rows } else { 0 };
        f64::from(self.away + open) / f64::from(self.rows.max(1))
    }

    /// Whether the play was abandoned. `failed_at` is the song time life ran
    /// out: a player who only stopped then made a real attempt.
    pub fn abandoned(&self, failed_at: Option<f64>) -> bool {
        if self.share() < ABANDONED_SHARE {
            return false;
        }
        let from = self.first.unwrap_or(self.run.start);
        failed_at.is_none_or(|t| t > from + FAIL_GRACE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 100 s song with a step every half second; the player presses for
    /// each step where `plays` says so.
    fn song(plays: impl Fn(f64) -> bool) -> AwayWatch {
        let mut w = AwayWatch::default();
        for i in 0..200 {
            let t = f64::from(i) * 0.5;
            let hit = plays(t);
            if hit {
                w.press();
            }
            w.row(t, !hit, 1.0);
        }
        w
    }

    #[test]
    fn walking_away_is_abandoned() {
        // Lee's "My Life Is So Crazy": nothing for 71 s, then played on.
        let w = song(|t| t >= 71.0);
        assert!((w.share() - 0.71).abs() < 0.01, "{}", w.share());
        assert!(w.abandoned(Some(10.5)));
        // Played a little, then left for good.
        assert!(song(|t| t < 16.0).abandoned(Some(22.5)));
        assert!(song(|t| t < 60.0).abandoned(None));
    }

    #[test]
    fn a_real_attempt_counts() {
        assert!(!song(|_| true).abandoned(None));
        // Stopped for the last 13 s.
        assert!(!song(|t| t < 87.0).abandoned(None));
        // Hits one step in ten: bad, but trying.
        let w = song(|t| t % 5.0 == 0.0);
        assert_eq!(w.share(), 0.0);
        assert!(!w.abandoned(Some(8.0)));
        // Failed at 40 s and only then stopped.
        assert!(!song(|t| t < 40.5).abandoned(Some(40.0)));
        // The last few misses before the fail don't change that.
        assert!(!song(|t| t < 39.5).abandoned(Some(40.2)));
    }

    #[test]
    fn presses_that_hit_nothing_are_not_away() {
        let mut w = AwayWatch::default();
        for i in 0..200 {
            let t = f64::from(i) * 0.5;
            if i % 8 == 0 {
                w.press();
            }
            w.row(t, true, 1.0);
        }
        assert!(!w.abandoned(Some(8.0)));
    }

    #[test]
    fn breaks_in_the_chart_are_not_away() {
        let mut w = AwayWatch::default();
        for i in 0..4 {
            w.row(f64::from(i) * 30.0, true, 1.0);
        }
        assert_eq!(w.share(), 0.0);
    }
}
