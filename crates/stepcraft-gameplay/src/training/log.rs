//! What happened in each phrase, and what it shows about the player.

use super::{Lesson, Measure, Stance};

/// A stretch of a phrase that measures one thing.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub what: Measure,
    /// Steps a second, as `what` counts them.
    pub speed: f64,
    /// The other side of a quick group: how often it comes while this is how
    /// close its steps are, and the other way round (0: there is none).
    pub other: f64,
    /// Beats from the start of the phrase.
    pub from: f64,
    pub to: f64,
    /// Rows judged that say something about it, and how many were lost.
    pub due: u32,
    pub lost: u32,
}

impl Part {
    pub fn new(what: Measure, speed: f64, from: f64, to: f64) -> Self {
        Part {
            what,
            speed,
            other: 0.0,
            from,
            to,
            due: 0,
            lost: 0,
        }
    }
}

/// One phrase as it went. Fills up while the phrase plays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    pub lesson: Option<Lesson>,
    /// Steps a second asked for.
    pub speed: f64,
    /// Rows the player is to step (demonstrations don't count).
    pub total: u32,
    /// Rows judged so far, and how many of them were lost (Boo or missed).
    pub due: u32,
    pub lost: u32,
    /// Rows that say something about the speed (not the first of a burst),
    /// and how many of them were lost.
    pub quick: u32,
    pub quick_lost: u32,
    /// The same by stretch (the Assessment).
    pub parts: Vec<Part>,
    /// Rows hit Great or better, and Perfect or better.
    pub great: u32,
    pub perfect: u32,
    /// Real milliseconds off, negative early, in order.
    pub offsets: Vec<f32>,
    /// Per arrow (left, down, up, right).
    pub arrow_due: [u32; 4],
    pub arrow_lost: [u32; 4],
    pub holds: u32,
    pub holds_dropped: u32,
    pub bombs: u32,
    pub bombs_hit: u32,
    /// Milliseconds between the feet of each jump.
    pub jump_gaps: Vec<f32>,
    /// Arrows pressed.
    pub presses: u32,
    /// Presses while there were steps to do (the second half of a double tap
    /// left out), and how many of them came in a hurry and hit nothing.
    pub tries: u32,
    pub stray: u32,
    /// Slow steps, and how many of them came with no foot left on an arrow
    /// just before: the player had gone back to the middle (or steps very
    /// lightly, so it is only ever a hint).
    pub waits: u32,
    pub empty: u32,
}

impl Outcome {
    /// A row at `beat` that says something about the speed was judged.
    pub fn quick_row(&mut self, beat: f64, lost: bool) {
        self.quick += 1;
        self.quick_lost += u32::from(lost);
        let near = |p: &&mut Part| (p.from - 1e-6..p.to - 1e-6).contains(&beat);
        if let Some(p) = self.parts.iter_mut().find(near) {
            p.due += 1;
            p.lost += u32::from(lost);
        }
    }

    /// Share of the judged rows that were hit (1 before the first).
    pub fn hit(&self) -> f64 {
        if self.due == 0 {
            return 1.0;
        }
        f64::from(self.due - self.lost) / f64::from(self.due)
    }

    /// [`hit`](Self::hit), with dropped holds and bombs held against it.
    pub fn clean(&self) -> f64 {
        let all = self.due + self.holds + self.bombs;
        if all == 0 {
            return 1.0;
        }
        let bad = self.lost + self.holds_dropped + self.bombs_hit;
        1.0 - f64::from(bad.min(all)) / f64::from(all)
    }

    /// Share of the judged rows hit Perfect or better.
    pub fn sharp(&self) -> f64 {
        f64::from(self.perfect) / f64::from(self.due.max(1))
    }

    /// Enough judged to act on.
    pub fn enough(&self) -> bool {
        self.due >= 4 || (self.total > 0 && self.due * 2 >= self.total)
    }

    /// Between slow steps no arrow stays pressed.
    pub fn returns(&self) -> bool {
        self.waits >= 4 && self.empty * 3 >= self.waits * 2
    }

    /// Nobody there: steps went by and nothing was pressed.
    pub fn away(&self) -> bool {
        self.due >= 6 && self.presses == 0
    }

    /// Hammering the arrows, whatever comes: far more presses than steps,
    /// many of them for nothing. A stray step, a double tap, stepping on
    /// every beat or missing a fast run is none of that.
    pub fn mashing(&self) -> bool {
        let asked: u32 = self.arrow_due.iter().sum();
        self.stray >= 5 && f64::from(self.tries) >= 1.6 * f64::from(asked)
    }

    /// It says something about what the player can do.
    pub fn counts(&self) -> bool {
        !self.away() && !self.mashing()
    }

    fn mean(&self) -> Option<f64> {
        (self.offsets.len() >= 8).then(|| {
            // The middle one: a few wild steps don't move it.
            let mut v = self.offsets.clone();
            v.sort_by(f32::total_cmp);
            f64::from(v[v.len() / 2])
        })
    }

    /// How far the hits spread around their middle (ms).
    pub fn spread(&self) -> Option<f64> {
        let m = self.mean()?;
        let n = self.offsets.len() as f64;
        let var = self
            .offsets
            .iter()
            .map(|o| (f64::from(*o) - m).powi(2))
            .sum::<f64>()
            / n;
        Some(var.sqrt())
    }

