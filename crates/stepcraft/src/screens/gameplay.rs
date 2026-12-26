//! Gameplay: notes positioned from the audio clock with the preset's speed
//! mod, judging from input timestamps converted to song time, life bar,
//! pause and exit rules, autoplay.

use std::sync::Arc;

use anyhow::{Context, Result};
use stepcraft_audio::{AudioError, LoadHandle, Sound};
use stepcraft_chart::{load_song_file, Chart, Song, TimingData};
use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::settings::GameplaySettings;
use stepcraft_config::{AccuracyPosition, PlayStyle, Quality, SongBackground};
use stepcraft_config::{FailSetting, Launcher, Score, ScoreKey};
use stepcraft_gameplay::away::AwayWatch;
use stepcraft_gameplay::mods::{self, ArrowEffects, Hide, Modifiers};
use stepcraft_gameplay::{
    ChartStyle, FailMode, FlowCommand, FlowConfig, FlowController, GameplayConfig, HoldResult,
    JudgeEvent, PlayerSession, Screen as FlowScreen, SpeedMod, TapJudgment, TimingWindows,
};
use stepcraft_input::column;
use stepcraft_lights::pgs::{self, Event as Signal};
use stepcraft_render::{
    layout_fields, Align, Color, Explosion, Frame, HoldState, LaneView, NoteView, NotefieldView,
    PathPoint, Rect, Renderer, TextureId,
};

mod fastslow;
mod full_combo;
mod online;
mod panel;
pub(super) use panel::{ComboRun, Graphs, Plot};
mod pause;
mod practice;
pub use practice::PracticeRequest;
mod replay;
mod rewind;
mod tempo;
mod versus;

use super::results::{PlayerResult, ResultsData};
use super::uncounted::{self, Uncounted};
use super::wheel::style_name;
use super::Next;
use crate::app::{Ctx, Input};
use crate::autoplay::{self, AutoPlayer};
use crate::busiest::Busiest;
use crate::images::{decode_file, Decode};
use crate::library::SongMeta;
use crate::notes::{self, FieldNote, Scroll};
use crate::pressed::{Ask, PressedOn};
use crate::rescore::{under_all, Played};
use crate::theme::{self, judgment_color, pal, plain, player_color, style, H, W};
use crate::ui;
use crate::visualizer;

/// Seconds of silence before the song's time 0 (at least).
const LEAD_IN: f64 = 2.0;
/// After the last note (and the music) end, wait this long before results.
const OUTRO: f64 = 1.5;
/// Height of the progress bar along the top edge.
const BAR: f32 = 36.0;
/// How long judgment text stays up.
pub(super) const JUDGMENT_SECONDS: f64 = 0.7;

/// Nobody stepping for this long while arrows go by pauses the song (Lee,
/// Dec 24).
const IDLE_PAUSE: f64 = 10.0;
/// Between two missed steps at most this much counts toward
/// [`IDLE_PAUSE`]: a stretch with no arrows isn't anyone being away.
const IDLE_GAP: f64 = 2.0;

/// Notices that everyone walked away: how long steps have gone by missed
/// since anyone last pressed an arrow.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct IdleWatch {
    last_miss: Option<f64>,
    /// Real seconds of missed steps.
    idle: f64,
}

impl IdleWatch {
    /// Someone pressed an arrow (or the song paused): start over.
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// A step at song time `time` was missed.
    fn miss(&mut self, time: f64, music_rate: f64) {
        if let Some(last) = self.last_miss {
            self.idle += ((time - last) / music_rate).clamp(0.0, IDLE_GAP);
        }
        self.last_miss = Some(self.last_miss.map_or(time, |l| l.max(time)));
    }

    fn is_idle(&self) -> bool {
        self.idle >= IDLE_PAUSE
    }
}

/// Arrow heights in view past the receptors with this many players.
pub(super) fn arrows_ahead(players: usize, columns: u8) -> f32 {
    let hud = Hud::new(players, columns);
    (H - hud.bar_h - hud.receptor_y) / hud.lane
}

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
    /// The preset's modifiers (the chart already has its transforms).
    mods: Modifiers,
    /// Arrow effects (clock set while drawing).
    fx: std::cell::RefCell<ArrowEffects>,
    /// Simfile index of the chart being played, then the chart.
    chart_index: usize,
    chart: Chart,
    timing: TimingData,
    notes: Vec<FieldNote>,
    speed: SpeedMod,
    session: PlayerSession,
    auto: Option<AutoPlayer>,
    lanes: Vec<LaneView>,
    /// Last row judgment, when (song time) and whether its last step was late.
    judgment: Option<(TapJudgment, f64, bool)>,
    /// The last press that hit nothing while nothing could be hit yet.
    uncounted: Option<Uncounted>,
    /// How early or late it was, for FAST / SLOW (`None`: a miss).
    off: Option<fastslow::Off>,
    /// Offset of the last judged step (negative = early).
    last_offset: f64,
    /// Last OK/NG and when.
    hold: Option<(bool, f64)>,
    /// Life (0-1) sampled every [`LIFE_SAMPLE`] seconds of song time, for
    /// the results graph (and the 1P panel's).
    life_trace: Vec<f32>,
    /// This preset's saved best on this chart, percent (0-100).
    best: Option<f64>,
    /// What the pace % is held against, percent (0-100): `best`, else the
    /// result expected of the player's skill (`None`: neither is known).
    pace_target: Option<f64>,
    /// Every hit step's offset in real milliseconds (negative = early), for
    /// the results timing panel.
    offsets_ms: Vec<f32>,
    /// Arrows hit (each arrow of a jump counts), for STEPS TODAY.
    steps: u32,
    /// The life sample where the player failed, if they did.
    fail_sample: Option<usize>,
    /// The timing windows in real time (the judge has them at the song's
    /// speed).
    windows: TimingWindows,
    /// Every judged step, hold and mine hit, for the play log.
    events: Vec<crate::playlog::StepLog>,
    /// Every press and release, for the play log.
    replay: crate::playlog::ReplayLog,
    /// What they really press.
    pressed_on: PressedOn,
    /// The chart picked (results and scores go to it, even after a drop).
    picked: (stepcraft_chart::Difficulty, i32),
    /// The picked chart's (Overall, Fitness, Technical) for the skill
    /// rating.
    rating: (f64, f64, f64),
    /// The same for the chart being played.
    playing_rating: (f64, f64, f64),
    /// StepStream's Overall rating of the chart being played, for the 1P
    /// panel (`None`: too few steps to rate). Follows a drop.
    calculated: Option<f64>,
    /// The rater's model inputs for that chart (play log).
    rating_inputs: Option<Vec<f64>>,
    /// The profile's learned skill when the song started (play log;
    /// `None` in traditional mode and for a Guest).
    skill_before: Option<stepcraft_gameplay::skill::Skill>,
    /// Accuracy so far when life first ran out (the skill rating uses it).
    fail_pace: Option<f64>,
    /// Song time life first ran out.
    failed_at: Option<f64>,
    /// How much of the song this player pressed nothing for.
    away: AwayWatch,
    /// "Drop level": the next easier chart, ready to switch to.
    drop: Option<Box<ReadyChart>>,
    /// The rows on the pause card.
    pick: pause::Picks,
    /// Levels changed to from the pause card after steps were judged. Any
    /// at all, and the song counts for no best or record; the skill learns
    /// from its moments.
    changes: Vec<crate::playlog::LevelChange>,
    /// The fail has been handled (dropped, or too late to drop).
    fail_handled: bool,
    /// Meter of the easier chart the song finished on.
    dropped_to: Option<i32>,
    /// A fail notice on the field and when it showed (song time).
    fail_note: Option<(FailNote, f64)>,
    /// The song's speed changed mid-song. Kept apart from `fail_note`: one
    /// player's "Slow down" must not hide another's FAILED or NOT SAVED.
    speed_note: Option<SpeedNote>,
    /// Combo last frame (a drop from over [`DRAIN_MIN_COMBO`] drains the
    /// visualizer).
    last_combo: u32,
    /// Last combo milestone and when it was reached (its field effect).
    milestone: Option<(u32, f64)>,
    /// The full combo kept to the last step, once it is.
    full_combo_fx: Option<full_combo::FullCombo>,
    /// Last combo lost over [`BREAK_MIN_COMBO`] and when.
    broke: Option<(u32, f64)>,
    /// Every combo so far, for the 1P panel, and whether the last one is
    /// still going.
    runs: Vec<panel::ComboRun>,
    running: bool,
}

/// A chart with a player's mods applied, ready to play: the one picked, the
/// "Drop level" one or one picked on the pause card.
struct ReadyChart {
    index: usize,
    /// What the shuffles were made with.
    seed: u64,
    chart: Chart,
    /// As [`Player::rating`] and [`Player::rating_inputs`] (as written,
    /// before any mods).
    rating: (f64, f64, f64),
    rating_inputs: Option<Vec<f64>>,
    timing: TimingData,
    notes: Vec<FieldNote>,
}

impl ReadyChart {
    /// Chart `index` of `song`; `None` when there is no such chart.
    fn new(song: &Song, index: usize, columns: u8, mods: &Modifiers, seed: u64) -> Option<Self> {
        let mut chart = song.charts.get(index)?.clone();
        // For the skill rating (as written, before any mods).
        let rating = crate::skill::chart_rating(song, &chart);
        let rating_inputs = stepcraft_chart::rating::features(song, &chart)
            .map(|f| stepcraft_chart::rating::transformed(&f).to_vec());
        // Turn / Remove / Insert reshape the chart before anything reads it
        // (judge, autoplay, totals, drawing).
        mods::transform_notes(&mut chart.notes, columns, mods, seed);
        let timing = chart.timing(song).clone();
        let notes = notes::prepare(&chart.notes, &timing, columns);
        Some(ReadyChart {
            index,
            seed,
            chart,
            rating,
            rating_inputs,
            timing,
            notes,
        })
    }

    /// "Drop level": the next easier chart of the same style as chart
    /// `index`, with the same mods.
    fn easier(
        song: &Song,
        index: usize,
        columns: u8,
        mods: &Modifiers,
        seed: u64,
    ) -> Option<Box<Self>> {
        let from = song.charts.get(index)?;
        let (i, _) = song
            .charts
            .iter()
            .enumerate()
            .filter(|(_, c)| c.steps_type == from.steps_type && c.meter < from.meter)
            .max_by_key(|(i, c)| (c.meter, std::cmp::Reverse(*i)))?;
        ReadyChart::new(song, i, columns, mods, seed).map(Box::new)
    }

    /// As [`Player::calculated`].
    fn calculated(&self) -> Option<f64> {
        self.rating_inputs.as_ref().map(|_| self.rating.0)
    }
}

/// What the field says after a fail with "Drop level", or a change of level
/// from the pause card.
#[derive(Debug, Clone, Copy, PartialEq)]
enum FailNote {
    /// Big FAILED band: switched from one meter to another.
    Dropped { from: i32, to: i32 },
    /// Too close to the end (or no easier chart): a small pill, play on.
    KeepGoing { near_end: bool },
    /// Changed on the pause card, so the score won't be saved.
    Changed { from: i32, to: i32 },
}

/// The song's speed changed mid-song, `at` this song time.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SpeedNote {
    to: f64,
    /// By the "Slow down" fail option (a band says so).
    slowed: bool,
    at: f64,
}

/// No drop in the last part of a song (Lee, Dec 20): a fail there just
/// shows "FAILED · near the end · keep going".
const NO_DROP_AFTER: f64 = 0.8;
/// Life after a drop.
const DROP_LIFE: f64 = 0.5;
/// Notes this soon after the switch are skipped (time to read the new chart).
const DROP_GRACE: f64 = 0.75;
/// How long the FAILED band stays up (song seconds).
const DROP_BAND: f64 = 2.0;

/// Song seconds between life samples for the results graph.
pub(super) const LIFE_SAMPLE: f64 = 0.5;
/// Receptor glow while a panel stays down, after the step's flash.
pub(super) const RECEPTOR_HELD_GLOW: f32 = 0.3;

impl Player {
    /// The result expected of the player's skill on the chart picked, percent
    /// (0-100). `None` in traditional mode and for a chart too short to rate.
    fn expected(&self, music_rate: f64) -> Option<f64> {
        self.calculated?;
        let skill = self.skill_before.as_ref();
        pace_target(None, skill, self.rating, music_rate, &self.windows)
    }

    /// Whether this player walked away from the song (docs/SPEC.md
    /// "Profiles and the learned skill").
    fn abandoned(&self) -> bool {
        self.away.abandoned(self.failed_at)
    }

    /// A step on `column`: its receptor flashes (docs/SPEC.md "Gameplay").
    fn step_glow(&mut self, column: u8) {
        if let Some(l) = self.lanes.get_mut(usize::from(column)) {
            l.glow = 1.0;
        }
    }

    /// The press on `column` at song time `t` gave `events`. When it hit
    /// nothing while nothing can be hit yet (before the first step, or on
    /// the way back to a pause), it is shown in grey. Only shown: neither the
    /// score nor the play log hears of it.
    fn show_uncounted(
        &mut self,
        column: u8,
        t: f64,
        events: &[JudgeEvent],
        rewinding: bool,
        now: f64,
    ) {
        if self.session.is_stopped() || uncounted::counted(events, column) {
            return;
        }
        let w = self.session.judge.windows();
        let window = w.boo_window();
        let steps = self.notes.iter().filter(|n| n.kind.is_scored_step());
        let first = steps.clone().map(|n| n.time).next();
        let off = if rewinding {
            let lane = steps.filter(|n| n.column == column).map(|n| n.time);
            uncounted::nearest(lane, t, window)
        } else if first.is_some_and(|f| t < f - window) {
            // The music's beats, once it has begun.
            let beat = self.timing.beat_at_time(t).round();
            let beat = (beat >= 0.0).then(|| self.timing.time_at_beat(beat));
            uncounted::nearest(beat.into_iter(), t, window)
        } else {
            return;
        };
        let u = Uncounted::new(off, w, now);
        if let Some(l) = self.lanes.get_mut(usize::from(column)) {
            l.flash = 1.0;
            l.flash_color = uncounted::GREY;
            l.explosion = Some(u.explosion());
        }
        self.uncounted = Some(u);
    }

    /// Receptor flashes and explosions fade.
    fn fade_lanes(&mut self, dt: f64) {
        let decay = (dt * 4.0) as f32;
        for (c, lane) in self.lanes.iter_mut().enumerate() {
            lane.flash = (lane.flash - decay).max(0.0);
            if let Some(e) = &mut lane.explosion {
                e.age += dt as f32;
                if e.age > 1.0 {
                    lane.explosion = None;
                }
            }
            // A quick flash on each step (set on the press), settling to a
            // faint glow while the panel stays down.
            let floor = if self.session.judge.is_held(c as u8) {
                RECEPTOR_HELD_GLOW
            } else {
                0.0
            };
            lane.glow = (lane.glow - decay * 1.5).max(floor);
        }
    }

    /// Plays `c` from song time `at` on; the score carries on.
    fn play_chart(&mut self, c: ReadyChart, at: f64, columns: u8, rate: f64) {
        self.session.switch_to(&c.chart.notes, &c.timing, at);
        self.log_chart(Some(at), c.index, c.seed);
        if self.auto.is_some() {
            let mut a = AutoPlayer::new(autoplay::script_sloppy(
                &c.chart.notes,
                &c.timing,
                columns,
                autoplay::slop_from_env(),
            ));
            a.due(at);
            self.auto = Some(a);
        }
        self.speed = speed_mod(&self.preset).for_song_at_rate(&c.timing, rate);
        self.calculated = c.calculated();
        self.playing_rating = c.rating;
        self.chart_index = c.index;
        self.notes = c.notes;
        self.timing = c.timing;
        self.chart = c.chart;
    }
}

pub struct GameplayScreen {
    /// The decoded song, kept for the results-screen replay (no second decode).
    song: Option<Arc<Sound>>,
    /// Judgment graphic from `<config>/Judgments` (`settings.theme.judgment`).
    judge_sheet: Option<JudgeSheet>,
    meta: SongMeta,
    /// The simfile, for changing level mid-song.
    simfile: Song,
    /// `--from-sample`: where to jump once the song has started.
    pending_seek: Option<f64>,
    request: PlayRequest,
    mode: PlayMode,
    columns: u8,
    players: Vec<Player>,
    hud: Hud,
    state: State,
    flow: FlowController,
    idle: IdleWatch,
    /// The play has been saved (or there is nothing to save).
    recorded: bool,
    /// ms the song timing correction moved the steps, mid-song (0: none).
    song_fix_ms: f64,
    /// The charts as they are in the simfile, for the play log.
    originals: replay::Originals,
    /// What the arrows were pressed on (keyboard and pad skill are learned
    /// apart).
    /// The pause is one the game made because nobody was stepping.
    idle_pause: bool,
    /// Resumed after a pause: the song went back a little and is on its way
    /// to this song time, where it was paused.
    rewind: Option<f64>,
    /// App time of the pause.
    paused_at: f64,
    /// Changes of the song's speed, on their way and done.
    tempo: tempo::Tempo,
    /// A section of the song on a loop instead of all of it.
    practice: Option<practice::Practice>,
    /// The pause card offers to practice.
    can_practice: bool,
    /// Beside the pause card while its Song speed row is used.
    busiest: Busiest,
    /// Song background image (tone-mapped), when the setting allows images.
    /// None: the visualizer.
    bg: Option<TextureId>,
    /// The song's background video, when it has one and the setting and
    /// quality tier allow it (drawn over `bg` once frames arrive).
    video: Option<crate::video::VideoPlayer>,
    video_source: Option<crate::video::VideoSource>,
    /// P1's preset background brightness (drives the visualizer's tone map).
    bg_brightness: f32,
    banner: Option<(TextureId, [u32; 2])>,
    /// A mine went off this frame (its explosion plays once).
    mine_sound: bool,
    song_time: f64,
    /// Music rate (1.0 = normal): song time runs this much faster than real
    /// time.
    music_rate: f64,
    /// Earliest time the song starts (lead-in before the first note).
    start: f64,
    visual_offset: f64,
    last_time: f64,
    views: std::cell::RefCell<Vec<NoteView>>,
    /// Bent hold bodies for `views` (modifier effects).
    paths: std::cell::RefCell<Vec<PathPoint>>,
    autoplay: bool,
    /// Pacto Game Signals events waiting to go out (end of update).
    signals: Vec<Signal>,
    /// The last chart beat (P1's timing) announced as a `beat` event.
    beat_index: Option<i64>,
    /// `song_start` sent, and `song_end` sent.
    song_started: bool,
    song_ended: bool,
    /// Low-life warning on the visualizer, 0 (calm) to 1 (empty), eased.
    danger: f32,
    /// Combo-break drain: its strength (0-1) and when it started.
    drain: (f32, f64),
    /// Combo milestone burst and when it started.
    burst: (Burst, f64),
}

/// A preset the song asks for starts to blend in this long (s) before its
/// beat, so that it is half there on it.
const CUE_LEAD: f64 = 0.5;

/// Life below which the visualizer starts turning red and brighter (Lee,
/// Dec 20: "if you are getting near fail").
const DANGER_LIFE: f64 = 0.3;
/// How fast the red warning follows life (per second).
const DANGER_EASE: f64 = 3.0;

