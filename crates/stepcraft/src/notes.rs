//! Chart notes prepared for drawing, and per-frame note positions from the
//! song clock and the preset's speed mod.

use stepcraft_chart::{Note, NoteKind, TimingData};
use stepcraft_gameplay::mods::{ArrowEffects, Camera, Placement, ARROW};
use stepcraft_gameplay::{Judge, SpeedMod, TapJudgment};
use stepcraft_render::{HoldState, LaneView, NoteView, PathPoint, PathRange, Quant};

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

/// How a note already over looks while the song plays up to the pause again.
const REPLAY_ALPHA: f32 = 0.65;

/// Whether note `n` is only shown again during a rewind after a pause at
/// song time `until`: it was judged before the pause, or a change of chart
/// skipped it.
pub fn is_replayed(n: &FieldNote, judge: &Judge, until: f64) -> bool {
    match judge.is_open(n.row, n.column) {
        Some(open) => !open,
        None => n.time < until,
    }
}

/// Turns a note grey and see-through.
fn grey_out(v: &mut NoteView) {
    v.grey = true;
    v.hold_state = HoldState::Dropped;
    v.alpha *= REPLAY_ALPHA;
}

/// Fills `out` with the notes visible at `now` (a song position at the
/// visual-offset-corrected time). Judged steps disappear; held hold heads
/// stick to the receptor; dropped or missed holds turn grey. `replay`: the
/// song is on its way back to where it was paused, at this song time; steps
/// from before the pause go by in grey.
pub fn visible_notes(
    notes: &[FieldNote],
    judge: &Judge,
    timing: &TimingData,
    time: f64,
    scroll: &Scroll,
    replay: Option<f64>,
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
        let replayed = replay.is_some_and(|until| is_replayed(n, judge, until));
        if replayed && time >= n.end_time {
            continue;
        }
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
            dx: 0.0,
            zoom: 1.0,
            spin: 0.0,
            glow: 0.0,
            path: Default::default(),
            grey: false,
        };
        match n.kind {
            _ if replayed => grey_out(&mut view),
            // A hold under way at the pause, not back at its head yet.
            NoteKind::Hold | NoteKind::Roll if replay.is_some() && time < n.time => {}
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

/// Where a modded notefield sits on the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldGeom {
    /// Field centre x.
    pub center_x: f32,
    /// Standard (top) receptor row y.
    pub receptor_y: f32,
    /// Reverse (bottom) receptor row y.
    pub reverse_y: f32,
    /// Arrow size, canvas px.
    pub note_size: f32,
    /// Canvas size.
    pub canvas: [f32; 2],
}

impl FieldGeom {
    /// Canvas px per StepMania px.
    pub fn unit(&self) -> f32 {
        self.note_size / ARROW
    }

    /// Point the effects at this field (screen height and reverse distance
    /// in StepMania px), and return its camera.
    pub fn camera(&self, fx: &mut ArrowEffects) -> Camera {
        let u = self.unit();
        fx.screen_h = self.canvas[1] / u;
        fx.reverse_offset = (self.reverse_y - self.receptor_y) / u;
        let origin = [self.center_x, (self.receptor_y + self.reverse_y) * 0.5];
        Camera::new(fx, u, origin, self.canvas)
    }
}

/// Places receptors under the modifiers: fills each lane's position,
/// shift from `receptor_y`, size, spin and (Dark) opacity.
pub fn place_lanes(
    fx: &ArrowEffects,
    cam: &Camera,
    receptor_y: f32,
    dark: bool,
    lanes: &mut [LaneView],
) {
    for (c, lane) in lanes.iter_mut().enumerate() {
        let p = fx.receptor(c);
        let (pos, scale) = cam.project(&p);
        lane.x = pos[0];
        lane.dy = pos[1] - receptor_y;
        lane.zoom = scale * p.zoom;
        lane.spin = p.rotation.to_radians();
        lane.alpha = if dark { 0.0 } else { 1.0 };
    }
}

/// Most points along one bent hold body.
const MAX_PATH_POINTS: usize = 160;

