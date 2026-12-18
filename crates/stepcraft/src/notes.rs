//! Chart notes prepared for drawing, and per-frame note positions from the
//! song clock and the preset's speed mod.

use stepcraft_chart::{Note, NoteKind, TimingData};
use stepcraft_gameplay::{Judge, SpeedMod, TapJudgment};
use stepcraft_render::{HoldState, NoteView, Quant};

/// One chart note with its times precomputed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldNote {
    pub row: i32,
    pub column: u8,
    pub kind: NoteKind,
    pub beat: f64,
    pub time: f64,
    /// Tail beat/time (= head for notes without a tail).
    pub end_beat: f64,
    pub end_time: f64,
    pub quant: Quant,
}

/// Every drawable note of a chart (fakes and notes outside `columns` dropped),
/// in row order.
pub fn prepare(notes: &[Note], timing: &TimingData, columns: u8) -> Vec<FieldNote> {
    notes
        .iter()
        .filter(|n| n.column < columns && n.kind != NoteKind::Fake)
        .map(|n| {
            let beat = n.beat();
            let end_beat = n.end_beat().unwrap_or(beat);
            FieldNote {
                row: n.row,
                column: n.column,
                kind: n.kind,
                beat,
                time: timing.time_at_beat(beat),
                end_beat,
                end_time: timing.time_at_beat(end_beat),
                quant: Quant::from_beat(beat),
            }
        })
        .collect()
}

/// Where the notefield is and how fast it scrolls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scroll {
    pub speed: SpeedMod,
    /// Receptor centre y.
    pub receptor_y: f32,
    /// Pixels per beat at 1X (the arrow size, as in StepMania).
    pub px_per_beat: f32,
    /// Notes below this y are not drawn (and nothing later is).
    pub bottom: f32,
    /// Notes whose tail ends above this y are skipped.
    pub top: f32,
}

impl Scroll {
    fn y(&self, beat: f64, time: f64, now: &stepcraft_chart::SongPosition) -> f32 {
        self.receptor_y + (self.speed.scroll_offset(beat, time, now) as f32) * self.px_per_beat
    }
}

/// Fills `out` with the notes visible at `now` (a song position at the
/// visual-offset-corrected time). Judged steps disappear; held hold heads
/// stick to the receptor; dropped or missed holds turn grey.
pub fn visible_notes(
    notes: &[FieldNote],
    judge: &Judge,
    timing: &TimingData,
    time: f64,
    scroll: &Scroll,
    out: &mut Vec<NoteView>,
) {
    out.clear();
    let now = timing.position_at(time);
    for n in notes {
        let y = scroll.y(n.beat, n.time, &now);
        if y > scroll.bottom {
            break;
        }
        let tail_y = scroll.y(n.end_beat, n.end_time, &now);
        if y.max(tail_y) < scroll.top {
            continue;
        }
        let judged = judge.judgment_at(n.row, n.column);
        let kind = match n.kind {
            NoteKind::Tap | NoteKind::Lift => stepcraft_render::NoteKind::Tap,
            NoteKind::Hold => stepcraft_render::NoteKind::Hold,
            NoteKind::Roll => stepcraft_render::NoteKind::Roll,
            NoteKind::Mine => stepcraft_render::NoteKind::Mine,
            NoteKind::Fake => continue,
        };
        let mut view = NoteView {
            column: n.column,
            y,
            quant: n.quant,
            kind,
            hold_length: tail_y - y,
            hold_state: HoldState::Pending,
            alpha: 1.0,
        };
        match n.kind {
            NoteKind::Tap | NoteKind::Lift => {
                if matches!(judged, Some(j) if j != TapJudgment::Miss) {
                    continue;
                }
            }
            NoteKind::Mine => {
                if judge.is_resolved(n.row, n.column) && y < scroll.receptor_y {
                    // Passed or stepped on: gone once it crosses the receptor.
                    continue;
                }
            }
            NoteKind::Hold | NoteKind::Roll => match judged {
                Some(TapJudgment::Miss) => view.hold_state = HoldState::Dropped,
                Some(_) => {
                    let alive = judge.hold_life(n.row, n.column);
                    if time >= n.end_time {
                        if alive.is_some() {
                            continue; // completed
                        }
                        view.hold_state = HoldState::Dropped;
                    } else if alive.is_some() {
                        view.hold_state = HoldState::Held;
                        view.y = scroll.receptor_y.max(y.min(scroll.receptor_y));
                        view.hold_length = (tail_y - view.y).max(0.0);
                    } else {
                        view.hold_state = HoldState::Dropped;
                    }
                }
                None => {}
            },
            NoteKind::Fake => {}
        }
        out.push(view);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_chart::parse_sm;
    use stepcraft_gameplay::TimingWindows;

    const SM: &str = "#BPMS:0=120;#OFFSET:0;#NOTES:dance-single::Hard:5::\
        1000\n0100\n0000\n0000\n,\n2000\n0000\n3000\n0000\n;";

    fn setup() -> (Vec<FieldNote>, Judge, TimingData) {
        let song = parse_sm(SM).unwrap();
        let c = &song.charts[0];
        let t = c.timing(&song).clone();
        let notes = prepare(&c.notes, &t, 4);
        let judge = Judge::new(&c.notes, &t, 4, TimingWindows::default());
        (notes, judge, t)
    }

    fn scroll(speed: SpeedMod) -> Scroll {
        Scroll {
            speed,
            receptor_y: 100.0,
            px_per_beat: 64.0,
            bottom: 2000.0,
            top: -64.0,
        }
    }

    #[test]
    fn positions_follow_speed_mods() {
        let (notes, judge, t) = setup();
        assert_eq!(notes.len(), 3);
        assert!((notes[1].time - 0.5).abs() < 1e-9);
        assert_eq!(notes[2].end_beat, 6.0);
        let mut out = vec![];
        visible_notes(&notes, &judge, &t, 0.0, &scroll(SpeedMod::X(2.0)), &mut out);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].y, 100.0);
        assert_eq!(out[1].y, 100.0 + 2.0 * 64.0);
        assert_eq!(out[2].hold_length, 2.0 * 2.0 * 64.0);
        // C120 at 120 BPM equals 1X.
        visible_notes(
            &notes,
            &judge,
            &t,
            0.0,
            &scroll(SpeedMod::C(120.0)),
            &mut out,
        );
        assert!((out[1].y - (100.0 + 64.0)).abs() < 1e-3);
    }

    #[test]
    fn judged_taps_vanish_and_held_heads_stick() {
        let (notes, mut judge, t) = setup();
        judge.press(0, 0.0);
        judge.release(0, 0.05);
        judge.press(0, 2.0); // hold head at beat 4 = 2.0 s
        judge.update(2.5);
        let mut out = vec![];
        visible_notes(&notes, &judge, &t, 2.5, &scroll(SpeedMod::X(1.0)), &mut out);
        // Beat-1 tap was missed (never pressed) and has scrolled off the top.
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].hold_state, HoldState::Held);
        assert_eq!(out[0].y, 100.0);
        assert!((out[0].hold_length - 64.0).abs() < 1e-3);
    }
}
