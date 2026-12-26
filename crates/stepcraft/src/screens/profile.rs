//! A profile in detail (Lee, Dec 25: "make a way to view a player's detailed
//! profile too"): the learned skill and what it makes of the fit labels, the
//! score by difficulty it comes from, how it grew, how fast the player can go
//! pattern by pattern, totals and the last songs.
//!
//! Opened with Down on the launcher's one-player row, or from the wheel's
//! Start menu; Back returns there. Left/Right go through the profiles,
//! Up/Down switch between keyboard and dance pad where a profile has played
//! on both. Nothing here changes anything.

use stepcraft_config::bindings::Action;
use stepcraft_config::{Launcher, Moment, PlayStyle};
use stepcraft_gameplay::abilities::{self, Known, Reading};
use stepcraft_gameplay::flow::FlowConfig;
use stepcraft_gameplay::skill::{Fit, Skill, Verdict, LEARNING_SONGS};
use stepcraft_gameplay::{FlowCommand, FlowController, Screen as FlowScreen};
use stepcraft_render::{Align, Color, FontId, Frame, Rect, Renderer};

use super::menu::look::{self, YELLOW};
use super::Next;
use crate::app::{Ctx, Input};
use crate::theme::{self, pal, H, W};
use crate::ui::{self, hit, Cap, Dir};

pub(super) const HEAD_H: f32 = 130.0;
pub(super) const FOOT_H: f32 = 78.0;
pub(super) const MARGIN: f32 = 56.0;
const GAP: f32 = 24.0;
/// The three columns' widths.
const COLUMNS: [f32; 3] = [500.0, 640.0, 620.0];
/// How dark the panels are over the visualizer.
pub(super) const SHADE: f32 = 0.8;
pub(super) const PAD: f32 = 26.0;
/// Last songs listed.
const RECENT: usize = 6;
/// The slowest and fastest speed on the bars (steps a second).
const SPEEDS: (f64, f64) = (1.0, 16.0);
const WHITE: Color = Color::WHITE;
const RED: Color = Color::hex(0xFF6B6B);

/// Where Back goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    Launcher,
    Wheel,
}

/// One of the last songs.
struct Recent {
    title: String,
    level: f64,
    accuracy: f64,
    failed: bool,
    /// How it fits the player now.
    fit: Fit,
    /// Left out of the skill (discarded or held).
    out: bool,
}

/// What is shown of one profile on one input.
struct View {
    skill: Skill,
    keyboard: bool,
    /// It has plays on the other input, too.
    both: bool,
    /// Every moment the skill learned from.
    moments: Vec<Moment>,
    history: Vec<f64>,
    abilities: Vec<Reading>,
    recent: Vec<Recent>,
    /// Songs, sessions, steps, and steps today.
    totals: [u64; 4],
}

impl View {
    /// `keyboard`: the input to show, else what was played last.
    fn new(ctx: &Ctx, l: &Launcher, keyboard: Option<bool>) -> View {
        let profile = ctx.store.profile();
        let keyboard = keyboard.unwrap_or_else(|| crate::skill::on_keyboard(l));
        let all = crate::skill::plays_for(profile, l, stepcraft_config::now_unix());
        let plays: Vec<_> = all.iter().filter(|p| p.keyboard == keyboard).collect();
        let e = crate::skill::estimate(profile, l, keyboard);
        let counted = |k: usize| {
            matches!(
                e.verdicts.get(k),
                Some(Verdict::Counted | Verdict::Confirmed)
            )
        };
        let up_close: Vec<_> = plays
            .iter()
            .enumerate()
            .filter(|(k, _)| counted(*k))
            .filter_map(|(_, p)| p.moments.as_deref())
            .collect();
        let recent = plays
            .iter()
            .enumerate()
            .rev()
            .take(RECENT)
            .map(|(k, p)| {
                let id = p.chart.split('|').next().unwrap_or_default();
                let known = ctx.library.songs.iter().find(|m| m.summary.id == id);
                let level = f64::from(p.overall);
                Recent {
                    title: known.map_or_else(
                        || id.rsplit('/').next().unwrap_or(id).to_string(),
                        |m| m.summary.title.clone(),
                    ),
                    level,
                    accuracy: f64::from(p.accuracy),
                    failed: p.failed,
                    fit: e.skill.fit(level),
                    out: !counted(k),
                }
            })
            .collect();
        let today = crate::localtime::play_day();
        let totals = profile.players.get(&l.name).map_or([0; 4], |d| {
            [
                d.plays_total.into(),
                d.sessions_total.into(),
                d.steps_total,
                profile.steps_today(&l.name, &today).into(),
            ]
        });
        View {
            skill: e.skill,
            keyboard,
            both: all.iter().any(|p| p.keyboard != keyboard),
            moments: up_close
                .iter()
                .flat_map(|m| m.moments.iter().copied())
                .collect(),
            abilities: abilities::read(up_close.iter().copied()),
            history: e.history,
            recent,
            totals,
        }
    }
}

