//! The song wheel: groups, MIN / NOMINAL / MAX difficulty range, chart pick,
//! preview audio and the pause/quit rules of docs/SPEC.md, drawn flat and
//! sharp ("Song wheel look").
//!
//! Controls: Up/Down scroll, holding repeats; double-tap Up/Down shifts the
//! range by one; Up+Down together on a pad jumps to the next group;
//! PrevGroup/NextGroup (LB/RB) change group; Random (R3) jumps to a random
//! song; ToggleFilter (Tab / L3) shows every song (out-of-range ones dimmed);
//! Start plays; Back quits.
//!
//! SOLO and DOUBLES: Left/Right scroll too. Multiplayer: player 1 drives the
//! wheel and starts the song; the wheel filters by the easiest player's range
//! and every player's Left/Right changes their own chart (each defaults to
//! the chart closest to their own nominal).

use stepcraft_audio::{LoadHandle, PreviewConfig};
use stepcraft_config::bindings::Action;
use stepcraft_config::{Launcher, ScoreKey};
use stepcraft_gameplay::{
    charts_by_meter, nearest_chart, pick_chart, ChartStyle, ChartSummary, DifficultyRange,
    DoubleTap, FlowCommand, FlowConfig, FlowController, Screen as FlowScreen, Wheel, WheelConfig,
    WheelEntry,
};
use stepcraft_render::{Align, Color, Frame, Rect, Renderer, Sprite, TextureId, UvRect};

use super::{Next, PlayRequest};
use crate::app::{Ctx, Input, Session};
use crate::images::{Decode, ImageLoader, Job, TextureCache};
use crate::library::SongMeta;
use crate::theme::{
    self, difficulty_color, plain, player_color, rgb8, style, ACCENT2, DIM, GOLD, H, INK, LINE,
    PANEL, PANEL_HI, PINK, TEXT, W,
};

/// Rows drawn on each side of the selection (plus one for the scroll).
const HALF_ROWS: i32 = 6;
const ROW_H: f32 = 88.0;
const ROW_GAP: f32 = 8.0;
const LIST_X: f32 = 960.0;
const LIST_W: f32 = 900.0;
const LIST_CY: f32 = 575.0;
const LIST_TOP: f32 = 140.0;
const LIST_BOTTOM: f32 = H - 84.0;
/// Banners wider than this many row heights are scaled down to fit.
const MAX_BANNER_ASPECT: f32 = 3.0;
/// Left info panel.
const PANEL_X: f32 = 60.0;
const PANEL_W: f32 = 840.0;
/// The selected song's background, darkened (before the preset's brightness).
const BG_BRIGHTNESS: f32 = 0.13;
/// Hold-to-scroll: first repeat after, then every.
const REPEAT_DELAY: f64 = 0.40;
const REPEAT_EVERY: f64 = 0.07;
/// Autoplay starts the selected song after this long on the wheel.
const AUTOPLAY_START: f64 = 3.0;
/// Up then Down (or the reverse) within this long counts as "together".
const CHORD_WINDOW: f64 = 0.12;
/// Banner textures kept around (rows scrolled past recently).
const BANNER_CACHE: usize = 48;
/// Textures uploaded per frame at most (keeps frames even while scrolling).
const UPLOADS_PER_FRAME: usize = 4;

