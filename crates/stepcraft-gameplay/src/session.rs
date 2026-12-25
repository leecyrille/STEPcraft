//! One player's run through a chart: [`Judge`] + [`ScoreKeeper`] + [`LifeMeter`].

use serde::{Deserialize, Serialize};
use stepcraft_chart::{Note, TimingData};

use crate::judge::{Judge, JudgeEvent, TimingWindows};
use crate::life::{FailMode, LifeConfig, LifeMeter};
use crate::score::{Grade, GradeConfig, ScoreKeeper, ScoreWeights};

/// All gameplay tuning in one serde-friendly struct.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GameplayConfig {
    pub windows: TimingWindows,
    pub score: ScoreWeights,
    pub grade: GradeConfig,
    pub life: LifeConfig,
    pub fail: FailMode,
}

/// A player's live gameplay state. Every input and clock update is routed
/// through the judge, and its events update score and life.
///
/// Once the player has failed with [`FailMode::On`], further input is
/// ignored ([`PlayerSession::is_stopped`]).
#[derive(Debug, Clone)]
pub struct PlayerSession {
    pub judge: Judge,
    pub score: ScoreKeeper,
    pub life: LifeMeter,
}

impl PlayerSession {
    /// Starts a run on `notes` with `columns` panels (4 or 8).
    pub fn new(notes: &[Note], timing: &TimingData, columns: u8, config: &GameplayConfig) -> Self {
        let judge = Judge::new(notes, timing, columns, config.windows.clone());
        let score = ScoreKeeper::new(judge.totals(), config.score.clone(), config.grade.clone());
        let life = LifeMeter::new(config.life.clone(), config.fail);
        Self { judge, score, life }
    }

    fn apply(&mut self, events: Vec<JudgeEvent>) -> Vec<JudgeEvent> {
        for e in &events {
            self.score.apply(e);
            self.life.apply(e);
        }
        events
    }

    /// Panel pressed at song time `time`.
    pub fn press(&mut self, column: u8, time: f64) -> Vec<JudgeEvent> {
        if self.is_stopped() {
            return Vec::new();
        }
        let e = self.judge.press(column, time);
        self.apply(e)
    }

    /// Panel released at song time `time`.
    pub fn release(&mut self, column: u8, time: f64) -> Vec<JudgeEvent> {
        if self.is_stopped() {
            return Vec::new();
        }
        let e = self.judge.release(column, time);
        self.apply(e)
    }

    /// Clock tick (call every frame with the audio-clock song time).
    pub fn update(&mut self, time: f64) -> Vec<JudgeEvent> {
        if self.is_stopped() {
            return Vec::new();
        }
        let e = self.judge.update(time);
        self.apply(e)
    }

    /// Switches to another chart mid-song (picked on the pause card, or the
    /// "Drop level" fail option): notes from `at` on come from `notes`, the
    /// score carries on, and life stays as it is.
    pub fn switch_to(&mut self, notes: &[Note], timing: &TimingData, at: f64) {
        let columns = self.judge.columns();
        let windows = self.judge.windows().clone();
        self.judge = Judge::new_from(notes, timing, columns, windows, at);
        self.score.continue_with(self.judge.totals());
    }

    /// The song goes back to `time` after a pause (see [`Judge::rewind`]).
    pub fn rewind(&mut self, time: f64) -> Vec<JudgeEvent> {
        let e = self.judge.rewind(time);
        self.apply(e)
    }

    /// Failed with Fail On: the song should end for this player.
    pub fn is_stopped(&self) -> bool {
        self.life.should_stop()
    }

    /// Everything judged, or stopped by failing.
    pub fn is_finished(&self) -> bool {
        self.judge.is_finished() || self.is_stopped()
    }

