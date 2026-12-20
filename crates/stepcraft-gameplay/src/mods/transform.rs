//! Chart transforms: Turn, Remove, Insert and Holds to rolls, applied to a
//! chart's notes before play. Ported from StepMania 5's `NoteDataUtil.cpp`
//! (`TransformNoteData` and the functions it calls), which carries this
//! notice:
//!
//! ```text
//! (c) 2001-2004 Chris Danford, Glenn Maynard
//! All rights reserved.
//!
//! Permission is hereby granted, free of charge, to any person obtaining a
//! copy of this software and associated documentation files (the
//! "Software"), to deal in the Software without restriction, including
//! without limitation the rights to use, copy, modify, merge, publish,
//! distribute, and/or sell copies of the Software, and to permit persons to
//! whom the Software is furnished to do so, provided that the above
//! copyright notice(s) and this permission notice appear in all copies of
//! the Software and that both the above copyright notice(s) and this
//! permission notice appear in supporting documentation.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
//! OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
//! MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
//! THIRD PARTY RIGHTS. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS
//! INCLUDED IN THIS NOTICE BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT
//! OR CONSEQUENTIAL DAMAGES, OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
//! OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
//! OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
//! PERFORMANCE OF THIS SOFTWARE.
//! ```
//!
//! Differences: Soft Shuffle always changes something (StepMania leaves the
//! chart alone one time in four), and the random turns use a seed the game
//! passes in (same seed, same result) instead of StepMania's stage seed.

use std::collections::{BTreeMap, BTreeSet};

use stepcraft_chart::{Note, NoteKind, ROWS_PER_BEAT};
use stepcraft_config::mods::{Insert, Modifiers, Remove, Turn};

/// Apply `mods`' note transforms to a chart of `columns` panels (4 single,
/// 8 double), in StepMania's order: removes, inserts, hold changes, then
/// turns. `seed` drives the shuffles. Notes come back sorted by row, then
/// column.
pub fn transform_notes(notes: &mut Vec<Note>, columns: u8, mods: &Modifiers, seed: u64) {
    if !mods.changes_notes() {
        return;
    }
    let mut g = Grid::from_notes(notes, columns as usize);
    let doubles = columns >= 8;
    let r = |x: Remove| mods.remove.contains(&x);
    let i = |x: Insert| mods.insert.contains(&x);
    if r(Remove::Little) {
        g.little();
    }
    if r(Remove::NoRolls) {
        g.retype(NoteKind::Roll, NoteKind::Hold);
    }
    if r(Remove::NoHolds) {
        g.holds_to_taps();
    }
    if r(Remove::NoMines) {
        g.remove_kind(NoteKind::Mine);
    }
    if r(Remove::NoJumps) {
        g.remove_simultaneous(1);
    }
    if r(Remove::NoHands) {
        g.remove_simultaneous(2);
    }
    if r(Remove::NoQuads) {
        g.remove_simultaneous(3);
    }
    if r(Remove::NoStretch) && doubles {
        g.remove_stretch();
    }
    const BEAT: i32 = ROWS_PER_BEAT;
    if i(Insert::Big) || i(Insert::BmRize) {
        g.insert_intelligent_taps(BEAT, BEAT / 2, BEAT, false);
    }
    if i(Insert::Quick) || i(Insert::BmRize) {
        g.insert_intelligent_taps(BEAT / 2, BEAT / 4, BEAT, false);
    }
    if i(Insert::Skippy) {
        g.insert_intelligent_taps(BEAT, BEAT * 3 / 4, BEAT, true);
    }
    if i(Insert::Mines) {
        g.add_mines();
    }
    if i(Insert::Echo) {
        g.echo();
    }
    if i(Insert::Wide) {
        g.wide();
    }
    if i(Insert::Stomp) {
        g.stomp(doubles);
    }
    for (ins, n) in [
        (Insert::Planted, 1),
        (Insert::Floored, 2),
        (Insert::Twister, 3),
    ] {
        if i(ins) {
            g.taps_to_holds(n);
        }
    }
    if mods.holds_to_rolls {
        g.retype(NoteKind::Hold, NoteKind::Roll);
    }
    let mut rng = Rng(seed ^ 0x5EED_57E9_C4AF_7000);
    match mods.turn {
        Turn::Off => {}
        Turn::SuperShuffle => {
            let map = shuffle_map(g.cols, &mut rng);
            g.remap(&map);
            g.super_shuffle(&mut rng);
        }
        t => {
            let map = turn_map(t, g.cols, &mut rng);
            g.remap(&map);
        }
    }
    *notes = g.into_notes();
}