pub struct ProfileScreen {
    profiles: Vec<Launcher>,
    at: usize,
    view: View,
    from: From,
    flow: FlowController,
}

impl ProfileScreen {
    /// Opens on profile `name`.
    pub fn new(ctx: &mut Ctx, name: &str, from: From) -> Self {
        // Guest has nothing to show.
        let mut profiles: Vec<Launcher> = ctx
            .store
            .launchers_sorted()
            .into_iter()
            .filter(|l| !l.guest())
            .cloned()
            .collect();
        if profiles.is_empty() {
            profiles.push(ctx.store.default_launcher().clone());
        }
        let at = profiles.iter().position(|l| l.name == name).unwrap_or(0);
        ProfileScreen {
            view: View::new(ctx, &profiles[at], None),
            profiles,
            at,
            from,
            flow: FlowController::new(FlowConfig::default()),
        }
    }

    fn turn(&mut self, ctx: &Ctx, by: isize) {
        let n = self.profiles.len() as isize;
        if n > 1 {
            self.at = (self.at as isize + by).rem_euclid(n) as usize;
            self.view = View::new(ctx, &self.profiles[self.at], None);
        }
    }

    fn switch_input(&mut self, ctx: &Ctx) {
        if self.view.both {
            let keyboard = !self.view.keyboard;
            self.view = View::new(ctx, &self.profiles[self.at], Some(keyboard));
        }
    }

    fn back(&self, ctx: &mut Ctx) -> Next {
        match self.from {
            From::Launcher => {
                ctx.menu_focus = Some(self.profiles[self.at].name.clone());
                Next::Menu
            }
            From::Wheel => Next::Wheel,
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], r: &mut Renderer) -> Next {
        ctx.update_visualizer(r);
        for i in inputs {
            match self
                .flow
                .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
            {
                Some(FlowCommand::QuitGame) => return Next::Quit,
                Some(FlowCommand::Back | FlowCommand::PlaySong) => return self.back(ctx),
                _ => {}
            }
            if !i.pressed {
                continue;
            }
            match i.action {
                Action::Left => self.turn(ctx, -1),
                Action::Right => self.turn(ctx, 1),
                Action::Up | Action::Down => self.switch_input(ctx),
                _ => {}
            }
        }
        if let Some(FlowCommand::QuitGame) = self.flow.update(FlowScreen::Wheel, ctx.now) {
            return Next::Quit;
        }
        let scroll = ctx.pointer.take_scroll();
        if scroll != 0 {
            self.turn(ctx, scroll.signum() as isize);
        }
        if ctx.pointer.take_right_click() {
            return self.back(ctx);
        }
        if let Some(c) = ctx.pointer.take_click() {
            if arrow(false).contains(c) {
                self.turn(ctx, -1);
            } else if arrow(true).contains(c) {
                self.turn(ctx, 1);
            } else if input_box().contains(c) {
                self.switch_input(ctx);
            }
        }
        Next::Stay
    }

