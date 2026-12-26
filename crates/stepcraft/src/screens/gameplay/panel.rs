//! The 1P stats panel beside the arrows (Lee, Dec 24: "OK build 7B"; docs/
//! SPEC.md "In-game HUD"): judgment counts on the left, and the song's
//! timing, life and combos on the right as one connected block sharing one
//! time scale, so a miss line runs down through what it cost.

use stepcraft_gameplay::{TapJudgment, TimingWindows};
use stepcraft_render::{Align, Color, Frame, Rect};

use super::{money, windows_from, GameplayScreen, Player, BAR, LIFE_SAMPLE};
use crate::app::Ctx;
use crate::playlog::StepLog;
use crate::theme::{self, judgment_color, pal, player_color, H, W};
use crate::ui;

/// The panel's left and right edges.
const X0: f32 = 800.0;
const X1: f32 = W - 48.0;
/// Width of the judgment counts; the graphs take the rest.
const STEPS_W: f32 = 284.0;
/// The connected block, and its caption strips.
const TOP: f32 = 240.0;
const BLOCK_H: f32 = 664.0;
const STRIP: f32 = 30.0;
/// Heights of the three graphs under their strips.
const TIMING_H: f32 = 390.0;
const LIFE_H: f32 = 130.0;
const COMBO_H: f32 = BLOCK_H - 3.0 * STRIP - TIMING_H - LIFE_H;
/// The row of numbers along the bottom.
const FOOT_Y: f32 = 924.0;
const FOOT_H: f32 = 112.0;
/// How dark the panel is: the numbers sit straight on it.
pub(super) const SHADE: f32 = 0.62;
/// Letter size of "6 MS LATE".
const VERDICT_PX: f32 = 66.0;

/// The six judgments, best first.
pub(super) const JUDGMENTS: [TapJudgment; 6] = [
    TapJudgment::Marvelous,
    TapJudgment::Perfect,
    TapJudgment::Great,
    TapJudgment::Good,
    TapJudgment::Boo,
    TapJudgment::Miss,
];

/// Where each timing window ends in the timing graph, as a share of half its
/// height: the good windows get most of the room, as most steps land there.
const BANDS: [f32; 6] = [0.0, 0.358, 0.695, 0.853, 0.937, 1.0];

/// One unbroken run of steps, for the combo strip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::screens) struct ComboRun {
    /// Song time of its first and last row.
    pub start: f64,
    pub end: f64,
    pub count: u32,
}

/// Adds a judged row to the runs. `open` says whether the last run is still
/// going; returns whether one is now.
pub(super) fn count_row(
    runs: &mut Vec<ComboRun>,
    open: bool,
    time: f64,
    judgment: TapJudgment,
    notes: u32,
) -> bool {
    if !judgment.at_least(TapJudgment::Great) {
        return false;
    }
    match runs.last_mut().filter(|_| open) {
        Some(r) => {
            r.end = time;
            r.count += notes;
        }
        None => runs.push(ComboRun {
            start: time,
            end: time,
            count: notes,
        }),
    }
    true
}

/// Steps and runs with song time `from` as their 0.
fn moved(events: &[StepLog], runs: &[ComboRun], from: f64) -> (Vec<StepLog>, Vec<ComboRun>) {
    let mut events = events.to_vec();
    for e in &mut events {
        e.t -= from as f32;
    }
    let runs = runs.iter().map(|r| ComboRun {
        start: r.start - from,
        end: r.end - from,
        ..*r
    });
    (events, runs.collect())
}

/// What happened in one slice of the song.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Slice {
    /// Furthest early and late a step landed, ms.
    early: Option<f32>,
    late: Option<f32>,
    /// Sum and number of the offsets of steps judged Great or better.
    sum: f32,
    hits: f32,
    /// Sum of the steps' worth (Marvelous 1, Perfect 2/3, Great 1/3) and
    /// how many there were.
    worth: f32,
    steps: f32,
}