/// `take[t]`: the old column that new column `t` takes its notes from.
fn turn_map(t: Turn, cols: usize, rng: &mut Rng) -> Vec<usize> {
    let mut take: Vec<usize> = (0..cols).collect();
    let dance = cols == 4 || cols == 8;
    match t {
        Turn::Off | Turn::SuperShuffle => {}
        Turn::Mirror => take = (0..cols).rev().collect(),
        Turn::Left | Turn::Right if dance => {
            // StepMania's dance mapping: L D U R takes from U L R D.
            for (t, slot) in take.iter_mut().enumerate() {
                *slot = (t / 4) * 4 + [2, 0, 3, 1][t % 4];
            }
            if t == Turn::Right {
                let mut inv = take.clone();
                for (t, &from) in take.iter().enumerate() {
                    inv[from] = t;
                }
                take = inv;
            }
        }
        Turn::Left | Turn::Right => {}
        Turn::Shuffle => take = shuffle_map(cols, rng),
        Turn::SoftShuffle if dance => {
            // 1: left <-> right, 2: down <-> up, 3: full mirror.
            match 1 + rng.below(3) {
                1 => {
                    for side in 0..cols / 4 {
                        take.swap(side * 4, side * 4 + 3);
                    }
                }
                2 => {
                    for side in 0..cols / 4 {
                        take.swap(side * 4 + 1, side * 4 + 2);
                    }
                }
                _ => take = (0..cols).rev().collect(),
            }
        }
        Turn::SoftShuffle => take = (0..cols).rev().collect(),
    }
    take
}

/// A random column order that isn't the original one.
fn shuffle_map(cols: usize, rng: &mut Rng) -> Vec<usize> {
    let orig: Vec<usize> = (0..cols).collect();
    if cols < 2 {
        return orig;
    }
    loop {
        let mut take = orig.clone();
        for i in (1..cols).rev() {
            take.swap(i, rng.below(i + 1));
        }
        if take != orig {
            return take;
        }
    }
}

/// SplitMix64: small, seeded and the same everywhere.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// One cell of the note grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    kind: NoteKind,
    /// Tail row (holds and rolls).
    end: Option<i32>,
}

impl Cell {
    fn tap() -> Self {
        Cell {
            kind: NoteKind::Tap,
            end: None,
        }
    }

    fn mine() -> Self {
        Cell {
            kind: NoteKind::Mine,
            end: None,
        }
    }

    fn is_tap(self) -> bool {
        matches!(self.kind, NoteKind::Tap | NoteKind::Lift)
    }

    fn is_head(self) -> bool {
        matches!(self.kind, NoteKind::Hold | NoteKind::Roll)
    }
}

/// The chart as StepMania's `NoteData`: rows of cells, one per column.
struct Grid {
    cols: usize,
    rows: BTreeMap<i32, Vec<Option<Cell>>>,
}

impl Grid {
    fn from_notes(notes: &[Note], cols: usize) -> Self {
        let mut g = Grid {
            cols,
            rows: BTreeMap::new(),
        };
        for n in notes {
            if (n.column as usize) < cols {
                g.set(
                    n.column as usize,
                    n.row,
                    Some(Cell {
                        kind: n.kind,
                        end: n.end_row,
                    }),
                );
            }
        }
        g
    }

