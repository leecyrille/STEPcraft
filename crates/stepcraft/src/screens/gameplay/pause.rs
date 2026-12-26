//! The choices on the pause card (docs/SPEC.md "Pause card"): the difficulty
//! (Lee, Dec 24: "Make pause have option to change difficulty mid song"),
//! the song's speed, "When you fail" (Lee, Dec 25) and FAST / SLOW (Lee,
//! Dec 26).
//!
//! Down moves onto the rows and down them, Up back up and off them,
//! Left/Right change the row's value; nothing changes until the song is
//! resumed. Down first, so stepping off the pad can't change anything.
//!
//! A last row leaves the song to practice the part it was paused in
//! ([`super::practice`], whose setup has rows that work the same way).

use serde_json::{json, Map};
use stepcraft_config::bindings::Action;
use stepcraft_config::FailSetting;
use stepcraft_gameplay::mods::transform_notes;
use stepcraft_gameplay::wheel::charts_by_meter;
use stepcraft_gameplay::{ChartStyle, JudgmentCounts};
use stepcraft_render::{Align, Color, Frame, Rect};

use super::{
    fail_mode, shuffle_seed, speed_mod, GameplayScreen, PlayRequest, Player, PracticeRequest,
    ReadyChart, State,
};
use crate::app::Ctx;
use crate::busiest;
use crate::speed;
use crate::theme::{difficulty_color, pal, player_color, H, W};
use crate::ui::{self, Dir};

/// Height of one row, and of the hint under the rows.
const ROW: f32 = 64.0;
const HINT: f32 = 48.0;
/// Room for "P1" beside each player's rows (two players and up).
const TAG_W: f32 = 56.0;
/// Room for "FAST / SLOW" left of the players' places on that line.
const NAME_W: f32 = 190.0;

const FAST_SLOW: &str = "FAST / SLOW";

/// What a row changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    Level,
    /// Shared by everyone.
    Speed,
    Fail,
    FastSlow,
    /// Leaves the song to practice this part of it (Start).
    Practice,
    /// Practicing: where the section is, its length, and claps.
    Section,
    Length,
    Clap,
}

impl Row {
    /// The practice setup's rows, top to bottom.
    pub(super) const PRACTICE: [Row; 4] = [Row::Section, Row::Length, Row::Speed, Row::Clap];
}

/// One player's place and picks on the pause card.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Picks {
    /// The row the player is on (a place in their rows); `None`: not on the
    /// rows yet.
    pub(super) cursor: Option<usize>,
    /// The level picked (a place in the song's levels).
    level: Option<usize>,
    fail: Option<FailSetting>,
    /// FAST / SLOW the other way round from now.
    flip_fast_slow: bool,
}

impl Picks {
    /// Up or Down among `n` rows.
    fn walk(&mut self, a: Action, n: usize) {
        self.cursor = match (a, self.cursor) {
            _ if n == 0 => None,
            (Action::Down, None) => Some(0),
            (Action::Down, Some(c)) => Some((c + 1).min(n - 1)),
            (Action::Up, Some(c)) => c.checked_sub(1),
            (_, c) => c,
        };
    }

    /// Left (-1) or Right (1) among `n` levels, now playing number `current`.
    fn step_level(&mut self, dir: i32, n: usize, current: usize) {
        let s = self.level.unwrap_or(current) as i32 + dir;
        self.level = Some(s.clamp(0, n as i32 - 1) as usize);
    }

    fn step_fail(&mut self, dir: i32, current: FailSetting) {
        let all = FailSetting::ALL;
        let cur = self.fail.unwrap_or(current);
        let i = all.iter().position(|f| *f == cur).unwrap_or(0) as i32 + dir;
        self.fail = Some(all[i.rem_euclid(all.len() as i32) as usize]);
    }

    /// The level to change to, if it isn't the one being played.
    fn change(self, current: usize) -> Option<usize> {
        self.level.filter(|s| *s != current)
    }
}

