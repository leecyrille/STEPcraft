//! The busiest 15 seconds of the song about to be played, on a loop with its
//! music, while its speed is being set (Lee, Dec 26: "if you showed a dense
//! part of a stream from the song you are lining up to play, showed at the
//! speed you have set"). On the Modifiers screen and beside the pause card;
//! see docs/SPEC.md "Busiest part preview".
//!
//! The steps scroll by the player's own speed mod, note skin and modifiers,
//! and as many of them are in view as in the song itself.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use stepcraft_audio::{LoadHandle, PreviewConfig, Sound};
use stepcraft_chart::{Note, NoteKind, TimingData};
use stepcraft_config::mods::Hide;
use stepcraft_gameplay::mods::Modifiers;
use stepcraft_gameplay::SpeedMod;
use stepcraft_render::{Align, Color, Frame, Rect};

use crate::app::Ctx;
use crate::preview::{LoopSpec, ModPreview, Scratch, SIDE_ROOM, TOP_ROOM};
use crate::speed;
use crate::theme::{pal, player_color};
use crate::ui;

/// Song seconds in the loop, however fast it is played: every speed shows
/// the same steps.
const LOOP: f64 = 15.0;
/// Of those, the time before the first step.
const LEAD: f64 = 1.0;
/// After the end of a part that was asked for, so its last steps are seen.
const PART_TAIL: f64 = 0.3;
/// Steps after the loop's end that may already be in view.
const AHEAD: f64 = 10.0;
/// The music follows once the speed stays put this long (the steps change at
/// once).
const SETTLE: f64 = 0.15;
const FADE_IN: f64 = 0.08;
const FADE_OUT: f64 = 0.25;

/// Heights above and below the steps in a panel.
const HEAD: f32 = 58.0;
const FOOT: f32 = 44.0;
const PAD: f32 = 14.0;
/// Between two players' steps in one panel.
const GAP: f32 = 12.0;
/// Width of a one-player panel.
pub const PANEL_W: f32 = 440.0;

/// Whose steps to show, and how.
#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    /// 1-based.
    pub player: usize,
    /// Simfile chart index.
    pub chart: usize,
    pub speed: SpeedMod,
    pub mods: Modifiers,
    pub skin: String,
}

/// What to show. Anything different starts the loop over.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub lanes: Vec<Lane>,
    pub columns: u8,
    /// Song speed.
    pub rate: f64,
    pub music: Option<PathBuf>,
    /// This part (song time from, to) and not the busiest: the section
    /// being practiced.
    pub part: Option<(f64, f64)>,
}

struct Field {
    player: usize,
    skin: String,
    dark: bool,
    preview: ModPreview,
    /// Steps a second in the loop, at the speed it is played.
    pace: f64,
}

/// The loop's music at normal speed and at the speed last wanted.
#[derive(Default)]
struct Music {
    /// The file and part (song seconds) `normal` is or will be.
    of: Option<(PathBuf, f64, f64)>,
    loading: Option<LoadHandle>,
    normal: Option<Arc<Sound>>,
    stretching: Option<(f64, LoadHandle)>,
    stretched: Option<(f64, Arc<Sound>)>,
    playing: bool,
}

impl Music {
    /// Points it at another part; the same one keeps what is decoded.
    fn set(&mut self, ctx: &Ctx, of: Option<(PathBuf, f64, f64)>) {
        if self.of == of {
            return;
        }
        *self = Music {
            loading: of
                .as_ref()
                .map(|(p, from, length)| ctx.audio.load_clip(p, *from, *length)),
            of,
            playing: self.playing,
            ..Music::default()
        };
    }

    fn poll(&mut self) {
        if let Some(r) = self.loading.as_mut().and_then(LoadHandle::try_take) {
            self.loading = None;
            match r {
                Ok(s) => self.normal = Some(s),
                Err(e) => log::warn!("busiest part's music: {e}"),
            }
        }
        if let Some((rate, load)) = self.stretching.as_mut() {
            if let Some(r) = load.try_take() {
                self.stretched = r.ok().map(|s| (*rate, s));
                self.stretching = None;
            }
        }
    }

    /// The music at `rate`, once it is made.
    fn at(&mut self, rate: f64) -> Option<Arc<Sound>> {
        let normal = self.normal.as_ref()?;
        if speed::is_normal(rate) {
            return Some(Arc::clone(normal));
        }
        if let Some((r, s)) = &self.stretched {
            if *r == rate {
                return Some(Arc::clone(s));
            }
        }
        if self.stretching.as_ref().is_none_or(|(r, _)| *r != rate) {
            let load = stepcraft_audio::stretch_async(Arc::clone(normal), rate);
            self.stretching = Some((rate, load));
        }
        None
    }