    fn into_notes(self) -> Vec<Note> {
        let mut out = Vec::new();
        for (row, cells) in self.rows {
            for (t, c) in cells.into_iter().enumerate() {
                if let Some(c) = c {
                    out.push(Note {
                        row,
                        column: t as u8,
                        kind: c.kind,
                        end_row: if c.is_head() { c.end } else { None },
                    });
                }
            }
        }
        out
    }

    fn get(&self, t: usize, r: i32) -> Option<Cell> {
        self.rows.get(&r).and_then(|c| c[t])
    }

    fn set(&mut self, t: usize, r: i32, c: Option<Cell>) {
        let cols = self.cols;
        let row = self.rows.entry(r).or_insert_with(|| vec![None; cols]);
        row[t] = c;
        if row.iter().all(Option::is_none) {
            self.rows.remove(&r);
        }
    }

    /// Rows with anything on them, in `[from, to]`.
    fn rows_in(&self, from: i32, to: i32) -> Vec<i32> {
        if from > to {
            return Vec::new();
        }
        self.rows.range(from..=to).map(|(r, _)| *r).collect()
    }

    /// The first non-empty row after `r`.
    fn next_row(&self, r: i32) -> Option<i32> {
        self.rows.range(r + 1..).next().map(|(r, _)| *r)
    }

    fn first_row(&self) -> Option<i32> {
        self.rows.keys().next().copied()
    }

    fn last_row(&self) -> i32 {
        self.rows.keys().next_back().copied().unwrap_or(0)
    }

    /// A hold body covers row `r` of column `t` (head before `r`, tail at
    /// or after it): StepMania's `IsHoldNoteAtRow`.
    fn held(&self, t: usize, r: i32) -> bool {
        for (_, cells) in self.rows.range(..r).rev() {
            if let Some(c) = cells[t] {
                return c.is_head() && c.end.is_some_and(|e| e >= r);
            }
        }
        false
    }

    fn tracks_held(&self, r: i32) -> BTreeSet<usize> {
        (0..self.cols).filter(|&t| self.held(t, r)).collect()
    }

    fn count(&self, r: i32, f: impl Fn(Cell) -> bool) -> usize {
        self.rows
            .get(&r)
            .map_or(0, |c| c.iter().flatten().filter(|c| f(**c)).count())
    }

    fn nonempty(&self, r: i32) -> usize {
        self.count(r, |_| true)
    }

    fn taps(&self, r: i32) -> usize {
        self.count(r, Cell::is_tap)
    }

    fn taps_or_heads(&self, r: i32) -> usize {
        self.count(r, |c| c.is_tap() || c.is_head())
    }

    fn first_track(&self, r: i32, f: impl Fn(Cell) -> bool) -> Option<usize> {
        (0..self.cols).find(|&t| self.get(t, r).is_some_and(&f))
    }

    fn range_empty(&self, t: usize, from: i32, to: i32) -> bool {
        self.rows_in(from, to)
            .into_iter()
            .all(|r| self.get(t, r).is_none())
            && !self.held(t, from)
    }

    fn little(&mut self) {
        for r in self.rows_in(i32::MIN, i32::MAX) {
            if r % ROWS_PER_BEAT != 0 {
                self.rows.remove(&r);
            }
        }
    }

    fn retype(&mut self, from: NoteKind, to: NoteKind) {
        for c in self.rows.values_mut().flatten().flatten() {
            if c.kind == from {
                c.kind = to;
            }
        }
    }

    fn holds_to_taps(&mut self) {
        for c in self.rows.values_mut().flatten().flatten() {
            if c.kind == NoteKind::Hold {
                *c = Cell::tap();
            }
        }
    }

    fn remove_kind(&mut self, kind: NoteKind) {
        for r in self.rows_in(i32::MIN, i32::MAX) {
            for t in 0..self.cols {
                if self.get(t, r).is_some_and(|c| c.kind == kind) {
                    self.set(t, r, None);
                }
            }
        }
    }

