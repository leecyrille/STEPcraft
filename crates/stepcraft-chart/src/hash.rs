//! What identifies a chart's steps, whatever the song or file is called.
//!
//! * [`ChartHashes::steps`] is StepStream's own: the notes and their timing
//!   and nothing else. **Scores are matched by it, so it must never change.**
//!   The tests pin it; a different recipe needs a new prefix beside this one.
//! * [`ChartHashes::groovestats`] is the id GrooveStats knows a chart by
//!   (its "hash v3"), worked out from what it is known to cover; no code of
//!   Simply Love's (GPL) is used. It leaves out stops, delays and warps.
//!
//! # The steps hash
//!
//! `s1:` and the SHA-256 (hex) of this text, every line ending in `\n`:
//!
//! ```text
//! dance-single          steps type, lower case
//! B 0 150000            BPM from this row on, in thousandths
//! S 384 500             stop, ms
//! D 384 500             delay, ms
//! W 384 1000            warp, thousandths of a beat
//! F 384 1000            fake region, thousandths of a beat
//! 1 192 0               note: kind, row, column (0 = left)
//! 2 240 3 288           hold: kind, row, column, last row
//! ```
//!
//! Notes are in row, then column order, with the letters simfiles use (`1`
//! tap, `2` hold, `4` roll, `M` mine, `L` lift, `F` fake). Rows are 48 per
//! beat. Each kind of timing is in row order, the kinds in the order above.
//!
//! So that saving a file again in an editor, or as `.sm` and `.ssc`, changes
//! nothing: numbers are rounded to three decimals (after a trip through the
//! 32-bit floats StepMania keeps them in), a BPM that repeats the one before
//! it and stops that round to zero are left out, and so is all timing after
//! the last note.
//!
//! Not covered: names, artist, meter, difficulty, author, artwork, sound
//! file, display BPM, scroll effects, and `#OFFSET`. The offset only lines
//! the steps up with one copy of the audio, and fixing a pack's sync must not
//! orphan its scores.

use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::notes::{Note, NoteKind};
use crate::timing::{BeatValue, TimingData, TimingSegments};
use crate::{beat_to_row, row_to_beat, StepsType};

/// A chart's identity. See the module docs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartHashes {
    /// `s1:` and 64 hex digits.
    pub steps: String,
    /// 16 hex digits.
    pub groovestats: String,
    /// `#OFFSET` (seconds) as written, which neither hash covers.
    pub offset: f64,
}

