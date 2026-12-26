//! How training looks: the hub, a run and the summary, all on the same
//! stage.

use stepcraft_chart::NoteKind;
use stepcraft_gameplay::training::{Foot, Intro, Know, Lesson, Level, PhraseKind, Section};
use stepcraft_gameplay::TapJudgment;
use stepcraft_music::Layer;
use stepcraft_render::{
    dance_rotation, Align, Color, Frame, HoldState, LaneView, NoteView, NotefieldView, Rect, Scene,
    ScenePart,
};

use super::backdrop::Kind;
use super::city::{City, Look};
use super::{After, Course};
use super::{At, Live, Pause, Playing, Summary, TrainingScreen, Way, AFTER, PAUSES, WAYS};
use crate::app::Ctx;
use crate::screens::gameplay::{word_neon, JUDGMENT_SECONDS};
use crate::screens::menu::look::{self, Slab};
use crate::theme::{self, judgment_color, player_color, Fonts, H, W};
use crate::ui::{self, Cap};

const WHITE: Color = Color::WHITE;
const GOLD: Color = Color::hex(0xFFD24A);
const CYAN: Color = Color::hex(0x35D9FF);
const PINK: Color = Color::hex(0xFF5C9E);

/// The notefield.
const LANE: f32 = 128.0;
const FIELD_X: f32 = 480.0;
const RECEPTOR_Y: f32 = 190.0;
/// The middle of everything right of the field.
const SIDE_X: f32 = 1380.0;
const PAD: Rect = Rect::new(900.0, 312.0, 960.0, 760.0);

/// The summary's towers grow from here to there (s after it opens), and
/// from [`GROWN_AFTER`] on it can be left.
const GROW: (f64, f64) = (1.0, 3.4);
pub const GROWN_AFTER: f64 = 3.6;

/// The three slabs of the hub and the summary.
pub fn card(k: usize) -> Slab {
    let x = W * 0.5 + (k as f32 - 1.0) * 590.0;
    // Given at the pickers' axis; the slabs stand lower.
    Slab::at(x, 786.0, 556.0, 340.0)
}

/// What the player does best and worst compared with everything else, of
/// what was measured.
pub fn extremes(know: &Know) -> (Option<Lesson>, Option<Lesson>) {
    let mut all: Vec<(f64, Lesson)> = Lesson::ALL
        .into_iter()
        .filter(|l| *l != Lesson::Streams)
        .filter_map(|l| Some((know.behind(l)?, l)))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let best = all.first().filter(|b| b.0 < -0.05).map(|b| b.1);
    let worst = all.last().filter(|w| w.0 > 0.08).map(|w| w.1);
    (best, worst)
}

fn smooth(t: f64) -> f32 {
    let t = t.clamp(0.0, 1.0) as f32;
    t * t * (3.0 - 2.0 * t)
}

/// 1 on the beat, falling until the next one.
fn beat_pulse(beat: f64) -> f32 {
    if beat < 0.0 {
        return 0.0;
    }
    (1.0 - beat.fract() as f32).powi(3)
}

/// How well the feet can be seen in a phrase, `t` seconds into the run.
fn feet_seen(l: &Live, course: &Course, t: f64) -> f32 {
    match (&l.phrase.kind, course) {
        (PhraseKind::Show, _) => match l.turn() {
            Some(turn) if t >= turn => 0.45,
            _ => 1.0,
        },
        (PhraseKind::Try(_), _) => 0.9,
        (_, Course::Assess(_)) => 0.0,
        (PhraseKind::Drill, Course::Intro(_)) => 0.4,
        (PhraseKind::Drill, Course::Lessons(_)) => 0.25,
        (PhraseKind::Talk, Course::Intro(_)) => 0.8,
        _ => 0.0,
    }
}

impl TrainingScreen {
    pub(super) fn draw_all(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        match &self.at {
            At::Hub => self.draw_hub(ctx, frame),
            At::Run(p) => self.draw_run(ctx, frame, p),
            At::Summary(s) => self.draw_summary(ctx, frame, s),
        }
        ui::quit_hold(frame, ctx, self.flow.quit_progress(ctx.now));
    }

    fn stage(&self, ctx: &Ctx) -> Scene {
        Scene {
            time: (ctx.now % 3600.0) as f32,
            intensity: self.energy,
            color_a: self.colors[0],
            color_b: self.colors[1],
            color_c: self.colors[2],
            travel: self.travel % 1024.0,
            keys: if self.keys { 1.0 } else { 0.0 },
            left_color: [0.1, 0.85, 1.0, 0.0],
            right_color: [1.0, 0.35, 0.6, 0.0],
            roll: 0.006 * (ctx.now * 0.21).sin() as f32,
            ..Scene::default()
        }
    }

    // ---- the hub --------------------------------------------------------------