/// Combo break drain (Lee, Dec 20: "do something for breaking a combo...
/// not red"): losing a combo over this drains the visualizer.
const DRAIN_MIN_COMBO: u32 = 20;
/// The drain lasts this long (s): colour and light drop out at once, then
/// come back, snapping in at the end.
const DRAIN_SECONDS: f64 = 0.5;

/// Losing a combo of at least this drops its number off the field.
const BREAK_MIN_COMBO: u32 = 10;
/// How long the lost number takes to fall away (s).
const BREAK_SECONDS: f64 = 0.7;
/// Combo milestone gold.
const GOLD: Color = Color::rgb(1.0, 0.72, 0.18);

/// The player's own milestone effect on the field: how strong (0-1) and how
/// long (s). 50 is the small one, 100 and up the full one.
fn field_burst(m: u32) -> (f32, f64) {
    if m < 100 {
        (0.6, 0.9)
    } else {
        (1.0, 1.5)
    }
}

/// The field effect's envelope `t` seconds in: up in 0.05 s, held for the
/// first quarter so it can't be missed, then eased out.
fn field_envelope(t: f64, seconds: f64) -> f32 {
    if !(0.0..seconds).contains(&t) {
        return 0.0;
    }
    let (attack, hold) = (0.05, seconds * 0.25);
    if t < attack {
        (t / attack) as f32
    } else if t < hold {
        1.0
    } else {
        let k = 1.0 - (t - hold) / (seconds - hold);
        (k * k) as f32
    }
}

/// The combo milestone reached going from `prev` to `cur` (Lee, Dec 20:
/// 50, 100, then every 100), if any.
fn combo_milestone(prev: u32, cur: u32) -> Option<u32> {
    if cur <= prev {
        return None;
    }
    let top = if cur >= 100 { cur / 100 * 100 } else { 50 };
    (top > prev && top <= cur && top >= 50).then_some(top)
}

/// How black the lanes get at the height of a combo milestone.
const BURST_LANE_DIM: f32 = 0.94;

/// The lane dim while a milestone lights up everything around the lanes
/// (Lee, Dec 24: "bright everywhere except for the arrow section"). `dim` is
/// the player's own setting, `light` how strong the effect is now (0-1). It
/// stays near full until the light is almost gone, so no flash gets through.
fn burst_lane_dim(dim: f32, light: f32) -> f32 {
    let rest = 1.0 - light.clamp(0.0, 1.0);
    let k = 1.0 - rest * rest * rest * rest;
    dim + (BURST_LANE_DIM - dim).max(0.0) * k
}

/// A combo milestone's gold burst on the visualizer.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Burst {
    /// Peak strength (0-1).
    strength: f32,
    /// How long it lasts (s).
    seconds: f64,
    /// How much of the zoom-in pulse it has (0-1).
    zoom: f32,
    /// Switches to the next visualizer preset.
    next_preset: bool,
}

impl Burst {
    const NONE: Burst = Burst {
        strength: 0.0,
        seconds: 0.0,
        zoom: 0.0,
        next_preset: false,
    };

    /// The burst for milestone `m` (Lee, Dec 20: vary 50 vs 100 and up):
    /// 50 is a soft, short gold shimmer with no zoom; 100 is a full gold
    /// flash with the zoom pulse and a new preset; each hundred after is
    /// the same, a little brighter and longer, topping out at 500.
    fn for_milestone(m: u32) -> Burst {
        if m < 100 {
            return Burst {
                strength: 0.6,
                seconds: 0.8,
                zoom: 0.0,
                next_preset: false,
            };
        }
        let k = (m.min(500) / 100 - 1) as f32; // 0 at 100 .. 4 at 500
        Burst {
            strength: 0.875 + 0.03125 * k,
            seconds: 1.2 + 0.15 * f64::from(k),
            zoom: 1.0,
            next_preset: true,
        }
    }

    /// Its strength `t` seconds in: up in 0.05 s, eased back out.
    fn at(&self, t: f64) -> f32 {
        if !(0.0..self.seconds).contains(&t) {
            return 0.0;
        }
        let attack = 0.05;
        if t < attack {
            return self.strength * (t / attack) as f32;
        }
        let k = 1.0 - (t - attack) / (self.seconds - attack);
        self.strength * (k * k) as f32
    }
}

/// How the background looks: tone-map brightness multiplier, saturation
/// multiplier, the tint the layer is multiplied by, an added red glow's
/// strength and the layer's zoom (>= 1).
struct BgLook {
    gain: f32,
    saturation: f32,
    /// How far every colour is turned to bright red (the low-life warning).
    red: f32,
    tint: Color,
    glow: f32,
    /// An added gold wash's strength (combo milestones).
    gold: f32,
    zoom: f32,
}

/// The background's look for the low-life warning `d` (0-1: redder and
/// brighter), a combo-break drain `e` (0-1: grey, dim, a little zoom
/// wobble; `t` s in) and a combo milestone burst `b` (0-1: brighter, more
/// colour, gold for a moment (Lee), a zoom-in pulse). Neither is red, so they don't clash with the
/// warning, and the burst is held back while the warning is on.
fn bg_look(d: f32, e: f32, t: f32, b: f32, bz: f32) -> BgLook {
    let d = d.clamp(0.0, 1.0);
    let e = e.clamp(0.0, 1.0);
    let b = b.clamp(0.0, 1.0) * (1.0 - 0.6 * d);
    let g = 0.7 * b;
    // Red comes in ahead of the brightness, so the warning reads as red and
    // never as only brighter (Lee, Dec 24).
    let red = 1.0 - (1.0 - d).powi(3);
    // Before the first combo break `t` is infinite (cos -> NaN): no wobble
    // then, or the NaN zoom would hide the whole background.
    let wobble = if e > 0.0 && t.is_finite() {
        0.045 * e * (0.6 + 0.4 * (t * std::f32::consts::TAU * 6.0).cos())
    } else {
        0.0
    };
    BgLook {
        gain: (1.0 + 1.6 * d) * (1.0 - 0.45 * e) * (1.0 + 0.9 * b),
        saturation: (1.0 - 0.9 * e) * (1.0 + 0.3 * b),
        red,
        tint: Color::rgb(1.0, 1.0 - 0.2 * g, 1.0 - 0.65 * g),
        glow: 0.22 * red * (1.0 - e),
        gold: 0.3 * b,
        // Drain: punches in and wobbles back out (6 Hz). Burst: a pulse in.
        zoom: 1.0 + wobble + 0.06 * b * bz,
    }
}

/// The drain's envelope `t` seconds after a break: 0.04 s in, then eases
/// back out over the rest of [`DRAIN_SECONDS`].
fn drain_envelope(t: f64) -> f32 {
    if !(0.0..DRAIN_SECONDS).contains(&t) {
        return 0.0;
    }
    let attack = 0.04;
    if t < attack {
        return (t / attack) as f32;
    }
    let k = 1.0 - (t - attack) / (DRAIN_SECONDS - attack);
    (k * k * (3.0 - 2.0 * k)) as f32
}

/// How hard a lost combo of `lost` drains: from 0.4 just over the minimum
/// to full at 200 and up.
fn drain_strength(lost: u32) -> f32 {
    let over = lost.saturating_sub(DRAIN_MIN_COMBO) as f32;
    0.4 + 0.6 * (over / 180.0).min(1.0)
}

/// Seed for the shuffle turns: new each song, different per player.
fn shuffle_seed(meta: &SongMeta, player: usize) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    meta.summary.id.hash(&mut h);
    player.hash(&mut h);
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
        .hash(&mut h);
    h.finish()
}

