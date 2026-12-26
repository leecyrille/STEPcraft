//! Note data: the measure grids inside `#NOTES`.

use serde::{Deserialize, Serialize};

use crate::{row_to_beat, ROWS_PER_MEASURE};

/// What kind of object a note is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    /// `1`: step on it.
    Tap,
    /// `2` … `3`: step and keep holding until the tail.
    Hold,
    /// `4` … `3`: step and keep tapping until the tail.
    Roll,
    /// `M`: don't be on the panel when it passes.
    Mine,
    /// `L`: judged on release.
    Lift,
    /// `F`: drawn, never judged.
    Fake,
}

impl NoteKind {
    /// True for notes the player must hit (taps, hold/roll heads, lifts).
    pub fn is_scored_step(self) -> bool {
        matches!(
            self,
            NoteKind::Tap | NoteKind::Hold | NoteKind::Roll | NoteKind::Lift
        )
    }

    /// True for holds and rolls.
    pub fn has_tail(self) -> bool {
        matches!(self, NoteKind::Hold | NoteKind::Roll)
    }
}

/// One note. Rows use StepMania's grid of 48 rows per beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub row: i32,
    /// 0-based panel column.
    pub column: u8,
    pub kind: NoteKind,
    /// Tail row for holds and rolls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_row: Option<i32>,
}

impl Note {
    /// Beat of the note.
    pub fn beat(&self) -> f64 {
        row_to_beat(self.row)
    }

    /// Beat of the tail, for holds and rolls.
    pub fn end_beat(&self) -> Option<f64> {
        self.end_row.map(row_to_beat)
    }
}

/// Parses `#NOTES` grid text for `columns` panels.
///
/// Measures are separated by `,` and hold any number of lines; a line at
/// index `i` of `n` lands on row `measure * 192 + round(i * 192 / n)` (SM5
/// behavior). Only the first player's data is read when `&` separates several.
/// Keysound `[..]` and attack `{..}` annotations are skipped. Hold heads with
/// no tail become taps; stray tails are ignored. Returns notes sorted by row,
/// then column.
pub fn parse_note_data(data: &str, columns: u8) -> Vec<Note> {
    let data = data.split('&').next().unwrap_or("");
    let mut notes: Vec<Note> = Vec::new();
    // Per column: index into `notes` of an open hold/roll head.
    let mut open: Vec<Option<usize>> = vec![None; usize::from(columns)];

    for (measure, block) in data.split(',').enumerate() {
        let lines: Vec<&str> = block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("//"))
            .collect();
        let n = lines.len() as i64;
        for (i, line) in lines.iter().enumerate() {
            // The nearest row; a tie (128th notes) goes to the even one, as in
            // StepMania.
            let rows = i64::from(ROWS_PER_MEASURE);
            let (down, rest) = (i as i64 * rows / n, i as i64 * rows % n);
            let up = 2 * rest > n || (2 * rest == n && down % 2 == 1);
            let row = (measure as i64 * rows + down + i64::from(up)) as i32;
            for (col, ch) in note_chars(line).take(usize::from(columns)).enumerate() {
                let column = col as u8;
                let kind = match ch.to_ascii_uppercase() {
                    '1' => NoteKind::Tap,
                    '2' => NoteKind::Hold,
                    '4' => NoteKind::Roll,
                    'M' => NoteKind::Mine,
                    'L' => NoteKind::Lift,
                    'F' => NoteKind::Fake,
                    '3' => {
                        if let Some(idx) = open[col].take() {
                            if row > notes[idx].row {
                                notes[idx].end_row = Some(row);
                            } else {
                                notes[idx].kind = NoteKind::Tap;
                            }
                        }
                        continue;
                    }
                    _ => continue,
                };
                // A new note while a hold is open: that hold had no tail.
                if let Some(idx) = open[col].take() {
                    notes[idx].kind = NoteKind::Tap;
                }
                // Later data on the same row and column replaces earlier.
                if let Some(pos) = notes
                    .iter()
                    .rposition(|n| n.row == row && n.column == column)
                {
                    notes.remove(pos);
                    for o in open.iter_mut().flatten() {
                        if *o > pos {
                            *o -= 1;
                        }
                    }
                }
                if kind.has_tail() {
                    open[col] = Some(notes.len());
                }
                notes.push(Note {
                    row,
                    column,
                    kind,
                    end_row: None,
                });
            }
        }
    }
    for idx in open.into_iter().flatten() {
        notes[idx].kind = NoteKind::Tap;
    }
    notes.sort_by_key(|n| (n.row, n.column));
    notes
}

