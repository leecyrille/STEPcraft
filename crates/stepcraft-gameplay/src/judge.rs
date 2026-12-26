//! Note judging: timing windows, taps, holds, rolls, mines and lifts.
//!
//! Behavior follows StepMania 5 (`Player.cpp`, MIT) with its default
//! preferences:
//! - A press judges the closest unjudged note in its column (ties go to the
//!   later note). Taps, hold heads and roll heads are judged on press, lifts on
//!   release.
//! - A note that is still unjudged once it is more than the Boo window late is
//!   a Miss.
//! - Holds: once the head is hit, the hold has 1.0 "life". While the panel is
//!   up, life drains at `1 / hold window` per second; at 0 it is NG (let go).
//!   Reaching the tail with life left is OK (held). A missed head gives a
//!   `Missed` hold result (no OK/NG), as SM5 does for dance.
//! - Rolls drain at `1 / roll window` per second whether held or not; every
//!   press on the column while the roll is active refills life to 1.
//! - Mines explode when the panel is held as the mine crosses the receptor, or
//!   when a press lands within the mine window and the mine is the closest
//!   note. Mines that pass untouched are avoided.
//! - Notes inside warps or fake segments, and `F` fakes, are never judged.
//!
//! Every window is widened by [`TimingWindows::add`] (SM's `TimingWindowAdd`).
//!
//! Input and update times are song-time seconds with the offset applied (the
//! same clock as [`TimingData::time_at_beat`]). Feed them in non-decreasing
//! order; an earlier time is treated as the latest time seen.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use stepcraft_chart::{Note, NoteKind, TimingData};

/// Timing windows in seconds (half-widths: early or late by up to this much).
/// The default is [`ITG`](TimingWindows::ITG).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimingWindows {
    pub marvelous: f64,
    pub perfect: f64,
    pub great: f64,
    pub good: f64,
    pub boo: f64,
    /// How long a hold may be released before it is NG.
    pub hold: f64,
    /// How long a roll may go without a tap before it is NG.
    pub roll: f64,
    pub mine: f64,
    /// Added to every window (SM's `TimingWindowAdd`).
    pub add: f64,
}

impl Default for TimingWindows {
    fn default() -> Self {
        Self::ITG
    }
}

impl TimingWindows {
    /// In The Groove 2's: 23 / 44.5 / 103.5 / 136.5 / 181.5 ms with `add`.
    pub const ITG: TimingWindows = TimingWindows {
        marvelous: 0.0215,
        perfect: 0.043,
        great: 0.102,
        good: 0.135,
        boo: 0.180,
        hold: 0.320,
        roll: 0.350,
        mine: 0.070,
        add: 0.0015,
    };

    /// Dance Dance Revolution's, approximately: 1, 2, 5.5, 8.5 and 13.5
    /// frames at 60 fps. Konami publishes none; these are players' figures
    /// (zenius-i-vanisher.com thread 9728). Nothing was found for holds and
    /// mines (shock arrows), which are StepMania's.
    pub const DDR: TimingWindows = TimingWindows {
        marvelous: 1.0 / 60.0,
        perfect: 2.0 / 60.0,
        great: 5.5 / 60.0,
        good: 8.5 / 60.0,
        boo: 13.5 / 60.0,
        hold: 0.2515,
        roll: 0.5015,
        mine: 0.0915,
        add: 0.0,
    };

    /// StepMania 5's defaults: 24 / 46.5 / 91.5 / 136.5 / 181.5 ms with
    /// `add`. The skill rating measures every play by these, whatever it was
    /// played with, so they must stay as they are.
    pub const STEPMANIA: TimingWindows = TimingWindows {
        marvelous: 0.0225,
        perfect: 0.045,
        great: 0.090,
        good: 0.135,
        boo: 0.180,
        hold: 0.250,
        roll: 0.500,
        mine: 0.090,
        add: 0.0015,
    };

    /// The windows in song seconds at a music rate: at 1.5x a song second
    /// passes in 2/3 of a real one, so every window is 1.5x as many song
    /// seconds and stays the same width in real time (as in StepMania).
    pub fn scaled(&self, music_rate: f64) -> TimingWindows {
        let r = if music_rate.is_finite() && music_rate > 0.0 {
            music_rate
        } else {
            1.0
        };
        TimingWindows {
            marvelous: self.marvelous * r,
            perfect: self.perfect * r,
            great: self.great * r,
            good: self.good * r,
            boo: self.boo * r,
            hold: self.hold * r,
            roll: self.roll * r,
            mine: self.mine * r,
            add: self.add * r,
        }
    }

    /// The judgment for a step `|error|` seconds off, or `None` outside Boo.
    pub fn judge(&self, error: f64) -> Option<TapJudgment> {
        let e = error.abs();
        let a = self.add;
        Some(if e <= self.marvelous + a {
            TapJudgment::Marvelous
        } else if e <= self.perfect + a {
            TapJudgment::Perfect
        } else if e <= self.great + a {
            TapJudgment::Great
        } else if e <= self.good + a {
            TapJudgment::Good
        } else if e <= self.boo + a {
            TapJudgment::Boo
        } else {
            return None;
        })
    }