    fn draw_hub(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let beat = (self.song_time * 92.0 / 60.0).max(0.0);
        let mut s = self.stage(ctx);
        s.beat = beat as f32;
        s.sun = 0.72;
        s.grown = 0.0;
        s.layers = [0.35 * beat_pulse(beat), 0.0, 0.3, 0.2];
        s.night = 0.12;
        frame.set_scene(&s);
        frame.scene(ScenePart::Stage, Rect::new(0.0, 0.0, W, H), 1.0);
        let lessons = self.asking.is_none() && WAYS[self.way] == Way::Lessons;
        let focus = self.picked().filter(|_| lessons);
        self.city.draw(
            frame,
            f,
            Look {
                x: W * 0.5,
                size: 1.0,
                alpha: 1.0,
                beat: beat as f32,
                energy: 0.35,
                time: s.time,
                names: true,
                focus,
            },
        );
        shade_bottom(frame);
        if let Some(k) = self.asking {
            return self.draw_levels(ctx, frame, k, beat_pulse(beat));
        }
        self.header(ctx, frame, "TRAINING");
        let trained = self.trained(ctx);
        let assessed = trained.and_then(|t| t.assessed);
        let open = trained
            .map(|t| Intro::titles(&t.unfinished))
            .filter(|t| !t.is_empty())
            .map(|t| still_to_learn(&t));
        for (k, way) in WAYS.into_iter().enumerate() {
            let on = k == self.way;
            slab(frame, card(k), on, self.hue(k), beat_pulse(beat));
            let c = card(k);
            let x = |y: f32| look::lean_x(c.left, y) + 34.0;
            let title = match way {
                Way::Intro => "INTRO",
                Way::Assessment => "ASSESSMENT",
                Way::Lessons => "LESSONS",
            };
            let ink = WHITE.with_alpha(if on { 1.0 } else { 0.7 });
            look::text(frame, f, title, x(672.0), 672.0, 72.0, ink, Align::Left);
            if way == Way::Lessons && !self.must_ask(ctx) {
                self.lesson_list(ctx, frame, on, ink);
            } else if let Some(at) = assessed.filter(|_| way == Way::Assessment) {
                // Done: what is left is to do it again.
                let style = ui::Neon {
                    zoom: if on {
                        1.0 + 0.03 * beat_pulse(beat)
                    } else {
                        1.0
                    },
                    ..word_neon(120.0, 10.0, GOLD, if on { 1.0 } else { 0.75 })
                };
                style.draw(frame, f.heavy, "REDO", [(c.left + c.right) * 0.5, 782.0]);
                let y = 872.0;
                let done = format!("You did this on {}", crate::localtime::date_text(at));
                ui::label(frame, f.semi, &done, x(y), y, 26.0, ink, Align::Left);
                let y = 916.0;
                let quiet = ink.with_alpha(ink.a * 0.75);
                let time = "Do it again when you've improved. About 4 minutes";
                ui::label(frame, f.semi, time, x(y), y, 20.0, quiet, Align::Left);
            } else {
                let (body, time) = match way {
                    Way::Intro => (
                        "New to this? Learn to use the pad from zero, one step at a time. It goes as fast as you do.",
                        "About 5 minutes",
                    ),
                    Way::Lessons => (
                        "One thing at a time, at your speed. Say roughly how good you are, and it adjusts as you play.",
                        "First: pick your level",
                    ),
                    _ => (
                        "Played before? It starts easy and gets harder until it knows what you can do.",
                        "About 4 minutes",
                    ),
                };
                let mut y = 742.0;
                for line in ui::wrap(frame, f.medium, body, 26.0, 450.0) {
                    ui::label(frame, f.medium, &line, x(y), y, 26.0, ink, Align::Left);
                    y += 37.0;
                }
                if let Some(open) = open.as_ref().filter(|_| way == Way::Intro) {
                    let y = 880.0;
                    ui::label(frame, f.semi, open, x(y), y, 22.0, GOLD, Align::Left);
                }
                let y = 916.0;
                let quiet = ink.with_alpha(ink.a * 0.75);
                ui::label(frame, f.semi, time, x(y), y, 22.0, quiet, Align::Left);
            }
        }
        let mut items = vec![
            (Cap::LeftRight, "Choose"),
            (Cap::Text("START"), "Go"),
            (Cap::Text("BACK"), "Songs"),
        ];
        if lessons && !self.offers.is_empty() && !self.must_ask(ctx) {
            items.insert(1, (Cap::UpDown, "Lesson"));
        }
        footer(frame, f, &items);
        self.caption(ctx, frame, 186.0);
    }

    /// The question for a Guest, on the same three slabs.
    fn draw_levels(&self, ctx: &Ctx, frame: &mut Frame<'_>, at: usize, pulse: f32) {
        let f = &ctx.fonts;
        self.header(ctx, frame, "WHAT'S YOUR LEVEL?");
        for (k, level) in Level::ALL.into_iter().enumerate() {
            let (on, c) = (k == at, card(k));
            slab(frame, c, on, self.hue(k), pulse);
            let x = |y: f32| look::lean_x(c.left, y) + 34.0;
            let ink = WHITE.with_alpha(if on { 1.0 } else { 0.7 });
            let title = level.name().to_uppercase();
            look::text(frame, f, &title, x(672.0), 672.0, 72.0, ink, Align::Left);
            let body = match level {
                Level::Beginner => {
                    "You know the arrows, and easy songs are enough to keep up with."
                }
                Level::Intermediate => {
                    "Medium songs go well: steps between the beats, jumps, a few quick ones."
                }
                Level::Advanced => {
                    "Hard songs are what you play: long streams, bursts, crossovers."
                }
            };
            let mut y = 742.0;
            for line in ui::wrap(frame, f.medium, body, 26.0, 450.0) {
                ui::label(frame, f.medium, &line, x(y), y, 26.0, ink, Align::Left);
                y += 37.0;
            }
            let (y, quiet) = (916.0, ink.with_alpha(ink.a * 0.75));
            let pace = format!("Starts around {}", speed(level.streams(self.keys).0 * 0.7));
            ui::label(frame, f.semi, &pace, x(y), y, 22.0, quiet, Align::Left);
        }
        let items = [
            (Cap::LeftRight, "Choose"),
            (Cap::Text("START"), "OK"),
            (Cap::Text("BACK"), "Training"),
        ];
        footer(frame, f, &items);
        self.caption(ctx, frame, 186.0);
    }

    fn hue(&self, k: usize) -> Color {
        let [r, g, b] = [[0.10, 0.75, 1.0], [1.0, 0.18, 0.55], [0.62, 0.32, 1.0]][k];
        Color::rgb(r, g, b)
    }