/// The song so far in `n` slices, and the times of its misses.
fn slices(events: &[StepLog], end: f64, n: usize) -> (Vec<Slice>, Vec<f32>) {
    let mut out = vec![Slice::default(); n];
    let mut misses: Vec<f32> = Vec::new();
    for e in events {
        let worth = match e.k {
            "W1" => 1.0,
            "W2" => 2.0 / 3.0,
            "W3" => 1.0 / 3.0,
            "W4" | "W5" => 0.0,
            "Miss" => {
                if misses.last() != Some(&e.t) {
                    misses.push(e.t);
                }
                0.0
            }
            _ => continue,
        };
        let at = f64::from(e.t) / end.max(0.001) * n as f64;
        let Some(s) = out.get_mut((at.max(0.0) as usize).min(n.saturating_sub(1))) else {
            continue;
        };
        s.worth += worth;
        s.steps += 1.0;
        let Some(o) = e.o else { continue };
        let side = if o < 0.0 { &mut s.early } else { &mut s.late };
        *side = Some(side.unwrap_or(0.0).max(o.abs()));
        if worth > 0.0 {
            s.sum += o;
            s.hits += 1.0;
        }
    }
    (out, misses)
}

/// The average offset around each slice (a bell curve about 4 slices wide),
/// from the first slice with a step in it to the last: (slice, ms).
fn drift(s: &[Slice]) -> Vec<(usize, f32)> {
    const REACH: usize = 12;
    let hit = |s: &Slice| s.hits > 0.0;
    let (Some(first), Some(last)) = (s.iter().position(hit), s.iter().rposition(hit)) else {
        return Vec::new();
    };
    let mut out: Vec<(usize, f32)> = Vec::with_capacity(last + 1 - first);
    for i in first..=last {
        let (mut sum, mut weight) = (0.0, 0.0);
        let from = i.saturating_sub(REACH);
        for (k, near) in s.iter().enumerate().take(last + 1).skip(from) {
            if k > i + REACH {
                break;
            }
            let d = (k as f32 - i as f32) / 4.0;
            let w = (-0.5 * d * d).exp();
            sum += w * near.sum;
            weight += w * near.hits;
        }
        // Nothing near: a break in the chart, so the line stays level.
        let v = if weight > 0.01 {
            sum / weight
        } else {
            out.last().map_or(0.0, |l| l.1)
        };
        out.push((i, v));
    }
    out
}

/// How well the steps were going at each slice, 0-1: about the last 25 count,
/// the newest most, and it starts at a fair 0.85.
fn form(s: &[Slice]) -> Vec<f32> {
    let (mut worth, mut steps) = (0.85 * 10.0, 10.0);
    s.iter()
        .map(|s| {
            // A break in the chart keeps the form as it was.
            if s.steps > 0.0 {
                let keep = 0.96_f32.powf(s.steps);
                worth = worth * keep + s.worth;
                steps = steps * keep + s.steps;
            }
            worth / steps
        })
        .collect()
}

/// The life graph's colour for [`form`]: red at 60%, yellow at 75%, green
/// from 90%.
fn form_color(v: f32) -> Color {
    let (red, yellow, green) = (
        Color::rgb(1.0, 0.27, 0.27),
        Color::rgb(1.0, 0.78, 0.2),
        Color::rgb(0.24, 0.86, 0.43),
    );
    if v < 0.75 {
        red.lerp(yellow, ((v - 0.6) / 0.15).clamp(0.0, 1.0))
    } else {
        yellow.lerp(green, ((v - 0.75) / 0.15).clamp(0.0, 1.0))
    }
}

/// How far from the beat line `ms` off is drawn, as a share of half the
/// graph's height.
fn reach(ms: f32, edges: &[f32; 6]) -> f32 {
    for k in 0..5 {
        if ms <= edges[k + 1] {
            let span = (edges[k + 1] - edges[k]).max(0.001);
            let t = ((ms - edges[k]) / span).clamp(0.0, 1.0);
            return BANDS[k] + (BANDS[k + 1] - BANDS[k]) * t;
        }
    }
    1.0
}

/// Where the timing windows end, in milliseconds.
pub(super) fn window_edges(w: &TimingWindows) -> [f32; 6] {
    [0.0, w.marvelous, w.perfect, w.great, w.good, w.boo].map(|s| (s * 1000.0) as f32)
}

/// "6 MS LATE" for the average of `offsets` (ms, negative = early).
fn verdict(offsets: &[f32]) -> Option<String> {
    if offsets.is_empty() {
        return None;
    }
    let mean = offsets.iter().sum::<f32>() / offsets.len() as f32;
    let ms = mean.round() as i32;
    Some(match ms {
        0 => "ON TIME".into(),
        1.. => format!("{ms} MS LATE"),
        _ => format!("{} MS EARLY", -ms),
    })
}

