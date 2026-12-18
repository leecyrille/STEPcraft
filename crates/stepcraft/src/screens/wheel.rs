//! The song wheel: groups, MIN / NOMINAL / MAX difficulty range, chart pick,
//! preview audio and the pause/quit rules of docs/SPEC.md.
//!
//! Controls: Up/Down (and Left/Right) scroll, holding repeats; double-tap
//! Up/Down shifts the range by one; Up+Down together on a pad jumps to the
//! next group; PrevGroup/NextGroup (LB/RB) change group; Random (R3) jumps
//! to a random song; Start plays; Back quits.

use stepcraft_audio::{LoadHandle, PreviewConfig};
use stepcraft_config::bindings::Action;
use stepcraft_config::{Launcher, ScoreKey};
use stepcraft_gameplay::{
    ChartStyle, DifficultyRange, DoubleTap, FlowCommand, FlowConfig, FlowController,
    Screen as FlowScreen, Wheel, WheelConfig, WheelEntry,
};
use stepcraft_render::{Align, Color, Frame, Rect};

use super::{Next, PlayRequest};
use crate::app::{Ctx, Input};
use crate::theme::{
    self, difficulty_color, plain, style, ACCENT, ACCENT2, DIM, H, PANEL, PANEL_HI, TEXT, W,
};

/// Rows drawn on each side of the selection.
const HALF_ROWS: i32 = 6;
const ROW_H: f32 = 68.0;
const LIST_X: f32 = 1000.0;
const LIST_W: f32 = 880.0;
const LIST_CY: f32 = 560.0;
/// Hold-to-scroll: first repeat after, then every.
const REPEAT_DELAY: f64 = 0.40;
const REPEAT_EVERY: f64 = 0.07;
/// Autoplay starts the selected song after this long on the wheel.
const AUTOPLAY_START: f64 = 3.0;
/// Up then Down (or the reverse) within this long counts as "together".
const CHORD_WINDOW: f64 = 0.12;

/// Converts a preset's min / nominal / max to the wheel's range.
pub fn preset_range(l: &Launcher) -> DifficultyRange {
    DifficultyRange::new(i32::from(l.min), i32::from(l.nominal), i32::from(l.max))
        .unwrap_or_default()
}

#[derive(Default)]
struct Preview {
    song: Option<usize>,
    since: f64,
    handle: Option<LoadHandle>,
    started: bool,
}

#[derive(Clone, Copy)]
struct LastScroll {
    player: u8,
    action: Action,
    delta: isize,
    time: f64,
}

#[derive(Clone, Copy)]
struct Repeat {
    player: u8,
    action: Action,
    next: f64,
}

pub struct WheelScreen {
    wheel: Wheel,
    preset: Launcher,
    flow: FlowController,
    double_tap: DoubleTap,
    last_scroll: Option<LastScroll>,
    /// Up / Down held, per player (index 0 unused).
    held: [[bool; 2]; 5],
    repeat: Option<Repeat>,
    preview: Preview,
    entered: f64,
    /// Visual scroll offset in rows, eases to 0.
    anim: f32,
    style: ChartStyle,
}

