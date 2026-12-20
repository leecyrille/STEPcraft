//! Results, laid out like the designer's "Results" board: the song header
//! (banner, RESULTS · STAGE n, title, artist, BPM and pack, the play mode),
//! then one panel per player, P1 on the left: their tag, preset, speed mod,
//! difficulty and level; the grade and percent score with NEW BEST +N% /
//! NEW RECORD (and TOP SCORE in multiplayer); every judgment with its count
//! and percentage; holds and max combo; a judgment bar running Miss (left)
//! to Marvelous (right), so a better run fills more white from the right;
//! and the life graph. Start goes on to the wheel, Back to the launcher,
//! and the wheel comes back by itself after [`AUTO_RETURN`] seconds.

use std::sync::Arc;

use stepcraft_audio::{PreviewConfig, Sound};
use stepcraft_chart::Difficulty;
use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::ScoreOutcome;
use stepcraft_gameplay::{Grade, JudgmentCounts, TapJudgment};
use stepcraft_render::{Align, Color, Frame, Rect, Renderer, Sprite, TextureId, UvRect};

use super::gameplay::PlayRequest;
use super::wheel::pct;
use super::Next;
use crate::app::{Ctx, Input};
use crate::images::{decode_file, Decode};
use crate::library::SongMeta;
use crate::theme::{self, judgment_color, pal, player_color, H, W};
use crate::ui;
use crate::visualizer;

/// Autoplay returns to the wheel after this long.
const AUTOPLAY_RETURN: f64 = 6.0;
/// Otherwise the wheel comes back by itself after this long.
pub const AUTO_RETURN: f64 = 20.0;
/// Panels: between the 64 px margins, at most this wide, 24 apart.
const PANEL_MAX_W: f32 = 640.0;
const PANEL_TOP: f32 = 184.0;
const PANEL_BOTTOM: f32 = H - 104.0;

#[derive(Debug, Clone)]
pub struct PlayerResult {
    pub grade: Grade,
    /// 0..=1.
    pub percent: f64,
    pub counts: JudgmentCounts,
    pub max_combo: u32,
    pub failed: bool,
    pub difficulty: Difficulty,
    pub meter: i32,
    pub speed_mod: String,
    /// The preset (player profile) the player picked.
    pub preset: String,
    /// Life (0-1) over the song.
    pub life: Vec<f32>,
    /// New best / new record, when the score was saved.
    pub outcome: Option<ScoreOutcome>,
    /// The speed tier `outcome` is for (1X, X or ANY).
    pub tier: stepcraft_config::SpeedTier,
    /// Not saved: the player's mods changed the chart (Remove, Insert...).
    pub unsaved: bool,
}

#[derive(Debug, Clone)]
pub struct ResultsData {
    pub meta: SongMeta,
    pub mode: PlayMode,
    pub players: Vec<PlayerResult>,
    pub autoplay: bool,
    pub request: PlayRequest,
    /// The song just played (replayed quietly behind the results).
    pub song: Option<Arc<Sound>>,
    /// P1's preset background brightness (darkens the visualizer).
    pub bg_brightness: f32,
    /// Music rate the song was played at (off 1.0, bests and records are
    /// the rate-mod ones).
    pub music_rate: f64,
}

/// The projectM visualizer behind the results (before the preset's
/// brightness): dimmer than in a song, as on the wheel, so the boards read.
const VIZ_BRIGHTNESS: f32 = 0.75;

/// Replays the song just played from `results_music_start_s` (15 s) at
/// `results_music_volume` (50 %), fading in, once through to the end. A song
/// shorter than the start point replays from its beginning.
fn play_results_music(ctx: &Ctx, song: Option<Arc<Sound>>) {
    let a = &ctx.store.machine().audio;
    let Some(song) = song else { return };
    if a.results_music_volume == 0 {
        return;
    }
    let start = if a.results_music_start_s + 5.0 < song.duration() {
        a.results_music_start_s.max(0.0)
    } else {
        0.0
    };
    ctx.audio.play_preview(
        song,
        PreviewConfig {
            start,
            length: None,
            fade_in: 1.0,
            fade_out: 2.0,
            looping: false,
            loop_start: None,
            volume: f32::from(a.results_music_volume.min(100)) / 100.0,
        },
    );
}