/// Get the verdict's letters ready while the song loads.
pub(super) fn warm(frame: &mut Frame<'_>, font: stepcraft_render::FontId) {
    let white = Color::WHITE;
    ui::Neon::new(VERDICT_PX, white, white).warm(frame, font, "0123456789 MSLATERYONI");
}

/// White at `a`: the rows' and strips' backgrounds.
pub(super) fn tint(a: f32) -> Color {
    pal().text.with_alpha(a)
}

/// Rows and cells take turns, so they read as one table.
pub(super) fn stripe(k: usize) -> Color {
    tint(if k.is_multiple_of(2) { 0.10 } else { 0.06 })
}

/// A small letter-spaced caption.
fn cap(frame: &mut Frame<'_>, ctx: &Ctx, s: &str, x: f32, cy: f32, px: f32, dim: bool) {
    let color = if dim {
        pal().text.with_alpha(0.86)
    } else {
        pal().text
    };
    let spacing = px * 0.13;
    ui::spaced(
        frame,
        ctx.fonts.bold,
        s,
        x,
        cy,
        px,
        spacing,
        color,
        Align::Left,
    );
}

/// Captioned numbers side by side, ending at the panel's right edge.
/// Returns where they start.
fn numbers(
    frame: &mut Frame<'_>,
    ctx: &Ctx,
    items: &[(&str, String, Color)],
    top: f32,
    px: f32,
) -> f32 {
    let f = &ctx.fonts;
    let mut right = X1;
    for (label, value, color) in items.iter().rev() {
        let cw = ui::spaced(
            frame,
            f.bold,
            label,
            right,
            top,
            15.0,
            2.0,
            pal().text.with_alpha(0.86),
            Align::Right,
        );
        let cy = top + 16.0 + px * 0.5;
        ui::label(frame, f.heavy, value, right, cy, px, *color, Align::Right);
        right -= cw.max(frame.measure_text(f.heavy, value, px)[0]) + 30.0;
    }
    right
}

/// What the graphs show: one player's song so far.
pub(in crate::screens) struct Graphs<'a> {
    pub events: &'a [StepLog],
    pub runs: &'a [ComboRun],
    /// Life (0-1) at each song time, oldest first.
    pub life: &'a [(f64, f32)],
    /// Song time the graphs end at.
    pub end: f64,
    pub edges: [f32; 6],
    /// Song time life ran out (Results).
    pub fail: Option<f64>,
    pub color: Color,
}

/// Where the graphs go: three captioned strips with a graph under each.
pub(in crate::screens) struct Plot {
    pub x0: f32,
    pub x1: f32,
    pub top: f32,
    pub strip: f32,
    pub timing_h: f32,
    pub life_h: f32,
    /// 0: no combos.
    pub combo_h: f32,
}