/// Converts a preset's min / nominal / max to the wheel's range.
pub fn preset_range(l: &Launcher) -> DifficultyRange {
    DifficultyRange::new(i32::from(l.min), i32::from(l.nominal), i32::from(l.max))
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ImgKey {
    Banner(usize),
    Background(usize),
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

/// The dark song background behind the wheel, cross-faded on song change.
#[derive(Default)]
struct Backdrop {
    /// Song whose background is wanted / shown, and when it appeared.
    shown: Option<(usize, f64)>,
    /// The previous one, fading out.
    prev: Option<usize>,
}

pub struct WheelScreen {
    wheel: Wheel,
    session: Session,
    style: ChartStyle,
    /// Player charts changed with Left/Right for the selected song (simfile
    /// chart index per player; `None` = default pick).
    overrides: Vec<Option<usize>>,
    overrides_song: Option<usize>,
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
    loader: ImageLoader<ImgKey>,
    textures: TextureCache<ImgKey>,
    backdrop: Backdrop,
    now: f64,
}

impl WheelScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        let session = ctx.session.clone().unwrap_or_else(|| {
            Session::new(
                stepcraft_config::PlayMode::Solo,
                vec![stepcraft_config::Launchers::protected_default()],
            )
        });
        let style = ChartStyle::for_mode(session.mode);
        let range = ctx
            .wheel_memory
            .range
            .unwrap_or_else(|| preset_range(&session.presets[session.lowest()]));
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
        wheel.set_show_all(ctx.wheel_memory.show_all);
        if let Some(id) = &ctx.wheel_memory.song_id {
            wheel.select_song(id);
        }
        let players = session.players();
        WheelScreen {
            wheel,
            session,
            style,
            overrides: vec![None; players],
            overrides_song: None,
            flow,
            double_tap,
            last_scroll: None,
            held: [[false; 2]; 5],
            repeat: None,
            preview: Preview::default(),
            entered: ctx.now,
            anim: 0.0,
            loader: ImageLoader::new(2),
            textures: TextureCache::new(BANNER_CACHE),
            backdrop: Backdrop::default(),
            now: ctx.now,
        }
    }

    fn multi(&self) -> bool {
        self.session.players() > 1
    }

    /// Player `p`'s (0-based) range, moved by the double-tap shift.
    fn player_range(&self, p: usize) -> DifficultyRange {
        let base = preset_range(&self.session.presets[p]);
        let lowest = preset_range(&self.session.presets[self.session.lowest()]);
        base.shifted(self.wheel.range().nominal() - lowest.nominal())
    }

    fn selected_song(&self) -> Option<usize> {
        match self.wheel.selected() {
            WheelEntry::Song { song, .. } => Some(song),
            WheelEntry::Random => None,
        }
    }

    /// Player `p`'s chart for library song `song`: their Left/Right choice,
    /// else (SOLO) the wheel's pick, else the chart in their own range
    /// closest to their nominal, else the closest overall.
    fn player_chart(&self, p: usize, song: usize) -> Option<usize> {
        if self.overrides_song == Some(song) {
            if let Some(c) = self.overrides.get(p).copied().flatten() {
                return Some(c);
            }
        }
        let charts = &self.wheel.library().songs[song].charts;
        if !self.multi() {
            if let WheelEntry::Song { song: s, chart } = self.wheel.selected() {
                if s == song {
                    return Some(chart);
                }
            }
        }
        let r = self.player_range(p);
        pick_chart(charts, self.style, r)
            .or_else(|| nearest_chart(charts, self.style, r.nominal()))
            .map(|c| c.index)
    }

    /// Left/Right in multiplayer: step player `p` through the song's charts.
    fn change_difficulty(&mut self, p: usize, dir: isize) {
        let Some(song) = self.selected_song() else {
            return;
        };
        if self.overrides_song != Some(song) {
            self.overrides = vec![None; self.session.players()];
            self.overrides_song = Some(song);
        }
        let cur = self.player_chart(p, song);
        let charts = charts_by_meter(&self.wheel.library().songs[song].charts, self.style);
        let Some(i) = charts.iter().position(|c| Some(c.index) == cur) else {
            return;
        };
        let j = (i as isize + dir).clamp(0, charts.len() as isize - 1) as usize;
        let pick = charts[j].index;
        if let Some(o) = self.overrides.get_mut(p) {
            *o = Some(pick);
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
        ctx.wheel_memory.show_all = self.wheel.show_all();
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
        let Some(song) = self.selected_song() else {
            return Next::Stay; // nothing to play
        };
        let charts: Option<Vec<usize>> = (0..self.session.players())
            .map(|p| self.player_chart(p, song))
            .collect();
        match charts {
            Some(charts) => {
                self.remember(ctx);
                Next::Play(PlayRequest { song, charts })
            }
            None => Next::Stay,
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

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], renderer: &mut Renderer) -> Next {
        self.now = ctx.now;
        if ctx.launchers_changed {
            if let Some(s) = &ctx.session {
                if *s != self.session {
                    self.session = s.clone();
                    self.wheel.set_range(preset_range(&s.presets[s.lowest()]));
                }
            }
        }
        let multi = self.multi();
        for i in inputs {
            // Player 1 starts the song and quits; in SOLO any device is P1.
            if i.player == 1 {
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
            }
            match i.action {
                Action::Left | Action::Right if multi => {
                    if i.pressed {
                        let dir = if i.action == Action::Left { -1 } else { 1 };
                        self.change_difficulty(usize::from(i.player).saturating_sub(1), dir);
                    }
                }
                Action::Up | Action::Down if multi && i.player != 1 => {}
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
                Action::ToggleFilter if i.pressed => {
                    let on = !self.wheel.show_all();
                    self.wheel.set_show_all(on);
                    self.anim = 0.0;
                }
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
        self.update_images(ctx, renderer);
        if ctx.args.autoplay && ctx.now - self.entered >= AUTOPLAY_START {
            let n = self.play(ctx);
            if !matches!(n, Next::Stay) {
                return n;
            }
        }
        Next::Stay
    }

    /// Rows on screen now (with a little margin), as (offset from the
    /// selection, entry index).
    fn visible_rows(&self) -> Vec<(i32, usize)> {
        let entries = self.wheel.entries();
        let n = entries.len() as i32;
        let sel = self.wheel.selected_index() as i32;
        let wrap = n > 2 * HALF_ROWS + 3;
        let mut out = Vec::new();
        for k in -HALF_ROWS - 1..=HALF_ROWS + 1 {
            let idx = sel + k;
            let idx = if wrap {
                idx.rem_euclid(n)
            } else if (0..n).contains(&idx) {
                idx
            } else {
                continue;
            };
            out.push((k, idx as usize));
        }
        out
    }

    /// Queues banners for visible rows (selection last = first decoded) and
    /// the selected song's background; uploads finished images.
    fn update_images(&mut self, ctx: &Ctx, renderer: &mut Renderer) {
        self.textures.next_frame();
        let mut jobs = Vec::new();
        let mut want = Vec::new();
        let mut rows = self.visible_rows();
        // Farther rows first so the nearest end up on top of the stack.
        rows.sort_by_key(|(k, _)| std::cmp::Reverse(k.abs()));
        for (_, idx) in rows {
            if let WheelEntry::Song { song, .. } = self.wheel.entries()[idx] {
                want.push(ImgKey::Banner(song));
                if let Some(p) = &ctx.library.songs[song].banner {
                    if !self.textures.settled(&ImgKey::Banner(song)) {
                        jobs.push(Job {
                            key: ImgKey::Banner(song),
                            path: p.clone(),
                            decode: Decode::Fit {
                                max_w: 1024,
                                max_h: 300,
                            },
                        });
                    }
                }
            }
        }
        // Background of the selected song, once the selection settles a bit.
        if let Some(song) = self.selected_song() {
            if self.backdrop.shown.map(|s| s.0) != Some(song) {
                if let Some((old, _)) = self.backdrop.shown {
                    self.backdrop.prev = Some(old);
                }
                self.backdrop.shown = Some((song, f64::INFINITY));
            }
            let key = ImgKey::Background(song);
            want.push(key);
            if let Some(p) = &ctx.library.songs[song].background {
                if !self.textures.settled(&key) && self.preview.since + 0.15 < ctx.now {
                    let b = self.session.p1().background_brightness;
                    jobs.push(Job {
                        key,
                        path: p.clone(),
                        decode: Decode::Background {
                            max_side: 960,
                            brightness: (BG_BRIGHTNESS * b.max(0.15)).min(1.0),
                        },
                    });
                }
            }
        }
        if let Some(prev) = self.backdrop.prev {
            want.push(ImgKey::Background(prev));
        }
        for k in &want {
            self.textures.get(k);
        }
        self.loader.set_jobs(jobs);
        for (key, res) in self.loader.finished().into_iter().take(UPLOADS_PER_FRAME) {
            match res {
                Ok(img) => self.textures.insert(renderer, key, &img),
                Err(e) => {
                    log::debug!("image {key:?}: {e:#}");
                    self.textures.mark_failed(key);
                }
            }
        }
        // Start the fade once the wanted background is there (or missing).
        if let Some((song, since)) = self.backdrop.shown {
            let ready = self.textures.settled(&ImgKey::Background(song))
                || ctx.library.songs[song].background.is_none();
            if since.is_infinite() && ready {
                self.backdrop.shown = Some((song, ctx.now));
            }
        }
    }

    fn update_preview(&mut self, ctx: &mut Ctx) {
        let cur = self.selected_song();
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

    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        self.remember(ctx);
        ctx.audio.stop_preview(0.2);
        self.loader.set_jobs(Vec::new());
        self.textures.clear(renderer);
    }

    // ---- drawing --------------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        self.draw_backdrop(frame);
        self.draw_info(ctx, frame);
        self.draw_list(ctx, frame);
        // Header last: rows scrolling up slide under it.
        self.draw_header(ctx, frame);
        frame.rect(Rect::new(0.0, H - 64.0, W, 64.0), INK);
        frame.rect(Rect::new(0.0, H - 64.0, W, 2.0), LINE);
        let lr = if self.multi() {
            "Left/Right: your difficulty"
        } else {
            "Double-tap Up/Down: shift range"
        };
        frame.text(
            ctx.fonts.body,
            &format!(
                "{}   |   {lr}   |   Up+Down: next group   |   Tab / L3: show all",
                ctx.footer
            ),
            [W * 0.5, H - 48.0],
            &plain(26.0, DIM, Align::Center),
        );
    }

    /// Dark background: the selected song's background tone-mapped dark.
    ///
    /// TODO(projectM): on the High tier draw the projectM visualizer here
    /// (fed by the preview audio, through the same darkening tone map) and
    /// keep this image path for the Low tier.
    fn draw_backdrop(&self, frame: &mut Frame<'_>) {
        theme::backdrop(frame);
        let fade = |since: f64| ((self.now - since) / 0.35).clamp(0.0, 1.0) as f32;
        let alpha_now = self
            .backdrop
            .shown
            .map_or(0.0, |(_, t)| if t.is_finite() { fade(t) } else { 0.0 });
        if alpha_now < 1.0 {
            if let Some(prev) = self.backdrop.prev {
                self.draw_cover(frame, ImgKey::Background(prev), 1.0);
            }
        }
        if let Some((song, _)) = self.backdrop.shown {
            self.draw_cover(frame, ImgKey::Background(song), alpha_now);
        }
    }

    fn draw_cover(&self, frame: &mut Frame<'_>, key: ImgKey, alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        if let Some((tex, size)) = self.textures.peek(&key) {
            let mut s = Sprite::new(tex, [W * 0.5, H * 0.5], [W, H]);
            s.uv = UvRect::cover(size, [W, H]);
            s.color = Color::WHITE.with_alpha(alpha);
            frame.sprite(&s);
        }
    }

    /// A banner texture fitted to `h` pixels high, right-aligned at `right`,
    /// at most `max_aspect * h` wide (wider ones scale down, centred
    /// vertically). Returns the drawn width.
    fn draw_banner(
        frame: &mut Frame<'_>,
        tex: (TextureId, [u32; 2]),
        right: f32,
        top: f32,
        h: f32,
        max_aspect: f32,
        alpha: f32,
    ) -> f32 {
        let (id, size) = tex;
        let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
        let (w, bh) = if aspect > max_aspect {
            (h * max_aspect, h * max_aspect / aspect)
        } else {
            (h * aspect, h)
        };
        let mut s = Sprite::new(id, [right - w * 0.5, top + h * 0.5], [w, bh]);
        s.color = Color::WHITE.with_alpha(alpha);
        frame.sprite(&s);
        w
    }

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        frame.rect(Rect::new(0.0, 0.0, W, 120.0), INK.with_alpha(0.92));
        frame.rect(Rect::new(0.0, 120.0, W, 2.0), LINE);
        // Left: presets.
        if self.multi() {
            frame.text(
                f.heading,
                self.session.mode.label(),
                [60.0, 18.0],
                &style(44.0, TEXT, Align::Left),
            );
            let mut x = 60.0;
            for (p, l) in self.session.presets.iter().enumerate() {
                let t = format!("P{} {}", p + 1, l.name);
                frame.text(
                    f.body,
                    &t,
                    [x, 74.0],
                    &plain(26.0, player_color(p + 1), Align::Left),
                );
                x += frame.measure_text(f.body, &t, 26.0)[0] + 28.0;
            }
        } else {
            let p = self.session.p1();
            frame.text(
                f.heading,
                &p.name,
                [60.0, 14.0],
                &style(60.0, PINK, Align::Left),
            );
            frame.text(
                f.body,
                &format!("{}   {}", p.speed_mod, self.session.mode.label()),
                [62.0, 80.0],
                &plain(26.0, DIM, Align::Left),
            );
        }
        // Centre: group, count and the filter state.
        let group = self.wheel.group_name(self.wheel.group());
        frame.text(
            f.heading,
            &format!("<  {group}  >"),
            [W * 0.5, 14.0],
            &style(50.0, TEXT, Align::Center),
        );
        let songs = self.wheel.entries().len().saturating_sub(1);
        let r = self.wheel.range();
        let (label, bg, fg) = if self.wheel.show_all() {
            ("ALL SONGS".to_string(), PINK, Color::WHITE)
        } else {
            (format!("RANGE {}", r.label()), PANEL_HI, TEXT)
        };
        let count = format!("{songs} song{}", if songs == 1 { "" } else { "s" });
        let cw = frame.measure_text(f.body, &count, 26.0)[0];
        let lw = frame.measure_text(f.body, &label, 22.0)[0] + 24.0;
        let total = cw + 16.0 + lw;
        let x0 = W * 0.5 - total * 0.5;
        frame.text(f.body, &count, [x0, 78.0], &plain(26.0, DIM, Align::Left));
        frame.rect(Rect::new(x0 + cw + 16.0, 76.0, lw, 34.0), bg);
        frame.text(
            f.body,
            &label,
            [x0 + cw + 16.0 + lw * 0.5, 80.0],
            &plain(22.0, fg, Align::Center),
        );
        // Right: small MIN, big NOMINAL, small MAX.
        let cx = W - 230.0;
        for (dx, txt, lab) in [(-140.0, r.min(), "MIN"), (140.0, r.max(), "MAX")] {
            frame.text(
                f.body,
                lab,
                [cx + dx, 12.0],
                &plain(20.0, DIM, Align::Center),
            );
            frame.text(
                f.heading,
                &txt.to_string(),
                [cx + dx, 40.0],
                &style(56.0, DIM, Align::Center),
            );
        }
        frame.text(
            f.heading,
            &r.nominal().to_string(),
            [cx, 0.0],
            &style(112.0, GOLD, Align::Center),
        );
    }

    fn draw_info(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        let (x, y, w) = (PANEL_X, 150.0, PANEL_W);
        let bottom = H - 84.0;
        frame.rect(Rect::new(x, y, w, bottom - y), INK.with_alpha(0.88));
        let Some(song) = self.selected_song() else {
            let empty = self.wheel.entries().len() <= 1;
            frame.text(
                f.heading,
                if empty { "NO SONGS" } else { "RANDOM" },
                [x + 40.0, y + 40.0],
                &style(84.0, ACCENT2, Align::Left),
            );
            let r = self.wheel.range();
            let msg = if empty {
                format!(
                    "Nothing between {} and {} in this group.\nDouble-tap Up/Down to shift the range,\nor Tab / L3 to show every song.",
                    r.min(),
                    r.max()
                )
            } else {
                "Start plays a random song from this group.".to_string()
            };
            frame.text(
                f.body,
                &msg,
                [x + 40.0, y + 170.0],
                &plain(32.0, TEXT, Align::Left),
            );
            return;
        };
        let m = &ctx.library.songs[song];
        // Banner box, 3:1.
        let bh = w / 3.0;
        let row_bg = m.row_color.map_or(PANEL, rgb8);
        frame.rect(Rect::new(x, y, w, bh), row_bg);
        match self.textures.peek(&ImgKey::Banner(song)) {
            Some(tex) => {
                let aspect = tex.1[0].max(1) as f32 / tex.1[1].max(1) as f32;
                let dw = (bh * aspect).min(w);
                Self::draw_banner(frame, tex, x + (w + dw) * 0.5, y, bh, 3.0, 1.0);
            }
            None => {
                let fg = m.text_color.map_or(TEXT, rgb8);
                let t = theme::fit_text(frame, f.heading, &m.summary.title, 64.0, w - 80.0);
                frame.text(
                    f.heading,
                    &t,
                    [x + w * 0.5, y + bh * 0.5 - 40.0],
                    &plain(64.0, fg, Align::Center),
                );
            }
        }
        // Title, artist.
        let mut ty = y + bh + 22.0;
        let title = theme::fit_text(frame, f.heading, &m.summary.title, 48.0, w - 40.0);
        frame.text(
            f.heading,
            &title,
            [x + 24.0, ty],
            &style(48.0, TEXT, Align::Left),
        );
        ty += 62.0;
        let mut artist = m.summary.artist.clone();
        if !m.subtitle.is_empty() {
            artist = format!("{artist}   {}", m.subtitle);
        }
        let artist = theme::fit_text(frame, f.body, &artist, 30.0, w - 40.0);
        frame.text(
            f.body,
            &artist,
            [x + 24.0, ty],
            &plain(30.0, DIM, Align::Left),
        );
        ty += 54.0;
        // Length, BPM, pack.
        let cols = [
            ("LENGTH", m.length_label()),
            ("BPM", m.bpm_label()),
            ("PACK", m.summary.pack.clone()),
        ];
        let cw = [180.0, 220.0, w - 400.0 - 48.0];
        let mut cx = x + 24.0;
        for ((label, value), cwid) in cols.iter().zip(cw) {
            frame.text(f.body, label, [cx, ty], &plain(20.0, DIM, Align::Left));
            let v = theme::fit_text(frame, f.body, value, 34.0, cwid - 16.0);
            frame.text(f.body, &v, [cx, ty + 24.0], &plain(34.0, TEXT, Align::Left));
            cx += cwid;
        }
        ty += 84.0;
        frame.rect(Rect::new(x + 24.0, ty, w - 48.0, 2.0), LINE);
        ty += 18.0;
        let picks: Vec<Option<usize>> = (0..self.session.players())
            .map(|p| self.player_chart(p, song))
            .collect();
        ty = self.draw_difficulties(ctx, frame, song, &picks, x, ty, w);
        self.draw_stats(ctx, frame, m, &picks, x, ty.max(bottom - 150.0), w);
    }

    /// Every chart of the style, easiest first, with each player's marker.
    #[allow(clippy::too_many_arguments)]
    fn draw_difficulties(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        song: usize,
        picks: &[Option<usize>],
        x: f32,
        y: f32,
        w: f32,
    ) -> f32 {
        let f = ctx.fonts;
        let s = &self.wheel.library().songs[song];
        let charts = charts_by_meter(&s.charts, self.style);
        let r = self.wheel.range();
        let row_h = 46.0;
        let max_rows = 6;
        let mut ry = y;
        for c in charts.iter().take(max_rows) {
            let col = difficulty_color(c.difficulty);
            let on = r.contains(c.meter);
            let chosen: Vec<usize> = picks
                .iter()
                .enumerate()
                .filter(|(_, p)| **p == Some(c.index))
                .map(|(i, _)| i + 1)
                .collect();
            let lx = x + 24.0;
            let lw = w - 48.0;
            frame.rect(
                Rect::new(lx, ry, lw, row_h - 6.0),
                if chosen.is_empty() { PANEL } else { PANEL_HI },
            );
            frame.rect(Rect::new(lx, ry, 10.0, row_h - 6.0), col);
            let name_col = if on { col } else { col.lerp(DIM, 0.6) };
            frame.text(
                f.body,
                c.difficulty.as_str(),
                [lx + 28.0, ry + 4.0],
                &plain(28.0, name_col, Align::Left),
            );
            frame.text(
                f.heading,
                &c.meter.to_string(),
                [lx + 300.0, ry + 1.0],
                &plain(34.0, if on { TEXT } else { DIM }, Align::Right),
            );
            // Player markers.
            let mut mx = lx + 330.0;
            for p in &chosen {
                let pc = player_color(*p);
                frame.rect(Rect::new(mx, ry + 5.0, 62.0, row_h - 16.0), pc);
                frame.text(
                    f.heading,
                    &format!("P{p}"),
                    [mx + 31.0, ry + 5.0],
                    &plain(26.0, INK, Align::Center),
                );
                mx += 72.0;
            }
            // Best score (P1's chart only; the profile is P1's).
            if chosen.first() == Some(&1) {
                let key = ScoreKey {
                    song: s.id.clone(),
                    style: style_name(self.style).into(),
                    difficulty: c.difficulty.as_str().into(),
                };
                let best = match ctx.store.profile().best(&key) {
                    Some(b) => {
                        format!("Best {:.2}%{}", b.percent, if b.failed { " F" } else { "" })
                    }
                    None => "No score".into(),
                };
                frame.text(
                    f.body,
                    &best,
                    [lx + lw - 16.0, ry + 7.0],
                    &plain(24.0, DIM, Align::Right),
                );
            }
            ry += row_h;
        }
        if charts.len() > max_rows {
            frame.text(
                f.body,
                &format!("+{} more", charts.len() - max_rows),
                [x + 24.0, ry],
                &plain(22.0, DIM, Align::Left),
            );
            ry += 28.0;
        }
        ry + 10.0
    }

    /// Step counts of each player's chart: one row per player.
    #[allow(clippy::too_many_arguments)]
    fn draw_stats(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        m: &SongMeta,
        picks: &[Option<usize>],
        x: f32,
        y: f32,
        w: f32,
    ) {
        let f = ctx.fonts;
        let labels = [
            "TAPS", "JUMPS", "HOLDS", "MINES", "HANDS", "ROLLS", "LIFTS", "FAKES",
        ];
        let lead = if self.multi() { 60.0 } else { 0.0 };
        let cw = (w - 48.0 - lead) / labels.len() as f32;
        let x0 = x + 24.0 + lead;
        for (i, l) in labels.iter().enumerate() {
            frame.text(
                f.body,
                l,
                [x0 + i as f32 * cw, y],
                &plain(19.0, DIM, Align::Left),
            );
        }
        let row_h = if picks.len() > 2 { 30.0 } else { 40.0 };
        let px = if picks.len() > 2 { 26.0 } else { 32.0 };
        for (p, pick) in picks.iter().enumerate() {
            let ry = y + 26.0 + p as f32 * row_h;
            let Some(c) = pick else { continue };
            let st = m.chart_stats(*c);
            if self.multi() {
                frame.text(
                    f.heading,
                    &format!("P{}", p + 1),
                    [x + 24.0, ry],
                    &plain(px * 0.85, player_color(p + 1), Align::Left),
                );
            }
            let vals = [
                st.taps, st.jumps, st.holds, st.mines, st.hands, st.rolls, st.lifts, st.fakes,
            ];
            for (i, v) in vals.iter().enumerate() {
                frame.text(
                    f.body,
                    &v.to_string(),
                    [x0 + i as f32 * cw, ry],
                    &plain(px, if *v > 0 { TEXT } else { DIM }, Align::Left),
                );
            }
        }
    }

    fn draw_list(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        let entries = self.wheel.entries();
        let step = ROW_H + ROW_GAP;
        let mut selected_rect = None;
        for (k, idx) in self.visible_rows() {
            let y = LIST_CY + (k as f32 + self.anim) * step - ROW_H * 0.5;
            // Rows may slide under the header and footer (drawn on top).
            if y + ROW_H < LIST_TOP - 30.0 || y > LIST_BOTTOM + 30.0 {
                continue;
            }
            let is_sel = k == 0;
            let x = LIST_X;
            let r = Rect::new(x, y, LIST_W, ROW_H);
            match entries[idx] {
                WheelEntry::Random => {
                    frame.rect(r, PANEL);
                    frame.rect(Rect::new(x, y, 84.0, ROW_H), ACCENT2);
                    frame.text(
                        f.heading,
                        "?",
                        [x + 42.0, y + 12.0],
                        &plain(52.0, INK, Align::Center),
                    );
                    frame.text(
                        f.heading,
                        "RANDOM",
                        [x + 112.0, y + 18.0],
                        &plain(44.0, ACCENT2, Align::Left),
                    );
                }
                WheelEntry::Song { song, chart } => {
                    self.draw_row(ctx, frame, r, song, chart);
                }
            }
            if is_sel {
                selected_rect = Some(r);
            }
        }
        if let Some(r) = selected_rect {
            theme::outline(
                frame,
                Rect::new(r.x - 7.0, r.y - 7.0, r.w + 14.0, r.h + 14.0),
                7.0,
                PINK,
            );
        }
    }

    /// One song row: difficulty chip, title and artist on the banner's
    /// left-edge colour, banner right-aligned at row height.
    fn draw_row(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, song: usize, chart: usize) {
        let f = ctx.fonts;
        let m = &ctx.library.songs[song];
        let s = &self.wheel.library().songs[song];
        let bg = m.row_color.map_or(PANEL, rgb8);
        let fg = m.text_color.map_or(TEXT, rgb8);
        frame.rect(r, bg);
        // Meter chip in the difficulty colour.
        let chip = 84.0;
        let c: Option<&ChartSummary> = s.charts.iter().find(|c| c.index == chart);
        if let Some(c) = c {
            frame.rect(
                Rect::new(r.x, r.y, chip, r.h),
                difficulty_color(c.difficulty),
            );
            frame.text(
                f.heading,
                &c.meter.to_string(),
                [r.x + chip * 0.5, r.y + 16.0],
                &plain(48.0, INK, Align::Center),
            );
        }
        // Banner, right-aligned, fitted to the row height.
        let banner_w = match self.textures.peek(&ImgKey::Banner(song)) {
            Some(tex) => Self::draw_banner(frame, tex, r.x + r.w, r.y, r.h, MAX_BANNER_ASPECT, 1.0),
            None => 0.0,
        };
        let tx = r.x + chip + 24.0;
        let max_w = (r.x + r.w - banner_w - 20.0 - tx).max(60.0);
        let title = theme::fit_text(frame, f.body, &s.title, 36.0, max_w);
        frame.text(
            f.body,
            &title,
            [tx, r.y + 8.0],
            &plain(36.0, fg, Align::Left),
        );
        let artist = theme::fit_text(frame, f.body, &s.artist, 24.0, max_w);
        frame.text(
            f.body,
            &artist,
            [tx, r.y + 52.0],
            &plain(24.0, fg.with_alpha(0.85), Align::Left),
        );
        // Outside the range (filter off): dimmed.
        if self.wheel.show_all() && !self.wheel.in_range(song) {
            frame.rect(r, INK.with_alpha(0.62));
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