pub struct ResultsScreen {
    data: ResultsData,
    entered: f64,
    /// Start must be pressed on this screen (not still held from gameplay).
    start_down: bool,
    banner: Option<(TextureId, [u32; 2])>,
    stage: u32,
}

impl ResultsScreen {
    pub fn new(ctx: &mut Ctx, renderer: &mut Renderer, mut data: ResultsData) -> Self {
        let banner = data.meta.banner.as_deref().and_then(|p| {
            match decode_file(
                p,
                Decode::Fit {
                    max_w: 768,
                    max_h: 240,
                },
            ) {
                Ok(img) => {
                    let size = [img.width, img.height];
                    Some((renderer.create_texture(&img), size))
                }
                Err(e) => {
                    log::debug!("results banner: {e:#}");
                    None
                }
            }
        });
        play_results_music(ctx, data.song.take());
        ResultsScreen {
            data,
            entered: ctx.now,
            start_down: false,
            banner,
            stage: ctx.stage.max(1),
        }
    }

    /// Frees the banner texture.
    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        ctx.audio.stop_preview(0.4);
        if let Some((t, _)) = self.banner.take() {
            renderer.free_texture(t);
        }
    }

    fn back(ctx: &Ctx) -> Next {
        if ctx.has_launcher {
            Next::Menu
        } else {
            Next::Wheel
        }
    }

    fn return_after(&self) -> f64 {
        if self.data.autoplay {
            AUTOPLAY_RETURN
        } else {
            AUTO_RETURN
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], renderer: &mut Renderer) -> Next {
        // The visualizer plays to the song's replay.
        ctx.update_visualizer(renderer);
        // Ignore input for a moment so a mashed panel doesn't skip results.
        let ready = ctx.now - self.entered > 0.6;
        for i in inputs {
            match (i.action, i.pressed) {
                (Action::Start, true) => self.start_down = ready,
                (Action::Start, false) if self.start_down => return Next::Wheel,
                (Action::Back, true) if ready => return Self::back(ctx),
                _ => {}
            }
        }
        if ready {
            if let Some(c) = ctx.pointer.take_click() {
                let (start, back) = self.footer_buttons();
                if back.contains(c) {
                    return Self::back(ctx);
                }
                let _ = start;
                return Next::Wheel;
            }
            if ctx.pointer.take_right_click() {
                return Self::back(ctx);
            }
        }
        if ctx.now - self.entered >= self.return_after() {
            return Next::Wheel;
        }
        Next::Stay
    }

    /// START / BACK hints (clickable), measured for the canvas.
    fn footer_buttons(&self) -> (Rect, Rect) {
        let cy = H - 48.0;
        (
            Rect::new(64.0, cy - 16.0, 190.0, 32.0),
            Rect::new(294.0, cy - 16.0, 180.0, 32.0),
        )
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        theme::backdrop(frame);
        // projectM where it runs (High tier, installed), else the lines.
        if let Some((tex, size)) = ctx.visualizer.texture(ctx.now) {
            frame.begin_tone_layer(visualizer::projectm_tone(
                VIZ_BRIGHTNESS * self.data.bg_brightness,
            ));
            visualizer::draw_frame(frame, tex, size, 1.0);
            frame.end_tone_layer();
        } else {
            ui::visualizer_lines(frame, [960.0, 560.0], 1.46, [900.0, 210.0]);
        }
        let n = self.data.players.len().max(1);
        let gap = 24.0;
        let pw = ((1792.0 - gap * (n as f32 - 1.0)) / n as f32)
            .floor()
            .min(PANEL_MAX_W);
        let total = pw * n as f32 + gap * (n as f32 - 1.0);
        let x0 = (W - total) * 0.5;
        // The header spans exactly the player boards (at least 1100 px).
        let head_w = total.max(1100.0);
        self.draw_header(ctx, frame, (W - head_w) * 0.5, head_w);
        let top_pct = self
            .data
            .players
            .iter()
            .map(|p| p.percent)
            .fold(f64::NEG_INFINITY, f64::max);
        for (i, p) in self.data.players.iter().enumerate() {
            let r = Rect::new(
                x0 + i as f32 * (pw + gap),
                PANEL_TOP,
                pw,
                PANEL_BOTTOM - PANEL_TOP,
            );
            let top = n > 1 && p.percent >= top_pct && !p.failed;
            self.draw_panel(ctx, frame, r, i, p, top, n >= 4);
        }
        self.draw_footer(ctx, frame);
    }

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>, hx: f32, hw: f32) {
        let f = &ctx.fonts;
        let d = &self.data;
        let br = Rect::new(hx, 36.0, 384.0, 120.0);
        frame.round_rect(br, 12.0, d.meta.row_color.map_or(pal().card, theme::rgb8));
        match self.banner {
            Some((t, size)) => {
                let mut s = Sprite::new(t, [br.x + br.w * 0.5, br.y + br.h * 0.5], [br.w, br.h]);
                s.uv = UvRect::cover(size, [br.w, br.h]);
                frame.sprite(&s);
            }
            None => {
                let t = theme::fit_text(frame, f.heavy, &d.meta.summary.title, 30.0, br.w - 24.0);
                let fg = d.meta.text_color.map_or(pal().text, theme::rgb8);
                ui::label(
                    frame,
                    f.heavy,
                    &t,
                    br.x + br.w * 0.5,
                    br.y + 60.0,
                    30.0,
                    fg,
                    Align::Center,
                );
            }
        }
        ui::gradient_border(frame, br, 12.0, 1.5, &ui::ring_quiet());
        let x = br.x + br.w + 28.0;
        let rate = if (d.music_rate - 1.0).abs() > 1e-6 {
            format!(
                " \u{b7} {:.1}\u{d7} RATE \u{b7} SCORES NOT SAVED",
                d.music_rate
            )
        } else {
            String::new()
        };
        ui::spaced(
            frame,
            f.bold,
            &format!("RESULTS \u{b7} STAGE {}{rate}", self.stage),
            x,
            51.0,
            16.0,
            4.0,
            pal().text,
            Align::Left,
        );
        // The small logo at the right end, the mode pill left of it.
        let lw = ui::brand_logo(
            frame,
            ctx.logo,
            hx + hw,
            96.0,
            ui::BRAND_LOGO_H + 10.0,
            Align::Right,
            1.0,
        );
        let right = if lw > 0.0 {
            hx + hw - lw - 20.0
        } else {
            hx + hw
        };
        let mode = d.mode.label();
        let mw = ui::spaced_width(frame, f.semi, mode, 20.0, 2.0) + 36.0;
        let mr = Rect::new(right - mw, 96.0 - 23.0, mw, 46.0);
        frame.round_rect(mr, 12.0, pal().row.with_alpha(0.8));
        frame.round_border(mr, 12.0, 1.5, pal().outline);
        ui::spaced(
            frame,
            f.semi,
            mode,
            mr.x + 18.0,
            96.0,
            20.0,
            2.0,
            pal().text,
            Align::Left,
        );
        let max_w = mr.x - 40.0 - x;
        let title = theme::fit_text(frame, f.semi, &d.meta.summary.title, 48.0, max_w);
        ui::label(
            frame,
            f.semi,
            &title,
            x,
            92.0,
            48.0,
            pal().text,
            Align::Left,
        );
        let artist = theme::fit_text(frame, f.semi, &d.meta.summary.artist, 24.0, max_w * 0.6);
        ui::label(
            frame,
            f.semi,
            &artist,
            x,
            138.0,
            24.0,
            pal().text,
            Align::Left,
        );
        let ax = x + frame.measure_text(f.semi, &artist, 24.0)[0] + 24.0;
        let facts = format!("{} BPM \u{b7} {}", d.meta.bpm_label(), d.meta.summary.pack);
        let facts = theme::fit_text(frame, f.medium, &facts, 20.0, (x + max_w - ax).max(60.0));
        ui::label(
            frame,
            f.medium,
            &facts,
            ax,
            138.0,
            20.0,
            pal().text,
            Align::Left,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_panel(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        r: Rect,
        i: usize,
        p: &PlayerResult,
        top: bool,
        small: bool,
    ) {
        let f = &ctx.fonts;
        let pc = player_color(i + 1);
        let on_pc = ui::text_on(pc, 0.5);
        let radius = 16.0;
        if top {
            ui::glow(frame, r, radius, [-6.0, 6.0], 18.0, pal().accent, 0.4);
            ui::glow(
                frame,
                r,
                radius,
                [6.0, -6.0],
                18.0,
                pal().highlight_end,
                0.3,
            );
        } else {
            ui::glow(frame, r, radius, [0.0, 0.0], 7.0, pal().outline, 0.25);
        }
        frame.round_rect(r, radius, pal().row.with_alpha(0.8));

        // Top bar: [P1] name SPEED ...... DIFFICULTY [level]
        let bar_h = 64.0;
        let cy = r.y + bar_h * 0.5;
        let tag = Rect::new(r.x, r.y, 84.0, bar_h);
        top_corner_block(frame, tag, radius, pc, true);
        ui::label(
            frame,
            f.heavy,
            &format!("P{}", i + 1),
            tag.x + 42.0,
            cy,
            30.0,
            on_pc,
            Align::Center,
        );
        let lv = Rect::new(r.x + r.w - 64.0, r.y, 64.0, bar_h);
        top_corner_block(frame, lv, radius, pc, false);
        ui::label(
            frame,
            f.heavy,
            &p.meter.to_string(),
            lv.x + 32.0,
            cy,
            30.0,
            on_pc,
            Align::Center,
        );
        let diff = p.difficulty.as_str().to_uppercase();
        let dw = ui::spaced_width(frame, f.bold, &diff, 18.0, 2.0);
        ui::spaced(
            frame,
            f.bold,
            &diff,
            lv.x - 14.0,
            cy,
            18.0,
            2.0,
            pal().text,
            Align::Right,
        );
        let mut x = tag.x + tag.w + 18.0;
        let room = lv.x - 14.0 - dw - 14.0 - x;
        let speed_w = frame.measure_text(f.heading, &p.speed_mod, 28.0)[0];
        let name = theme::fit_text(
            frame,
            f.semi,
            &p.preset,
            24.0,
            (room - speed_w - 14.0).max(40.0),
        );
        ui::label(frame, f.semi, &name, x, cy, 24.0, pal().text, Align::Left);
        x += frame.measure_text(f.semi, &name, 24.0)[0] + 14.0;
        ui::label(frame, f.heading, &p.speed_mod, x, cy, 28.0, pc, Align::Left);

        // Grade, SCORE, tags. The grade shrinks when the score column would
        // not fit beside it (long grades with two tags in narrow panels).
        let mut tags: Vec<(String, bool)> = Vec::new();
        if top {
            tags.push(("TOP SCORE".into(), true));
        }
        if p.unsaved {
            tags.push(("NOT SAVED \u{b7} MODS".into(), false));
        }
        if p.failed {
            tags.push(("FAILED".into(), false));
        } else if let Some(o) = &p.outcome {
            // Plays off 1.0x have their own best and record ("RATE MOD").
            let rated = (self.data.music_rate - 1.0).abs() > 1e-6;
            let tail = if rated { " (RATE MOD)" } else { "" };
            // "NEW 1X RECORD", "NEW X BEST"; ANY reads as plain "NEW RECORD".
            let t = if p.tier.is_any() {
                String::new()
            } else {
                format!("{} ", p.tier.label())
            };
            if o.new_record {
                tags.push((format!("NEW {t}RECORD{tail}"), false));
            } else if o.new_best {
                let gain = o
                    .previous_best
                    .as_ref()
                    .map(|b| p.percent * 100.0 - b.percent);
                tags.push((
                    match gain {
                        Some(g) => format!("NEW {t}BEST{tail} +{g:.2}%"),
                        None => format!("NEW {t}BEST{tail}"),
                    },
                    false,
                ));
            }
        }
        let tag_ws: Vec<f32> = tags
            .iter()
            .map(|(t, _)| ui::spaced_width(frame, f.xbold, t, 14.0, 2.0) + 20.0)
            .collect();
        let tags_w = tag_ws.iter().sum::<f32>() + 8.0 * tag_ws.len().saturating_sub(1) as f32;
        let mut grade_px: f32 = if small { 84.0 } else { 112.0 };
        let score_px = if small { 34.0 } else { 44.0 };
        let score = pct(p.percent * 100.0);
        let grade = p.grade.label();
        let col_w = tags_w.max(frame.measure_text(f.xbold, &score, score_px)[0]);
        let room = r.w - 56.0 - 22.0 - col_w;
        let gw0 = ui::spaced_width(frame, f.heavy, grade, grade_px, -2.0);
        if gw0 > room {
            grade_px = (grade_px * room / gw0).max(48.0);
        }
        let full_px = if small { 84.0 } else { 112.0 };
        let gy = r.y + bar_h + 22.0;
        let gcy = gy + full_px * 0.5;
        let gw = ui::gradient_label(
            frame,
            f.heavy,
            grade,
            r.x + 28.0,
            gcy,
            grade_px,
            -2.0,
            &ui::ring_hot(),
        );
        let sx = r.x + 28.0 + gw + 22.0;
        let block = 18.0 + 2.0 + score_px * 1.05 + 6.0 + 24.0;
        let by = gcy - block * 0.5;
        ui::spaced(
            frame,
            f.bold,
            "SCORE",
            sx,
            by + 9.0,
            15.0,
            3.0,
            pal().text,
            Align::Left,
        );
        ui::label(
            frame,
            f.xbold,
            &score,
            sx,
            by + 20.0 + score_px * 0.52,
            score_px,
            pal().text,
            Align::Left,
        );
        let ty = by + 20.0 + score_px * 1.05 + 6.0 + 12.0;
        let mut tx = sx;
        for ((t, filled), w) in tags.into_iter().zip(tag_ws) {
            let tr = Rect::new(tx, ty - 12.0, w, 24.0);
            if filled {
                // Pink to cyan fill.
                let n = 8;
                for k in 0..n {
                    let a = k as f32 / n as f32;
                    let c = pal().accent.lerp(pal().highlight_end, a + 0.5 / n as f32);
                    let sr = Rect::new(tr.x + tr.w * a, tr.y, tr.w / n as f32 + 0.5, tr.h);
                    frame.rect(sr, c);
                }
                // Round the ends with the panel colour behind.
                frame.round_border(tr, 6.0, 0.0, pal().text);
            } else {
                let c = if t == "FAILED" {
                    pal().judgment_miss
                } else {
                    pal().highlight_end
                };
                ui::glow(frame, tr, 6.0, [0.0, 0.0], 6.0, c, 0.35);
                frame.round_rect(tr, 6.0, pal().row);
                frame.round_border(tr, 6.0, 1.5, c);
            }
            ui::spaced(
                frame,
                f.xbold,
                &t,
                tr.x + 10.0,
                tr.y + 12.0,
                14.0,
                2.0,
                pal().text,
                Align::Left,
            );
            tx += w + 8.0;
        }

        // Judgment rows.
        let c = &p.counts;
        let taps = c.marvelous + c.perfect + c.great + c.good + c.boo + c.miss;
        let holds_total = c.held + c.let_go + c.missed_hold;
        let row_h = if small { 44.0 } else { 48.0 };
        let jpx = if small { 20.0 } else { 24.0 };
        let ppx = if small { 18.0 } else { 22.0 };
        let pct_w = if small { 84.0 } else { 104.0 };
        let pc_of = |n: u32, d: u32| -> String {
            if d == 0 {
                "-".into()
            } else {
                format!("{:.1}%", 100.0 * f64::from(n) / f64::from(d))
            }
        };
        let mut ry = gy + full_px + 10.0 + 6.0;
        let (lx, rx) = (r.x + 28.0, r.x + r.w - 28.0);
        let judg = [
            ("MARVELOUS", c.marvelous, TapJudgment::Marvelous),
            ("PERFECT", c.perfect, TapJudgment::Perfect),
            ("GREAT", c.great, TapJudgment::Great),
            ("GOOD", c.good, TapJudgment::Good),
            ("BOO", c.boo, TapJudgment::Boo),
            ("MISS", c.miss, TapJudgment::Miss),
        ];
        let mut row = |frame: &mut Frame<'_>,
                       name: &str,
                       bar: Option<Color>,
                       n: String,
                       pcs: String,
                       rule: bool| {
            let cy = ry + row_h * 0.5;
            if let Some(bc) = bar {
                frame.round_rect(Rect::new(lx, cy - 11.0, 6.0, 22.0), 3.0, bc);
            }
            ui::spaced(
                frame,
                f.bold,
                name,
                lx + 18.0,
                cy,
                jpx,
                2.0,
                pal().text,
                Align::Left,
            );
            ui::label(
                frame,
                f.xbold,
                &n,
                rx - pct_w - 12.0,
                cy,
                jpx,
                pal().text,
                Align::Right,
            );
            if !pcs.is_empty() {
                ui::label(frame, f.semi, &pcs, rx, cy, ppx, pal().text, Align::Right);
            }
            if rule {
                frame.rect(
                    Rect::new(lx, ry + row_h - 1.0, rx - lx, 1.0),
                    pal().outline.with_alpha(0.22),
                );
            }
            ry += row_h;
        };
        for (name, n, j) in judg {
            row(
                frame,
                name,
                Some(judgment_color(j)),
                n.to_string(),
                pc_of(n, taps),
                true,
            );
        }
        row(
            frame,
            "HOLDS OK",
            None,
            format!("{}/{}", c.held, holds_total),
            pc_of(c.held, holds_total),
            true,
        );
        row(
            frame,
            "MAX COMBO",
            None,
            p.max_combo.to_string(),
            String::new(),
            false,
        );

        // Judgment bar: Miss on the left ... Marvelous (white) on the right.
        let bar = Rect::new(lx, ry + 14.0, rx - lx, 20.0);
        frame.round_rect(bar, 6.0, pal().text.with_alpha(0.06));
        ui::judgment_bar(frame, bar, 6.0, c);

        // Life graph at the bottom.
        let gh = 80.0;
        let gr = Rect::new(lx, r.y + r.h - 22.0 - gh, rx - lx, gh);
        ui::spaced(
            frame,
            f.bold,
            "LIFE",
            lx,
            gr.y - 6.0 - 8.0,
            14.0,
            3.0,
            pal().text,
            Align::Left,
        );
        frame.round_rect(gr, 8.0, pal().text.with_alpha(0.04));
        ui::life_graph(frame, gr, &p.life, pc);

        // Ring last (gradient on the top score).
        if top {
            ui::gradient_border(frame, r, radius, 3.0, &ui::ring_hot());
        } else {
            ui::gradient_border(frame, r, radius, 1.5, &ui::ring_quiet());
        }
    }

    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let cy = H - 48.0;
        let mut x = 64.0;
        // START (filled) Next song, BACK (outlined) Launcher / Wheel.
        let sw = frame.measure_text(f.xbold, "START", 19.0)[0] + 24.0;
        let sr = Rect::new(x, cy - 15.0, sw, 30.0);
        frame.round_rect(sr, 9.0, pal().accent);
        ui::label(
            frame,
            f.xbold,
            "START",
            sr.x + sw * 0.5,
            cy,
            19.0,
            pal().text,
            Align::Center,
        );
        x += sw + 10.0;
        ui::label(
            frame,
            f.body,
            "Next song",
            x,
            cy,
            19.0,
            pal().text,
            Align::Left,
        );
        x += frame.measure_text(f.body, "Next song", 19.0)[0] + 40.0;
        let bw = frame.measure_text(f.xbold, "BACK", 19.0)[0] + 20.0;
        let br = Rect::new(x, cy - 15.0, bw, 30.0);
        frame.round_border(br, 9.0, 2.0, pal().outline);
        ui::label(
            frame,
            f.xbold,
            "BACK",
            br.x + bw * 0.5,
            cy,
            19.0,
            pal().text,
            Align::Center,
        );
        x += bw + 10.0;
        let back = if ctx.has_launcher {
            "Launcher"
        } else {
            "Song wheel"
        };
        ui::label(frame, f.body, back, x, cy, 19.0, pal().text, Align::Left);
        let left = (self.return_after() - (ctx.now - self.entered))
            .max(0.0)
            .ceil() as u32;
        let right = if self.data.autoplay {
            format!("Autoplay: scores not saved \u{b7} back to the song wheel in {left} s")
        } else {
            format!("Back to the song wheel in {left} s")
        };
        ui::label(
            frame,
            f.body,
            &right,
            W - 64.0,
            cy,
            19.0,
            pal().text,
            Align::Right,
        );
    }
}

/// A block filling a top corner of a rounded panel (the P tag and level
/// boxes): rounded at the panel's outer corner only.
fn top_corner_block(frame: &mut Frame<'_>, r: Rect, radius: f32, color: Color, left: bool) {
    frame.round_rect(r, radius, color);
    // Square off the three inner corners.
    let half_w = r.w - radius;
    let sq_x = if left { r.x + radius } else { r.x };
    frame.rect(Rect::new(sq_x, r.y, half_w, r.h), color);
    frame.rect(Rect::new(r.x, r.y + radius, r.w, r.h - radius), color);
}