    fn stop(&mut self, ctx: &Ctx, fade: f64) {
        if std::mem::take(&mut self.playing) {
            ctx.audio.stop_preview(fade);
        }
    }
}

/// The preview; empty until [`show`](Self::show)n.
#[derive(Default)]
pub struct Busiest {
    shown: Option<Shown>,
    fields: Vec<Field>,
    /// The loop: song time it starts at, and song seconds in it.
    part: (f64, f64),
    /// App time the loop started.
    since: f64,
    music: Music,
    scratch: RefCell<Scratch>,
}

impl Busiest {
    /// Shows `shown`, from the loop's start if it is anything new. `steps`
    /// gives the steps (modifiers applied) and timing of one of its lanes.
    pub fn show(
        &mut self,
        ctx: &Ctx,
        shown: Shown,
        steps: impl Fn(&Lane) -> Option<(Vec<Note>, TimingData)>,
    ) {
        if self.shown.as_ref() == Some(&shown) {
            return;
        }
        self.music.stop(ctx, 0.05);
        self.since = ctx.now;
        let charts: Vec<_> = shown
            .lanes
            .iter()
            .filter_map(|l| steps(l).map(|s| (l, s)))
            .collect();
        // One song, so one part for everyone: the busiest for all together.
        let mut rows: Vec<Row> = charts
            .iter()
            .flat_map(|(_, (notes, timing))| rows(notes, timing, shown.columns))
            .collect();
        rows.sort_by(|a, b| a.time.total_cmp(&b.time));
        let (first, from, length) = if let Some((a, b)) = shown.part {
            let from = (a - LEAD).max(0.0).min(a);
            (a, from, b - from + PART_TAIL)
        } else if let Some((first, last)) = busiest_rows(&rows, LOOP - LEAD) {
            let from = first - LEAD;
            // A song shorter than the loop.
            (first, from, (last - from + LEAD).min(LOOP))
        } else {
            self.fields.clear();
            self.shown = Some(shown);
            return;
        };
        self.part = (from, length);
        let inside = |t: f64| (first - 1e-6..from + length).contains(&t);
        self.fields = charts
            .into_iter()
            .map(|(lane, (mut notes, timing))| {
                let n = self::rows(&notes, &timing, shown.columns)
                    .iter()
                    .filter(|r| inside(r.time))
                    .count();
                notes.retain(|n| {
                    let t = timing.time_at_row(n.row);
                    t >= first - 1e-6 && t < from + length + AHEAD
                });
                Field {
                    player: lane.player,
                    skin: lane.skin.clone(),
                    dark: lane.mods.hide.contains(&Hide::Dark),
                    pace: n as f64 / (length - LEAD).max(1.0) * shown.rate,
                    preview: ModPreview::looping(
                        LoopSpec {
                            notes,
                            columns: shown.columns,
                            mods: lane.mods.clone(),
                            speed: lane.speed.for_song_at_rate(&timing, shown.rate),
                            timing,
                            from,
                            length,
                            rate: shown.rate,
                        },
                        ctx.now,
                    ),
                }
            })
            .collect();
        let of = shown.music.clone().map(|m| (m, from, length));
        self.music.set(ctx, of);
        self.shown = Some(shown);
    }

    /// Takes it away and fades its music out. What is decoded is kept.
    pub fn hide(&mut self, ctx: &Ctx) {
        if self.shown.take().is_some() {
            self.fields.clear();
            self.music.stop(ctx, 0.15);
        }
    }

    /// How many players' steps there are.
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Song time the loop is at; `None` while nothing is shown.
    pub fn position(&self, now: f64) -> Option<f64> {
        let rate = self.shown.as_ref().filter(|_| !self.is_empty())?.rate;
        let into = ((now - self.since) * rate).rem_euclid(self.part.1.max(0.001));
        Some(self.part.0 + into)
    }

    /// Every frame.
    pub fn update(&mut self, ctx: &Ctx) {
        for f in &mut self.fields {
            f.preview.update(ctx.now);
        }
        self.music.poll();
        let Some(rate) = self.shown.as_ref().map(|s| s.rate) else {
            return;
        };
        if self.fields.is_empty() || self.music.playing || ctx.now - self.since < SETTLE {
            return;
        }
        if let Some(sound) = self.music.at(rate) {
            self.play(ctx, sound, 0.0, rate);
        }
    }

    /// Every frame, for a loop with no music file of its own: plays its part
    /// of `song`, the whole song at the speed shown.
    pub fn play_along(&mut self, ctx: &Ctx, song: &Arc<Sound>) {
        let Some(rate) = self.shown.as_ref().map(|s| s.rate) else {
            return;
        };
        if self.music.playing || ctx.now - self.since < SETTLE {
            return;
        }
        self.play(ctx, Arc::clone(song), self.part.0 / rate, rate);
    }

