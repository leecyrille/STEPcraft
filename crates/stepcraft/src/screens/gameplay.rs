//! Gameplay: notes positioned from the audio clock with the preset's speed
//! mod, judging from input timestamps converted to song time, life bar,
//! pause and exit rules, autoplay.

use std::sync::Arc;

use anyhow::{Context, Result};
use stepcraft_audio::{LoadHandle, Sound};
use stepcraft_chart::{load_song_file, Chart, Song, TimingData};
use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::settings::JudgeWindows;
use stepcraft_config::{Launcher, Score, ScoreKey};
use stepcraft_gameplay::{
    ChartStyle, FailMode, FlowCommand, FlowConfig, FlowController, GameplayConfig, HoldResult,
    JudgeEvent, PlayerSession, Screen as FlowScreen, SpeedMod, TapJudgment, TimingWindows,
};
use stepcraft_input::column;
use stepcraft_render::{
    layout_fields, Align, Color, FieldLayout, Frame, LaneView, NoteSkin, NoteView, NotefieldView,
    Rect, Renderer, TextureId,
};

use super::results::{PlayerResult, ResultsData};
use super::wheel::style_name;
use super::Next;
use crate::app::{Ctx, Input};
use crate::autoplay::{self, AutoPlayer};
use crate::library::SongMeta;
use crate::notes::{self, FieldNote, Scroll};
use crate::theme::{self, judgment_color, pal, plain, style, H, W};

/// Seconds of silence before the song's time 0 (at least).
const LEAD_IN: f64 = 2.0;
/// After the last note (and the music) end, wait this long before results.
const OUTRO: f64 = 1.5;
const RECEPTOR_Y: f32 = 190.0;
const PREFERRED_SPACING: f32 = 128.0;
/// How long judgment text stays up.
const JUDGMENT_SECONDS: f64 = 0.7;

/// What to play: indices from the wheel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayRequest {
    /// Index into the song library.
    pub song: usize,
    /// Simfile chart index per player (P1 first).
    pub charts: Vec<usize>,
}

enum State {
    Loading(LoadHandle),
    Playing,
    Paused,
    /// Ending (song over or everyone failed), results at this app time.
    Ending {
        at: f64,
    },
}

struct Player {
    preset: Launcher,
    chart: Chart,
    timing: TimingData,
    notes: Vec<FieldNote>,
    speed: SpeedMod,
    session: PlayerSession,
    auto: Option<AutoPlayer>,
    lanes: Vec<LaneView>,
    /// Last row judgment and when (song time).
    judgment: Option<(TapJudgment, f64)>,
    /// Last OK/NG and when.
    hold: Option<(bool, f64)>,
    /// Life (0-1) sampled every [`LIFE_SAMPLE`] seconds of song time, for
    /// the results graph.
    life_trace: Vec<f32>,
}

/// Song seconds between life samples for the results graph.
const LIFE_SAMPLE: f64 = 0.5;

pub struct GameplayScreen {
    meta: SongMeta,
    request: PlayRequest,
    mode: PlayMode,
    columns: u8,
    players: Vec<Player>,
    layout: FieldLayout,
    note_size: f32,
    state: State,
    flow: FlowController,
    bg: Option<TextureId>,
    song_time: f64,
    /// Earliest time the song starts (lead-in before the first note).
    start: f64,
    visual_offset: f64,
    last_time: f64,
    has_music: bool,
    views: std::cell::RefCell<Vec<NoteView>>,
    autoplay: bool,
}

fn windows_from(j: &JudgeWindows) -> TimingWindows {
    let d = TimingWindows::default();
    let ms = |v: Option<f64>, def: f64| v.map_or(def, |m| m / 1000.0);
    TimingWindows {
        marvelous: ms(j.marvelous_ms, d.marvelous),
        perfect: ms(j.perfect_ms, d.perfect),
        great: ms(j.great_ms, d.great),
        good: ms(j.good_ms, d.good),
        boo: ms(j.boo_ms, d.boo),
        hold: ms(j.hold_ms, d.hold),
        roll: ms(j.roll_ms, d.roll),
        ..d
    }
}

/// The game crate's speed mod type from the config's.
pub fn speed_mod(l: &Launcher) -> SpeedMod {
    l.speed_mod.to_string().parse().unwrap_or_default()
}