impl Player {
    /// Nothing judged yet: changing the level is the same as having picked
    /// the other chart on the wheel.
    pub(super) fn untouched(&self) -> bool {
        self.events.is_empty() && *self.session.score.counts() == JudgmentCounts::default()
    }

    /// The fail setting picked on the pause card, if it is another one.
    fn picked_fail(&self) -> Option<FailSetting> {
        self.pick.fail.filter(|f| *f != self.preset.fail)
    }
}

impl GameplayScreen {
    /// Simfile chart indices of the levels to choose from, easiest first.
    pub(super) fn levels(&self) -> Vec<usize> {
        charts_by_meter(&self.meta.summary.charts, ChartStyle::for_mode(self.mode))
            .iter()
            .map(|c| c.index)
            .collect()
    }

    /// Where player `p`'s chart is in `levels`; `None` when there is nothing
    /// to choose (one level, or the player's song is over).
    fn level_of(&self, p: usize, levels: &[usize]) -> Option<usize> {
        let pl = &self.players[p];
        if levels.len() < 2 || pl.session.is_stopped() {
            return None;
        }
        levels.iter().position(|i| *i == pl.chart_index)
    }

    /// Player `p`'s rows, top to bottom (none once their song is over).
    /// Alone they are stacked; with more players each has a line of their
    /// own and the shared speed comes last.
    fn rows_of(&self, p: usize, levels: &[usize]) -> Vec<Row> {
        if self.practice.is_some() {
            return Row::PRACTICE.to_vec();
        }
        if self.players[p].session.is_stopped() {
            return Vec::new();
        }
        let mut rows = if self.players.len() == 1 {
            vec![Row::Level, Row::Speed, Row::Fail, Row::FastSlow]
        } else {
            vec![Row::Level, Row::Fail, Row::FastSlow, Row::Speed]
        };
        if self.level_of(p, levels).is_none() {
            rows.remove(0);
        }
        if self.can_practice {
            rows.push(Row::Practice);
        }
        rows
    }

    pub(super) fn row_at(&self, p: usize, levels: &[usize]) -> Option<Row> {
        let c = self.players[p].pick.cursor?;
        self.rows_of(p, levels).get(c).copied()
    }

    /// The song's speed as picked, or as it is.
    pub(super) fn speed_pick(&self) -> f64 {
        self.tempo.picked.map_or(self.music_rate, |(r, _)| r)
    }

    /// The card opens (or closes): nobody is on a row, nothing is picked.
    pub(super) fn pick_from_now(&mut self) {
        self.tempo.picked = None;
        for pl in &mut self.players {
            pl.pick = Picks::default();
            // Nothing to spoil in a practice: straight on the first row.
            pl.pick.cursor = self.practice.is_some().then_some(0);
        }
    }

    /// Start leaves the song to practice the part it was paused in: someone
    /// is on that row.
    pub(super) fn practice_picked(&self) -> Option<PracticeRequest> {
        let levels = self.levels();
        let mut all = 0..self.players.len();
        if !all.any(|p| self.row_at(p, &levels) == Some(Row::Practice)) {
            return None;
        }
        let chart = |p: usize| self.picked_level(p).unwrap_or(self.players[p].chart_index);
        Some(PracticeRequest {
            play: PlayRequest {
                song: self.request.song,
                charts: (0..self.players.len()).map(chart).collect(),
            },
            upto: Some(self.reached()),
            speed: self.speed_pick(),
        })
    }

