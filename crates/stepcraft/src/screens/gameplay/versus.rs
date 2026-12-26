//! 2P: the shared table between the fields and the bar under each player's
//! arrows (Lee, Dec 24: design "2P B, shared table"; docs/SPEC.md "In-game
//! HUD"). Less than the 1P panel on purpose, and no timing graphs.

use stepcraft_render::{Align, Color, Frame, Rect};

use super::panel::{stripe, tint, JUDGMENTS, SHADE};
use super::{money, GameplayScreen, Player, BAR};
use crate::app::Ctx;
use crate::theme::{self, judgment_color, pal, player_color, H, W};
use crate::ui;

/// The shaded column between the fields.
const COLUMN_W: f32 = 424.0;
/// The table, centred in it.
const TABLE_W: f32 = 396.0;
const X0: f32 = (W - TABLE_W) * 0.5;
const X1: f32 = X0 + TABLE_W;
const MID: f32 = W * 0.5;
const STRIP: f32 = 30.0;
/// The judgment counts, then the players' numbers.
const STEPS_Y: f32 = 312.0;
const STEP_H: f32 = 57.0;
const STATS_Y: f32 = 696.0;
const STAT_H: f32 = 59.0;
/// Room for a value on either side of the names in the middle.
const VALUE_W: f32 = 120.0;

/// The P1 / P2 tag, name, difficulty, both ratings and the score: widths of
/// the cells of the bar under a player's arrows.
const CELLS: [f32; 5] = [52.0, 124.0, 98.0, 80.0, 158.0];

/// A light version of the player's colour, for text.
fn light(fi: usize) -> Color {
    player_color(fi + 1).lerp(Color::WHITE, 0.3)
}

fn dim() -> Color {
    pal().text.with_alpha(0.86)
}

/// `px`, or as much smaller as `s` needs to fit in `room`.
pub(super) fn shrink(
    frame: &mut Frame<'_>,
    font: stepcraft_render::FontId,
    s: &str,
    px: f32,
    room: f32,
) -> f32 {
    let w = frame.measure_text(font, s, px)[0];
    px * (room / w.max(1.0)).min(1.0)
}

/// A caption strip across the table.
fn strip(frame: &mut Frame<'_>, ctx: &Ctx, y: f32, s: &str) {
    frame.rect(Rect::new(X0, y, TABLE_W, STRIP), tint(0.10));
    ui::spaced(
        frame,
        ctx.fonts.bold,
        s,
        MID,
        y + STRIP * 0.5,
        16.0,
        2.2,
        pal().text,
        Align::Center,
    );
}

impl GameplayScreen {
    /// 2P: the column between the fields.
    pub(super) fn draw_versus(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let [a, b] = self.players.as_slice() else {
            return;
        };
        frame.rect(
            Rect::new((W - COLUMN_W) * 0.5, BAR, COLUMN_W, H - BAR),
            Color::BLACK.with_alpha(SHADE),
        );
        self.versus_song(ctx, frame);
        for (fi, pl) in [a, b].into_iter().enumerate() {
            versus_name(ctx, frame, fi, pl);
        }
        versus_steps(ctx, frame, [a, b]);
        self.versus_stats(ctx, frame, [a, b]);
    }

    /// The song's logo, title, artist and BPM.
    fn versus_song(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        self.draw_banner(ctx, frame, Rect::new(MID - 176.0, 54.0, 352.0, 108.0));
        let s = &self.meta.summary;
        // A long title gets smaller before it gets cut.
        let px = shrink(frame, f.bold, &s.title, 28.0, TABLE_W).max(20.0);
        let title = theme::fit_text(frame, f.bold, &s.title, px, TABLE_W);
        let white = pal().text;
        ui::label(frame, f.bold, &title, MID, 193.0, px, white, Align::Center);
        let bpm = format!(" \u{b7} {} BPM", self.meta.bpm_label_at(self.music_rate));
        let room = TABLE_W - frame.measure_text(f.semi, &bpm, 17.0)[0];
        let artist = theme::fit_text(frame, f.semi, &s.artist, 17.0, room.max(40.0));
        let line = format!("{artist}{bpm}");
        ui::label(frame, f.semi, &line, MID, 222.0, 17.0, dim(), Align::Center);
    }