impl Graphs<'_> {
    /// Timing, life and combos, one above the other on the same time scale.
    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>, p: &Plot) {
        let f = &ctx.fonts;
        let pc = self.color;
        let (x0, x1, strip) = (p.x0, p.x1, p.strip);
        // Edges sit on whole screen pixels, so the bars stay crisp and even
        // at any resolution.
        let scale = frame.screen_scale().max(0.1);
        let snap = |v: f32| (v * scale).round() / scale;
        let hair = snap(2.0).max(1.0 / scale);
        let slice_w = snap(6.0).max(1.0 / scale);
        let gap = snap(1.0).max(1.0 / scale);
        let n = ((x1 - x0) / slice_w).floor().max(1.0) as usize;
        let w = n as f32 * slice_w;
        let end = self.end.max(0.001);
        let x_of = |t: f64| x0 + w * (t / end).clamp(0.0, 1.0) as f32;

        let timing = Rect::new(x0, p.top + strip, w, p.timing_h);
        let life = Rect::new(x0, timing.y + p.timing_h + strip, w, p.life_h);
        let combo = Rect::new(x0, life.y + p.life_h + strip, w, p.combo_h);
        // Small graphs (2P Results) have no room for combos or the captions
        // inside them.
        let small = p.timing_h < 150.0;
        let captions = [(timing, "TIMING"), (life, "LIFE"), (combo, "COMBO")];
        let shown = if p.combo_h > 0.0 { 3 } else { 2 };
        for (r, name) in captions.into_iter().take(shown) {
            let y = r.y - strip;
            frame.rect(Rect::new(x0, y, x1 - x0, strip), tint(0.10));
            cap(
                frame,
                ctx,
                name,
                x0 + 12.0,
                y + strip * 0.5,
                (strip * 0.54).round(),
                false,
            );
        }

        let (song, misses) = slices(self.events, end, n);

        // Timing: how far early (up) and late (down) the steps of each slice
        // went, coloured by timing window.
        let edges = self.edges;
        let mid = snap(timing.y + timing.h * 0.5);
        let half = timing.h * 0.5;
        for (i, s) in song.iter().enumerate() {
            let x = x0 + i as f32 * slice_w;
            for (far, up) in [(s.early, true), (s.late, false)] {
                let Some(far) = far else { continue };
                let far = reach(far, &edges);
                for (k, j) in JUDGMENTS.iter().take(5).enumerate() {
                    if far <= BANDS[k] {
                        break;
                    }
                    let (a, b) = (
                        snap(BANDS[k] * half),
                        snap(BANDS[k + 1].min(far) * half).max(hair),
                    );
                    let y = if up { mid - b } else { mid + a };
                    let bar = Rect::new(x, y, slice_w - gap, b - a);
                    frame.rect(bar, judgment_color(*j).with_alpha(0.8));
                }
            }
        }
        frame.rect(Rect::new(x0, mid - hair * 0.5, x1 - x0, hair), tint(0.8));

        // Life, coloured by how well the steps were going.
        let form = form(&song);
        let color_at = |x: f32| {
            let at = ((x - x0) / slice_w - 0.5).max(0.0);
            let k = (at as usize).min(form.len() - 1);
            let next = (k + 1).min(form.len() - 1);
            form_color(form[k] + (form[next] - form[k]) * at.fract())
        };
        let y_of = |v: f32| life.y + life.h - 2.0 - v.clamp(0.0, 1.0) * (life.h - 6.0);
        let pts: Vec<[f32; 2]> = self
            .life
            .iter()
            .map(|(t, v)| [x_of(*t), y_of(*v)])
            .collect();
        let floor = life.y + life.h;
        let step = 2.0_f32;
        let mut k = 0;
        if let (Some(first), Some(last)) = (pts.first().copied(), pts.last().copied()) {
            let mut x = first[0];
            while x < last[0] {
                let cw = step.min(last[0] - x);
                let cx = x + cw * 0.5;
                while k + 2 < pts.len() && pts[k + 1][0] < cx {
                    k += 1;
                }
                let (a, b) = (pts[k], pts[(k + 1).min(pts.len() - 1)]);
                let t = ((cx - a[0]) / (b[0] - a[0]).max(0.001)).clamp(0.0, 1.0);
                let y = a[1] + (b[1] - a[1]) * t;
                frame.rect(
                    Rect::new(x, y, cw, floor - y),
                    color_at(cx).with_alpha(0.42),
                );
                x += step;
            }
            // Darker towards the floor.
            let bands = 13;
            let bh = life.h / bands as f32;
            for b in 0..bands {
                let y = life.y + b as f32 * bh;
                let a = 0.55 * (b as f32 + 0.5) / bands as f32;
                let r = Rect::new(first[0], y, last[0] - first[0], bh);
                frame.rect(r, Color::BLACK.with_alpha(a));
            }
        }
        for seg in pts.windows(2) {
            let c = color_at((seg[0][0] + seg[1][0]) * 0.5);
            ui::polyline(frame, seg, if small { 3.0 } else { 4.0 }, c);
        }
        for y in [life.y, floor - hair] {
            frame.rect(Rect::new(x0, y, x1 - x0, hair), tint(0.35));
        }

        // Misses: thin red lines down through timing and life.
        let red = judgment_color(TapJudgment::Miss);
        for t in misses {
            let x = snap(x_of(f64::from(t)));
            for r in [timing, life] {
                frame.rect(Rect::new(x, r.y, hair, r.h), red);
            }
        }

        // Where life ran out, and greyed from there on.
        if let Some(t) = self.fail {
            let x = snap(x_of(t));
            for r in [timing, life] {
                frame.rect(
                    Rect::new(x, r.y, x1 - x, r.h),
                    Color::hex(0x8C8C99).with_alpha(0.28),
                );
                frame.rect(Rect::new(x, r.y, hair * 1.5, r.h), Color::hex(0xFF3B3B));
            }
        }

        // The average, over it all, with a dark edge.
        let line: Vec<[f32; 2]> = drift(&song)
            .iter()
            .map(|(i, ms)| {
                let d = reach(ms.abs(), &edges) * half * ms.signum();
                [x0 + (*i as f32 + 0.5) * slice_w, mid + d]
            })
            .collect();
        let thin = if small { 2.0 } else { 3.0 };
        ui::polyline(frame, &line, thin * 2.0, Color::rgb(0.03, 0.03, 0.045));
        ui::polyline(frame, &line, thin, pc);
        let (inset, px) = if small { (11.0, 12.0) } else { (19.0, 17.0) };
        for (s, cy, px) in [
            ("EARLY", timing.y + inset, px),
            ("LATE", timing.y + timing.h - inset, px),
            ("ON THE BEAT", mid - 15.0, 14.0),
        ]
        .into_iter()
        .take(if small { 2 } else { 3 })
        {
            // Outlined: the bars get here at the end of the song.
            ui::outlined(
                frame,
                f.xbold,
                s,
                x1 - 8.0,
                cy,
                px,
                1.5,
                pal().text,
                2.5,
                None,
                Align::Right,
            );
        }

        if p.combo_h <= 0.0 {
            return;
        }
        // Combos: a bar as long as each lasted, brighter the longer.
        frame.rect(Rect::new(x0, combo.y, x1 - x0, combo.h), tint(0.07));
        for r in self.runs {
            let a = snap(x_of(r.start));
            let b = snap(x_of(r.end)).max(a + hair);
            let bar = Rect::new(a, combo.y, (b - a - gap).max(gap), combo.h);
            let strength = (0.34 + 0.5 * r.count as f32 / 100.0).min(0.84);
            frame.rect(bar, pc.with_alpha(strength));
            let text = r.count.to_string();
            let tw = frame.measure_text(f.heavy, &text, 20.0)[0];
            if tw + 12.0 < bar.w {
                let [cx, cy] = bar.center();
                ui::label(
                    frame,
                    f.heavy,
                    &text,
                    cx,
                    cy,
                    20.0,
                    pal().text,
                    Align::Center,
                );
            }
        }
    }
}