    /// An arrow pressed by player `p` (0-based) on the pause card.
    pub(super) fn pause_arrow(&mut self, p: usize, a: Action, now: f64) {
        if p >= self.players.len() {
            return;
        }
        let levels = self.levels();
        let dir = match a {
            Action::Left => -1,
            Action::Right => 1,
            _ => {
                let n = self.rows_of(p, &levels).len();
                let pick = &mut self.players[p].pick;
                pick.walk(a, n);
                if self.practice.is_some() {
                    pick.cursor.get_or_insert(0);
                }
                return;
            }
        };
        match self.row_at(p, &levels) {
            Some(Row::Level) => {
                if let Some(current) = self.level_of(p, &levels) {
                    self.players[p].pick.step_level(dir, levels.len(), current);
                }
            }
            Some(Row::Speed) => {
                self.tempo.picked = Some((speed::step(self.speed_pick(), dir), now));
            }
            Some(Row::Fail) => {
                let current = self.players[p].preset.fail;
                self.players[p].pick.step_fail(dir, current);
            }
            Some(Row::FastSlow) => {
                let flip = &mut self.players[p].pick.flip_fast_slow;
                *flip = !*flip;
            }
            Some(row) => {
                if let Some(practice) = &mut self.practice {
                    match row {
                        Row::Section => practice.shift(dir),
                        Row::Length => practice.resize(dir),
                        Row::Clap => practice.flip_clap(),
                        _ => {}
                    }
                }
            }
            None => {}
        }
    }

    /// Player `p`'s newly picked chart, if they changed it.
    pub(super) fn picked_level(&self, p: usize) -> Option<usize> {
        let levels = self.levels();
        let current = self.level_of(p, &levels)?;
        self.players[p].pick.change(current).map(|s| levels[s])
    }

    fn speed_picked(&self) -> bool {
        self.speed_pick() != self.music_rate
    }

    /// Resuming changes something.
    pub(super) fn picks_change_anything(&self) -> bool {
        self.speed_picked()
            || (0..self.players.len()).any(|p| {
                let pl = &self.players[p];
                self.picked_level(p).is_some()
                    || pl.picked_fail().is_some()
                    || pl.pick.flip_fast_slow
            })
    }

    /// Resuming means someone's score won't be saved.
    pub(super) fn picks_unsave(&self) -> bool {
        (0..self.players.len())
            .any(|p| self.picked_level(p).is_some() && !self.players[p].untouched())
    }

    /// The card's warning about that. With more players it names whose score
    /// is lost: the others' still count.
    pub(super) fn unsaved_line(&self) -> String {
        let whose = if self.players.len() == 1 {
            "this song's score".to_string()
        } else {
            let who: Vec<String> = (0..self.players.len())
                .filter(|p| self.picked_level(*p).is_some() && !self.players[*p].untouched())
                .map(|p| format!("P{}", p + 1))
                .collect();
            format!("the score of {}", who.join(", "))
        };
        format!("Changing mid-song: {whose} won't be saved")
    }

    /// Fail settings picked on the pause card take effect as the song
    /// resumes, and are kept as on the Modifiers screen.
    pub(super) fn change_fails(&mut self, ctx: &mut Ctx) {
        for p in 0..self.players.len() {
            let seed = shuffle_seed(&self.meta, p);
            let pl = &mut self.players[p];
            let Some(fail) = pl.picked_fail() else {
                continue;
            };
            log::info!("{}: when you fail: {}", pl.preset.name, fail.label());
            pl.preset.fail = fail;
            pl.session.life.set_mode(fail_mode(fail));
            pl.drop = (fail == FailSetting::DropLevel && !pl.fail_handled)
                .then(|| {
                    let index = pl.chart_index;
                    ReadyChart::easier(&self.simfile, index, self.columns, &pl.mods, seed)
                })
                .flatten();
            let Some(session) = ctx.session.as_mut() else {
                continue;
            };
            if session.traditional {
                ctx.player_options[p.min(3)].fail = Some(fail);
            }
            let Some(preset) = session.presets.get_mut(p) else {
                continue;
            };
            preset.fail = fail;
            let traditional = session.traditional;
            if !traditional && !ctx.keep_guest(p) {
                let side = json!(pl.preset.play_style.key());
                let patch = Map::from_iter([
                    ("play_style".to_string(), side),
                    ("fail".to_string(), json!(fail.key())),
                ]);
                let name = &pl.preset.name;
                match ctx.store.launcher_update(name, &patch) {
                    Ok(_) => ctx.launchers_changed = true,
                    Err(e) => log::warn!("couldn't save preset {name:?}: {e}"),
                }
            }
        }
    }