    /// Skill, expected result, best and max combo.
    fn versus_stats(&self, ctx: &Ctx, frame: &mut Frame<'_>, players: [&Player; 2]) {
        let none = || "\u{2014}".to_string();
        let mut rows: Vec<(&str, [String; 2])> = Vec::with_capacity(4);
        // Neither is known in traditional mode.
        if players.iter().any(|p| p.skill_before.is_some()) {
            rows.push((
                "SKILL",
                players.map(|p| {
                    let skill = p.skill_before.as_ref();
                    skill.map_or_else(none, |s| format!("{:.1}", s.overall))
                }),
            ));
            rows.push((
                "EXPECTED",
                players.map(|p| {
                    let expected = p.expected(self.music_rate);
                    expected.map_or_else(none, |e| format!("{e:.0}%"))
                }),
            ));
        }
        if players.iter().any(|p| !p.preset.guest()) {
            rows.push((
                "BEST",
                players.map(|p| p.best.map_or_else(none, |b| format!("{b:.2}%"))),
            ));
        }
        rows.push((
            "MAX COMBO",
            players.map(|p| p.session.score.max_combo().to_string()),
        ));

        let f = &ctx.fonts;
        strip(frame, ctx, STATS_Y, "STATS");
        for (k, (name, values)) in rows.iter().enumerate() {
            let y = STATS_Y + STRIP + k as f32 * STAT_H;
            frame.rect(Rect::new(X0, y, TABLE_W, STAT_H), stripe(k));
            let cy = y + STAT_H * 0.5;
            ui::label(frame, f.bold, name, MID, cy, 14.0, dim(), Align::Center);
            for (v, (x, align)) in values.iter().zip(sides()) {
                let px = shrink(frame, f.heavy, v, 26.0, VALUE_W);
                ui::label(frame, f.heavy, v, x, cy, px, pal().text, align);
            }
        }
    }

    /// 2P: the bar under a player's arrows.
    pub(super) fn draw_versus_bar(&self, ctx: &Ctx, frame: &mut Frame<'_>, fi: usize, pl: &Player) {
        let f = &ctx.fonts;
        let hud = &self.hud;
        let pc = player_color(fi + 1);
        let (white, tone) = (pal().text, light(fi));
        let y = H - 24.0 - hud.bar_h;
        // Opaque: notes scrolling up from the bottom pass behind it.
        frame.rect(
            Rect::new(hud.x0(fi), y, hud.field_w(), hud.bar_h),
            Color::rgb(0.04, 0.04, 0.06),
        );
        let mut x = hud.x0(fi);
        let cells = CELLS.map(|w| {
            let r = Rect::new(x, y, w, hud.bar_h);
            x += w;
            r
        });
        for (k, r) in cells.iter().enumerate() {
            frame.rect(*r, if k == 0 { pc } else { stripe(k + 1) });
        }
        let (upper, lower) = (y + 26.0, y + 53.0);
        let [tag, who, calculated, official, score] = cells;

        let [cx, cy] = tag.center();
        let on = ui::text_on(pc, 0.5);
        let text = format!("P{}", fi + 1);
        ui::label(frame, f.heavy, &text, cx, cy, 22.0, on, Align::Center);

        // Name and speed, over the difficulty. A long name makes both
        // smaller before it gets cut.
        let left = who.x + 10.0;
        let room = who.w - 18.0;
        let speed = pl.preset.speed_mod.to_string();
        let both = frame.measure_text(f.bold, &pl.preset.name, 20.0)[0]
            + 7.0
            + frame.measure_text(f.heading, &speed, 18.0)[0];
        let k = (room / both).clamp(0.75, 1.0);
        let (npx, spx) = (20.0 * k, 18.0 * k);
        let sw = frame.measure_text(f.heading, &speed, spx)[0];
        let room = (room - sw - 7.0 * k).max(30.0);
        let name = theme::fit_text(frame, f.bold, &pl.preset.name, npx, room + 0.5);
        ui::label(frame, f.bold, &name, left, upper, npx, white, Align::Left);
        let x = left + frame.measure_text(f.bold, &name, npx)[0] + 7.0 * k;
        ui::label(frame, f.heading, &speed, x, upper, spx, tone, Align::Left);
        let diff = pl.chart.difficulty.as_str().to_uppercase();
        ui::spaced(
            frame,
            f.bold,
            &diff,
            left,
            lower,
            14.0,
            0.9,
            tone,
            Align::Left,
        );

        // StepStream's rating and, dimmer, the pack's.
        let rating = pl.calculated.map_or("\u{2014}".into(), |r| {
            format!("{:.1}", crate::skill::at_rate((r, r, r), self.music_rate).0)
        });
        let meter = pl.chart.meter.to_string();
        for (r, label, value, color) in [
            (calculated, "CALCULATED", &rating, white),
            (official, "OFFICIAL", &meter, pal().muted),
        ] {
            let x = r.x + 10.0;
            ui::spaced(
                frame,
                f.bold,
                label,
                x,
                upper - 4.0,
                11.0,
                0.4,
                dim(),
                Align::Left,
            );
            ui::label(
                frame,
                f.heavy,
                value,
                x,
                lower - 4.0,
                26.0,
                color,
                Align::Left,
            );
        }

        let right = score.x + score.w - 10.0;
        ui::spaced(
            frame,
            f.bold,
            "SCORE",
            right,
            upper - 7.0,
            11.0,
            0.7,
            dim(),
            Align::Right,
        );
        let value = money(pl.session.score.percent());
        let px = shrink(frame, f.heavy, &value, 32.0, score.w - 20.0);
        ui::label(
            frame,
            f.heavy,
            &value,
            right,
            lower - 4.0,
            px,
            white,
            Align::Right,
        );
    }
}