impl GameplayScreen {
    /// 1P: everything right of the field.
    pub(super) fn draw_solo_panel(&self, ctx: &Ctx, frame: &mut Frame<'_>, pl: &Player) {
        // Fades in from the field to an even dark.
        for k in 0..12 {
            let x = X0 - 48.0 + k as f32 * 4.0;
            let a = SHADE * (k as f32 + 0.5) / 12.0;
            frame.rect(Rect::new(x, BAR, 4.0, H - BAR), Color::BLACK.with_alpha(a));
        }
        frame.rect(
            Rect::new(X0, BAR, W - X0, H - BAR),
            Color::BLACK.with_alpha(SHADE),
        );
        self.panel_header(ctx, frame, pl);
        self.panel_steps(ctx, frame, pl);
        self.panel_graphs(ctx, frame, pl);
        self.panel_foot(ctx, frame, pl);
    }

    /// The song and its ratings, then the player and how they are doing.
    fn panel_header(&self, ctx: &Ctx, frame: &mut Frame<'_>, pl: &Player) {
        let f = &ctx.fonts;
        let pc = player_color(1);
        let pink = pc.lerp(Color::WHITE, 0.3);
        let s = &self.meta.summary;

        // Logo.
        let br = Rect::new(X0, 56.0, 270.0, 83.0);
        frame.rect(br, self.meta.row_color.map_or(pal().card, theme::rgb8));
        match self.banner {
            Some((t, size)) => ui::banner_sprite(frame, t, size, br, 1.0, false),
            None => {
                let t = theme::fit_text(frame, f.heavy, &s.title, 24.0, br.w - 24.0);
                let fg = self.meta.text_color.map_or(pal().text, theme::rgb8);
                let [cx, cy] = br.center();
                ui::label(frame, f.heavy, &t, cx, cy, 24.0, fg, Align::Center);
            }
        }

        // Difficulty, CALCULATED (STEPcraft's rating at this music rate)
        // and, dimmer, OFFICIAL (the pack's meter).
        let calculated = pl.calculated.map_or("\u{2014}".into(), |r| {
            format!("{:.1}", crate::skill::at_rate((r, r, r), self.music_rate).0)
        });
        let left = numbers(
            frame,
            ctx,
            &[
                ("CALCULATED", calculated, pal().text),
                ("OFFICIAL", pl.chart.meter.to_string(), pal().muted),
            ],
            68.0,
            44.0,
        );
        let diff = pl.chart.difficulty.as_str().to_uppercase();
        let dw = ui::spaced(
            frame,
            f.heavy,
            &diff,
            left,
            110.0,
            30.0,
            1.8,
            pink,
            Align::Right,
        );

        // Title, artist, BPM.
        let tx = br.x + br.w + 24.0;
        let room = (left - dw - 24.0 - tx).max(60.0);
        // A long title gets smaller before it gets cut.
        let wide = frame.measure_text(f.bold, &s.title, 36.0)[0];
        let px = (36.0 * room / wide.max(1.0)).clamp(24.0, 36.0);
        let title = theme::fit_text(frame, f.bold, &s.title, px, room);
        ui::label(frame, f.bold, &title, tx, 83.0, px, pal().text, Align::Left);
        let bpm = format!(" \u{b7} {} BPM", self.meta.bpm_label_at(self.music_rate));
        let bpm_w = frame.measure_text(f.semi, &bpm, 20.0)[0];
        let artist = theme::fit_text(frame, f.semi, &s.artist, 20.0, (room - bpm_w).max(40.0));
        ui::label(
            frame,
            f.semi,
            &format!("{artist}{bpm}"),
            tx,
            118.0,
            20.0,
            pal().text.with_alpha(0.86),
            Align::Left,
        );

        // Name and speed.
        let speed = pl.preset.speed_mod.to_string();
        let sw = frame.measure_text(f.heading, &speed, 34.0)[0];
        let room = (STEPS_W - sw - 28.0).max(60.0);
        let name = theme::fit_text(frame, f.bold, &pl.preset.name, 34.0, room);
        ui::label(
            frame,
            f.bold,
            &name,
            X0,
            187.0,
            34.0,
            pal().text,
            Align::Left,
        );
        let x = X0 + frame.measure_text(f.bold, &name, 34.0)[0] + 16.0;
        ui::label(frame, f.heading, &speed, x, 187.0, 34.0, pink, Align::Left);

        // Early or late on average.
        if let Some(text) = verdict(&pl.offsets_ms) {
            let x = X0 + STEPS_W + 12.0;
            let w = frame.measure_text(f.heavy, &text, VERDICT_PX)[0];
            ui::Neon::new(VERDICT_PX, pal().text, pc).draw(
                frame,
                f.heavy,
                &text,
                [x + w * 0.5, 187.0],
            );
        }

        // The profile's learned skill and the result expected of it here
        // (neither in traditional mode).
        if let Some(skill) = &pl.skill_before {
            let expected = pl.expected(self.music_rate);
            let expected = expected.map_or("\u{2014}".into(), |e| format!("{e:.0}%"));
            let items = [
                ("SKILL", format!("{:.1}", skill.overall), pal().text),
                ("EXPECTED", expected, pal().text),
            ];
            numbers(frame, ctx, &items, 170.0, 36.0);
        }
    }