/// A file's name for messages.
fn file_label(p: &std::path::Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// The song's music file, or why there is none to play.
fn playable_music(meta: &SongMeta) -> Result<std::path::PathBuf, String> {
    match (&meta.music, meta.music_name.as_deref().map(str::trim)) {
        (Some(p), _) if p.is_file() => Ok(p.clone()),
        (Some(p), _) => Err(format!("{} is gone", file_label(p))),
        (None, Some(n)) if !n.is_empty() => Err(format!(
            "its music file \"{n}\" isn't in the song folder (nor any other audio file)"
        )),
        (None, _) => Err("the song folder has no audio file".into()),
    }
}

/// Logs why a song's audio can't play and leaves a notice for the wheel.
fn audio_failed(ctx: &mut Ctx, meta: &SongMeta, why: &str) {
    log::warn!(
        "cannot play the audio of {} ({}): {why}",
        meta.summary.title,
        meta.dir.display()
    );
    ctx.broken_audio.insert(meta.summary.id.clone());
    ctx.notice = Some(crate::app::Notice {
        title: "Couldn't play this song's audio".into(),
        detail: format!("{}: {why}", meta.summary.title),
        until: ctx.now + crate::app::Notice::SECONDS,
    });
}

/// The timing windows the settings give.
pub(crate) fn windows_from(g: &GameplaySettings) -> TimingWindows {
    let j = &g.judge_windows;
    let d = crate::rescore::windows(g.timing);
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

/// A preset as saved (the one in play may be an adaptive one with its range
/// set from the skill).
fn saved_preset(ctx: &Ctx, played: &Launcher) -> Launcher {
    ctx.store
        .launchers()
        .get(&played.name)
        .cloned()
        .unwrap_or_else(|| played.clone())
}

/// How the life bar treats a fail setting ("Drop level" and "Slow down" act
/// on an empty bar themselves).
fn fail_mode(f: FailSetting) -> FailMode {
    match f {
        FailSetting::Immediately => FailMode::On,
        FailSetting::DropLevel | FailSetting::SlowDown | FailSetting::AtEnd => FailMode::Off,
        FailSetting::Off => FailMode::Never,
    }
}

/// The game crate's speed mod type from the config's.
/// The preset's saved best on a chart at this scroll speed, percent, with
/// the song as it is or at any other speed.
fn saved_best(
    ctx: &Ctx,
    preset: &Launcher,
    meta: &SongMeta,
    style: ChartStyle,
    (difficulty, steps): (stepcraft_chart::Difficulty, String),
    other_speed: bool,
) -> Option<f64> {
    let key = ScoreKey {
        song: meta.summary.id.clone(),
        style: style_name(style).into(),
        difficulty: difficulty.as_str().into(),
        rate_mod: other_speed,
        // Pace against the best in this speed's narrowest tier.
        speed: stepcraft_config::SpeedTier::for_speed_mod(&preset.speed_mod.to_string())[0],
        side: Some(preset.play_style),
        steps,
    };
    ctx.store
        .profile()
        .best_for(&preset.name, &key)
        .map(|b| b.percent)
}

/// As [`Player::pace_target`], for a chart rated `rating`.
fn pace_target(
    best: Option<f64>,
    skill: Option<&stepcraft_gameplay::skill::Skill>,
    rating: (f64, f64, f64),
    music_rate: f64,
    windows: &TimingWindows,
) -> Option<f64> {
    best.or_else(|| {
        let (level, _, _) = crate::skill::at_rate(rating, music_rate);
        skill.map(|k| crate::skill::under(k.expected(level), windows) * 100.0)
    })
}

pub fn speed_mod(l: &Launcher) -> SpeedMod {
    l.speed_mod.to_string().parse().unwrap_or_default()
}

impl GameplayScreen {
    pub fn new(ctx: &mut Ctx, renderer: &mut Renderer, request: PlayRequest) -> Result<Self> {
        let speed = ctx.song_speed;
        Self::build(ctx, renderer, request, speed, true)
    }

    /// A section of the song on a loop (docs/SPEC.md "Practice a section").
    pub fn practice(
        ctx: &mut Ctx,
        renderer: &mut Renderer,
        request: PracticeRequest,
    ) -> Result<Self> {
        let (speed, upto) = (request.speed, request.upto);
        // No video: it would have to start over with every pass.
        Self::build(ctx, renderer, request.play, speed, false)?
            .into_practice(ctx, upto)
            .context("this chart has no steps to practice")
    }

    fn build(
        ctx: &mut Ctx,
        renderer: &mut Renderer,
        request: PlayRequest,
        music_rate: f64,
        allow_video: bool,
    ) -> Result<Self> {
        let meta = ctx
            .library
            .songs
            .get(request.song)
            .cloned()
            .context("song index out of range")?;
        // No playable audio: say so and stay on the wheel rather than play
        // a silent chart.
        let music = match playable_music(&meta) {
            Ok(m) => m,
            Err(why) => {
                audio_failed(ctx, &meta, &why);
                anyhow::bail!("{}: {why}", meta.file.display());
            }
        };
        let mut song: Song = load_song_file(&meta.file)
            .with_context(|| format!("loading {}", meta.file.display()))?;
        let correction = crate::timing::correct(&ctx.timing, &meta, &mut song);
        let originals = replay::Originals::new(&meta, correction.map(|c| c.0));
        let song_fix_ms = correction.map_or(0.0, |c| c.1);
        let session = ctx.session.clone().unwrap_or_else(|| {
            crate::app::Session::new(
                PlayMode::Solo,
                vec![stepcraft_config::Launchers::fallback_default()],
            )
        });
        let mode = session.mode;
        let columns = ChartStyle::for_mode(mode).columns();
        let fields = session.players();
        let hud = Hud::new(fields, columns);
        let s = ctx.store.settings();
        let style = ChartStyle::for_mode(mode);
        let profile = ctx.store.profile();
        let autoplay = ctx.args.autoplay;
        // `music_rate`, the song speed: one for everyone. The song is time-stretched with
        // its pitch kept; song time runs this many times as fast as the wall clock.
        let mut players = Vec::with_capacity(fields);
        for f in 0..fields {
            let preset = session.presets[f].clone();
            let index = request
                .charts
                .get(f)
                .or(request.charts.first())
                .copied()
                .context("no chart picked")?;
            let mods = ctx.args.mods.clone().unwrap_or_else(|| preset.mods.clone());
            let seed = shuffle_seed(&meta, f);
            let ready = ReadyChart::new(&song, index, columns, &mods, seed)
                .context("chart index out of range")?;
            let calculated = ready.calculated();
            let ReadyChart {
                chart,
                rating,
                rating_inputs,
                timing,
                notes,
                ..
            } = ready;
            let skill_before = (!session.traditional && !preset.guest())
                .then(|| crate::skill::skill_of(profile, &saved_preset(ctx, &preset)));
            let windows = windows_from(&s.gameplay);
            let config = GameplayConfig {
                windows: windows.scaled(music_rate),
                fail: fail_mode(preset.fail),
                ..GameplayConfig::default()
            };
            let drop = (preset.fail == FailSetting::DropLevel)
                .then(|| ReadyChart::easier(&song, index, columns, &mods, seed))
                .flatten();
            let best = saved_best(
                ctx,
                &preset,
                &meta,
                style,
                (chart.difficulty, originals.hashes(index).steps),
                !crate::speed::is_normal(music_rate),
            );
            let pace_target =
                pace_target(best, skill_before.as_ref(), rating, music_rate, &windows);
            players.push(Player {
                fx: std::cell::RefCell::new(ArrowEffects::new(&mods, usize::from(columns))),
                mods,
                session: PlayerSession::new(&chart.notes, &timing, columns, &config),
                auto: autoplay.then(|| {
                    AutoPlayer::new(autoplay::script_sloppy(
                        &chart.notes,
                        &timing,
                        columns,
                        autoplay::slop_from_env(),
                    ))
                }),
                lanes: hud.lanes(f),
                judgment: None,
                uncounted: None,
                off: None,
                last_offset: 0.0,
                offsets_ms: Vec::new(),
                steps: 0,
                fail_sample: None,
                windows,
                events: Vec::new(),
                replay: crate::playlog::ReplayLog::default(),
                pressed_on: PressedOn::default(),
                picked: (chart.difficulty, chart.meter),
                rating,
                playing_rating: rating,
                calculated,
                rating_inputs,
                skill_before,
                fail_pace: None,
                failed_at: None,
                away: AwayWatch::default(),
                drop,
                pick: pause::Picks::default(),
                changes: Vec::new(),
                fail_handled: false,
                dropped_to: None,
                fail_note: None,
                speed_note: None,
                last_combo: 0,
                milestone: None,
                full_combo_fx: None,
                broke: None,
                runs: Vec::new(),
                running: false,
                hold: None,
                life_trace: Vec::new(),
                best,
                pace_target,
                speed: speed_mod(&preset).for_song_at_rate(&timing, music_rate),
                preset,
                chart_index: index,
                chart,
                timing,
                notes,
            });
            players[f].log_chart(None, index, seed);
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

        // Song background (Settings > Display): the song's video, else (by
        // the setting) its image or the visualizer (projectM where installed,
        // else the animated line stand-in; see crate::visualizer). Low tier
        // never plays video. A video that can't start or decode falls back.
        let quality = ctx.quality();
        let use_video = allow_video
            && s.video.song_background != SongBackground::VisualizerOnly
            && quality == Quality::High
            && ctx.pace.videos();
        let video_source = use_video
            .then(|| crate::video::find_video(&meta.dir, &song, &song.timing))
            .flatten();
        let video = video_source
            .as_ref()
            .and_then(|v| start_video(v, start, preset.background_brightness, ctx.args.capture));
        let use_image = shows_image(s.video.song_background, quality);
        // No background of its own: one from <config>/Backgrounds (picked by
        // the song's title, so a song always gets the same one).
        let song_bg = meta
            .background
            .clone()
            .filter(|p| !crate::video::is_video(p))
            .or_else(|| {
                let list = stepcraft_config::assets::list_backgrounds(ctx.store.dir());
                pick_by_name(&list, &meta.summary.title).cloned()
            });
        let bg =
            song_bg.as_ref().filter(|_| use_image).and_then(|p| {
                match crate::background::load(p, preset.background_brightness) {
                    Ok(img) => Some(renderer.create_texture(&img)),
                    Err(e) => {
                        log::warn!("background: {e:#}");
                        None
                    }
                }
            });
        // Banner for the song box (1P panel, 2P centre column).
        let banner =
            meta.banner
                .as_deref()
                .filter(|_| fields <= 2)
                .and_then(|p| {
                    match decode_file(
                        p,
                        Decode::Fit {
                            max_w: 840,
                            max_h: 270,
                        },
                    ) {
                        Ok(img) => {
                            let size = [img.width, img.height];
                            Some((renderer.create_texture(&img), size))
                        }
                        Err(e) => {
                            log::debug!("gameplay banner: {e:#}");
                            None
                        }
                    }
                });

        let state = State::Loading(ctx.audio.load_song_at_rate(&music, music_rate));
        ctx.audio.stop_preview(0.1);
        let flow = FlowController::new(FlowConfig {
            hold_to_exit_seconds: f64::from(s.gameplay.hold_start_exit_ms) / 1000.0,
            hold_back_exit_seconds: f64::from(s.gameplay.hold_back_exit_ms) / 1000.0,
            ..FlowConfig::default()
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
        let judge_sheet = s
            .theme
            .judgment
            .as_deref()
            .and_then(|name| JudgeSheet::load(ctx, renderer, name));
        Ok(GameplayScreen {
            song: None,
            judge_sheet,
            // Wall-clock seconds, so song seconds at a music rate.
            visual_offset: ctx.store.machine().audio.visual_offset_ms / 1000.0 * music_rate,
            meta,
            simfile: song,
            pending_seek: None,
            idle: IdleWatch::default(),
            recorded: false,
            song_fix_ms,
            originals,
            tempo: tempo::Tempo::new(music_rate),
            practice: None,
            can_practice: ctx.nonstop.is_none(),
            busiest: Default::default(),
            idle_pause: false,
            rewind: None,
            paused_at: 0.0,
            request,
            mode,
            columns,
            players,
            hud,
            state,
            flow,
            bg,
            video,
            video_source,
            bg_brightness: preset.background_brightness,
            banner,
            mine_sound: false,
            song_time: start,
            music_rate,
            start,
            last_time,
            views: std::cell::RefCell::new(Vec::new()),
            paths: std::cell::RefCell::new(Vec::new()),
            autoplay,
            signals: Vec::new(),
            beat_index: None,
            song_started: false,
            danger: 0.0,
            drain: (0.0, f64::NEG_INFINITY),
            burst: (Burst::NONE, f64::NEG_INFINITY),
            song_ended: false,
        })
    }

    /// Player `fi`'s (0-based) note skin.
    fn skin_name(&self, ctx: &Ctx, fi: usize) -> String {
        let set = &ctx.store.settings().gameplay;
        ctx.session
            .as_ref()
            .and_then(|s| s.noteskin(fi))
            .or(self.players[fi].preset.noteskin.as_deref())
            .unwrap_or_else(|| set.noteskin_for(fi as u8 + 1))
            .to_string()
    }

    /// Song time the graphs of the song start at: the section's when one is
    /// practiced.
    fn graphs_from(&self) -> f64 {
        self.practice.as_ref().map_or(0.0, |p| p.from())
    }

    fn start_time(&self) -> f64 {
        self.start
    }

    fn flow_screen(&self) -> FlowScreen {
        match self.state {
            State::Paused if self.idle_pause => FlowScreen::Idle,
            State::Paused => FlowScreen::Paused,
            _ => FlowScreen::Playing,
        }
    }

    fn apply_events(&mut self, p: usize, events: Vec<JudgeEvent>) {
        let mut mine_hit = false;
        let mode = self.mode;
        let rate = self.music_rate;
        let pl = &mut self.players[p];
        let player = p as u8 + 1;
        // Pad (1-4) and panel of a column, for Pacto Game Signals.
        let place = |column: u8| {
            let pad = crate::lights::pad_of(mode, player, column / 4)?;
            Some((
                pad as u8 + 1,
                pgs::Panel::from_index(usize::from(column % 4))?,
            ))
        };
        for e in &events {
            match *e {
                JudgeEvent::Tap {
                    column, judgment, ..
                } => {
                    if let Some((pad, panel)) = place(column) {
                        self.signals.push(Signal::Judgment {
                            player,
                            pad,
                            panel,
                            grade: signal_grade(judgment),
                            combo: pl.session.score.combo(),
                        });
                    }
                }
                JudgeEvent::Hold { column, result, .. } if result != HoldResult::Missed => {
                    if let Some((pad, panel)) = place(column) {
                        self.signals.push(Signal::Hold {
                            player,
                            pad,
                            panel,
                            ok: result == HoldResult::Held,
                        });
                    }
                }
                JudgeEvent::Mine {
                    column, hit: true, ..
                } => {
                    if let Some((pad, panel)) = place(column) {
                        self.signals.push(Signal::Mine { player, pad, panel });
                    }
                }
                _ => {}
            }
        }
        for e in events {
            match e {
                JudgeEvent::Tap {
                    column,
                    judgment,
                    offset,
                    time,
                    row,
                } => {
                    pl.last_offset = offset;
                    // Chart seconds run `rate` times faster than real ones:
                    // the player's real timing is offset / rate.
                    let real_ms = (offset * 1000.0 / rate) as f32;
                    let hit = judgment != TapJudgment::Miss;
                    pl.events.push(crate::playlog::StepLog::tap(
                        time,
                        row,
                        column,
                        judgment,
                        hit.then_some(real_ms),
                    ));
                    if hit {
                        pl.offsets_ms.push(real_ms);
                        pl.steps += 1;
                        let bright = pl.session.score.combo() >= 100;
                        if let Some(l) = pl.lanes.get_mut(usize::from(column)) {
                            l.flash = 1.0;
                            l.flash_color = judgment_color(judgment);
                            l.explosion = Some(Explosion {
                                tier: judgment_tier(judgment),
                                age: 0.0,
                                bright,
                                grey: false,
                            });
                        }
                    }
                }
                JudgeEvent::Row {
                    judgment,
                    time,
                    notes,
                    ..
                } => {
                    pl.running = panel::count_row(&mut pl.runs, pl.running, time, judgment, notes);
                    pl.judgment = Some((judgment, time, pl.last_offset > 0.0));
                    pl.uncounted = None;
                    // The row's judgment is its latest step's, the newest hit.
                    let w = pl.session.judge.windows();
                    pl.off = (judgment != TapJudgment::Miss).then_some(fastslow::Off {
                        ms: (pl.last_offset * 1000.0 / rate) as f32,
                        edge_ms: ((w.marvelous + w.add) * 1000.0 / rate) as f32,
                    });
                    pl.away.row(time, judgment == TapJudgment::Miss, rate);
                    if judgment == TapJudgment::Miss {
                        self.idle.miss(time, rate);
                    }
                }
                JudgeEvent::Hold {
                    result,
                    time,
                    column,
                    roll,
                    row,
                } => {
                    pl.events.push(crate::playlog::StepLog::hold(
                        time, row, column, roll, result,
                    ));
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
                JudgeEvent::Mine {
                    column,
                    hit: true,
                    time,
                    row,
                } => {
                    pl.events
                        .push(crate::playlog::StepLog::mine(time, row, column));
                    mine_hit = true;
                    if let Some(l) = pl.lanes.get_mut(usize::from(column)) {
                        l.flash = 1.0;
                        l.flash_color = pal().judgment_miss;
                    }
                }
                JudgeEvent::Mine { .. } => {}
            }
        }
        self.mine_sound |= mine_hit;
    }

    /// "Drop level" (docs/SPEC.md "When you fail"): the first fail switches
    /// the player to the next easier chart, with life back at half and the
    /// score carrying on; a fail in the last 20% (or with no easier chart)
    /// just says so and plays on. Either way it counts as a fail.
    fn handle_drops(&mut self) {
        let t = self.song_time;
        let rate = self.music_rate;
        for pl in &mut self.players {
            if pl.fail_handled
                || pl.preset.fail != FailSetting::DropLevel
                || !pl.session.life.is_failed()
            {
                continue;
            }
            pl.fail_handled = true;
            let first = pl.notes.first().map_or(0.0, |n| n.time);
            let last = pl.notes.iter().map(|n| n.end_time).fold(first, f64::max);
            let done = if last > first {
                ((t - first) / (last - first)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let near_end = done >= NO_DROP_AFTER;
            match pl.drop.take().filter(|_| !near_end) {
                Some(d) => {
                    let (from, to) = (pl.chart.meter, d.chart.meter);
                    log::info!(
                        "{}: failed on level {from}, dropped to {to} at {t:.1} s",
                        pl.preset.name
                    );
                    pl.play_chart(*d, t + DROP_GRACE * rate, self.columns, rate);
                    pl.session.life.revive(DROP_LIFE);
                    pl.fail_note = Some((FailNote::Dropped { from, to }, t));
                    pl.dropped_to = Some(to);
                }
                None => {
                    log::info!(
                        "{}: failed at {t:.1} s, {}",
                        pl.preset.name,
                        if near_end {
                            "near the end: no drop"
                        } else {
                            "no easier chart"
                        }
                    );
                    pl.fail_note = Some((FailNote::KeepGoing { near_end }, t));
                }
            }
        }
    }

    /// Levels picked on the pause card take effect as the song resumes
    /// (docs/SPEC.md "Pause card"). Before the first step it is as if the
    /// new chart had been picked on the wheel; after that the score carries
    /// on but isn't saved. The rewind gives time to read the new arrows.
    fn change_levels(&mut self, ctx: &Ctx) {
        let (t, rate) = (self.song_time, self.music_rate);
        for p in 0..self.players.len() {
            let target = self.picked_level(p);
            let seed = shuffle_seed(&self.meta, p);
            let pl = &mut self.players[p];
            let Some(c) = target
                .and_then(|i| ReadyChart::new(&self.simfile, i, self.columns, &pl.mods, seed))
            else {
                continue;
            };
            let (from, to) = (pl.chart.meter, c.chart.meter);
            let fresh = pl.untouched() && c.notes.first().is_none_or(|n| n.time >= t);
            log::info!(
                "{}: changed level {from} to {to} at {t:.1} s{}",
                pl.preset.name,
                if fresh { ", nothing played yet" } else { "" }
            );
            if fresh {
                pl.picked = (c.chart.difficulty, to);
                pl.rating = c.rating;
                pl.rating_inputs.clone_from(&c.rating_inputs);
                pl.best = saved_best(
                    ctx,
                    &pl.preset,
                    &self.meta,
                    ChartStyle::for_mode(self.mode),
                    (c.chart.difficulty, self.originals.hashes(c.index).steps),
                    self.tempo.changed() || !crate::speed::is_normal(rate),
                );
                pl.pace_target = pace_target(
                    pl.best,
                    pl.skill_before.as_ref(),
                    pl.rating,
                    rate,
                    &pl.windows,
                );
                // The request may name one chart for everyone.
                if let Some(first) = self.request.charts.first().copied() {
                    while self.request.charts.len() <= p {
                        self.request.charts.push(first);
                    }
                    self.request.charts[p] = c.index;
                }
            } else {
                pl.changes.push(crate::playlog::LevelChange {
                    t: (t * 1000.0).round() / 1000.0,
                    chart: c.index,
                    meter: to,
                });
                // No result to hold a mix of two charts against.
                pl.best = None;
                pl.pace_target = None;
                pl.fail_note = Some((FailNote::Changed { from, to }, t));
                if pl.dropped_to.is_some() {
                    pl.dropped_to = Some(to);
                }
            }
            let index = c.index;
            pl.play_chart(c, t, self.columns, rate);
            // A later fail drops from the new level.
            if !pl.fail_handled && pl.preset.fail == FailSetting::DropLevel {
                pl.drop = ReadyChart::easier(&self.simfile, index, self.columns, &pl.mods, seed);
            }
            let end = pl.notes.iter().map(|n| n.end_time).fold(0.0, f64::max);
            self.last_time = self.last_time.max(end);
        }
    }

    /// The song speed player `p`'s score counts for: the average over their
    /// steps when it changed on the way.
    fn speed_played(&self, p: &Player) -> f64 {
        self.tempo.average(
            p.events
                .iter()
                .filter_map(|e| (e.k == "Miss" || e.k.starts_with('W')).then_some(f64::from(e.t))),
        )
    }

    /// The song's level at the speed it was played, off normal speed.
    fn counts_as(&self, p: &Player) -> Option<f64> {
        let speed = self.speed_played(p);
        let normal = crate::speed::is_normal(speed) && !self.tempo.changed();
        (!normal && p.changes.is_empty() && p.rating.0 > 0.0)
            .then(|| crate::skill::at_rate(p.rating, speed).0)
    }

    /// Every player's result as it stands, before anything is saved.
    fn player_results(&self, ctx: &Ctx) -> Vec<PlayerResult> {
        self.players
            .iter()
            .map(|p| {
                let mut life = p.life_trace.clone();
                life.push(p.session.life.life() as f32);
                // A fail that ended the song early: the graph still spans
                // the whole song, empty after the fail.
                let full = (self.meta.length / LIFE_SAMPLE).ceil() as usize + 1;
                if p.session.life.is_failed() && life.len() < full && full < 20_000 {
                    life.resize(full, 0.0);
                }
                let fail_at = p
                    .fail_sample
                    .or(p.session.life.is_failed().then_some(life.len() - 1))
                    .map(|i| i as f32 / (life.len() - 1).max(1) as f32);
                let song = super::results::SongLog {
                    events: p.events.clone(),
                    runs: p.runs.clone(),
                    end: self.last_time,
                    edges: panel::window_edges(&windows_from(&ctx.store.settings().gameplay)),
                };
                PlayerResult {
                    song,
                    grade: p.session.grade(),
                    percent: p.session.score.percent(),
                    counts: *p.session.score.counts(),
                    max_combo: p.session.score.max_combo(),
                    failed: p.session.life.is_failed(),
                    difficulty: p.picked.0,
                    meter: p.picked.1,
                    dropped_to: p.dropped_to,
                    changed_to: (!p.changes.is_empty()).then_some(p.chart.meter),
                    speed_mod: p.preset.speed_mod.to_string(),
                    preset: p.preset.name.clone(),
                    life,
                    outcome: None,
                    tier: stepcraft_config::SpeedTier::Any,
                    unsaved: false,
                    timing: super::results::TimingStats::new(&p.offsets_ms),
                    steps_song: p.steps,
                    steps_today: 0,
                    fail_at,
                    song_speed: self.speed_played(p),
                    counts_as: self.counts_as(p),
                    guest: p.preset.guest().then(|| super::results::GuestSong {
                        level: crate::skill::at_rate(p.rating, self.speed_played(p)),
                        parts: super::results::accuracy_in_parts(&p.events, self.last_time),
                    }),
                    skill: None,
                    skill_note: None,
                    taught: false,
                    online: None,
                    filed: stepcraft_config::Filed {
                        player: p.preset.name.clone(),
                        ..Default::default()
                    },
                    ask: None,
                }
            })
            .collect()
    }

    /// The song's speed over the song, for measuring the play.
    fn rates(&self) -> Vec<(f64, f64)> {
        std::iter::once((0.0, self.tempo.start))
            .chain(self.tempo.changes.iter().map(|c| (c.t, c.rate)))
            .collect()
    }

    /// The side each player's play belongs to, and what to ask them about it
    /// ([`crate::pressed::PressedOn::side`]).
    fn sides(&self, ctx: &Ctx, rates: &[(f64, f64)]) -> Vec<(PlayStyle, Option<Ask>)> {
        use stepcraft_chart::NoteKind;
        let answers = &ctx.store.profile().sides;
        let of = |p: &Player| {
            let now = p.preset.play_style;
            if p.preset.guest() {
                return (now, None);
            }
            let holds: Vec<(u8, f64, f64)> = p
                .notes
                .iter()
                .filter(|n| matches!(n.kind, NoteKind::Hold | NoteKind::Roll))
                .map(|n| (n.column, n.time, n.end_time))
                .collect();
            let real = |t| crate::moments::real_time(rates, t);
            let fingers = crate::pressed::only_fingers(&p.replay.presses, &holds, real);
            let chosen = ctx.chosen_sides.contains(&p.preset.name);
            p.pressed_on.side(now, chosen, fingers, answers)
        };
        self.players.iter().map(of).collect()
    }

    /// Player `p`'s play for the skill history: `accuracy` on a chart rated
    /// `rating`.
    fn skill_play(
        &self,
        p: &Player,
        rating: (f64, f64, f64),
        accuracy: f64,
        failed: bool,
        up_close: stepcraft_config::Moments,
        side: PlayStyle,
    ) -> stepcraft_config::SkillPlay {
        let style = style_name(ChartStyle::for_mode(self.mode));
        crate::skill::play_record(
            &p.preset,
            format!("{}|{style}|{}", self.meta.summary.id, p.picked.0.as_str()),
            rating,
            accuracy,
            failed,
            side.is_keyboard(),
            &p.preset.speed_mod.to_string(),
            self.speed_played(p),
            up_close,
        )
    }

    /// The song was left before its end (exit or quit): what was played
    /// still teaches the skill rating, and goes in the play log. Nothing
    /// else is saved (Lee, Dec 25: songs that are too hard are often left).
    fn left_early(&mut self, ctx: &mut Ctx) {
        if self.recorded || (self.autoplay && !autoplay::counts_as_player()) {
            return;
        }
        self.recorded = true;
        let style = ChartStyle::for_mode(self.mode);
        let windows = windows_from(&ctx.store.settings().gameplay);
        let rates = self.rates();
        let mut results = self.player_results(ctx);
        let sides = self.sides(ctx, &rates);
        let now = stepcraft_config::now_unix() as f64;
        let seconds = crate::moments::real_time(&rates, self.song_time.max(0.0));
        for (k, (r, p)) in results.iter_mut().zip(&self.players).enumerate() {
            r.unsaved = true;
            let (steps, up_close) = crate::moments::of_events(&p.events, &rates, &windows, style);
            if up_close.moments.len() < crate::moments::LEFT_EARLY_MOMENTS {
                continue;
            }
            let rested = ctx
                .nonstop
                .as_ref()
                .is_none_or(|n| n.rested(k, now - seconds));
            if p.preset.guest() || p.abandoned() || p.mods.changes_difficulty() || !rested {
                continue;
            }
            let play = self.skill_play(
                p,
                p.playing_rating,
                crate::moments::accuracy(&steps),
                r.failed,
                up_close,
                sides[k].0,
            );
            match ctx.store.record_skill_play(&p.preset.name, play) {
                Ok(()) => {
                    r.taught = true;
                    ctx.use_side(k, sides[k].0);
                }
                Err(e) => log::warn!("skill play: {e}"),
            }
        }
        let nothing = |p: &Player| p.events.is_empty() && p.replay.presses.is_empty();
        if self.players.iter().all(nothing) {
            return;
        }
        log::info!("left at {:.0} s: skill and play log only", self.song_time);
        let sessions: Vec<u32> = self
            .players
            .iter()
            .map(|p| {
                let totals = ctx.store.profile().players.get(&p.preset.name);
                totals.map_or(0, |d| d.sessions_total)
            })
            .collect();
        let day = crate::localtime::play_day();
        let sides: Vec<PlayStyle> = sides.iter().map(|s| s.0).collect();
        self.write_play_log(
            ctx,
            &results,
            &day,
            (&sessions, &sides),
            Some(self.song_time),
        );
    }

    fn results(&mut self, ctx: &mut Ctx) -> Next {
        self.recorded = true;
        let style = ChartStyle::for_mode(self.mode);
        let mut players = self.player_results(ctx);
        ctx.stage += 1;
        // Up Next never suggests a song already played this session.
        if !ctx.played.contains(&self.meta.summary.id) {
            ctx.played.push(self.meta.summary.id.clone());
        }
        // Nonstop: the run learns from every song (fatigue, its next
        // pick; autoplay too, so showcase runs move on); a tired player's song counts only if clearly strong.
        // An abandoned song teaches it nothing.
        let abandoned: Vec<bool> = self.players.iter().map(Player::abandoned).collect();
        // The accuracy the skill goes by: up to the fail, without the song's
        // steady offset.
        let windows = windows_from(&ctx.store.settings().gameplay);
        let steady: Vec<f64> = self
            .players
            .iter()
            .map(|p| {
                let acc = p.fail_pace.unwrap_or(p.session.score.percent());
                crate::skill::steady_accuracy(&p.events, p.failed_at, &windows, acc)
            })
            .collect();
        let rates = self.rates();
        let sides = self.sides(ctx, &rates);
        let filed: Vec<PlayStyle> = sides.iter().map(|s| s.0).collect();
        let mut up_close: Vec<_> = self
            .players
            .iter()
            .map(|p| crate::moments::of_events(&p.events, &rates, &windows, style))
            .collect();
        let mut may_count = vec![true; players.len()];
        if let Some(run) = ctx.nonstop.as_mut() {
            let now = stepcraft_config::now_unix() as f64;
            let seconds = crate::moments::real_time(&rates, self.meta.length);
            for (k, p) in self.players.iter().enumerate() {
                if abandoned[k] {
                    continue;
                }
                if !p.changes.is_empty() {
                    // Two charts' worth of score says nothing about either,
                    // but it was still exercise, and its moments still teach
                    // the skill of a player who isn't tired.
                    may_count[k] = run.rested(k, now - seconds);
                    let (_, fi, _) = crate::skill::at_rate(p.playing_rating, self.music_rate);
                    run.tire(k, now, seconds, fi);
                    continue;
                }
                let (o, fi, _) = crate::skill::at_rate(p.rating, players[k].song_speed);
                may_count[k] = run.finish(k, now, seconds, (o, fi), steady[k]);
            }
            run.songs += 1;
            log::info!("nonstop: {}", run.header(now));
        }
        if !self.autoplay || autoplay::counts_as_player() {
            let id = &self.meta.summary.id;
            for (k, (side, ask)) in sides.into_iter().enumerate() {
                players[k].filed.key.side = Some(side);
                players[k].ask = ask;
            }
            if let Err(e) = ctx.store.record_play(id) {
                log::warn!("record play: {e}");
            }
            // STEPS TODAY per profile (scores or not: every arrow counts).
            let day = crate::localtime::play_day();
            let mut sessions = Vec::with_capacity(players.len());
            for (r, p) in players.iter_mut().zip(&self.players) {
                if p.preset.guest() {
                    sessions.push(0);
                    continue;
                }
                match ctx.store.record_player_play(&p.preset.name, &day, p.steps) {
                    Ok(t) => {
                        r.steps_today = t.steps_today;
                        sessions.push(t.sessions_total);
                    }
                    Err(e) => {
                        log::warn!("player totals: {e}");
                        sessions.push(0);
                    }
                }
            }
            // Every player's score is saved under their preset's name (their
            // profile for now). Players go in order, so a record set by P1
            // counts as "the record" for P2.
            // Plays at another speed keep their own bests and records
            // (Lee, Dec 20), at their average speed if it changed on the
            // way (Lee, Dec 25); a player whose mods make the chart easier or
            // harder (Remove, Insert, holds to rolls) saves nothing.
            // The skill rating learns from every play but chart-changing
            // mods and abandoned songs (accuracy up to the fail point on a
            // fail). Abandoned ones are stored as discarded, so they can
            // still be kept by hand (MCP `skill_verdict`).
            // A Guest could be anybody: nothing is learned or saved (Lee, Dec
            // 26, 2026), only the play log has the song.
            for (k, (r, p)) in players.iter_mut().zip(&self.players).enumerate() {
                if p.mods.changes_difficulty() || p.preset.guest() {
                    continue;
                }
                // What was changed on the way, if anything: then only the
                // moments say something about the player.
                let changed =
                    (!p.changes.is_empty()).then_some("You changed the difficulty mid-song");
                let (steps, moments) = std::mem::take(&mut up_close[k]);
                if let Some(what) = changed {
                    if abandoned[k] || !may_count[k] || moments.moments.is_empty() {
                        r.skill_note = Some(format!(
                            "{what}, so this song didn't count toward your bests or your skill."
                        ));
                        continue;
                    }
                }
                if !may_count[k] {
                    r.skill_note = Some(
                        "Tired in Nonstop: this song didn't count. Once tired, a small dip doesn't lower your skill; clearly strong songs and misses bigger than tiredness explains still count."
                            .into(),
                    );
                    continue;
                }
                let keyboard = filed[k].is_keyboard();
                // The saved preset: the one played may have its range (so its
                // starting level) set from the skill.
                let base = saved_preset(ctx, &p.preset).on(filed[k]);
                let before = crate::skill::estimate(ctx.store.profile(), &base, keyboard).skill;
                let (rating, accuracy) = if changed.is_some() {
                    (p.playing_rating, crate::moments::accuracy(&steps))
                } else {
                    (p.rating, steady[k])
                };
                let mut play = self.skill_play(p, rating, accuracy, r.failed, moments, filed[k]);
                let at = play.at;
                if abandoned[k] {
                    play.verdict = -1;
                }
                if let Err(e) = ctx.store.record_skill_play(&p.preset.name, play) {
                    log::warn!("skill play: {e}");
                    continue;
                }
                r.filed.skill_at = Some(at);
                if abandoned[k] {
                    log::info!(
                        "{}: abandoned ({:.0}% of the steps with no arrow pressed), skill unchanged",
                        p.preset.name,
                        p.away.share() * 100.0
                    );
                    r.skill_note = Some(
                        "Looks like nobody was stepping for a good part of this song, so it didn't count toward your skill."
                            .into(),
                    );
                    continue;
                }
                let est = crate::skill::estimate(ctx.store.profile(), &base, keyboard);
                if let Some(run) = ctx.nonstop.as_mut() {
                    run.relearn(k, est.skill, keyboard);
                }
                r.taught = true;
                if let Some(what) = changed {
                    r.skill_note = Some(format!(
                        "{what}, so there is no score to save. Your skill still learned from how you played: {:.1} before, {:.1} now.",
                        before.overall, est.skill.overall
                    ));
                    continue;
                }
                let song = super::results::SongPlayed {
                    level: crate::skill::at_rate(p.rating, r.song_speed),
                    accuracy: steady[k],
                    windows: windows.clone(),
                };
                let profile = ctx.store.profile();
                r.skill = Some(song.change(profile, &base, before, &est));
                log::info!(
                    "{}: skill {:.2} -> {:.2} (F {:.2}, T {:.2}){}",
                    p.preset.name,
                    before.overall,
                    est.skill.overall,
                    est.skill.fitness,
                    est.skill.technical,
                    if r.skill.as_ref().is_some_and(|s| s.held) {
                        ", held: someone else?"
                    } else {
                        ""
                    }
                );
            }
            for (i, ((r, p), side)) in players
                .iter_mut()
                .zip(&self.players)
                .zip(&filed)
                .enumerate()
            {
                if p.preset.guest() {
                    r.unsaved = true;
                    continue;
                }
                if p.mods.changes_difficulty() || !p.changes.is_empty() {
                    log::info!(
                        "{}: chart-changing mods or a change of level, score not saved",
                        p.preset.name
                    );
                    r.unsaved = true;
                    continue;
                }
                // Never a normal-speed best, even if the changes average out.
                let rate_mod = self.tempo.changed() || !crate::speed::is_normal(r.song_speed);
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
                    music_rate: rate_mod.then_some(r.song_speed as f32),
                    achieved: stepcraft_config::now_unix(),
                };
                let key = ScoreKey {
                    song: id.clone(),
                    style: style_name(style).into(),
                    difficulty: p.picked.0.as_str().into(),
                    rate_mod,
                    speed: stepcraft_config::SpeedTier::Any,
                    side: Some(*side),
                    steps: self.originals.hashes(self.picked_chart(i)).steps,
                };
                // Saved in every speed tier it counts in (1X, X, ANY); the
                // results tag names the widest tier with a record, else the
                // widest with a best.
                let played = Played::of(&p.events, f64::INFINITY, &rates, &windows);
                let timing = ctx.store.settings().gameplay.timing;
                let scores = under_all(&score, timing, &played);
                r.filed.before = ctx.store.profile().chart_bests(&p.preset.name, &key);
                r.filed.key = key.clone();
                r.filed.scores.clone_from(&scores);
                match ctx.store.record_timed_scores(&p.preset.name, key, scores) {
                    Ok(tiers) => {
                        r.show_outcome(&tiers);
                        if r.outcome.as_ref().is_some_and(|o| o.new_best) {
                            log::info!("{}: new {} best", p.preset.name, r.tier.label());
                        }
                    }
                    Err(e) => log::warn!("record score: {e}"),
                }
            }
            self.write_play_log(ctx, &players, &day, (&sessions, &filed), None);
            for (k, side) in filed.iter().enumerate() {
                if !self.players[k].preset.guest() {
                    ctx.use_side(k, *side);
                    ctx.chosen_sides.remove(&self.players[k].preset.name);
                }
            }
            let sent = self.send_online(ctx, &players);
            for (r, id) in players.iter_mut().zip(sent) {
                r.online = id;
            }
        }
        Next::Results(Box::new(ResultsData {
            meta: self.meta.clone(),
            mode: self.mode,
            players,
            autoplay: self.autoplay && !autoplay::counts_as_player(),
            request: self.request.clone(),
            song: self.song.clone(),
            bg_brightness: self.bg_brightness,
            music_rate: self.tempo.start,
            ended_at_rate: self.tempo.changed().then_some(self.music_rate),
        }))
    }

    /// The simfile chart player `p` (from 0) picked.
    fn picked_chart(&self, p: usize) -> usize {
        // The request may name one chart for everyone.
        let charts = &self.request.charts;
        charts.get(p).or(charts.first()).copied().unwrap_or(0)
    }

    /// One line per player in the play log (docs/SPEC.md "Play log").
    /// `left`: the song time it was left at, before its end.
    fn write_play_log(
        &self,
        ctx: &Ctx,
        results: &[PlayerResult],
        day: &str,
        (sessions, sides): (&[u32], &[PlayStyle]),
        left: Option<f64>,
    ) {
        use crate::playlog::{
            ChartLog, NonstopLog, PlayRecord, RatingLog, ResultLog, SetupLog, SkillLog,
        };
        let r2 = |x: f64| (x * 100.0).round() / 100.0;
        let style = style_name(ChartStyle::for_mode(self.mode));
        let audio = ctx.store.machine().audio;
        let settings = &ctx.store.settings().gameplay;
        let now = stepcraft_config::now_unix();
        let n = self.players.len();
        let records: Vec<PlayRecord> = self
            .players
            .iter()
            .zip(results)
            .enumerate()
            .map(|(i, (p, r))| {
                let chart = self.picked_chart(i);
                let hashes = self.originals.hashes(chart);
                let c = &r.counts;
                PlayRecord {
                    v: crate::playlog::VERSION,
                    game: stepcraft_config::version_label().into(),
                    time: now,
                    day: day.to_string(),
                    profile: p.preset.name.clone(),
                    session: sessions.get(i).copied().unwrap_or(0),
                    chart: ChartLog {
                        song: self.meta.summary.id.clone(),
                        title: self.meta.summary.title.clone(),
                        artist: self.meta.summary.artist.clone(),
                        pack: self.meta.summary.pack.clone(),
                        hash: self.meta.hash.clone(),
                        steps: hashes.steps,
                        groovestats: hashes.groovestats,
                        length: self.meta.length,
                        style: style.into(),
                        difficulty: p.picked.0.as_str().into(),
                        meter: p.picked.1,
                        chart,
                        counts: self.meta.chart_stats(chart),
                    },
                    setup: SetupLog {
                        mode: self.mode.label().into(),
                        player: i as u8 + 1,
                        players: n as u8,
                        speed_mod: p.preset.speed_mod.to_string(),
                        mods: serde_json::to_value(&p.mods).unwrap_or_default(),
                        music_rate: self.tempo.start,
                        fail: p.preset.fail.key().into(),
                        global_offset_ms: audio.global_offset_ms,
                        visual_offset_ms: audio.visual_offset_ms,
                        play_style: p.preset.play_style.key().into(),
                        timing: ctx.store.settings().gameplay.timing.key().into(),
                        input: p.pressed_on.name().into(),
                        side: sides[i].key().into(),
                        devices: p.pressed_on.devices(),
                        song_fix_ms: self.song_fix_ms,
                        audio_device: ctx.audio.device_name().to_string(),
                        audio_latency_ms: r2(ctx.audio.output_latency() * 1000.0),
                        windows: windows_from(settings),
                        debounce_ms: settings.debounce_release_ms,
                        noteskin: self.skin_name(ctx, i),
                        background_brightness: p.preset.background_brightness,
                    },
                    result: ResultLog {
                        percent: (r.percent * 10000.0).round() / 100.0,
                        grade: r.grade.label().into(),
                        failed: r.failed,
                        failed_at: p.fail_sample.map(|k| k as f64 * LIFE_SAMPLE),
                        away: r2(p.away.share()),
                        abandoned: p.abandoned(),
                        left_early: left.map(r2),
                        dropped_to: p.dropped_to,
                        level_changes: p.changes.clone(),
                        rate_changes: self.tempo.changes.clone(),
                        judgments: [c.marvelous, c.perfect, c.great, c.good, c.boo, c.miss],
                        holds_ok: c.held,
                        holds_ng: c.let_go + c.missed_hold,
                        max_combo: r.max_combo,
                        steps_hit: p.steps,
                        mean_offset_ms: (r.timing.mean_ms * 10.0).round() / 10.0,
                        median_abs_offset_ms: (r.timing.median_abs_ms * 10.0).round() / 10.0,
                        unsaved: r.unsaved,
                    },
                    rating: Some(RatingLog::new(p.rating, p.rating_inputs.as_deref())),
                    skill: p.skill_before.map(|b| {
                        let (o, _, _) = crate::skill::at_rate(p.rating, r.song_speed);
                        SkillLog {
                            overall: r2(b.overall),
                            fitness: r2(b.fitness),
                            technical: r2(b.technical),
                            songs: b.songs,
                            expected: r2(b.expected(o) * 100.0) / 100.0,
                            fit: b.fit(o).label().into(),
                            counted: r.taught,
                            held: r.skill.as_ref().is_some_and(|s| s.held),
                        }
                    }),
                    nonstop: ctx.nonstop.as_ref().map(|run| {
                        let pl = run.players.get(i);
                        NonstopLog {
                            mode: run.mode.name().into(),
                            song: run.songs,
                            group: run.scope.as_ref().map(|s| s.name.clone()),
                            fatigue: r2(pl.map_or(0.0, |pl| pl.tired(now as f64))),
                            fatigue_load: r2(pl.map_or(0.0, |pl| {
                                if pl.keyboard {
                                    0.0
                                } else {
                                    pl.fatigue.load_level(now as f64)
                                }
                            })),
                        }
                    }),
                    life: r.life.clone(),
                    events: p.events.clone(),
                    replay: self.replay_log(p),
                }
            })
            .collect();
        match crate::playlog::append(ctx.store.dir(), day, &records) {
            Ok(path) => log::info!("play log: {}", path.display()),
            Err(e) => log::warn!("play log: {e}"),
        }
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], r: &mut Renderer) -> Next {
        // The visualizer is the fallback: no image, and no video frame yet.
        let video_frame = self.video.as_ref().and_then(|v| v.texture()).is_some();
        if self.bg.is_none() && !video_frame {
            if self.simfile.preset_cues.is_empty() {
                ctx.update_visualizer(r);
            } else {
                let t = self.song_time + CUE_LEAD * self.music_rate;
                let cue = self.simfile.preset_at(self.simfile.timing.beat_at_time(t));
                ctx.update_visualizer_cued(r, cue);
            }
        }
        let next = self.step(ctx, inputs, r);
        self.send_signals(ctx);
        next
    }

    /// Hand queued Pacto Game Signals events to the lights.
    fn send_signals(&mut self, ctx: &Ctx) {
        for e in self.signals.drain(..) {
            ctx.lights.event(e);
        }
    }

    /// The song's BPM as heard, for signals: the display BPM (its top), else
    /// P1's chart timing.
    fn song_bpm(&self) -> Option<f32> {
        let top = self.meta.bpm.1;
        if top > 0.0 {
            return Some((top * self.music_rate) as f32);
        }
        self.players
            .first()
            .map(|p| (p.timing.bpm_range().1 * self.music_rate) as f32)
            .filter(|b| *b > 0.0)
    }

    /// `song_end`, then a `full_combo` for each player who kept one.
    fn end_signals(&mut self, finished: bool) {
        if !self.song_started || self.song_ended {
            return;
        }
        self.song_ended = true;
        let cleared = finished && self.players.iter().all(|p| !p.session.life.is_failed());
        self.signals.push(Signal::SongEnd {
            cleared,
            grade: self
                .players
                .iter()
                .map(|p| p.session.grade().label().to_string())
                .collect(),
        });
        if !finished {
            return;
        }
        for (i, p) in self.players.iter().enumerate() {
            let kind = match p.full_combo() {
                Some(TapJudgment::Marvelous) => pgs::FullComboKind::W1,
                Some(TapJudgment::Perfect) => pgs::FullComboKind::W2,
                Some(_) => pgs::FullComboKind::W3,
                None => continue,
            };
            self.signals.push(Signal::FullCombo {
                player: i as u8 + 1,
                kind,
            });
        }
    }

    /// A `beat` event each time P1's chart timing passes a beat (downbeat
    /// every 4 beats: charts carry no time signature).
    fn beat_signals(&mut self) {
        let Some(p1) = self.players.first() else {
            return;
        };
        let beat = p1.timing.beat_at_time(self.song_time);
        if !beat.is_finite() || beat < 0.0 {
            return;
        }
        let idx = beat.floor() as i64;
        if self.beat_index.is_none_or(|b| idx > b) {
            self.beat_index = Some(idx);
            self.signals.push(Signal::Beat {
                downbeat: idx.rem_euclid(4) == 0,
            });
        }
    }

    /// Gameplay's part of the Pacto Game Signals: the beat and BPM from
    /// P1's chart timing, song progress, and each player's life, combo and
    /// upcoming notes.
    pub fn signals(&self, s: &mut stepcraft_lights::GameSignals) {
        use stepcraft_chart::NoteKind;
        let now = self.song_time;
        let running = !matches!(self.state, State::Loading(_));
        if let (Some(p1), true) = (self.players.first(), running) {
            let beat = p1.timing.beat_at_time(now);
            if beat.is_finite() {
                s.music.beat = Some(beat.rem_euclid(1.0) as f32);
                s.music.bpm = Some((p1.timing.bpm_at_beat(beat) * self.music_rate) as f32);
            }
            s.song = Some(pgs::SongSignals {
                progress: (now / self.last_time.max(0.001)).clamp(0.0, 1.0) as f32,
                bpm: self.song_bpm(),
            });
        }
        let sides = (self.columns / 4).max(1);
        let window = f64::from(pgs::AHEAD_WINDOW_MS) / 1000.0;
        for (fi, pl) in self.players.iter().enumerate() {
            let player = fi as u8 + 1;
            let mut pads = Vec::new();
            let mut ahead = Vec::new();
            for side in 0..sides {
                if let Some(pad) = crate::lights::pad_of(self.mode, player, side) {
                    pads.push(pad as u8 + 1);
                    ahead.extend((0..4).map(|b| side * 4 + b));
                }
            }
            // Columns listed above, mapped to ms until their next note.
            let mut ms: Vec<i32> = vec![pgs::NO_NOTE; ahead.len()];
            if running {
                let next = pl.notes.partition_point(|n| n.time < now);
                for n in pl.notes[next..]
                    .iter()
                    .take_while(|n| n.time <= now + window)
                {
                    if matches!(n.kind, NoteKind::Mine | NoteKind::Fake) || self.is_replayed(pl, n)
                    {
                        continue;
                    }
                    if let Some(i) = ahead.iter().position(|&c| c == n.column) {
                        if ms[i] == pgs::NO_NOTE {
                            ms[i] = ((n.time - now) * 1000.0).round().max(0.0) as i32;
                        }
                    }
                }
            }
            s.players.push(pgs::PlayerSignals {
                pads,
                life: pl.session.life.life() as f32,
                combo: pl.session.score.combo(),
                danger: pl.session.life.is_danger(),
                failed: pl.session.life.is_failed(),
                ahead_ms: ms,
            });
        }
    }

    /// The song is loaded and its clock is running (offline captures wait
    /// for this before seeking).
    pub fn started(&self) -> bool {
        !matches!(self.state, State::Loading(_))
    }

    /// Draw with no visual offset (offline captures: the frames are timed
    /// exactly, there is no display lag to make up for).
    pub fn clear_visual_offset(&mut self) {
        self.visual_offset = 0.0;
    }

    /// Offline captures: jump the song (and its video) to song time `t`.
    /// Autoplay then plays every step before `t` perfectly at once.
    pub fn capture_from(&mut self, ctx: &mut Ctx, t: f64, r: &mut Renderer) {
        ctx.audio.seek(t);
        self.song_time = t;
        if let Some(v) = self.video.take() {
            v.stop(r);
        }
        let brightness = self.players[0].preset.background_brightness;
        self.video = self
            .video_source
            .as_ref()
            .and_then(|v| start_video(v, t, brightness, true));
    }

    /// The background video's frame for the song clock.
    fn update_video(&mut self, allowed: bool, r: &mut Renderer) {
        let t = self.song_time - self.visual_offset;
        if !allowed {
            // Too much for this machine.
            if let Some(v) = self.video.take() {
                v.stop(r);
            }
        }
        if let Some(v) = &mut self.video {
            v.update(t, r);
            if v.failed() {
                if let Some(v) = self.video.take() {
                    v.stop(r);
                }
            }
        }
    }

    fn step(&mut self, ctx: &mut Ctx, inputs: &[Input], r: &mut Renderer) -> Next {
        let next = self.step_body(ctx, inputs, r);
        if let Some(t) = self.pending_seek.take() {
            // Autoplay catches up on the skipped notes with their own
            // times, so they judge as if played.
            self.capture_from(ctx, t, r);
        }
        next
    }

    fn step_body(&mut self, ctx: &mut Ctx, inputs: &[Input], r: &mut Renderer) -> Next {
        // Loading → play with lead-in.
        if let State::Loading(h) = &mut self.state {
            if let Some(res) = h.try_take() {
                let start = self.start_time();
                match res {
                    Ok(sound) => {
                        let sound = sound as Arc<Sound>;
                        self.song = Some(Arc::clone(&sound));
                        ctx.audio.play_at_rate(Some(sound), start, self.music_rate);
                        if ctx.args.from_sample {
                            self.pending_seek = Some(showcase_start(&self.meta));
                        }
                    }
                    Err(e) => {
                        // Never play a song silently: back to the wheel.
                        let file = self
                            .meta
                            .music
                            .as_deref()
                            .map(file_label)
                            .unwrap_or_default();
                        let why = match e {
                            AudioError::Decode { message, .. } => {
                                format!("{file} can't be decoded ({message})")
                            }
                            AudioError::Io { source, .. } => {
                                format!("{file} can't be read ({source})")
                            }
                            e => e.to_string(),
                        };
                        audio_failed(ctx, &self.meta, &why);
                        return Next::Wheel;
                    }
                }
                self.state = State::Playing;
                if self.practice.is_some() {
                    self.open_practice(ctx);
                }
                self.song_started = true;
                let m = &self.meta.summary;
                let bpm = self.song_bpm().unwrap_or(0.0);
                self.signals
                    .push(Signal::song_start(&m.title, &m.artist, bpm));
            }
        }
        let loading = matches!(self.state, State::Loading(_));
        if !loading {
            self.song_time = ctx.audio.song_time();
            self.update_rewind();
            self.update_tempo(ctx);
            self.repeat_arrow(ctx.now);
            self.update_busiest(ctx);
        }
        self.update_video(ctx.pace.videos(), r);
        if matches!(self.state, State::Playing) {
            self.beat_signals();
        }

        if matches!(self.state, State::Playing) && !self.autoplay {
            for (p, player) in (1..).zip(&mut self.players) {
                player.pressed_on.count(p, &ctx.raw, &ctx.devices);
            }
        }

        match self.update_practice_mouse(ctx) {
            Next::Stay => {}
            n => return n,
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
            // Feet move while paused: a hold goes on (or doesn't) by where
            // they are when the song is back at the pause.
            if matches!(self.state, State::Paused) && !self.autoplay {
                let pl = usize::from(i.player).wrapping_sub(1);
                if let (Some(pl), Some(col)) = (self.players.get_mut(pl), column(i.action, i.side))
                {
                    pl.session.judge.set_held(col, i.pressed);
                    pl.log_paused_press(self.song_time, col, i.pressed);
                }
            }
            // Paused for want of steps: any button continues.
            if i.pressed && self.flow_screen() == FlowScreen::Idle {
                self.command(ctx, FlowCommand::Unpause);
                continue;
            }
            if matches!(self.state, State::Paused) {
                let p = usize::from(i.player).wrapping_sub(1);
                if i.pressed {
                    self.pause_arrow(p, i.action, ctx.now);
                }
                self.hold_arrow(p, i.action, i.pressed.then_some(ctx.now));
                continue;
            }
            if !(loading || matches!(self.state, State::Playing)) || self.autoplay {
                continue;
            }
            let Some(col) = column(i.action, i.side) else {
                continue;
            };
            let p = usize::from(i.player).wrapping_sub(1);
            if p >= self.players.len() || col >= self.columns {
                continue;
            }
            // Nothing to time it by, but the arrows answer.
            if loading {
                if i.pressed {
                    self.players[p].step_glow(col);
                }
                continue;
            }
            // `age` is wall-clock seconds.
            let t = self.song_time - i.age * self.music_rate;
            let ev = if i.pressed {
                self.idle.reset();
                self.players[p].away.press();
                self.players[p].step_glow(col);
                let ev = self.players[p].session.press(col, t);
                let rewinding = self.rewind.is_some();
                self.players[p].show_uncounted(col, t, &ev, rewinding, ctx.now);
                ev
            } else {
                self.players[p].session.release(col, t)
            };
            self.players[p].log_press(t, col, i.pressed);
            self.apply_events(p, ev);
        }
        if let Some(cmd) = self.flow.update(self.flow_screen(), ctx.now) {
            match self.command(ctx, cmd) {
                Next::Stay => {}
                n => return n,
            }
        }
        if loading {
            for pl in &mut self.players {
                pl.fade_lanes(ctx.dt);
            }
            return Next::Stay;
        }
        // Out of focus: pause (also a song that starts meanwhile, as in
        // Nonstop). It stays paused when the focus is back.
        if ctx.unfocused {
            self.command(ctx, FlowCommand::Pause);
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
                        self.players[p].away.press();
                        self.players[p].step_glow(a.column);
                        self.players[p].session.press(a.column, a.time)
                    } else {
                        self.players[p].session.release(a.column, a.time)
                    };
                    self.players[p].log_press(a.time, a.column, a.pressed);
                    self.apply_events(p, ev);
                }
                let ev = self.players[p].session.update(now);
                self.apply_events(p, ev);
            }
        }

        // Everyone walked away: pause until someone presses a button.
        if self.idle.is_idle() && !ctx.scripted && !self.autoplay {
            if matches!(self.state, State::Playing) {
                log::info!("nobody stepping: paused");
                self.command(ctx, FlowCommand::Pause);
                self.idle_pause = true;
            }
            self.idle.reset();
        }

        // One explosion per frame however many mines went off.
        if std::mem::take(&mut self.mine_sound) {
            ctx.ui_sounds
                .play(&ctx.audio, crate::uisound::UiSound::Mine, 100, ctx.now);
        }

        // Changes after a fail wait until the song is back at the pause: they
        // go by the song time.
        let going_on = self.rewind.is_none();
        if matches!(self.state, State::Playing) && going_on {
            self.handle_slow_downs();
        }

        // Life graph samples (from the first beat on).
        let origin = self.graphs_from();
        if matches!(self.state, State::Playing) && self.song_time >= origin {
            for pl in &mut self.players {
                let due = ((self.song_time - origin) / LIFE_SAMPLE) as usize + 1;
                while pl.life_trace.len() < due {
                    pl.life_trace.push(pl.session.life.life() as f32);
                }
                if pl.fail_sample.is_none() && pl.session.life.is_failed() {
                    pl.fail_sample = Some(pl.life_trace.len().saturating_sub(1));
                    pl.fail_pace = Some(pl.session.score.pace());
                    pl.failed_at = Some(self.rewind.unwrap_or(self.song_time));
                }
            }
            if going_on {
                self.handle_drops();
            }
        }

        // Low-life warning: follows the lowest player still in danger (not
        // one already failed and playing on at zero).
        let low = self
            .players
            .iter()
            .filter(|p| !p.session.life.is_failed() || p.dropped_to.is_some())
            .map(|p| p.session.life.life())
            .fold(1.0_f64, f64::min);
        let target = ((DANGER_LIFE - low) / DANGER_LIFE).clamp(0.0, 1.0);
        let target = if matches!(self.state, State::Playing) {
            target * target * (3.0 - 2.0 * target)
        } else {
            0.0
        };
        let k = 1.0 - (-ctx.dt * DANGER_EASE).exp();
        self.danger += ((target - f64::from(self.danger)) * k) as f32;

        // Combo break: a lost combo over the minimum drains the visualizer.
        for pl in &mut self.players {
            let c = pl.session.score.combo();
            if let Some(m) = combo_milestone(pl.last_combo, c) {
                pl.milestone = Some((m, ctx.now));
                let b = Burst::for_milestone(m);
                let (cur, at) = self.burst;
                if b.strength >= cur.at(ctx.now - at) {
                    self.burst = (b, ctx.now);
                    if b.next_preset {
                        ctx.visualizer.next_preset();
                    }
                }
            }
            if c < pl.last_combo && pl.last_combo > DRAIN_MIN_COMBO {
                let s = drain_strength(pl.last_combo);
                let (cur, at) = self.drain;
                let live = cur * drain_envelope(ctx.now - at);
                if s >= live {
                    self.drain = (s, ctx.now);
                }
            }
            if c < pl.last_combo && pl.last_combo >= BREAK_MIN_COMBO {
                pl.broke = Some((pl.last_combo, ctx.now));
                pl.milestone = None;
            }
            pl.last_combo = c;
        }
        if matches!(self.state, State::Playing) && self.rewind.is_none() {
            self.celebrate_full_combos(ctx.now);
        }

        // Lane glow and flash decay.
        for pl in &mut self.players {
            pl.fade_lanes(ctx.dt);
        }

        self.update_practice(ctx);

        // End of song.
        match self.state {
            State::Playing => {
                let all_stopped = self.players.iter().all(|p| p.session.is_stopped());
                let all_done = self.players.iter().all(|p| p.session.is_finished());
                let music_over = ctx.audio.song_ended();
                let past_last = self.song_time - self.last_time;
                // A long outro in the music doesn't make people wait more than 8 s.
                let over = all_done && ((past_last > 0.5 && music_over) || past_last > 8.0);
                if all_stopped || over {
                    // A full combo is seen to its end.
                    let left = self
                        .players
                        .iter()
                        .filter_map(|p| p.full_combo_fx)
                        .map(|fc| fc.left(ctx.now))
                        .fold(OUTRO, f64::max);
                    self.state = State::Ending { at: ctx.now + left };
                }
            }
            State::Ending { at } if ctx.now >= at => {
                ctx.audio.stop();
                self.end_signals(true);
                return self.results(ctx);
            }
            _ => {}
        }
        Next::Stay
    }

    /// The song waits for a button.
    pub fn paused(&self) -> bool {
        matches!(self.state, State::Paused)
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
                    self.pick_from_now();
                    self.paused_at = ctx.now;
                    self.state = State::Paused;
                }
                Next::Stay
            }
            FlowCommand::Unpause => {
                // A pad still works out of focus: stay paused until the
                // window is back.
                if matches!(self.state, State::Paused) && !ctx.unfocused {
                    if let Some(req) = self.practice_picked() {
                        return Next::Practice(req);
                    }
                    if self.speed_ready(ctx) {
                        self.resume(ctx);
                    }
                }
                Next::Stay
            }
            FlowCommand::PlaySong | FlowCommand::Back | FlowCommand::OpenMenu => Next::Stay,
        }
    }

    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        ctx.audio.stop();
        self.busiest.hide(ctx);
        self.left_early(ctx);
        // Left mid-song (exit, quit): the song ends uncleared.
        self.end_signals(false);
        self.send_signals(ctx);
        if let Some(t) = self.bg.take() {
            renderer.free_texture(t);
        }
        if let Some(v) = self.video.take() {
            v.stop(renderer);
        }
        if let Some(j) = self.judge_sheet.take() {
            renderer.free_texture(j.texture);
        }
        if let Some((t, _)) = self.banner.take() {
            renderer.free_texture(t);
        }
    }

    /// Lights while playing: arrows whose notes reach the receptors within
    /// `lights.ahead_ms` (and held holds), the marquee lamp of each lit
    /// direction (UL Left, LL Down, UR Up, LR Right), the bass on each
    /// downbeat, and Start blinking while paused.
    pub fn lights(&self, ctx: &Ctx) -> stepcraft_lights::LightState {
        use stepcraft_chart::NoteKind;
        use stepcraft_lights::{cabinet, LightState};
        let mut s = LightState::OFF;
        let paused = matches!(self.state, State::Paused);
        if paused {
            let on = (ctx.now * 2.0).fract() < 0.5;
            for fi in 0..self.players.len() {
                for side in 0..(self.columns / 4).max(1) {
                    if let Some(pad) = crate::lights::pad_of(self.mode, fi as u8 + 1, side) {
                        s.pads[pad][stepcraft_lights::button::START] = on;
                    }
                }
            }
            return s;
        }
        if !matches!(self.state, State::Playing) {
            return s;
        }
        let ahead = f64::from(ctx.store.machine().lights.ahead_ms) / 1000.0;
        let now = self.song_time;
        for (fi, pl) in self.players.iter().enumerate() {
            let next = pl.notes.partition_point(|n| n.time < now);
            // Holds being held started earlier: look back a little way.
            let held = pl.notes[next.saturating_sub(64)..next]
                .iter()
                .filter(|n| matches!(n.kind, NoteKind::Hold | NoteKind::Roll) && n.end_time >= now);
            let coming = pl.notes[next..]
                .iter()
                .take_while(|n| n.time <= now + ahead)
                .filter(|n| !matches!(n.kind, NoteKind::Mine | NoteKind::Fake));
            for n in held.chain(coming).filter(|n| !self.is_replayed(pl, n)) {
                let Some(pad) = crate::lights::pad_of(self.mode, fi as u8 + 1, n.column / 4) else {
                    continue;
                };
                let b = usize::from(n.column % 4);
                s.pads[pad][b] = true;
                s.cabinet[[
                    cabinet::MARQUEE_UL,
                    cabinet::MARQUEE_LL,
                    cabinet::MARQUEE_UR,
                    cabinet::MARQUEE_LR,
                ][b]] = true;
            }
        }
        if let Some(p1) = self.players.first() {
            let beat = p1.timing.beat_at_time(now);
            let bass = beat >= 0.0 && beat.fract() < 0.2;
            s.cabinet[cabinet::BASS_L] = bass;
            s.cabinet[cabinet::BASS_R] = bass;
        }
        s
    }

    // ---- drawing --------------------------------------------------------------------

    /// The background's look now (low-life warning and combo-break drain).
    fn bg_look(&self, now: f64) -> BgLook {
        let (s, at) = self.drain;
        let t = now - at;
        let (burst, bat) = self.burst;
        let b = burst.at(now - bat);
        bg_look(self.danger, s * drain_envelope(t), t as f32, b, burst.zoom)
    }

    /// The song runs (not loading, paused or over).
    pub fn moving(&self) -> bool {
        matches!(self.state, State::Playing)
    }

    pub fn plays_video(&self) -> bool {
        self.video.is_some()
    }

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = ctx.fonts;
        let hud = &self.hud;
        let settings = ctx.store.settings();
        let draw_time = self.song_time - self.visual_offset;
        let p1_beat = self
            .players
            .first()
            .map_or(0.0, |p| p.timing.beat_at_time(draw_time));
        let video = self.video.as_ref().and_then(|v| v.texture());
        match (video.or(self.bg), ctx.visualizer.texture(ctx.now)) {
            // Clips with `--background none`: plain black.
            _ if ctx.args.no_background => {}
            // Brightness is already baked in by the tone map.
            (Some(t), _) => frame.background(t, 1.0),
            (None, Some((tex, size))) => {
                // Near a fail the visualizer turns red and brighter; a
                // combo break drains it grey for a moment.
                let look = self.bg_look(ctx.now);
                theme::backdrop(frame);
                let mut tone = visualizer::projectm_tone(self.bg_brightness * look.gain);
                tone.saturation *= look.saturation * (1.0 - 0.9 * self.rewind_grey());
                tone.red = look.red;
                frame.begin_tone_layer(tone);
                visualizer::draw_frame(frame, tex, size, 1.0);
                frame.end_tone_layer_with(look.tint, look.zoom);
                danger_glow(frame, look.glow);
                gold_glow(frame, look.gold);
            }
            (None, None) => stand_in(frame, p1_beat, self.bg_brightness, &self.bg_look(ctx.now)),
        }
        if self.in_setup() {
            self.draw_setup(ctx, frame);
            return;
        }
        self.draw_rewind_veil(frame);
        let mut views = self.views.borrow_mut();
        let accuracy = settings.video.accuracy_position;
        // Milestones light up everything but the lanes: all the light goes
        // down first, then every player's lanes darken over it (the
        // background is shared, and light reaches the neighbours' lanes).
        let (burst, burst_at) = self.burst;
        let mut light = burst.at(ctx.now - burst_at);
        for (fi, pl) in self.players.iter().enumerate() {
            light = light.max(self.draw_combo_burst(ctx.now, frame, fi, pl));
        }
        for (fi, pl) in self.players.iter().enumerate() {
            let scroll = Scroll {
                speed: pl.speed,
                receptor_y: hud.receptor_y,
                px_per_beat: hud.lane,
                bottom: H + hud.lane,
                top: -hud.lane,
            };
            let beat = pl.timing.beat_at_time(draw_time);
            let pulse = if beat >= 0.0 {
                (1.0 - beat.fract() as f32).powi(3)
            } else {
                0.0
            };
            let x0 = hud.x0(fi);
            // Lane dim behind the arrows (12 px past each side); Cover
            // blacks the background out behind this player's field.
            let dim = if pl.mods.hide.contains(&Hide::Cover) {
                1.0
            } else {
                burst_lane_dim(f32::from(pl.mods.lane_dim) / 100.0, light)
            };
            if dim > 0.0 {
                frame.rect(
                    Rect::new(x0 - 12.0, 0.0, hud.field_w() + 24.0, H),
                    Color::rgba(0.0, 0.0, 0.0, dim),
                );
            }
            let grey = self.rewind_grey();
            if grey > 0.0 {
                frame.rect(
                    Rect::new(x0 - 12.0, 0.0, hud.field_w() + 24.0, H),
                    rewind::GREY.with_alpha(0.35 * grey),
                );
            }
            // A lost combo dims the lanes a moment more.
            if let Some((_, at)) = pl.broke.filter(|_| !pl.mods.hide.contains(&Hide::Blind)) {
                let k = ((ctx.now - at) / 0.35) as f32;
                if (0.0..1.0).contains(&k) {
                    frame.rect(
                        Rect::new(x0 - 12.0, 0.0, hud.field_w() + 24.0, H),
                        Color::BLACK.with_alpha(0.45 * (1.0 - k)),
                    );
                }
            }
            self.draw_life(frame, fi, pl);
            let mut lanes = pl.lanes.clone();
            let mut paths = self.paths.borrow_mut();
            let mut fx = pl.fx.borrow_mut();
            if fx.active() {
                fx.set_clock(draw_time as f32, beat as f32);
                let geom = hud.geom(fi);
                let cam = geom.camera(&mut fx);
                notes::place_lanes(
                    &fx,
                    &cam,
                    hud.receptor_y,
                    pl.mods.hide.contains(&Hide::Dark),
                    &mut lanes,
                );
                notes::visible_notes_fx(
                    &pl.notes,
                    &pl.session.judge,
                    &pl.timing,
                    draw_time,
                    pl.speed,
                    &fx,
                    &cam,
                    &lanes,
                    self.rewind,
                    &mut views,
                    &mut paths,
                );
            } else {
                paths.clear();
                if pl.mods.hide.contains(&Hide::Dark) {
                    for l in &mut lanes {
                        l.alpha = 0.0;
                    }
                }
                notes::visible_notes(
                    &pl.notes,
                    &pl.session.judge,
                    &pl.timing,
                    draw_time,
                    &scroll,
                    self.rewind,
                    &mut views,
                );
            }
            // Hold explosions where a hold or roll is being held.
            // On the way back to a pause only with a foot on it.
            for v in views.iter() {
                if v.hold_state == HoldState::Held
                    && (self.rewind.is_none() || pl.session.judge.is_held(v.column))
                {
                    if let Some(l) = lanes.get_mut(usize::from(v.column)) {
                        l.holding = true;
                    }
                }
            }
            frame.notefield(&NotefieldView {
                lanes: &lanes,
                receptor_y: hud.receptor_y,
                note_size: hud.lane,
                notes: &views,
                beat_pulse: pulse,
                beat: beat as f32,
                alpha: 1.0,
                skin: ctx.skins.resolve(&self.skin_name(ctx, fi)),
                accent: player_color(fi + 1),
                hold_path: &paths,
            });
            drop((paths, fx));
            self.draw_field_hud(ctx, frame, fi, pl, accuracy);
        }
        if hud.solo_panel {
            if let Some(pl) = self.players.first() {
                self.draw_solo_panel(ctx, frame, pl);
            }
        } else if hud.versus {
            self.draw_versus(ctx, frame);
        }
        self.draw_progress(ctx, frame);
        if self.autoplay && !autoplay::counts_as_player() {
            // Inside the progress bar, right end.
            ui::outlined(
                frame,
                f.heavy,
                "AUTOPLAY",
                W - 16.0,
                BAR * 0.5,
                16.0,
                3.0,
                pal().text,
                2.0,
                None,
                Align::Right,
            );
        }

        match self.state {
            State::Loading(_) => {
                warm_hud_text(frame, f.heavy, hud.big, &ctx.store.settings().video);
                full_combo::warm(frame, f.heavy, hud.big);
                if hud.solo_panel {
                    panel::warm(frame, f.heavy);
                }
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
            State::Paused => self.draw_pause(ctx, frame, self.flow_screen()),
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
                    self.draw_pause(ctx, frame, FlowScreen::Playing);
                } else {
                    // Back held mid-song: shown after a moment, so a stray
                    // tap doesn't flash it.
                    let p = self.flow.back_exit_progress(FlowScreen::Playing, ctx.now);
                    if p >= 0.08 {
                        ui::hold_bar(frame, &ctx.fonts, p, "KEEP HOLDING TO EXIT SONG");
                    }
                }
            }
        }
    }

    /// The pause card (also shown while Start is held to leave a song).
    fn draw_pause(&self, ctx: &Ctx, frame: &mut Frame<'_>, screen: FlowScreen) {
        let f = &ctx.fonts;
        // Paused for want of steps: Back is held to exit, not Start.
        let idle = screen == FlowScreen::Idle;
        let p = if idle {
            self.flow.back_exit_progress(screen, ctx.now)
        } else {
            self.flow.hold_progress(screen, ctx.now)
        };
        let paused = idle || screen == FlowScreen::Paused;
        let key = if idle { "BACK" } else { "START" };
        frame.rect(Rect::new(0.0, 0.0, W, H), Color::rgba(0.0, 0.0, 0.0, 0.6));
        // Room for the small logo above the title.
        let logo_h = if ctx.logo.is_some() {
            ui::BRAND_LOGO_H
        } else {
            0.0
        };
        let logo_room = if logo_h > 0.0 { logo_h + 20.0 } else { 0.0 };
        // The rows (difficulty, speed and so on), except on the card for nobody stepping
        // (any arrow continues there).
        let rows = if screen == FlowScreen::Paused {
            self.pause_rows_height()
        } else {
            0.0
        };
        let change = rows > 0.0 && self.picks_change_anything();
        let (pw, ph) = (
            self.pause_width(),
            logo_room + rows + if paused { 352.0 } else { 300.0 },
        );
        let r = Rect::new((W - pw) * 0.5, (H - ph) * 0.5, pw, ph);
        if screen == FlowScreen::Paused {
            self.draw_busiest(ctx, frame, r);
        }
        ui::glow(frame, r, 18.0, [-6.0, 6.0], 18.0, pal().accent, 0.45);
        ui::glow(frame, r, 18.0, [6.0, -6.0], 18.0, pal().highlight_end, 0.35);
        frame.round_rect(r, 18.0, Color::rgba(0.0, 0.0, 0.0, 0.85));
        let cx = W * 0.5;
        let mut y = r.y + 44.0;
        if logo_h > 0.0 {
            ui::brand_logo(
                frame,
                ctx.logo,
                cx,
                y + logo_h * 0.5 - 8.0,
                logo_h,
                Align::Center,
                1.0,
            );
            y += logo_room;
        }
        let title = if !paused { "EXIT SONG?" } else { "PAUSED" };
        ui::spaced(
            frame,
            f.heavy,
            title,
            cx,
            y + 36.0,
            64.0,
            6.0,
            pal().text,
            Align::Center,
        );
        y += 77.0 + 18.0;
        if rows > 0.0 {
            self.draw_pause_rows(ctx, frame, r.x + 48.0, y, pw - 96.0);
            y += rows;
        }
        let line = |frame: &mut Frame<'_>, y: f32, pre: &str, post: &str| {
            let (px, kw) = (24.0, frame.measure_text(f.bold, key, 24.0)[0] + 20.0);
            let pre_w = frame.measure_text(f.semi, pre, px)[0];
            let post_w = frame.measure_text(f.semi, post, px)[0];
            let total = pre_w + 6.0 + kw + 6.0 + post_w;
            let mut x = cx - total * 0.5;
            let cy = y + 14.0;
            ui::label(frame, f.semi, pre, x, cy, px, pal().text, Align::Left);
            x += pre_w + 6.0;
            frame.round_rect(Rect::new(x, cy - 16.0, kw, 32.0), 8.0, pal().accent);
            ui::label(
                frame,
                f.bold,
                key,
                x + kw * 0.5,
                cy,
                px,
                pal().text,
                Align::Center,
            );
            x += kw + 6.0;
            ui::label(frame, f.semi, post, x, cy, px, pal().text, Align::Left);
        };
        if paused && !idle {
            let post = if self.practice_picked().is_some() {
                "to practice this part"
            } else if !change {
                "to resume"
            } else {
                "to change and resume"
            };
            line(frame, y, "Tap", post);
            y += 29.0 + 18.0;
        }
        line(frame, y, "Hold", "to exit song");
        y += 29.0 + 18.0;
        if idle {
            ui::label(
                frame,
                f.semi,
                "Press any other button to continue",
                cx,
                y + 14.0,
                24.0,
                pal().text,
                Align::Center,
            );
            y += 29.0 + 18.0;
        }
        let bar = Rect::new(r.x + 48.0, y, pw - 96.0, 10.0);
        frame.round_rect(bar, 5.0, pal().text.with_alpha(0.12));
        gradient_fill(
            frame,
            Rect::new(bar.x, bar.y, bar.w * p.clamp(0.0, 1.0), bar.h),
            &[(0.0, pal().accent), (1.0, pal().highlight_end)],
            bar.w,
        );
        y += 10.0 + 18.0;
        let g = &ctx.store.settings().gameplay;
        let total = f64::from(if idle {
            g.hold_back_exit_ms
        } else {
            g.hold_start_exit_ms
        }) / 1000.0;
        let held = format!(
            "Holding\u{2026} {:.1} of {total:.0} s",
            f64::from(p) * total
        );
        let unsaved = self.unsaved_line();
        let msg = if p > 0.0 {
            held.as_str()
        } else if idle {
            "Nobody stepped for 10 seconds"
        } else if self.tempo.waiting() {
            "Changing the song's speed\u{2026}"
        } else if rows > 0.0 && self.picks_unsave() {
            unsaved.as_str()
        } else if paused {
            "Back also exits"
        } else {
            "Or hold Back to exit"
        };
        ui::label(
            frame,
            f.semi,
            msg,
            cx,
            y + 10.0,
            16.0,
            pal().text,
            Align::Center,
        );
        ui::gradient_border(frame, r, 18.0, 3.0, &ui::ring_hot());
    }

    /// The full-width progress bar flush with the top edge, with the time
    /// left centred over it.
    fn draw_progress(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        frame.rect(Rect::new(0.0, 0.0, W, BAR), Color::rgba(0.0, 0.0, 0.0, 0.6));
        let end = self.last_time.max(0.001);
        // Real time left (song seconds go by faster at a music rate).
        let (p, left) = self.pass_progress().unwrap_or_else(|| {
            let left = (self.last_time - self.song_time.max(0.0)).max(0.0);
            let p = (self.song_time / end).clamp(0.0, 1.0) as f32;
            (p, left / self.music_rate)
        });
        let stops = [
            (0.0, pal().accent),
            (0.6, pal().highlight_mid),
            (1.0, pal().highlight_end),
        ];
        gradient_fill(frame, Rect::new(0.0, 0.0, W * p, BAR), &stops, W);
        self.draw_practice_tag(ctx, frame, BAR * 0.5);
        let left = left.ceil() as u64;
        let text = format!("{}:{:02}", left / 60, left % 60);
        ui::outlined(
            frame,
            f.heavy,
            &text,
            W * 0.5,
            BAR * 0.5,
            34.0,
            0.0,
            pal().text,
            3.0,
            None,
            Align::Center,
        );
        // 1P and 2P have the BPM in their panels. The other layouts have
        // none, so a song off normal speed says so here, once for everyone.
        if !self.hud.solo_panel && !self.hud.versus && !crate::speed::is_normal(self.music_rate) {
            let text = format!(
                "{} SPEED \u{b7} {} BPM",
                crate::speed::label(self.music_rate),
                self.meta.bpm_label_at(self.music_rate)
            );
            ui::outlined(
                frame,
                f.xbold,
                &text,
                W * 0.5 + 64.0,
                BAR * 0.5,
                18.0,
                1.0,
                pal().text,
                2.5,
                None,
                Align::Left,
            );
        }
    }

    /// Vertical life bar beside a field (outside edge in 2P, left otherwise).
    fn draw_life(&self, frame: &mut Frame<'_>, fi: usize, pl: &Player) {
        let hud = &self.hud;
        let s = &pl.session;
        let pc = player_color(fi + 1);
        let x = hud.life_x(fi);
        let r = Rect::new(x, hud.rec_top(), hud.life_w, H - 40.0 - hud.rec_top());
        let life = s.life.life().clamp(0.0, 1.0) as f32;
        let (c1, c2) = if s.life.is_failed() && pl.dropped_to.is_none() {
            (pal().life_failed, pal().life_failed)
        } else {
            (pc, pc.lerp(Color::WHITE, 0.35))
        };
        frame.round_rect(r, 6.0, Color::rgba(0.0, 0.0, 0.0, 0.8));
        let fill_h = r.h * life;
        if fill_h > 0.5 {
            let fr = Rect::new(r.x, r.y + r.h - fill_h, r.w, fill_h);
            ui::glow(frame, fr, 6.0, [0.0, 0.0], 12.0, pc, 0.35);
            // Bottom (player colour) to top (lighter): rounded ends in the end
            // colours, square slices between.
            frame.round_rect(Rect::new(fr.x, fr.y, fr.w, fr.h.min(12.0)), 6.0, c2);
            frame.round_rect(
                Rect::new(fr.x, fr.y + fr.h - fr.h.min(12.0), fr.w, fr.h.min(12.0)),
                6.0,
                c1,
            );
            let inner = Rect::new(fr.x, fr.y + 6.0, fr.w, (fr.h - 12.0).max(0.0));
            let n = (inner.h / 12.0).ceil().max(1.0) as usize;
            for k in 0..n {
                let a = (k as f32 + 0.5) / n as f32;
                let h = inner.h / n as f32;
                let y0 = inner.y + inner.h - (k + 1) as f32 * h;
                frame.rect(Rect::new(inner.x, y0, inner.w, h + 0.5), c1.lerp(c2, a));
            }
            // Segment ticks: 3 px dark lines every 21 px, from the bottom.
            let mut y = r.y + r.h - 18.0;
            while y > fr.y {
                frame.rect(
                    Rect::new(r.x, y - 3.0, r.w, 3.0),
                    Color::rgba(0.0, 0.0, 0.0, 0.55),
                );
                y -= 21.0;
            }
        }
        ui::gradient_border(frame, r, 6.0, 1.5, &ui::ring_quiet());
    }

    /// The big FAILED / SLOWING DOWN band is on this player's field.
    fn fail_band(&self, pl: &Player) -> bool {
        let fresh = |at: f64| (0.0..DROP_BAND).contains(&(self.song_time - at));
        matches!(pl.fail_note, Some((FailNote::Dropped { .. }, at)) if fresh(at))
            || matches!(pl.speed_note, Some(SpeedNote { slowed: true, at, .. }) if fresh(at))
    }

    /// Accuracy %, judgment, combo, OK/NG and (multiplayer) the bottom bar.
    /// The "Drop level" notices on a player's field: a big FAILED band for
    /// a moment after the switch, then a small pill under the accuracy.
    fn draw_fail_note(&self, ctx: &Ctx, frame: &mut Frame<'_>, fi: usize, pl: &Player) {
        let f = &ctx.fonts;
        let hud = &self.hud;
        let cx = hud.centers[fi];
        let fw = hud.lane * f32::from(hud.columns) + 24.0;
        let fresh = |at: f64| (0.0..DROP_BAND).contains(&(self.song_time - at));
        let band = match (pl.fail_note, pl.speed_note) {
            (Some((FailNote::Dropped { from, to }, at)), _) if fresh(at) => Some((
                "FAILED",
                format!("LEVEL {from} \u{2192} {to} \u{b7} KEEP GOING"),
                pal().judgment_miss,
                at,
            )),
            (
                _,
                Some(SpeedNote {
                    to,
                    slowed: true,
                    at,
                }),
            ) if fresh(at) => Some((
                "SLOWING DOWN",
                format!("SONG SPEED {} \u{b7} KEEP GOING", crate::speed::label(to)),
                pal().accent,
                at,
            )),
            _ => None,
        };
        if let Some((head, line, red, at)) = band {
            let age = self.song_time - at;
            let a = ((DROP_BAND - age) / 0.3).clamp(0.0, 1.0) as f32;
            let band = Rect::new(cx - fw * 0.5, 300.0, fw, 150.0);
            frame.rect(band, Color::rgba(0.0, 0.0, 0.0, 0.78 * a));
            frame.rect(Rect::new(band.x, band.y, band.w, 4.0), red.with_alpha(a));
            frame.rect(
                Rect::new(band.x, band.y + band.h - 4.0, band.w, 4.0),
                red.with_alpha(a),
            );
            let px = if hud.big { 72.0 } else { 54.0 };
            let spacing = 6.0;
            let px = versus::shrink(
                frame,
                f.heavy,
                head,
                px,
                fw - 24.0 - spacing * head.len() as f32,
            );
            ui::outlined(
                frame,
                f.heavy,
                head,
                cx,
                band.y + 58.0,
                px,
                spacing,
                red.with_alpha(a),
                4.0,
                None,
                Align::Center,
            );
            ui::spaced(
                frame,
                f.xbold,
                &line,
                cx,
                band.y + 116.0,
                if hud.big { 22.0 } else { 17.0 },
                2.0,
                pal().text.with_alpha(a),
                Align::Center,
            );
            return;
        }
        // The speed only when there is nothing about this player to say (a
        // plain FAILED is drawn with the pace).
        let (note, red) = match (pl.fail_note, pl.speed_note) {
            (Some((n @ FailNote::Changed { .. }, _)), _) => (Some(n), pal().accent),
            (Some((n, _)), _) => (Some(n), pal().judgment_miss),
            (None, Some(_)) if !pl.session.life.is_failed() => (None, pal().accent),
            _ => return,
        };
        let text = match note {
            Some(FailNote::Dropped { from, to }) => format!("FAILED LV {from} \u{b7} NOW {to}"),
            Some(FailNote::KeepGoing { near_end: true }) => {
                "FAILED \u{b7} NEAR THE END \u{b7} KEEP GOING".into()
            }
            Some(FailNote::KeepGoing { near_end: false }) => "FAILED \u{b7} KEEP GOING".into(),
            Some(FailNote::Changed { from, to }) => {
                format!("LEVEL {from} \u{2192} {to} \u{b7} NOT SAVED")
            }
            None => format!("SONG SPEED {}", crate::speed::label(self.music_rate)),
        };
        let px = if hud.big { 15.0 } else { 13.0 };
        let w = (ui::spaced_width(frame, f.xbold, &text, px, 1.5) + 28.0).min(fw);
        let y = if hud.big { 100.0 } else { 84.0 };
        let r = Rect::new(cx - w * 0.5, y, w, px + 16.0);
        frame.round_rect(r, r.h * 0.5, Color::rgba(0.0, 0.0, 0.0, 0.75));
        frame.round_border(r, r.h * 0.5, 2.0, red);
        ui::spaced(
            frame,
            f.xbold,
            &text,
            cx,
            r.y + r.h * 0.5,
            px,
            1.5,
            red,
            Align::Center,
        );
    }

    /// `offset` song seconds off, as FAST / SLOW shows it.
    fn off_beat(&self, pl: &Player, offset: f64) -> fastslow::Off {
        let w = pl.session.judge.windows();
        fastslow::Off {
            ms: (offset * 1000.0 / self.music_rate) as f32,
            edge_ms: ((w.marvelous + w.add) * 1000.0 / self.music_rate) as f32,
        }
    }

    fn draw_field_hud(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        fi: usize,
        pl: &Player,
        accuracy: AccuracyPosition,
    ) {
        let f = &ctx.fonts;
        let hud = &self.hud;
        let s = &pl.session;
        let pc = player_color(fi + 1);
        let cx = hud.centers[fi];
        let big = hud.big;
        let multi = self.players.len() > 1;

        // Pace %: where this run is heading, not the points banked so far.
        if accuracy != AccuracyPosition::Hidden {
            let px = accuracy_px(big);
            let top = match accuracy {
                AccuracyPosition::Below => {
                    H - 24.0
                        - if multi { hud.bar_h + 8.0 } else { 0.0 }
                        - if big { 70.0 } else { 54.0 }
                }
                _ => 48.0 - 6.0,
            };
            let text = super::wheel::pct(s.score.pace() * 100.0);
            ui::Neon::new(px, pal().text, pc).draw(frame, f.heavy, &text, [cx, top + px * 0.5]);
            // How far ahead of the best (or the expected result) that is. The
            // pace itself stays centred, so it doesn't jump when this appears.
            if let Some(target) = pl.pace_target.filter(|_| s.score.possible_so_far() > 0) {
                let (delta, ahead) = pace_delta(s.score.pace() * 100.0, target);
                let dpx = pace_delta_px(big);
                let x = cx
                    + frame.measure_text(f.heavy, &text, px)[0] * 0.5
                    + dpx * 0.4
                    + frame.measure_text(f.heavy, &delta, dpx)[0] * 0.5;
                let glow = if ahead {
                    pal().judgment_great
                } else {
                    pal().judgment_miss
                };
                ui::Neon::new(dpx, pal().text, glow).draw(
                    frame,
                    f.heavy,
                    &delta,
                    [x, top + px * 0.5],
                );
            }
            if s.life.is_failed() && pl.fail_note.is_none() {
                ui::outlined(
                    frame,
                    f.heavy,
                    "FAILED",
                    cx,
                    top + px * 1.25,
                    px * 0.45,
                    3.0,
                    pal().judgment_miss,
                    2.5,
                    None,
                    Align::Center,
                );
            }
        }

        self.draw_fail_note(ctx, frame, fi, pl);

        // Judgment and combo, mid-field.
        let t = self.song_time;
        let (jpx, cpx) = word_sizes(big);
        let top = 440.0;
        // On the way back to a pause the countdown is in their place.
        let hidden = pl.mods.hide.contains(&Hide::Blind);
        let blind = hidden
            || self.draw_rewind_message(ctx, frame, fi)
            || self.draw_practice_message(ctx, frame, fi);
        // A full combo's words take the judgment's place (Blind or not: the
        // steps are over).
        let celebrating = pl.full_combo_fx.filter(|fc| fc.showing(ctx.now));
        self.draw_full_combo(frame, f.heavy, cx, pl, ctx.now);
        let video = &ctx.store.settings().video;
        let show_off = pl.preset.fast_slow.unwrap_or(video.fast_slow) && !self.fail_band(pl);
        // FAST / SLOW stands between the receptors and the judgment.
        let draw_off = |frame: &mut Frame<'_>, off, grey, a| {
            let fx = pl.fx.borrow();
            let up = (0..usize::from(hud.columns)).all(|c| fx.reversed(c));
            let span = if up {
                // Past the combo, to the row at the bottom.
                [
                    hud.geom(fi).reverse_y - hud.lane * 0.5,
                    top + jpx + cpx + 26.0,
                ]
            } else {
                [hud.receptor_y + hud.lane * 0.5, top]
            };
            let look = fastslow::Look::new(video, big);
            fastslow::draw(frame, f.heavy, off, grey, cx, span, hud.lane, look, a);
        };
        if let Some(u) = pl.uncounted.filter(|_| !hidden && celebrating.is_none()) {
            // Below the words of the rewind and between practice passes.
            let low = self.rewind.is_some() || self.practice.is_some();
            let k = if big { 1.0 } else { 0.75 };
            let y = if low {
                540.0 + 180.0 * k
            } else {
                top + jpx * 0.5
            };
            // The rewind says so itself.
            let message = self.rewind.is_none();
            u.draw(frame, f.heavy, [cx, y], jpx, message, ctx.now);
            let off = u.off.zip(u.alpha(ctx.now)).filter(|_| show_off && !low);
            if let Some((off, a)) = off {
                let off = self.off_beat(pl, off);
                draw_off(frame, off, Some(uncounted::GREY), a);
            }
        }
        if let Some((j, at, late)) = pl.judgment.filter(|_| !blind && celebrating.is_none()) {
            let age = t - at;
            if (0.0..JUDGMENT_SECONDS).contains(&age) {
                // Solid, then a quick fade at the end.
                let a = ((JUDGMENT_SECONDS - age) / 0.2).clamp(0.0, 1.0) as f32;
                let pop = 1.0 + 0.12 * (1.0 - (age / 0.08).min(1.0) as f32);
                if let Some(sheet) = &self.judge_sheet {
                    sheet.draw(frame, j, late, [cx, top + jpx * 0.5], jpx * 1.5 * pop, a);
                } else {
                    let style = ui::Neon {
                        zoom: pop,
                        ..word_neon(jpx, 3.0, judgment_color(j), a)
                    };
                    let word = j.label().to_uppercase();
                    style.draw(frame, f.heavy, &word, [cx, top + jpx * 0.5]);
                }
                if let Some(off) = pl.off.filter(|_| show_off) {
                    draw_off(frame, off, None, a);
                }
            }
        }
        let combo = s.score.combo();
        if combo >= 4 && !blind {
            let ctop = top + jpx + 4.0;
            let n = combo.to_string();
            // A milestone makes the number jump out in gold.
            let e = pl.milestone.map_or(0.0, |(m, at)| {
                let (strength, seconds) = field_burst(m);
                strength * field_envelope(ctx.now - at, seconds)
            });
            let e = celebrating.map_or(e, |fc| fc.light(ctx.now).0);
            let grow = 0.7 * e;
            let ink = pal().text.lerp(GOLD, 0.75 * e);
            let light = pal().text.lerp(GOLD, e);
            let number = ui::Neon {
                color: ink,
                zoom: 1.0 + grow,
                ..word_neon(cpx, 0.0, light, 1.0)
            };
            // It grows downwards, clear of the judgment word above.
            number.draw(frame, f.heavy, &n, [cx, ctop + cpx * (0.5 + 0.36 * grow)]);
            let label = ui::Neon {
                color: ink,
                zoom: 1.0 + 0.5 * e,
                ..word_neon(18.0, 4.0, light, 1.0)
            };
            label.draw(
                frame,
                f.heavy,
                "COMBO",
                [cx, ctop + cpx * (1.0 + 0.72 * grow) + 4.0 + 9.0],
            );
        }
        if let Some((lost, at)) = pl.broke.filter(|_| !blind) {
            let k = ((ctx.now - at) / BREAK_SECONDS) as f32;
            if (0.0..1.0).contains(&k) {
                let c = [cx, top + jpx + 4.0 + cpx * 0.5];
                fallen_number(frame, f.heavy, lost, c, cpx, k);
            }
        }
        if let Some((ok, at)) = pl.hold.filter(|_| !blind && celebrating.is_none()) {
            if (0.0..0.5).contains(&(t - at)) {
                let (txt, col) = if ok {
                    ("OK", pal().hold_ok)
                } else {
                    ("NG", pal().hold_ng)
                };
                word_neon(34.0, 2.0, col, 1.0).draw(frame, f.heavy, txt, [cx, top - 34.0]);
            }
        }

        if hud.versus {
            self.draw_versus_bar(ctx, frame, fi, pl);
        } else if multi {
            self.draw_bottom_bar(ctx, frame, fi, pl);
        }
    }

    /// A combo milestone (hidden by Blind) or a full combo around this
    /// player's field: gold light down both
    /// sides, rings and sparks bursting out past them. Drawn before the lanes
    /// darken ([`burst_lane_dim`]), so the arrows stay on black. Returns how
    /// strong it is now (0-1).
    fn draw_combo_burst(&self, now: f64, frame: &mut Frame<'_>, fi: usize, pl: &Player) -> f32 {
        let hud = &self.hud;
        let (x0, w, cx) = (hud.x0(fi), hud.field_w(), hud.centers[fi]);
        // Strength now, how far through, rings and sparks.
        let (e, k, rings, sparks) = if let Some(fc) = pl.full_combo_fx {
            let (e, k) = fc.light(now);
            (e, k, 4, 48)
        } else if let Some((m, at)) = pl
            .milestone
            .filter(|_| !pl.mods.hide.contains(&Hide::Blind))
        {
            let (strength, seconds) = field_burst(m);
            let t = now - at;
            let e = strength * field_envelope(t, seconds);
            let (rings, sparks) = if m < 100 { (1, 14) } else { (3, 32) };
            (e, (t / seconds) as f32, rings, sparks)
        } else {
            return 0.0;
        };
        if e <= 0.001 {
            return 0.0;
        }
        let additive = stepcraft_render::Blend::Additive;
        // Just outside the 12 px the lane dim reaches past the field.
        let blur = if hud.big { 56.0 } else { 36.0 };
        for x in [x0 - 20.0, x0 + w + 12.0] {
            let beam = Rect::new(x, 0.0, 8.0, H);
            frame.soft_rect(beam, 4.0, blur, GOLD.with_alpha(0.75 * e));
            frame.rect(beam, Color::rgb(1.0, 0.9, 0.6).with_alpha(0.9 * e));
        }
        let (jpx, cpx) = word_sizes(hud.big);
        let c = [cx, 440.0 + jpx + 4.0 + cpx * 0.5];
        let out = 1.0 - (1.0 - k) * (1.0 - k);
        for i in 0..rings {
            let r = w * (0.5 + (0.6 - 0.15 * i as f32) * out);
            ring(frame, c, r, 7.0, 1.0, GOLD.with_alpha(0.7 * e), additive);
        }
        for i in 0..sparks {
            // Golden-angle spread, three speeds: even, but not a pattern.
            let a = i as f32 * 2.399_963;
            // From the edge of the lanes outwards.
            let reach = w * (0.5 + (0.3 + 0.16 * (i % 3) as f32) * out);
            let p = [
                c[0] + a.cos() * reach,
                c[1] + a.sin() * reach + 170.0 * k * k,
            ];
            let size = 44.0 - 26.0 * k;
            frame.shape(
                stepcraft_render::Shape::Flash,
                p,
                [size, size],
                0.0,
                GOLD.with_alpha(e),
                additive,
            );
        }
        e
    }

    /// Multiplayer bottom bar: P tag, score (small) over preset · speed, level.
    fn draw_bottom_bar(&self, ctx: &Ctx, frame: &mut Frame<'_>, fi: usize, pl: &Player) {
        let f = &ctx.fonts;
        let hud = &self.hud;
        let pc = player_color(fi + 1);
        let on_pc = ui::text_on(pc, 0.5);
        let r = Rect::new(hud.x0(fi), H - 24.0 - hud.bar_h, hud.field_w(), hud.bar_h);
        let tag_w = if hud.big { 64.0 } else { 52.0 };
        // Opaque: notes scrolling up from the bottom pass behind it.
        frame.round_rect(r, 12.0, Color::rgb(0.025, 0.025, 0.035));
        side_block(frame, Rect::new(r.x, r.y, tag_w, r.h), 12.0, pc, true);
        side_block(
            frame,
            Rect::new(r.x + r.w - tag_w, r.y, tag_w, r.h),
            12.0,
            pc,
            false,
        );
        let cy = r.y + r.h * 0.5;
        ui::label(
            frame,
            f.heavy,
            &format!("P{}", fi + 1),
            r.x + tag_w * 0.5,
            cy,
            24.0,
            on_pc,
            Align::Center,
        );
        ui::label(
            frame,
            f.heavy,
            &pl.chart.meter.to_string(),
            r.x + r.w - tag_w * 0.5,
            cy,
            28.0,
            on_pc,
            Align::Center,
        );
        let spx = if hud.big { 30.0 } else { 24.0 };
        let mid = r.x + r.w * 0.5;
        let block = spx + 3.0 + 18.0;
        let top = cy - block * 0.5;
        ui::label(
            frame,
            f.xbold,
            &money(pl.session.score.percent()),
            mid,
            top + spx * 0.5,
            spx,
            pal().text,
            Align::Center,
        );
        let speed = pl.preset.speed_mod.to_string();
        let sw = frame.measure_text(f.heading, &speed, 15.0)[0];
        let room = r.w - 2.0 * tag_w - 28.0;
        let name = theme::fit_text(
            frame,
            f.semi,
            &pl.preset.name,
            15.0,
            (room - sw - 20.0).max(30.0),
        );
        let name = format!("{name} \u{b7} ");
        let nw = frame.measure_text(f.semi, &name, 15.0)[0];
        let x = mid - (nw + sw) * 0.5;
        let ly = top + spx + 3.0 + 9.0;
        ui::label(frame, f.semi, &name, x, ly, 15.0, pal().text, Align::Left);
        ui::label(frame, f.heading, &speed, x + nw, ly, 15.0, pc, Align::Left);
        ui::gradient_border(frame, r, 12.0, 1.5, &ui::ring_quiet());
    }

    fn draw_banner(&self, ctx: &Ctx, frame: &mut Frame<'_>, br: Rect) {
        let f = &ctx.fonts;
        frame.round_rect(
            br,
            12.0,
            self.meta.row_color.map_or(pal().card, theme::rgb8),
        );
        match self.banner {
            Some((t, size)) => ui::banner_sprite(frame, t, size, br, 1.0, false),
            None => {
                let t =
                    theme::fit_text(frame, f.heavy, &self.meta.summary.title, 26.0, br.w - 24.0);
                let fg = self.meta.text_color.map_or(pal().text, theme::rgb8);
                ui::label(
                    frame,
                    f.heavy,
                    &t,
                    br.x + br.w * 0.5,
                    br.y + br.h * 0.5,
                    26.0,
                    fg,
                    Align::Center,
                );
            }
        }
        ui::gradient_border(frame, br, 12.0, 1.5, &ui::ring_quiet());
    }
}