    /// The same for FAST / SLOW.
    pub(super) fn change_fast_slow(&mut self, ctx: &mut Ctx) {
        let usual = ctx.store.settings().video.fast_slow;
        for p in 0..self.players.len() {
            let pl = &mut self.players[p];
            if !std::mem::take(&mut pl.pick.flip_fast_slow) {
                continue;
            }
            let on = !pl.preset.fast_slow.unwrap_or(usual);
            // The same as in Settings isn't a choice of its own.
            let own = (on != usual).then_some(on);
            pl.preset.fast_slow = own;
            let Some(session) = ctx.session.as_mut() else {
                continue;
            };
            if session.traditional {
                ctx.player_options[p.min(3)].fast_slow = own;
            }
            let Some(preset) = session.presets.get_mut(p) else {
                continue;
            };
            preset.fast_slow = own;
            let traditional = session.traditional;
            if !traditional && !ctx.keep_guest(p) {
                let side = json!(pl.preset.play_style.key());
                let patch = Map::from_iter([
                    ("play_style".to_string(), side),
                    ("fast_slow".to_string(), json!(own)),
                ]);
                let name = &pl.preset.name;
                match ctx.store.launcher_update(name, &patch) {
                    Ok(_) => ctx.launchers_changed = true,
                    Err(e) => log::warn!("couldn't save preset {name:?}: {e}"),
                }
            }
        }
    }

    /// The song's busiest part loops beside the card, at the speed picked,
    /// while someone is on the Song speed row.
    pub(super) fn update_busiest(&mut self, ctx: &Ctx) {
        if self.practice.is_some() {
            self.update_section_preview(ctx);
            return;
        }
        let levels = self.levels();
        let on = matches!(self.state, State::Paused)
            && !self.tempo.waiting()
            && (0..self.players.len()).any(|p| self.row_at(p, &levels) == Some(Row::Speed));
        if !on {
            self.busiest.hide(ctx);
            return;
        }
        let lanes = (0..self.players.len())
            .filter(|p| !self.players[*p].session.is_stopped())
            .map(|p| self.preview_lane(ctx, p))
            .collect();
        let shown = busiest::Shown {
            lanes,
            columns: self.columns,
            rate: self.speed_pick(),
            music: self.meta.music.clone(),
            part: None,
        };
        let (players, song, columns) = (&self.players, &self.simfile, self.columns);
        self.busiest.show(ctx, shown, |l| {
            let pl = &players[l.player - 1];
            if l.chart == pl.chart_index {
                return Some((pl.chart.notes.clone(), pl.timing.clone()));
            }
            let chart = song.charts.get(l.chart)?;
            let mut notes = chart.notes.clone();
            transform_notes(&mut notes, columns, &l.mods, 0x5EED);
            Some((notes, chart.timing(song).clone()))
        });
        self.busiest.update(ctx);
    }

    /// Player `p`'s steps beside the card, of the level picked.
    pub(super) fn preview_lane(&self, ctx: &Ctx, p: usize) -> busiest::Lane {
        let pl = &self.players[p];
        busiest::Lane {
            player: p + 1,
            chart: self.picked_level(p).unwrap_or(pl.chart_index),
            speed: speed_mod(&pl.preset),
            mods: pl.mods.clone(),
            skin: self.skin_name(ctx, p),
        }
    }