/// [`visible_notes`] under modifier effects: every note is placed by
/// `fx` through `cam` (lanes already placed by [`place_lanes`]), and hold
/// bodies become paths in `paths`.
#[allow(clippy::too_many_arguments)]
pub fn visible_notes_fx(
    notes: &[FieldNote],
    judge: &Judge,
    timing: &TimingData,
    time: f64,
    speed: SpeedMod,
    fx: &ArrowEffects,
    cam: &Camera,
    lanes: &[LaneView],
    replay: Option<f64>,
    out: &mut Vec<NoteView>,
    paths: &mut Vec<PathPoint>,
) {
    out.clear();
    paths.clear();
    let now = timing.position_at(time);
    let raw = |beat: f64, t: f64| (speed.scroll_offset(beat, t, &now) as f32) * ARROW;
    let canvas_h = cam.eye * 2.0 * (22.5f32).to_radians().tan();
    let field = canvas_h / (cam.unit * cam.zoom.max(0.1));
    // Far enough ahead for anything that can reach the screen, and far
    // enough behind for notes that have passed (they keep moving).
    let ahead = fx.reach(field * 1.3);
    let behind = -field * 1.3;
    let margin = cam.unit * ARROW * 2.0;
    let on_screen = |y: f32| (-margin..=canvas_h + margin).contains(&y);
    for n in notes {
        let head = raw(n.beat, n.time);
        if head > ahead {
            break;
        }
        let tail = raw(n.end_beat, n.end_time);
        if head.max(tail) < behind {
            continue;
        }
        let judged = judge.judgment_at(n.row, n.column);
        let replayed = replay.is_some_and(|until| is_replayed(n, judge, until));
        if replayed && time >= n.end_time {
            continue;
        }
        let kind = match n.kind {
            NoteKind::Tap | NoteKind::Lift => stepcraft_render::NoteKind::Tap,
            NoteKind::Hold => stepcraft_render::NoteKind::Hold,
            NoteKind::Roll => stepcraft_render::NoteKind::Roll,
            NoteKind::Mine => stepcraft_render::NoteKind::Mine,
            NoteKind::Fake => continue,
        };
        let mut head_raw = head;
        let mut state = HoldState::Pending;
        match n.kind {
            _ if replayed => {}
            NoteKind::Hold | NoteKind::Roll if replay.is_some() && time < n.time => {}
            NoteKind::Tap | NoteKind::Lift => {
                if matches!(judged, Some(j) if j != TapJudgment::Miss) {
                    continue;
                }
            }
            NoteKind::Mine => {
                if judge.is_resolved(n.row, n.column) && head < 0.0 {
                    continue;
                }
            }
            NoteKind::Hold | NoteKind::Roll => match judged {
                Some(TapJudgment::Miss) => state = HoldState::Dropped,
                Some(_) => {
                    let alive = judge.hold_life(n.row, n.column);
                    if time >= n.end_time {
                        if alive.is_some() {
                            continue;
                        }
                        state = HoldState::Dropped;
                    } else if alive.is_some() {
                        state = HoldState::Held;
                        head_raw = head.max(0.0);
                    } else {
                        state = HoldState::Dropped;
                    }
                }
                None => {}
            },
            NoteKind::Fake => {}
        }
        let col = usize::from(n.column);
        let Some(lane) = lanes.get(col) else { continue };
        let is_hold = matches!(n.kind, NoteKind::Hold | NoteKind::Roll);
        let p: Placement = fx.note(col, head_raw, n.beat as f32, is_hold);
        let (pos, scale) = cam.project(&p);
        let mut path = PathRange::default();
        let mut hold_length = 0.0;
        let mut seen = on_screen(pos[1]);
        if is_hold && tail > head_raw {
            let start = paths.len();
            let span = tail - head_raw;
            let steps = ((span / 8.0).ceil() as usize).clamp(1, MAX_PATH_POINTS - 1);
            for i in 0..=steps {
                let r = head_raw + span * i as f32 / steps as f32;
                let b = fx.body(col, r);
                let (bp, bs) = cam.project(&b);
                seen |= on_screen(bp[1]);
                paths.push(PathPoint {
                    x: bp[0],
                    y: bp[1],
                    zoom: bs * b.zoom,
                    alpha: b.alpha,
                });
            }
            let last = paths[paths.len() - 1];
            hold_length = last.y - pos[1];
            path = PathRange {
                start: start as u32,
                len: (paths.len() - start) as u32,
            };
        }
        if !seen {
            if path.len > 0 {
                paths.truncate(path.start as usize);
            }
            continue;
        }
        let mut view = NoteView {
            column: n.column,
            y: pos[1],
            quant: n.quant,
            kind,
            hold_length,
            hold_state: state,
            alpha: p.alpha,
            dx: pos[0] - lane.x,
            zoom: scale * p.zoom,
            spin: p.rotation.to_radians(),
            glow: p.glow,
            path,
            grey: false,
        };
        if replayed {
            grey_out(&mut view);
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
        visible_notes(
            &notes,
            &judge,
            &t,
            0.0,
            &scroll(SpeedMod::X(2.0)),
            None,
            &mut out,
        );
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
            None,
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
        visible_notes(
            &notes,
            &judge,
            &t,
            2.5,
            &scroll(SpeedMod::X(1.0)),
            None,
            &mut out,
        );
        // Beat-1 tap was missed (never pressed) and has scrolled off the top.
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].hold_state, HoldState::Held);
        assert_eq!(out[0].y, 100.0);
        assert!((out[0].hold_length - 64.0).abs() < 1e-3);
    }

    #[test]
    fn a_rewind_shows_judged_steps_in_grey_and_an_open_hold_in_colour() {
        let (notes, mut judge, t) = setup();
        judge.press(0, 0.0);
        judge.release(0, 0.05);
        judge.press(0, 2.0);
        judge.update(2.5);
        judge.rewind(-0.5);
        let mut out = vec![];
        let speed = scroll(SpeedMod::X(1.0));
        visible_notes(&notes, &judge, &t, -0.5, &speed, Some(2.5), &mut out);
        assert_eq!(out.len(), 3);
        // The step that was hit comes by again, as does the missed one.
        for v in &out[..2] {
            assert_eq!((v.grey, v.alpha), (true, REPLAY_ALPHA));
        }
        // The hold comes up to the receptors like any other.
        assert!(!out[2].grey);
        assert_eq!(out[2].hold_state, HoldState::Pending);
        assert_eq!(out[2].y, 100.0 + 5.0 * 64.0);
        // Grey steps are gone once they have passed, the hold is on.
        visible_notes(&notes, &judge, &t, 2.2, &speed, Some(2.5), &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].hold_state, out[0].y), (HoldState::Held, 100.0));
    }

    #[test]
    fn reverse_puts_receptors_at_the_bottom_and_notes_above() {
        use stepcraft_gameplay::mods::{ArrowEffects, Modifiers, Scroll};
        let (notes, judge, t) = setup();
        let mods = Modifiers {
            scroll: Scroll::Reverse,
            ..Modifiers::default()
        };
        let mut fx = ArrowEffects::new(&mods, 4);
        fx.set_clock(0.0, 0.0);
        let geom = FieldGeom {
            center_x: 400.0,
            receptor_y: 100.0,
            reverse_y: 900.0,
            note_size: 64.0,
            canvas: [1920.0, 1080.0],
        };
        let cam = geom.camera(&mut fx);
        let mut lanes: Vec<LaneView> = (0..4)
            .map(|i| LaneView::new(0.0, stepcraft_render::dance_rotation(i)))
            .collect();
        place_lanes(&fx, &cam, 100.0, false, &mut lanes);
        assert!((lanes[0].dy - 800.0).abs() < 1e-3);
        assert!((lanes[0].x - (400.0 - 96.0)).abs() < 1e-3);
        let (mut out, mut paths) = (vec![], vec![]);
        visible_notes_fx(
            &notes,
            &judge,
            &t,
            0.0,
            SpeedMod::X(1.0),
            &fx,
            &cam,
            &lanes,
            None,
            &mut out,
            &mut paths,
        );
        assert_eq!(out.len(), 3);
        // The beat-1 tap is one beat above the bottom receptors.
        assert!((out[1].y - (900.0 - 64.0)).abs() < 1e-3);
        assert_eq!(out[1].dx, 0.0);
        // The hold's body runs upward along a path.
        assert!(out[2].path.len >= 2);
        assert!(out[2].hold_length < 0.0);
    }
}