    /// The judgment counts: each row filled as far as its share of the steps.
    fn panel_steps(&self, ctx: &Ctx, frame: &mut Frame<'_>, pl: &Player) {
        let f = &ctx.fonts;
        frame.rect(Rect::new(X0, TOP, STEPS_W, STRIP), tint(0.10));
        cap(
            frame,
            ctx,
            "STEPS",
            X0 + 12.0,
            TOP + STRIP * 0.5,
            16.0,
            false,
        );
        let c = pl.session.score.counts();
        let counts = [c.marvelous, c.perfect, c.great, c.good, c.boo, c.miss];
        let steps: u32 = counts.iter().sum();
        let h = (BLOCK_H - STRIP) / 6.0;
        for (k, (j, n)) in JUDGMENTS.into_iter().zip(counts).enumerate() {
            let y = (TOP + STRIP + k as f32 * h).round();
            let bottom = (TOP + STRIP + (k + 1) as f32 * h).round();
            let r = Rect::new(X0, y, STEPS_W, bottom - y);
            let color = judgment_color(j);
            frame.rect(r, stripe(k));
            let share = if steps == 0 {
                0.0
            } else {
                n as f32 / steps as f32
            };
            if n > 0 {
                // A soft fill, so the text reads the same on and off it.
                let w = (r.w * share).round().max(3.0);
                frame.rect(Rect::new(r.x, r.y, w, r.h), color.with_alpha(0.42));
            }
            let cy = r.y + r.h * 0.5;
            let text = n.to_string();
            let wide = frame.measure_text(f.heavy, &text, 34.0)[0];
            let px = 34.0 * (70.0 / wide.max(1.0)).min(1.0);
            ui::label(
                frame,
                f.heavy,
                &text,
                r.x + 12.0,
                cy,
                px,
                color,
                Align::Left,
            );
            let name = j.label().to_uppercase();
            ui::label(
                frame,
                f.xbold,
                &name,
                r.x + 87.0,
                cy,
                17.0,
                color,
                Align::Left,
            );
            let share = if steps == 0 {
                "\u{2013}".to_string()
            } else {
                format!("{:.1}%", 100.0 * share)
            };
            ui::label(
                frame,
                f.bold,
                &share,
                r.x + r.w - 10.0,
                cy,
                18.0,
                pal().text,
                Align::Right,
            );
        }
    }

