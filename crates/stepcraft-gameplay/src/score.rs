//! Scoring: SM5 percent score ("dance points"), grades, combo and counts.
//!
//! Defaults are StepMania 5's `_fallback` theme metrics (MIT):
//! `[ScoreKeeperNormal] PercentScoreWeight*`, `GradeWeight*` and
//! `[PlayerStageStats] GradePercentTier*` / `GradeTier02IsAllW2s`.
//!
//! As in SM5 dance mode, taps are scored per row: a jump is one row worth one
//! W1 of possible points, and counts / combo use the row's judgment. Combo
//! grows by the number of notes in a row judged Great or better and breaks on
//! Good, Boo or Miss.

use serde::{Deserialize, Serialize};

use crate::judge::{ChartTotals, HoldResult, JudgeEvent, TapJudgment};

/// Points per judgment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScoreWeights {
    pub marvelous: i32,
    pub perfect: i32,
    pub great: i32,
    pub good: i32,
    pub boo: i32,
    pub miss: i32,
    pub hit_mine: i32,
    pub held: i32,
    pub let_go: i32,
    pub missed_hold: i32,
}

impl ScoreWeights {
    /// SM5 `PercentScoreWeight*` defaults.
    pub fn percent_defaults() -> Self {
        Self {
            marvelous: 3,
            perfect: 2,
            great: 1,
            good: 0,
            boo: 0,
            miss: 0,
            hit_mine: -2,
            held: 3,
            let_go: 0,
            missed_hold: 0,
        }
    }

    /// SM5 `GradeWeight*` defaults.
    pub fn grade_defaults() -> Self {
        Self {
            marvelous: 2,
            perfect: 2,
            great: 1,
            good: 0,
            boo: -4,
            miss: -8,
            hit_mine: -8,
            held: 6,
            let_go: 0,
            missed_hold: 0,
        }
    }

    /// Weight of a tap judgment.
    pub fn tap(&self, j: TapJudgment) -> i32 {
        match j {
            TapJudgment::Marvelous => self.marvelous,
            TapJudgment::Perfect => self.perfect,
            TapJudgment::Great => self.great,
            TapJudgment::Good => self.good,
            TapJudgment::Boo => self.boo,
            TapJudgment::Miss => self.miss,
        }
    }

    /// Weight of a hold result.
    pub fn hold(&self, r: HoldResult) -> i32 {
        match r {
            HoldResult::Held => self.held,
            HoldResult::LetGo => self.let_go,
            HoldResult::Missed => self.missed_hold,
        }
    }

    /// Maximum points for a chart.
    pub fn possible(&self, totals: &ChartTotals) -> i64 {
        i64::from(totals.step_rows) * i64::from(self.marvelous)
            + i64::from(totals.holds + totals.rolls) * i64::from(self.held)
    }
}

impl Default for ScoreWeights {
    fn default() -> Self {
        Self::percent_defaults()
    }
}

/// Letter grades, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Grade {
    /// SM `Tier01` (all Marvelous).
    AAAA,
    /// `Tier02` (all Perfect or better).
    AAA,
    /// `Tier03`.
    AA,
    /// `Tier04`.
    A,
    /// `Tier05`.
    B,
    /// `Tier06`.
    C,
    /// `Tier07`.
    D,
    /// Failed.
    F,
}

impl Grade {
    /// Display label.
    pub fn label(self) -> &'static str {
        match self {
            Grade::AAAA => "AAAA",
            Grade::AAA => "AAA",
            Grade::AA => "AA",
            Grade::A => "A",
            Grade::B => "B",
            Grade::C => "C",
            Grade::D => "D",
            Grade::F => "F",
        }
    }

    const TIERS: [Grade; 7] = [
        Grade::AAAA,
        Grade::AAA,
        Grade::AA,
        Grade::A,
        Grade::B,
        Grade::C,
        Grade::D,
    ];
}