    /// Effective Boo window (the widest tap window).
    pub fn boo_window(&self) -> f64 {
        self.boo + self.add
    }

    /// Effective mine window.
    pub fn mine_window(&self) -> f64 {
        self.mine + self.add
    }

    /// Effective hold window.
    pub fn hold_window(&self) -> f64 {
        self.hold + self.add
    }

    /// Effective roll window.
    pub fn roll_window(&self) -> f64 {
        self.roll + self.add
    }
}

/// Tap judgment, best first (`Marvelous < Miss` in `Ord`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TapJudgment {
    /// SM `W1`.
    Marvelous,
    /// SM `W2`.
    Perfect,
    /// SM `W3`.
    Great,
    /// SM `W4`.
    Good,
    /// SM `W5`.
    Boo,
    Miss,
}

impl TapJudgment {
    pub const ALL: [TapJudgment; 6] = [
        TapJudgment::Marvelous,
        TapJudgment::Perfect,
        TapJudgment::Great,
        TapJudgment::Good,
        TapJudgment::Boo,
        TapJudgment::Miss,
    ];

    /// True when at least `other` (e.g. `j.at_least(Great)`).
    pub fn at_least(self, other: TapJudgment) -> bool {
        self <= other
    }

    /// Display label.
    pub fn label(self) -> &'static str {
        match self {
            TapJudgment::Marvelous => "Marvelous",
            TapJudgment::Perfect => "Perfect",
            TapJudgment::Great => "Great",
            TapJudgment::Good => "Good",
            TapJudgment::Boo => "Boo",
            TapJudgment::Miss => "Miss",
        }
    }
}

/// Result of a hold or roll body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldResult {
    /// OK.
    Held,
    /// NG.
    LetGo,
    /// The head was missed, so the body was never started.
    Missed,
}

/// Something the judge decided. Every event carries the song time it
/// happened at; a batch is always in time order.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JudgeEvent {
    /// One step note judged (for per-column judgment flashes).
    Tap {
        time: f64,
        column: u8,
        row: i32,
        judgment: TapJudgment,
        /// Step time minus note time in seconds (negative = early). 0 for misses.
        offset: f64,
    },
    /// Every step note on a row has been judged. Scoring, combo and life are
    /// per row (jumps count once), as in SM5. `judgment` is Miss if any note
    /// was missed, else the judgment of the latest step on the row.
    Row {
        time: f64,
        row: i32,
        judgment: TapJudgment,
        /// Number of step notes on the row.
        notes: u32,
    },
    Mine {
        time: f64,
        column: u8,
        row: i32,
        hit: bool,
    },
    Hold {
        time: f64,
        column: u8,
        row: i32,
        roll: bool,
        result: HoldResult,
    },
}

impl JudgeEvent {
    /// When it happened (song seconds).
    pub fn time(&self) -> f64 {
        match *self {
            JudgeEvent::Tap { time, .. }
            | JudgeEvent::Row { time, .. }
            | JudgeEvent::Mine { time, .. }
            | JudgeEvent::Hold { time, .. } => time,
        }
    }
}

/// Totals a chart can score, counted the SM5 radar way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChartTotals {
    /// Rows with at least one judgable step (SM "TapsAndHolds").
    pub step_rows: u32,
    /// Judgable step notes.
    pub steps: u32,
    pub holds: u32,
    pub rolls: u32,
    pub mines: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BodyState {
    /// Head not judged yet (or not a hold/roll).
    Idle,
    /// Head hit; draining from `since`.
    Active {
        life: f64,
        since: f64,
    },
    /// Head missed at `at`; report `Missed` at the tail.
    HeadMissed {
        at: f64,
    },
    Done(HoldResult),
}

#[derive(Debug, Clone)]
struct NoteState {
    note: Note,
    time: f64,
    end_time: f64,
    /// Tap judgment or mine outcome recorded.
    resolved: bool,
    judgment: Option<TapJudgment>,
    body: BodyState,
}

#[derive(Debug, Clone, Default)]
struct RowAcc {
    remaining: u32,
    total: u32,
    missed: bool,
    /// (offset, judgment) of the latest step so far.
    latest: Option<(f64, TapJudgment)>,
}

/// Judges one player's chart. Pure logic: feed it presses, releases and
/// clock updates; it returns [`JudgeEvent`]s.
#[derive(Debug, Clone)]
pub struct Judge {
    windows: TimingWindows,
    columns: u8,
    notes: Vec<NoteState>,
    /// Per column: indices of judgable notes (steps, mines, lifts) by time.
    by_column: Vec<Vec<usize>>,
    rows: BTreeMap<i32, RowAcc>,
    /// Indices of holds/rolls whose body is unresolved and head judged.
    bodies: Vec<usize>,
    /// First note index that may still be unresolved.
    cursor: usize,
    held: Vec<bool>,
    now: f64,
    totals: ChartTotals,
}