    /// Timing, life and combos, beside the counts.
    fn panel_graphs(&self, ctx: &Ctx, frame: &mut Frame<'_>, pl: &Player) {
        let x0 = X0 + STEPS_W;
        let windows = windows_from(&ctx.store.settings().gameplay.judge_windows);
        let mut life: Vec<(f64, f32)> = pl
            .life_trace
            .iter()
            .enumerate()
            .map(|(k, v)| (k as f64 * LIFE_SAMPLE, *v))
            .collect();
        // A practiced section has the whole width.
        let from = self.graphs_from();
        let (events, runs);
        let (events, runs) = if from == 0.0 {
            (&pl.events, &pl.runs)
        } else {
            (events, runs) = moved(&pl.events, &pl.runs, from);
            (&events, &runs)
        };
        let now = self.reached() - from;
        if now > 0.0 {
            life.retain(|p| p.0 < now);
            life.push((now, pl.session.life.life() as f32));
        }
        let graphs = Graphs {
            events,
            runs,
            life: &life,
            end: self.last_time - from,
            edges: window_edges(&windows),
            fail: None,
            color: player_color(1),
        };
        let plot = Plot {
            x0,
            x1: X1,
            top: TOP,
            strip: STRIP,
            timing_h: TIMING_H,
            life_h: LIFE_H,
            combo_h: COMBO_H,
        };
        graphs.draw(ctx, frame, &plot);
        frame.rect(Rect::new(x0, TOP, 1.0, BLOCK_H), tint(0.3));
    }