impl GameplayScreen {
    pub fn new(ctx: &mut Ctx, renderer: &mut Renderer, request: PlayRequest) -> Result<Self> {
        let meta = ctx
            .library
            .songs
            .get(request.song)
            .cloned()
            .context("song index out of range")?;
        let song: Song = load_song_file(&meta.file)
            .with_context(|| format!("loading {}", meta.file.display()))?;
        let session = ctx.session.clone().unwrap_or_else(|| {
            crate::app::Session::new(
                PlayMode::Solo,
                vec![stepcraft_config::Launchers::protected_default()],
            )
        });
        let mode = session.mode;
        let columns = ChartStyle::for_mode(mode).columns();
        let fields = session.players();
        let layout = layout_fields(W, fields, usize::from(columns), PREFERRED_SPACING, 80.0);
        let note_size = layout.spacing * 0.96;
        let s = ctx.store.settings();
        let autoplay = ctx.args.autoplay;
        let mut players = Vec::with_capacity(fields);
        for f in 0..fields {
            let preset = session.presets[f].clone();
            let index = request
                .charts
                .get(f)
                .or(request.charts.first())
                .copied()
                .context("no chart picked")?;
            let chart = song
                .charts
                .get(index)
                .cloned()
                .context("chart index out of range")?;
            let timing = chart.timing(&song).clone();
            let config = GameplayConfig {
                windows: windows_from(&s.gameplay.judge_windows),
                fail: if preset.fail {
                    FailMode::On
                } else {
                    FailMode::Off
                },
                ..GameplayConfig::default()
            };
            let notes = notes::prepare(&chart.notes, &timing, columns);
            players.push(Player {
                session: PlayerSession::new(&chart.notes, &timing, columns, &config),
                auto: autoplay
                    .then(|| AutoPlayer::new(autoplay::script(&chart.notes, &timing, columns))),
                lanes: layout.lanes(f, usize::from(columns)),
                judgment: None,
                hold: None,
                life_trace: Vec::new(),
                speed: speed_mod(&preset),
                preset,
                chart,
                timing,
                notes,
            });
        }
        let last_time = players
            .iter()
            .flat_map(|p| p.notes.iter().map(|n| n.end_time))
            .fold(0.0_f64, f64::max);
        let first_time = players
            .iter()
            .filter_map(|p| p.notes.first().map(|n| n.time))
            .fold(0.0_f64, f64::min);
        let start = (-LEAD_IN).min(first_time - LEAD_IN);
        let preset = session.p1().clone();

        let bg = meta.background.as_ref().and_then(|p| {
            match crate::background::load(p, preset.background_brightness) {
                Ok(img) => Some(renderer.create_texture(&img)),
                Err(e) => {
                    log::warn!("background: {e:#}");
                    None
                }
            }
        });

        let (state, has_music) = match &meta.music {
            Some(m) => (State::Loading(ctx.audio.load_song(m)), true),
            None => {
                log::warn!("{}: no music file, playing silent", meta.summary.title);
                ctx.audio.play(None, start);
                (State::Playing, false)
            }
        };
        ctx.audio.stop_preview(0.1);
        let flow = FlowController::new(FlowConfig {
            hold_to_exit_seconds: f64::from(s.gameplay.hold_start_exit_ms) / 1000.0,
        });
        for (i, p) in players.iter().enumerate() {
            log::info!(
                "P{} playing {} [{} {}] {} {}",
                i + 1,
                meta.summary.title,
                p.chart.difficulty.as_str(),
                p.chart.meter,
                p.preset.speed_mod,
                mode.label()
            );
        }
        Ok(GameplayScreen {
            visual_offset: ctx.store.machine().audio.visual_offset_ms / 1000.0,
            meta,
            request,
            mode,
            columns,
            players,
            layout,
            note_size,
            state,
            flow,
            bg,
            song_time: start,
            start,
            last_time,
            has_music,
            views: std::cell::RefCell::new(Vec::new()),
            autoplay,
        })
    }

    fn start_time(&self) -> f64 {
        self.start
    }

    fn flow_screen(&self) -> FlowScreen {
        match self.state {
            State::Paused => FlowScreen::Paused,
            _ => FlowScreen::Playing,
        }
    }