    fn lesson_list(&self, ctx: &Ctx, frame: &mut Frame<'_>, on: bool, ink: Color) {
        let f = &ctx.fonts;
        let c = card(2);
        for i in 0..self.rows() {
            let y = 728.0 + 36.0 * i as f32;
            let x = look::lean_x(c.left, y) + 34.0;
            let hot = on && i == self.pick;
            if hot {
                Slab::new(c.left + 14.0, c.right - 14.0, y - 17.0, 34.0)
                    .fill(frame, WHITE.with_alpha(0.95));
            }
            let ink = if hot { look::NEAR_BLACK } else { ink };
            let lesson = i.checked_sub(1).map(|i| self.offers.get(i).copied());
            let (name, side) = match lesson {
                None => ("Full auto".to_string(), "What helps you most".to_string()),
                Some(None) => (
                    "Change level".to_string(),
                    match ctx.guest_training.level {
                        Some(l) => format!("You said {}", l.name().to_lowercase()),
                        None => "Or go by what you say".to_string(),
                    },
                ),
                Some(Some(l)) => (
                    l.name().to_string(),
                    match self.know.reaches(l) {
                        Some(v) => format!("Level {v:.1}"),
                        None => "Not tried yet".to_string(),
                    },
                ),
            };
            ui::label(frame, f.bold, &name, x, y, 25.0, ink, Align::Left);
            let right = look::lean_x(c.right, y) - 34.0;
            let soft = ink.with_alpha(ink.a * 0.75);
            ui::label(frame, f.semi, &side, right, y, 20.0, soft, Align::Right);
        }
    }

    /// Title, whose city it is, and the numbers.
    fn header(&self, ctx: &Ctx, frame: &mut Frame<'_>, title: &str) {
        let f = &ctx.fonts;
        look::text(frame, f, title, 64.0, 62.0, 64.0, WHITE, Align::Left);
        let t = self.trained(ctx);
        let on = if self.keys { "KEYBOARD" } else { "DANCE PAD" };
        let who = format!("{}  \u{b7}  {on}", self.preset.name.to_uppercase());
        ui::spaced(
            frame,
            f.xbold,
            &who,
            66.0,
            112.0,
            18.0,
            1.6,
            WHITE.with_alpha(0.75),
            Align::Left,
        );
        let mut stats = Vec::new();
        if self.city.towers.iter().any(|t| t.level.is_some()) {
            stats.push((format!("{:.1}", self.know.level()), "SONG LEVEL"));
        }
        if let Some(t) = t.filter(|t| !t.is_new()) {
            stats.push((thousands(t.steps), "STEPS"));
            let medals: u32 = t.medals.values().map(|m| u32::from(*m)).sum();
            if medals > 0 {
                stats.push((medals.to_string(), "BEACONS"));
            }
            if t.days >= 2 {
                stats.push((t.days.to_string(), "DAYS IN A ROW"));
            }
        }
        let mut x = W - 64.0;
        for (v, what) in stats.iter().rev() {
            let w = frame.measure_text(f.heavy, v, 44.0)[0]
                .max(ui::spaced_width(frame, f.xbold, what, 14.0, 1.2));
            ui::label(frame, f.heavy, v, x, 56.0, 44.0, WHITE, Align::Right);
            let soft = WHITE.with_alpha(0.7);
            ui::spaced(frame, f.xbold, what, x, 98.0, 14.0, 1.2, soft, Align::Right);
            x -= w + 44.0;
        }
    }

    /// The coach's words, readable over anything.
    fn caption(&self, ctx: &Ctx, frame: &mut Frame<'_>, y: f32) {
        let Some((text, a)) = self.coach.caption(ctx.now) else {
            return;
        };
        let f = &ctx.fonts;
        let lines = ui::wrap(frame, f.semi, text, 32.0, 1300.0);
        let h = 44.0 * lines.len() as f32;
        let w = lines
            .iter()
            .map(|l| frame.measure_text(f.semi, l, 32.0)[0])
            .fold(0.0, f32::max);
        let r = Rect::new((W - w) * 0.5 - 30.0, y - 28.0, w + 60.0, h + 12.0);
        frame.round_rect(r, 14.0, look::NEAR_BLACK.with_alpha(0.82 * a));
        for (i, l) in lines.iter().enumerate() {
            ui::label(
                frame,
                f.semi,
                l,
                W * 0.5,
                y + 44.0 * i as f32,
                32.0,
                WHITE.with_alpha(a),
                Align::Center,
            );
        }
    }

    // ---- a run ----------------------------------------------------------------

    fn draw_run(&self, ctx: &Ctx, frame: &mut Frame<'_>, p: &Playing) {
        let f = &ctx.fonts;
        let t = self.song_time - self.visual_offset;
        let run = &p.run;
        let Some(live) = run.at(t) else {
            return;
        };
        let beat = run.beat(t);
        let s = self.run_scene(ctx, p, live, t, beat);
        frame.set_scene(&s);
        let kind = p.backdrop.kind(ctx.visualizer.texture(ctx.now));
        let brightness = self.preset.background_brightness;
        p.backdrop.draw(
            frame,
            kind,
            brightness,
            &self.colors,
            beat,
            ctx.now,
            |frame, r, a| {
                frame.scene(ScenePart::Stage, r, a);
            },
        );
        if kind == Kind::Stage {
            self.city.draw(
                frame,
                f,
                Look {
                    x: SIDE_X,
                    size: 0.5,
                    alpha: 0.8,
                    beat: beat as f32,
                    energy: self.energy,
                    time: s.time,
                    names: false,
                    focus: live.phrase.lesson,
                },
            );
        }
        frame.scene(ScenePart::Pad, PAD, 1.0);
        // Dark behind the words, soft at the edges: patterns can be bright.
        let tall = live.phrase.kind == PhraseKind::Show || run.wanted().is_some();
        let words = Rect::new(SIDE_X - 400.0, 0.0, 800.0, if tall { 250.0 } else { 150.0 });
        ui::glow(frame, words, 60.0, [0.0; 2], 170.0, look::NEAR_BLACK, 0.62);
        self.field(ctx, frame, p, t, beat);
        self.titles(ctx, frame, p, live, t, beat);
        self.pace(ctx, frame, p, live);
        progress_line(frame, p.progress, self.colors[2]);
        if p.way == Way::Intro {
            self.controls_card(ctx, frame, p);
        }
        self.popups(ctx, frame, p);
        match p.paused {
            Some(at) => self.pause_menu(ctx, frame, at, p.idle),
            None => self.caption(ctx, frame, 1022.0),
        }
        let hold = self.flow.back_exit_progress(self.flow_screen(), ctx.now);
        if hold > 0.12 {
            ui::hold_bar(frame, f, hold, "KEEP HOLDING TO LEAVE");
        }
    }