/// How grades are computed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GradeConfig {
    pub weights: ScoreWeights,
    /// Minimum grade-point fraction for AAAA, AAA, AA, A, B, C (D otherwise).
    pub tiers: [f64; 6],
    /// SM `GradeTier02IsAllW2s`: AAAA needs all Marvelous, AAA all Perfect or
    /// better, and anything else is capped at AA.
    pub tier02_is_all_w2s: bool,
}

impl Default for GradeConfig {
    fn default() -> Self {
        Self {
            weights: ScoreWeights::grade_defaults(),
            tiers: [1.0, 1.0, 0.93, 0.80, 0.65, 0.45],
            tier02_is_all_w2s: true,
        }
    }
}

/// Judgment counts (taps counted per row, as in SM5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct JudgmentCounts {
    pub marvelous: u32,
    pub perfect: u32,
    pub great: u32,
    pub good: u32,
    pub boo: u32,
    pub miss: u32,
    pub held: u32,
    pub let_go: u32,
    pub missed_hold: u32,
    pub mines_hit: u32,
    pub mines_avoided: u32,
}

impl JudgmentCounts {
    /// Count for a tap judgment.
    pub fn tap(&self, j: TapJudgment) -> u32 {
        match j {
            TapJudgment::Marvelous => self.marvelous,
            TapJudgment::Perfect => self.perfect,
            TapJudgment::Great => self.great,
            TapJudgment::Good => self.good,
            TapJudgment::Boo => self.boo,
            TapJudgment::Miss => self.miss,
        }
    }

    fn tap_mut(&mut self, j: TapJudgment) -> &mut u32 {
        match j {
            TapJudgment::Marvelous => &mut self.marvelous,
            TapJudgment::Perfect => &mut self.perfect,
            TapJudgment::Great => &mut self.great,
            TapJudgment::Good => &mut self.good,
            TapJudgment::Boo => &mut self.boo,
            TapJudgment::Miss => &mut self.miss,
        }
    }

    /// True if no row is worse than `j` and no hold was dropped.
    pub fn full_combo_of(&self, j: TapJudgment) -> bool {
        TapJudgment::ALL
            .iter()
            .filter(|&&x| x > j)
            .all(|&x| self.tap(x) == 0)
            && self.let_go == 0
            && self.missed_hold == 0
    }

    /// The worst judgment of a full combo (Marvelous, Perfect or Great);
    /// `None` when a step or hold broke it or there were no steps.
    pub fn full_combo(&self) -> Option<TapJudgment> {
        if self.marvelous + self.perfect + self.great == 0 {
            return None;
        }
        [
            TapJudgment::Marvelous,
            TapJudgment::Perfect,
            TapJudgment::Great,
        ]
        .into_iter()
        .find(|&j| self.full_combo_of(j))
    }
}

/// Keeps score for one player. Feed it every [`JudgeEvent`].
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreKeeper {
    weights: ScoreWeights,
    grade: GradeConfig,
    totals: ChartTotals,
    counts: JudgmentCounts,
    dance_points: i64,
    grade_points: i64,
    /// EX points, doubled to stay integral (see [`ScoreKeeper::ex_percent`]).
    ex_points: i64,
    combo: u32,
    max_combo: u32,
}

/// EX weights (ITG-style, doubled): Marvelous 3.5, Perfect 2, Great 1,
/// Good / Boo / Miss 0, held hold or roll 1, hit mine -1.
const EX_MARVELOUS: i64 = 7;
const EX_PERFECT: i64 = 4;
const EX_GREAT: i64 = 2;
const EX_HELD: i64 = 2;
const EX_MINE: i64 = -2;

impl ScoreKeeper {
    pub fn new(totals: ChartTotals, weights: ScoreWeights, grade: GradeConfig) -> Self {
        Self {
            weights,
            grade,
            totals,
            counts: JudgmentCounts::default(),
            dance_points: 0,
            grade_points: 0,
            ex_points: 0,
            combo: 0,
            max_combo: 0,
        }
    }