/// Where each player's values sit in the table: P1's left, P2's right.
fn sides() -> [(f32, Align); 2] {
    [(X0 + 12.0, Align::Left), (X1 - 12.0, Align::Right)]
}

/// A player's tag, name and speed over their side of the table.
fn versus_name(ctx: &Ctx, frame: &mut Frame<'_>, fi: usize, pl: &Player) {
    let f = &ctx.fonts;
    let pc = player_color(fi + 1);
    let cy = 281.0;
    let speed = pl.preset.speed_mod.to_string();
    // A long name makes both smaller before it gets cut.
    let room = TABLE_W * 0.5 - 49.0 - 6.0;
    let both = frame.measure_text(f.bold, &pl.preset.name, 24.0)[0]
        + 10.0
        + frame.measure_text(f.heading, &speed, 22.0)[0];
    let k = (room / both).clamp(0.7, 1.0);
    let (npx, spx, gap) = (24.0 * k, 22.0 * k, 10.0 * k);
    let sw = frame.measure_text(f.heading, &speed, spx)[0];
    let room = (room - sw - gap).max(40.0);
    let name = theme::fit_text(frame, f.bold, &pl.preset.name, npx, room + 0.5);
    let nw = frame.measure_text(f.bold, &name, npx)[0];
    // Out from the table's edge: tag, name, speed; mirrored for P2.
    let (dir, edge, align) = if fi == 0 {
        (1.0, X0, Align::Left)
    } else {
        (-1.0, X1, Align::Right)
    };
    let tag = Rect::new(edge.min(edge + dir * 39.0), cy - 14.0, 39.0, 29.0);
    frame.rect(tag, pc);
    let [tx, ty] = tag.center();
    let on = ui::text_on(pc, 0.5);
    let text = format!("P{}", fi + 1);
    ui::label(frame, f.heavy, &text, tx, ty, 17.0, on, Align::Center);
    let x = edge + dir * 49.0;
    ui::label(frame, f.bold, &name, x, cy, npx, pal().text, align);
    let x = x + dir * (nw + gap);
    ui::label(frame, f.heading, &speed, x, cy, spx, light(fi), align);
}

/// The judgment counts side by side, each filled in from its own edge as far
/// as its share of that player's steps.
fn versus_steps(ctx: &Ctx, frame: &mut Frame<'_>, players: [&Player; 2]) {
    let f = &ctx.fonts;
    strip(frame, ctx, STEPS_Y, "STEPS");
    let counts = players.map(|p| {
        let c = p.session.score.counts();
        [c.marvelous, c.perfect, c.great, c.good, c.boo, c.miss]
    });
    for (k, j) in JUDGMENTS.into_iter().enumerate() {
        let y = STEPS_Y + STRIP + k as f32 * STEP_H;
        let color = judgment_color(j);
        frame.rect(Rect::new(X0, y, TABLE_W, STEP_H), stripe(k));
        let cy = y + STEP_H * 0.5;
        for (fi, (c, (x, align))) in counts.iter().zip(sides()).enumerate() {
            let w = fill(c[k], c.iter().sum());
            let left = if fi == 0 { X0 } else { X1 - w };
            frame.rect(Rect::new(left, y, w, STEP_H), color.with_alpha(0.42));
            let text = c[k].to_string();
            let px = shrink(frame, f.heavy, &text, 32.0, VALUE_W);
            ui::label(frame, f.heavy, &text, x, cy, px, color, align);
        }
        let name = j.label().to_uppercase();
        ui::label(frame, f.xbold, &name, MID, cy, 17.0, color, Align::Center);
    }
}

/// How wide `n` of `steps` fills a player's half of the table.
fn fill(n: u32, steps: u32) -> f32 {
    if n == 0 {
        return 0.0;
    }
    (TABLE_W * 0.5 * n as f32 / steps.max(n) as f32)
        .round()
        .max(3.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_stay_in_their_half() {
        assert_eq!(fill(0, 0), 0.0);
        assert_eq!(fill(0, 50), 0.0);
        assert_eq!(fill(1, 5000), 3.0, "one step still shows");
        assert_eq!(fill(50, 50), TABLE_W * 0.5);
    }

    #[test]
    fn the_table_and_the_bars_fit() {
        let hud = super::super::Hud::new(2, 4);
        assert!(hud.versus);
        assert_eq!(CELLS.iter().sum::<f32>(), hud.field_w());
        // The column stays between the fields.
        assert!((W - COLUMN_W) * 0.5 >= hud.x0(0) + hud.field_w());
        assert!((W + COLUMN_W) * 0.5 <= hud.x0(1));
        const { assert!(STEPS_Y + STRIP + 6.0 * STEP_H < STATS_Y) };
        const { assert!(STATS_Y + STRIP + 4.0 * STAT_H < H) };
    }
}