impl ChartHashes {
    /// `data` is the chart's note grid as written, `notes` the same parsed.
    pub(crate) fn new(
        steps_type: &StepsType,
        notes: &[Note],
        data: &str,
        timing: &TimingSegments,
    ) -> Self {
        let text = steps_text(steps_type, notes, timing);
        let gs = hex(&Sha1::digest(groovestats_text(data, &timing.bpms)));
        ChartHashes {
            steps: format!("s1:{}", hex(&Sha256::digest(text))),
            groovestats: gs[..16].to_string(),
            offset: timing.offset,
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A chart rebuilt from the text its steps hash is made of
/// ([`steps_text`]): all that judging needs and nothing else. Beat 0 is at
/// 0 s, because the hash leaves `#OFFSET` out.
#[derive(Debug, Clone, PartialEq)]
pub struct HashedChart {
    /// `s1:` and 64 hex digits.
    pub steps: String,
    pub steps_type: StepsType,
    pub notes: Vec<Note>,
    pub timing: TimingData,
}

impl HashedChart {
    /// Reads the text. `None` unless it is exactly what [`steps_text`]
    /// writes for some chart, so that one chart has one text.
    pub fn parse(text: &str) -> Option<HashedChart> {
        let mut lines = text.strip_suffix('\n')?.split('\n');
        let steps_type = StepsType::parse(lines.next()?);
        let columns = steps_type.columns()?;
        let mut t = TimingSegments::default();
        let mut notes = Vec::new();
        for line in lines {
            let (letter, rest) = line.split_once(' ')?;
            let n: Vec<i64> = rest
                .split(' ')
                .map(|x| x.parse().ok())
                .collect::<Option<_>>()?;
            let row = i32::try_from(*n.first()?).ok()?;
            let kind = match letter {
                "1" => NoteKind::Tap,
                "2" => NoteKind::Hold,
                "4" => NoteKind::Roll,
                "M" => NoteKind::Mine,
                "L" => NoteKind::Lift,
                "F" => NoteKind::Fake,
                _ => {
                    let [_, value] = n[..] else { return None };
                    let list = match letter {
                        "B" => &mut t.bpms,
                        "S" => &mut t.stops,
                        "D" => &mut t.delays,
                        "W" => &mut t.warps,
                        // "F" is a fake note too: told apart below.
                        _ => return None,
                    };
                    list.push(BeatValue::new(row_to_beat(row), value as f64 / 1000.0));
                    continue;
                }
            };
            // A fake region comes before the first note, and is longer than
            // any column number.
            if kind == NoteKind::Fake && notes.is_empty() && n.len() == 2 && n[1] >= 16 {
                t.fakes
                    .push(BeatValue::new(row_to_beat(row), n[1] as f64 / 1000.0));
                continue;
            }
            let column = u8::try_from(*n.get(1)?).ok().filter(|c| *c < columns)?;
            let end_row = match n.get(2) {
                Some(e) => Some(i32::try_from(*e).ok().filter(|e| *e > row)?),
                None => None,
            };
            if n.len() > 3 || end_row.is_some() != kind.has_tail() {
                return None;
            }
            notes.push(Note {
                row,
                column,
                kind,
                end_row,
            });
        }
        let again = steps_text(&steps_type, &notes, &t);
        (again == text).then(|| HashedChart {
            steps: format!("s1:{}", hex(&Sha256::digest(text))),
            steps_type,
            notes,
            timing: TimingData::new(t),
        })
    }
}

/// In thousandths, by way of the 32-bit float StepMania keeps it in.
fn thousandths(x: f64) -> i64 {
    (f64::from(x as f32) * 1000.0).round() as i64
}

/// The text the steps hash is made of ([`HashedChart::parse`] reads it).
pub fn steps_text(steps_type: &StepsType, notes: &[Note], timing: &TimingSegments) -> String {
    let last = notes
        .iter()
        .map(|n| n.end_row.unwrap_or(n.row))
        .max()
        .unwrap_or(0);
    let entries = |list: &[BeatValue]| -> Vec<(i32, i64)> {
        let mut v: Vec<(i32, i64)> = list
            .iter()
            .filter(|b| b.beat.is_finite() && b.value.is_finite())
            .map(|b| (beat_to_row(b.beat), thousandths(b.value)))
            .filter(|(row, value)| *row <= last && *value != 0)
            .collect();
        v.sort_by_key(|(row, _)| *row);
        v
    };

    // The last of several BPMs on a row counts, as when playing.
    let mut bpms: Vec<(i32, i64)> = Vec::new();
    for (row, bpm) in entries(&timing.bpms) {
        if bpms.last().is_some_and(|b| b.0 == row) {
            bpms.pop();
        }
        bpms.push((row, bpm));
    }
    bpms.dedup_by_key(|b| b.1);

    let mut text = format!("{}\n", steps_type.as_str());
    for (letter, list) in [
        ('B', bpms),
        ('S', entries(&timing.stops)),
        ('D', entries(&timing.delays)),
        ('W', entries(&timing.warps)),
        ('F', entries(&timing.fakes)),
    ] {
        for (row, value) in list {
            text.push_str(&format!("{letter} {row} {value}\n"));
        }
    }
    let mut notes: Vec<&Note> = notes.iter().collect();
    notes.sort_by_key(|n| (n.row, n.column));
    for n in notes {
        let kind = match n.kind {
            NoteKind::Tap => '1',
            NoteKind::Hold => '2',
            NoteKind::Roll => '4',
            NoteKind::Mine => 'M',
            NoteKind::Lift => 'L',
            NoteKind::Fake => 'F',
        };
        text.push_str(&format!("{kind} {} {}", n.row, n.column));
        if let Some(end) = n.end_row {
            text.push_str(&format!(" {end}"));
        }
        text.push('\n');
    }
    text
}

/// The text the GrooveStats id is made of: the note grid with every measure
/// at its coarsest, then the BPMs with three decimals.
fn groovestats_text(data: &str, bpms: &[BeatValue]) -> String {
    let measures: Vec<String> = data
        .split(',')
        .map(|measure| {
            let mut rows: Vec<&str> = measure
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            let blank = |r: &&str| r.bytes().all(|c| c == b'0');
            while rows.len() > 1
                && rows.len().is_multiple_of(2)
                && rows.iter().skip(1).step_by(2).all(blank)
            {
                rows = rows.into_iter().step_by(2).collect();
            }
            rows.join("\n")
        })
        .collect();
    let bpms: Vec<String> = bpms
        .iter()
        .map(|b| format!("{:.3}={:.3}", b.beat, b.value))
        .collect();
    format!("{}{}", measures.join("\n,\n"), bpms.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{chart_hashes, SimfileFormat};

    const GRID: &str = "1000\n0000\n0100\n0000\n0010\n0000\n0001\n0000\n,\n\
        2004\n0000\n0M00\n3003\n,\n0L00\n00F0\n0000\n1001\n";

    fn sm(head: &str, name: &str, grid: &str) -> String {
        format!("{head}#NOTES:\n dance-single:\n {name}:\n Hard:\n 9:\n 0,0,0,0,0:\n{grid};\n")
    }

    const HEAD: &str = "#TITLE:Song;\n#OFFSET:-0.100;\n#BPMS:0.000=150.000,8.000=174.999;\n\
        #STOPS:4.000=0.500;\n";

    fn one(text: &str, format: SimfileFormat) -> ChartHashes {
        let mut v = chart_hashes(text, format).unwrap();
        assert_eq!(v.len(), 1);
        v.remove(0)
    }

    fn of(text: &str) -> ChartHashes {
        one(text, SimfileFormat::Sm)
    }

    #[test]
    fn the_text_can_be_read_back() {
        let head = format!("{HEAD}#FAKES:12.000=1.000;\n#WARPS:6.000=0.250;\n");
        let song = crate::parse_ssc(&format!(
            "#VERSION:0.83;\n{head}#NOTEDATA:;\n#STEPSTYPE:dance-single;\n\
             #DIFFICULTY:Edit;\n#METER:12;\n#NOTES:\n{GRID};\n"
        ))
        .unwrap();
        let c = &song.charts[0];
        let text = steps_text(&c.steps_type, &c.notes, song.timing.segments());
        assert!(text.contains("\nF 576 1000\n") || text.contains("\nW 288 250\n"));
        let back = HashedChart::parse(&text).unwrap();
        assert_eq!(back.notes, c.notes);
        for n in &c.notes {
            let (a, b) = (
                song.timing.time_at_row(n.row),
                back.timing.time_at_row(n.row),
            );
            assert!((a - 0.1 - b).abs() < 1e-4, "{a} {b}");
        }
        for bad in [
            "",
            "x",
            "dance-single\n1 0 9\n",
            "dance-single\n1 5 0\n1 0 0\n",
        ] {
            assert_eq!(HashedChart::parse(bad), None, "{bad:?}");
        }
        assert_eq!(HashedChart::parse(&format!("{text}\n")), None);
    }

    /// Scores are stored under these: if this test fails, the change that
    /// broke it is wrong, not the test.
    #[test]
    fn pinned() {
        let h = of(&sm(HEAD, "Me", GRID));
        let text = "dance-single\nB 0 150000\nB 384 174999\nS 192 500\n\
            1 0 0\n1 48 1\n1 96 2\n1 144 3\n2 192 0 336\n4 192 3 336\nM 288 1\n\
            L 384 1\nF 432 2\n1 528 0\n1 528 3\n";
        assert_eq!(h.steps, format!("s1:{}", hex(&Sha256::digest(text))));
        assert_eq!(
            h.steps,
            "s1:36dab2b2e3f5793313408dbe7a1cca41c66ec9cf5f60cbb9a8b579ff37b6738e"
        );
        assert_eq!(h.groovestats, "5f62cd483b4e91ea");
        assert_eq!(h.offset, -0.1);
    }

    #[test]
    fn names_offset_and_how_it_was_saved_do_not_matter() {
        let a = of(&sm(HEAD, "Me", GRID));
        // Renamed, resynced, new artwork, CRLF, comments, finer rows.
        let head = "#TITLE:Other;\n#BANNER:new.png;\n#OFFSET:0.009;\n\
            #BPMS:0=150,8=174.999;\n#STOPS:4=0.5;\n";
        let grid = GRID.replacen("1000\n0000\n", "1000 // here\n0000\n", 1);
        let b = of(&sm(head, "You", &grid).replace('\n', "\r\n"));
        assert_eq!((&a.steps, &a.groovestats), (&b.steps, &b.groovestats));
        // As .ssc with six decimals, a BPM said twice and timing after the
        // end; and the same as the chart's own (split) timing.
        let timing = "#BPMS:0.000000=150.000000,\n4.000000=150.000000,\n8.000000=174.998993,\n\
            99.000000=60.000000;\n#STOPS:4.000000=0.500000,\n6.000000=0.000000;\n";
        let coarse = GRID.replacen(
            "1000\n0000\n0100\n0000\n0010\n0000\n0001\n0000\n",
            "1000\n0100\n0010\n0001\n",
            1,
        );
        for (song, own) in [(timing, ""), ("#BPMS:0=99;\n#STOPS:1=9;\n", timing)] {
            let ssc = format!(
                "#VERSION:0.83;\n{song}#NOTEDATA:;\n#STEPSTYPE:dance-single;\n\
                 #DIFFICULTY:Edit;\n#METER:12;\n{own}#NOTES:\n{coarse};\n"
            );
            assert_eq!(one(&ssc, SimfileFormat::Ssc).steps, a.steps);
        }
    }

    #[test]
    fn any_edit_of_the_steps_or_timing_matters() {
        let base = sm(HEAD, "Me", GRID);
        let a = of(&base).steps;
        for (from, to) in [
            ("0100\n0000\n0010", "0010\n0000\n0010"), // another arrow
            ("0M00", "0000"),                         // a mine less
            ("0M00\n3003", "3M00\n0003"),             // a shorter hold
            ("2004", "4004"),                         // a roll
            ("00F0", "0000"),                         // a fake less
            ("=150.000", "=150.001"),
            ("8.000=", "8.250="),
            ("=0.500", "=0.501"),
            ("4.000=0.5", "3.000=0.5"),
            ("#STOPS", "#DELAYS"),
            ("dance-single", "dance-double"),
        ] {
            let text = base.replacen(from, to, 1);
            assert_ne!(text, base, "{from}");
            assert_ne!(of(&text).steps, a, "{from} -> {to}");
        }
    }

    #[test]
    fn charts_keep_the_order_of_the_song() {
        let text = format!(
            "{}#NOTES:\n dance-double:\n :\n Easy:\n 3:\n :\n10000001;\n",
            sm(HEAD, "Me", GRID)
        );
        let song = crate::parse_sm(&text).unwrap();
        let hashes = chart_hashes(&text, SimfileFormat::Sm).unwrap();
        assert_eq!(hashes.len(), song.charts.len());
        assert_eq!(hashes[0], of(&sm(HEAD, "Me", GRID)));
        assert_ne!(hashes[0].steps, hashes[1].steps);
    }
}