    /// No more than `max` panels down at once (taps, heads and held holds).
    fn remove_simultaneous(&mut self, max: usize) {
        for r in self.rows_in(i32::MIN, i32::MAX) {
            let pressed = self.taps_or_heads(r) + self.tracks_held(r).len();
            let mut extra = pressed.saturating_sub(max);
            for t in 0..self.cols {
                if extra == 0 {
                    break;
                }
                if self.get(t, r).is_some_and(|c| c.is_tap() || c.is_head()) {
                    self.set(t, r, None);
                    extra -= 1;
                }
            }
        }
    }

    /// Doubles: jumps must fit in four neighbouring panels.
    fn remove_stretch(&mut self) {
        const MASKS: [std::ops::Range<usize>; 4] = [0..4, 1..5, 3..7, 4..8];
        for r in self.rows_in(i32::MIN, i32::MAX) {
            if self.nonempty(r) < 2 {
                continue;
            }
            let used: Vec<usize> = (0..self.cols)
                .filter(|&t| self.get(t, r).is_some())
                .collect();
            if MASKS.iter().any(|m| used.iter().all(|t| m.contains(t))) {
                continue;
            }
            // RemoveAllButOneTap.
            if let Some(first) = self.first_track(r, Cell::is_tap) {
                for t in first + 1..self.cols {
                    if self.get(t, r).is_some_and(Cell::is_tap) {
                        self.set(t, r, None);
                    }
                }
            }
        }
    }

    /// StepMania's `InsertIntelligentTaps` (Big, Quick, BMRize, Skippy).
    fn insert_intelligent_taps(&mut self, window: i32, offset: i32, stride: i32, skippy: bool) {
        let Some(mut i) = self.first_row() else {
            return;
        };
        loop {
            if i % stride == 0 {
                let earlier = i;
                let later = i + window;
                let add_at = i + offset;
                let single = |g: &Grid, r: i32| g.nonempty(r) == 1 && g.taps_or_heads(r) == 1;
                let ok_start = skippy || single(self, earlier);
                let ok_end = single(self, later);
                let middle = (0..self.cols).any(|t| self.held(t, earlier + 1))
                    || !self.rows_in(earlier + 1, later - 1).is_empty();
                if ok_start && ok_end && !middle {
                    let te = self.first_track(earlier, |_| true);
                    let tl = self.first_track(later, |_| true).unwrap_or(0) as i32;
                    let te_i = te.map_or(-1, |t| t as i32);
                    let add = if skippy && te_i != tl && te.is_some() {
                        te_i
                    } else if (te_i - tl).abs() >= 2 {
                        te_i.min(tl) + 1
                    } else if te_i.min(tl) > 0 {
                        te_i.min(tl) - 1
                    } else if te_i.max(tl) + 1 < self.cols as i32 {
                        te_i.max(tl) + 1
                    } else {
                        0
                    };
                    self.set(add as usize, add_at, Some(Cell::tap()));
                }
            }
            match self.next_row(i) {
                Some(n) => i = n,
                None => break,
            }
        }
    }

    /// Mines: every 6th / 7th row of taps becomes mines, and a mine half a
    /// beat after each hold so the foot has to come off.
    fn add_mines(&mut self) {
        let mut count = 0;
        let mut every = 6;
        for r in self.rows_in(i32::MIN, i32::MAX) {
            count += 1;
            if count >= every {
                for t in 0..self.cols {
                    if self.get(t, r).is_some_and(|c| c.kind == NoteKind::Tap) {
                        self.set(t, r, Some(Cell::mine()));
                    }
                }
                count = 0;
                every = if every == 6 { 7 } else { 6 };
            }
        }
        let half = ROWS_PER_BEAT / 2;
        let last = self.last_row();
        for t in 0..self.cols {
            for r in self.rows_in(i32::MIN, i32::MAX) {
                let Some(c) = self.get(t, r) else { continue };
                let (true, Some(end)) = (c.is_head(), c.end) else {
                    continue;
                };
                let mine = end + half;
                if mine > last {
                    continue;
                }
                if !self.range_empty(t, mine - half + 1, mine + half - 1) {
                    continue;
                }
                self.set(t, mine, Some(Cell::mine()));
                for u in 0..self.cols {
                    if self.get(u, mine).is_some_and(|c| c.kind == NoteKind::Tap) {
                        self.set(u, mine, Some(Cell::mine()));
                    }
                }
            }
        }
    }