    // ---- drawing ------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        super::menu::draw_backdrop(ctx, frame);
        self.draw_header(ctx, frame);
        let top = HEAD_H + GAP;
        let h = H - FOOT_H - GAP - top;
        let mut x = MARGIN;
        let [left, middle, right] = COLUMNS.map(|w| {
            let r = Rect::new(x, top, w, h);
            x += w + GAP;
            r
        });
        // The top `first` pixels of a column, and the rest under them.
        let split = |r: Rect, first: f32| {
            (
                Rect::new(r.x, r.y, r.w, first),
                Rect::new(r.x, r.y + first + GAP, r.w, r.h - first - GAP),
            )
        };
        let (skill, rest) = split(left, 236.0);
        let (fits, totals) = split(rest, 344.0);
        self.draw_skill(ctx, frame, skill);
        self.draw_fits(ctx, frame, fits);
        self.draw_totals(ctx, frame, totals);
        let (scores, history) = split(middle, 540.0);
        self.draw_scores(ctx, frame, scores);
        self.draw_history(ctx, frame, history);
        let (limits, recent) = split(right, 512.0);
        self.draw_limits(ctx, frame, limits);
        self.draw_recent(ctx, frame, recent);
        self.draw_footer(ctx, frame);
        ui::quit_hold(frame, ctx, self.flow.quit_progress(ctx.now));
    }

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let l = &self.profiles[self.at];
        frame.rect(
            Rect::new(0.0, 0.0, W, HEAD_H),
            look::NEAR_BLACK.with_alpha(SHADE),
        );
        let mut x = MARGIN;
        if self.profiles.len() > 1 {
            for right in [false, true] {
                let r = arrow(right);
                let dir = if right { Dir::Right } else { Dir::Left };
                let on = hit(ctx.pointer.pos, r);
                let c = if on { YELLOW } else { WHITE };
                ui::tri(frame, [r.x + r.w * 0.5, r.y + r.h * 0.5], 34.0, dir, c);
            }
            x = arrow(true).x + arrow(true).w + 24.0;
        }
        let cy = HEAD_H * 0.5;
        let (px, name) = look::fit(frame, f, &l.name, &[104.0, 84.0, 68.0], 900.0);
        look::text(frame, f, &name, x, cy, px, WHITE, Align::Left);
        x += look::text_w(frame, f, &name, px) + 36.0;
        let levels = if l.adaptive() {
            "Levels follow the skill".to_string()
        } else {
            format!(
                "Levels set to {} \u{b7} {} \u{b7} {}",
                l.min, l.nominal, l.max
            )
        };
        for (y, s) in [
            (cy - 15.0, format!("Speed {}", l.speed_mod)),
            (cy + 15.0, levels),
        ] {
            text(frame, f.medium, &s, x, y, 20.0, pal().text, Align::Left);
        }
        // What it was played on. With plays on both, both show, the
        // keyboard on the left.
        let r = input_box();
        let w = r.w * 0.5 - 4.0;
        for keyboard in [true, false] {
            let on = self.view.keyboard == keyboard;
            if !on && !self.view.both {
                continue;
            }
            let left = keyboard && self.view.both;
            let bx = if left { r.x } else { r.x + w + 8.0 };
            let (bg, ink) = if on {
                (theme::player_color(1), WHITE)
            } else {
                (WHITE.with_alpha(0.12), WHITE.with_alpha(0.7))
            };
            frame.rect(Rect::new(bx, r.y, w, r.h), bg);
            let (label, kind) = if keyboard {
                ("KEYBOARD", PlayStyle::Keyboard)
            } else {
                ("DANCE PAD", PlayStyle::Pad)
            };
            let iw = look::play_icons_w(&[kind], 22.0) + 11.0;
            let tw = ui::spaced_width(frame, f.xbold, label, 16.0, 1.5);
            let (ix, cy) = (bx + (w - iw - tw) * 0.5, r.y + r.h * 0.5);
            look::play_icons(frame, &[kind], ix, cy, 22.0, ink);
            ui::spaced(
                frame,
                f.xbold,
                label,
                ix + iw,
                cy,
                16.0,
                1.5,
                ink,
                Align::Left,
            );
        }
    }

    fn draw_skill(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let f = &ctx.fonts;
        let s = &self.view.skill;
        let note = match s.songs {
            0 => "No songs yet".into(),
            n if s.learning() => format!("Learning, song {n} of {LEARNING_SONGS}"),
            n => format!("From {n} songs"),
        };
        let y = panel(ctx, frame, r, "SKILL", &note);
        let known = s.songs > 0;
        let none = WHITE.with_alpha(0.4);
        let (big, c) = if known {
            (format!("{:.1}", s.overall), WHITE)
        } else {
            ("\u{2014}".into(), none)
        };
        look::text(
            frame,
            f,
            &big,
            r.x + PAD - 6.0,
            y + 74.0,
            176.0,
            c,
            Align::Left,
        );
        let fitness = (known && !self.view.keyboard).then_some(s.fitness);
        let rows = [
            ("TECHNICAL", known.then(|| format!("{:.1}", s.technical))),
            ("FITNESS", fitness.map(|v| format!("{v:.1}"))),
            // What their strong moments reach where nothing is hard.
            ("TOP SCORE", known.then(|| format!("{:.0}%", s.top * 100.0))),
        ];
        for (k, (name, v)) in rows.into_iter().enumerate() {
            let cy = y + 24.0 + k as f32 * 48.0;
            caption(ctx, frame, name, r.x + 264.0, cy);
            let c = if v.is_some() { WHITE } else { none };
            let v = v.unwrap_or_else(|| "\u{2014}".into());
            text(
                frame,
                f.heavy,
                &v,
                r.x + r.w - PAD,
                cy,
                28.0,
                c,
                Align::Right,
            );
        }
    }

    /// What each fit label means for this player.
    fn draw_fits(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let f = &ctx.fonts;
        let s = &self.view.skill;
        let y = panel(ctx, frame, r, "HOW SONGS FIT", "Usual score");
        let step = (r.y + r.h - 14.0 - y) / 5.0;
        let windows = super::gameplay::windows_from(&ctx.store.settings().gameplay);
        for (k, fit) in Fit::ALL.into_iter().enumerate() {
            let cy = y + step * (k as f32 + 0.5);
            ui::fit_face(frame, &ctx.fit_faces, fit, r.x + PAD + 20.0, cy, 40.0, 1.0);
            let name = fit.label();
            text(
                frame,
                f.bold,
                name,
                r.x + PAD + 58.0,
                cy,
                24.0,
                fit_color(fit),
                Align::Left,
            );
            let (lo, hi) = fit.band();
            // The last one goes on for ever.
            let hi = if fit == Fit::LongShot {
                f64::INFINITY
            } else {
                hi
            };
            let (range, middle) = fit_range(s.overall + lo, s.overall + hi);
            text(
                frame,
                f.semi,
                &range,
                r.x + 232.0,
                cy,
                22.0,
                WHITE,
                Align::Left,
            );
            if let Some(m) = middle.filter(|_| s.songs > 0) {
                let score = format!(
                    "{:.0}%",
                    crate::skill::under(s.expected(m), &windows) * 100.0
                );
                let right = r.x + r.w - PAD;
                text(frame, f.semi, &score, right, cy, 22.0, WHITE, Align::Right);
            }
        }
    }

    fn draw_totals(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let y = panel(ctx, frame, r, "PLAYED", "");
        let names = ["SONGS", "SESSIONS", "STEPS", "STEPS TODAY"];
        let cw = (r.w - 2.0 * PAD) * 0.5;
        let rh = (r.y + r.h - 14.0 - y) * 0.5;
        for (k, (name, n)) in names.into_iter().zip(self.view.totals).enumerate() {
            let x = r.x + PAD + (k % 2) as f32 * cw;
            let y = y + (k / 2) as f32 * rh;
            caption(ctx, frame, name, x, y + 8.0);
            text(
                frame,
                ctx.fonts.heavy,
                &thousands(n),
                x,
                y + 36.0,
                28.0,
                WHITE,
                Align::Left,
            );
        }
    }

    /// Accuracy by difficulty: every moment, and the curve of the strong
    /// ones, which is the skill.
    fn draw_scores(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let f = &ctx.fonts;
        let v = &self.view;
        let title = "SCORE BY DIFFICULTY";
        let y = panel(ctx, frame, r, title, "Each dot is 6 seconds");
        if v.moments.is_empty() {
            let why = "Play a few songs to see how your score holds up as they get harder.";
            return empty(ctx, frame, Rect::new(r.x, y, r.w, r.y + r.h - y), why);
        }
        let g = Rect::new(
            r.x + PAD + 46.0,
            y + 6.0,
            r.w - 2.0 * PAD - 46.0,
            r.y + r.h - 68.0 - y,
        );
        let skill = v.skill.overall as f32;
        let (easiest, hardest) = v
            .moments
            .iter()
            .fold((f32::MAX, 0.0f32), |(a, b), m| (a.min(m.0), b.max(m.0)));
        let lo = easiest.min(skill - 3.0).floor().max(0.0);
        let hi = hardest.max(skill + 2.0).ceil();
        let x_of = |level: f32| g.x + g.w * (level.clamp(lo, hi) - lo) / (hi - lo);
        let y_of = |acc: f32| g.y + g.h * (1.0 - acc.clamp(0.0, 1.0));
        for p in [0, 25, 50, 75, 100] {
            grid_line(ctx, frame, g, y_of(p as f32 / 100.0), &format!("{p}%"));
        }
        // Where the skill puts Solid.
        let (a, b) = Fit::Solid.band();
        let (a, b) = (x_of(skill + a as f32), x_of(skill + b as f32));
        let solid = fit_color(Fit::Solid);
        for x in [a, b] {
            frame.rect(Rect::new(x - 0.5, g.y, 1.0, g.h), solid.with_alpha(0.7));
        }
        let low = g.y + g.h - 16.0;
        let mid = 0.5 * (a + b);
        text(frame, f.semi, "Solid", mid, low, 17.0, solid, Align::Center);
        let soft = soft();
        let every = if hi - lo > 14.0 { 2 } else { 1 };
        for level in (lo as i32..=hi as i32).filter(|l| l % every == 0) {
            let (x, y) = (x_of(level as f32), g.y + g.h + 18.0);
            text(
                frame,
                f.medium,
                &level.to_string(),
                x,
                y,
                16.0,
                soft,
                Align::Center,
            );
        }
        text(
            frame,
            f.medium,
            "Difficulty of those 6 seconds",
            g.x + g.w * 0.5,
            g.y + g.h + 44.0,
            16.0,
            soft,
            Align::Center,
        );
        for m in &v.moments {
            let dot = Rect::new(x_of(m.0) - 2.0, y_of(m.1) - 2.0, 4.0, 4.0);
            frame.rect(dot, WHITE.with_alpha(0.34));
        }
        let n = 48;
        let curve: Vec<[f32; 2]> = (0..=n)
            .map(|i| {
                let level = lo + (hi - lo) * i as f32 / n as f32;
                [x_of(level), y_of(v.skill.strong(level.into()) as f32)]
            })
            .collect();
        ui::polyline(frame, &curve, 3.0, YELLOW);
        frame.rect(Rect::new(g.x + 14.0, low - 1.5, 28.0, 3.0), YELLOW);
        text(
            frame,
            f.semi,
            "Your strong moments",
            g.x + 52.0,
            low,
            17.0,
            YELLOW,
            Align::Left,
        );
    }

    fn draw_history(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let h = &self.view.history;
        let note = if h.len() < 2 {
            String::new()
        } else {
            format!("Last {} songs", h.len())
        };
        let y = panel(ctx, frame, r, "SKILL OVER TIME", &note);
        if h.len() < 2 {
            let whole = Rect::new(r.x, y, r.w, r.y + r.h - y);
            return empty(ctx, frame, whole, "It starts with the second song.");
        }
        let g = Rect::new(
            r.x + PAD + 46.0,
            y + 10.0,
            r.w - 2.0 * PAD - 46.0,
            r.y + r.h - y - 36.0,
        );
        let lo = h.iter().copied().fold(f64::MAX, f64::min).floor();
        let hi = h.iter().copied().fold(f64::MIN, f64::max).ceil();
        let hi = hi.max(lo + 1.0);
        let y_of = |v: f64| g.y + g.h * (1.0 - ((v - lo) / (hi - lo)) as f32);
        let every = ((hi - lo) / 4.0).ceil().max(1.0) as usize;
        for v in (lo as i32..=hi as i32).step_by(every) {
            grid_line(ctx, frame, g, y_of(v.into()), &v.to_string());
        }
        let line: Vec<[f32; 2]> = h
            .iter()
            .enumerate()
            .map(|(i, v)| [g.x + g.w * i as f32 / (h.len() - 1) as f32, y_of(*v)])
            .collect();
        ui::polyline(frame, &line, 3.0, theme::player_color(1));
    }

    /// How fast the player goes, pattern by pattern.
    fn draw_limits(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let f = &ctx.fonts;
        let y = panel(ctx, frame, r, "SPEED LIMITS", "Steps a second");
        let readings = &self.view.abilities;
        let step = (r.y + r.h - 44.0 - y) / readings.len().max(1) as f32;
        let track = Rect::new(r.x + 236.0, 0.0, r.w - 236.0 - 132.0, 2.0);
        let at = |v: f64| {
            let (lo, hi) = (SPEEDS.0.log2(), SPEEDS.1.log2());
            track.x + track.w * ((v.max(0.1).log2() - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
        };
        let (left, right) = (r.x + PAD, r.x + r.w - PAD);
        for (k, a) in readings.iter().enumerate() {
            let cy = y + step * (k as f32 + 0.5);
            let (name, about) = (a.ability.label(), a.ability.about());
            let up = cy - 11.0;
            text(frame, f.bold, name, left, up, 22.0, WHITE, Align::Left);
            text(
                frame,
                f.medium,
                about,
                left,
                cy + 14.0,
                15.0,
                soft(),
                Align::Left,
            );
            if a.known == Known::NotYet {
                let why = "Needs more songs";
                text(frame, f.medium, why, right, cy, 17.0, soft(), Align::Right);
                continue;
            }
            frame.rect(
                Rect {
                    y: cy - 1.0,
                    ..track
                },
                WHITE.with_alpha(0.16),
            );
            let c = if a.known == Known::Well {
                YELLOW
            } else {
                WHITE
            };
            let (lo, hi) = if a.untested {
                (a.limit, SPEEDS.1)
            } else {
                a.range
            };
            let (x0, x1) = (at(lo), at(hi));
            let band = Rect::new(x0, cy - 5.0, (x1 - x0).max(2.0), 10.0);
            frame.rect(band, c.with_alpha(0.35));
            frame.rect(Rect::new(at(a.limit) - 2.0, cy - 13.0, 4.0, 26.0), c);
            let plus = if a.untested { "+" } else { "" };
            let value = format!("{:.1}{plus}", a.limit);
            let vy = if a.spread_ms.is_some() { cy - 9.0 } else { cy };
            text(frame, f.heavy, &value, right, vy, 28.0, c, Align::Right);
            if let Some(ms) = a.spread_ms {
                let ms = format!("\u{b1}{ms:.0} ms");
                text(
                    frame,
                    f.medium,
                    &ms,
                    right,
                    cy + 17.0,
                    15.0,
                    soft(),
                    Align::Right,
                );
            }
        }
        text(
            frame,
            f.medium,
            "The mark is where 6 in 100 steps are missed. White: a rough idea so far.",
            left,
            r.y + r.h - 26.0,
            16.0,
            soft(),
            Align::Left,
        );
    }

    fn draw_recent(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect) {
        let f = &ctx.fonts;
        let y = panel(ctx, frame, r, "LAST SONGS", "Rating and score");
        let whole = Rect::new(r.x, y, r.w, r.y + r.h - y);
        if self.view.recent.is_empty() {
            return empty(ctx, frame, whole, "No songs yet.");
        }
        let step = (whole.h - 14.0) / RECENT as f32;
        let right = r.x + r.w - PAD;
        for (k, s) in self.view.recent.iter().enumerate() {
            let cy = y + step * (k as f32 + 0.5);
            let a = if s.out { 0.5 } else { 1.0 };
            let c = WHITE.with_alpha(a);
            let x = r.x + PAD;
            ui::fit_face(frame, &ctx.fit_faces, s.fit, x + 14.0, cy, 28.0, a);
            let title = theme::fit_text(frame, f.semi, &s.title, 20.0, r.w - 330.0);
            text(frame, f.semi, &title, x + 42.0, cy, 20.0, c, Align::Left);
            let level = format!("{:.1}", s.level);
            let lx = right - 140.0;
            text(frame, f.semi, &level, lx, cy, 20.0, c, Align::Right);
            let (score, c) = if s.out {
                ("Not counted".to_string(), c)
            } else if s.failed {
                ("Failed".to_string(), RED)
            } else {
                (format!("{:.0}%", s.accuracy * 100.0), c)
            };
            text(frame, f.semi, &score, right, cy, 20.0, c, Align::Right);
        }
    }

    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        frame.rect(
            Rect::new(0.0, H - FOOT_H, W, FOOT_H),
            look::NEAR_BLACK.with_alpha(SHADE),
        );
        let mut items: Vec<(Cap<'_>, &str)> = Vec::new();
        if self.profiles.len() > 1 {
            items.push((Cap::LeftRight, "Player"));
        }
        if self.view.both {
            items.push((Cap::UpDown, "Keyboard or dance pad"));
        }
        let back = match self.from {
            From::Launcher => "Launcher",
            From::Wheel => "Songs",
        };
        items.push((Cap::Text("BACK"), back));
        let cy = H - FOOT_H * 0.5;
        let mut x = MARGIN;
        for (cap, what) in items {
            x += ui::keycap(frame, f, x, cy, cap, false, 68.0) + 12.0;
            text(frame, f.body, what, x, cy, 22.0, WHITE, Align::Left);
            x += frame.measure_text(f.body, what, 22.0)[0] + 40.0;
        }
    }
}

use ui::label as text;

/// The header's previous / next arrow.
fn arrow(right: bool) -> Rect {
    let x = MARGIN - 12.0 + if right { 62.0 } else { 0.0 };
    Rect::new(x, HEAD_H * 0.5 - 30.0, 56.0, 60.0)
}

/// KEYBOARD and DANCE PAD in the header.
fn input_box() -> Rect {
    Rect::new(W - MARGIN - 420.0, HEAD_H * 0.5 - 24.0, 420.0, 48.0)
}

/// Quieter text.
pub(super) fn soft() -> Color {
    pal().text.with_alpha(0.75)
}

/// The fit labels' colours, as on Up Next.
fn fit_color(f: Fit) -> Color {
    use super::upnext::Fit as F;
    match f {
        Fit::Snooze => Color::hex(0xB9BBC8),
        Fit::Comfy => F::Comfy.color(),
        Fit::Solid => F::Solid.color(),
        Fit::Spicy => F::Spicy.color(),
        Fit::LongShot => RED,
    }
}

/// A panel with its title and a note on the right; returns where its
/// contents start.
pub(super) fn panel(ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, title: &str, note: &str) -> f32 {
    let f = &ctx.fonts;
    frame.rect(r, Color::BLACK.with_alpha(SHADE));
    let (x, cy) = (r.x + PAD, r.y + 32.0);
    ui::spaced(frame, f.xbold, title, x, cy, 18.0, 2.5, WHITE, Align::Left);
    let right = r.x + r.w - PAD;
    text(frame, f.medium, note, right, cy, 17.0, soft(), Align::Right);
    r.y + 62.0
}

fn caption(ctx: &Ctx, frame: &mut Frame<'_>, s: &str, x: f32, cy: f32) {
    let font: FontId = ctx.fonts.bold;
    ui::spaced(frame, font, s, x, cy, 15.0, 1.5, soft(), Align::Left);
}

/// A graph's thin line across `g` at `y`, named on the left.
fn grid_line(ctx: &Ctx, frame: &mut Frame<'_>, g: Rect, y: f32, name: &str) {
    frame.rect(Rect::new(g.x, y - 0.5, g.w, 1.0), WHITE.with_alpha(0.12));
    let font = ctx.fonts.medium;
    text(frame, font, name, g.x - 12.0, y, 16.0, soft(), Align::Right);
}

/// Why a panel is empty.
pub(super) fn empty(ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, why: &str) {
    let font = ctx.fonts.medium;
    let lines = ui::wrap(frame, font, why, 20.0, r.w - 2.0 * PAD - 40.0);
    let x = r.x + r.w * 0.5;
    let mut cy = r.y + r.h * 0.5 - 14.0 * lines.len() as f32;
    for l in lines {
        text(frame, font, &l, x, cy, 20.0, soft(), Align::Center);
        cy += 28.0;
    }
}

/// The ratings from `lo` to `hi` in words, and the middle of a range with two
/// ends. Nothing is rated below 1.
fn fit_range(lo: f64, hi: f64) -> (String, Option<f64>) {
    if hi <= 1.0 {
        ("none".to_string(), None)
    } else if lo <= 1.0 {
        (format!("under {hi:.1}"), None)
    } else if hi.is_infinite() {
        (format!("over {lo:.1}"), None)
    } else {
        (format!("{lo:.1} to {hi:.1}"), Some(0.5 * (lo + hi)))
    }
}

/// 12345 as "12,345".
pub(super) fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_numbers_get_commas() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(12_345), "12,345");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn fits_are_told_from_1_up() {
        let inf = f64::INFINITY;
        assert_eq!(fit_range(-inf, 5.2).0, "under 5.2");
        assert_eq!(fit_range(5.2, 7.2), ("5.2 to 7.2".into(), Some(6.2)));
        assert_eq!(fit_range(11.2, inf).0, "over 11.2");
        // A beginner at 2.0.
        assert_eq!(fit_range(-inf, -1.5).0, "none");
        assert_eq!(fit_range(0.5, 2.5).0, "under 2.5");
    }

    #[test]
    fn the_columns_fill_the_screen() {
        let w: f32 = COLUMNS.iter().sum::<f32>() + 2.0 * GAP + 2.0 * MARGIN;
        assert_eq!(w, W);
    }
}
