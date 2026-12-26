//! Training mode (docs/TRAINING.md): the Intro, the Assessment and lessons.
//!
//! ```text
//! Wheel --TRAINING--> Hub --Start--> Run --end--> Summary --> Run, Hub or Wheel
//!                      ^               | Back, or LEAVE in the pause menu
//!                      +---------------+
//! ```
//!
//! [`run`] plays (phrases, music, judging), [`feet`] moves the feet on the
//! pad, [`coach`] talks, [`backdrop`] moves behind it all, [`city`] shows how
//! far the player has come, [`progress`] remembers it and [`draw`] draws it all.

mod backdrop;
mod city;
mod coach;
mod draw;
mod feet;
mod progress;
mod run;

pub use progress::GuestTraining;

use stepcraft_config::bindings::{Action, BindingLayer, DeviceKey};
use stepcraft_config::{now_unix, Launcher, SpeedMod, Trained};
use stepcraft_gameplay::training::{
    Assess, Auto, Finished, Intro, Know, Lesson, Level, PhraseKind,
};
use stepcraft_gameplay::{
    FlowCommand, FlowConfig, FlowController, Screen as FlowScreen, TapJudgment, TimingWindows,
};
use stepcraft_input::column;
use stepcraft_music::{SectionKind, Session as Music, Stream, Track};
use stepcraft_render::{Color, Explosion, Frame, Renderer};

use super::gameplay::{judgment_tier, RECEPTOR_HELD_GLOW};
use super::uncounted::{self, Uncounted};
use super::Next;
use crate::app::{Ctx, Input};
use crate::theme::judgment_color;
use crate::uisound::UiSound;
use crate::visualizer::presets::Picks;
use backdrop::Backdrop;
use city::City;
use coach::Coach;
use run::{Course, Cue, Live, Robot, Run, LEAD_IN};

/// The three ways in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Intro,
    Assessment,
    Lessons,
}

const WAYS: [Way; 3] = [Way::Intro, Way::Assessment, Way::Lessons];

/// Lessons offered by name next to FULL AUTO.
const OFFERED: usize = 5;
/// A Guest's last row is their level, in place of one of them.
const OFFERED_GUEST: usize = 4;

/// The pause menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pause {
    Continue,
    Skip,
    Leave,
}

const PAUSES: [Pause; 3] = [Pause::Continue, Pause::Skip, Pause::Leave];

#[derive(Debug, Clone, Copy, Default)]
struct Lane {
    glow: f32,
    flash: f32,
    color: Color,
    explosion: Option<Explosion>,
    held: bool,
}

/// A run on screen.
struct Playing {
    run: Run,
    way: Way,
    robot: Option<Robot>,
    lanes: [Lane; 4],
    /// Light on the pad's arrows left from a hit.
    burst: [f32; 4],
    judgment: Option<(TapJudgment, f64)>,
    /// The last press that came while there was nothing to hit.
    uncounted: Option<Uncounted>,
    hold: Option<(bool, f64)>,
    paused: Option<Pause>,
    idle: bool,
    /// When these last happened, on the app clock.
    streak: Option<(u32, f64)>,
    through: Option<f64>,
    shake: Option<f64>,
    progress: f32,
    backdrop: Backdrop,
    /// Skipping starts the music again; for recordings, all of it so far.
    before: Vec<Lesson>,
}

/// The keys or buttons the arrows are on: left, down, up, right.
struct Controls {
    keyboard: bool,
    names: [String; 4],
}

/// How a run went.
struct Summary {
    way: Way,
    from: City,
    to: City,
    since: f64,
    finished: Vec<Finished>,
    /// Titles of the Intro's parts not learned yet.
    unfinished: Vec<&'static str>,
    know: Know,
    steps: u32,
    combo: u32,
    choice: usize,
    /// The towers have grown.
    done: bool,
}

/// What the summary offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    Train,
    Songs,
    Hub,
}

const AFTER: [After; 3] = [After::Train, After::Songs, After::Hub];

enum At {
    Hub,
    Run(Box<Playing>),
    Summary(Box<Summary>),
}

pub struct TrainingScreen {
    preset: Launcher,
    keys: bool,
    /// What was pressed last.
    device: Option<DeviceKey>,
    know: Know,
    city: City,
    at: At,
    way: usize,
    /// 0 is FULL AUTO, then [`offers`](Self::offers).
    pick: usize,
    offers: Vec<Lesson>,
    /// Asking a Guest for their level, with the one marked.
    asking: Option<usize>,
    coach: Coach,
    hub_music: Option<Music>,
    flow: FlowController,
    /// The stage's colours now, easing toward the track's.
    colors: [[f32; 3]; 3],
    travel: f32,
    /// Smoothed song energy for the stage.
    energy: f32,
    /// The stream when recording, for the film's sound.
    kept: Vec<Stream>,
    song_time: f64,
    visual_offset: f64,
}