    /// Echo: an 8th-note tap after each lone step, on the last stepped panel.
    fn echo(&mut self) {
        let interval = ROWS_PER_BEAT / 2;
        let end = self.last_row() + 1;
        let mut echo_track: Option<usize> = None;
        let Some(mut r) = self.first_row() else {
            return;
        };
        while r <= end {
            if r % interval == 0 {
                if let Some(t) = self.first_track(r, Cell::is_tap) {
                    echo_track = Some(t);
                }
                if let Some(t) = echo_track {
                    let busy = !self.rows_in(r + 1, r + interval * 2 - 1).is_empty();
                    let at = r + interval;
                    let held = self.tracks_held(at);
                    if !busy && held.len() < 2 && !held.contains(&t) {
                        self.set(t, at, Some(Cell::tap()));
                    }
                }
            }
            match self.next_row(r) {
                Some(n) => r = n,
                None => break,
            }
        }
    }

    /// Wide: lone steps on even beats become jumps.
    fn wide(&mut self) {
        let two = ROWS_PER_BEAT * 2;
        for i in self.rows_in(i32::MIN, i32::MAX) {
            if i % two != 0 {
                continue;
            }
            if (0..self.cols).any(|t| self.held(t, i)) || self.taps(i) != 1 {
                continue;
            }
            let crowded = self
                .rows_in(i - ROWS_PER_BEAT / 2 + 1, i + ROWS_PER_BEAT / 2)
                .into_iter()
                .any(|j| j != i && self.nonempty(j) > 0);
            if crowded {
                continue;
            }
            let beat = (i as f64 / ROWS_PER_BEAT as f64).round() as i32;
            let Some(note) = self.first_track(i, Cell::is_tap) else {
                continue;
            };
            let max = self.cols as i32 - 1;
            let note = note as i32;
            let mut add = (note + beat.rem_euclid(5) - 2).clamp(0, max);
            if add == note {
                add = (add + 1).clamp(0, max);
            }
            if add == note {
                add = (add - 1).clamp(0, max);
            }
            if self
                .get(add as usize, i)
                .is_some_and(|c| c.kind != NoteKind::Fake)
            {
                add = (add + 1) % self.cols as i32;
            }
            self.set(add as usize, i, Some(Cell::tap()));
        }
    }

    /// Stomp: lone steps with room around them become jumps with the
    /// opposite panel.
    fn stomp(&mut self, doubles: bool) {
        let opposite = |t: usize| -> usize {
            if doubles {
                t ^ 1
            } else {
                [3, 2, 1, 0][t % 4] + (t / 4) * 4
            }
        };
        let half = ROWS_PER_BEAT / 2;
        for r in self.rows_in(i32::MIN, i32::MAX) {
            if self.taps(r) != 1 {
                continue;
            }
            for t in 0..self.cols {
                if !self.get(t, r).is_some_and(|c| c.kind == NoteKind::Tap) {
                    continue;
                }
                let near = self
                    .rows_in(r - half + 1, r + half - 1)
                    .into_iter()
                    .any(|r2| r2 != r && self.taps(r2) > 0);
                if near || !self.tracks_held(r).is_empty() {
                    continue;
                }
                let o = opposite(t);
                if o < self.cols {
                    self.set(o, r, Some(Cell::tap()));
                }
            }
        }
    }