    /// The busiest part beside the card `r`: on the right for one player,
    /// else half the players' steps on each side.
    pub(super) fn draw_busiest(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let n = self.players.len();
        let ahead = super::arrows_ahead(n, self.columns);
        let gap = 24.0;
        let w = busiest::PANEL_W.min(r.x - gap * 2.0);
        let left = Rect::new(r.x - gap - w, 40.0, w, H - 80.0);
        let right = Rect::new(r.x + r.w + gap, 40.0, w, H - 80.0);
        if n == 1 {
            self.busiest.draw(ctx, frame, right, 0..1, ahead);
            return;
        }
        let shown = self.busiest.len();
        let half = shown.div_ceil(2);
        self.busiest.draw(ctx, frame, left, 0..half, ahead);
        self.busiest.draw(ctx, frame, right, half..shown, ahead);
    }

    // ---- drawing ---------------------------------------------------------

    pub(super) fn pause_width(&self) -> f32 {
        if self.players.len() == 1 {
            640.0
        } else {
            980.0
        }
    }

    /// Every row's place from `y` down between `x` and `x + w`: whose it is
    /// (`None`: everyone's), what it is and where; then the bottom.
    fn pause_layout(&self, x: f32, y: f32, w: f32) -> (Vec<(Option<usize>, Row, Rect)>, f32) {
        let levels = self.levels();
        let h = ROW - 10.0;
        let mut out = Vec::new();
        let mut y = y;
        if self.players.len() == 1 {
            for row in self.rows_of(0, &levels) {
                out.push((Some(0), row, Rect::new(x, y, w, h)));
                y += ROW;
            }
            return (out, y);
        }
        let mut any = false;
        for p in 0..self.players.len() {
            let rows = self.rows_of(p, &levels);
            let own: Vec<Row> = rows
                .into_iter()
                .filter(|r| !matches!(r, Row::Speed | Row::FastSlow | Row::Practice))
                .collect();
            if own.is_empty() {
                continue;
            }
            any = true;
            let (cx, cw) = (x + TAG_W, w - TAG_W);
            let each = (cw - 12.0 * (own.len() - 1) as f32) / own.len() as f32;
            for (i, row) in own.into_iter().enumerate() {
                let r = Rect::new(cx + i as f32 * (each + 12.0), y, each, h);
                out.push((Some(p), row, r));
            }
            y += ROW;
        }
        if any {
            // FAST / SLOW: one line, a place for each player.
            let n = self.players.len();
            let each = (w - NAME_W - 12.0 * (n - 1) as f32) / n as f32;
            for p in (0..n).filter(|p| !self.rows_of(*p, &levels).is_empty()) {
                let rx = x + NAME_W + p as f32 * (each + 12.0);
                out.push((Some(p), Row::FastSlow, Rect::new(rx, y, each, h)));
            }
            y += ROW;
            out.push((None, Row::Speed, Rect::new(x, y, w, h)));
            y += ROW;
            if self.can_practice {
                out.push((None, Row::Practice, Rect::new(x, y, w, h)));
                y += ROW;
            }
        }
        (out, y)
    }

    /// Height the rows need on the pause card (0: no rows).
    pub(super) fn pause_rows_height(&self) -> f32 {
        match self.pause_layout(0.0, 0.0, 100.0) {
            (rows, _) if rows.is_empty() => 0.0,
            (_, bottom) => bottom + HINT,
        }
    }