    /// Final (or current) grade, F if failed in either fail mode.
    pub fn grade(&self) -> Grade {
        self.score.grade(self.life.is_failed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_chart::parse_sm;

    const CHART: &str = "#BPMS:0=120;#OFFSET:0;\
        #NOTES:dance-single::Hard:8::\
        1000\n0100\n0010\n0001\n,\n2000\n0000\n3000\n0000\n,\n1001\nM000\n0000\n0000\n;";

    fn session(fail: FailMode) -> (PlayerSession, TimingData, Vec<Note>) {
        let song = parse_sm(CHART).unwrap();
        let chart = &song.charts[0];
        let config = GameplayConfig {
            fail,
            ..Default::default()
        };
        let timing = chart.timing(&song).clone();
        (
            PlayerSession::new(&chart.notes, &timing, 4, &config),
            timing,
            chart.notes.clone(),
        )
    }

    #[test]
    fn perfect_run_is_aaaa_100_percent() {
        let (mut s, timing, notes) = session(FailMode::On);
        let steps: Vec<&Note> = notes.iter().filter(|n| n.kind.is_scored_step()).collect();
        for row in steps.chunk_by(|a, b| a.row == b.row) {
            let t = timing.time_at_row(row[0].row);
            for n in row {
                s.press(n.column, t);
            }
            for n in row.iter().filter(|n| n.end_row.is_none()) {
                s.release(n.column, t + 0.05);
            }
        }
        // The hold stays down until the jump; the mine passes after release.
        s.update(10.0);
        assert!(s.is_finished());
        assert_eq!(s.score.percent(), 1.0);
        assert_eq!(s.grade(), Grade::AAAA);
        assert_eq!(s.score.max_combo(), 7);
        assert_eq!(s.score.counts().held, 1);
        assert_eq!(s.score.counts().mines_avoided, 1);
        assert!(s.life.life() > 0.5);
    }

    #[test]
    fn missing_everything() {
        let (mut s, _, _) = session(FailMode::On);
        s.update(10.0);
        assert_eq!(s.score.percent(), 0.0);
        // 6 missed rows: 0.5 - 6 * 0.08.
        assert!((s.life.life() - 0.02).abs() < 1e-9);
        assert!(!s.life.is_failed());
        assert_eq!(s.grade(), Grade::D);
        assert_eq!(s.score.counts().missed_hold, 1);
    }

    #[test]
    fn fail_on_stops_input_fail_off_does_not() {
        for (fail, stopped) in [(FailMode::On, true), (FailMode::Off, false)] {
            let song = parse_sm(CHART).unwrap();
            let chart = &song.charts[0];
            let config = GameplayConfig {
                fail,
                life: LifeConfig {
                    initial: 0.2,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut s = PlayerSession::new(&chart.notes, &song.timing, 4, &config);
            s.update(1.2); // three misses
            assert!(s.life.is_failed());
            assert_eq!(s.is_stopped(), stopped);
            assert_eq!(s.press(3, 1.5).is_empty(), stopped);
            assert_eq!(s.grade(), Grade::F);
        }
    }

    #[test]
    fn never_mode_never_fails() {
        let song = parse_sm(CHART).unwrap();
        let config = GameplayConfig {
            fail: FailMode::Never,
            life: LifeConfig {
                initial: 0.2,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut s = PlayerSession::new(&song.charts[0].notes, &song.timing, 4, &config);
        s.update(1.2);
        assert_eq!(s.life.life(), 0.0);
        assert!(!s.life.is_failed());
        assert!(!s.is_stopped());
        assert_ne!(s.grade(), Grade::F);
    }

    #[test]
    fn switch_to_carries_the_score_onto_the_rest_of_another_chart() {
        let song = parse_sm(CHART).unwrap();
        let chart = &song.charts[0];
        let config = GameplayConfig {
            fail: FailMode::Off,
            life: LifeConfig {
                initial: 0.2,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut s = PlayerSession::new(&chart.notes, &song.timing, 4, &config);
        s.update(1.2); // three misses
        assert!(s.life.is_failed());
        s.switch_to(&chart.notes, &song.timing, 1.3);
        assert_eq!(s.life.life(), 0.0, "life stays as it is");
        s.life.revive(0.5);
        assert_eq!(s.life.life(), 0.5);
        assert!(s.life.is_failed(), "the fail stays recorded");
        // Only the rows from 1.3 s on are left to judge (1.5, the hold, the jump).
        assert_eq!(s.judge.totals().step_rows, 3);
        assert_eq!(s.score.counts().miss, 3);
        let w = ScoreWeights::default();
        assert_eq!(
            s.score.possible_dance_points(),
            6 * i64::from(w.marvelous) + i64::from(w.held)
        );
        assert!(!s.press(3, 1.5).is_empty());
        assert_eq!(s.score.counts().marvelous, 1);
    }

    #[test]
    fn switching_before_the_first_step_is_a_fresh_start() {
        let (mut s, timing, notes) = session(FailMode::On);
        let fresh = s.clone();
        s.switch_to(&notes, &timing, -1.0);
        assert_eq!(s.judge.totals(), fresh.judge.totals());
        assert_eq!(
            s.score.possible_dance_points(),
            fresh.score.possible_dance_points()
        );
        assert_eq!(s.life.life(), fresh.life.life());
    }
}
