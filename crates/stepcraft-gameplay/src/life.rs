//! The life bar: StepMania 5's "Normal" `LifeMeterBar` with default metrics
//! and preferences (MIT): start at 0.5, `LifePercentChange*` per row / hold /
//! mine, `RegenComboAfterMiss` = 5, `HarshHotLifePenalty` on.

use serde::{Deserialize, Serialize};

use crate::judge::{HoldResult, JudgeEvent, TapJudgment};

/// What happens when the bar empties.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailMode {
    /// Fail On: the song stops when life reaches 0.
    #[default]
    On,
    /// Fail Off: play continues; the run is only marked failed.
    Off,
    /// Never fail: life can reach 0 but the run is never marked failed.
    Never,
}

/// Life bar tuning. Defaults are SM5's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LifeConfig {
    pub initial: f64,
    pub marvelous: f64,
    pub perfect: f64,
    pub great: f64,
    pub good: f64,
    pub boo: f64,
    pub miss: f64,
    pub hit_mine: f64,
    pub held: f64,
    pub let_go: f64,
    pub missed_hold: f64,
    /// After a life loss, this many gaining judgments are needed before life
    /// goes up again (SM `RegenComboAfterMiss`).
    pub regen_combo_after_miss: u32,
    /// Cap for the above (SM `MaxRegenComboAfterMiss`).
    pub max_regen_combo_after_miss: u32,
    /// At full life, any loss is at least 0.10 (SM `HarshHotLifePenalty`).
    pub harsh_hot_penalty: bool,
    /// Life at or above which the bar is "hot".
    pub hot_value: f64,
    /// Below this the bar shows danger.
    pub danger_threshold: f64,
}

impl Default for LifeConfig {
    fn default() -> Self {
        Self {
            initial: 0.5,
            marvelous: 0.008,
            perfect: 0.008,
            great: 0.004,
            good: 0.0,
            boo: -0.040,
            miss: -0.080,
            hit_mine: -0.160,
            held: 0.008,
            let_go: -0.080,
            missed_hold: 0.0,
            regen_combo_after_miss: 5,
            max_regen_combo_after_miss: 5,
            harsh_hot_penalty: true,
            hot_value: 1.0,
            danger_threshold: 0.2,
        }
    }
}

impl LifeConfig {
    fn tap(&self, j: TapJudgment) -> f64 {
        match j {
            TapJudgment::Marvelous => self.marvelous,
            TapJudgment::Perfect => self.perfect,
            TapJudgment::Great => self.great,
            TapJudgment::Good => self.good,
            TapJudgment::Boo => self.boo,
            TapJudgment::Miss => self.miss,
        }
    }
}

/// One player's life bar. Feed it every [`JudgeEvent`].
#[derive(Debug, Clone, PartialEq)]
pub struct LifeMeter {
    config: LifeConfig,
    mode: FailMode,
    life: f64,
    failed: bool,
    combo_to_regain: u32,
}

impl LifeMeter {
    pub fn new(config: LifeConfig, mode: FailMode) -> Self {
        Self {
            life: config.initial.clamp(0.0, 1.0),
            config,
            mode,
            failed: false,
            combo_to_regain: 0,
        }
    }

    /// Applies one event (rows, holds and hit mines change life).
    pub fn apply(&mut self, event: &JudgeEvent) {
        let hot = self.is_hot();
        let delta = match *event {
            JudgeEvent::Row { judgment, .. } => {
                let d = self.config.tap(judgment);
                if self.config.harsh_hot_penalty && hot && d < 0.0 {
                    d.min(-0.10)
                } else {
                    d
                }
            }
            JudgeEvent::Mine { hit: true, .. } => {
                let d = self.config.hit_mine;
                if self.config.harsh_hot_penalty && hot && d < 0.0 {
                    d.min(-0.10)
                } else {
                    d
                }
            }
            JudgeEvent::Hold { result, .. } => match result {
                HoldResult::Held => self.config.held,
                HoldResult::LetGo if self.config.harsh_hot_penalty && hot => -0.10,
                HoldResult::LetGo => self.config.let_go,
                HoldResult::Missed => self.config.missed_hold,
            },
            _ => return,
        };
        self.change(delta);
    }

    /// SM5 `LifeMeterBar::ChangeLife(float)` without merciful/progressive options.
    fn change(&mut self, mut delta: f64) {
        if delta >= 0.0 {
            self.combo_to_regain = self.combo_to_regain.saturating_sub(1);
            if self.combo_to_regain > 0 {
                delta = 0.0;
            }
        } else {
            let raised = (self.combo_to_regain + self.config.regen_combo_after_miss)
                .min(self.config.max_regen_combo_after_miss);
            self.combo_to_regain = self.combo_to_regain.max(raised);
        }
        if self.failed && self.mode == FailMode::On {
            return;
        }
        self.life = (self.life + delta).clamp(0.0, 1.0);
        if self.life <= 0.0 && self.mode != FailMode::Never {
            self.failed = true;
        }
    }

    /// Refills life to `life` after a fail (the "Drop level" fail option):
    /// the fail stays recorded, play goes on.
    pub fn revive(&mut self, life: f64) {
        self.life = life.clamp(0.0, 1.0);
        self.combo_to_regain = 0;
    }