impl Judge {
    /// Builds a judge for `notes` (as parsed by `stepcraft-chart`) with
    /// `columns` panels (4 or 8). Notes outside the column range are ignored.
    pub fn new(notes: &[Note], timing: &TimingData, columns: u8, windows: TimingWindows) -> Self {
        Self::new_from(notes, timing, columns, windows, f64::NEG_INFINITY)
    }

    /// Like [`Judge::new`], for only the notes at or after song time
    /// `start` (a mid-song switch to another chart).
    pub fn new_from(
        notes: &[Note],
        timing: &TimingData,
        columns: u8,
        windows: TimingWindows,
        start: f64,
    ) -> Self {
        let mut states: Vec<NoteState> = notes
            .iter()
            .filter(|n| n.column < columns && n.kind != NoteKind::Fake)
            .filter(|n| timing.is_judgable_row(n.row))
            .filter(|n| timing.time_at_row(n.row) >= start)
            .map(|n| {
                let time = timing.time_at_row(n.row);
                NoteState {
                    note: *n,
                    time,
                    end_time: n.end_row.map_or(time, |r| timing.time_at_row(r)),
                    resolved: false,
                    judgment: None,
                    body: BodyState::Idle,
                }
            })
            .collect();
        states.sort_by(|a, b| {
            a.time
                .total_cmp(&b.time)
                .then(a.note.column.cmp(&b.note.column))
        });

        let mut by_column = vec![Vec::new(); usize::from(columns)];
        let mut rows: BTreeMap<i32, RowAcc> = BTreeMap::new();
        let mut totals = ChartTotals::default();
        for (i, s) in states.iter().enumerate() {
            by_column[usize::from(s.note.column)].push(i);
            match s.note.kind {
                NoteKind::Mine => totals.mines += 1,
                k if k.is_scored_step() => {
                    totals.steps += 1;
                    let acc = rows.entry(s.note.row).or_default();
                    acc.remaining += 1;
                    acc.total += 1;
                    match k {
                        NoteKind::Hold => totals.holds += 1,
                        NoteKind::Roll => totals.rolls += 1,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        totals.step_rows = rows.len() as u32;

        Self {
            windows,
            columns,
            notes: states,
            by_column,
            rows,
            bodies: Vec::new(),
            cursor: 0,
            held: vec![false; usize::from(columns)],
            now: f64::NEG_INFINITY,
            totals,
        }
    }

    /// A judge with nothing to judge yet; notes come with
    /// [`append`](Self::append) while it runs (training makes its steps up
    /// as it goes).
    pub fn empty(columns: u8, windows: TimingWindows) -> Self {
        let timing = TimingData::constant(60.0, 0.0);
        Self::new(&[], &timing, columns, windows)
    }

    /// Adds a note at song time `time` (its tail at `end_time`). Notes come
    /// in time order, after the ones there; every row number is used for one
    /// moment only and they go up. The song's timing isn't used.
    pub fn append(&mut self, note: Note, time: f64, end_time: f64) {
        if note.column >= self.columns || note.kind == NoteKind::Fake {
            return;
        }
        debug_assert!(self.notes.last().is_none_or(|n| n.time <= time));
        self.by_column[usize::from(note.column)].push(self.notes.len());
        if note.kind.is_scored_step() {
            self.totals.steps += 1;
            let acc = self.rows.entry(note.row).or_default();
            if acc.total == 0 {
                self.totals.step_rows += 1;
            }
            acc.remaining += 1;
            acc.total += 1;
        }
        match note.kind {
            NoteKind::Mine => self.totals.mines += 1,
            NoteKind::Hold => self.totals.holds += 1,
            NoteKind::Roll => self.totals.rolls += 1,
            _ => {}
        }
        self.notes.push(NoteState {
            note,
            time,
            end_time,
            resolved: false,
            judgment: None,
            body: BodyState::Idle,
        });
    }

    /// Takes away every note from song time `from` on, judged or not, as if
    /// they had never been there.
    pub fn cut(&mut self, from: f64) {
        let keep = self.notes.partition_point(|n| n.time < from);
        if let Some(row) = self.notes[keep..].iter().map(|n| n.note.row).min() {
            self.rows.split_off(&row);
        }
        self.notes.truncate(keep);
        for col in &mut self.by_column {
            col.retain(|&i| i < keep);
        }
        self.bodies.retain(|&i| i < keep);
        self.cursor = self.cursor.min(keep);
    }

    /// Judge with other windows from here on (the song's speed changed).
    pub fn set_windows(&mut self, windows: TimingWindows) {
        self.windows = windows;
    }

    /// The windows in use.
    pub fn windows(&self) -> &TimingWindows {
        &self.windows
    }

    /// Panel count.
    pub fn columns(&self) -> u8 {
        self.columns
    }

    /// What the chart can score.
    pub fn totals(&self) -> ChartTotals {
        self.totals
    }

    /// True while the panel is down.
    pub fn is_held(&self, column: u8) -> bool {
        self.held.get(usize::from(column)).copied().unwrap_or(false)
    }

    /// The panel is down or up, without that being a step: the player moved
    /// while the song was paused.
    pub fn set_held(&mut self, column: u8, held: bool) {
        if let Some(h) = self.held.get_mut(usize::from(column)) {
            *h = held;
        }
    }

    /// The song goes back to `time` and plays up to here again (the rewind
    /// after a pause). What has been judged stays judged, notes still open
    /// can be stepped on as before, and a hold under way neither drains nor
    /// ends until the song is back at this point. Returns the mines that
    /// went by untouched a moment ago: they can't be hit any more.
    pub fn rewind(&mut self, time: f64) -> Vec<JudgeEvent> {
        let mut events = Vec::new();
        let now = self.now;
        if time >= now {
            return events;
        }
        for i in self.cursor..self.notes.len() {
            let n = &self.notes[i];
            if n.time > now {
                break;
            }
            if !n.resolved && n.note.kind == NoteKind::Mine {
                self.resolve_mine(i, now, false, &mut events);
            }
        }
        for &i in &self.bodies {
            if let BodyState::Active { since, .. } = &mut self.notes[i].body {
                *since = since.max(now);
            }
        }
        self.now = time;
        events
    }

    /// Whether the note at `row`/`column` still has something to judge: the
    /// step itself, or a hold being held. `None` when it isn't judged at all
    /// (or was skipped by a change of chart).
    pub fn is_open(&self, row: i32, column: u8) -> Option<bool> {
        let n = &self.notes[self.find(row, column)?];
        Some(!n.resolved || matches!(n.body, BodyState::Active { .. }))
    }

    /// Latest time seen.
    pub fn now(&self) -> f64 {
        self.now
    }

    /// True when every note and hold body has a result.
    pub fn is_finished(&self) -> bool {
        self.bodies.is_empty() && self.notes[self.cursor..].iter().all(|n| n.resolved)
    }

    /// Judgment of the note at `row`/`column`, if judged (for rendering:
    /// judged steps disappear).
    pub fn judgment_at(&self, row: i32, column: u8) -> Option<TapJudgment> {
        self.find(row, column).and_then(|i| self.notes[i].judgment)
    }

    /// True if the note at `row`/`column` is resolved (judged, hit or passed).
    pub fn is_resolved(&self, row: i32, column: u8) -> bool {
        self.find(row, column)
            .is_some_and(|i| self.notes[i].resolved)
    }

    /// Remaining life (0..=1) of an active hold/roll body at `row`/`column`.
    pub fn hold_life(&self, row: i32, column: u8) -> Option<f64> {
        let i = self.find(row, column)?;
        match self.notes[i].body {
            BodyState::Active { life, .. } => Some(life),
            BodyState::Done(HoldResult::Held) => Some(1.0),
            _ => None,
        }
    }

    fn find(&self, row: i32, column: u8) -> Option<usize> {
        let col = self.by_column.get(usize::from(column))?;
        col.iter().copied().find(|&i| self.notes[i].note.row == row)
    }

    /// A panel went down at song time `time`.
    pub fn press(&mut self, column: u8, time: f64) -> Vec<JudgeEvent> {
        let mut events = self.advance(time);
        let t = self.now;
        let col = usize::from(column);
        if col >= self.held.len() {
            return events;
        }
        self.held[col] = true;

        // Taps on active rolls refill them.
        for &i in &self.bodies {
            let n = &mut self.notes[i];
            if n.note.column == column
                && n.note.kind == NoteKind::Roll
                && t >= n.time
                && t <= n.end_time
            {
                if let BodyState::Active { life, .. } = &mut n.body {
                    *life = 1.0;
                }
            }
        }

        let window = self.windows.boo_window().max(self.windows.mine_window());
        if let Some(i) = self.closest(col, t, window, |k| k != NoteKind::Lift) {
            let error = t - self.notes[i].time;
            if self.notes[i].note.kind == NoteKind::Mine {
                if error.abs() <= self.windows.mine_window() {
                    self.resolve_mine(i, t, true, &mut events);
                }
            } else if let Some(j) = self.windows.judge(error) {
                self.judge_step(i, t, j, error, &mut events);
            }
        }
        sort(&mut events);
        events
    }

    /// A panel went up at song time `time`.
    pub fn release(&mut self, column: u8, time: f64) -> Vec<JudgeEvent> {
        let mut events = self.advance(time);
        let t = self.now;
        let col = usize::from(column);
        if col >= self.held.len() {
            return events;
        }
        self.held[col] = false;
        if let Some(i) = self.closest(col, t, self.windows.boo_window(), |k| k == NoteKind::Lift) {
            let error = t - self.notes[i].time;
            if let Some(j) = self.windows.judge(error) {
                self.judge_step(i, t, j, error, &mut events);
            }
        }
        sort(&mut events);
        events
    }

    /// Advances the clock: misses, hold/roll drain and held-mine hits.
    pub fn update(&mut self, time: f64) -> Vec<JudgeEvent> {
        let mut events = self.advance(time);
        sort(&mut events);
        events
    }

    /// Closest unresolved note in `col` within `window` whose kind passes `f`.
    fn closest(
        &self,
        col: usize,
        t: f64,
        window: f64,
        f: impl Fn(NoteKind) -> bool,
    ) -> Option<usize> {
        let list = &self.by_column[col];
        let split = list.partition_point(|&i| self.notes[i].time < t);
        let usable = |i: usize| !self.notes[i].resolved && f(self.notes[i].note.kind);
        let next = list[split..]
            .iter()
            .copied()
            .take_while(|&i| self.notes[i].time - t <= window)
            .find(|&i| usable(i));
        let prev = list[..split]
            .iter()
            .rev()
            .copied()
            .take_while(|&i| t - self.notes[i].time <= window)
            .find(|&i| usable(i));
        match (prev, next) {
            (Some(p), Some(n)) => {
                if t - self.notes[p].time < self.notes[n].time - t {
                    Some(p)
                } else {
                    Some(n)
                }
            }
            (p, n) => p.or(n),
        }
    }

    fn judge_step(
        &mut self,
        i: usize,
        t: f64,
        j: TapJudgment,
        offset: f64,
        events: &mut Vec<JudgeEvent>,
    ) {
        let n = &mut self.notes[i];
        n.resolved = true;
        n.judgment = Some(j);
        let (column, row, kind) = (n.note.column, n.note.row, n.note.kind);
        events.push(JudgeEvent::Tap {
            time: t,
            column,
            row,
            judgment: j,
            offset,
        });
        if kind.has_tail() {
            n.body = if j == TapJudgment::Miss {
                BodyState::HeadMissed { at: t }
            } else {
                BodyState::Active {
                    life: 1.0,
                    since: t,
                }
            };
            self.bodies.push(i);
        }
        if let Some(acc) = self.rows.get_mut(&row) {
            acc.remaining = acc.remaining.saturating_sub(1);
            if j == TapJudgment::Miss {
                acc.missed = true;
            } else {
                let later = match acc.latest {
                    Some((o, _)) => offset >= o,
                    None => true,
                };
                if later {
                    acc.latest = Some((offset, j));
                }
            }
            if acc.remaining == 0 {
                let judgment = if acc.missed {
                    TapJudgment::Miss
                } else {
                    acc.latest.map_or(TapJudgment::Miss, |(_, j)| j)
                };
                events.push(JudgeEvent::Row {
                    time: t,
                    row,
                    judgment,
                    notes: acc.total,
                });
            }
        }
    }

    fn resolve_mine(&mut self, i: usize, t: f64, hit: bool, events: &mut Vec<JudgeEvent>) {
        let n = &mut self.notes[i];
        n.resolved = true;
        events.push(JudgeEvent::Mine {
            time: t,
            column: n.note.column,
            row: n.note.row,
            hit,
        });
    }

    fn advance(&mut self, time: f64) -> Vec<JudgeEvent> {
        let mut events = Vec::new();
        let from = self.now;
        let t = time.max(from);
        self.now = t;

        // Misses, avoided mines and mines crossed while held.
        let boo = self.windows.boo_window();
        let mine_w = self.windows.mine_window();
        let mut k = self.cursor;
        while k < self.notes.len() && self.notes[k].time <= t {
            if !self.notes[k].resolved {
                let n = &self.notes[k];
                let col = usize::from(n.note.column);
                if n.note.kind == NoteKind::Mine {
                    if self.held[col] && n.time > from {
                        let when = n.time;
                        self.resolve_mine(k, when, true, &mut events);
                    } else if n.time + mine_w < t {
                        let when = n.time + mine_w;
                        self.resolve_mine(k, when, false, &mut events);
                    }
                } else if n.time + boo < t {
                    let when = n.time + boo;
                    self.judge_step(k, when, TapJudgment::Miss, 0.0, &mut events);
                }
            }
            k += 1;
        }
        while self.cursor < self.notes.len() && self.notes[self.cursor].resolved {
            self.cursor += 1;
        }
        // Hold and roll bodies. Held state is constant over (from, t].
        let hold_w = self.windows.hold_window();
        let roll_w = self.windows.roll_window();
        let mut i = 0;
        while i < self.bodies.len() {
            let idx = self.bodies[i];
            let held = self.held[usize::from(self.notes[idx].note.column)];
            let n = &mut self.notes[idx];
            let roll = n.note.kind == NoteKind::Roll;
            let (column, row) = (n.note.column, n.note.row);
            let mut result = None;
            match n.body {
                BodyState::Active { life, since } => {
                    let start = from.max(since).max(n.time);
                    let end = t.min(n.end_time);
                    let draining = roll || !held;
                    let window = if roll { roll_w } else { hold_w };
                    let mut life = life;
                    if !draining && end > start {
                        // Holding refills a hold body (SM: MaxHoldLife).
                        life = 1.0;
                    }
                    if draining && end > start {
                        let left = life * window;
                        if end - start >= left {
                            result = Some((start + left, HoldResult::LetGo));
                            life = 0.0;
                        } else {
                            life -= (end - start) / window;
                        }
                    }
                    if result.is_none() && t >= n.end_time {
                        result = Some((n.end_time.max(since), HoldResult::Held));
                    }
                    n.body = BodyState::Active { life, since };
                }
                BodyState::HeadMissed { at } if t >= n.end_time => {
                    result = Some((n.end_time.max(at), HoldResult::Missed));
                }
                _ => {}
            }
            if let Some((when, res)) = result {
                n.body = BodyState::Done(res);
                events.push(JudgeEvent::Hold {
                    time: when,
                    column,
                    row,
                    roll,
                    result: res,
                });
                self.bodies.swap_remove(i);
            } else {
                i += 1;
            }
        }

        events
    }
}

fn sort(events: &mut [JudgeEvent]) {
    events.sort_by(|a, b| a.time().total_cmp(&b.time()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_chart::parse_note_data;

    /// 60 BPM, offset 0: beat n is at n seconds; a measure line of 4 = 1 beat.
    fn setup(data: &str) -> Judge {
        let timing = TimingData::constant(60.0, 0.0);
        Judge::new(
            &parse_note_data(data, 4),
            &timing,
            4,
            TimingWindows::STEPMANIA,
        )
    }

    fn taps(events: &[JudgeEvent]) -> Vec<TapJudgment> {
        events
            .iter()
            .filter_map(|e| match e {
                JudgeEvent::Tap { judgment, .. } => Some(*judgment),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn window_edges_include_window_add() {
        let w = TimingWindows::STEPMANIA;
        assert_eq!(w.judge(0.0), Some(TapJudgment::Marvelous));
        assert_eq!(w.judge(-0.0239), Some(TapJudgment::Marvelous));
        assert_eq!(w.judge(0.0241), Some(TapJudgment::Perfect));
        assert_eq!(w.judge(0.0465), Some(TapJudgment::Perfect));
        assert_eq!(w.judge(0.091), Some(TapJudgment::Great));
        assert_eq!(w.judge(0.136), Some(TapJudgment::Good));
        assert_eq!(w.judge(0.181), Some(TapJudgment::Boo));
        assert_eq!(w.judge(0.182), None);
    }

    #[test]
    fn itg_and_ddr_windows() {
        let ends = |w: &TimingWindows| {
            [w.marvelous, w.perfect, w.great, w.good, w.boo]
                .map(|s| ((s + w.add) * 10_000.0).round() / 10.0)
        };
        let itg = TimingWindows::default();
        assert_eq!(ends(&itg), [23.0, 44.5, 103.5, 136.5, 181.5]);
        assert_eq!(ends(&TimingWindows::DDR), [16.7, 33.3, 91.7, 141.7, 225.0]);
        assert_eq!(itg.judge(0.1), Some(TapJudgment::Great));
        assert_eq!(TimingWindows::DDR.judge(0.2), Some(TapJudgment::Boo));
    }

    #[test]
    fn taps_are_judged_by_offset() {
        let mut j = setup("1000\n0100\n0010\n0001");
        assert_eq!(taps(&j.press(0, 0.01)), vec![TapJudgment::Marvelous]);
        assert_eq!(taps(&j.press(1, 1.03)), vec![TapJudgment::Perfect]);
        assert_eq!(taps(&j.press(2, 1.93)), vec![TapJudgment::Great]);
        // Too early: nothing.
        assert!(j.press(3, 2.5).is_empty());
        assert_eq!(taps(&j.press(3, 3.17)), vec![TapJudgment::Boo]);
        assert!(j.is_finished());
    }

    #[test]
    fn notes_can_come_while_it_runs() {
        let mut j = Judge::empty(4, TimingWindows::STEPMANIA);
        let note = |row, column, kind| Note {
            row,
            column,
            kind,
            end_row: None,
        };
        assert!(j.press(0, 0.5).is_empty());
        j.release(0, 0.6);
        j.append(note(48, 0, NoteKind::Tap), 1.0, 1.0);
        j.append(note(48, 3, NoteKind::Tap), 1.0, 1.0);
        j.append(note(96, 1, NoteKind::Hold), 2.0, 3.0);
        assert_eq!(taps(&j.press(0, 1.0)), vec![TapJudgment::Marvelous]);
        let ev = j.press(3, 1.03);
        assert!(ev.iter().any(|e| matches!(
            e,
            JudgeEvent::Row {
                row: 48,
                judgment: TapJudgment::Perfect,
                notes: 2,
                ..
            }
        )));
        // The rest is called off: nothing is missed.
        j.append(note(144, 2, NoteKind::Tap), 4.0, 4.0);
        j.cut(1.5);
        assert!(j.update(10.0).is_empty());
        assert!(j.is_finished());
        j.append(note(500, 2, NoteKind::Tap), 11.0, 11.0);
        assert_eq!(taps(&j.press(2, 11.0)), vec![TapJudgment::Marvelous]);
    }

    #[test]
    fn a_rewind_judges_nothing_twice() {
        let mut j = setup("1000\n0100\n0010\n0001");
        j.press(0, 0.0);
        j.release(0, 0.1);
        // The step at 1 s is missed; the one at 2 s is still open at 2.1 s.
        assert_eq!(taps(&j.update(2.1)), vec![TapJudgment::Miss]);
        assert!(j.rewind(-0.9).is_empty());
        assert_eq!(j.is_open(0, 0), Some(false));
        assert!(taps(&j.press(0, 0.0)).is_empty());
        assert!(taps(&j.press(1, 1.0)).is_empty());
        assert_eq!(taps(&j.press(2, 2.0)), vec![TapJudgment::Marvelous]);
        assert_eq!(taps(&j.press(3, 3.0)), vec![TapJudgment::Marvelous]);
        assert!(j.is_finished());
    }

    #[test]
    fn a_hold_waits_out_a_rewind() {
        // A hold from 0 s to 3 s, let go while the song is paused at 1 s.
        let hold = |back_at: Option<f64>| {
            let mut j = setup("2000\n0000\n0000\n3000");
            j.press(0, 0.0);
            j.update(1.0);
            j.set_held(0, false);
            j.rewind(-2.0);
            // Off the panel for the whole rewind: nothing drains.
            assert!(j.update(0.99).is_empty());
            assert_eq!(j.hold_life(0, 0), Some(1.0));
            assert_eq!(j.is_open(0, 0), Some(true));
            if let Some(t) = back_at {
                assert!(taps(&j.press(0, t)).is_empty());
            }
            let e = j.update(3.5);
            assert_eq!(e.len(), 1);
            match e[0] {
                JudgeEvent::Hold { result, .. } => result,
                _ => panic!("{e:?}"),
            }
        };
        assert_eq!(hold(Some(-0.5)), HoldResult::Held);
        assert_eq!(hold(Some(1.1)), HoldResult::Held);
        assert_eq!(hold(None), HoldResult::LetGo);
    }

    #[test]
    fn a_mine_passed_before_a_rewind_cannot_go_off() {
        let mut j = setup("M000\n0000\nM000\n0000");
        j.update(0.05);
        let e = j.rewind(-2.95);
        assert!(matches!(e[..], [JudgeEvent::Mine { hit: false, .. }]));
        j.press(0, -1.0);
        assert!(j.update(1.0).is_empty());
        // The next one still does.
        let e = j.update(2.0);
        assert!(matches!(e[..], [JudgeEvent::Mine { hit: true, .. }]));
    }

    #[test]
    fn misses_when_passing_the_window() {
        let mut j = setup("1000\n0000\n0000\n0000\n,\n1000");
        assert!(j.update(0.18).is_empty());
        let ev = j.update(0.2);
        assert_eq!(taps(&ev), vec![TapJudgment::Miss]);
        assert!(matches!(
            ev[1],
            JudgeEvent::Row {
                judgment: TapJudgment::Miss,
                notes: 1,
                ..
            }
        ));
        assert!((ev[0].time() - 0.1815).abs() < 1e-9);
        // A press now goes to the next note (beat 4).
        assert_eq!(taps(&j.press(0, 3.9)), vec![TapJudgment::Good]);
    }

    #[test]
    fn closest_note_wins() {
        // Notes at 0 and 0.25 s (16ths at 60 BPM).
        let mut j = setup("1000\n1000\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0000");
        let ev = j.press(0, 0.15);
        assert!(matches!(ev[0], JudgeEvent::Tap { row: 12, .. }));
        let ev = j.press(0, 0.16);
        assert!(matches!(
            ev[0],
            JudgeEvent::Tap {
                row: 0,
                judgment: TapJudgment::Boo,
                ..
            }
        ));
    }

    #[test]
    fn jumps_score_as_one_row_with_latest_step() {
        let mut j = setup("1100");
        let ev = j.press(0, -0.01);
        assert_eq!(ev.len(), 1);
        let ev = j.press(1, 0.05);
        assert_eq!(ev.len(), 2);
        assert!(matches!(
            ev[1],
            JudgeEvent::Row {
                judgment: TapJudgment::Great,
                notes: 2,
                ..
            }
        ));
        assert_eq!(j.totals().step_rows, 1);
        assert_eq!(j.totals().steps, 2);
    }

    #[test]
    fn jump_with_a_miss_is_a_miss_row() {
        let mut j = setup("1100");
        j.press(0, 0.0);
        let ev = j.update(1.0);
        assert!(matches!(
            ev.last(),
            Some(JudgeEvent::Row {
                judgment: TapJudgment::Miss,
                ..
            })
        ));
    }

    #[test]
    fn hold_held_to_the_end_is_ok() {
        // Hold from beat 0 to beat 2.
        let mut j = setup("2000\n0000\n3000\n0000");
        j.press(0, 0.0);
        assert!(j.update(1.9).is_empty());
        let ev = j.update(2.01);
        assert_eq!(
            ev,
            vec![JudgeEvent::Hold {
                time: 2.0,
                column: 0,
                row: 0,
                roll: false,
                result: HoldResult::Held
            }]
        );
        assert!(j.is_finished());
    }

    #[test]
    fn short_release_survives_long_release_is_ng() {
        let mut j = setup("2000\n0000\n3000\n0000");
        j.press(0, 0.0);
        j.release(0, 0.5);
        j.press(0, 0.7); // 0.2 s up: life left
        assert!(j.hold_life(0, 0).unwrap() > 0.0);
        let ev = j.release(0, 1.0);
        assert!(ev.is_empty());
        let ev = j.update(1.4);
        assert_eq!(ev.len(), 1);
        match ev[0] {
            JudgeEvent::Hold { result, time, .. } => {
                assert_eq!(result, HoldResult::LetGo);
                // Life was 1 - 0.2/0.2515 when re-pressed and refilled to 1 at 0.7;
                // released at 1.0 → NG at 1.0 + 0.2515.
                assert!((time - 1.2515).abs() < 1e-9);
            }
            _ => panic!(),
        }
    }

    #[test]
    fn missed_hold_head_gives_missed_body() {
        let mut j = setup("2000\n3000\n0000\n0000");
        let ev = j.update(1.5);
        assert!(ev.iter().any(|e| matches!(
            e,
            JudgeEvent::Hold {
                result: HoldResult::Missed,
                ..
            }
        )));
        assert!(j.is_finished());
    }

    #[test]
    fn rolls_need_repeated_taps() {
        // Roll from 0 to 2 s.
        let mut j = setup("4000\n0000\n3000\n0000");
        j.press(0, 0.0);
        // Holding is not enough: drains in 0.5015 s.
        let ev = j.update(0.6);
        assert!(matches!(
            ev[0],
            JudgeEvent::Hold {
                roll: true,
                result: HoldResult::LetGo,
                ..
            }
        ));

        let mut j = setup("4000\n0000\n3000\n0000");
        j.press(0, 0.0);
        let mut ev = Vec::new();
        let mut t = 0.0;
        while t < 2.0 {
            t += 0.3;
            ev.extend(j.release(0, t - 0.1));
            ev.extend(j.press(0, t));
        }
        ev.extend(j.update(2.5));
        assert!(ev.iter().any(|e| matches!(
            e,
            JudgeEvent::Hold {
                roll: true,
                result: HoldResult::Held,
                ..
            }
        )));
    }

    #[test]
    fn mines_hit_when_held_or_stepped_on() {
        let mut j = setup("M000\nM000\nM000\n1000");
        // Held through the first mine.
        j.press(0, -0.5);
        let ev = j.update(0.01);
        assert!(matches!(
            ev[0],
            JudgeEvent::Mine {
                hit: true,
                row: 0,
                ..
            }
        ));
        j.release(0, 0.5);
        // Stepped on the second mine (closest note) within the mine window.
        let ev = j.press(0, 1.05);
        assert!(matches!(
            ev[0],
            JudgeEvent::Mine {
                hit: true,
                row: 48,
                ..
            }
        ));
        j.release(0, 1.1);
        // Third mine passes untouched.
        let ev = j.update(2.2);
        assert!(matches!(
            ev[0],
            JudgeEvent::Mine {
                hit: false,
                row: 96,
                ..
            }
        ));
        assert_eq!(j.totals().mines, 3);
    }

    #[test]
    fn lifts_judge_on_release() {
        let mut j = setup("L000");
        assert!(j.press(0, -0.1).is_empty());
        assert_eq!(taps(&j.release(0, 0.01)), vec![TapJudgment::Marvelous]);
    }

    #[test]
    fn fakes_and_warped_notes_are_ignored() {
        use stepcraft_chart::{BeatValue, TimingSegments};
        let timing = TimingData::new(TimingSegments {
            bpms: vec![BeatValue::new(0.0, 60.0)],
            warps: vec![BeatValue::new(1.0, 1.0)],
            ..Default::default()
        });
        let notes = parse_note_data("F000\n1000\n0100\n", 4);
        let mut j = Judge::new(&notes, &timing, 4, TimingWindows::STEPMANIA);
        assert_eq!(j.totals().steps, 1);
        let ev = j.update(5.0);
        assert_eq!(taps(&ev), vec![TapJudgment::Miss]);
        assert!(j.is_finished());
    }

    #[test]
    fn eight_columns() {
        let timing = TimingData::constant(60.0, 0.0);
        let notes = parse_note_data("10000001", 8);
        let mut j = Judge::new(&notes, &timing, 8, TimingWindows::STEPMANIA);
        j.press(7, 0.0);
        let ev = j.press(0, 0.0);
        assert!(matches!(
            ev[1],
            JudgeEvent::Row {
                notes: 2,
                judgment: TapJudgment::Marvelous,
                ..
            }
        ));
    }
}