    fn run_scene(&self, ctx: &Ctx, p: &Playing, live: &Live, t: f64, beat: f64) -> Scene {
        let run = &p.run;
        let mut s = self.stage(ctx);
        s.roll += p.backdrop.lean();
        s.beat = beat.max(0.0) as f32;
        let gains = run.music.layer_gains();
        let gain = |l: Layer| {
            Layer::ALL
                .iter()
                .position(|x| *x == l)
                .and_then(|i| gains.get(i))
                .copied()
                .unwrap_or(0.0)
        };
        let pulse = beat_pulse(beat);
        let back = beat.max(0.0) as i64 % 2 == 1;
        s.layers = [
            pulse * gain(Layer::Kick),
            if back {
                pulse * gain(Layer::Snare)
            } else {
                0.0
            },
            gain(Layer::Bass),
            gain(Layer::Lead),
        ];
        s.grown = (0.25 + 0.75 * p.progress).min(1.0);
        s.sun = 0.3 + 0.7 * p.progress;
        s.drop = if live.phrase.section == Section::Drop {
            smooth((t - live.start) / 0.25)
        } else {
            0.0
        };
        let burst = |at: Option<f64>, len: f64| {
            at.map_or(0.0, |at| {
                (1.0 - (ctx.now - at) / len).clamp(0.0, 1.0) as f32
            })
        };
        s.hit = ((run.form - 0.75) * 3.0)
            .clamp(0.0, 0.7)
            .max(burst(p.through, 3.0))
            .max(0.8 * burst(p.streak.map(|s| s.1), 1.5));
        s.trouble = run.trouble * 0.6;
        s.burst = p.burst;
        for a in &run.arrows {
            let d = a.time - t;
            if d > 0.8 {
                break;
            }
            let c = usize::from(a.column);
            if d < 0.0 {
                // What the feet show lights up as they land.
                if a.shown && a.end > t - 0.3 {
                    s.burst[c] = s.burst[c].max(1.0 - (t - a.end).max(0.0) as f32 / 0.3);
                    s.press[c] = if a.end + 0.12 > t { 1.0 } else { s.press[c] };
                }
                continue;
            }
            let near = 1.0 - (d / 0.8) as f32;
            if a.kind == NoteKind::Mine {
                s.bomb[c] = s.bomb[c].max(near);
            } else if !p.watching(t) || a.shown {
                s.aim[c] = s.aim[c].max(near * near);
            }
        }
        if let Some(c) = run.wanted() {
            let glow = 0.65 + 0.35 * (ctx.now * 4.0).sin() as f32;
            s.aim[usize::from(c % 4)] = glow;
        }
        for (c, l) in p.lanes.iter().enumerate() {
            if l.held {
                s.press[c] = 1.0;
            }
        }
        // The Intro teaches the pad, whatever is played on.
        let intro = matches!(run.course, Course::Intro(_));
        if intro {
            s.keys = 0.0;
        }
        if !self.keys || intro {
            // From one phrase's feet to the next one's.
            let mut seen = feet_seen(live, &run.course, t);
            if let Some(next) = run.lives.iter().find(|l| l.start > t) {
                let to = feet_seen(next, &run.course, next.start);
                seen += (to - seen) * smooth(1.0 - (next.start - t) / 0.8);
            }
            for (k, foot) in [Foot::Left, Foot::Right].into_iter().enumerate() {
                let pose = run.feet.pose(foot.index(), t);
                let v = [pose.pos[0], pose.pos[1], pose.height, pose.turn];
                if k == 0 {
                    s.left = v;
                    s.left_color[3] = seen;
                } else {
                    s.right = v;
                    s.right_color[3] = seen;
                }
            }
            s.wrong = run.feet.wrong(t);
        }
        if p.paused.is_some() {
            s.night = 0.4;
        }
        s
    }