/// Where everything goes for a player count and chart width (the in-game
/// mockups: 1P with the stats panel, 2P with the shared table between the
/// fields, 3P and 4P side by side).
#[derive(Debug, Clone, PartialEq)]
struct Hud {
    columns: u8,
    /// Column spacing and arrow size.
    lane: f32,
    /// Field centres.
    centers: Vec<f32>,
    /// Receptor centre y.
    receptor_y: f32,
    /// Bottom bar height.
    bar_h: f32,
    /// 1-2 fields: the larger type.
    big: bool,
    /// 1P single: the stats panel on the right.
    solo_panel: bool,
    /// 2P single: the shared table between the fields.
    versus: bool,
    /// Life bar right of the field (2P's second player), else left.
    life_right: Vec<bool>,
    /// Gap between a field and its life bar.
    life_gap: f32,
    /// Width of a life bar.
    life_w: f32,
}

impl Hud {
    fn new(fields: usize, columns: u8) -> Hud {
        let n = fields.clamp(1, 4);
        let big = n <= 2;
        let bar_h = if big { 76.0 } else { 68.0 };
        let (lane, centers) = if columns == 4 {
            let lane = match n {
                1 | 2 => 128.0,
                3 => 112.0,
                _ => 96.0,
            };
            let c: &[f32] = match n {
                1 => &[420.0],
                2 => &[480.0, 1440.0],
                3 => &[320.0, 960.0, 1600.0],
                _ => &[240.0, 720.0, 1200.0, 1680.0],
            };
            (lane, c.to_vec())
        } else {
            // Doubles: 8 columns, centred fields.
            let l = layout_fields(W, n, usize::from(columns), 128.0, 160.0);
            (l.spacing, l.centers)
        };
        let rec_top = 48.0 + bar_h - 6.0;
        Hud {
            columns,
            lane,
            centers,
            receptor_y: rec_top + lane * 0.5,
            bar_h,
            big,
            solo_panel: n == 1 && columns == 4,
            versus: n == 2 && columns == 4,
            life_right: (0..n).map(|i| n == 2 && i == 1).collect(),
            life_gap: match (n, columns) {
                (1, 4) => 39.0,
                (2, 4) => 40.0,
                _ if big => 48.0,
                _ => 24.0,
            },
            life_w: if n <= 2 && columns == 4 { 32.0 } else { 14.0 },
        }
    }