/// Iterates note characters of a line, skipping `[keysound]`, `{attack}` and
/// `<...>` annotations.
fn note_chars(line: &str) -> impl Iterator<Item = char> + '_ {
    let mut depth_close: Option<char> = None;
    line.chars().filter(move |&c| {
        if let Some(close) = depth_close {
            if c == close {
                depth_close = None;
            }
            return false;
        }
        match c {
            '[' => {
                depth_close = Some(']');
                false
            }
            '{' => {
                depth_close = Some('}');
                false
            }
            '<' => {
                depth_close = Some('>');
                false
            }
            c if c.is_whitespace() => false,
            _ => true,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_holds_rolls_mines() {
        let data = "
            1000
            0200
            0040
            M00L
            ,
            0300
            0030
            F000
            0000
        ";
        let n = parse_note_data(data, 4);
        assert_eq!(n.len(), 6);
        assert_eq!(
            n[0],
            Note {
                row: 0,
                column: 0,
                kind: NoteKind::Tap,
                end_row: None
            }
        );
        assert_eq!(n[1].kind, NoteKind::Hold);
        assert_eq!((n[1].row, n[1].end_row), (48, Some(192)));
        assert_eq!(n[2].kind, NoteKind::Roll);
        assert_eq!((n[2].row, n[2].end_row), (96, Some(240)));
        assert_eq!(n[3].kind, NoteKind::Mine);
        assert_eq!(n[4].kind, NoteKind::Lift);
        assert_eq!((n[5].row, n[5].kind), (288, NoteKind::Fake));
        assert_eq!(n[1].end_beat(), Some(4.0));
    }

    #[test]
    fn odd_subdivisions() {
        // 3 lines per measure (triplet-ish), 12ths, and a 7-line measure.
        let data = "1000\n1000\n1000\n,\n0001\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0000\n0001\n,\n1\n0\n0\n0\n0\n0\n1";
        let n = parse_note_data(data, 4);
        let rows: Vec<i32> = n.iter().map(|x| x.row).collect();
        assert_eq!(rows, vec![0, 64, 128, 192, 192 + 176, 384, 384 + 165]);
    }

    #[test]
    fn a_tie_between_rows_goes_to_the_even_one() {
        let line = |i: usize| if i < 6 { "1000\n" } else { "0000\n" };
        let data: String = (0..128).map(line).collect();
        let rows: Vec<i32> = parse_note_data(&data, 4).iter().map(|n| n.row).collect();
        assert_eq!(rows, [0, 2, 3, 4, 6, 8]);
    }

    #[test]
    fn eight_panels_and_annotations() {
        let data = "10000001\n0000{attack}1000\n2[3]0000000\n30000000";
        let n = parse_note_data(data, 8);
        assert_eq!(n.len(), 4);
        assert_eq!(n[1].column, 7);
        assert_eq!(n[2].column, 4);
        assert_eq!(n[3].kind, NoteKind::Hold);
        assert_eq!(n[3].end_row, Some(144));
    }

    #[test]
    fn unmatched_heads_become_taps() {
        let n = parse_note_data("2000\n0000\n0000\n0000\n,\n4000", 4);
        assert!(n
            .iter()
            .all(|x| x.kind == NoteKind::Tap && x.end_row.is_none()));
        assert_eq!(n.len(), 2);
    }

    #[test]
    fn lowercase_and_short_lines_and_second_player_ignored() {
        let n = parse_note_data("m1\n00\n&\n1111", 4);
        assert_eq!(n.len(), 2);
        assert_eq!(n[0].kind, NoteKind::Mine);
    }
}