    /// Milliseconds later at the end than at the start.
    fn drift(&self) -> Option<f64> {
        let n = self.offsets.len();
        if n < 12 {
            return None;
        }
        let third = n / 3;
        let mean = |s: &[f32]| s.iter().map(|o| f64::from(*o)).sum::<f64>() / s.len() as f64;
        Some(mean(&self.offsets[n - third..]) - mean(&self.offsets[..third]))
    }

    /// The one thing most worth telling the player, if anything stands out.
    pub fn finding(&self) -> Option<Finding> {
        if self.due < 8 {
            return None;
        }
        if self.holds >= 2 && self.holds_dropped * 2 >= self.holds {
            return Some(Finding::HoldDropped);
        }
        if self.jump_gaps.len() >= 4 {
            let mut g = self.jump_gaps.clone();
            g.sort_by(f32::total_cmp);
            if g[g.len() / 2] > 45.0 {
                return Some(Finding::JumpSplit);
            }
        }
        if self.lost >= 3 {
            let (arrow, lost) = (0..4)
                .map(|a| (a, self.arrow_lost[a]))
                .max_by_key(|(_, n)| *n)
                .unwrap_or((0, 0));
            let share = f64::from(lost) / f64::from(self.arrow_due[arrow].max(1));
            let others = (self.lost.saturating_sub(lost)) as f64;
            if lost >= 3 && share >= 0.4 && f64::from(lost) > 1.5 * others {
                return Some(Finding::Arrow(arrow as u8));
            }
        }
        if let Some(d) = self.drift() {
            if d < -30.0 {
                return Some(Finding::Rushing);
            }
            if d > 35.0 {
                return Some(Finding::Dragging);
            }
        }
        match self.mean() {
            // All off by the same: more likely the screen or the speakers
            // than the player.
            Some(m) if m.abs() > 40.0 && self.spread().is_some_and(|s| s < 18.0) => {
                Some(Finding::Lag)
            }
            Some(m) if m < -28.0 => Some(Finding::Early),
            Some(m) if m > 28.0 => Some(Finding::Late),
            _ => None,
        }
    }
}

/// What the numbers of a phrase show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Finding {
    Early,
    Late,
    /// Off by the same every time, as when the screen or sound lags.
    Lag,
    /// Earlier and earlier.
    Rushing,
    /// Later and later.
    Dragging,
    /// Most of the misses are on one arrow.
    Arrow(u8),
    HoldDropped,
    /// The feet of the jumps land apart.
    JumpSplit,
}

impl Finding {
    /// The coach's moment for it.
    pub fn moment(self) -> &'static str {
        match self {
            Finding::Early => "diag.early",
            Finding::Late => "diag.late",
            Finding::Lag => "diag.lag",
            Finding::Rushing => "diag.rushing",
            Finding::Dragging => "diag.dragging",
            Finding::Arrow(0) => "diag.arrow.left",
            Finding::Arrow(1) => "diag.arrow.down",
            Finding::Arrow(2) => "diag.arrow.up",
            Finding::Arrow(_) => "diag.arrow.right",
            Finding::HoldDropped => "diag.hold_dropped",
            Finding::JumpSplit => "diag.jump_split",
        }
    }
}

/// Every phrase of a run, in order.
#[derive(Debug, Clone, Default)]
pub struct Log {
    pub phrases: Vec<Outcome>,
    /// Where the feet are when the next phrase starts.
    pub feet: Stance,
}

impl Log {
    pub fn last(&self) -> Option<&Outcome> {
        self.phrases.last()
    }

    /// Steps hit in the whole run.
    pub fn steps(&self) -> u32 {
        self.phrases.iter().map(|o| o.due - o.lost).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hits(offsets: Vec<f32>) -> Outcome {
        Outcome {
            due: offsets.len() as u32,
            offsets,
            ..Default::default()
        }
    }

    #[test]
    fn says_only_what_is_clear() {
        assert_eq!(hits(vec![5.0; 16]).finding(), None);
        // Off, but all over the place as people are.
        let around = |m: f32| {
            (0..16)
                .map(|i| m + [-30.0, 25.0, 0.0, 10.0][i % 4])
                .collect()
        };
        assert_eq!(hits(around(-40.0)).finding(), Some(Finding::Early));
        assert_eq!(hits(around(40.0)).finding(), Some(Finding::Late));
        assert_eq!(hits(vec![55.0; 16]).finding(), Some(Finding::Lag));
        assert_eq!(hits(vec![-40.0; 5]).finding(), None);
        let rushing = (0..16).map(|i| 10.0 - 5.0 * i as f32).collect();
        assert_eq!(hits(rushing).finding(), Some(Finding::Rushing));
    }

    #[test]
    fn one_bad_arrow_is_named() {
        let mut o = hits(vec![0.0; 16]);
        o.lost = 4;
        o.arrow_due = [4; 4];
        o.arrow_lost = [0, 0, 4, 0];
        assert_eq!(o.finding(), Some(Finding::Arrow(2)));
        o.arrow_lost = [1, 1, 1, 1];
        assert_eq!(o.finding(), None);
    }
}