    fn field_w(&self) -> f32 {
        self.lane * f32::from(self.columns)
    }

    fn x0(&self, fi: usize) -> f32 {
        self.centers[fi] - self.field_w() * 0.5
    }

    fn rec_top(&self) -> f32 {
        self.receptor_y - self.lane * 0.5
    }

    fn life_x(&self, fi: usize) -> f32 {
        if self.life_right.get(fi).copied().unwrap_or(false) {
            self.x0(fi) + self.field_w() + self.life_gap
        } else {
            self.x0(fi) - self.life_gap - self.life_w
        }
    }

    /// Where field `fi` sits, for the modifier effects. The reverse
    /// receptor row sits just above the bottom bar.
    fn geom(&self, fi: usize) -> notes::FieldGeom {
        notes::FieldGeom {
            center_x: self.centers[fi],
            receptor_y: self.receptor_y,
            reverse_y: H - self.bar_h - 12.0 - self.lane * 0.5,
            note_size: self.lane,
            canvas: [W, H],
        }
    }

    fn lanes(&self, fi: usize) -> Vec<LaneView> {
        let x0 = self.x0(fi);
        (0..usize::from(self.columns))
            .map(|i| {
                LaneView::new(
                    x0 + (i as f32 + 0.5) * self.lane,
                    stepcraft_render::dance_rotation(i),
                )
            })
            .collect()
    }
}