    fn field(&self, ctx: &Ctx, frame: &mut Frame<'_>, p: &Playing, t: f64, beat: f64) {
        let f = &ctx.fonts;
        let run = &p.run;
        let w = LANE * 4.0 + 36.0;
        let lane = Rect::new(FIELD_X - w * 0.5, 0.0, w, H);
        let [r, g, b] = self.colors[0];
        let edge = Color::rgb(r, g, b);
        frame.rect(lane, look::NEAR_BLACK.with_alpha(0.74));
        let pulse = beat_pulse(beat);
        for x in [lane.x, lane.x + lane.w - 3.0] {
            let line = Rect::new(x, 0.0, 3.0, H);
            ui::glow(frame, line, 1.0, [0.0, 0.0], 22.0, edge, 0.3 + 0.4 * pulse);
            frame.rect(line, edge.with_alpha(0.9));
        }
        let px = (p.scroll(&self.preset) / 60.0) as f32 * LANE;
        let y = |at: f64| RECEPTOR_Y + (at - t) as f32 * px;
        let mut lanes: Vec<LaneView> = (0..4)
            .map(|i| {
                let l = &p.lanes[i];
                LaneView {
                    glow: l.glow,
                    flash: l.flash,
                    flash_color: l.color,
                    explosion: l.explosion,
                    ..LaneView::new(FIELD_X + (i as f32 - 1.5) * LANE, dance_rotation(i))
                }
            })
            .collect();
        let mut notes = Vec::new();
        for a in &run.arrows {
            let head = y(a.time);
            if head > H + LANE {
                break;
            }
            if y(a.end) < -LANE {
                continue;
            }
            let c = usize::from(a.column);
            let mut n = NoteView::tap(a.column, head, a.quant);
            n.kind = match a.kind {
                NoteKind::Mine => stepcraft_render::NoteKind::Mine,
                NoteKind::Hold => stepcraft_render::NoteKind::Hold,
                _ => stepcraft_render::NoteKind::Tap,
            };
            n.hold_length = y(a.end) - head;
            let held = |n: &mut NoteView| {
                n.hold_state = HoldState::Held;
                n.y = head.max(RECEPTOR_Y);
                n.hold_length = (y(a.end) - n.y).max(0.0);
            };
            if run.is_replayed(a) {
                if t >= a.end {
                    continue;
                }
                n.grey = true;
                n.alpha = 0.65;
                n.hold_state = HoldState::Dropped;
            } else if a.shown {
                // The feet hit everything, a little see-through: not yours.
                n.alpha = 0.6;
                if a.kind != NoteKind::Mine && t >= a.time {
                    let since = (t - a.time) as f32;
                    let l = &mut lanes[c];
                    l.flash = l.flash.max(1.0 - since * 4.0);
                    if t >= a.end {
                        continue;
                    }
                    held(&mut n);
                }
            } else {
                let judged = run.judge.judgment_at(a.row, a.column);
                let alive = run.judge.hold_life(a.row, a.column).is_some();
                match (a.kind, judged) {
                    (NoteKind::Mine, _) => {
                        if run.judge.is_resolved(a.row, a.column) && head < RECEPTOR_Y {
                            continue;
                        }
                    }
                    (_, None) => {}
                    (NoteKind::Hold, Some(_)) if run.back_to.is_some() && t < a.time => {}
                    (NoteKind::Hold, Some(TapJudgment::Miss)) => {
                        n.hold_state = HoldState::Dropped;
                    }
                    (NoteKind::Hold, Some(_)) if alive && t >= a.end => continue,
                    (NoteKind::Hold, Some(_)) if alive => held(&mut n),
                    (NoteKind::Hold, Some(_)) => n.hold_state = HoldState::Dropped,
                    (_, Some(TapJudgment::Miss)) => {}
                    _ => continue,
                }
            }
            if n.hold_state == HoldState::Held {
                lanes[c].holding = true;
            }
            notes.push(n);
        }
        let skin = ctx
            .session
            .as_ref()
            .and_then(|s| s.noteskin(0))
            .or(self.preset.noteskin.as_deref())
            .unwrap_or_else(|| ctx.store.settings().gameplay.noteskin_for(1));
        frame.notefield(&NotefieldView {
            lanes: &lanes,
            receptor_y: RECEPTOR_Y,
            note_size: LANE,
            notes: &notes,
            beat_pulse: pulse,
            beat: beat as f32,
            alpha: 1.0,
            skin: ctx.skins.resolve(skin),
            accent: player_color(1),
            hold_path: &[],
        });
        let rewinding = run.back_to.is_some();
        if let Some(u) = p.uncounted {
            // Below the words of the rewind, which say it doesn't count.
            let y = if rewinding { 720.0 } else { 470.0 };
            u.draw(frame, f.heavy, [FIELD_X, y], 56.0, !rewinding, ctx.now);
        }
        if let Some(at) = run.back_to {
            let left = (at - run.time).ceil().clamp(1.0, 3.0);
            for (s, y, px) in [
                ("GET IN POSITION", 430.0, 44.0),
                (&format!("{left:.0}") as &str, 540.0, 150.0),
                ("GREY STEPS DON'T COUNT", 640.0, 24.0),
            ] {
                word_neon(px, 1.5, WHITE, 1.0).draw(frame, f.heavy, s, [FIELD_X, y]);
            }
            return;
        }
        if let Some((j, at)) = p.judgment.filter(|_| p.uncounted.is_none()) {
            let age = ctx.now - at;
            if (0.0..JUDGMENT_SECONDS).contains(&age) {
                let a = ((JUDGMENT_SECONDS - age) / 0.2).clamp(0.0, 1.0) as f32;
                let style = ui::Neon {
                    zoom: 1.0 + 0.12 * (1.0 - (age / 0.08).min(1.0) as f32),
                    ..word_neon(56.0, 3.0, judgment_color(j), a)
                };
                style.draw(frame, f.heavy, &j.label().to_uppercase(), [FIELD_X, 470.0]);
            }
        }
        if run.combo >= 4 {
            let e = p
                .streak
                .map_or(0.0, |(_, at)| 1.0 - (ctx.now - at) / 1.2)
                .clamp(0.0, 1.0) as f32;
            let light = theme::pal().text.lerp(GOLD, e);
            let n = ui::Neon {
                zoom: 1.0 + 0.7 * e,
                ..word_neon(76.0, 0.0, light, 1.0)
            };
            n.draw(frame, f.heavy, &run.combo.to_string(), [FIELD_X, 552.0]);
            word_neon(18.0, 4.0, light, 1.0).draw(
                frame,
                f.heavy,
                "COMBO",
                [FIELD_X, 606.0 + 30.0 * e],
            );
        }
        if let Some((kept, at)) = p.hold {
            if (0.0..0.5).contains(&(ctx.now - at)) {
                let (word, c) = if kept {
                    ("OK", theme::pal().hold_ok)
                } else {
                    ("NG", theme::pal().hold_ng)
                };
                word_neon(34.0, 2.0, c, 1.0).draw(frame, f.heavy, word, [FIELD_X, 412.0]);
            }
        }
        // Whose turn it is.
        if let Some(live) = run.at(t).filter(|l| l.phrase.kind == PhraseKind::Show) {
            let turn = live.turn().unwrap_or(live.start);
            let (word, since, c) = if t < turn {
                ("WATCH", t - live.start, CYAN)
            } else {
                ("YOUR TURN", t - turn, PINK)
            };
            // Counts in over the last beats before it.
            let left = ((turn - t) * live.phrase.bpm / 60.0).ceil();
            let pop = 1.0 + 0.35 * (1.0 - smooth(since / 0.25));
            let style = ui::Neon {
                zoom: pop,
                ..word_neon(60.0, 4.0, c, 1.0)
            };
            style.draw(frame, f.heavy, word, [SIDE_X, 236.0]);
            if (1.0..=3.0).contains(&left) {
                word_neon(52.0, 0.0, PINK, 1.0).draw(
                    frame,
                    f.heavy,
                    &format!("{left:.0}"),
                    [SIDE_X, 316.0],
                );
            }
        }
    }