    /// Plays the loop's music: `sound`, which has it `base` seconds in.
    fn play(&mut self, ctx: &Ctx, sound: Arc<Sound>, base: f64, rate: f64) {
        // Joins the steps where they are, corrected as the song is.
        let length = self.part.1 / rate;
        let offset = ctx.audio.output_latency()
            - ctx.audio.global_offset()
            - ctx.store.machine().audio.visual_offset_ms / 1000.0;
        let start = (ctx.now - self.since + offset).rem_euclid(length);
        ctx.audio.play_preview(
            sound,
            PreviewConfig {
                start: base + start,
                length: Some(length - start),
                fade_in: FADE_IN,
                fade_out: FADE_OUT,
                looping: true,
                loop_start: Some(base),
                volume: 1.0,
            },
        );
        self.music.playing = true;
    }

    /// Draws the panel for the lanes in `which`, centred in `area` and at
    /// most as tall. `ahead`: arrow heights in view past the receptors in
    /// the song itself.
    pub fn draw(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        area: Rect,
        which: std::ops::Range<usize>,
        ahead: f32,
    ) {
        let Some(fields) = self.fields.get(which).filter(|f| !f.is_empty()) else {
            return;
        };
        let Some(shown) = &self.shown else { return };
        let f = &ctx.fonts;
        let n = fields.len() as f32;
        let lanes = f32::from(shown.columns) + SIDE_ROOM;
        let fw = (area.w - PAD * 2.0 - GAP * (n - 1.0)) / n;
        let tall = TOP_ROOM + ahead;
        let fh = (fw / lanes * tall).min(area.h - HEAD - FOOT);
        // Smaller arrows in a low panel, so as much is in view.
        let inner = (fh / tall * lanes).min(fw);
        let h = HEAD + fh + FOOT;
        let r = Rect::new(area.x, area.y + (area.h - h) * 0.5, area.w, h);
        let fill = Color::rgba(0.0, 0.0, 0.0, 0.94);
        ui::card(frame, r, 16.0, fill, Color::hex(0x24242C), 0.0);
        ui::gradient_border(frame, r, 16.0, 1.5, &ui::ring_quiet());

        let cy = r.y + HEAD * 0.5;
        let (a, b) = shown
            .part
            .unwrap_or((self.part.0, self.part.0 + self.part.1));
        let when = format!("{} \u{2013} {}", clock(a), clock(b));
        let (tx, ty) = (r.x + PAD + 4.0, cy);
        let text = pal().text;
        ui::spaced(
            frame,
            f.xbold,
            if shown.part.is_some() {
                "YOUR SECTION"
            } else {
                "BUSIEST PART"
            },
            tx,
            ty,
            18.0,
            3.0,
            text,
            Align::Left,
        );
        let right = r.x + r.w - PAD - 4.0;
        ui::label(frame, f.semi, &when, right, cy, 18.0, text, Align::Right);

        let mut scratch = self.scratch.borrow_mut();
        for (i, fd) in fields.iter().enumerate() {
            let x = r.x + PAD + i as f32 * (fw + GAP);
            let b = Rect::new(x, r.y + HEAD, fw, fh);
            let pc = player_color(fd.player);
            frame.round_rect(b, 8.0, Color::hex(0x05050A));
            let field = Rect::new(b.x + (fw - inner) * 0.5, b.y, inner, fh);
            let skin = ctx.skins.resolve(&fd.skin);
            fd.preview
                .draw(frame, field, ctx.now, skin, pc, fd.dark, &mut scratch);
            frame.round_border(b, 8.0, 1.0, Color::hex(0x2A2A34));
            let cy = b.y + b.h + FOOT * 0.5;
            let pace = format!("{:.1} steps/s", fd.pace);
            ui::label(
                frame,
                f.bold,
                &pace,
                b.x + b.w - 4.0,
                cy,
                20.0,
                text,
                Align::Right,
            );
            // Whose it is, or how fast when there is only one.
            let (left, color) = if self.fields.len() > 1 {
                (format!("P{}", fd.player), pc)
            } else {
                (format!("{} speed", speed::label(shown.rate)), text)
            };
            ui::label(
                frame,
                f.bold,
                &left,
                b.x + 4.0,
                cy,
                20.0,
                color,
                Align::Left,
            );
        }
    }
}

/// Arrow heights past the receptors in view when a panel for `n` players
/// is as tall as `area`.
pub fn ahead_in(area: Rect, n: usize, columns: u8) -> f32 {
    let n = n as f32;
    let fw = (area.w - PAD * 2.0 - GAP * (n - 1.0)) / n;
    let lane = fw / (f32::from(columns) + SIDE_ROOM);
    (area.h - HEAD - FOOT) / lane - TOP_ROOM
}