    /// Planted / Floored / Twister: taps become holds that last until
    /// `n` more panels have been stepped.
    fn taps_to_holds(&mut self, n: usize) {
        let end = self.last_row();
        for r in self.rows_in(i32::MIN, i32::MAX) {
            let mut added = 0;
            for t in 0..self.cols {
                if added > n {
                    break;
                }
                if !self.get(t, r).is_some_and(|c| c.kind == NoteKind::Tap) {
                    continue;
                }
                let mut left = n as i64;
                let mut r2 = r + 1;
                let mut add = true;
                for next in self.rows_in(r + 1, end) {
                    r2 = next;
                    if self.get(t, r2).is_some() {
                        add = false;
                        break;
                    }
                    let mut down = self.tracks_held(r2);
                    down.extend((0..self.cols).filter(|&u| self.get(u, r2).is_some()));
                    left -= down.len() as i64;
                    if left == 0 {
                        break;
                    }
                    if left < 0 {
                        add = false;
                        break;
                    }
                }
                if !add {
                    continue;
                }
                if r2 == r + 1 {
                    r2 = r + ROWS_PER_BEAT;
                }
                self.set(
                    t,
                    r,
                    Some(Cell {
                        kind: NoteKind::Hold,
                        end: Some(r2),
                    }),
                );
                added += 1;
            }
        }
    }

    /// New column `t` gets old column `take[t]`'s notes.
    fn remap(&mut self, take: &[usize]) {
        for cells in self.rows.values_mut() {
            let old = cells.clone();
            for (t, &from) in take.iter().enumerate() {
                if t < cells.len() && from < old.len() {
                    cells[t] = old[from];
                }
            }
        }
    }