    /// Refills life to `life` and takes the fail back (the "Slow down" fail
    /// option).
    pub fn rescue(&mut self, life: f64) {
        self.revive(life);
        self.failed = false;
    }

    /// Another fail option from here on (picked on the pause card). A player
    /// who has already failed is never stopped by it.
    pub fn set_mode(&mut self, mode: FailMode) {
        if !(self.failed && mode == FailMode::On) {
            self.mode = mode;
        }
    }

    /// Current life, `0.0..=1.0`.
    pub fn life(&self) -> f64 {
        self.life
    }

    /// True once life has reached 0 (sticky, in both fail modes).
    pub fn is_failed(&self) -> bool {
        self.failed
    }

    /// True when gameplay should stop (failed with Fail On).
    pub fn should_stop(&self) -> bool {
        self.failed && self.mode == FailMode::On
    }

    pub fn fail_mode(&self) -> FailMode {
        self.mode
    }

    pub fn is_hot(&self) -> bool {
        self.life >= self.config.hot_value
    }

    pub fn is_danger(&self) -> bool {
        self.life < self.config.danger_threshold
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(j: TapJudgment) -> JudgeEvent {
        JudgeEvent::Row {
            time: 0.0,
            row: 0,
            judgment: j,
            notes: 1,
        }
    }

    #[test]
    fn starts_half_and_moves_by_sm5_amounts() {
        let mut l = LifeMeter::new(LifeConfig::default(), FailMode::On);
        assert_eq!(l.life(), 0.5);
        l.apply(&row(TapJudgment::Marvelous));
        assert!((l.life() - 0.508).abs() < 1e-12);
        l.apply(&row(TapJudgment::Great));
        assert!((l.life() - 0.512).abs() < 1e-12);
        l.apply(&row(TapJudgment::Miss));
        assert!((l.life() - 0.432).abs() < 1e-12);
        l.apply(&JudgeEvent::Mine {
            time: 0.0,
            column: 0,
            row: 0,
            hit: true,
        });
        assert!((l.life() - 0.272).abs() < 1e-12);
        l.apply(&JudgeEvent::Mine {
            time: 0.0,
            column: 0,
            row: 0,
            hit: false,
        });
        assert!((l.life() - 0.272).abs() < 1e-12);
    }

    #[test]
    fn regen_needs_five_gains_after_a_loss() {
        let mut l = LifeMeter::new(LifeConfig::default(), FailMode::On);
        l.apply(&row(TapJudgment::Boo));
        let after_loss = l.life();
        for _ in 0..4 {
            l.apply(&row(TapJudgment::Marvelous));
            assert_eq!(l.life(), after_loss);
        }
        l.apply(&row(TapJudgment::Marvelous));
        assert!((l.life() - (after_loss + 0.008)).abs() < 1e-12);
    }

    #[test]
    fn a_rescue_takes_the_fail_back_a_revive_does_not() {
        let mut l = LifeMeter::new(LifeConfig::default(), FailMode::Off);
        for _ in 0..7 {
            l.apply(&row(TapJudgment::Miss));
        }
        assert!(l.is_failed());
        l.revive(0.5);
        assert!(l.is_failed());
        l.set_mode(FailMode::On);
        assert!(!l.should_stop(), "already failed: play on");
        l.rescue(0.5);
        assert!(!l.is_failed());
        assert_eq!(l.life(), 0.5);
        l.set_mode(FailMode::On);
        for _ in 0..7 {
            l.apply(&row(TapJudgment::Miss));
        }
        assert!(l.should_stop());
    }

    #[test]
    fn harsh_hot_penalty() {
        let mut l = LifeMeter::new(
            LifeConfig {
                initial: 1.0,
                ..Default::default()
            },
            FailMode::On,
        );
        assert!(l.is_hot());
        l.apply(&row(TapJudgment::Boo));
        assert!((l.life() - 0.9).abs() < 1e-12);
    }

    #[test]
    fn fail_on_stops_fail_off_continues() {
        let mut on = LifeMeter::new(LifeConfig::default(), FailMode::On);
        let mut off = LifeMeter::new(LifeConfig::default(), FailMode::Off);
        for _ in 0..7 {
            on.apply(&row(TapJudgment::Miss));
            off.apply(&row(TapJudgment::Miss));
        }
        assert!(on.is_failed() && on.should_stop());
        assert!(off.is_failed() && !off.should_stop());
        assert_eq!(on.life(), 0.0);
        for _ in 0..10 {
            on.apply(&row(TapJudgment::Marvelous));
            off.apply(&row(TapJudgment::Marvelous));
        }
        assert_eq!(on.life(), 0.0);
        assert!(off.life() > 0.0 && off.is_failed());
    }

    #[test]
    fn holds_change_life() {
        let mut l = LifeMeter::new(LifeConfig::default(), FailMode::On);
        let hold = |result| JudgeEvent::Hold {
            time: 0.0,
            column: 0,
            row: 0,
            roll: false,
            result,
        };
        l.apply(&hold(HoldResult::LetGo));
        assert!((l.life() - 0.42).abs() < 1e-12);
        l.apply(&hold(HoldResult::Missed));
        assert!((l.life() - 0.42).abs() < 1e-12);
    }
}