impl WheelScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        let preset = ctx
            .preset
            .clone()
            .unwrap_or_else(stepcraft_config::Launchers::protected_default);
        let style = ChartStyle::for_mode(preset.play_mode);
        let range = ctx
            .wheel_memory
            .range
            .unwrap_or_else(|| preset_range(&preset));
        let g = &ctx.store.settings().gameplay;
        let cfg = WheelConfig {
            most_played: g.most_played_n as usize,
            recently_played: g.recent_n as usize,
        };
        let flow = FlowController::new(FlowConfig {
            hold_to_exit_seconds: f64::from(g.hold_start_exit_ms) / 1000.0,
        });
        let double_tap = DoubleTap::new(f64::from(g.double_tap_ms) / 1000.0);
        let lib = ctx.library.wheel_library(ctx.store.profile());
        let mut wheel = Wheel::new(lib, style, range, cfg);
        if let Some(id) = &ctx.wheel_memory.song_id {
            wheel.select_song(id);
        }
        WheelScreen {
            wheel,
            preset,
            flow,
            double_tap,
            last_scroll: None,
            held: [[false; 2]; 5],
            repeat: None,
            preview: Preview::default(),
            entered: ctx.now,
            anim: 0.0,
            style,
        }
    }

    fn scroll(&mut self, delta: isize) {
        if self.wheel.entries().len() > 1 {
            self.wheel.scroll(delta);
            self.anim = (self.anim + delta as f32).clamp(-3.0, 3.0);
        }
    }

    fn remember(&self, ctx: &mut Ctx) {
        ctx.wheel_memory.range = Some(self.wheel.range());
        ctx.wheel_memory.song_id = self.wheel.selected_song().map(|(s, _)| s.id.clone());
    }

    fn select_random(&mut self, ctx: &mut Ctx) {
        let roll = ctx.random();
        if let Some(WheelEntry::Song { song, .. }) = self.wheel.random_pick(roll) {
            let id = self.wheel.library().songs[song].id.clone();
            self.wheel.select_song(&id);
        }
    }

    fn play(&mut self, ctx: &mut Ctx) -> Next {
        if self.wheel.selected() == WheelEntry::Random {
            self.select_random(ctx);
        }
        match self.wheel.selected() {
            WheelEntry::Song { song, chart } => {
                self.remember(ctx);
                Next::Play(PlayRequest { song, chart })
            }
            WheelEntry::Random => Next::Stay, // nothing to play
        }
    }

    fn arrow(&mut self, i: &Input) {
        let up_down = match i.action {
            Action::Up => Some(0),
            Action::Down => Some(1),
            _ => None,
        };
        let p = usize::from(i.player.min(4));
        if let Some(k) = up_down {
            self.held[p][k] = i.pressed;
        }
        if !i.pressed {
            if self
                .repeat
                .is_some_and(|r| r.player == i.player && r.action == i.action)
            {
                self.repeat = None;
            }
            return;
        }
        let delta: isize = match i.action {
            Action::Up | Action::Left => -1,
            Action::Down | Action::Right => 1,
            _ => return,
        };
        if let Some(k) = up_down {
            // Up + Down together on a pad: next group (undo the first
            // press's scroll if it just happened).
            if self.held[p][1 - k] {
                if let Some(l) = self.last_scroll.take() {
                    if l.player == i.player && i.time - l.time <= CHORD_WINDOW + 0.5 {
                        self.scroll(-l.delta);
                    }
                }
                self.double_tap.reset();
                self.repeat = None;
                self.wheel.next_group();
                self.anim = 0.0;
                return;
            }
            if self.double_tap.press(i.action, i.time).is_some() {
                // Second quick tap: undo its first tap's scroll and shift
                // the range instead.
                if let Some(l) = self.last_scroll.take() {
                    if l.action == i.action {
                        self.scroll(-l.delta);
                    }
                }
                if i.action == Action::Up {
                    self.wheel.raise_range();
                } else {
                    self.wheel.lower_range();
                }
                self.anim = 0.0;
                self.repeat = None;
                return;
            }
        }
        self.scroll(delta);
        self.last_scroll = Some(LastScroll {
            player: i.player,
            action: i.action,
            delta,
            time: i.time,
        });
        self.repeat = Some(Repeat {
            player: i.player,
            action: i.action,
            next: i.time + REPEAT_DELAY,
        });
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        if ctx.launchers_changed {
            if let Some(p) = &ctx.preset {
                if *p != self.preset {
                    self.preset = p.clone();
                    self.wheel.set_range(preset_range(p));
                }
            }
        }
        for i in inputs {
            if let Some(cmd) =
                self.flow
                    .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
            {
                match cmd {
                    FlowCommand::QuitGame => return Next::Quit,
                    FlowCommand::PlaySong => {
                        let n = self.play(ctx);
                        if !matches!(n, Next::Stay) {
                            return n;
                        }
                    }
                    _ => {}
                }
            }
            match i.action {
                Action::Up | Action::Down | Action::Left | Action::Right => self.arrow(i),
                Action::PrevGroup if i.pressed => {
                    self.wheel.prev_group();
                    self.anim = 0.0;
                }
                Action::NextGroup if i.pressed => {
                    self.wheel.next_group();
                    self.anim = 0.0;
                }
                Action::Random if i.pressed => self.select_random(ctx),
                _ => {}
            }
        }
        if let Some(r) = self.repeat {
            if ctx.now >= r.next {
                let d = if matches!(r.action, Action::Up | Action::Left) {
                    -1
                } else {
                    1
                };
                self.scroll(d);
                self.repeat = Some(Repeat {
                    next: r.next + REPEAT_EVERY,
                    ..r
                });
                self.last_scroll = None;
            }
        }
        self.anim *= (-(ctx.dt as f32) * 18.0).exp();
        if self.anim.abs() < 0.001 {
            self.anim = 0.0;
        }
        self.update_preview(ctx);
        if ctx.args.autoplay && ctx.now - self.entered >= AUTOPLAY_START {
            let n = self.play(ctx);
            if !matches!(n, Next::Stay) {
                return n;
            }
        }
        Next::Stay
    }

    fn update_preview(&mut self, ctx: &mut Ctx) {
        let cur = match self.wheel.selected() {
            WheelEntry::Song { song, .. } => Some(song),
            WheelEntry::Random => None,
        };
        if cur != self.preview.song {
            if self.preview.started || self.preview.handle.is_some() {
                ctx.audio.stop_preview(0.25);
            }
            self.preview = Preview {
                song: cur,
                since: ctx.now,
                handle: None,
                started: false,
            };
        }
        let Some(song) = cur else { return };
        if !self.preview.started
            && self.preview.handle.is_none()
            && ctx.now - self.preview.since > 0.35
        {
            let m = &ctx.library.songs[song];
            if let Some(music) = &m.music {
                let len = if m.sample_length > 0.5 {
                    m.sample_length
                } else {
                    12.0
                };
                self.preview.handle =
                    Some(ctx.audio.load_preview(music, m.sample_start.max(0.0), len));
            } else {
                self.preview.started = true; // nothing to play
            }
        }
        if let Some(h) = self.preview.handle.as_mut() {
            if let Some(res) = h.try_take() {
                self.preview.handle = None;
                self.preview.started = true;
                match res {
                    Ok(sound) => ctx.audio.play_preview(
                        sound,
                        PreviewConfig {
                            fade_in: 0.3,
                            fade_out: 1.0,
                            ..PreviewConfig::default()
                        },
                    ),
                    Err(e) => log::warn!("preview: {e}"),
                }
            }
        }
    }

    pub fn leave(&mut self, ctx: &mut Ctx) {
        self.remember(ctx);
        ctx.audio.stop_preview(0.2);
    }

    // ---- drawing --------------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        theme::backdrop(frame);
        self.draw_header(ctx, frame);
        self.draw_info(ctx, frame);
        self.draw_list(ctx, frame);
        frame.rect(
            Rect::new(0.0, H - 70.0, W, 70.0),
            Color::rgba(0.0, 0.0, 0.0, 0.55),
        );
        frame.text(
            ctx.fonts.body,
            &format!(
                "{}   |   Double-tap Up/Down: shift range   |   Up+Down: next group",
                ctx.footer
            ),
            [W * 0.5, H - 52.0],
            &plain(28.0, DIM, Align::Center),
        );
    }

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        frame.rect(
            Rect::new(0.0, 0.0, W, 150.0),
            Color::rgba(0.0, 0.0, 0.0, 0.35),
        );
        frame.text(
            f.heading,
            &self.preset.name,
            [60.0, 22.0],
            &style(64.0, ACCENT, Align::Left),
        );
        frame.text(
            f.body,
            &format!(
                "{}   {}",
                self.preset.speed_mod,
                self.preset.play_mode.label()
            ),
            [64.0, 102.0],
            &plain(30.0, DIM, Align::Left),
        );
        // Group.
        let group = self.wheel.group_name(self.wheel.group());
        frame.text(
            f.heading,
            &format!("<  {group}  >"),
            [W * 0.5, 30.0],
            &style(56.0, TEXT, Align::Center),
        );
        let songs = self.wheel.entries().len().saturating_sub(1);
        frame.text(
            f.body,
            &format!("{songs} song{}", if songs == 1 { "" } else { "s" }),
            [W * 0.5, 100.0],
            &plain(28.0, DIM, Align::Center),
        );
        // Range: small MIN, big NOMINAL, small MAX.
        let r = self.wheel.range();
        let cx = W - 230.0;
        frame.text(
            f.body,
            "MIN",
            [cx - 140.0, 16.0],
            &plain(22.0, DIM, Align::Center),
        );
        frame.text(
            f.body,
            "MAX",
            [cx + 140.0, 16.0],
            &plain(22.0, DIM, Align::Center),
        );
        frame.text(
            f.heading,
            &r.min().to_string(),
            [cx - 140.0, 48.0],
            &style(64.0, DIM, Align::Center),
        );
        frame.text(
            f.heading,
            &r.max().to_string(),
            [cx + 140.0, 48.0],
            &style(64.0, DIM, Align::Center),
        );
        frame.text(
            f.heading,
            &r.nominal().to_string(),
            [cx, 0.0],
            &style(130.0, ACCENT, Align::Center),
        );
    }

    fn draw_info(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        let (x, y, w, h) = (60.0, 190.0, 880.0, 760.0);
        frame.rect(Rect::new(x, y, w, h), PANEL);
        let pad = 40.0;
        match self.wheel.selected() {
            WheelEntry::Random => {
                let empty = self.wheel.entries().len() <= 1;
                frame.text(
                    f.heading,
                    if empty { "NO SONGS" } else { "RANDOM" },
                    [x + pad, y + 40.0],
                    &style(84.0, ACCENT2, Align::Left),
                );
                let r = self.wheel.range();
                let msg = if empty {
                    format!(
                        "Nothing between {} and {} in this group.\nDouble-tap Up/Down to shift the range.",
                        r.min(),
                        r.max()
                    )
                } else {
                    "Start plays a random song from this group.".to_string()
                };
                frame.text(
                    f.body,
                    &msg,
                    [x + pad, y + 170.0],
                    &plain(34.0, TEXT, Align::Left),
                );
            }
            WheelEntry::Song { song, chart } => {
                let m = &ctx.library.songs[song];
                let s = &m.summary;
                frame.text(
                    f.heading,
                    &theme::ellipsize(&s.title, 22),
                    [x + pad, y + 36.0],
                    &style(68.0, TEXT, Align::Left),
                );
                let mut ty = y + 128.0;
                if !m.subtitle.is_empty() {
                    frame.text(
                        f.body,
                        &theme::ellipsize(&m.subtitle, 44),
                        [x + pad, ty],
                        &plain(30.0, DIM, Align::Left),
                    );
                    ty += 44.0;
                }
                frame.text(
                    f.body,
                    &theme::ellipsize(&s.artist, 40),
                    [x + pad, ty],
                    &plain(38.0, TEXT, Align::Left),
                );
                ty += 64.0;
                for (label, value) in [("PACK", s.pack.as_str()), ("BPM", &m.bpm_label())] {
                    frame.text(f.body, label, [x + pad, ty], &plain(26.0, DIM, Align::Left));
                    frame.text(
                        f.body,
                        &theme::ellipsize(value, 36),
                        [x + pad + 110.0, ty - 4.0],
                        &plain(32.0, TEXT, Align::Left),
                    );
                    ty += 48.0;
                }
                // Picked chart.
                let picked = s.charts.iter().find(|c| c.index == chart);
                if let Some(c) = picked {
                    let col = difficulty_color(c.difficulty);
                    let by = y + 420.0;
                    frame.rect(
                        Rect::new(x + pad, by, 300.0, 170.0),
                        col.scale_rgb(0.35).with_alpha(0.9),
                    );
                    frame.rect(Rect::new(x + pad, by, 10.0, 170.0), col);
                    frame.text(
                        f.heading,
                        &c.meter.to_string(),
                        [x + pad + 170.0, by + 10.0],
                        &style(120.0, col, Align::Center),
                    );
                    frame.text(
                        f.body,
                        c.difficulty.as_str(),
                        [x + pad + 330.0, by + 20.0],
                        &plain(40.0, col, Align::Left),
                    );
                    let key = ScoreKey {
                        song: s.id.clone(),
                        style: style_name(self.style).into(),
                        difficulty: c.difficulty.as_str().into(),
                    };
                    let best = match ctx.store.profile().best(&key) {
                        Some(b) => format!(
                            "Best {:.2}%{}",
                            b.percent,
                            if b.failed { "  (failed)" } else { "" }
                        ),
                        None => "No score yet".into(),
                    };
                    frame.text(
                        f.body,
                        &best,
                        [x + pad + 330.0, by + 80.0],
                        &plain(30.0, TEXT, Align::Left),
                    );
                }
                // Every chart of this style, in-range ones bright.
                let r = self.wheel.range();
                let mut cx = x + pad;
                let cy = y + 640.0;
                let mut charts: Vec<_> =
                    s.charts.iter().filter(|c| c.style == self.style).collect();
                charts.sort_by_key(|c| (c.meter, c.difficulty));
                for c in charts {
                    let col = difficulty_color(c.difficulty);
                    let on = r.contains(c.meter);
                    let sel = Some(c.index) == picked.map(|p| p.index);
                    let bg = if sel {
                        col
                    } else if on {
                        col.scale_rgb(0.45)
                    } else {
                        Color::rgba(0.2, 0.2, 0.25, 0.8)
                    };
                    frame.rect(Rect::new(cx, cy, 86.0, 70.0), bg);
                    frame.text(
                        f.heading,
                        &c.meter.to_string(),
                        [cx + 43.0, cy + 8.0],
                        &style(44.0, if on { TEXT } else { DIM }, Align::Center),
                    );
                    cx += 98.0;
                }
            }
        }
    }

    fn draw_list(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        let entries = self.wheel.entries();
        let n = entries.len() as i32;
        let sel = self.wheel.selected_index() as i32;
        let wrap = n > 2 * HALF_ROWS + 1;
        for k in -HALF_ROWS - 1..=HALF_ROWS + 1 {
            let idx = sel + k;
            let idx = if wrap {
                idx.rem_euclid(n)
            } else if (0..n).contains(&idx) {
                idx
            } else {
                continue;
            };
            let y = LIST_CY + (k as f32 + self.anim) * ROW_H - ROW_H * 0.5;
            if !(150.0..H - 80.0 - ROW_H + 4.0).contains(&y) {
                continue;
            }
            let is_sel = k == 0;
            let dist = (k as f32 + self.anim).abs();
            let fade = (1.0 - dist / (HALF_ROWS as f32 + 1.5)).clamp(0.25, 1.0);
            let x = LIST_X + dist * 10.0;
            frame.rect(
                Rect::new(x, y + 3.0, LIST_W, ROW_H - 6.0),
                if is_sel {
                    PANEL_HI
                } else {
                    PANEL.with_alpha(0.7 * fade)
                },
            );
            if is_sel {
                frame.rect(Rect::new(x, y + 3.0, 8.0, ROW_H - 6.0), ACCENT);
            }
            match entries[idx as usize] {
                WheelEntry::Random => {
                    frame.text(
                        f.heading,
                        "RANDOM",
                        [x + 30.0, y + 12.0],
                        &style(40.0, ACCENT2.with_alpha(fade), Align::Left),
                    );
                }
                WheelEntry::Song { song, chart } => {
                    let s = &self.wheel.library().songs[song];
                    let c = s.charts.iter().find(|c| c.index == chart);
                    frame.text(
                        f.body,
                        &theme::ellipsize(&s.title, 34),
                        [x + 30.0, y + 14.0],
                        &plain(36.0, TEXT.with_alpha(fade), Align::Left),
                    );
                    if let Some(c) = c {
                        let col = difficulty_color(c.difficulty);
                        frame.rect(
                            Rect::new(x + LIST_W - 96.0, y + 9.0, 80.0, ROW_H - 18.0),
                            col.scale_rgb(0.4).with_alpha(fade),
                        );
                        frame.text(
                            f.heading,
                            &c.meter.to_string(),
                            [x + LIST_W - 56.0, y + 12.0],
                            &style(38.0, col.with_alpha(fade), Align::Center),
                        );
                    }
                }
            }
        }
    }
}

/// Profile style key for a chart style.
pub fn style_name(s: ChartStyle) -> &'static str {
    match s {
        ChartStyle::Single => "dance-single",
        ChartStyle::Double => "dance-double",
    }
}