    /// Super Shuffle: after a column shuffle (which keeps holds playable),
    /// every tap, mine and lift swaps to a random free panel on its row.
    fn super_shuffle(&mut self, rng: &mut Rng) {
        for r in self.rows_in(i32::MIN, i32::MAX) {
            for t1 in 0..self.cols {
                let Some(c1) = self.get(t1, r) else { continue };
                if c1.is_head() {
                    continue;
                }
                let mut tried = BTreeSet::new();
                for _ in 0..4 {
                    let t2 = rng.below(self.cols);
                    if !tried.insert(t2) {
                        continue;
                    }
                    if t1 == t2 {
                        break;
                    }
                    let c2 = self.get(t2, r);
                    if c2.is_some_and(Cell::is_head) || self.held(t2, r) {
                        continue;
                    }
                    self.set(t1, r, c2);
                    self.set(t2, r, Some(c1));
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::mods::Modifiers;

    /// Notes from grid lines, one per 16th (12 rows): '1' tap, '2' hold head
    /// (tail at the next '3' in the column), 'M' mine.
    fn chart(lines: &[&str]) -> Vec<Note> {
        let mut out = Vec::new();
        let mut open: Vec<Option<usize>> = vec![None; lines[0].len()];
        for (i, line) in lines.iter().enumerate() {
            let row = i as i32 * 12;
            for (t, ch) in line.chars().enumerate() {
                let kind = match ch {
                    '1' => NoteKind::Tap,
                    '2' => NoteKind::Hold,
                    '4' => NoteKind::Roll,
                    'M' => NoteKind::Mine,
                    '3' => {
                        if let Some(h) = open[t].take() {
                            let n: &mut Note = &mut out[h];
                            n.end_row = Some(row);
                        }
                        continue;
                    }
                    _ => continue,
                };
                if kind == NoteKind::Hold || kind == NoteKind::Roll {
                    open[t] = Some(out.len());
                }
                out.push(Note {
                    row,
                    column: t as u8,
                    kind,
                    end_row: None,
                });
            }
        }
        out
    }

    fn cols_at(notes: &[Note], row: i32) -> Vec<u8> {
        notes
            .iter()
            .filter(|n| n.row == row)
            .map(|n| n.column)
            .collect()
    }

    fn with(f: impl FnOnce(&mut Modifiers)) -> Modifiers {
        let mut m = Modifiers::default();
        f(&mut m);
        m
    }

    #[test]
    fn plain_play_changes_nothing() {
        let orig = chart(&["1000", "0100", "2000", "0000", "3000"]);
        let mut n = orig.clone();
        transform_notes(&mut n, 4, &Modifiers::default(), 1);
        assert_eq!(n, orig);
    }

    #[test]
    fn mirror_left_right() {
        // L D U R on beats 0..3 (rows 0, 48, 96, 144).
        let base = chart(&[
            "1000", "0000", "0000", "0000", "0100", "0000", "0000", "0000", "0010", "0000", "0000",
            "0000", "0001",
        ]);
        let order = |m: Turn| {
            let mut n = base.clone();
            transform_notes(&mut n, 4, &with(|x| x.turn = m), 7);
            n.iter().map(|n| n.column).collect::<Vec<_>>()
        };
        assert_eq!(order(Turn::Mirror), vec![3, 2, 1, 0]);
        // Left: new L takes old U, D takes L, U takes R, R takes D.
        assert_eq!(order(Turn::Left), vec![1, 3, 0, 2]);
        // Right is Left undone.
        assert_eq!(order(Turn::Right), vec![2, 0, 3, 1]);
        let sh = order(Turn::Shuffle);
        assert_ne!(sh, vec![0, 1, 2, 3]);
        assert_eq!(order(Turn::Shuffle), sh, "same seed, same shuffle");
        let mut s = sh.clone();
        s.sort();
        assert_eq!(s, vec![0, 1, 2, 3]);
        assert_ne!(order(Turn::SoftShuffle), vec![0, 1, 2, 3]);
    }

    #[test]
    fn removes() {
        let base = chart(&["1111", "0110", "1000", "0100", "1001", "M000"]);
        let run = |r: Remove| {
            let mut n = base.clone();
            transform_notes(&mut n, 4, &with(|m| _ = m.remove.insert(r)), 1);
            n
        };
        let nj = run(Remove::NoJumps);
        assert_eq!(cols_at(&nj, 0), vec![3]);
        assert_eq!(cols_at(&nj, 12), vec![2]);
        assert_eq!(cols_at(&nj, 48), vec![3]);
        let nh = run(Remove::NoHands);
        assert_eq!(cols_at(&nh, 0), vec![2, 3]);
        assert_eq!(cols_at(&nh, 12), vec![1, 2]);
        let nq = run(Remove::NoQuads);
        assert_eq!(cols_at(&nq, 0), vec![1, 2, 3]);
        let little = run(Remove::Little);
        assert!(little.iter().all(|n| n.row % 48 == 0));
        let nm = run(Remove::NoMines);
        assert!(nm.iter().all(|n| n.kind != NoteKind::Mine));
    }

    #[test]
    fn holds_count_as_pressed_for_no_jumps() {
        // A hold on L from row 0 to 36, a tap on R at row 12 (under the hold).
        let mut n = chart(&["2000", "0001", "0000", "3000"]);
        transform_notes(
            &mut n,
            4,
            &with(|m| _ = m.remove.insert(Remove::NoJumps)),
            1,
        );
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].kind, NoteKind::Hold);
    }

    #[test]
    fn hold_changes() {
        let base = chart(&["2400", "0000", "3300"]);
        let mut n = base.clone();
        transform_notes(&mut n, 4, &with(|m| m.holds_to_rolls = true), 1);
        assert!(n
            .iter()
            .all(|n| n.kind == NoteKind::Roll && n.end_row == Some(24)));
        let mut n = base.clone();
        transform_notes(
            &mut n,
            4,
            &with(|m| _ = m.remove.insert(Remove::NoHolds)),
            1,
        );
        assert_eq!(n[0].kind, NoteKind::Tap);
        assert_eq!(n[0].end_row, None);
        assert_eq!(n[1].kind, NoteKind::Roll);
        let mut n = base;
        transform_notes(
            &mut n,
            4,
            &with(|m| _ = m.remove.insert(Remove::NoRolls)),
            1,
        );
        assert!(n.iter().all(|n| n.kind == NoteKind::Hold));
    }

    #[test]
    fn big_adds_eighths_between_quarters() {
        // Quarters L, R: Big puts an 8th between them on a middle panel.
        let mut n = chart(&["1000", "0000", "0000", "0000", "0001"]);
        transform_notes(&mut n, 4, &with(|m| _ = m.insert.insert(Insert::Big)), 1);
        assert_eq!(n.len(), 3);
        assert_eq!(n[1].row, 24);
        assert_eq!(n[1].column, 1);
    }

    #[test]
    fn wide_and_stomp_make_jumps() {
        // A lone tap on beat 2 (row 96), nothing within an 8th.
        let base = chart(&[
            "0000", "0000", "0000", "0000", "0000", "0000", "0000", "0000", "0100",
        ]);
        let mut w = base.clone();
        transform_notes(&mut w, 4, &with(|m| _ = m.insert.insert(Insert::Wide)), 1);
        assert_eq!(cols_at(&w, 96).len(), 2);
        let mut s = base;
        transform_notes(&mut s, 4, &with(|m| _ = m.insert.insert(Insert::Stomp)), 1);
        assert_eq!(cols_at(&s, 96), vec![1, 2]);
    }

    #[test]
    fn planted_turns_taps_into_holds() {
        let mut n = chart(&["1000", "0100", "0010", "0001"]);
        transform_notes(
            &mut n,
            4,
            &with(|m| _ = m.insert.insert(Insert::Planted)),
            1,
        );
        let first = n.iter().find(|n| n.row == 0).unwrap();
        assert_eq!(first.kind, NoteKind::Hold);
        // Held until one more panel is stepped.
        assert_eq!(first.end_row, Some(12));
    }

    #[test]
    fn mines_and_echo_add_notes() {
        let base = chart(&[
            "1000", "0000", "0000", "0000", "0100", "0000", "0000", "0000", "0010", "0000", "0000",
            "0000", "0001", "0000", "0000", "0000", "1000", "0000", "0000", "0000", "0100", "0000",
            "0000", "0000", "0010",
        ]);
        let mut m = base.clone();
        transform_notes(&mut m, 4, &with(|x| _ = x.insert.insert(Insert::Mines)), 1);
        assert_eq!(m.iter().filter(|n| n.kind == NoteKind::Mine).count(), 1);
        let mut e = base.clone();
        transform_notes(&mut e, 4, &with(|x| _ = x.insert.insert(Insert::Echo)), 1);
        assert!(e.len() > base.len());
        assert!(e.iter().any(|n| n.row == 24 && n.column == 0));
    }

    #[test]
    fn no_stretch_only_in_doubles() {
        let base = chart(&["10000001"]);
        let mut d = base.clone();
        transform_notes(
            &mut d,
            8,
            &with(|m| _ = m.remove.insert(Remove::NoStretch)),
            1,
        );
        assert_eq!(d.len(), 1);
        let mut near = chart(&["00011000"]);
        transform_notes(
            &mut near,
            8,
            &with(|m| _ = m.remove.insert(Remove::NoStretch)),
            1,
        );
        assert_eq!(near.len(), 2);
    }

    #[test]
    fn super_shuffle_keeps_every_note() {
        let base = chart(&["1000", "0100", "2010", "0001", "3100", "1001"]);
        let mut n = base.clone();
        transform_notes(&mut n, 4, &with(|m| m.turn = Turn::SuperShuffle), 3);
        assert_eq!(n.len(), base.len());
        assert_eq!(n.iter().filter(|n| n.kind == NoteKind::Hold).count(), 1);
    }
}