    /// The rows, from `y` down between `x` and `x + w`.
    pub(super) fn draw_pause_rows(&self, ctx: &Ctx, frame: &mut Frame<'_>, x: f32, y: f32, w: f32) {
        let f = &ctx.fonts;
        let levels = self.levels();
        let alone = self.players.len() == 1;
        let (rows, bottom) = self.pause_layout(x, y, w);
        let mut tagged = None;
        if let Some((_, _, r)) = rows.iter().find(|r| !alone && r.1 == Row::FastSlow) {
            let cy = r.y + r.h * 0.5;
            let name = FAST_SLOW;
            ui::spaced(
                frame,
                f.bold,
                name,
                x,
                cy,
                22.0,
                2.0,
                pal().text,
                Align::Left,
            );
        }
        for (owner, row, r) in rows {
            // Who is on this row (the first, on the shared one).
            let on = match owner {
                Some(p) => (self.row_at(p, &levels) == Some(row)).then_some(p),
                None => (0..self.players.len()).find(|p| self.row_at(*p, &levels) == Some(row)),
            };
            let cy = r.y + r.h * 0.5;
            if let Some(p) = owner.filter(|p| !alone && row != Row::FastSlow && tagged != Some(*p))
            {
                tagged = Some(p);
                let (tag, pc) = (format!("P{}", p + 1), player_color(p + 1));
                ui::label(frame, f.heavy, &tag, x, cy, 26.0, pc, Align::Left);
            }
            frame.round_rect(r, 12.0, pal().text.with_alpha(0.07));
            if let Some(p) = on {
                let color = if alone {
                    pal().accent
                } else {
                    player_color(p + 1)
                };
                frame.round_border(r, 12.0, 2.5, color);
            }
            let more = match row {
                Row::Level => self.draw_level(ctx, frame, owner.unwrap_or(0), &levels, r),
                Row::Speed => {
                    let on: Vec<usize> = (0..self.players.len())
                        .filter(|p| !alone && self.row_at(*p, &levels) == Some(row))
                        .collect();
                    self.draw_speed(ctx, frame, r, &on)
                }
                Row::Fail => self.draw_fail(ctx, frame, owner.unwrap_or(0), r),
                Row::FastSlow => self.draw_fast_slow(ctx, frame, owner.unwrap_or(0), r),
                _ => Self::draw_practice_row(ctx, frame, r),
            };
            // Start is what works on the practice row.
            if on.is_some() && row != Row::Practice {
                for (dir, cx, more) in [
                    (Dir::Left, r.x + 26.0, more[0]),
                    (Dir::Right, r.x + r.w - 26.0, more[1]),
                ] {
                    let color = if more { pal().text } else { pal().faint };
                    ui::tri(frame, [cx, cy], 20.0, dir, color);
                }
            }
        }
        let open = self.players.iter().any(|p| p.pick.cursor.is_some());
        let start = self.practice_picked().is_some();
        self.draw_pause_hint(ctx, frame, bottom + 14.0, open, start);
    }

    /// A row's name on the left.
    fn row_name(ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, name: &str, color: Color) {
        let (x, cy) = (r.x + 52.0, r.y + r.h * 0.5);
        ui::spaced(
            frame,
            ctx.fonts.bold,
            name,
            x,
            cy,
            22.0,
            2.0,
            color,
            Align::Left,
        );
    }

    /// Player `p`'s difficulty. These return whether Left and Right have
    /// anywhere to go.
    fn draw_level(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        p: usize,
        levels: &[usize],
        r: Rect,
    ) -> [bool; 2] {
        let f = &ctx.fonts;
        let sel = self.players[p].pick.level;
        let sel = sel.or_else(|| self.level_of(p, levels)).unwrap_or(0);
        let charts = &self.meta.summary.charts;
        let Some(c) = charts.iter().find(|c| c.index == levels[sel]) else {
            return [false; 2];
        };
        let name = c.difficulty.as_str().to_uppercase();
        Self::row_name(ctx, frame, r, &name, difficulty_color(c.difficulty));
        // StepStream's rating first and bright, the pack's number dimmer.
        let (mut rx, cy) = (r.x + r.w - 52.0, r.y + r.h * 0.5);
        let mut big = c.meter.to_string();
        if let Some(x10) = c.rating_x10 {
            let dim = pal().text_dim;
            ui::label(frame, f.semi, &big, rx, cy, 22.0, dim, Align::Right);
            rx -= frame.measure_text(f.semi, &big, 22.0)[0] + 16.0;
            let level = f64::from(x10) / 10.0;
            let (o, _, _) = crate::skill::at_rate((level, level, level), self.speed_pick());
            big = format!("{o:.1}");
        }
        ui::label(frame, f.heavy, &big, rx, cy, 30.0, pal().text, Align::Right);
        [sel > 0, sel + 1 < levels.len()]
    }