/// The hub's and the summary's colours.
const HUB: [[f32; 3]; 3] = [[1.0, 0.42, 0.36], [0.33, 0.20, 0.90], [0.28, 0.88, 0.92]];

impl TrainingScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        let preset = ctx
            .session
            .as_ref()
            .map_or_else(|| ctx.store.default_launcher().clone(), |s| s.p1().clone());
        // As saved: the one in play may have its range set from the skill.
        let preset = ctx
            .store
            .launchers()
            .get(&preset.name)
            .cloned()
            .unwrap_or(preset);
        let keys = crate::skill::on_keyboard(&preset);
        let coach = make_coach(ctx, keys);
        let mut s = TrainingScreen {
            preset,
            keys,
            device: None,
            know: Know::default(),
            city: City::default(),
            at: At::Hub,
            way: 0,
            pick: 0,
            offers: Vec::new(),
            asking: None,
            coach,
            hub_music: None,
            flow: FlowController::new(FlowConfig::default()),
            colors: HUB,
            travel: 0.0,
            energy: 0.2,
            kept: Vec::new(),
            song_time: 0.0,
            visual_offset: ctx.store.machine().audio.visual_offset_ms / 1000.0,
        };
        s.learn_about(ctx);
        s.open_hub(ctx, true);
        s
    }

    /// Reads what is known of the player.
    fn learn_about(&mut self, ctx: &Ctx) {
        let now = now_unix();
        self.know = if self.preset.guest() {
            ctx.guest_training
                .know(&ctx.store, &self.preset, self.keys, now)
        } else {
            progress::know(&ctx.store, &self.preset, self.keys, now)
        };
        self.city = City::new(&self.know, self.trained(ctx));
        self.offers = self.know.suggest(&[]);
        self.offers.truncate(if self.preset.guest() {
            OFFERED_GUEST
        } else {
            OFFERED
        });
        self.pick = 0;
    }

    /// What earlier training left: a Guest's only until players are picked
    /// again.
    fn trained<'a>(&self, ctx: &'a Ctx) -> Option<&'a Trained> {
        if self.preset.guest() {
            return Some(ctx.guest_training.trained(self.keys));
        }
        let all = &ctx.store.profile().training;
        all.of(&self.preset.name, self.keys)
    }

    /// Lessons need to know roughly what a Guest can do, and nothing says so.
    fn must_ask(&self, ctx: &Ctx) -> bool {
        self.preset.guest() && !ctx.guest_training.known(self.keys)
    }

    /// Opens the question, on the level picked last.
    fn ask(&mut self, ctx: &Ctx) {
        let was = ctx.guest_training.level;
        let k = was.and_then(|l| Level::ALL.iter().position(|x| *x == l));
        self.asking = Some(k.unwrap_or(0));
    }

    /// A Guest said what they are: someone new as far as training goes.
    fn answer(&mut self, ctx: &mut Ctx, level: Level) {
        ctx.guest_training = GuestTraining::new(level);
        self.asking = None;
        self.way = 2;
        self.learn_about(ctx);
        ctx.ui_sound(UiSound::Move);
    }

    /// The rows under LESSONS: FULL AUTO, the offers, and a Guest's level.
    fn rows(&self) -> usize {
        self.offers.len() + 1 + usize::from(self.preset.guest())
    }

    /// The last row, where a Guest changes their level.
    fn on_level(&self) -> bool {
        self.preset.guest() && self.pick == self.offers.len() + 1
    }

    /// Where someone like this should start.
    fn proposed(&self, ctx: &Ctx) -> usize {
        if self.preset.guest() && ctx.guest_training.level.is_some() {
            return 2;
        }
        let trained = self.trained(ctx);
        let played = crate::skill::estimate(ctx.store.profile(), &self.preset, self.keys)
            .skill
            .songs;
        if self.know.enough() || trained.is_some_and(|t| t.assessed.is_some()) {
            2
        } else if played >= 5 || trained.is_some_and(|t| t.intro) {
            1
        } else {
            0
        }
    }

    fn open_hub(&mut self, ctx: &mut Ctx, first: bool) {
        self.at = At::Hub;
        self.way = self.proposed(ctx);
        self.pick = 0;
        self.asking = None;
        if first {
            let moment = match self.way {
                0 => Some("hub.new"),
                2 => Some("hub.suggest"),
                // Who knows if a Guest was here before.
                _ if self.preset.guest() => None,
                _ => Some("hub.back"),
            };
            if let Some(moment) = moment {
                self.coach.say(moment, ctx.now);
            }
        }
        ctx.audio.stop();
        self.hub_music = None;
        if ctx.store.machine().audio.launcher_music_volume > 0 {
            if let Some(track) = Track::by_id("afterglow") {
                let (mut music, stream) = Music::new(track, ctx.audio.sample_rate());
                music.set_intensity(0.3);
                music.set_muffle(0.35);
                music.queue(SectionKind::Intro, 92.0, 8);
                self.play(ctx, stream, 1.0);
                self.hub_music = Some(music);
            }
        }
    }

    fn play(&mut self, ctx: &Ctx, stream: Stream, lead: f64) {
        if ctx.args.capture {
            self.kept.push(stream);
            ctx.audio.play(None, -lead);
        } else {
            ctx.audio.play_stream(Box::new(stream), -lead);
        }
        self.song_time = -lead;
    }

    /// The music's stream when recording (it isn't played then): the
    /// newest one, when there is a new one.
    pub fn take_kept(&mut self) -> Option<Stream> {
        let s = self.kept.pop();
        self.kept.clear();
        s
    }

    /// What the four arrows are on, for someone who isn't on a dance pad, by
    /// their own bindings (menu keys and other arrows' keys left out).
    fn controls(&self, ctx: &Ctx) -> Option<Controls> {
        let device = match &self.device {
            Some(d) => d.clone(),
            None if self.keys => DeviceKey::Keyboard,
            None => return None,
        };
        let pad = match &device {
            DeviceKey::Hid { .. } => {
                let of = ctx.devices.iter().find(|d| d.key == device);
                !of.is_some_and(|d| d.gamepad)
            }
            _ => false,
        };
        if pad {
            return None;
        }
        let table = ctx.store.bindings();
        let name = |a: Action| {
            // Alone, every player's keys play.
            (1..=4).find_map(|player| {
                table
                    .for_action(player, BindingLayer::Game, a)
                    .into_iter()
                    .find(|b| b.device == device)
                    .map(|b| stepcraft_input::control_name(&b.device, &b.control))
            })
        };
        Some(Controls {
            keyboard: device == DeviceKey::Keyboard,
            names: [
                name(Action::Left)?,
                name(Action::Down)?,
                name(Action::Up)?,
                name(Action::Right)?,
            ],
        })
    }

    /// Starts one of the ways (`lesson`: just that one).
    pub fn start(&mut self, ctx: &mut Ctx, way: Way, lesson: Option<Lesson>) {
        let seed = ctx.random();
        self.coach.hush();
        let course = match way {
            Way::Intro => {
                let intro = Intro::new(self.keys, seed);
                Course::Intro(match self.controls(ctx) {
                    Some(c) if !c.keyboard => intro.on_gamepad(),
                    _ => intro,
                })
            }
            Way::Assessment => Course::Assess(Assess::new(self.know.clone(), seed)),
            Way::Lessons => Course::Lessons(Auto::new(self.know.clone(), lesson, seed)),
        };
        // The same for everyone: what passes a lesson was tuned with it.
        let windows = TimingWindows::ITG;
        let mut run = Run::new(course, self.keys, windows, ctx.audio.sample_rate(), seed);
        self.hub_music = None;
        if let Some(s) = run.take_stream() {
            self.play(ctx, s, LEAD_IN);
        }
        let robot = ctx
            .args
            .autoplay
            .then(|| Robot::new(f64::INFINITY, 6.0, seed));
        self.at = At::Run(Box::new(Playing {
            run,
            way,
            robot,
            lanes: Default::default(),
            burst: [0.0; 4],
            judgment: None,
            uncounted: None,
            hold: None,
            paused: None,
            idle: false,
            streak: None,
            through: None,
            shake: None,
            progress: 0.0,
            backdrop: Backdrop::new(
                Picks::lessons(&crate::visualizer::presets::preset_dirs(ctx.store.dir())),
                way == Way::Intro,
                seed,
            ),
            before: self.know.limits.keys().copied().collect(),
        }));
    }

    /// For pictures: opens `course` (`hub`, a way in, or a lesson's id) for
    /// a simulated player who can do `limit` steps a second.
    pub fn rehearse(
        &mut self,
        ctx: &mut Ctx,
        course: &str,
        keys: bool,
        limit: Option<f64>,
    ) -> anyhow::Result<()> {
        self.keys = keys;
        self.learn_about(ctx);
        self.coach = make_coach(ctx, keys);
        self.open_hub(ctx, true);
        let (way, lesson) = match course {
            "hub" => return Ok(()),
            "intro" => (Way::Intro, None),
            "assessment" => (Way::Assessment, None),
            "lessons" => (Way::Lessons, None),
            id => match Lesson::from_id(id) {
                Some(l) => (Way::Lessons, Some(l)),
                None => anyhow::bail!("no lesson {id:?}"),
            },
        };
        self.start(ctx, way, lesson);
        if let (Some(limit), At::Run(p)) = (limit, &mut self.at) {
            p.robot = Some(Robot::new(limit, 22.0, 5));
        }
        Ok(())
    }

    /// Where it is, in words, for whoever looks through the pictures.
    pub fn whereabouts(&self) -> String {
        match &self.at {
            At::Hub => "hub".into(),
            At::Summary(_) => "summary".into(),
            At::Run(p) => p.run.at(p.run.time).map_or(String::new(), |l| {
                format!(
                    "{:?}: {} / {} ({:.1} steps/s, {} of {:.0}%)",
                    l.phrase.kind,
                    l.phrase.title,
                    l.phrase.text,
                    l.phrase.speed,
                    p.run.music.track().id,
                    p.progress * 100.0
                )
            }),
        }
    }

    /// Steps are being taken (not the hub, the summary or the pause menu).
    pub fn playing(&self) -> bool {
        matches!(&self.at, At::Run(_))
    }

    /// A run is going, not paused.
    pub fn stepping(&self) -> bool {
        matches!(&self.at, At::Run(p) if p.paused.is_none())
    }

    /// Remembers what the run showed; returns what is known now.
    fn keep(&mut self, ctx: &mut Ctx, p: &Playing) -> Know {
        let log = &p.run.log;
        let over = p.run.over();
        let know = match &p.run.course {
            Course::Assess(a) => a.know(log),
            Course::Lessons(a) => a.know(log),
            Course::Intro(_) => p.run.know(&self.know),
        };
        // Autoplay taught nobody anything.
        if p.robot.is_some() || log.steps() == 0 {
            return know;
        }
        let mut measured = p.run.measured();
        if !p.before.contains(&Lesson::Streams)
            && know.limits.contains_key(&Lesson::Streams)
            && !measured.contains(&Lesson::Streams)
        {
            measured.push(Lesson::Streams);
        }
        let now = now_unix();
        let (today, yesterday) = (
            crate::localtime::play_day(),
            crate::localtime::play_day_before(),
        );
        let (name, keys) = (self.preset.name.clone(), self.keys);
        let add = |t: &mut Trained| {
            progress::learned(t, &know, &measured, now);
            for f in p.run.finished() {
                progress::finished(t, f);
            }
            t.runs += 1;
            t.steps += u64::from(log.steps());
            t.best_combo = t.best_combo.max(p.run.best_combo);
            t.train_on(&today, &yesterday);
            match p.way {
                Way::Intro if over => {
                    t.intro = true;
                    let open = p.run.unfinished();
                    t.unfinished = open.iter().map(|u| u.0.to_string()).collect();
                }
                Way::Assessment if over => t.assessed = Some(now),
                _ => {}
            }
        };
        // A Guest's is only for as long as they stay.
        if self.preset.guest() {
            add(ctx.guest_training.trained_mut(keys));
            ctx.guest_training.correct(&know, keys);
            return know;
        }
        if let Err(e) = ctx.store.update_training(&name, keys, add) {
            log::warn!("training progress not saved: {e}");
        }
        // The song wheel opens on the range that fits now.
        ctx.wheel_memory.range = None;
        know
    }

    // ---- input ----------------------------------------------------------------

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        // The words and the pad on screen follow what is really pressed.
        if let Some(p) = ctx.raw.last() {
            self.device = Some(p.device.clone());
        }
        let on = ctx.raw.last().map(|p| !ctx.pad_press(p));
        if let Some(keys) = on.filter(|k| *k != self.keys && !self.playing()) {
            self.keys = keys;
            self.learn_about(ctx);
            self.coach = make_coach(ctx, keys);
        }
        // The song clock stands still while paused.
        self.song_time = ctx.audio.song_time();
        let next = match &self.at {
            At::Hub => self.update_hub(ctx, inputs),
            At::Run(_) => self.update_run(ctx, inputs),
            At::Summary(_) => self.update_summary(ctx, inputs),
        };
        if self.paused().is_none() {
            self.coach.update(ctx.now, &ctx.audio);
        }
        let speaking = self.coach.speaking(ctx.now);
        let dt = ctx.dt as f32;
        let (colors, energy, bpm) = match &mut self.at {
            At::Run(p) => {
                p.run.music.duck_for_voice(speaking);
                if p.paused.is_none() {
                    let watching = p.watching(p.run.time);
                    p.backdrop.update(&p.run, watching, speaking, ctx.now, dt);
                }
                let live = p.run.at(p.run.time);
                (
                    p.backdrop.palette(),
                    p.run.energy(),
                    live.map_or(100.0, |l| l.phrase.bpm),
                )
            }
            _ => {
                if let Some(m) = &mut self.hub_music {
                    m.update(self.song_time);
                    m.duck_for_voice(speaking);
                }
                (HUB, 0.3, 92.0)
            }
        };
        let ease = 1.0 - (-dt * 1.8).exp();
        for (c, to) in self.colors.iter_mut().zip(colors) {
            for (v, to) in c.iter_mut().zip(to) {
                *v += (to - *v) * ease;
            }
        }
        self.energy += (energy - self.energy) * ease;
        if self.paused().is_none() {
            // A grid line a beat, two at full tilt.
            self.travel += dt * bpm as f32 / 60.0 * (0.5 + 1.5 * self.energy);
        }
        next
    }

    /// Keeps the visualizer going behind a run (after [`update`](Self::update)).
    pub fn show_visualizer(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        if let At::Run(p) = &mut self.at {
            ctx.update_visualizer_picked(renderer, p.backdrop.picks());
            if let Some(energy) = p.backdrop.take_next() {
                ctx.visualizer.next_of(energy);
            }
        }
    }

    fn paused(&self) -> Option<Pause> {
        match &self.at {
            At::Run(p) => p.paused,
            _ => None,
        }
    }

    fn update_hub(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        for i in inputs {
            match self
                .flow
                .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
            {
                Some(FlowCommand::QuitGame) => return Next::Quit,
                Some(FlowCommand::Back) if self.asking.is_some() => {
                    self.asking = None;
                    return Next::Stay;
                }
                Some(FlowCommand::Back) => return Next::Wheel,
                Some(FlowCommand::PlaySong) => {
                    self.go(ctx);
                    return Next::Stay;
                }
                _ => {}
            }
            if i.pressed {
                self.hub_arrow(i.action);
            }
        }
        if let Some(FlowCommand::QuitGame) = self.flow.update(FlowScreen::Wheel, ctx.now) {
            return Next::Quit;
        }
        let scroll = ctx.pointer.take_scroll();
        if scroll != 0 {
            self.hub_arrow(if scroll > 0 { Action::Down } else { Action::Up });
        }
        if ctx.pointer.take_right_click() {
            if self.asking.take().is_some() {
                return Next::Stay;
            }
            return Next::Wheel;
        }
        if let Some(c) = ctx.pointer.take_click() {
            if let Some(k) = (0..3).find(|&k| draw::card(k).contains(c)) {
                if self.asking.is_some() {
                    self.asking = Some(k);
                    self.go(ctx);
                } else if k == self.way {
                    self.go(ctx);
                } else {
                    self.way = k;
                }
            }
        }
        Next::Stay
    }

    fn hub_arrow(&mut self, a: Action) {
        if let Some(k) = &mut self.asking {
            match a {
                Action::Left | Action::Up => *k = (*k + 2) % 3,
                Action::Right | Action::Down => *k = (*k + 1) % 3,
                _ => {}
            }
            return;
        }
        let n = self.rows();
        match a {
            Action::Left => self.way = (self.way + 2) % 3,
            Action::Right => self.way = (self.way + 1) % 3,
            Action::Up if self.way == 2 => self.pick = (self.pick + n - 1) % n,
            Action::Down if self.way == 2 => self.pick = (self.pick + 1) % n,
            _ => {}
        }
    }

    /// The lesson chosen by name.
    fn picked(&self) -> Option<Lesson> {
        self.pick
            .checked_sub(1)
            .and_then(|i| self.offers.get(i))
            .copied()
    }

    fn go(&mut self, ctx: &mut Ctx) {
        if let Some(k) = self.asking {
            return self.answer(ctx, Level::ALL[k]);
        }
        let way = WAYS[self.way];
        if way == Way::Lessons && (self.must_ask(ctx) || self.on_level()) {
            return self.ask(ctx);
        }
        let lesson = self.picked().filter(|_| way == Way::Lessons);
        self.start(ctx, way, lesson);
    }

    fn flow_screen(&self) -> FlowScreen {
        match &self.at {
            At::Run(p) if p.paused.is_some() && p.idle => FlowScreen::Idle,
            At::Run(p) if p.paused.is_some() => FlowScreen::Paused,
            At::Run(_) => FlowScreen::Playing,
            _ => FlowScreen::Wheel,
        }
    }

    fn pause(&mut self, ctx: &Ctx, idle: bool) {
        if let At::Run(p) = &mut self.at {
            if p.paused.is_none() {
                p.paused = Some(Pause::Continue);
                p.idle = idle;
                ctx.audio.pause();
            }
        }
    }

    fn unpause(&mut self, ctx: &mut Ctx) {
        let At::Run(p) = &mut self.at else {
            return;
        };
        let chose = p.paused.take();
        let idle = std::mem::take(&mut p.idle);
        p.run.wake();
        match chose {
            Some(Pause::Leave) if !idle => self.leave_run(ctx),
            Some(Pause::Skip) if !idle => {
                p.run.skip();
                if let Some(r) = &mut p.robot {
                    r.restart();
                }
                let stream = p.run.take_stream();
                self.coach.hush();
                if let Some(s) = stream {
                    self.play(ctx, s, LEAD_IN);
                }
            }
            _ => {
                if let Some(from) = p.run.rewind() {
                    // The clock adds the global offset.
                    ctx.audio.seek(from - ctx.audio.global_offset());
                    self.song_time = ctx.audio.song_time();
                    p.judgment = None;
                    p.uncounted = None;
                    p.hold = None;
                }
                ctx.audio.resume();
            }
        }
    }

    /// Back to the hub, keeping what was done.
    fn leave_run(&mut self, ctx: &mut Ctx) {
        if let At::Run(p) = std::mem::replace(&mut self.at, At::Hub) {
            self.keep(ctx, &p);
        }
        self.coach.hush();
        self.learn_about(ctx);
        self.open_hub(ctx, false);
    }

    fn update_run(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        for i in inputs {
            let screen = self.flow_screen();
            if matches!(i.action, Action::Start | Action::Back) {
                let cmd = self
                    .flow
                    .input(screen, i.player, i.action, i.pressed, i.time);
                match cmd {
                    Some(FlowCommand::QuitGame) => return self.quit(ctx),
                    Some(FlowCommand::ExitToWheel) => {
                        self.leave_run(ctx);
                        return Next::Stay;
                    }
                    Some(FlowCommand::Pause) => self.pause(ctx, false),
                    Some(FlowCommand::Unpause) => {
                        self.unpause(ctx);
                        if !matches!(self.at, At::Run(_)) {
                            return Next::Stay;
                        }
                    }
                    _ => {}
                }
                continue;
            }
            if screen == FlowScreen::Idle {
                if i.pressed {
                    self.unpause(ctx);
                }
                continue;
            }
            let t = self.song_time - i.age;
            let At::Run(p) = &mut self.at else {
                break;
            };
            if let Some(at) = p.paused {
                // Feet move while paused: a hold goes on by where they are
                // once the music is back at the pause.
                if let Some(c) = column(i.action, i.side).map(|c| c % 4) {
                    p.lanes[usize::from(c)].held = i.pressed;
                    p.run.judge.set_held(c, i.pressed);
                }
                if i.pressed {
                    let k = PAUSES.iter().position(|x| *x == at).unwrap_or(0);
                    p.paused = Some(match i.action {
                        Action::Up | Action::Left => PAUSES[(k + 2) % 3],
                        Action::Down | Action::Right => PAUSES[(k + 1) % 3],
                        _ => at,
                    });
                    ctx.ui_sound(UiSound::Move);
                }
                continue;
            }
            // Either half of a double pad will do.
            let Some(col) = column(i.action, i.side).map(|c| c % 4) else {
                continue;
            };
            if p.robot.is_none() {
                p.step(col, i.pressed, t);
            }
        }
        match self.flow.update(self.flow_screen(), ctx.now) {
            Some(FlowCommand::QuitGame) => return self.quit(ctx),
            Some(FlowCommand::ExitToWheel) => {
                self.leave_run(ctx);
                return Next::Stay;
            }
            _ => {}
        }
        if ctx.unfocused {
            self.pause(ctx, false);
        }
        let now = self.song_time;
        let At::Run(p) = &mut self.at else {
            return Next::Stay;
        };
        p.fade(ctx.dt as f32);
        if p.paused.is_some() {
            return Next::Stay;
        }
        if let Some(mut r) = p.robot.take() {
            for (t, c, down) in r.due(&p.run, now) {
                p.step(c, down, t);
            }
            p.robot = Some(r);
        }
        let rewinding = p.run.back_to.is_some();
        p.run.update(now);
        if rewinding && p.run.back_to.is_none() {
            p.uncounted = None;
        }
        p.progress = p.progress.max(p.run.progress());
        for cue in std::mem::take(&mut p.run.cues) {
            p.react(ctx, &mut self.coach, cue);
        }
        if p.run.over() {
            self.finish(ctx);
            return Next::Stay;
        }
        if p.run.is_idle() && p.robot.is_none() && !ctx.scripted {
            self.coach.say("idle", ctx.now);
            self.coach.update(ctx.now, &ctx.audio);
            self.pause(ctx, true);
        }
        Next::Stay
    }

    fn quit(&mut self, ctx: &mut Ctx) -> Next {
        if let At::Run(p) = std::mem::replace(&mut self.at, At::Hub) {
            self.keep(ctx, &p);
        }
        Next::Quit
    }

    /// The last music has begun: what it came to.
    fn finish(&mut self, ctx: &mut Ctx) {
        let At::Run(p) = std::mem::replace(&mut self.at, At::Hub) else {
            return;
        };
        // Skipped to the end without a step: nothing to show for it.
        if p.robot.is_none() && p.run.log.steps() == 0 {
            self.at = At::Run(p);
            return self.leave_run(ctx);
        }
        let know = self.keep(ctx, &p);
        let from = std::mem::take(&mut self.city);
        self.learn_about(ctx);
        if p.robot.is_some() {
            // Shown as if it counted.
            self.know = know.clone();
            let mut t = Trained {
                steps: u64::from(p.run.log.steps()),
                ..Default::default()
            };
            for f in p.run.finished() {
                progress::finished(&mut t, f);
            }
            self.city = City::new(&know, Some(&t));
        }
        if p.way == Way::Assessment {
            let (best, worst) = draw::extremes(&self.know);
            for (what, l) in [("strength", best), ("weakness", worst)] {
                if let Some(l) = l {
                    self.coach
                        .say(&format!("assess.{what}.{}", l.id()), ctx.now);
                }
            }
        }
        let finished = p.run.finished().to_vec();
        let unfinished = p.run.unfinished().iter().map(|u| u.1).collect();
        self.at = At::Summary(Box::new(Summary {
            way: p.way,
            from,
            to: self.city.clone(),
            since: ctx.now,
            finished,
            unfinished,
            know: self.know.clone(),
            steps: p.run.log.steps(),
            combo: p.run.best_combo,
            choice: 0,
            done: false,
        }));
        // Its music plays to the end.
        self.hub_music = Some(p.run.music);
    }

    fn update_summary(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        let mut chosen = None;
        for i in inputs {
            match self
                .flow
                .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
            {
                Some(FlowCommand::QuitGame) => return Next::Quit,
                Some(FlowCommand::Back) => chosen = Some(After::Hub),
                Some(FlowCommand::PlaySong) => {
                    if let At::Summary(s) = &self.at {
                        // A step still landing doesn't skip the best part.
                        if s.done {
                            chosen = Some(AFTER[s.choice]);
                        }
                    }
                }
                _ => {}
            }
            let At::Summary(s) = &mut self.at else {
                break;
            };
            if i.pressed && s.done {
                match i.action {
                    Action::Left | Action::Up => s.choice = (s.choice + 2) % 3,
                    Action::Right | Action::Down => s.choice = (s.choice + 1) % 3,
                    _ => {}
                }
            }
        }
        if let Some(FlowCommand::QuitGame) = self.flow.update(FlowScreen::Wheel, ctx.now) {
            return Next::Quit;
        }
        let click = ctx.pointer.take_click();
        if ctx.pointer.take_right_click() {
            chosen = Some(After::Hub);
        }
        if let At::Summary(s) = &mut self.at {
            if ctx.now - s.since > draw::GROWN_AFTER {
                s.done = true;
            }
            if let Some(k) = click.and_then(|c| (0..3).find(|&k| draw::card(k).contains(c))) {
                chosen = Some(AFTER[k]);
            }
        }
        match chosen {
            Some(After::Train) => {
                let new = matches!(&self.at, At::Summary(s) if s.way == Way::Intro);
                let way = if new { Way::Assessment } else { Way::Lessons };
                if way == Way::Lessons && self.must_ask(ctx) {
                    self.coach.hush();
                    self.open_hub(ctx, false);
                    self.way = 2;
                    self.ask(ctx);
                    return Next::Stay;
                }
                self.start(ctx, way, None);
            }
            Some(After::Songs) => return Next::Wheel,
            Some(After::Hub) => {
                self.coach.hush();
                self.open_hub(ctx, false);
            }
            None => {}
        }
        Next::Stay
    }

    pub fn leave(&mut self, ctx: &mut Ctx) {
        // Not lost when the game closes in the middle.
        if let At::Run(p) = std::mem::replace(&mut self.at, At::Hub) {
            self.keep(ctx, &p);
        }
        self.coach.hush();
        ctx.audio.stop();
        ctx.audio.resume();
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        self.draw_all(ctx, frame);
    }

    /// Pad lights: the arrows about to be stepped on, as in a song.
    pub fn lights(&self, ctx: &Ctx) -> Option<stepcraft_lights::LightState> {
        use stepcraft_lights::{button, cabinet, LightState};
        let At::Run(p) = &self.at else {
            return None;
        };
        let mut s = LightState::OFF;
        let mode = ctx.mode();
        let Some(pad) = crate::lights::pad_of(mode, 1, 0) else {
            return Some(s);
        };
        if p.paused.is_some() {
            s.pads[pad][button::START] = (ctx.now * 2.0).fract() < 0.5;
            return Some(s);
        }
        let ahead = f64::from(ctx.store.machine().lights.ahead_ms) / 1000.0;
        let t = self.song_time;
        let mut on = |c: u8| {
            let b = usize::from(c % 4);
            s.pads[pad][b] = true;
            s.cabinet[[
                cabinet::MARQUEE_UL,
                cabinet::MARQUEE_LL,
                cabinet::MARQUEE_UR,
                cabinet::MARQUEE_LR,
            ][b]] = true;
        };
        for a in &p.run.arrows {
            if a.kind != stepcraft_chart::NoteKind::Mine && a.time <= t + ahead && a.end >= t - 0.02
            {
                on(a.column);
            }
        }
        if let Some(c) = p.run.wanted().filter(|_| (ctx.now * 2.0).fract() < 0.6) {
            on(c);
        }
        let beat = p.run.beat(t);
        let bass = beat >= 0.0 && beat.fract() < 0.2;
        s.cabinet[cabinet::BASS_L] = bass;
        s.cabinet[cabinet::BASS_R] = bass;
        Some(s)
    }
}