    fn apply_events(&mut self, p: usize, events: Vec<JudgeEvent>) {
        let pl = &mut self.players[p];
        for e in events {
            match e {
                JudgeEvent::Tap {
                    column, judgment, ..
                } => {
                    if judgment != TapJudgment::Miss {
                        if let Some(l) = pl.lanes.get_mut(usize::from(column)) {
                            l.flash = 1.0;
                            l.flash_color = judgment_color(judgment);
                        }
                    }
                }
                JudgeEvent::Row { judgment, time, .. } => pl.judgment = Some((judgment, time)),
                JudgeEvent::Hold {
                    result,
                    time,
                    column,
                    ..
                } => {
                    let ok = result == HoldResult::Held;
                    if result != HoldResult::Missed {
                        pl.hold = Some((ok, time));
                    }
                    if ok {
                        if let Some(l) = pl.lanes.get_mut(usize::from(column)) {
                            l.flash = 1.0;
                            l.flash_color = pal().hold_ok;
                        }
                    }
                }
                JudgeEvent::Mine { .. } => {}
            }
        }
    }

    fn results(&self, ctx: &mut Ctx) -> Next {
        let style = ChartStyle::for_mode(self.mode);
        let mut players: Vec<PlayerResult> = self
            .players
            .iter()
            .map(|p| {
                let mut life = p.life_trace.clone();
                life.push(p.session.life.life() as f32);
                PlayerResult {
                    grade: p.session.grade(),
                    percent: p.session.score.percent(),
                    counts: *p.session.score.counts(),
                    max_combo: p.session.score.max_combo(),
                    failed: p.session.life.is_failed(),
                    difficulty: p.chart.difficulty,
                    meter: p.chart.meter,
                    speed_mod: p.preset.speed_mod.to_string(),
                    preset: p.preset.name.clone(),
                    life,
                    outcome: None,
                }
            })
            .collect();
        ctx.stage += 1;
        if !self.autoplay {
            let id = &self.meta.summary.id;
            if let Err(e) = ctx.store.record_play(id) {
                log::warn!("record play: {e}");
            }
            // Every player's score is saved under their preset's name (their
            // profile for now). Players go in order, so a record set by P1
            // counts as "the record" for P2.
            for (r, p) in players.iter_mut().zip(&self.players) {
                let c = &r.counts;
                let score = Score {
                    percent: (r.percent * 100.0).clamp(0.0, 100.0),
                    marvelous: c.marvelous,
                    perfect: c.perfect,
                    great: c.great,
                    good: c.good,
                    boo: c.boo,
                    miss: c.miss,
                    ok: c.held,
                    ng: c.let_go + c.missed_hold,
                    max_combo: r.max_combo,
                    failed: r.failed,
                    grade: r.grade.label().to_string(),
                    speed_mod: Some(p.preset.speed_mod.to_string()),
                    achieved: stepcraft_config::now_unix(),
                };
                let key = ScoreKey {
                    song: id.clone(),
                    style: style_name(style).into(),
                    difficulty: p.chart.difficulty.as_str().into(),
                };
                match ctx.store.record_score(&p.preset.name, key, score) {
                    Ok(o) => {
                        if o.new_best {
                            log::info!("{}: new best", p.preset.name);
                        }
                        r.outcome = Some(o);
                    }
                    Err(e) => log::warn!("record score: {e}"),
                }
            }
        }
        Next::Results(Box::new(ResultsData {
            meta: self.meta.clone(),
            mode: self.mode,
            players,
            autoplay: self.autoplay,
            request: self.request.clone(),
        }))
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], _r: &mut Renderer) -> Next {
        // Loading → play with lead-in.
        if let State::Loading(h) = &mut self.state {
            if let Some(res) = h.try_take() {
                let start = self.start_time();
                match res {
                    Ok(sound) => ctx.audio.play(Some(sound as Arc<Sound>), start),
                    Err(e) => {
                        log::warn!("music: {e}; playing silent");
                        self.has_music = false;
                        ctx.audio.play(None, start);
                    }
                }
                self.state = State::Playing;
            }
        }
        let loading = matches!(self.state, State::Loading(_));
        if !loading {
            self.song_time = ctx.audio.song_time();
        }

        // Start / Back (pause, exits, quit) and arrows.
        for i in inputs {
            if matches!(i.action, Action::Start | Action::Back) {
                let screen = self.flow_screen();
                if let Some(cmd) = self
                    .flow
                    .input(screen, i.player, i.action, i.pressed, i.time)
                {
                    match self.command(ctx, cmd) {
                        Next::Stay => {}
                        n => return n,
                    }
                }
                continue;
            }
            if loading || !matches!(self.state, State::Playing) || self.autoplay {
                continue;
            }
            let Some(col) = column(i.action, i.side) else {
                continue;
            };
            let p = usize::from(i.player).wrapping_sub(1);
            if p >= self.players.len() || col >= self.columns {
                continue;
            }
            let t = self.song_time - i.age;
            let ev = if i.pressed {
                self.players[p].session.press(col, t)
            } else {
                self.players[p].session.release(col, t)
            };
            self.apply_events(p, ev);
        }
        if let Some(cmd) = self.flow.update(self.flow_screen(), ctx.now) {
            match self.command(ctx, cmd) {
                Next::Stay => {}
                n => return n,
            }
        }
        if loading {
            return Next::Stay;
        }

        // Autoplay and clock.
        if matches!(self.state, State::Playing | State::Ending { .. }) {
            let now = self.song_time;
            for p in 0..self.players.len() {
                let due: Vec<_> = self.players[p]
                    .auto
                    .as_mut()
                    .map(|a| a.due(now).to_vec())
                    .unwrap_or_default();
                for a in due {
                    let ev = if a.pressed {
                        self.players[p].session.press(a.column, a.time)
                    } else {
                        self.players[p].session.release(a.column, a.time)
                    };
                    self.apply_events(p, ev);
                }
                let ev = self.players[p].session.update(now);
                self.apply_events(p, ev);
            }
        }

        // Life graph samples (from the first beat on).
        if matches!(self.state, State::Playing) && self.song_time >= 0.0 {
            for pl in &mut self.players {
                let due = (self.song_time / LIFE_SAMPLE) as usize + 1;
                while pl.life_trace.len() < due {
                    pl.life_trace.push(pl.session.life.life() as f32);
                }
            }
        }

        // Lane glow and flash decay.
        let decay = (ctx.dt * 4.0) as f32;
        for pl in &mut self.players {
            for (c, lane) in pl.lanes.iter_mut().enumerate() {
                lane.flash = (lane.flash - decay).max(0.0);
                if pl.session.judge.is_held(c as u8) {
                    lane.glow = 1.0;
                } else {
                    lane.glow = (lane.glow - decay * 2.5).max(0.0);
                }
            }
        }

        // End of song.
        match self.state {
            State::Playing => {
                let all_stopped = self.players.iter().all(|p| p.session.is_stopped());
                let all_done = self.players.iter().all(|p| p.session.is_finished());
                let music_over = !self.has_music || ctx.audio.song_ended();
                let past_last = self.song_time - self.last_time;
                // A long outro in the music doesn't make people wait more than 8 s.
                let over = all_done && ((past_last > 0.5 && music_over) || past_last > 8.0);
                if all_stopped || over {
                    self.state = State::Ending {
                        at: ctx.now + OUTRO,
                    };
                }
            }
            State::Ending { at } if ctx.now >= at => {
                ctx.audio.stop();
                return self.results(ctx);
            }
            _ => {}
        }
        Next::Stay
    }

    fn command(&mut self, ctx: &mut Ctx, cmd: FlowCommand) -> Next {
        match cmd {
            FlowCommand::QuitGame => Next::Quit,
            FlowCommand::ExitToWheel => {
                ctx.audio.stop();
                Next::Wheel
            }
            FlowCommand::Pause => {
                if matches!(self.state, State::Playing) {
                    ctx.audio.pause();
                    self.state = State::Paused;
                }
                Next::Stay
            }
            FlowCommand::Unpause => {
                if matches!(self.state, State::Paused) {
                    ctx.audio.resume();
                    self.state = State::Playing;
                }
                Next::Stay
            }
            FlowCommand::PlaySong => Next::Stay,
        }
    }

    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        ctx.audio.stop();
        if let Some(t) = self.bg.take() {
            renderer.free_texture(t);
        }
    }

    // ---- drawing --------------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        match self.bg {
            // Brightness is already baked in by the tone map.
            Some(t) => frame.background(t, 1.0),
            None => theme::backdrop(frame),
        }
        let field_w = self.layout.spacing * f32::from(self.columns) + 40.0;
        let draw_time = self.song_time - self.visual_offset;
        let mut views = self.views.borrow_mut();
        let skin = match ctx.store.settings().gameplay.noteskin {
            stepcraft_config::NoteSkin::Cel => NoteSkin::Cel,
            stepcraft_config::NoteSkin::Classic => NoteSkin::Classic,
        };
        for (fi, pl) in self.players.iter().enumerate() {
            let scroll = Scroll {
                speed: pl.speed,
                receptor_y: RECEPTOR_Y,
                px_per_beat: self.note_size,
                bottom: H + self.note_size,
                top: -self.note_size,
            };
            let beat = pl.timing.beat_at_time(draw_time);
            let pulse = if beat >= 0.0 {
                (1.0 - beat.fract() as f32).powi(3)
            } else {
                0.0
            };
            let cx = self.layout.centers[fi];
            // Screen filter behind the notefield for readability.
            frame.rect(
                Rect::new(cx - field_w * 0.5, 0.0, field_w, H),
                Color::rgba(0.0, 0.0, 0.0, 0.45),
            );
            // Each player's field carries their colour along the top.
            if self.players.len() > 1 {
                frame.rect(
                    Rect::new(cx - field_w * 0.5, 0.0, field_w, 6.0),
                    theme::player_color(fi + 1),
                );
            }
            notes::visible_notes(
                &pl.notes,
                &pl.session.judge,
                &pl.timing,
                draw_time,
                &scroll,
                &mut views,
            );
            frame.notefield(&NotefieldView {
                lanes: &pl.lanes,
                receptor_y: RECEPTOR_Y,
                note_size: self.note_size,
                notes: &views,
                beat_pulse: pulse,
                alpha: 1.0,
                skin,
                accent: theme::player_color(fi + 1),
            });
            self.draw_hud(ctx, frame, fi, pl, cx, field_w);
        }
        // Song info strip.
        frame.rect(
            Rect::new(0.0, H - 56.0, W, 56.0),
            Color::rgba(0.0, 0.0, 0.0, 0.6),
        );
        let mut info = format!(
            "{}  -  {}",
            self.meta.summary.title, self.meta.summary.artist
        );
        for (i, p) in self.players.iter().enumerate() {
            let tag = if self.players.len() > 1 {
                format!("P{} ", i + 1)
            } else {
                String::new()
            };
            info.push_str(&format!(
                "    {tag}{} {} {}",
                p.chart.difficulty.as_str(),
                p.chart.meter,
                p.preset.speed_mod
            ));
        }
        if self.autoplay {
            info.push_str("    AUTOPLAY");
        }
        frame.text(
            f.body,
            &info,
            [W * 0.5, H - 46.0],
            &plain(30.0, pal().text_dim, Align::Center),
        );
        // Progress bar.
        if self.last_time > 0.0 {
            let p = (self.song_time / self.last_time).clamp(0.0, 1.0) as f32;
            frame.rect(
                Rect::new(0.0, H - 6.0, W * p, 6.0),
                pal().accent.with_alpha(0.8),
            );
        }

        match self.state {
            State::Loading(_) => {
                frame.rect(Rect::new(0.0, 0.0, W, H), Color::rgba(0.0, 0.0, 0.0, 0.6));
                frame.text(
                    f.heading,
                    &self.meta.summary.title,
                    [W * 0.5, 420.0],
                    &style(80.0, pal().text, Align::Center),
                );
                frame.text(
                    f.body,
                    "Loading...",
                    [W * 0.5, 540.0],
                    &plain(40.0, pal().text_dim, Align::Center),
                );
            }
            State::Paused => {
                frame.rect(Rect::new(0.0, 0.0, W, H), Color::rgba(0.0, 0.0, 0.0, 0.7));
                self.draw_exit_bar(ctx, frame, FlowScreen::Paused, 480.0);
            }
            State::Ending { .. } if self.players.iter().all(|p| p.session.is_stopped()) => {
                frame.text(
                    f.heading,
                    "FAILED",
                    [W * 0.5, 440.0],
                    &style(160.0, pal().judgment_miss, Align::Center),
                );
            }
            _ => {
                if self.flow.hold_progress(FlowScreen::Playing, ctx.now) > 0.0 {
                    self.draw_exit_bar(ctx, frame, FlowScreen::Playing, 820.0);
                }
            }
        }
    }

    fn draw_exit_bar(&self, ctx: &Ctx, frame: &mut Frame<'_>, screen: FlowScreen, y: f32) {
        let f = ctx.fonts;
        let p = self.flow.hold_progress(screen, ctx.now);
        frame.text(
            f.heading,
            "Hold Start to exit song",
            [W * 0.5, y],
            &style(64.0, pal().text, Align::Center),
        );
        let (bw, bh) = (720.0, 28.0);
        let bx = (W - bw) * 0.5;
        let by = y + 100.0;
        frame.rect(
            Rect::new(bx - 4.0, by - 4.0, bw + 8.0, bh + 8.0),
            Color::rgba(1.0, 1.0, 1.0, 0.6),
        );
        frame.rect(Rect::new(bx, by, bw, bh), Color::rgba(0.05, 0.05, 0.1, 1.0));
        frame.rect(Rect::new(bx, by, bw * p, bh), pal().accent);
    }

    fn draw_hud(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        fi: usize,
        pl: &Player,
        cx: f32,
        field_w: f32,
    ) {
        let f = ctx.fonts;
        let s = &pl.session;
        // Life bar.
        let (bw, bh) = ((field_w - 40.0).min(600.0), 26.0);
        let bx = cx - bw * 0.5;
        let by = 40.0;
        let life = s.life.life() as f32;
        let p = pal();
        let col = if s.life.is_failed() {
            p.life_failed
        } else if s.life.is_hot() {
            p.life_hot
        } else if s.life.is_danger() {
            p.life_danger
        } else {
            p.life_normal
        };
        frame.rect(
            Rect::new(bx - 3.0, by - 3.0, bw + 6.0, bh + 6.0),
            Color::rgba(1.0, 1.0, 1.0, 0.7),
        );
        frame.rect(Rect::new(bx, by, bw, bh), Color::rgba(0.0, 0.0, 0.0, 0.9));
        frame.rect(Rect::new(bx, by, bw * life, bh), col);
        if self.players.len() > 1 {
            frame.text(
                f.heading,
                &format!("P{}", fi + 1),
                [bx - 12.0, by - 8.0],
                &style(34.0, theme::player_color(fi + 1), Align::Right),
            );
        }
        // Percent under the field.
        frame.text(
            f.heading,
            &format!("{:.2}%", s.score.percent() * 100.0),
            [cx, H - 140.0],
            &style(56.0, pal().text, Align::Center),
        );
        if s.life.is_failed() {
            frame.text(
                f.heading,
                "FAILED",
                [cx, by + 36.0],
                &style(36.0, pal().judgment_miss, Align::Center),
            );
        }
        // Judgment and combo.
        let t = self.song_time;
        if let Some((j, at)) = pl.judgment {
            let age = t - at;
            if (0.0..JUDGMENT_SECONDS).contains(&age) {
                let a = (1.0 - (age / JUDGMENT_SECONDS) as f32).powf(0.5);
                let pop = 1.0 + 0.15 * (1.0 - (age / 0.08).min(1.0) as f32);
                let px = (78.0 * pop).min(field_w / 6.0);
                frame.text(
                    f.heading,
                    &j.label().to_uppercase(),
                    [cx, 470.0],
                    &style(px, judgment_color(j).with_alpha(a), Align::Center),
                );
            }
        }
        let combo = s.score.combo();
        if combo >= 4 {
            frame.text(
                f.heading,
                &combo.to_string(),
                [cx, 570.0],
                &style(64.0, pal().text.with_alpha(0.9), Align::Center),
            );
            frame.text(
                f.body,
                "COMBO",
                [cx, 646.0],
                &plain(26.0, pal().text_dim, Align::Center),
            );
        }
        if let Some((ok, at)) = pl.hold {
            if (0.0..0.5).contains(&(t - at)) {
                frame.text(
                    f.heading,
                    if ok { "OK" } else { "NG" },
                    [cx, 400.0],
                    &style(
                        44.0,
                        if ok { pal().hold_ok } else { pal().hold_ng },
                        Align::Center,
                    ),
                );
            }
        }
    }
}