    /// The song's speed and BPM, and who (of 2-4 players) is on the row.
    fn draw_speed(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, on: &[usize]) -> [bool; 2] {
        let f = &ctx.fonts;
        Self::row_name(ctx, frame, r, "SONG SPEED", pal().text);
        let s = self.speed_pick();
        let (rx, cy) = (r.x + r.w - 52.0, r.y + r.h * 0.5);
        let text = speed::label(s);
        ui::label(
            frame,
            f.heavy,
            &text,
            rx,
            cy,
            30.0,
            pal().text,
            Align::Right,
        );
        let bpm = format!("{} BPM", self.meta.bpm_label_at(s));
        let bx = rx - frame.measure_text(f.heavy, &text, 30.0)[0] - 16.0;
        let name_r = r.x + 52.0 + ui::spaced_width(frame, f.bold, "SONG SPEED", 22.0, 2.0);
        let name_r = ui::player_chips(frame, f, on, name_r + 18.0, cy, 28.0);
        let room = bx - name_r;
        let px = super::versus::shrink(frame, f.semi, &bpm, 20.0, room - 16.0);
        ui::label(
            frame,
            f.semi,
            &bpm,
            bx,
            cy,
            px,
            pal().text_dim,
            Align::Right,
        );
        [speed::step(s, -1) < s, speed::step(s, 1) > s]
    }

    /// The way to practice this part.
    fn draw_practice_row(ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) -> [bool; 2] {
        Self::row_name(ctx, frame, r, "PRACTICE THIS PART", pal().text);
        let (rx, cy) = (r.x + r.w - 52.0, r.y + r.h * 0.5);
        let dim = pal().text_dim;
        let note = "on a loop";
        ui::label(frame, ctx.fonts.semi, note, rx, cy, 20.0, dim, Align::Right);
        [false; 2]
    }

    /// Player `p`'s "When you fail".
    fn draw_fail(&self, ctx: &Ctx, frame: &mut Frame<'_>, p: usize, r: Rect) -> [bool; 2] {
        let pl = &self.players[p];
        let name = if self.players.len() == 1 {
            "WHEN YOU FAIL"
        } else {
            "FAIL"
        };
        Self::row_name(ctx, frame, r, name, pal().text);
        let (rx, cy) = (r.x + r.w - 52.0, r.y + r.h * 0.5);
        let text = pl.pick.fail.unwrap_or(pl.preset.fail).label();
        ui::label(
            frame,
            ctx.fonts.heavy,
            text,
            rx,
            cy,
            24.0,
            pal().text,
            Align::Right,
        );
        [true; 2]
    }

    /// Player `p`'s FAST / SLOW; with more players, whose it is.
    fn draw_fast_slow(&self, ctx: &Ctx, frame: &mut Frame<'_>, p: usize, r: Rect) -> [bool; 2] {
        let f = &ctx.fonts;
        let pl = &self.players[p];
        let cy = r.y + r.h * 0.5;
        // The players' places are narrow, so closer to the arrows there.
        let (inset, px) = if self.players.len() == 1 {
            Self::row_name(ctx, frame, r, FAST_SLOW, pal().text);
            (52.0, 24.0)
        } else {
            let (tag, pc) = (format!("P{}", p + 1), player_color(p + 1));
            ui::label(frame, f.heavy, &tag, r.x + 42.0, cy, 20.0, pc, Align::Left);
            (42.0, 21.0)
        };
        let usual = ctx.store.settings().video.fast_slow;
        let on = pl.preset.fast_slow.unwrap_or(usual) != pl.pick.flip_fast_slow;
        let text = if on { "On" } else { "Off" };
        let rx = r.x + r.w - inset;
        ui::label(frame, f.heavy, text, rx, cy, px, pal().text, Align::Right);
        [true; 2]
    }