    /// The numbers along the bottom.
    fn panel_foot(&self, ctx: &Ctx, frame: &mut Frame<'_>, pl: &Player) {
        let sc = &pl.session.score;
        let c = sc.counts();
        let best = pl.best.map_or("\u{2014}".into(), |b| format!("{b:.2}%"));
        let holds = c.held + c.let_go + c.missed_hold;
        let mut cells = vec![
            ("YOUR BEST", best, 190.0),
            (
                "STRICT SCORE (EX)",
                format!("{:.2}%", sc.ex_percent() * 100.0),
                232.0,
            ),
            ("MAX COMBO", sc.max_combo().to_string(), 170.0),
            ("HOLDS", format!("{}/{holds}", c.held), 170.0),
            ("SCORE", money(sc.percent()), 310.0),
        ];
        if pl.preset.guest() {
            // Nothing is saved, so there is no best: the others get its room.
            let (_, _, room) = cells.remove(0);
            for c in &mut cells {
                c.2 += room / 4.0;
            }
        }
        let last = cells.len() - 1;
        let mut x = X0;
        for (k, (label, value, w)) in cells.iter().enumerate() {
            frame.rect(Rect::new(x, FOOT_Y, *w, FOOT_H), stripe(k));
            let (top, cy, px) = if k == last {
                (27.0, 70.0, 52.0)
            } else {
                (33.0, 70.0, 34.0)
            };
            cap(frame, ctx, label, x + 14.0, FOOT_Y + top, 14.0, true);
            ui::label(
                frame,
                ctx.fonts.heavy,
                value,
                x + 14.0,
                FOOT_Y + cy,
                px,
                pal().text,
                Align::Left,
            );
            x += w;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(t: f64, j: TapJudgment, ms: Option<f32>) -> StepLog {
        StepLog::tap(t, 0, 0, j, ms)
    }

    #[test]
    fn combo_runs_break_like_the_combo() {
        use TapJudgment::*;
        let mut runs = Vec::new();
        let mut open = false;
        for (t, j, n) in [
            (1.0, Marvelous, 1),
            (2.0, Great, 2),
            (3.0, Good, 1),
            (4.0, Miss, 1),
            (5.0, Perfect, 1),
        ] {
            open = count_row(&mut runs, open, t, j, n);
        }
        let run = |start, end, count| ComboRun { start, end, count };
        assert_eq!(runs, vec![run(1.0, 2.0, 3), run(5.0, 5.0, 1)]);
        assert!(open);
    }

    #[test]
    fn slices_keep_the_furthest_step_each_way_and_every_miss() {
        use TapJudgment::*;
        let ev = [
            tap(0.0, Marvelous, Some(-5.0)),
            tap(1.0, Perfect, Some(-30.0)),
            tap(2.0, Marvelous, Some(12.0)),
            tap(9.0, Miss, None),
            tap(9.0, Miss, None),
            // Past the end (a longer chart picked later): the last slice.
            tap(12.0, Boo, Some(150.0)),
        ];
        let (s, misses) = slices(&ev, 10.0, 2);
        assert_eq!((s[0].early, s[0].late), (Some(30.0), Some(12.0)));
        assert_eq!((s[1].early, s[1].late), (None, Some(150.0)));
        assert_eq!((s[0].hits, s[1].hits), (3.0, 0.0));
        // A jump missed is one line.
        assert_eq!(misses, vec![9.0]);
    }

    #[test]
    fn the_average_line_follows_the_steps_and_spans_breaks() {
        let hit = |ms: f32| Slice {
            sum: ms,
            hits: 1.0,
            ..Slice::default()
        };
        assert!(drift(&[Slice::default(); 4]).is_empty());
        let mut s = vec![Slice::default(); 60];
        s[2..7].fill(hit(-20.0));
        s[49] = hit(30.0);
        let d = drift(&s);
        assert_eq!((d.len(), d[0].0, d[47].0), (48, 2, 49));
        assert!((d[0].1 + 20.0).abs() < 0.01 && (d[47].1 - 30.0).abs() < 0.01);
        assert!((d[28].1 + 20.0).abs() < 0.01, "level through a break");
        assert!(d.iter().all(|v| v.1.is_finite()));
    }

    #[test]
    fn form_falls_with_misses_and_comes_back() {
        let good = Slice {
            worth: 4.0,
            steps: 4.0,
            ..Slice::default()
        };
        let bad = Slice {
            steps: 4.0,
            ..Slice::default()
        };
        let mut s = vec![good; 20];
        s.extend([bad; 10]);
        s.extend([good; 40]);
        let f = form(&s);
        assert!(f[19] > 0.9 && f[29] < 0.6 && f[69] > 0.9);
        // A long break in the chart keeps the last form.
        let f = form(&vec![Slice::default(); 2000]);
        assert!(f.iter().all(|v| (v - 0.85).abs() < 0.001));
    }

    #[test]
    fn windows_fill_their_bands_whatever_their_size() {
        for w in [
            TimingWindows::default(),
            TimingWindows::default().scaled(2.0),
        ] {
            let e = window_edges(&w);
            for k in 0..6 {
                assert!((reach(e[k], &e) - BANDS[k]).abs() < 0.001);
            }
            assert_eq!(reach(9999.0, &e), 1.0);
        }
    }

    #[test]
    fn the_verdict_reads_early_or_late() {
        assert_eq!(verdict(&[]), None);
        assert_eq!(verdict(&[0.4, -0.2]).as_deref(), Some("ON TIME"));
        assert_eq!(verdict(&[5.0, 7.0]).as_deref(), Some("6 MS LATE"));
        assert_eq!(verdict(&[-14.0]).as_deref(), Some("14 MS EARLY"));
    }

    #[test]
    fn the_block_and_the_foot_fit_the_screen() {
        assert_eq!(190.0 + 232.0 + 170.0 + 170.0 + 310.0, X1 - X0);
        const { assert!(COMBO_H > 40.0) };
        const { assert!(TOP + BLOCK_H < FOOT_Y && FOOT_Y + FOOT_H < H) };
    }
}