/// "1:05".
pub(crate) fn clock(t: f64) -> String {
    let s = t.max(0.0).round() as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Steps at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Row {
    time: f64,
    arrows: u32,
}

/// The rows a player steps on, in time order.
fn rows(notes: &[Note], timing: &TimingData, columns: u8) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    let mut last = None;
    for n in notes {
        if n.column >= columns
            || matches!(n.kind, NoteKind::Mine | NoteKind::Fake)
            || !timing.is_judgable_row(n.row)
        {
            continue;
        }
        match out.last_mut() {
            Some(r) if last == Some(n.row) => r.arrows += 1,
            _ => out.push(Row {
                time: timing.time_at_row(n.row),
                arrows: 1,
            }),
        }
        last = Some(n.row);
    }
    out
}

/// The times a player steps at (a jump is one), in order.
pub(crate) fn step_times(notes: &[Note], timing: &TimingData, columns: u8) -> Vec<f64> {
    rows(notes, timing, columns)
        .iter()
        .map(|r| r.time)
        .collect()
}

/// The `secs` seconds with the most of `times` (in order): the first and last
/// of them.
pub(crate) fn busiest(times: &[f64], secs: f64) -> Option<(f64, f64)> {
    let rows: Vec<Row> = times.iter().map(|&time| Row { time, arrows: 1 }).collect();
    busiest_rows(&rows, secs)
}

/// The `secs` seconds with the most rows (`rows` in time order): the times of
/// the first and last one. Jumps only settle ties, then the earliest wins.
fn busiest_rows(rows: &[Row], secs: f64) -> Option<(f64, f64)> {
    let mut best: Option<((usize, u32), usize, usize)> = None;
    let (mut end, mut arrows) = (0, 0);
    for start in 0..rows.len() {
        while end < rows.len() && rows[end].time < rows[start].time + secs {
            arrows += rows[end].arrows;
            end += 1;
        }
        let score = (end - start, arrows);
        if best.is_none_or(|(b, _, _)| score > b) {
            best = Some((score, start, end - 1));
        }
        arrows -= rows[start].arrows;
    }
    best.map(|(_, a, b)| (rows[a].time, rows[b].time))
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_chart::{BeatValue, TimingSegments, ROWS_PER_BEAT};

    fn at(times: impl IntoIterator<Item = f64>) -> Vec<Row> {
        times
            .into_iter()
            .map(|time| Row { time, arrows: 1 })
            .collect()
    }

    #[test]
    fn finds_the_stream() {
        // A step a second for a minute, with 8 a second from 30 to 40 s.
        let mut t: Vec<f64> = (0..60).map(f64::from).collect();
        t.extend((0..80).map(|i| 30.01 + f64::from(i) / 8.0));
        t.sort_by(f64::total_cmp);
        let (a, b) = busiest_rows(&at(t), 14.0).unwrap();
        assert!(a <= 30.01 && b >= 39.8, "{a} {b}");
        assert!(b - a < 14.0);
    }

    #[test]
    fn jumps_settle_a_tie_and_short_songs_fit_whole() {
        let mut r = at((0..40).map(f64::from));
        assert_eq!(busiest_rows(&r, 14.0), Some((0.0, 13.0)));
        r[30].arrows = 2;
        assert_eq!(busiest_rows(&r, 14.0), Some((17.0, 30.0)));
        assert_eq!(busiest_rows(&r[..3], 14.0), Some((0.0, 2.0)));
        assert_eq!(busiest_rows(&[], 14.0), None);
    }

    #[test]
    fn rows_are_what_is_stepped_on() {
        let timing = TimingData::new(TimingSegments {
            bpms: vec![BeatValue::new(0.0, 60.0)],
            ..Default::default()
        });
        let note = |beat: i32, column, kind| Note {
            row: beat * ROWS_PER_BEAT,
            column,
            kind,
            end_row: None,
        };
        let notes = [
            note(1, 0, NoteKind::Tap),
            note(1, 3, NoteKind::Tap),
            note(2, 1, NoteKind::Mine),
            note(3, 2, NoteKind::Tap),
        ];
        let got = rows(&notes, &timing, 4);
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].arrows, got[1].arrows), (2, 1));
        assert!((got[1].time - got[0].time - 2.0).abs() < 1e-9);
    }

    /// Quick enough to work out each time (Lee: "is calculating the most
    /// dense part on the fly live easy?").
    #[test]
    fn a_long_stream_takes_no_time() {
        let r = at((0..20_000).map(|i| f64::from(i) * 0.05));
        let t = std::time::Instant::now();
        assert!(busiest_rows(&r, 14.0).is_some());
        assert!(t.elapsed().as_millis() < 50);
    }
}