    /// The arrows that work now.
    fn draw_pause_hint(&self, ctx: &Ctx, frame: &mut Frame<'_>, cy: f32, open: bool, start: bool) {
        let f = &ctx.fonts;
        let parts: &[(&[Dir], &str)] = if start {
            &[(&[Dir::Up, Dir::Down], "move")]
        } else if open {
            &[
                (&[Dir::Left, Dir::Right], "change"),
                (&[Dir::Up, Dir::Down], "move"),
            ]
        } else if self.levels().len() > 1 && self.can_practice {
            &[(
                &[Dir::Down],
                "change difficulty, speed and more, or practice",
            )]
        } else if self.levels().len() > 1 {
            &[(&[Dir::Down], "change difficulty, speed and more")]
        } else if self.can_practice {
            &[(&[Dir::Down], "change speed and more, or practice")]
        } else {
            &[(&[Dir::Down], "change speed and more")]
        };
        let (px, gap) = (20.0, 28.0);
        let cap_w = |dirs: &[Dir]| 18.0 + 26.0 * dirs.len() as f32;
        let total: f32 = parts
            .iter()
            .map(|(d, t)| cap_w(d) + 10.0 + frame.measure_text(f.semi, t, px)[0])
            .sum::<f32>()
            + gap * (parts.len() - 1) as f32;
        let mut hx = W * 0.5 - total * 0.5;
        for (dirs, text) in parts {
            let kw = cap_w(dirs);
            let cap = Rect::new(hx, cy - 17.0, kw, 34.0);
            frame.round_border(cap, 10.0, 2.0, pal().keycap);
            for (i, d) in dirs.iter().enumerate() {
                let cx = hx + 9.0 + 26.0 * (i as f32 + 0.5);
                ui::tri(frame, [cx, cy], 14.0, *d, pal().text);
            }
            hx += kw + 10.0;
            ui::label(frame, f.semi, text, hx, cy, px, pal().text, Align::Left);
            hx += frame.measure_text(f.semi, text, px)[0] + gap;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn down_first_then_up_and_down_walk_the_rows() {
        let mut p = Picks::default();
        // Stepping off the pad: still not on a row.
        p.walk(Action::Up, 3);
        assert_eq!(p.cursor, None);
        for want in [0, 1, 2, 2] {
            p.walk(Action::Down, 3);
            assert_eq!(p.cursor, Some(want));
        }
        p.step_level(-1, 5, 2);
        for want in [Some(1), Some(0), None] {
            p.walk(Action::Up, 3);
            assert_eq!(p.cursor, want);
        }
        // Off the rows, the pick stays.
        assert_eq!(p.change(2), Some(1));
        p.walk(Action::Down, 0);
        assert_eq!(p.cursor, None);
    }

    #[test]
    fn levels_stop_at_the_ends_and_coming_back_is_no_change() {
        let mut p = Picks::default();
        for _ in 0..9 {
            p.step_level(-1, 5, 2);
        }
        assert_eq!(p.change(2), Some(0));
        for _ in 0..9 {
            p.step_level(1, 5, 2);
        }
        assert_eq!(p.change(2), Some(4));
        p.step_level(-1, 5, 2);
        p.step_level(-1, 5, 2);
        assert_eq!(p.change(2), None);
    }

    #[test]
    fn fail_settings_go_round() {
        let mut p = Picks::default();
        p.step_fail(-1, FailSetting::ALL[0]);
        assert_eq!(p.fail, FailSetting::ALL.last().copied());
        p.step_fail(1, FailSetting::ALL[0]);
        assert_eq!(p.fail, Some(FailSetting::ALL[0]));
    }
}