/// A StepMania judgment sprite sheet (`Name 1x6.png` / `Name 2x6.png`):
/// rows W1..W5 and Miss, a second column for late steps.
struct JudgeSheet {
    texture: stepcraft_render::TextureId,
    cols: u32,
    rows: u32,
    /// One frame's aspect (width / height).
    aspect: f32,
}

impl JudgeSheet {
    fn load(ctx: &Ctx, renderer: &mut Renderer, name: &str) -> Option<JudgeSheet> {
        let (_, path) = stepcraft_config::assets::list_judgments(ctx.store.dir())
            .into_iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))?;
        let img = match decode_file(
            &path,
            Decode::Fit {
                max_w: 4096,
                max_h: 4096,
            },
        ) {
            Ok(i) => i,
            Err(e) => {
                log::warn!("judgment sheet {}: {e:#}", path.display());
                return None;
            }
        };
        let file = path.file_name()?.to_string_lossy().into_owned();
        let h = stepcraft_render::smskin::texture_hints(&file);
        let fw = img.width as f32 / h.cols as f32;
        let fh = img.height as f32 / h.rows as f32;
        Some(JudgeSheet {
            texture: renderer.create_texture(&img),
            cols: h.cols,
            rows: h.rows,
            aspect: fw / fh.max(1.0),
        })
    }

    fn draw(&self, frame: &mut Frame<'_>, j: TapJudgment, late: bool, c: [f32; 2], h: f32, a: f32) {
        let row = match j {
            TapJudgment::Marvelous => 0,
            TapJudgment::Perfect => 1,
            TapJudgment::Great => 2,
            TapJudgment::Good => 3,
            TapJudgment::Boo => 4,
            TapJudgment::Miss => 5,
        }
        .min(self.rows - 1);
        let col = if late && self.cols > 1 { 1 } else { 0 };
        let (cw, rh) = (1.0 / self.cols as f32, 1.0 / self.rows as f32);
        let mut sp = stepcraft_render::Sprite::new(self.texture, c, [h * self.aspect, h]);
        sp.uv = stepcraft_render::UvRect {
            u0: col as f32 * cw,
            v0: row as f32 * rh,
            u1: (col + 1) as f32 * cw,
            v1: (row + 1) as f32 * rh,
        };
        sp.color = Color::WHITE.with_alpha(a);
        frame.sprite(&sp);
    }
}