fn make_coach(ctx: &mut Ctx, keys: bool) -> Coach {
    let dir = crate::assets::asset_dirs()
        .into_iter()
        .map(|d| d.join("coach"))
        .find(|d| d.join("lines.toml").is_file());
    let voice = ctx.store.machine().audio.coach_voice;
    let seed = ctx.random();
    Coach::new(dir.as_deref(), keys, voice, ctx.audio.sample_rate(), seed)
}

impl Playing {
    fn step(&mut self, c: u8, down: bool, t: f64) {
        let lane = &mut self.lanes[usize::from(c)];
        lane.held = down;
        if down {
            lane.glow = 1.0;
            self.run.press(c, t);
        } else {
            self.run.release(c, t);
        }
    }

    fn fade(&mut self, dt: f32) {
        let decay = dt * 4.0;
        for l in &mut self.lanes {
            l.flash = (l.flash - decay).max(0.0);
            let floor = if l.held { RECEPTOR_HELD_GLOW } else { 0.0 };
            l.glow = (l.glow - decay * 1.5).max(floor);
            if let Some(e) = &mut l.explosion {
                e.age += dt;
                if e.age > 1.0 {
                    l.explosion = None;
                }
            }
        }
        for b in &mut self.burst {
            *b = (*b - dt * 3.0).max(0.0);
        }
    }