    fn titles(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        p: &Playing,
        live: &Live,
        t: f64,
        beat: f64,
    ) {
        let f = &ctx.fonts;
        // The titles belong to the phrase; the lead-in shows the first one's.
        let a = smooth((t - live.start) / 0.3 + 0.4);
        let slide = 40.0 * (1.0 - a);
        if !live.phrase.title.is_empty() {
            let (px, s) = look::fit(
                frame,
                f,
                &live.phrase.title,
                &[60.0, 50.0, 42.0, 34.0],
                900.0,
            );
            look::text(
                frame,
                f,
                &s,
                SIDE_X + slide,
                76.0,
                px,
                WHITE.with_alpha(a),
                Align::Center,
            );
        }
        let text = match p.run.wanted() {
            Some(c) => {
                let name = ["LEFT", "DOWN", "UP", "RIGHT"][usize::from(c % 4)];
                let style = ui::Neon {
                    zoom: 1.0 + 0.06 * beat_pulse(beat),
                    ..word_neon(88.0, 4.0, CYAN, 1.0)
                };
                style.draw(frame, f.heavy, name, [SIDE_X, 176.0]);
                return;
            }
            None => &live.phrase.text,
        };
        for (i, l) in ui::wrap(frame, f.semi, text, 32.0, 880.0)
            .iter()
            .enumerate()
        {
            ui::label(
                frame,
                f.semi,
                l,
                SIDE_X + slide,
                136.0 + 42.0 * i as f32,
                32.0,
                WHITE.with_alpha(0.88 * a),
                Align::Center,
            );
        }
    }

    /// The speed ladder: how fast it goes now, and the player's record.
    fn pace(&self, ctx: &Ctx, frame: &mut Frame<'_>, p: &Playing, live: &Live) {
        let (Some(lesson), false) = (live.phrase.lesson, live.phrase.speed <= 0.0) else {
            return;
        };
        if p.way == Way::Intro {
            return;
        }
        let f = &ctx.fonts;
        let (x, top, h) = (826.0, 330.0, 560.0);
        let record = self.know.best.get(&lesson).copied();
        let limit = self.know.limits.get(&lesson).map(|l| l.0);
        let most = record
            .unwrap_or(0.0)
            .max(limit.unwrap_or(0.0))
            .max(live.phrase.speed)
            * 1.25;
        let y = |v: f64| top + h * (1.0 - (v / most).clamp(0.0, 1.0) as f32);
        let [r, g, b] = self.colors[2];
        let hue = Color::rgb(r, g, b);
        frame.round_rect(
            Rect::new(x - 7.0, top - 8.0, 14.0, h + 16.0),
            7.0,
            look::NEAR_BLACK.with_alpha(0.7),
        );
        let at = y(live.phrase.speed);
        let bar = Rect::new(x - 4.0, at, 8.0, top + h - at);
        ui::glow(frame, bar, 4.0, [0.0, 0.0], 18.0, hue, 0.7);
        frame.round_rect(bar, 4.0, hue);
        if let Some(v) = record {
            let y = y(v);
            frame.rect(Rect::new(x - 14.0, y - 1.5, 28.0, 3.0), GOLD);
            ui::spaced(
                frame,
                f.xbold,
                "BEST",
                x + 22.0,
                y,
                15.0,
                1.0,
                GOLD,
                Align::Left,
            );
        }
        let v = format!("{:.1}", live.phrase.speed);
        word_neon(34.0, 0.0, hue, 1.0).draw(frame, f.heavy, &v, [x, top + h + 44.0]);
        ui::spaced(
            frame,
            f.xbold,
            "STEPS/S",
            x,
            top + h + 74.0,
            12.0,
            0.8,
            WHITE.with_alpha(0.8),
            Align::Center,
        );
    }

    /// The player's own keys or buttons, laid out like the pad.
    fn controls_card(&self, ctx: &Ctx, frame: &mut Frame<'_>, p: &Playing) {
        let Some(c) = self.controls(ctx) else {
            return;
        };
        let f = &ctx.fonts;
        let (cell, gap) = (74.0, 6.0);
        let (cx, cy) = (912.0, 800.0);
        let w = 3.0 * cell + 2.0 * gap;
        let back = Rect::new(cx - w * 0.5 - 16.0, cy - w * 0.5 - 50.0, w + 32.0, w + 66.0);
        frame.round_rect(back, 16.0, look::NEAR_BLACK.with_alpha(0.82));
        let title = if c.keyboard {
            "YOUR KEYS"
        } else {
            "YOUR BUTTONS"
        };
        let soft = WHITE.with_alpha(0.8);
        let y = back.y + 26.0;
        ui::spaced(frame, f.xbold, title, cx, y, 17.0, 1.4, soft, Align::Center);
        let wanted = p.run.wanted();
        // Left, down, up, right; the middle and the corners stay empty.
        for (i, (dx, dy, dir)) in [
            (-1.0, 0.0, ui::Dir::Left),
            (0.0, 1.0, ui::Dir::Down),
            (0.0, -1.0, ui::Dir::Up),
            (1.0, 0.0, ui::Dir::Right),
        ]
        .into_iter()
        .enumerate()
        {
            let at = [cx + dx * (cell + gap), cy + dy * (cell + gap)];
            let r = Rect::new(at[0] - cell * 0.5, at[1] - cell * 0.5, cell, cell);
            let hot = p.lanes[i].held || wanted == Some(i as u8);
            let (fill, ink) = if hot {
                (CYAN, look::NEAR_BLACK)
            } else {
                (WHITE.with_alpha(0.14), WHITE)
            };
            frame.round_rect(r, 10.0, fill);
            ui::block_arrow(frame, [at[0], at[1] - 16.0], 24.0, dir, ink.with_alpha(0.6));
            let name = c.names[i].to_uppercase();
            let mut px = 22.0;
            while px > 11.0 && frame.measure_text(f.xbold, &name, px)[0] > cell - 8.0 {
                px -= 1.0;
            }
            ui::label(
                frame,
                f.xbold,
                &name,
                at[0],
                at[1] + 16.0,
                px,
                ink,
                Align::Center,
            );
        }
    }