/// The neon style of the mid-field words (judgments, combo, OK / NG): white
/// letters lit in `glow`. A glow close to white is turned down, or the
/// letters would lose their edge in it.
pub(super) fn word_neon(px: f32, spacing: f32, glow: Color, alpha: f32) -> ui::Neon {
    let pale = glow.r.min(glow.g).min(glow.b);
    ui::Neon {
        spacing,
        reach: 1.6,
        ..ui::Neon::new(
            px,
            pal().text.with_alpha(alpha),
            glow.with_alpha(1.0 - 0.55 * pale),
        )
    }
}

/// A circle's outline `t` thick; `part` of it (0-1), clockwise from the top.
pub(super) fn ring(
    frame: &mut Frame<'_>,
    c: [f32; 2],
    r: f32,
    t: f32,
    part: f32,
    color: Color,
    blend: stepcraft_render::Blend,
) {
    const N: usize = 72;
    let step = std::f32::consts::TAU / N as f32;
    let len = 2.0 * (r + t * 0.5) * (step * 0.5).sin();
    let n = (part.clamp(0.0, 1.0) * N as f32).round() as usize;
    for i in 0..n {
        let a = (i as f32 + 0.5) * step - std::f32::consts::FRAC_PI_2;
        frame.shape(
            stepcraft_render::Shape::White,
            [c[0] + a.cos() * r, c[1] + a.sin() * r],
            [len, t],
            a + std::f32::consts::FRAC_PI_2,
            color,
            blend,
        );
    }
}