    fn react(&mut self, ctx: &mut Ctx, coach: &mut Coach, cue: Cue) {
        let now = ctx.now;
        self.backdrop.react(&cue, now);
        match cue {
            Cue::Say(m) => coach.say(&m, now),
            Cue::Row(j, columns) => {
                self.judgment = Some((j, now));
                self.uncounted = None;
                if matches!(j, TapJudgment::Miss) {
                    return;
                }
                for c in columns {
                    let c = usize::from(c);
                    self.lanes[c].flash = 1.0;
                    self.lanes[c].color = judgment_color(j);
                    self.lanes[c].explosion = Some(Explosion {
                        tier: judgment_tier(j),
                        age: 0.0,
                        bright: self.run.combo >= 100,
                        grey: false,
                    });
                    self.burst[c] = if j.at_least(TapJudgment::Great) {
                        1.0
                    } else {
                        0.5
                    };
                }
            }
            Cue::Hold(kept, c) => {
                self.hold = Some((kept, now));
                if kept {
                    self.burst[usize::from(c)] = 1.0;
                }
            }
            Cue::Uncounted(c, off) => {
                let u = Uncounted::new(off, &TimingWindows::ITG, now);
                let l = &mut self.lanes[usize::from(c)];
                l.flash = 1.0;
                l.color = uncounted::GREY;
                l.explosion = Some(u.explosion());
                self.uncounted = Some(u);
            }
            Cue::Bomb(_) => ctx.ui_sounds.play(&ctx.audio, UiSound::Mine, 100, now),
            Cue::Found(c) => {
                let c = usize::from(c);
                self.burst[c] = 1.0;
                self.lanes[c].flash = 1.0;
                self.lanes[c].color = judgment_color(TapJudgment::Marvelous);
            }
            Cue::AllFound => self.run.music.hit(),
            Cue::Through => {
                self.through = Some(now);
                coach.say("record", now);
            }
            Cue::Shake => {
                self.shake = Some(now);
                coach.say("shake", now);
            }
            Cue::Mash => coach.say("mash", now),
            Cue::Streak(n) => self.streak = Some((n, now)),
        }
    }

    /// The scroll speed for this player, as the BPM an X1 would have it at.
    fn scroll(&self, l: &Launcher) -> f64 {
        let set = match l.speed_mod {
            SpeedMod::C(c) => f64::from(c),
            SpeedMod::M(m) => f64::from(m),
            SpeedMod::X(x) => f64::from(x) * 150.0,
        };
        // New eyes need fewer arrows going slower than anyone's setting.
        if self.way == Way::Intro {
            set.min(260.0)
        } else {
            set
        }
        .clamp(120.0, 1200.0)
    }

    fn watching(&self, t: f64) -> bool {
        self.run
            .at(t)
            .is_some_and(|l| l.phrase.kind == PhraseKind::Show && l.turn().is_some_and(|x| t < x))
    }
}