    /// Applies one event. `Tap` events are ignored (rows carry the score).
    pub fn apply(&mut self, event: &JudgeEvent) {
        match *event {
            JudgeEvent::Row {
                judgment, notes, ..
            } => {
                *self.counts.tap_mut(judgment) += 1;
                self.dance_points += i64::from(self.weights.tap(judgment));
                self.grade_points += i64::from(self.grade.weights.tap(judgment));
                self.ex_points += match judgment {
                    TapJudgment::Marvelous => EX_MARVELOUS,
                    TapJudgment::Perfect => EX_PERFECT,
                    TapJudgment::Great => EX_GREAT,
                    _ => 0,
                };
                if judgment.at_least(TapJudgment::Great) {
                    self.combo += notes;
                    self.max_combo = self.max_combo.max(self.combo);
                } else {
                    self.combo = 0;
                }
            }
            JudgeEvent::Hold { result, .. } => {
                match result {
                    HoldResult::Held => self.counts.held += 1,
                    HoldResult::LetGo => self.counts.let_go += 1,
                    HoldResult::Missed => self.counts.missed_hold += 1,
                }
                self.dance_points += i64::from(self.weights.hold(result));
                self.grade_points += i64::from(self.grade.weights.hold(result));
                if result == HoldResult::Held {
                    self.ex_points += EX_HELD;
                }
            }
            JudgeEvent::Mine { hit, .. } => {
                if hit {
                    self.counts.mines_hit += 1;
                    self.dance_points += i64::from(self.weights.hit_mine);
                    self.grade_points += i64::from(self.grade.weights.hit_mine);
                    self.ex_points += EX_MINE;
                } else {
                    self.counts.mines_avoided += 1;
                }
            }
            JudgeEvent::Tap { .. } => {}
        }
    }

    /// Carries this score on to another chart mid-song: from now on the
    /// whole possible score is what was judged so far plus `remaining` (the
    /// rest of the new chart). Counts, points and combo carry over.
    pub fn continue_with(&mut self, remaining: ChartTotals) {
        let c = &self.counts;
        let rows = c.marvelous + c.perfect + c.great + c.good + c.boo + c.miss;
        let holds = c.held + c.let_go + c.missed_hold;
        self.totals = ChartTotals {
            step_rows: rows + remaining.step_rows,
            steps: rows + remaining.steps,
            holds: holds + remaining.holds,
            rolls: remaining.rolls,
            mines: c.mines_hit + c.mines_avoided + remaining.mines,
        };
    }

    pub fn counts(&self) -> &JudgmentCounts {
        &self.counts
    }

    pub fn combo(&self) -> u32 {
        self.combo
    }

    pub fn max_combo(&self) -> u32 {
        self.max_combo
    }

    /// Points earned so far.
    pub fn dance_points(&self) -> i64 {
        self.dance_points
    }

    /// Points available in the whole chart.
    pub fn possible_dance_points(&self) -> i64 {
        self.weights.possible(&self.totals)
    }

    /// SM5 percent score in `0.0..=1.0` (`0.9512` shows as 95.12%).
    pub fn percent(&self) -> f64 {
        make_percent(self.dance_points, self.possible_dance_points())
    }

    /// Points that were possible on the steps and holds judged so far.
    pub fn possible_so_far(&self) -> i64 {
        let c = &self.counts;
        let rows = c.marvelous + c.perfect + c.great + c.good + c.boo + c.miss;
        let holds = c.held + c.let_go + c.missed_hold;
        i64::from(rows) * i64::from(self.weights.marvelous)
            + i64::from(holds) * i64::from(self.weights.held)
    }

    /// PACE: the percent this run is heading for, i.e. points earned over
    /// points possible so far (`0.0..=1.0`; 1.0 before anything is judged).
    pub fn pace(&self) -> f64 {
        let so_far = self.possible_so_far();
        if so_far <= 0 {
            1.0
        } else {
            (self.dance_points as f64 / so_far as f64).clamp(0.0, 1.0)
        }
    }