/// A lost combo's digits coming loose: they turn grey, tumble apart and fade
/// (`k` 0-1 through it). Not red, as with the visualizer's drain.
fn fallen_number(
    frame: &mut Frame<'_>,
    font: stepcraft_render::FontId,
    lost: u32,
    c: [f32; 2],
    px: f32,
    k: f32,
) {
    let s = lost.to_string();
    let fade = 1.0 - k * k;
    let look = ui::ts(
        px,
        Color::rgb(0.66, 0.72, 0.82).with_alpha(fade),
        Align::Left,
    )
    .outline(Color::BLACK.with_alpha(0.35 * fade), 2.0);
    let mid = frame.cap_middle(font, px);
    let total = frame.measure_text(font, &s, px)[0];
    let mut x = c[0] - total * 0.5;
    for (i, ch) in s.chars().enumerate() {
        let mut buf = [0u8; 4];
        let g = &*ch.encode_utf8(&mut buf);
        let w = frame.measure_text(font, g, px)[0];
        // -1 (leftmost) .. 1 (rightmost).
        let side = (x + w * 0.5 - c[0]) / (total * 0.5);
        let turn = (0.7 * side + if i % 2 == 0 { 0.25 } else { -0.25 }) * k;
        let at = [
            x + w * 0.5 + 46.0 * side * k,
            c[1] + 150.0 * k * k - 24.0 * k,
        ];
        // Turn it about its own middle.
        let (sin, cos) = turn.sin_cos();
        let (dx, dy) = (-w * 0.5, -mid);
        let pos = [at[0] + dx * cos - dy * sin, at[1] + dx * sin + dy * cos];
        frame.text_rotated(font, g, pos, &look, turn);
        x += w;
    }
}

/// Mid-field judgment and combo sizes.
fn word_sizes(big: bool) -> (f32, f32) {
    if big {
        (52.0, 76.0)
    } else {
        (40.0, 56.0)
    }
}

/// The pace % size.
fn accuracy_px(big: bool) -> f32 {
    if big {
        60.0
    } else {
        44.0
    }
}

/// The size of the + / − beside the pace %.
fn pace_delta_px(big: bool) -> f32 {
    if big {
        32.0
    } else {
        24.0
    }
}

/// The pace against `target` (both 0-100) as shown, and whether it is level
/// or ahead.
fn pace_delta(pace: f64, target: f64) -> (String, bool) {
    // Rounded first, so a hair behind doesn't read as −0.00.
    let d = ((pace - target) * 100.0).round() / 100.0;
    let sign = if d < 0.0 { '\u{2212}' } else { '+' };
    (format!("{sign}{:.2}", d.abs()), d >= 0.0)
}

/// The letters of MARVELOUS PERFECT GREAT GOOD BOO MISS.
const JUDGMENT_LETTERS: &str = "MARVELOUSPFCTGDBI";

/// Get every letter the field HUD draws in neon ready while the song loads,
/// so the first MARVELOUS doesn't cost a frame.
fn warm_hud_text(
    frame: &mut Frame<'_>,
    font: stepcraft_render::FontId,
    big: bool,
    video: &stepcraft_config::VideoSettings,
) {
    let white = Color::WHITE;
    let (jpx, cpx) = word_sizes(big);
    ui::Neon::new(accuracy_px(big), white, white).warm(frame, font, "0123456789.%");
    ui::Neon::new(pace_delta_px(big), white, white).warm(frame, font, "0123456789.+\u{2212}");
    word_neon(jpx, 0.0, white, 1.0).warm(frame, font, JUDGMENT_LETTERS);
    word_neon(cpx, 0.0, white, 1.0).warm(frame, font, "0123456789");
    word_neon(18.0, 0.0, white, 1.0).warm(frame, font, "COMB");
    word_neon(34.0, 0.0, white, 1.0).warm(frame, font, "OKNG");
    fastslow::warm(frame, font, fastslow::Look::new(video, big));
}

/// A stable pick from `list` for `name` (the same song always gets the
/// same fallback background).
fn pick_by_name<'a, T>(list: &'a [T], name: &str) -> Option<&'a T> {
    if list.is_empty() {
        return None;
    }
    let h = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    list.get((h % list.len() as u64) as usize)
}

/// A judgment as Pacto Game Signals grades it.
fn signal_grade(j: TapJudgment) -> pgs::Grade {
    match j {
        TapJudgment::Marvelous => pgs::Grade::W1,
        TapJudgment::Perfect => pgs::Grade::W2,
        TapJudgment::Great => pgs::Grade::W3,
        TapJudgment::Good => pgs::Grade::W4,
        TapJudgment::Boo => pgs::Grade::W5,
        TapJudgment::Miss => pgs::Grade::Miss,
    }
}

/// Explosion tier of a judgment: 0 = Marvelous (W1) .. 4 = Boo (W5).
pub(super) fn judgment_tier(j: TapJudgment) -> u8 {
    match j {
        TapJudgment::Marvelous => 0,
        TapJudgment::Perfect => 1,
        TapJudgment::Great => 2,
        TapJudgment::Good => 3,
        _ => 4,
    }
}

/// The in-game score: the percent score out of 1,000,000, in steps of 10,
/// with thousands separators ("612,340").
pub(crate) fn money(percent: f64) -> String {
    let v = ((percent.clamp(0.0, 1.0) * 100_000.0).round() as u64) * 10;
    let digits = v.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// A block at one end of a rounded bar: rounded on the outer side only.
fn side_block(frame: &mut Frame<'_>, r: Rect, radius: f32, color: Color, left: bool) {
    frame.round_rect(r, radius, color);
    let sq_x = if left { r.x + radius } else { r.x };
    frame.rect(Rect::new(sq_x, r.y, r.w - radius, r.h), color);
}

/// A horizontal gradient fill; `span` is the full gradient width (so a
/// partly filled bar shows the left part of the gradient).
fn gradient_fill(frame: &mut Frame<'_>, r: Rect, stops: &[(f32, Color)], span: f32) {
    if r.w <= 0.0 {
        return;
    }
    let n = (r.w / 12.0).ceil().max(1.0) as usize;
    let sw = r.w / n as f32;
    for k in 0..n {
        let x = r.x + k as f32 * sw;
        let t = ((x + sw * 0.5 - r.x) / span.max(1.0)).clamp(0.0, 1.0);
        frame.rect(Rect::new(x, r.y, sw + 0.5, r.h), ui::gradient_at(stops, t));
    }
}

/// Starts the song's background video (`None` if it can't: no FFmpeg,
/// logged once, or a spawn failure).
fn start_video(
    source: &crate::video::VideoSource,
    play_from: f64,
    brightness: f32,
    capture: bool,
) -> Option<crate::video::VideoPlayer> {
    crate::video::VideoPlayer::start(source, play_from, brightness, capture)
        .map_err(|e| log::debug!("video background: {e:#}"))
        .ok()
}

/// Whether a song shows its background image (else the visualizer): the
/// "videos or images" setting, and on the Low tier (no visualizer there,
/// docs/SPEC.md "Backgrounds and visualizer") anything but "visualizer only".
fn shows_image(setting: SongBackground, quality: Quality) -> bool {
    match setting {
        SongBackground::VideosOrImages => true,
        SongBackground::VideosOrVisualizer => quality == Quality::Low,
        SongBackground::VisualizerOnly => false,
    }
}

/// The visualizer stand-in during songs (when projectM isn't running): the
/// dark line backdrop, breathing with the beat, through the tone layer.
fn stand_in(frame: &mut Frame<'_>, beat: f64, brightness: f32, look: &BgLook) {
    theme::backdrop(frame);
    let mut tone = visualizer::stand_in_tone(brightness * look.gain);
    tone.saturation *= look.saturation;
    tone.red = look.red;
    frame.begin_tone_layer(tone);
    let pulse = if beat >= 0.0 {
        (1.0 - beat.fract() as f32).powi(2)
    } else {
        0.0
    };
    let drift = (beat * 0.05).sin() as f32 * 40.0;
    ui::visualizer_lines(
        frame,
        [960.0 + drift, 560.0],
        1.46 * (1.0 + 0.015 * pulse),
        [900.0, 210.0],
    );
    frame.end_tone_layer_with(look.tint, look.zoom);
    danger_glow(frame, look.glow);
    gold_glow(frame, look.gold);
}

/// A gold wash added over the background (a combo milestone).
pub(super) fn gold_glow(frame: &mut Frame<'_>, strength: f32) {
    if strength <= 0.001 {
        return;
    }
    frame.shape(
        stepcraft_render::Shape::White,
        [W * 0.5, H * 0.5],
        [W, H],
        0.0,
        GOLD.with_alpha(strength),
        stepcraft_render::Blend::Additive,
    );
}

/// A red wash added over the background (the low-life warning).
fn danger_glow(frame: &mut Frame<'_>, strength: f32) {
    if strength <= 0.001 {
        return;
    }
    frame.shape(
        stepcraft_render::Shape::White,
        [W * 0.5, H * 0.5],
        [W, H],
        0.0,
        Color::rgba(1.0, 0.08, 0.05, strength),
        stepcraft_render::Blend::Additive,
    );
}

/// `--from-sample`: the song's preview point, else 40% of the way in.
fn showcase_start(meta: &SongMeta) -> f64 {
    if meta.sample_start > 1.0 && meta.sample_start < meta.length - 12.0 {
        meta.sample_start
    } else {
        meta.length * 0.4
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_judgment_letter_is_warmed() {
        for j in [
            TapJudgment::Marvelous,
            TapJudgment::Perfect,
            TapJudgment::Great,
            TapJudgment::Good,
            TapJudgment::Boo,
            TapJudgment::Miss,
        ] {
            for c in j.label().to_uppercase().chars() {
                assert!(JUDGMENT_LETTERS.contains(c), "{c}");
            }
        }
    }

    #[test]
    fn combo_milestones_at_50_100_then_every_100() {
        assert_eq!(combo_milestone(49, 50), Some(50));
        assert_eq!(combo_milestone(50, 51), None);
        assert_eq!(combo_milestone(99, 100), Some(100));
        assert_eq!(combo_milestone(150, 151), None);
        assert_eq!(combo_milestone(199, 200), Some(200));
        assert_eq!(combo_milestone(299, 302), Some(300));
        assert_eq!(combo_milestone(30, 0), None);
        let (b50, b100, b500) = (
            Burst::for_milestone(50),
            Burst::for_milestone(100),
            Burst::for_milestone(500),
        );
        assert!(b50.strength < b100.strength && b50.zoom == 0.0 && !b50.next_preset);
        assert!(b100.next_preset && b100.zoom == 1.0);
        assert_eq!(b500.strength, 1.0);
        assert_eq!(Burst::for_milestone(900), b500);
        assert!(b500.seconds > b100.seconds);
    }

    #[test]
    fn field_burst_holds_then_fades_and_100_beats_50() {
        let ((s50, d50), (s100, d100)) = (field_burst(50), field_burst(100));
        assert!(s50 < s100 && d50 < d100);
        assert_eq!(field_burst(700), (s100, d100));
        // At full strength long enough to be seen, gone at the end.
        assert_eq!(field_envelope(0.06, d100), 1.0);
        assert_eq!(field_envelope(0.3, d100), 1.0);
        assert!(field_envelope(1.2, d100) < 0.2);
        assert_eq!(field_envelope(d100, d100), 0.0);
        assert_eq!(field_envelope(-0.1, d100), 0.0);
    }

    #[test]
    fn milestones_darken_the_lanes_while_they_shine() {
        // No effect: the player's own setting, whatever it is.
        assert_eq!(burst_lane_dim(0.0, 0.0), 0.0);
        assert_eq!(burst_lane_dim(0.6, 0.0), 0.6);
        // At full light the lanes are nearly black, and still dark half way.
        assert!((burst_lane_dim(0.0, 1.0) - BURST_LANE_DIM).abs() < 1e-6);
        assert!(burst_lane_dim(0.0, 0.5) > 0.85);
        // Never lighter than the player's setting.
        assert_eq!(burst_lane_dim(1.0, 1.0), 1.0);
    }

    #[test]
    fn drain_only_past_20_and_never_red() {
        assert_eq!(drain_envelope(-0.1), 0.0);
        assert!(drain_envelope(0.04) > 0.99);
        assert_eq!(drain_envelope(DRAIN_SECONDS), 0.0);
        assert!(drain_strength(21) < drain_strength(200));
        let look = bg_look(0.0, 1.0, 0.0, 0.0, 0.0);
        assert_eq!(look.tint, Color::rgb(1.0, 1.0, 1.0));
        assert_eq!((look.red, look.glow), (0.0, 0.0));
        assert!(look.saturation < 0.2 && look.gain < 0.6 && look.zoom >= 1.0);
        let calm = bg_look(0.0, 0.0, 0.0, 0.0, 0.0);
        assert_eq!((calm.gain, calm.saturation, calm.zoom), (1.0, 1.0, 1.0));
        let gold = bg_look(0.0, 0.0, 0.0, 1.0, 1.0);
        assert!(gold.gold > 0.0 && gold.tint.b < gold.tint.g && gold.tint.g < 1.0);
    }

    use super::*;

    #[test]
    fn low_life_turns_red_before_it_turns_bright() {
        let early = bg_look(0.3, 0.0, 0.0, 0.0, 0.0);
        assert!(early.red > 0.6 && early.gain < 1.5);
        let empty = bg_look(1.0, 0.0, 0.0, 0.0, 0.0);
        assert!(empty.red == 1.0 && empty.gain > 2.0 && empty.glow > early.glow);
    }

    #[test]
    fn songs_without_audio_never_play_silently() {
        let dir = tempfile::tempdir().unwrap();
        let songs = dir.path().join("songs");
        crate::testsong::write_test_song(&songs).unwrap();
        let lib = crate::library::SongLibrary::scan(&[songs], None);
        let mut meta = lib.songs[0].clone();
        assert!(playable_music(&meta).unwrap().is_file());
        let music = meta.music.clone().unwrap();
        std::fs::remove_file(&music).unwrap();
        assert_eq!(playable_music(&meta).unwrap_err(), "song.wav is gone");
        meta.music = None;
        meta.music_name = Some("intro.opus".into());
        let why = playable_music(&meta).unwrap_err();
        assert!(
            why.contains("\"intro.opus\" isn't in the song folder"),
            "{why}"
        );
        meta.music_name = None;
        assert_eq!(
            playable_music(&meta).unwrap_err(),
            "the song folder has no audio file"
        );
    }

    #[test]
    fn background_look_is_finite_before_any_combo_break() {
        // Song start: no drain or burst yet (their times are -infinity).
        let t = (10.0 - f64::NEG_INFINITY) as f32;
        let look = bg_look(0.0, 0.0, t, 0.0, 0.0);
        assert!(look.zoom.is_finite() && (look.zoom - 1.0).abs() < 1e-6);
        assert!(look.gain.is_finite() && look.saturation.is_finite());
    }

    #[test]
    fn low_tier_shows_images_instead_of_the_visualizer() {
        use SongBackground::*;
        assert!(!shows_image(VideosOrVisualizer, Quality::High));
        assert!(shows_image(VideosOrVisualizer, Quality::Low));
        assert!(shows_image(VideosOrImages, Quality::High));
        assert!(!shows_image(VisualizerOnly, Quality::Low));
    }

    #[test]
    fn idle_counts_missed_steps_not_empty_stretches() {
        let mut w = IdleWatch::default();
        // A step every half second: 10 s of them.
        for i in 0..20 {
            w.miss(f64::from(i) * 0.5, 1.0);
            assert!(!w.is_idle(), "{i}");
        }
        w.miss(10.0, 1.0);
        assert!(w.is_idle());
        // A press starts over.
        w.reset();
        assert!(!w.is_idle());
        // A long break between two misses counts for little.
        w.miss(10.0, 1.0);
        w.miss(40.0, 1.0);
        assert!(!w.is_idle());
        // At 2x music it's still 10 real seconds.
        w.reset();
        for i in 0..=20 {
            w.miss(f64::from(i), 2.0);
            assert_eq!(w.is_idle(), i == 20);
        }
        // Several players missing the same steps don't add up.
        w.reset();
        for i in 0..=10 {
            w.miss(f64::from(i) * 0.5, 1.0);
            w.miss(f64::from(i) * 0.5, 1.0);
        }
        assert!(!w.is_idle());
    }

    #[test]
    fn money_score_formats() {
        assert_eq!(money(0.0), "0");
        assert_eq!(money(0.61234), "612,340");
        assert_eq!(money(1.0), "1,000,000");
    }

    #[test]
    fn pace_delta_shows_its_sign() {
        assert_eq!(pace_delta(95.5, 94.25), ("+1.25".into(), true));
        assert_eq!(pace_delta(90.0, 94.25), ("\u{2212}4.25".into(), false));
        assert_eq!(pace_delta(94.249, 94.25), ("+0.00".into(), true));
    }

    #[test]
    fn hud_matches_the_mockups() {
        let h = Hud::new(1, 4);
        assert_eq!((h.lane, h.centers.clone()), (128.0, vec![420.0]));
        assert!(h.solo_panel);
        assert_eq!(h.rec_top(), 118.0);
        assert_eq!(h.life_x(0), 93.0);
        let h = Hud::new(2, 4);
        // P1's life bar on the outside left, P2's on the outside right.
        assert!(h.life_x(0) < h.x0(0));
        assert_eq!(h.life_x(1), h.x0(1) + 512.0 + 40.0);
        assert_eq!((h.life_x(0), h.life_w), (152.0, 32.0));
        let h = Hud::new(3, 4);
        assert_eq!(h.lane, 112.0);
        assert_eq!(h.rec_top(), 110.0);
        assert!((0..3).all(|i| h.life_x(i) == h.x0(i) - 38.0));
        let h = Hud::new(4, 4);
        assert_eq!(h.lane, 96.0);
        assert_eq!(h.centers, vec![240.0, 720.0, 1200.0, 1680.0]);
        let d = Hud::new(2, 8);
        assert!(d.x0(0) >= 0.0 && d.x0(1) + d.field_w() <= W);
        assert!(!d.solo_panel);
    }
}
