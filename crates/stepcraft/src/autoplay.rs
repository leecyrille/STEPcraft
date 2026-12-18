//! Autoplay: a perfect input script for a chart, fed to the judge like real
//! presses (used for the attract/CoinOps capture and for testing).

use stepcraft_chart::{Note, NoteKind, TimingData};

/// One scripted panel change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoInput {
    pub time: f64,
    pub column: u8,
    pub pressed: bool,
}

/// How long a tap is held.
const TAP_HOLD: f64 = 0.04;
/// Roll re-tap interval.
const ROLL_RETAP: f64 = 0.15;

/// Builds the script: every step hit dead on, holds held to the end, rolls
/// re-tapped, lifts released on time, mines avoided.
pub fn script(notes: &[Note], timing: &TimingData, columns: u8) -> Vec<AutoInput> {
    let mut out = Vec::new();
    let mut push = |time: f64, column: u8, pressed: bool| {
        out.push(AutoInput {
            time,
            column,
            pressed,
        })
    };
    for n in notes.iter().filter(|n| n.column < columns) {
        if !timing.is_judgable_row(n.row) {
            continue;
        }
        let t = timing.time_at_row(n.row);
        let end = n.end_row.map_or(t, |r| timing.time_at_row(r));
        match n.kind {
            NoteKind::Tap => {
                push(t, n.column, true);
                push(t + TAP_HOLD, n.column, false);
            }
            NoteKind::Hold => {
                push(t, n.column, true);
                push(end + 0.02, n.column, false);
            }
            NoteKind::Roll => {
                push(t, n.column, true);
                let mut k = t + ROLL_RETAP;
                while k < end {
                    push(k - 0.01, n.column, false);
                    push(k, n.column, true);
                    k += ROLL_RETAP;
                }
                push(end + 0.02, n.column, false);
            }
            NoteKind::Lift => {
                push(t - 0.1, n.column, true);
                push(t, n.column, false);
            }
            NoteKind::Mine | NoteKind::Fake => {}
        }
    }
    // Releases first at equal times so a release never swallows a press.
    out.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.pressed.cmp(&b.pressed)));
    out
}

/// Plays a script against the clock: hands out every input due by `now`.
#[derive(Debug, Clone, Default)]
pub struct AutoPlayer {
    script: Vec<AutoInput>,
    next: usize,
}

impl AutoPlayer {
    pub fn new(script: Vec<AutoInput>) -> Self {
        AutoPlayer { script, next: 0 }
    }

    /// Inputs with `time <= now` not handed out yet.
    pub fn due(&mut self, now: f64) -> &[AutoInput] {
        let start = self.next;
        while self.next < self.script.len() && self.script[self.next].time <= now {
            self.next += 1;
        }
        &self.script[start..self.next]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_gameplay::{GameplayConfig, Grade, PlayerSession};

    #[test]
    fn autoplay_scores_aaaa_on_every_test_chart() {
        let song = stepcraft_chart::parse_sm(&crate::testsong::simfile()).unwrap();
        for chart in &song.charts {
            let timing = chart.timing(&song);
            let cols = chart.columns;
            let mut s = PlayerSession::new(&chart.notes, timing, cols, &GameplayConfig::default());
            let mut ap = AutoPlayer::new(script(&chart.notes, timing, cols));
            let mut t = -2.0;
            while t < 30.0 {
                for i in ap.due(t).to_vec() {
                    if i.pressed {
                        s.press(i.column, i.time);
                    } else {
                        s.release(i.column, i.time);
                    }
                }
                s.update(t);
                t += 1.0 / 60.0;
            }
            assert!(s.is_finished());
            assert_eq!(s.grade(), Grade::AAAA, "meter {}", chart.meter);
            assert_eq!(s.score.percent(), 1.0);
        }
    }
}