    /// EX score (`0.0..=1.0`), ITG-style weights on StepStream's judgments:
    /// Marvelous 3.5, Perfect 2, Great 1, the rest 0, each held hold or roll
    /// 1, each mine hit -1; out of 3.5 per step row plus 1 per hold or roll
    /// in the whole chart (so, like the percent score, it grows over the song).
    pub fn ex_percent(&self) -> f64 {
        let possible = i64::from(self.totals.step_rows) * EX_MARVELOUS
            + i64::from(self.totals.holds + self.totals.rolls) * EX_HELD;
        if possible <= 0 {
            0.0
        } else {
            (self.ex_points as f64 / possible as f64).clamp(0.0, 1.0)
        }
    }

    /// The grade; `failed` forces F.
    pub fn grade(&self, failed: bool) -> Grade {
        if failed {
            return Grade::F;
        }
        let possible = self.grade.weights.possible(&self.totals);
        let percent = if possible == 0 {
            0.0
        } else {
            self.grade_points as f64 / possible as f64
        };
        let mut grade = Grade::TIERS
            .iter()
            .zip(
                self.grade
                    .tiers
                    .iter()
                    .chain(std::iter::once(&f64::NEG_INFINITY)),
            )
            .find(|(_, &min)| percent >= min)
            .map_or(Grade::D, |(g, _)| *g);
        if self.grade.tier02_is_all_w2s {
            if self.counts.full_combo_of(TapJudgment::Marvelous) && self.totals.steps > 0 {
                return Grade::AAAA;
            }
            if self.counts.full_combo_of(TapJudgment::Perfect) && self.totals.steps > 0 {
                return Grade::AAA;
            }
            grade = grade.max(Grade::AA);
        }
        grade
    }
}