    fn popups(&self, ctx: &Ctx, frame: &mut Frame<'_>, p: &Playing) {
        let f = &ctx.fonts;
        let word = |frame: &mut Frame<'_>, at: Option<f64>, s: &str, c: Color| {
            let Some(at) = at else {
                return;
            };
            let age = ctx.now - at;
            if !(0.0..2.2).contains(&age) {
                return;
            }
            let a = smooth((2.2 - age) / 0.4);
            let style = ui::Neon {
                zoom: 1.0 + 0.8 * (1.0 - smooth(age / 0.18)),
                ..word_neon(84.0, 6.0, c, a)
            };
            style.draw(frame, f.heavy, s, [SIDE_X, 330.0]);
        };
        word(frame, p.shake, "CHANGE OF SCENE", CYAN);
        word(frame, p.through, "BREAKTHROUGH", GOLD);
    }

    fn pause_menu(&self, ctx: &Ctx, frame: &mut Frame<'_>, at: Pause, idle: bool) {
        let f = &ctx.fonts;
        frame.rect(Rect::new(0.0, 0.0, W, H), look::NEAR_BLACK.with_alpha(0.62));
        let title = if idle { "STILL THERE?" } else { "PAUSED" };
        look::text(frame, f, title, W * 0.5, 330.0, 110.0, WHITE, Align::Center);
        if idle {
            let y = 450.0;
            let soft = WHITE.with_alpha(0.85);
            let any = "Any arrow carries on";
            ui::label(frame, f.semi, any, W * 0.5, y, 34.0, soft, Align::Center);
            return;
        }
        for (i, x) in PAUSES.into_iter().enumerate() {
            let y = 480.0 + 100.0 * i as f32;
            let name = match x {
                Pause::Continue => "CONTINUE",
                Pause::Skip => "SKIP THIS PART",
                Pause::Leave => "LEAVE",
            };
            let s = Slab::at(W * 0.5, y, 620.0, 80.0);
            let on = x == at;
            let ink = if on {
                s.fill(frame, look::YELLOW);
                look::NEAR_BLACK
            } else {
                s.fill(frame, look::NEAR_BLACK.with_alpha(0.7));
                WHITE.with_alpha(0.85)
            };
            look::text(frame, f, name, W * 0.5, y, 48.0, ink, Align::Center);
        }
        footer(
            frame,
            f,
            &[
                (Cap::UpDown, "Choose"),
                (Cap::Text("START"), "OK"),
                (Cap::Text("BACK"), "Leave"),
            ],
        );
    }

    // ---- the summary ----------------------------------------------------------

    fn draw_summary(&self, ctx: &Ctx, frame: &mut Frame<'_>, s: &Summary) {
        let f = &ctx.fonts;
        let age = ctx.now - s.since;
        let k = smooth((age - GROW.0) / (GROW.1 - GROW.0));
        let beat = age * 100.0 / 60.0;
        let mut scene = self.stage(ctx);
        scene.beat = beat as f32;
        scene.sun = 1.0;
        scene.grown = 0.0;
        scene.intensity = 0.8;
        scene.layers = [0.7 * beat_pulse(beat), 0.0, 0.5, 0.4];
        scene.hit = (1.0 - (age - GROW.1).abs() as f32).clamp(0.0, 1.0);
        scene.drop = 0.5 * k;
        frame.set_scene(&scene);
        frame.scene(ScenePart::Stage, Rect::new(0.0, 0.0, W, H), 1.0);
        let city: City = s.from.toward(&s.to, k);
        // What was worked on stands out, if it was one thing.
        let focus = match s.finished.as_slice() {
            [one] => Some(one.lesson),
            _ => None,
        };
        city.draw(
            frame,
            f,
            Look {
                x: W * 0.5,
                size: 1.0,
                alpha: 1.0,
                beat: beat as f32,
                energy: 0.8,
                time: scene.time,
                names: true,
                focus,
            },
        );
        shade_bottom(frame);
        let title = match s.way {
            Way::Intro if !s.unfinished.is_empty() => "A GOOD START",
            Way::Intro => "YOU'RE A PLAYER NOW",
            Way::Assessment => "WHAT YOU CAN DO",
            Way::Lessons => "YOUR CITY GREW",
        };
        let grew = s.from != s.to;
        let title = if s.way == Way::Lessons && !grew {
            "WELL TRAINED"
        } else {
            title
        };
        look::text(frame, f, title, 64.0, 62.0, 64.0, WHITE, Align::Left);
        for (i, line) in self.summary_lines(s).iter().take(3).enumerate() {
            let y = 118.0 + 34.0 * i as f32;
            let c = WHITE.with_alpha(0.9);
            ui::label(frame, f.semi, line, 66.0, y, 26.0, c, Align::Left);
        }
        let mut x = W - 64.0;
        for (v, what) in [
            (format!("{:.1}", s.know.level()), "SONG LEVEL"),
            (s.combo.to_string(), "BEST COMBO"),
            (thousands(u64::from(s.steps)), "STEPS"),
        ] {
            ui::label(frame, f.heavy, &v, x, 56.0, 52.0, WHITE, Align::Right);
            let soft = WHITE.with_alpha(0.7);
            ui::spaced(
                frame,
                f.xbold,
                what,
                x,
                102.0,
                14.0,
                1.2,
                soft,
                Align::Right,
            );
            x -= frame.measure_text(f.heavy, &v, 52.0)[0].max(120.0) + 44.0;
        }
        // Under the lines above.
        let words = 236.0;
        let a = smooth((age - GROWN_AFTER) / 0.35);
        if a <= 0.01 {
            self.caption(ctx, frame, 640.0);
            return;
        }
        for (i, what) in AFTER.into_iter().enumerate() {
            let on = i == s.choice;
            let c = card(i);
            slab(frame, c, on, self.hue(i), beat_pulse(beat));
            let (head, body) = match (what, s.way) {
                (After::Train, Way::Intro) => (
                    "KEEP GOING",
                    "The assessment finds out how far you can go already.".to_string(),
                ),
                (After::Train, _) => (
                    "KEEP GOING",
                    match s.know.suggest(&[]).first() {
                        Some(l) => format!("Up next: {}. {}.", l.name(), l.about()),
                        None => "The next lesson, picked for you.".to_string(),
                    },
                ),
                (After::Songs, _) => (
                    "PLAY SONGS",
                    format!(
                        "Real songs around level {:.0} should suit you now.",
                        (s.know.level() - 0.5).max(1.0)
                    ),
                ),
                (After::Hub, _) => ("TRAINING", "Back to choosing what to train.".to_string()),
            };
            let ink = WHITE.with_alpha(if on { 1.0 } else { 0.7 } * a);
            let at = |y: f32| look::lean_x(c.left, y) + 34.0;
            look::text(frame, f, head, at(676.0), 676.0, 66.0, ink, Align::Left);
            let mut y = 750.0;
            for l in ui::wrap(frame, f.medium, &body, 27.0, 450.0) {
                ui::label(frame, f.medium, &l, at(y), y, 27.0, ink, Align::Left);
                y += 38.0;
            }
        }
        footer(
            frame,
            f,
            &[
                (Cap::LeftRight, "Choose"),
                (Cap::Text("START"), "OK"),
                (Cap::Text("BACK"), "Training"),
            ],
        );
        self.caption(ctx, frame, words);
    }

    fn summary_lines(&self, s: &Summary) -> Vec<String> {
        let mut v = Vec::new();
        if !s.unfinished.is_empty() {
            v.push(still_to_learn(&s.unfinished));
        }
        for l in s.finished.iter().rev().take(2) {
            let mut line = format!(
                "{}: {:.1} to {:.1} steps a second",
                l.lesson.name(),
                l.before,
                l.after
            );
            if l.after <= l.before * 1.01 {
                line = format!("{}: {:.1} steps a second", l.lesson.name(), l.after);
            }
            if l.record {
                line.push_str(", a new record");
            }
            v.push(line);
        }
        if s.way == Way::Assessment {
            let (best, worst) = extremes(&s.know);
            let of = [("Strongest", best), ("Most to gain", worst)];
            let of = of.map(|(what, l)| l.map(|l| format!("{what}: {}", l.name())));
            let line: Vec<String> = of.into_iter().flatten().collect();
            if !line.is_empty() {
                v.push(line.join("  \u{b7}  "));
            }
            // What counts in songs: the breaks between the sets included.
            let sets: Vec<String> = (s.know.often.iter())
                .map(|(l, o)| format!("{} {:.1}", l.name(), o.0))
                .collect();
            if !sets.is_empty() {
                let sets = sets.join(", ");
                v.push(format!("{sets} steps a second, breaks included"));
            }
            if let Some(mix) = s.know.mix {
                let pct = (100.0 * mix).round().min(100.0);
                v.push(format!(
                    "In a mix, like a song, you keep {pct:.0}% of your speed"
                ));
            }
        }
        v
    }
}