/// SM's `MakePercentScore`: exact 1.0 when perfect, never negative.
fn make_percent(actual: i64, possible: i64) -> f64 {
    if possible == 0 {
        return 0.0;
    }
    if actual == possible {
        return 1.0;
    }
    (actual as f64 / possible as f64).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(j: TapJudgment, notes: u32) -> JudgeEvent {
        JudgeEvent::Row {
            time: 0.0,
            row: 0,
            judgment: j,
            notes,
        }
    }

    fn keeper(rows: u32, holds: u32) -> ScoreKeeper {
        let totals = ChartTotals {
            step_rows: rows,
            steps: rows,
            holds,
            rolls: 0,
            mines: 1,
        };
        ScoreKeeper::new(totals, ScoreWeights::default(), GradeConfig::default())
    }

    #[test]
    fn percent_uses_sm5_weights() {
        let mut k = keeper(4, 1);
        assert_eq!(k.possible_dance_points(), 4 * 3 + 3);
        k.apply(&row(TapJudgment::Marvelous, 1));
        k.apply(&row(TapJudgment::Perfect, 1));
        k.apply(&row(TapJudgment::Great, 2));
        k.apply(&row(TapJudgment::Good, 1));
        k.apply(&JudgeEvent::Hold {
            time: 0.0,
            column: 0,
            row: 0,
            roll: false,
            result: HoldResult::Held,
        });
        k.apply(&JudgeEvent::Mine {
            time: 0.0,
            column: 0,
            row: 0,
            hit: true,
        });
        assert_eq!(k.dance_points(), 3 + 2 + 1 + 3 - 2);
        assert!((k.percent() - 7.0 / 15.0).abs() < 1e-12);
        assert_eq!(k.counts().mines_hit, 1);
    }

    #[test]
    fn pace_and_ex() {
        let mut k = keeper(4, 1);
        assert_eq!(k.pace(), 1.0);
        assert_eq!(k.ex_percent(), 0.0);
        k.apply(&row(TapJudgment::Marvelous, 1));
        k.apply(&row(TapJudgment::Great, 1));
        // 3 + 1 of 6 possible so far; the percent counts the whole chart.
        assert_eq!(k.possible_so_far(), 6);
        assert!((k.pace() - 4.0 / 6.0).abs() < 1e-12);
        assert!((k.percent() - 4.0 / 15.0).abs() < 1e-12);
        k.apply(&JudgeEvent::Hold {
            time: 0.0,
            column: 0,
            row: 0,
            roll: false,
            result: HoldResult::Held,
        });
        k.apply(&row(TapJudgment::Perfect, 1));
        // EX: (3.5 + 1 + 1 + 2) of 4 * 3.5 + 1.
        assert!((k.ex_percent() - 7.5 / 15.0).abs() < 1e-12);
        k.apply(&row(TapJudgment::Marvelous, 1));
        assert!((k.ex_percent() - 11.0 / 15.0).abs() < 1e-12);
        assert!(
            (k.pace() - k.percent()).abs() < 1e-12,
            "all judged: pace = final"
        );
    }

    #[test]
    fn percent_never_negative_and_exact_at_max() {
        let mut k = keeper(1, 0);
        k.apply(&JudgeEvent::Mine {
            time: 0.0,
            column: 0,
            row: 0,
            hit: true,
        });
        assert_eq!(k.percent(), 0.0);
        let mut k = keeper(1, 0);
        k.apply(&row(TapJudgment::Marvelous, 1));
        assert_eq!(k.percent(), 1.0);
    }

    #[test]
    fn full_combo_names_the_worst_judgment() {
        let mut c = JudgmentCounts::default();
        assert_eq!(c.full_combo(), None, "no steps");
        c.marvelous = 5;
        assert_eq!(c.full_combo(), Some(TapJudgment::Marvelous));
        c.great = 1;
        assert_eq!(c.full_combo(), Some(TapJudgment::Great));
        c.let_go = 1;
        assert_eq!(c.full_combo(), None, "a dropped hold");
        c.let_go = 0;
        c.good = 1;
        assert_eq!(c.full_combo(), None);
    }

    #[test]
    fn combo_counts_notes_and_breaks_on_good() {
        let mut k = keeper(5, 0);
        k.apply(&row(TapJudgment::Marvelous, 2));
        k.apply(&row(TapJudgment::Great, 1));
        assert_eq!(k.combo(), 3);
        k.apply(&row(TapJudgment::Good, 1));
        assert_eq!(k.combo(), 0);
        k.apply(&row(TapJudgment::Perfect, 1));
        assert_eq!((k.combo(), k.max_combo()), (1, 3));
        assert_eq!(k.counts().marvelous, 1);
    }

    #[test]
    fn grades() {
        let run = |js: &[TapJudgment]| {
            let mut k = keeper(js.len() as u32, 0);
            for &j in js {
                k.apply(&row(j, 1));
            }
            k
        };
        use TapJudgment::*;
        assert_eq!(run(&[Marvelous; 10]).grade(false), Grade::AAAA);
        assert_eq!(run(&[Marvelous, Perfect]).grade(false), Grade::AAA);
        assert_eq!(run(&[Marvelous; 10]).grade(true), Grade::F);
        // 19 Marvelous + 1 Great: grade points 39/40 = 0.975 → AA.
        let mut v = vec![Marvelous; 19];
        v.push(Great);
        assert_eq!(run(&v).grade(false), Grade::AA);
        // 1 Miss in 10: (18 - 8) / 20 = 0.5 → C.
        let mut v = vec![Marvelous; 9];
        v.push(Miss);
        assert_eq!(run(&v).grade(false), Grade::C);
        // Half Good: 10/20 → 0.5 → C; all Good → 0 → D.
        assert_eq!(run(&[Good; 4]).grade(false), Grade::D);
        // 0.85 → A: 17 Marvelous + 3 Good = 34/40.
        let mut v = vec![Marvelous; 17];
        v.extend([Good; 3]);
        assert_eq!(run(&v).grade(false), Grade::A);
    }

    #[test]
    fn let_go_blocks_aaaa() {
        let mut k = keeper(1, 1);
        k.apply(&row(TapJudgment::Marvelous, 1));
        k.apply(&JudgeEvent::Hold {
            time: 0.0,
            column: 0,
            row: 0,
            roll: false,
            result: HoldResult::LetGo,
        });
        // Grade points 2 / 8 → D; and no AAAA despite all-Marvelous taps.
        assert_eq!(k.grade(false), Grade::D);
    }
}