/// "Still to learn: holds · jumps".
fn still_to_learn(titles: &[&str]) -> String {
    format!("Still to learn: {}", titles.join(" \u{b7} ").to_lowercase())
}

/// Darkens the floor, so the slabs and their words read.
fn shade_bottom(frame: &mut Frame<'_>) {
    for (y, a) in [(560.0, 0.25), (600.0, 0.25), (980.0, 0.3)] {
        frame.rect(Rect::new(0.0, y, W, H - y), look::NEAR_BLACK.with_alpha(a));
    }
}

fn slab(frame: &mut Frame<'_>, s: Slab, on: bool, hue: Color, pulse: f32) {
    if on {
        for (d, a) in [(16.0, 0.07), (9.0, 0.12), (4.0, 0.25)] {
            s.grow(d + 3.0 * pulse).fill(frame, hue.with_alpha(a));
        }
        s.fill(frame, look::NEAR_BLACK.lerp(hue, 0.42).with_alpha(0.96));
        s.outline(frame, 4.0, WHITE);
    } else {
        s.fill(frame, look::NEAR_BLACK.lerp(hue, 0.10).with_alpha(0.86));
        s.outline(frame, 2.0, hue.with_alpha(0.55));
    }
}

fn footer(frame: &mut Frame<'_>, f: &Fonts, items: &[(Cap<'_>, &str)]) {
    let cy = H - 40.0;
    let mut x = 64.0;
    for (cap, what) in items {
        let cap = match cap {
            Cap::Text(s) => Cap::Text(s),
            Cap::UpDown => Cap::UpDown,
            Cap::LeftRight => Cap::LeftRight,
        };
        x += ui::keycap(frame, f, x, cy, cap, false, 68.0) + 12.0;
        ui::label(frame, f.body, what, x, cy, 22.0, WHITE, Align::Left);
        x += frame.measure_text(f.body, what, 22.0)[0] + 40.0;
    }
}

/// How far the run has come, along the top edge.
fn progress_line(frame: &mut Frame<'_>, k: f32, c: [f32; 3]) {
    let c = Color::rgb(c[0], c[1], c[2]);
    frame.rect(
        Rect::new(0.0, 0.0, W, 6.0),
        look::NEAR_BLACK.with_alpha(0.6),
    );
    let r = Rect::new(0.0, 0.0, W * k.clamp(0.0, 1.0), 6.0);
    ui::glow(frame, r, 1.0, [0.0, 0.0], 16.0, c, 0.7);
    frame.rect(r, c.lerp(WHITE, 0.3));
}

/// 12345 as "12,345".
fn speed(per_second: f64) -> String {
    format!("{per_second:.1} steps a second")
}

fn thousands(n: u64) -> String {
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
    fn strength_and_weakness() {
        let mut k = Know::default();
        assert_eq!(extremes(&k), (None, None));
        k.limits.insert(Lesson::Streams, (6.0, 0.1));
        k.limits.insert(Lesson::Jumps, (4.0, 0.1));
        k.limits.insert(Lesson::Crossovers, (2.5, 0.1));
        let (best, worst) = extremes(&k);
        assert_eq!(best, Some(Lesson::Jumps));
        assert_eq!(worst, Some(Lesson::Crossovers));
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(thousands(950), "950");
        assert_eq!(thousands(12345), "12,345");
        assert_eq!(thousands(1234567), "1,234,567");
    }
}
