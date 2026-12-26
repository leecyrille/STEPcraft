//! Results, built from the designer's final "Results" board (Lee approved
//! it on Dec 20).
//!
//! - Header: the banner, `RESULTS · STAGE n` (plus `SONG SPEED 85%` off
//!   1.0x) and `Artist – Title`, as wide as the player boards.
//! - One board per player, P1 on the left: P tag, profile name, speed mod,
//!   TOP SCORE (multiplayer), difficulty and level; the grade and score with
//!   NEW BEST / NEW RECORD tags; every judgment with its count and share, its
//!   row filled that far in its colour; holds and max combo.
//! - The song's timing over its life, on one time scale, drawn as in the game
//!   ([`super::gameplay::Graphs`]), greyed after a fail with a red line where
//!   it happened: 1P in a panel of its own with the combos, 2P at the bottom
//!   of each board. 3 and 4 players: just life.
//! - With 1 or 2 players, a profile panel beside each board (1P: right; 2P:
//!   outside each board): player skill (Overall / Technical / Fitness,
//!   filled in once profiles learn a rating), STEPS TODAY and the song's
//!   timing: the average offset (signed), AVG ERROR (the median distance
//!   from perfect over every hit step) and an early/late histogram. With 3
//!   or 4 players STEPS TODAY sits beside the LIFE label instead.
//! - UP NEXT: Comfy, Solid, Solid and Spicy songs for the most advanced
//!   player ([`super::upnext`]), then Browse (the song wheel), Try again,
//!   Favorite and Switch profile(s). The highlighted tile grows; its song's preview plays
//!   (a side tile replays the song just played). Left/Right move it,
//!   Up/Down change each player's level on it (Try again too), and START
//!   plays it. In multiplayer P1's START picks the song and starts a 10 s countdown in
//!   which the others choose their level and ready up with START. P1's START twice
//!   opens Modifiers for the song first, as on the wheel. The
//!   highlight starts on the profile's last choice (Solid at first). The
//!   screen waits as long as you like; Back goes to the song wheel (Switch
//!   profile is the way to the launcher).
//! - Where it isn't clear that the result went to the right side of the
//!   profile, a card asks first ([`side`]).

mod side;

use std::collections::HashSet;
use std::sync::Arc;

use stepcraft_audio::{PreviewConfig, PreviewLoad, PreviewStatus, Sound};
use stepcraft_chart::Difficulty;
use stepcraft_config::bindings::{Action, PlayMode};
use stepcraft_config::ScoreOutcome;
use stepcraft_gameplay::{ChartStyle, Grade, JudgmentCounts, TapJudgment};
use stepcraft_render::{Align, Color, Frame, Rect, Renderer, TextureId};

pub use side::SongPlayed;

use super::gameplay::ring;
use super::gameplay::{ComboRun, Graphs, PlayRequest, Plot, LIFE_SAMPLE};
use super::upnext::{self, Fit, Pick};
use super::wheel::pct;
use super::Next;
use crate::app::{Ctx, Input};
use crate::images::{decode_file, Decode, ImageLoader, Job};
use crate::library::SongMeta;
use crate::playlog::StepLog;
use crate::theme::{self, judgment_color, pal, player_color, H, W};
use crate::ui::{self, hit, Dir};
use crate::visualizer;

/// Autoplay returns to the wheel after this long.
const AUTOPLAY_RETURN: f64 = 6.0;
/// After P1 picks a song in multiplayer, the others have this long to
/// choose their level and ready up.
const PICK_COUNTDOWN: f64 = 10.0;
/// The preview decodes at most this much of a song (as on the wheel).
const PREVIEW_MAX: f64 = 300.0;
/// The highlight rests this long before its preview loads.
const PREVIEW_REST: f64 = 0.3;

/// Histogram bins: -50 ms to +50 ms in 5 ms steps.
pub const TIMING_BINS: usize = 21;
const BIN_MS: f32 = 5.0;

/// One player's timing on the song, in real milliseconds (negative =
/// early). The player's own offset, not the song's sync: a song that is off
/// shows up as everyone being early or late.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TimingStats {
    /// Steps hit (misses have no offset).
    pub hits: usize,
    /// Signed mean offset: "6 ms late".
    pub mean_ms: f32,
    /// AVG ERROR: the median distance from perfect over every hit step
    /// (Lee, Dec 20; the median keeps a few sloppy steps from dominating
    /// without leaving any out).
    pub median_abs_ms: f32,
    /// Steps per 5 ms bin from -50 to +50 ms (steps further out aren't
    /// drawn; the judgment counts show them).
    pub bins: [u32; TIMING_BINS],
}

impl TimingStats {
    pub fn new(offsets_ms: &[f32]) -> Self {
        let hits = offsets_ms.len();
        if hits == 0 {
            return TimingStats::default();
        }
        let mean_ms = offsets_ms.iter().sum::<f32>() / hits as f32;
        let mut abs: Vec<f32> = offsets_ms.iter().map(|o| o.abs()).collect();
        abs.sort_by(f32::total_cmp);
        let median_abs_ms = if hits % 2 == 1 {
            abs[hits / 2]
        } else {
            (abs[hits / 2 - 1] + abs[hits / 2]) * 0.5
        };
        let mut bins = [0; TIMING_BINS];
        let mid = (TIMING_BINS / 2) as i32;
        for o in offsets_ms {
            let b = (o / BIN_MS).round() as i32 + mid;
            if (0..TIMING_BINS as i32).contains(&b) {
                bins[b as usize] += 1;
            }
        }
        TimingStats {
            hits,
            mean_ms,
            median_abs_ms,
            bins,
        }
    }

    /// AVG ERROR with the side the average falls on (Lee, Dec 25):
    /// "21 ms late", or just "21 ms" when the average is on time.
    pub fn error_label(&self) -> String {
        let ms = self.median_abs_ms.round() as i32;
        let side = match self.mean_ms.round() as i32 {
            m if ms == 0 || m == 0 => "",
            m if m > 0 => " late",
            _ => " early",
        };
        format!("{ms} ms{side}")
    }

    /// "6 ms late", "3 ms early", "on time".
    pub fn mean_label(&self) -> String {
        let ms = self.mean_ms.round() as i32;
        match ms {
            0 => "on time".into(),
            m if m > 0 => format!("{m} ms late"),
            m => format!("{} ms early", -m),
        }
    }
}

/// What the timing, life and combo graphs are drawn from.
#[derive(Debug, Clone)]
pub struct SongLog {
    pub events: Vec<crate::playlog::StepLog>,
    pub(super) runs: Vec<ComboRun>,
    /// Song time of the last note.
    pub end: f64,
    /// Where the timing windows end, ms.
    pub edges: [f32; 6],
}

#[derive(Debug, Clone)]
pub struct PlayerResult {
    pub song: SongLog,
    pub grade: Grade,
    /// 0..=1.
    pub percent: f64,
    pub counts: JudgmentCounts,
    pub max_combo: u32,
    pub failed: bool,
    pub difficulty: Difficulty,
    pub meter: i32,
    /// "Drop level": the meter of the easier chart the song finished on.
    pub dropped_to: Option<i32>,
    /// Changed on the pause card after steps were judged: the meter finished
    /// on. Not saved.
    pub changed_to: Option<i32>,
    pub speed_mod: String,
    /// The preset (player profile) the player picked.
    pub preset: String,
    /// Life (0-1) over the song.
    pub life: Vec<f32>,
    /// New best / new record, when the score was saved.
    pub outcome: Option<ScoreOutcome>,
    /// The speed tier `outcome` is for (1X, X or ANY).
    pub tier: stepcraft_config::SpeedTier,
    /// Not saved: the player's mods changed the chart (Remove, Insert...), or
    /// they changed the level mid-song.
    pub unsaved: bool,
    /// The song speed the score counts for (the average, if it changed on
    /// the way).
    pub song_speed: f64,
    /// The song's level at that speed, when it isn't the normal one.
    pub counts_as: Option<f64>,
    /// Step timing on this song.
    pub timing: TimingStats,
    /// Arrows hit on this song.
    pub steps_song: u32,
    /// Arrows hit today, this song included (0 on autoplay).
    pub steps_today: u32,
    /// Where on the life graph (0-1) the player failed.
    pub fail_at: Option<f32>,
    /// Played as Guest: what the profile panel shows of the song instead.
    pub guest: Option<GuestSong>,
    /// The skill rating before and after this play (None when the play
    /// didn't count: autoplay, chart-changing mods).
    pub skill: Option<SkillChange>,
    /// Why the play didn't count, when it isn't the usual reason.
    pub skill_note: Option<String>,
    /// Whether the skill rating learned from the play.
    pub taught: bool,
    /// The play's id online, when it was sent to be ranked.
    pub online: Option<String>,
    /// Where the result was saved, to move it to the profile's other side.
    pub filed: stepcraft_config::Filed,
    /// To be asked whether that was the right side.
    pub ask: Option<crate::pressed::Ask>,
}

/// Where the play got its player online: their rank, and with room for it
/// how much more the next place takes.
fn online_tag(ctx: &Ctx, p: &PlayerResult, players: usize) -> Option<String> {
    use crate::online::PlayState;
    Some(match ctx.online.play_state(p.online.as_deref()?)? {
        PlayState::Sending => "ONLINE \u{b7} SENDING".into(),
        PlayState::Waiting => "ONLINE \u{b7} SENT LATER".into(),
        PlayState::Refused(_) => "ONLINE \u{b7} NOT RANKED".into(),
        PlayState::Ranked(r) => {
            let place = format!("ONLINE #{} OF {}", r.rank, r.total);
            match &r.above {
                Some((name, score)) if players <= 2 => {
                    let more = f64::from(score.saturating_sub(r.best)) / 1e4;
                    format!("{place} \u{b7} {more:.2}% TO {}", name.to_uppercase())
                }
                _ => place,
            }
        }
    })
}

/// A song a Guest played, for the profile panel.
#[derive(Debug, Clone, PartialEq)]
pub struct GuestSong {
    /// The chart's Overall, Fitness and Technical ratings as played.
    pub level: (f64, f64, f64),
    /// Accuracy (0-1) in each quarter of the song (`None`: no steps there).
    pub parts: [Option<f64>; 4],
}

/// The accuracy (0-1) in each quarter of the steps' time, `end` being the
/// last step's: a row counts as its worst arrow, holds don't count.
pub fn accuracy_in_parts(events: &[StepLog], end: f64) -> [Option<f64>; 4] {
    let mut rows: std::collections::BTreeMap<i32, (f64, f64)> = Default::default();
    for e in events {
        let points = match e.k {
            "W1" => 1.0,
            "W2" => 2.0 / 3.0,
            "W3" => 1.0 / 3.0,
            "W4" | "W5" | "Miss" => 0.0,
            _ => continue,
        };
        let row = rows.entry(e.r).or_insert((f64::from(e.t), points));
        row.1 = row.1.min(points);
    }
    let start = rows.values().next().map_or(0.0, |r| r.0);
    let long = (end - start).max(1.0);
    let mut sums = [(0.0, 0u32); 4];
    for (t, points) in rows.into_values() {
        let k = ((t - start) / long * 4.0).clamp(0.0, 3.0) as usize;
        sums[k].0 += points;
        sums[k].1 += 1;
    }
    sums.map(|(sum, n)| (n > 0).then(|| sum / f64::from(n)))
}

/// What a play did to the player's skill rating.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillChange {
    pub before: stepcraft_gameplay::skill::Skill,
    pub after: stepcraft_gameplay::skill::Skill,
    /// Far off this player's usual results: held ("someone else?").
    pub held: bool,
    /// The chart's Overall rating as played (at the music rate).
    pub level: f64,
    /// The accuracy expected of the player on this chart (0-1), under the
    /// timing it was played with.
    pub expected: f64,
    /// That timing's windows, in real time.
    pub windows: stepcraft_gameplay::TimingWindows,
    /// How this song played, per axis (Overall, Fitness, Technical): the
    /// level the accuracy speaks for.
    pub song: (f64, f64, f64),
    /// Overall after each of the last (up to) 15 plays, oldest first.
    pub history: Vec<f64>,
    /// What all of it was worked out from.
    pub played: SongPlayed,
}

impl SkillChange {
    /// Where a result sits on the VS YOUR EXPECTED bar: 0 is as expected,
    /// the segments meet at -1.5, -0.5, 0.5 and 1.5.
    ///
    /// Below the expected score that is how many levels off it was. Above it,
    /// it goes by the percent points shown on the panel, PEAK from
    /// [`peak_gain`] up and STRONG from half of that. Levels don't work there:
    /// near a player's top accuracy a better score hardly says "higher level",
    /// so 12 points over the expected score was no PEAK, and on easier charts
    /// not even a perfect score was.
    pub fn vs_expected(&self, actual: f64) -> f64 {
        // A hair more, so that exactly 10 points over is 10 points.
        let over = (actual - self.expected + 1e-9) / peak_gain(self.expected);
        if over <= 0.0 {
            let actual = crate::skill::by_ruler(actual, &self.windows);
            self.before.residual(self.level, actual).min(0.0)
        } else if over <= 0.5 {
            over
        } else {
            0.5 + (over - 0.5) * 2.0
        }
    }
}

/// How far over the expected score (0-1) a result is a PEAK: 10 points
/// (Lee, Dec 26), or half of what was left to 100% where that is less.
///
/// Checked by Claude Opus 5.6, Dec 26, 2026, against 35 of Lee's keyboard
/// plays (each judged from the ones before, the first 5 songs left out): the
/// expected score was off by 5 points on average, and 2 plays were PEAKs
/// (none before). One player's data: with a few hundred plays, look again at
/// whether the line should tighten as a profile gets more songs.
fn peak_gain(expected: f64) -> f64 {
    ((1.0 - expected) * 0.5).clamp(0.01, 0.10)
}

/// Where a result `d` off (see [`SkillChange::vs_expected`]) sits on the VS
/// YOUR EXPECTED bar: the segment (as [`expected_band`]) and how far across
/// it, 0..1. Results past the ends stop at the end.
fn expected_mark(d: f64) -> (usize, f32) {
    let band = expected_band(d);
    let across = d.clamp(-2.5, 2.5) + 2.5 - band as f64;
    (band, across.clamp(0.0, 1.0) as f32)
}

/// VS YOUR EXPECTED band (0 WEAK .. 4 PEAK) for a result `d` off.
fn expected_band(d: f64) -> usize {
    if d < -1.5 {
        0
    } else if d < -0.5 {
        1
    } else if d <= 0.5 {
        2
    } else if d < 1.5 {
        3
    } else {
        4
    }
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
    /// The speed it ended at, when that changed mid-song.
    pub ended_at_rate: Option<f64>,
}

/// The projectM visualizer behind the results (before the preset's
/// brightness): dimmer than in a song, as on the wheel, so the boards read.
const VIZ_BRIGHTNESS: f32 = 0.75;

/// Fit colours (the mockup's): Comfy cyan, Solid green, Spicy orange.
fn fit_color(f: Fit) -> Color {
    f.color()
}

/// The highlight pink of the Up Next tiles.
const PINK: Color = Color::hex(0xFF3CB4);
/// Side tiles' header text and wash.
const SIDE_TEXT: Color = Color::hex(0xC9CCF0);
const LAVENDER: Color = Color::hex(0x9EA3D8);
const TILE_BORDER: Color = Color::hex(0x5C6390);
const FAIL_RED: Color = Color::hex(0xFF4D6D);

/// What an Up Next tile does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tile {
    /// Index into `picks`.
    Song(usize),
    Wheel,
    Retry,
    /// Adds the song just played to the favourites, or takes it out.
    Favorite,
    Switch,
}

impl Tile {
    /// The name saved as the profile's last pick.
    fn key(self, picks: &[Pick]) -> &'static str {
        match self {
            Tile::Song(i) => match picks[i].fit {
                Fit::Comfy => "comfy",
                Fit::Solid => "solid",
                Fit::Spicy => "spicy",
            },
            Tile::Wheel => "wheel",
            Tile::Retry => "retry",
            Tile::Favorite => "favorite",
            Tile::Switch => "switch",
        }
    }
}

/// A recommended song as shown: its pick, the players' charts (changed with
/// Up/Down) and their levels.
struct NextSong {
    pick: Pick,
    title: String,
    artist: String,
    music: Option<std::path::PathBuf>,
    sample_start: f64,
    /// Per player: (chart index, its ratings).
    charts: Vec<(usize, Level)>,
    banner: Option<(TextureId, [u32; 2])>,
    /// The song has no banner: `banner` is its background.
    art_is_background: bool,
}

/// The highlighted tile's audio.
#[derive(Default)]
struct PreviewState {
    tile: Option<usize>,
    since: f64,
    /// Loading (quick clip, then the whole window); see [`PreviewLoad`].
    load: Option<PreviewLoad>,
    started: bool,
}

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
    /// A Nonstop run is on: one next song, played after a countdown.
    nonstop: bool,
    /// "RESULTS · STAGE n", or "CRUISE · SONG n" in a Nonstop run.
    stage_title: String,
    entered: f64,
    /// Last input (autoplay's return to the wheel runs from here).
    last_input: f64,
    banner: Option<(TextureId, [u32; 2])>,
    /// The song just played, for the Try again tile's replay.
    replay: Option<Arc<Sound>>,
    next: Vec<NextSong>,
    /// Try again, per player: (chart index, its ratings), changed with Up/Down.
    retry: Vec<(usize, Level)>,
    tiles: Vec<Tile>,
    sel: usize,
    /// Per tile, 0 (resting) to 1 (highlighted), eased.
    grow: Vec<f32>,
    /// Multiplayer: when P1 picked the highlighted song.
    picked_at: Option<f64>,
    /// P1's START on a song, waiting to see if a second one follows within
    /// `double_tap` (it opens the Modifiers screen, else the first acts).
    pending: Option<f64>,
    double_tap: f64,
    /// Multiplayer: players locked in on the highlighted song.
    ready: Vec<bool>,
    preview: PreviewState,
    loader: ImageLoader<usize>,
    /// P1's profile (preset) name: the last Up Next pick is saved under it.
    p1_name: String,
    style: ChartStyle,
    /// The song just played is a favourite (the star in the header).
    fav: bool,
    /// The star pill's rect from the last draw (mouse).
    fav_rect: std::cell::Cell<Option<Rect>>,
    /// The highlighted answer to a question about sides ([`side`]).
    ask_focus: usize,
}

/// A standard banner's shape (418x164), width over height.
const BANNER_ASPECT: f32 = 418.0 / 164.0;

impl ResultsScreen {
    pub fn new(ctx: &mut Ctx, renderer: &mut Renderer, data: ResultsData) -> Self {
        // No banner: the background stands in (cropped to the box).
        let banner_path = data
            .meta
            .banner
            .as_deref()
            .or(data.meta.background.as_deref());
        let banner = banner_path.and_then(|p| {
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
        let style = ChartStyle::for_mode(data.mode);
        let presets = ctx
            .session
            .as_ref()
            .map(|s| s.presets.clone())
            .unwrap_or_default();
        let traditional = ctx.session.as_ref().is_some_and(|s| s.traditional);
        let aims: Vec<_> = presets
            .iter()
            .map(|p| {
                let base = ctx.store.saved(p).unwrap_or_else(|| p.clone());
                let skill = crate::skill::skill_of(ctx.store.profile(), &base);
                upnext::Aim::of(p, (!traditional).then_some(&skill), 0)
            })
            .collect();
        let n = data.players.len();
        // Nonstop: the run picks the one next song.
        let seed = ctx.random();
        // The next song plays at the speed this one ended at, and is picked
        // by its ratings at that speed.
        let speed = ctx.song_speed;
        let rated = ctx.library.summaries_at(speed);
        let mut nonstop_pick = None;
        if let Some(run) = ctx.nonstop.as_mut() {
            let now = stepcraft_config::now_unix() as f64;
            let songs = || {
                let all = ctx.library.songs.iter().zip(&rated).enumerate();
                all.filter(|(_, (m, _))| m.music.is_some())
                    .map(|(i, (_, s))| (i, s))
            };
            let skip: HashSet<&str> = ctx.played.iter().map(String::as_str).collect();
            nonstop_pick = run
                .plan(songs(), style, &skip, seed, now)
                .or_else(|| run.plan(songs(), style, &HashSet::new(), seed, now));
        }
        if ctx.nonstop.is_some() && nonstop_pick.is_none() {
            log::info!("nonstop: no songs left, run over");
            ctx.nonstop = None;
        }
        let nonstop = nonstop_pick.is_some();
        let stage_title = match ctx.nonstop.as_ref().filter(|_| nonstop) {
            Some(run) => format!("{} \u{b7} SONG {}", run.title(), run.songs),
            None => format!("RESULTS \u{b7} STAGE {}", ctx.stage.max(1)),
        };
        // Recommendations need every player's range.
        let picks = if let Some(p) = nonstop_pick {
            use stepcraft_gameplay::skill::Fit as F;
            vec![Pick {
                fit: match p.fit {
                    F::Snooze | F::Comfy => Fit::Comfy,
                    F::Solid => Fit::Solid,
                    F::Spicy | F::LongShot => Fit::Spicy,
                },
                song: p.song,
                charts: p.charts,
            }]
        } else if aims.len() == n && n > 0 {
            let mut skip: HashSet<&str> = ctx.played.iter().map(String::as_str).collect();
            skip.insert(data.meta.summary.id.as_str());
            upnext::recommend(&rated, style, &aims, &skip, seed)
        } else {
            Vec::new()
        };
        let next: Vec<NextSong> = picks
            .into_iter()
            .map(|pick| {
                let m = &ctx.library.songs[pick.song];
                let charts = pick
                    .charts
                    .iter()
                    .map(|&c| (c, level_of(m, c, speed)))
                    .collect();
                NextSong {
                    title: m.summary.title.clone(),
                    artist: m.summary.artist.clone(),
                    music: m.music.clone(),
                    sample_start: m.sample_start,
                    charts,
                    banner: None,
                    art_is_background: m.banner.is_none(),
                    pick,
                }
            })
            .collect();
        let loader = ImageLoader::new(1);
        loader.set_jobs(
            next.iter()
                .enumerate()
                .rev()
                .filter_map(|(i, s)| {
                    let m = &ctx.library.songs[s.pick.song];
                    let path = m.banner.clone().or_else(|| m.background.clone())?;
                    Some(Job {
                        key: i,
                        path,
                        decode: Decode::Fit {
                            max_w: 640,
                            max_h: 240,
                        },
                    })
                })
                .collect(),
        );
        let mut tiles: Vec<Tile> = (0..next.len()).map(Tile::Song).collect();
        tiles.push(Tile::Wheel);
        if !nonstop {
            tiles.push(Tile::Retry);
        }
        if !ctx.kiosk {
            tiles.push(Tile::Favorite);
        }
        if !nonstop && ctx.has_launcher {
            tiles.push(Tile::Switch);
        }
        let p1_name = presets.first().map(|p| p.name.clone()).unwrap_or_default();
        let picks: Vec<Pick> = next.iter().map(|s| s.pick.clone()).collect();
        let last = ctx.store.profile().up_next(&p1_name).to_string();
        let sel = tiles
            .iter()
            .position(|t| t.key(&picks) == last && !nonstop)
            .or_else(|| tiles.iter().position(|t| t.key(&picks) == "solid"))
            .or_else(|| tiles.iter().position(|t| matches!(t, Tile::Song(_))))
            .unwrap_or(0);
        let mut grow = vec![0.0; tiles.len()];
        grow[sel] = 1.0;
        let fav = ctx
            .store
            .profile()
            .favorites
            .contains(&data.meta.summary.id);
        ResultsScreen {
            nonstop,
            stage_title,
            fav,
            fav_rect: std::cell::Cell::new(None),
            ask_focus: 0,
            replay: data.song.clone(),
            retry: data
                .request
                .charts
                .iter()
                .map(|&c| (c, level_of(&data.meta, c, speed)))
                .collect(),
            data,
            entered: ctx.now,
            last_input: ctx.now,
            banner,
            next,
            tiles,
            sel,
            grow,
            picked_at: None,
            pending: None,
            double_tap: f64::from(ctx.store.settings().gameplay.double_tap_ms) / 1000.0,
            ready: vec![false; n],
            preview: PreviewState::default(),
            loader,
            p1_name,
            style,
        }
    }

    /// Frees the banner textures and stops the music.
    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        ctx.audio.stop_preview(0.4);
        self.loader.set_jobs(Vec::new());
        if let Some((t, _)) = self.banner.take() {
            renderer.free_texture(t);
        }
        for s in &mut self.next {
            if let Some((t, _)) = s.banner.take() {
                renderer.free_texture(t);
            }
        }
    }

    fn players(&self) -> usize {
        self.data.players.len().max(1)
    }

    fn multi(&self) -> bool {
        self.players() > 1
    }

    fn show_next(&self) -> bool {
        !self.tiles.is_empty()
    }

    /// The highlighted song, if the highlight is on one.
    fn sel_song(&self) -> Option<usize> {
        match self.tiles.get(self.sel) {
            Some(Tile::Song(i)) => Some(*i),
            _ => None,
        }
    }

    fn move_sel(&mut self, d: isize) {
        if self.picked_at.is_some() || self.tiles.is_empty() {
            return;
        }
        let j = (self.sel as isize + d).clamp(0, self.tiles.len() as isize - 1) as usize;
        if j != self.sel {
            self.sel = j;
            // Readiness was for the old song.
            self.ready.iter_mut().for_each(|r| *r = false);
        }
    }

    /// The highlighted tile plays a song (Up Next or Try again), so it has
    /// levels to choose and, in multiplayer, players to wait for.
    fn sel_plays(&self) -> bool {
        matches!(self.tiles.get(self.sel), Some(Tile::Song(_) | Tile::Retry))
    }

    /// Player `p` (0-based) steps their level on the highlighted song.
    fn change_level(&mut self, ctx: &Ctx, p: usize, dir: isize) {
        if self.ready.get(p).copied().unwrap_or(false) {
            return;
        }
        let (m, charts) = match self.tiles.get(self.sel) {
            Some(&Tile::Song(i)) => {
                let song = &mut self.next[i];
                let Some(m) = ctx.library.songs.get(song.pick.song) else {
                    return;
                };
                (m, &mut song.charts)
            }
            Some(Tile::Retry) => (&self.data.meta, &mut self.retry),
            _ => return,
        };
        let Some(chart) = charts.get_mut(p) else {
            return;
        };
        if let Some(c) = upnext::step_chart(&m.summary.charts, self.style, chart.0, dir) {
            *chart = (c, level_of(m, c, ctx.song_speed));
        }
    }

    /// The highlighted song as a play request.
    fn song_request(&self, i: usize) -> PlayRequest {
        let s = &self.next[i];
        PlayRequest {
            song: s.pick.song,
            charts: s.charts.iter().map(|c| c.0).collect(),
        }
    }

    /// Plays the highlighted tile (P1's START, or a click on it).
    fn activate(&mut self, ctx: &mut Ctx) -> Next {
        self.pending = None;
        let Some(&tile) = self.tiles.get(self.sel) else {
            return Next::Wheel;
        };
        // Not a way on: the highlight stays, and it isn't remembered.
        if tile == Tile::Favorite {
            self.toggle_fav(ctx);
            return Next::Stay;
        }
        self.remember_pick(ctx, tile);
        match tile {
            Tile::Song(_) | Tile::Retry => {
                if self.multi() && self.picked_at.is_none() && !self.nonstop {
                    self.picked_at = Some(ctx.now);
                    self.ready[0] = true;
                    if self.ready.iter().all(|r| *r) {
                        return self.play_selected(ctx);
                    }
                    return Next::Stay;
                }
                self.play_selected(ctx)
            }
            Tile::Wheel => {
                ctx.nonstop = None;
                Next::Wheel
            }
            Tile::Favorite => Next::Stay,
            Tile::Switch => Next::Menu,
        }
    }

    /// Saves the tile as the profile's last pick (where the highlight starts
    /// next time).
    fn remember_pick(&self, ctx: &mut Ctx, tile: Tile) {
        let guest = self.data.players.first().is_some_and(|p| p.guest.is_some());
        if guest || self.p1_name.is_empty() || self.data.autoplay || self.nonstop {
            return;
        }
        let picks: Vec<Pick> = self.next.iter().map(|s| s.pick.clone()).collect();
        if let Err(e) = ctx.store.set_up_next(&self.p1_name, tile.key(&picks)) {
            log::warn!("up next pick: {e}");
        }
    }

    /// The second START of a double tap: Modifiers for the highlighted song,
    /// with the levels chosen so far. Back there goes to the song wheel, on
    /// this song.
    fn options(&mut self, ctx: &mut Ctx) -> Next {
        self.pending = None;
        if let Some(&tile) = self.tiles.get(self.sel) {
            self.remember_pick(ctx, tile);
        }
        match self.play_selected(ctx) {
            Next::Play(req) => Next::PlayerOptions(req),
            n => n,
        }
    }

    /// Starts the highlighted tile's song with the levels chosen on it.
    fn play_selected(&self, ctx: &mut Ctx) -> Next {
        match self.tiles.get(self.sel) {
            Some(&Tile::Song(i)) => self.play(ctx, i),
            Some(Tile::Retry) => Next::Play(PlayRequest {
                song: self.data.request.song,
                charts: self.retry.iter().map(|c| c.0).collect(),
            }),
            _ => Next::Stay,
        }
    }

    fn play(&self, ctx: &mut Ctx, i: usize) -> Next {
        let req = self.song_request(i);
        // The wheel comes back on this song.
        if let Some(m) = ctx.library.songs.get(req.song) {
            ctx.wheel_memory.song_id = Some(m.summary.id.clone());
            if let Some(run) = ctx.nonstop.as_mut() {
                run.start(&m.summary.id);
            }
        }
        Next::Play(req)
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], renderer: &mut Renderer) -> Next {
        // The visualizer plays to the music.
        ctx.update_visualizer(renderer);
        for (i, res) in self.loader.finished() {
            match res {
                Ok(img) => {
                    if let Some(s) = self.next.get_mut(i) {
                        let size = [img.width, img.height];
                        s.banner = Some((renderer.create_texture(&img), size));
                    }
                }
                Err(e) => log::debug!("up next banner: {e:#}"),
            }
        }
        // Ignore input for a moment so a mashed panel doesn't skip results.
        let ready = ctx.now - self.entered > 0.6;
        for i in inputs.iter().filter(|i| i.pressed) {
            self.last_input = ctx.now;
            if !ready {
                continue;
            }
            if let Some(asked) = self.asking() {
                let n = self.ask_input(ctx, asked, i);
                if !matches!(n, Next::Stay) {
                    return n;
                }
                continue;
            }
            let p = usize::from(i.player.max(1)) - 1;
            let p1 = !self.multi() || p == 0;
            // Between P1's two taps: a second START opens Modifiers, Back
            // cancels, P1's other presses wait.
            if let Some(t) = self.pending.filter(|_| p1) {
                match i.action {
                    Action::Start if i.time - t <= self.double_tap => return self.options(ctx),
                    Action::Back => self.pending = None,
                    _ => {}
                }
                continue;
            }
            match i.action {
                Action::Back if self.nonstop => {
                    log::info!("nonstop: run ended by Back");
                    ctx.nonstop = None;
                    return Next::Wheel;
                }
                Action::Back => return Next::Wheel,
                Action::Favorite if p1 => self.toggle_fav(ctx),
                Action::Left if p1 => self.move_sel(-1),
                Action::Right if p1 => self.move_sel(1),
                // As on the wheel: Up = easier, Down = harder.
                Action::Up => self.change_level(ctx, p, -1),
                Action::Down => self.change_level(ctx, p, 1),
                Action::Start if p1 && !self.show_next() => return Next::Wheel,
                Action::Start if p1 => {
                    if self.picked_at.is_none() && self.sel_plays() && self.double_tap > 0.0 {
                        self.pending = Some(i.time);
                    } else if self.picked_at.is_none() || !self.multi() {
                        let n = self.activate(ctx);
                        if !matches!(n, Next::Stay) {
                            return n;
                        }
                    }
                }
                // P2-4 lock in their level on the highlighted song.
                Action::Start if self.sel_plays() => {
                    if let Some(r) = self.ready.get_mut(p) {
                        *r = true;
                    }
                    if self.picked_at.is_some() && self.ready.iter().all(|r| *r) {
                        return self.play_selected(ctx);
                    }
                }
                _ => {}
            }
        }
        // No second tap: the first one acts.
        if self.pending.is_some_and(|t| ctx.now - t > self.double_tap) {
            let n = self.activate(ctx);
            if !matches!(n, Next::Stay) {
                return n;
            }
        }
        if ready {
            let n = match self.asking() {
                Some(p) => self.ask_mouse(ctx, p),
                None => self.update_mouse(ctx),
            };
            if !matches!(n, Next::Stay) {
                return n;
            }
        }
        // Nonstop: the next song starts when the countdown runs out (unless
        // the highlight is on the song wheel tile).
        if self.nonstop {
            if let Some(s) = self.sel_song() {
                if ctx.now - self.entered >= crate::nonstop::COUNTDOWN {
                    return self.play(ctx, s);
                }
            }
        } else if let Some(at) = self.picked_at {
            if ctx.now - at >= PICK_COUNTDOWN {
                return self.play_selected(ctx);
            }
        } else if self.data.autoplay && ctx.now - self.last_input >= AUTOPLAY_RETURN {
            return Next::Wheel;
        }
        // Ease the tiles towards the highlight (the mockup's 0.18 s).
        let k = 1.0 - (-(ctx.dt as f32) / 0.06).exp();
        for (t, g) in self.grow.iter_mut().enumerate() {
            let target = if t == self.sel { 1.0 } else { 0.0 };
            *g += (target - *g) * k;
        }
        self.update_audio(ctx);
        Next::Stay
    }

    /// Adds or removes the song just played from the favourites.
    fn toggle_fav(&mut self, ctx: &mut Ctx) {
        if ctx.kiosk {
            return;
        }
        let id = self.data.meta.summary.id.clone();
        let r = if self.fav {
            ctx.store.favorite_remove(&id)
        } else {
            ctx.store.favorite_add(&id)
        };
        match r {
            Ok(_) => {
                self.fav = !self.fav;
                log::info!("favourite {id}: {}", self.fav);
            }
            Err(e) => log::warn!("favourite {id}: {e:#}"),
        }
    }

    fn update_mouse(&mut self, ctx: &mut Ctx) -> Next {
        if ctx.pointer.take_right_click() {
            return Next::Wheel;
        }
        let Some(c) = ctx.pointer.take_click() else {
            return Next::Stay;
        };
        self.last_input = ctx.now;
        if self.fav_rect.get().is_some_and(|r| r.contains(c)) {
            self.toggle_fav(ctx);
            return Next::Stay;
        }
        let (start, back) = self.footer_buttons();
        if back.contains(c) {
            return Next::Wheel;
        }
        if start.contains(c) {
            if !self.show_next() {
                return Next::Wheel;
            }
            return self.activate(ctx);
        }
        if let Some(t) = self.tile_rects().iter().position(|r| r.contains(c)) {
            if t == self.sel {
                return self.activate(ctx);
            }
            if self.picked_at.is_none() {
                self.sel = t;
                self.ready.iter_mut().for_each(|r| *r = false);
            }
        }
        Next::Stay
    }

    /// The highlighted song's preview; a side tile replays the song just
    /// played.
    fn update_audio(&mut self, ctx: &mut Ctx) {
        let cur = Some(self.sel);
        if cur != self.preview.tile {
            if self.preview.started {
                ctx.audio.stop_preview(0.25);
            }
            self.preview = PreviewState {
                tile: cur,
                since: ctx.now,
                ..PreviewState::default()
            };
        }
        if let Some(load) = self.preview.load.as_mut() {
            if load.poll(&ctx.audio) == PreviewStatus::Done {
                self.preview.load = None;
            }
        }
        if self.preview.started || ctx.now - self.preview.since < PREVIEW_REST {
            return;
        }
        self.preview.started = true;
        let Some(i) = self.sel_song() else {
            // Side tiles: the song just played, as before Up Next existed.
            play_results_music(ctx, self.replay.clone());
            return;
        };
        let s = &self.next[i];
        let sample = s.sample_start.max(0.0);
        let window_start = if sample < PREVIEW_MAX - 30.0 {
            0.0
        } else {
            sample
        };
        if let Some(m) = &s.music {
            self.preview.load = Some(ctx.audio.start_preview(
                m,
                window_start,
                PREVIEW_MAX,
                PreviewConfig {
                    start: sample - window_start,
                    fade_in: 0.3,
                    fade_out: 1.0,
                    looping: true,
                    loop_start: Some(0.0),
                    ..PreviewConfig::default()
                },
            ));
        }
    }

    // ---- layout -------------------------------------------------------------

    fn layout(&self) -> Layout {
        let n = self.players();
        let show_next = self.show_next();
        let ana = n <= 2;
        let ana_w = if n == 1 { 520.0 } else { 350.0 };
        let gap = 24.0;
        let board_w = if ana {
            if n == 1 {
                760.0
            } else {
                ((1856.0 - 2.0 * 350.0 - 72.0) / 2.0_f32).floor()
            }
        } else {
            ((1856.0 - gap * (n as f32 - 1.0)) / n as f32)
                .floor()
                .min(640.0)
        };
        let top = 112.0;
        let bottom = if show_next { H - 344.0 } else { H - 72.0 };
        let boards_w = board_w * n as f32 + gap * (n as f32 - 1.0);
        // 1P: the song's graphs between the board and the profile panel.
        let graphs_w = if n == 1 { 528.0 } else { 0.0 };
        let total = if n == 1 {
            boards_w + gap + graphs_w + gap + ana_w
        } else if ana {
            boards_w + (ana_w + gap) * n as f32
        } else {
            boards_w
        };
        let x0 = (W - total) * 0.5;
        let mut boards = Vec::new();
        let mut anas = Vec::new();
        let ana_rect = |x: f32| Rect::new(x, top - 88.0, ana_w, bottom - top + 88.0);
        match (ana, n) {
            (true, 1) => {
                boards.push(Rect::new(x0, top, board_w, bottom - top));
                anas.push(Some(ana_rect(x0 + board_w + gap + graphs_w + gap)));
            }
            (true, _) => {
                // [ana1][board1][board2][ana2]
                anas.push(Some(ana_rect(x0)));
                let bx = x0 + ana_w + gap;
                boards.push(Rect::new(bx, top, board_w, bottom - top));
                boards.push(Rect::new(bx + board_w + gap, top, board_w, bottom - top));
                anas.push(Some(ana_rect(bx + 2.0 * (board_w + gap))));
            }
            _ => {
                for i in 0..n {
                    boards.push(Rect::new(
                        x0 + i as f32 * (board_w + gap),
                        top,
                        board_w,
                        bottom - top,
                    ));
                    anas.push(None);
                }
            }
        }
        // The header spans exactly the boards (at least 1100 px wide with
        // 3-4 players).
        let bx = boards[0].x;
        let head_w = if n == 1 {
            boards_w + gap + graphs_w
        } else if ana {
            boards_w
        } else {
            boards_w.max(1100.0)
        };
        let head_x = if ana { bx } else { (W - head_w) * 0.5 };
        let small = n >= 4;
        Layout {
            boards,
            anas,
            head: (head_x, head_w),
            graphs: (n == 1).then(|| Rect::new(x0 + board_w + gap, top, graphs_w, bottom - top)),
            row_h: match (show_next, small) {
                // 1P: the life graph is in its own panel, so the rows get
                // its room.
                _ if n == 1 => {
                    let grade = if show_next { 146.0 } else { 160.0 };
                    ((bottom - top - 64.0 - grade - 6.0 - 18.0) / 8.0).min(64.0)
                }
                (true, true) => 29.0,
                (true, false) => 31.0,
                (false, true) => 48.0,
                (false, false) => 52.0,
            },
            grade_h: if n >= 3 {
                164.0
            } else if n == 2 && show_next {
                // 2P: room for the timing graph over life.
                116.0
            } else if show_next {
                146.0
            } else {
                160.0
            },
            grade_pad: if show_next { 14.0 } else { 22.0 },
            grade_px: if small || (ana && n == 2) {
                80.0
            } else if show_next {
                100.0
            } else {
                112.0
            },
            score_px: if small { 34.0 } else { 44.0 },
            judg_px: if small { 20.0 } else { 24.0 },
            pct_px: if small { 18.0 } else { 22.0 },
            pct_w: if small { 84.0 } else { 104.0 },
        }
    }

    /// The Up Next tiles, left to right, as they are drawn now (the
    /// highlighted one wider and raised).
    fn tile_rects(&self) -> Vec<Rect> {
        let total_w = 1856.0;
        let gap = 14.0;
        let x0 = (W - total_w) * 0.5;
        let top = H - 56.0 - 280.0 + 34.0 + 8.0;
        let bottom = H - 56.0;
        let side: f32 = self
            .tiles
            .iter()
            .zip(&self.grow)
            .filter(|(t, _)| !matches!(t, Tile::Song(_)))
            .map(|(_, g)| 134.0 + 42.0 * g)
            .sum();
        let fr_total: f32 = self
            .tiles
            .iter()
            .zip(&self.grow)
            .filter(|(t, _)| matches!(t, Tile::Song(_)))
            .map(|(_, g)| 1.0 + 0.3 * g)
            .sum();
        let gaps = gap * (self.tiles.len().saturating_sub(1)) as f32;
        let mut fr = if fr_total > 0.0 {
            (total_w - side - gaps) / fr_total
        } else {
            0.0
        };
        let mut x = x0;
        if self.nonstop {
            // One song tile: keep it tile-sized and centre the row.
            fr = fr.min(560.0);
            let used = side + gaps + fr * fr_total;
            x = (W - used) * 0.5;
        }
        self.tiles
            .iter()
            .zip(&self.grow)
            .map(|(t, g)| {
                let w = match t {
                    Tile::Song(_) => fr * (1.0 + 0.3 * g),
                    _ => 134.0 + 42.0 * g,
                };
                let y = top - 42.0 * g;
                let r = Rect::new(x, y, w, bottom - y);
                x += w + gap;
                r
            })
            .collect()
    }

    /// START / BACK hints (clickable), measured for the canvas.
    fn footer_buttons(&self) -> (Rect, Rect) {
        let cy = H - 28.0;
        (
            Rect::new(32.0, cy - 16.0, 330.0, 32.0),
            Rect::new(self.back_x(), cy - 16.0, 190.0, 32.0),
        )
    }

    /// Where the BACK hint starts (after START and, with Up Next, the
    /// Song and Difficulty hints).
    fn back_x(&self) -> f32 {
        if self.show_next() {
            32.0 + 330.0 + 40.0 + 130.0 + 40.0 + 190.0 + 40.0
        } else {
            32.0 + 330.0 + 40.0
        }
    }

    // ---- drawing ------------------------------------------------------------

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
        let l = self.layout();
        self.draw_header(ctx, frame, l.head.0, l.head.1);
        let n = self.players();
        let top_pct = self
            .data
            .players
            .iter()
            .map(|p| p.percent)
            .fold(f64::NEG_INFINITY, f64::max);
        for (i, p) in self.data.players.iter().enumerate() {
            let top = n > 1 && p.percent >= top_pct && !p.failed;
            self.draw_board(ctx, frame, &l, l.boards[i], i, p, top);
            if let Some(g) = l.graphs {
                draw_song_panel(ctx, frame, g, player_color(i + 1), p);
            }
            if let Some(Some(a)) = l.anas.get(i) {
                self.draw_analysis(ctx, frame, *a, i, p);
            }
        }
        if self.show_next() {
            self.draw_next(ctx, frame);
        }
        self.draw_footer(ctx, frame);
        if let Some(p) = self.asking() {
            self.draw_ask(ctx, frame, p);
        }
    }

    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>, hx: f32, hw: f32) {
        let f = &ctx.fonts;
        let d = &self.data;
        let br = Rect::new(hx, 24.0, 230.0, 72.0);
        frame.round_rect(br, 10.0, d.meta.row_color.map_or(pal().card, theme::rgb8));
        match self.banner {
            Some((t, size)) => ui::banner_sprite(frame, t, size, br, 1.0, d.meta.banner.is_none()),
            None => {
                let t = theme::fit_text(frame, f.heavy, &d.meta.summary.title, 22.0, br.w - 20.0);
                let fg = d.meta.text_color.map_or(pal().text, theme::rgb8);
                ui::label(
                    frame,
                    f.heavy,
                    &t,
                    br.x + br.w * 0.5,
                    br.y + br.h * 0.5,
                    22.0,
                    fg,
                    Align::Center,
                );
            }
        }
        ui::gradient_border(frame, br, 10.0, 1.5, &ui::ring_quiet());
        let x = br.x + br.w + 20.0;
        let speed = crate::speed::label(d.music_rate);
        let rate = match d.ended_at_rate {
            Some(e) => format!(
                " \u{b7} SONG SPEED {speed} \u{2192} {}",
                crate::speed::label(e)
            ),
            None if !crate::speed::is_normal(d.music_rate) => {
                format!(" \u{b7} SONG SPEED {speed}")
            }
            None => String::new(),
        };
        ui::spaced(
            frame,
            f.bold,
            &format!("{}{rate}", self.stage_title),
            x,
            34.0,
            17.0,
            4.0,
            pal().text,
            Align::Left,
        );
        // A public cabinet has no favorites of its own.
        if !ctx.kiosk {
            // The star: favourite this song (the FAVORITE tile on a pad, F,
            // or a click).
            let label = if self.fav {
                "FAVORITE"
            } else {
                "ADD TO FAVORITES"
            };
            let lw = ui::spaced_width(frame, f.xbold, label, 14.0, 2.0);
            let pw = 14.0 + 22.0 + 10.0 + lw + 14.0;
            let pr = Rect::new(hx + hw - pw, 18.0, pw, 32.0);
            let hot = hit(ctx.pointer.pos, pr);
            let gold = ui::STAR;
            if self.fav {
                frame.round_rect(pr, 16.0, gold.with_alpha(0.18));
            } else if hot {
                frame.round_rect(pr, 16.0, pal().card_selected);
            }
            frame.round_border(pr, 16.0, 2.0, if self.fav || hot { gold } else { LAVENDER });
            ui::star(
                frame,
                f.semi,
                [pr.x + 14.0 + 11.0, pr.y + 16.0],
                22.0,
                gold,
                self.fav,
            );
            ui::spaced(
                frame,
                f.xbold,
                label,
                pr.x + 14.0 + 22.0 + 10.0,
                pr.y + 16.0,
                14.0,
                2.0,
                pal().text,
                Align::Left,
            );
            self.fav_rect.set(Some(pr));
        }
        // Artist – Title at 46 px, smaller (down to 30) when long, then cut.
        let max_w = hx + hw - x;
        let artist = &d.meta.summary.artist;
        let title = &d.meta.summary.title;
        let sep = "  \u{2013}  ";
        let mut px = 46.0;
        let width = |frame: &Frame<'_>, px: f32| {
            frame.measure_text(f.medium, artist, px)[0]
                + frame.measure_text(f.body, sep, px)[0]
                + frame.measure_text(f.xbold, title, px)[0]
        };
        while px > 30.0 && width(frame, px) > max_w {
            px -= 2.0;
        }
        let cy = 70.0;
        let mut tx = x;
        if !artist.is_empty() {
            let a = theme::fit_text(frame, f.medium, artist, px, max_w * 0.45);
            ui::label(frame, f.medium, &a, tx, cy, px, pal().text, Align::Left);
            tx += frame.measure_text(f.medium, &a, px)[0];
            ui::label(frame, f.body, sep, tx, cy, px, pal().text, Align::Left);
            tx += frame.measure_text(f.body, sep, px)[0];
        }
        let t = theme::fit_text(frame, f.xbold, title, px, (hx + hw - tx).max(40.0));
        ui::label(frame, f.xbold, &t, tx, cy, px, pal().text, Align::Left);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_board(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        l: &Layout,
        r: Rect,
        i: usize,
        p: &PlayerResult,
        top: bool,
    ) {
        let f = &ctx.fonts;
        let pc = player_color(i + 1);
        let on_pc = ui::text_on(pc, 0.5);
        let radius = 16.0;
        if top {
            ui::glow(frame, r, radius, [-6.0, 6.0], 18.0, pal().accent, 0.45);
            ui::glow(
                frame,
                r,
                radius,
                [6.0, -6.0],
                18.0,
                pal().highlight_end,
                0.35,
            );
        } else {
            ui::glow(frame, r, radius, [0.0, 0.0], 7.0, pal().outline, 0.3);
        }
        frame.round_rect(r, radius, Color::BLACK.with_alpha(0.8));

        // Header bar: [P1] name SPEED [TOP SCORE] ...... DIFFICULTY [level]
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
        let right = lv.x - 14.0 - dw - 14.0;
        let speed_w = frame.measure_text(f.heading, &p.speed_mod, 28.0)[0];
        // Just "TOP" on narrow boards, where the full words would run into
        // the difficulty.
        let pill = |word: &str| ui::spaced_width(frame, f.xbold, word, 14.0, 2.0) + 20.0 + 14.0;
        let mut top_word = "TOP SCORE";
        if right - x - speed_w - 14.0 - pill(top_word) < 60.0 {
            top_word = "TOP";
        }
        let top_w = if top { pill(top_word) } else { 0.0 };
        // Four boards are too narrow for everything: when little of the name
        // would fit, the speed goes, so nothing runs into the difficulty.
        let name_w = right - x - speed_w - 14.0 - top_w;
        let full_w = frame.measure_text(f.semi, &p.preset, 24.0)[0];
        let with_speed = name_w >= full_w.min(90.0);
        let name_w = if with_speed {
            name_w
        } else {
            right - x - top_w
        };
        if name_w >= 40.0 {
            let name = theme::fit_text(frame, f.semi, &p.preset, 24.0, name_w);
            ui::label(frame, f.semi, &name, x, cy, 24.0, pal().text, Align::Left);
            x += frame.measure_text(f.semi, &name, 24.0)[0] + 14.0;
        }
        if with_speed && x + speed_w + top_w <= right {
            ui::label(frame, f.heading, &p.speed_mod, x, cy, 28.0, pc, Align::Left);
            x += speed_w + 14.0;
        }
        if top {
            let tw = top_w - 14.0;
            gradient_pill(frame, Rect::new(x, cy - 12.0, tw, 24.0));
            ui::spaced(
                frame,
                f.xbold,
                top_word,
                x + 10.0,
                cy,
                14.0,
                2.0,
                pal().text,
                Align::Left,
            );
        }

        // Grade, SCORE and tags.
        let mut tags: Vec<(String, Color)> = Vec::new();
        if p.failed {
            let t = match p.dropped_to {
                Some(to) => format!("FAILED LV {} \u{b7} FINISHED ON {to}", p.meter),
                None => "FAILED".into(),
            };
            tags.push((t, FAIL_RED));
        }
        if p.unsaved && p.guest.is_none() {
            let why = match p.changed_to {
                Some(to) if to != p.meter => format!("LV {} \u{2192} {to}", p.meter),
                Some(_) => "LEVEL CHANGED".into(),
                None => "MODS".into(),
            };
            tags.push((format!("NOT SAVED \u{b7} {why}"), pal().highlight_end));
        }
        if let Some(t) = new_tag(p, p.song_speed) {
            tags.push((t, pal().highlight_end));
        }
        if let Some(t) = online_tag(ctx, p, self.data.players.len()) {
            tags.push((t, pal().accent));
        }
        if let Some(level) = p.counts_as {
            let speed = crate::speed::label(p.song_speed);
            tags.push((
                format!("COUNTS AS {level:.1} AT {speed} SPEED"),
                pal().accent,
            ));
        }
        let gy = r.y + bar_h + l.grade_pad;
        let gcy = gy + (l.grade_h - l.grade_pad) * 0.5 - 2.0;
        let score = pct(p.percent * 100.0);
        let grade = p.grade.label();
        let tag_px = |c: Color| {
            if c == FAIL_RED {
                (13.0, 1.0)
            } else {
                (14.0, 2.0)
            }
        };
        let mut tag_w: Vec<f32> = tags
            .iter()
            .map(|(t, c)| ui::spaced_width(frame, f.xbold, t, tag_px(*c).0, tag_px(*c).1) + 20.0)
            .collect();
        // The grade gives way to the score and the longest tag (tags may go
        // 8 px further right).
        let col_w = tag_w
            .iter()
            .map(|w| w - 8.0)
            .fold(140.0, f32::max)
            .max(frame.measure_text(f.xbold, &score, l.score_px)[0]);
        let room = r.w - 56.0 - 22.0 - col_w;
        let mut grade_px = l.grade_px;
        let gw0 = ui::spaced_width(frame, f.heavy, grade, grade_px, -2.0);
        if gw0 > room {
            grade_px = (grade_px * room / gw0).max(44.0);
        }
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
        let tag_h = 24.0;
        // Four boards: a long tag beside a wide grade is drawn smaller.
        let widest = tag_w.iter().copied().fold(1.0, f32::max);
        let k = ((r.x + r.w - 20.0 - sx) / widest).min(1.0);
        tag_w.iter_mut().for_each(|w| *w *= k);
        // Where each tag goes: along the line, then on the next one.
        let (mut tx, mut lines) = (sx, 0);
        let places: Vec<(f32, i32)> = tag_w
            .iter()
            .map(|w| {
                if tx > sx && tx + w > r.x + r.w - 20.0 {
                    tx = sx;
                    lines += 1;
                }
                let at = (tx, lines);
                tx += w + 8.0;
                at
            })
            .collect();
        let tags_h = if tags.is_empty() {
            0.0
        } else {
            6.0 + tag_h + lines as f32 * (tag_h + 4.0)
        };
        // Two lines of tags (2P's boards are low): a smaller score, so they
        // stay off the judgments.
        let score_px = l
            .score_px
            .min((l.grade_h - l.grade_pad + 10.0 - 17.0 - tags_h) / 1.05);
        let block = 15.0 + 2.0 + score_px * 1.05 + tags_h;
        let by = (gcy - block * 0.5).max(gy - 6.0);
        ui::spaced(
            frame,
            f.bold,
            "SCORE",
            sx,
            by + 7.5,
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
            by + 17.0 + score_px * 0.52,
            score_px,
            pal().text,
            Align::Left,
        );
        let ty = by + 17.0 + score_px * 1.05 + 6.0;
        for (((t, c), w), (tx, line)) in tags.into_iter().zip(tag_w).zip(places) {
            let (px, sp) = tag_px(c);
            let (px, sp) = (px * k, sp * k);
            let tr = Rect::new(tx, ty + line as f32 * (tag_h + 4.0), w, tag_h);
            if c != FAIL_RED {
                ui::glow(frame, tr, 6.0, [0.0, 0.0], 8.0, c, 0.4);
            }
            frame.round_rect(tr, 6.0, Color::BLACK.with_alpha(0.6));
            frame.round_border(tr, 6.0, 1.5, c);
            let fg = if c == FAIL_RED { c } else { pal().text };
            ui::spaced(
                frame,
                f.xbold,
                &t,
                tr.x + 10.0 * k,
                tr.y + tag_h * 0.5,
                px,
                sp,
                fg,
                Align::Left,
            );
        }

        // Judgment rows.
        let c = &p.counts;
        let taps = c.marvelous + c.perfect + c.great + c.good + c.boo + c.miss;
        let holds_total = c.held + c.let_go + c.missed_hold;
        let pc_of = |n: u32, d: u32| -> String {
            if d == 0 {
                "-".into()
            } else {
                format!("{:.1}%", 100.0 * f64::from(n) / f64::from(d))
            }
        };
        let (lx, rx) = (r.x + 28.0, r.x + r.w - 28.0);
        let mut ry = r.y + bar_h + l.grade_h + 6.0;
        let row_h = l.row_h;
        let mut row = |frame: &mut Frame<'_>,
                       name: &str,
                       bar: Option<(Color, f32)>,
                       n: String,
                       pcs: String,
                       rule: bool| {
            let cy = ry + row_h * 0.5;
            if let Some((bc, share)) = bar {
                // As in the game: a soft fill as wide as the judgment's
                // share, so the text reads the same on and off it (Lee,
                // Dec 25). The solid edge keeps the colour at 0.
                let (top, bottom) = (ry.round(), (ry + row_h).round() - 1.0);
                let w = ((rx - lx) * share).round();
                frame.rect(Rect::new(lx, top, w, bottom - top), bc.with_alpha(0.42));
                frame.rect(Rect::new(lx, top, 6.0, bottom - top), bc);
            }
            ui::spaced(
                frame,
                f.bold,
                name,
                lx + 18.0,
                cy,
                l.judg_px,
                2.0,
                pal().text,
                Align::Left,
            );
            ui::label(
                frame,
                f.xbold,
                &n,
                rx - l.pct_w - 12.0,
                cy,
                l.judg_px,
                pal().text,
                Align::Right,
            );
            if !pcs.is_empty() {
                ui::label(
                    frame,
                    f.semi,
                    &pcs,
                    rx,
                    cy,
                    l.pct_px,
                    pal().text,
                    Align::Right,
                );
            }
            if rule {
                frame.rect(
                    Rect::new(lx, ry + row_h - 1.0, rx - lx, 1.0),
                    LAVENDER.with_alpha(0.22),
                );
            }
            ry += row_h;
        };
        let judg = [
            ("MARVELOUS", c.marvelous, TapJudgment::Marvelous),
            ("PERFECT", c.perfect, TapJudgment::Perfect),
            ("GREAT", c.great, TapJudgment::Great),
            ("GOOD", c.good, TapJudgment::Good),
            ("BOO", c.boo, TapJudgment::Boo),
            ("MISS", c.miss, TapJudgment::Miss),
        ];
        for (name, n, j) in judg {
            row(
                frame,
                name,
                Some((judgment_color(j), n as f32 / taps.max(1) as f32)),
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

        if l.graphs.is_none() {
            let top = ry + 14.0;
            let area = Rect::new(r.x, top, r.w, r.y + r.h - 10.0 - top);
            if l.anas.get(i).is_some_and(|a| a.is_some()) {
                // 2P: timing over life, on the same time scale.
                let strip = 20.0;
                let room = area.h - 2.0 * strip;
                let timing_h = (room * 0.62).round();
                let plot = Plot {
                    x0: area.x + 3.0,
                    x1: area.x + area.w - 3.0,
                    top: area.y,
                    strip,
                    timing_h,
                    life_h: room - timing_h,
                    combo_h: 0.0,
                };
                draw_song_graphs(ctx, frame, &plot, pc, p);
            } else {
                self.draw_board_life(ctx, frame, area, pc, p);
            }
        }

        // Ring last (gradient on the top score).
        if top {
            ui::gradient_border(frame, r, radius, 3.0, &ui::ring_hot());
        } else {
            ui::gradient_border(frame, r, radius, 1.5, &ui::ring_quiet());
        }
    }

    /// 3-4 players: LIFE and STEPS TODAY over a full-width life graph.
    fn draw_board_life(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        area: Rect,
        pc: Color,
        p: &PlayerResult,
    ) {
        let f = &ctx.fonts;
        let (lx, rx) = (area.x + 28.0, area.x + area.w - 28.0);
        let ly = area.y + 7.0;
        ui::spaced(
            frame,
            f.bold,
            "LIFE",
            lx,
            ly,
            14.0,
            3.0,
            pal().text,
            Align::Left,
        );
        let plus = format!("+{}", group(p.steps_song));
        let mut sx = rx;
        ui::label(frame, f.semi, &plus, sx, ly, 14.0, pc, Align::Right);
        sx -= frame.measure_text(f.semi, &plus, 14.0)[0] + 10.0;
        if !self.data.autoplay && p.guest.is_none() {
            let today = group(p.steps_today);
            ui::label(
                frame,
                f.xbold,
                &today,
                sx,
                ly,
                22.0,
                pal().text,
                Align::Right,
            );
            sx -= frame.measure_text(f.xbold, &today, 22.0)[0] + 10.0;
        }
        ui::spaced(
            frame,
            f.bold,
            if p.guest.is_some() {
                "STEPS"
            } else {
                "STEPS TODAY"
            },
            sx,
            ly,
            14.0,
            3.0,
            pal().text,
            Align::Right,
        );
        let gy = ly + 7.0 + 6.0;
        let gr = Rect::new(area.x, gy, area.w, (area.y + area.h - gy).max(22.0));
        frame.rect(gr, pal().text.with_alpha(0.04));
        if let Some(fa) = p.fail_at {
            let fx = gr.x + gr.w * fa.clamp(0.0, 1.0);
            frame.rect(
                Rect::new(fx, gr.y, gr.x + gr.w - fx, gr.h),
                Color::hex(0x8C8C99).with_alpha(0.28),
            );
            ui::life_graph(frame, gr, &p.life, pc);
            frame.rect(Rect::new(fx - 1.5, gr.y, 3.0, gr.h), Color::hex(0xFF3B3B));
        } else {
            ui::life_graph(frame, gr, &p.life, pc);
        }
    }

    /// The profile panel beside a board (1-2 players).
    fn draw_analysis(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, i: usize, p: &PlayerResult) {
        let f = &ctx.fonts;
        let pc = player_color(i + 1);
        let on_pc = ui::text_on(pc, 0.5);
        let radius = 16.0;
        frame.round_rect(r, radius, Color::BLACK.with_alpha(0.8));
        let head = Rect::new(r.x, r.y, r.w, 52.0);
        top_band(frame, head, radius, pc);
        ui::spaced(
            frame,
            f.heavy,
            &format!(
                "P{} {}",
                i + 1,
                if p.guest.is_some() {
                    "THIS SONG"
                } else {
                    "PROFILE"
                }
            ),
            head.x + head.w * 0.5,
            head.y + 26.0,
            22.0,
            4.0,
            on_pc,
            Align::Center,
        );
        let (lx, rx) = (r.x + 18.0, r.x + r.w - 18.0);
        // Bottom up first: timing, STEPS TODAY above it; the skill
        // sections fill what is left at the top.
        let axis_y = r.y + r.h - 12.0 - 8.0;
        let ticks_y = axis_y - 6.0 - 14.0 + 7.0;
        let hist = Rect::new(lx, ticks_y - 7.0 - 4.0 - 44.0, rx - lx, 44.0);
        let avg_y = hist.y - 4.0 - 10.0;
        let tlabel_y = avg_y - 4.0 - 16.0;
        let rule_y = tlabel_y - 6.0 - 10.0;
        let sy = rule_y - 14.0 - 12.0;
        let spark_bottom = sy - 20.0 - 12.0;

        let top = head.y + head.h + 12.0;
        match &p.guest {
            Some(g) => self.draw_guest_song(ctx, frame, g, (lx, rx), top, spark_bottom, pc),
            None => self.draw_skill(ctx, frame, p, (lx, rx), top, spark_bottom),
        }

        // Timing.
        let t = &p.timing;
        frame.rect(
            Rect::new(r.x, rule_y, r.w, 2.0),
            Color::WHITE.with_alpha(0.3),
        );
        ui::spaced(
            frame,
            f.bold,
            "TIMING \u{b7} THIS SONG",
            lx,
            tlabel_y,
            12.0,
            2.0,
            pal().text,
            Align::Left,
        );
        let mut ax = lx;
        ax += ui::spaced(
            frame,
            f.bold,
            "AVG:",
            ax,
            avg_y,
            12.0,
            1.0,
            pal().text,
            Align::Left,
        ) + 6.0;
        let (avg, err) = if t.hits == 0 {
            ("\u{2014}".to_string(), "\u{2014}".to_string())
        } else {
            (t.mean_label(), t.error_label())
        };
        ui::label(
            frame,
            f.xbold,
            &avg,
            ax,
            avg_y,
            15.0,
            pal().text,
            Align::Left,
        );
        let ew = frame.measure_text(f.xbold, &err, 15.0)[0];
        ui::label(
            frame,
            f.xbold,
            &err,
            rx,
            avg_y,
            15.0,
            pal().text,
            Align::Right,
        );
        ui::spaced(
            frame,
            f.bold,
            "AVG ERROR:",
            rx - ew - 6.0,
            avg_y,
            12.0,
            1.0,
            pal().text,
            Align::Right,
        );
        // Histogram: one bar per 5 ms, early left, late right.
        let peak = t.bins.iter().copied().max().unwrap_or(0).max(1) as f32;
        let bw = (hist.w - (TIMING_BINS as f32 - 1.0)) / TIMING_BINS as f32;
        for (k, &b) in t.bins.iter().enumerate() {
            if b == 0 {
                continue;
            }
            let h = (b as f32 / peak * 42.0).max(2.0);
            let bx = hist.x + k as f32 * (bw + 1.0);
            frame.rect(Rect::new(bx, hist.y + hist.h - h, bw, h), pc);
        }
        frame.rect(
            Rect::new(hist.x, hist.y + hist.h - 1.0, hist.w, 1.0),
            Color::WHITE.with_alpha(0.25),
        );
        frame.rect(
            Rect::new(hist.x + hist.w * 0.5 - 1.0, hist.y - 2.0, 2.0, hist.h + 6.0),
            Color::WHITE,
        );
        ui::spaced(
            frame,
            f.bold,
            "STEPS",
            hist.x + 2.0,
            hist.y + 5.0,
            10.0,
            1.0,
            pal().text.with_alpha(0.7),
            Align::Left,
        );
        for (k, s) in [
            (0usize, "\u{2212}50"),
            (5, "\u{2212}25"),
            (10, "0"),
            (15, "+25"),
            (20, "+50"),
        ] {
            let cx = hist.x + (k as f32 + 0.5) * (hist.w / TIMING_BINS as f32);
            ui::label(
                frame,
                f.bold,
                s,
                cx,
                ticks_y,
                11.0,
                pal().text.with_alpha(0.85),
                Align::Center,
            );
        }
        let mut ex = lx;
        ui::tri(frame, [ex + 4.0, axis_y], 8.0, Dir::Left, pal().text);
        ex += 12.0;
        ui::spaced(
            frame,
            f.bold,
            "EARLY",
            ex,
            axis_y,
            11.0,
            1.0,
            pal().text,
            Align::Left,
        );
        ui::spaced(
            frame,
            f.bold,
            "LATE",
            rx - 12.0,
            axis_y,
            11.0,
            1.0,
            pal().text,
            Align::Right,
        );
        ui::tri(frame, [rx - 4.0, axis_y], 8.0, Dir::Right, pal().text);
        ui::label(
            frame,
            f.bold,
            "ms off the beat",
            (lx + rx) * 0.5,
            axis_y,
            12.0,
            pal().text.with_alpha(0.75),
            Align::Center,
        );

        // STEPS TODAY, just above the timing.
        frame.rect(
            Rect::new(lx, sy - 20.0, rx - lx, 1.0),
            Color::WHITE.with_alpha(0.1),
        );
        ui::spaced(
            frame,
            f.xbold,
            if p.guest.is_some() {
                "STEPS HIT"
            } else {
                "STEPS TODAY"
            },
            lx,
            sy,
            14.0,
            3.0,
            pal().text,
            Align::Left,
        );
        if p.guest.is_some() {
            let steps = group(p.steps_song);
            ui::label(
                frame,
                f.heavy,
                &steps,
                rx,
                sy,
                24.0,
                pal().text,
                Align::Right,
            );
            frame.round_border(r, radius, 1.5, pc.with_alpha(0.4));
            return;
        }
        let plus = format!("+{}", group(p.steps_song));
        ui::label(frame, f.bold, &plus, rx, sy, 15.0, pc, Align::Right);
        if !self.data.autoplay {
            let pw = frame.measure_text(f.bold, &plus, 15.0)[0];
            ui::label(
                frame,
                f.heavy,
                &group(p.steps_today),
                rx - pw - 10.0,
                sy,
                24.0,
                pal().text,
                Align::Right,
            );
        }
        frame.round_border(r, radius, 1.5, pc.with_alpha(0.4));
    }

    /// The profile panel's skill sections, from `top` down to `spark_bottom`.
    fn draw_skill(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        p: &PlayerResult,
        (lx, rx): (f32, f32),
        top: f32,
        spark_bottom: f32,
    ) {
        let f = &ctx.fonts;
        // The skill sections of the board: VS YOUR EXPECTED, PLAYER SKILL
        // (Overall, Technical, Fitness stacked, Lee's wording) and the
        // Overall graph. The ratings, the expected score and fatigue come
        // with profiles; until then they read "—" and say so, rather than
        // show numbers that mean nothing.
        let dim = pal().text.with_alpha(0.35);
        let mut y = top;
        ui::spaced(
            frame,
            f.xbold,
            "VS YOUR EXPECTED",
            (lx + rx) * 0.5,
            y + 7.0,
            13.0,
            2.0,
            pal().text,
            Align::Center,
        );
        y += 18.0;
        let got = pct(p.percent * 100.0);
        let sk = p.skill.as_ref();
        let arrow = match sk {
            Some(s) => format!("{}  \u{2192}  ", pct(s.expected * 100.0)),
            None => "\u{2014}  \u{2192}  ".to_string(),
        };
        let arrow = arrow.as_str();
        let mark = sk.map(|s| expected_mark(s.vs_expected(p.percent)));
        let aw = frame.measure_text(f.semi, arrow, 22.0)[0];
        let gw = frame.measure_text(f.heavy, &got, 22.0)[0];
        let gx = (lx + rx) * 0.5 - (aw + gw) * 0.5;
        ui::label(frame, f.semi, arrow, gx, y + 12.0, 22.0, dim, Align::Left);
        ui::label(
            frame,
            f.heavy,
            &got,
            gx + aw,
            y + 12.0,
            22.0,
            pal().text,
            Align::Left,
        );
        y += 30.0;
        let names = ["WEAK", "SUBPAR", "TYPICAL", "STRONG", "PEAK"];
        let colors = [0xFF6B6B, 0xFF8A3D, 0xFFFFFF, 0x5BE37A, 0x3FD4E8];
        // The segment of the verdict lights up; the line marks the exact
        // result within it (Lee, Dec 25).
        let bar_h = 22.0;
        let sw = (rx - lx - 4.0 * 4.0) / 5.0;
        for (k, (name, c)) in names.iter().zip(colors).enumerate() {
            let sx = lx + k as f32 * (sw + 4.0);
            let on = mark.is_some_and(|(band, _)| band == k);
            frame.rect(
                Rect::new(sx, y, sw, bar_h),
                Color::hex(c).with_alpha(if on { 1.0 } else { 0.3 }),
            );
            ui::spaced(
                frame,
                f.bold,
                name,
                sx + sw * 0.5,
                y + bar_h + 15.0,
                10.0,
                1.0,
                if on { Color::hex(c) } else { dim },
                Align::Center,
            );
        }
        if let Some((band, across)) = mark {
            // White with a black edge, so it reads on every colour.
            let mx = lx + band as f32 * (sw + 4.0) + sw * across;
            frame.rect(
                Rect::new(mx - 4.0, y - 6.0, 8.0, bar_h + 12.0),
                Color::BLACK,
            );
            frame.rect(
                Rect::new(mx - 2.0, y - 5.0, 4.0, bar_h + 10.0),
                Color::WHITE,
            );
        }
        y += bar_h + 33.0;

        // PLAYER SKILL | THIS SONG | YOUR PROFILE, then the three rows.
        let (c2, c3) = ((lx + rx) * 0.5 + 20.0, rx);
        let head_y = y + 6.0;
        ui::spaced(
            frame,
            f.xbold,
            "PLAYER SKILL",
            lx,
            head_y,
            12.0,
            2.0,
            pal().text,
            Align::Left,
        );
        ui::spaced(
            frame,
            f.bold,
            "THIS SONG",
            c2,
            head_y,
            11.0,
            1.5,
            pal().text,
            Align::Center,
        );
        ui::spaced(
            frame,
            f.bold,
            "YOUR PROFILE",
            c3,
            head_y,
            11.0,
            1.5,
            pal().text,
            Align::Right,
        );
        y += 16.0;
        let rows = sk.map(|s| {
            [
                (
                    s.song.0,
                    s.after.overall,
                    s.after.overall - s.before.overall,
                ),
                (
                    s.song.2,
                    s.after.technical,
                    s.after.technical - s.before.technical,
                ),
                (
                    s.song.1,
                    s.after.fitness,
                    s.after.fitness - s.before.fitness,
                ),
            ]
        });
        for (k, (name, px, vpx, h)) in [
            ("OVERALL", 16.0, 30.0, 38.0),
            ("TECHNICAL", 14.0, 22.0, 28.0),
            ("FITNESS", 14.0, 22.0, 28.0),
        ]
        .into_iter()
        .enumerate()
        {
            let cy = y + h * 0.5;
            ui::spaced(
                frame,
                f.xbold,
                name,
                lx,
                cy,
                px,
                2.0,
                pal().text,
                Align::Left,
            );
            match rows {
                Some(rows) => {
                    let (song, now, delta) = rows[k];
                    ui::label(
                        frame,
                        f.heavy,
                        &format!("{song:.1}"),
                        c2,
                        cy,
                        vpx,
                        pal().text,
                        Align::Center,
                    );
                    // Profile value, its change under it on the right.
                    let tag = if delta.abs() < 0.05 {
                        "\u{b1}0.0".to_string()
                    } else if delta > 0.0 {
                        format!("\u{25b2}{delta:.1}")
                    } else {
                        format!("\u{25bc}{:.1}", -delta)
                    };
                    let tc = if delta >= 0.05 {
                        Color::hex(0x5BE37A)
                    } else if delta <= -0.05 {
                        Color::hex(0xFF8A3D)
                    } else {
                        dim
                    };
                    let tw = frame.measure_text(f.bold, &tag, 13.0)[0];
                    ui::label(frame, f.bold, &tag, c3, cy, 13.0, tc, Align::Right);
                    ui::label(
                        frame,
                        f.heavy,
                        &format!("{now:.1}"),
                        c3 - tw - 8.0,
                        cy,
                        vpx,
                        pal().text,
                        Align::Right,
                    );
                }
                None => {
                    ui::label(frame, f.heavy, "\u{2014}", c2, cy, vpx, dim, Align::Center);
                    ui::label(frame, f.heavy, "\u{2014}", c3, cy, vpx, dim, Align::Right);
                }
            }
            y += h;
        }
        y += 12.0;

        // OVERALL SKILL · LAST 15 SONGS: a line of the profile's Overall
        // after each of its last plays.
        ui::spaced(
            frame,
            f.bold,
            "OVERALL SKILL \u{b7} LAST 15 SONGS",
            lx,
            y + 6.0,
            12.0,
            2.0,
            pal().text,
            Align::Left,
        );
        y += 16.0;
        if spark_bottom - y > 40.0 {
            let bx = Rect::new(lx, y, rx - lx, spark_bottom - y);
            frame.round_rect(bx, 8.0, Color::WHITE.with_alpha(0.04));
            if let Some(s) = sk.filter(|s| !s.history.is_empty()) {
                draw_skill_line(frame, f, bx, &s.history, s.held);
            } else {
                let note = p.skill_note.as_deref().unwrap_or(
                    "This play didn't count toward the skill rating (autoplay or chart-changing mods).",
                );
                let lines = ui::wrap(frame, f.medium, note, 15.0, bx.w - 32.0);
                let mut ly = bx.y + bx.h * 0.5 - (lines.len() as f32 - 1.0) * 10.0;
                for line in lines {
                    ui::label(
                        frame,
                        f.medium,
                        &line,
                        bx.x + bx.w * 0.5,
                        ly,
                        15.0,
                        pal().text.with_alpha(0.7),
                        Align::Center,
                    );
                    ly += 20.0;
                }
            }
        }
    }

    /// What the profile panel shows a Guest instead: how hard the song was
    /// and how each quarter of it went. Nothing about the player, who could
    /// be anybody.
    #[allow(clippy::too_many_arguments)]
    fn draw_guest_song(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        g: &GuestSong,
        (lx, rx): (f32, f32),
        top: f32,
        bottom: f32,
        color: Color,
    ) {
        let f = &ctx.fonts;
        let white = pal().text;
        let head = |frame: &mut Frame<'_>, s: &str, y: f32| {
            ui::spaced(frame, f.xbold, s, lx, y, 13.0, 2.0, white, Align::Left);
        };
        let mut y = top + 7.0;
        head(frame, "HOW HARD IT WAS", y);
        y += 22.0;
        let (overall, fitness, technical) = g.level;
        for (name, v, px, vpx, h) in [
            ("OVERALL", overall, 16.0, 30.0, 38.0),
            ("TECHNICAL", technical, 14.0, 22.0, 30.0),
            ("FITNESS", fitness, 14.0, 22.0, 30.0),
        ] {
            let cy = y + h * 0.5;
            ui::spaced(frame, f.xbold, name, lx, cy, px, 2.0, white, Align::Left);
            // Out of 20, the end of the ITG scale.
            let bar = Rect::new(lx + 132.0, cy - 5.0, rx - lx - 132.0 - 64.0, 10.0);
            frame.round_rect(bar, 5.0, Color::WHITE.with_alpha(0.14));
            let part = (v as f32 / 20.0).clamp(0.0, 1.0);
            let on = Rect::new(bar.x, bar.y, (bar.w * part).max(10.0), bar.h);
            frame.round_rect(on, 5.0, color);
            let v = format!("{v:.1}");
            ui::label(frame, f.heavy, &v, rx, cy, vpx, white, Align::Right);
            y += h;
        }
        y += 26.0;
        head(frame, "HOW IT WENT", y);
        y += 18.0;
        // One bar per quarter of the song, as high as its accuracy.
        let gap = 8.0;
        let w = (rx - lx - gap * 3.0) / 4.0;
        let floor = bottom - 24.0;
        let room = (floor - y - 26.0).max(20.0);
        for (k, (name, part)) in ["START", "2ND QUARTER", "3RD QUARTER", "END"]
            .into_iter()
            .zip(g.parts)
            .enumerate()
        {
            let x = lx + k as f32 * (w + gap);
            let cx = x + w * 0.5;
            let track = Rect::new(x, floor - room, w, room);
            frame.round_rect(track, 6.0, Color::WHITE.with_alpha(0.05));
            let h = (room * part.unwrap_or(0.0) as f32).max(3.0);
            frame.round_rect(
                Rect::new(x, floor - h, w, h),
                3.0,
                color.with_alpha(if part.is_some() { 0.75 } else { 0.2 }),
            );
            let v = part.map_or("\u{2014}".into(), |v| format!("{:.0}%", v * 100.0));
            let vy = floor - h - 14.0;
            ui::label(frame, f.heavy, &v, cx, vy, 20.0, white, Align::Center);
            let px = if w < 90.0 { 9.0 } else { 11.0 };
            let quiet = white.with_alpha(0.75);
            ui::spaced(
                frame,
                f.bold,
                name,
                cx,
                floor + 13.0,
                px,
                0.5,
                quiet,
                Align::Center,
            );
        }
    }

    fn draw_next(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let rects = self.tile_rects();
        let pulse = 0.5 + 0.5 * ((ctx.now * std::f64::consts::TAU / 1.1).sin() as f32);
        for (t, (&tile, r)) in self.tiles.iter().zip(&rects).enumerate() {
            let on = t == self.sel;
            let g = self.grow[t];
            if on {
                ui::glow(
                    frame,
                    *r,
                    14.0,
                    [0.0, 0.0],
                    10.0 + 20.0 * pulse,
                    pal().accent,
                    0.55 + 0.4 * pulse,
                );
            }
            let bg = Color::BLACK.with_alpha(0.8).lerp(Color::hex(0x1F1E28), g);
            frame.round_rect(*r, 14.0, bg);
            match tile {
                Tile::Song(i) => self.draw_song_tile(ctx, frame, *r, &self.next[i], on),
                Tile::Wheel => {
                    side_head(frame, f, *r, "BROWSE");
                    wheel_icon(frame, [r.x + r.w * 0.5, r.y + 40.0 + (r.h - 40.0) * 0.5]);
                }
                Tile::Retry => {
                    side_head(frame, f, *r, "TRY AGAIN");
                    self.draw_retry_tile(ctx, frame, *r, on);
                }
                Tile::Favorite => {
                    side_head(frame, f, *r, "FAVORITE");
                    let c = [r.x + r.w * 0.5, r.y + 40.0 + (r.h - 40.0) * 0.5];
                    ui::star(frame, f.semi, [c[0], c[1] - 14.0], 80.0, ui::STAR, self.fav);
                    ui::spaced(
                        frame,
                        f.xbold,
                        if self.fav { "ADDED" } else { "ADD" },
                        c[0],
                        c[1] + 48.0,
                        15.0,
                        2.0,
                        pal().text,
                        Align::Center,
                    );
                }
                Tile::Switch => {
                    let word = if ctx.kiosk {
                        "START OVER"
                    } else if self.multi() {
                        "SWITCH PROFILES"
                    } else {
                        "SWITCH PROFILE"
                    };
                    side_head(frame, f, *r, word);
                    people_icon(frame, [r.x + r.w * 0.5, r.y + 40.0 + (r.h - 40.0) * 0.5]);
                }
            }
            if on {
                frame.round_border(*r, 14.0, 5.0, PINK);
            } else {
                frame.round_border(*r, 14.0, 1.5, TILE_BORDER);
            }
        }
        self.draw_countdown(ctx, frame, &rects);
        // UP NEXT beside the highlighted tile, the arrow pointing at it.
        let Some(s) = rects.get(self.sel) else { return };
        let label_w = 300.0;
        let y = H - 56.0 - 280.0 + 17.0;
        let right_room = !self.nonstop && (W - 32.0) - (s.x + s.w) >= label_w + 16.0;
        let lw = ui::spaced_width(frame, f.heavy, "UP NEXT", 30.0, 7.0);
        if right_room {
            let x = s.x + s.w + 16.0;
            ui::tri(frame, [x + 9.0, y], 18.0, Dir::Left, PINK);
            ui::spaced(
                frame,
                f.heavy,
                "UP NEXT",
                x + 30.0,
                y,
                30.0,
                7.0,
                pal().text,
                Align::Left,
            );
        } else {
            let x = s.x - 16.0;
            ui::tri(frame, [x - 9.0, y], 18.0, Dir::Right, PINK);
            ui::spaced(
                frame,
                f.heavy,
                "UP NEXT",
                x - 30.0 - lw,
                y,
                30.0,
                7.0,
                pal().text,
                Align::Left,
            );
        }
    }

    /// Nonstop: the seconds until the next song starts, big, in the free
    /// space right of the tiles.
    fn draw_countdown(&self, ctx: &Ctx, frame: &mut Frame<'_>, rects: &[Rect]) {
        if !self.nonstop || self.sel_song().is_none() {
            return;
        }
        let Some(last) = rects.last() else { return };
        let left = crate::nonstop::COUNTDOWN - (ctx.now - self.entered);
        let cx = (last.x + last.w + W - 32.0) * 0.5;
        let f = &ctx.fonts;
        let word = "NEXT SONG IN";
        let w = ui::spaced_width(frame, f.heavy, word, 28.0, 5.0);
        ui::spaced(
            frame,
            f.heavy,
            word,
            cx - w * 0.5,
            H - 56.0 - 280.0 + 24.0,
            28.0,
            5.0,
            pal().text,
            Align::Left,
        );
        countdown_dial(
            frame,
            f,
            [cx, H - 56.0 - 112.0],
            100.0,
            left,
            crate::nonstop::COUNTDOWN,
        );
    }

    fn draw_song_tile(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, s: &NextSong, on: bool) {
        let f = &ctx.fonts;
        let fc = fit_color(s.pick.fit);
        // Fit strip: face + COMFY / SOLID / SPICY.
        let strip = Rect::new(r.x, r.y, r.w, 40.0);
        top_band(frame, strip, 14.0, fc.with_alpha(0.12));
        frame.rect(
            Rect::new(r.x, r.y + 39.0, r.w, 1.0),
            Color::WHITE.with_alpha(0.08),
        );
        fit_face(frame, [r.x + 14.0 + 13.0, r.y + 20.0], 12.0, s.pick.fit);
        ui::spaced(
            frame,
            f.heavy,
            s.pick.fit.label(),
            r.x + 14.0 + 26.0 + 10.0,
            r.y + 20.0,
            22.0,
            3.0,
            fc,
            Align::Left,
        );
        // Title over artist.
        let inner = r.w - 24.0;
        let title = theme::fit_text(frame, f.semi, &s.title, 21.0, inner);
        ui::label(
            frame,
            f.semi,
            &title,
            r.x + 12.0,
            r.y + 40.0 + 8.0 + 12.0,
            21.0,
            pal().text,
            Align::Left,
        );
        let artist = theme::fit_text(frame, f.medium, &s.artist, 15.0, inner);
        ui::label(
            frame,
            f.medium,
            &artist,
            r.x + 12.0,
            r.y + 40.0 + 8.0 + 24.0 + 9.0,
            15.0,
            pal().text,
            Align::Left,
        );
        // Level chips at the bottom, the banner between.
        let chip_h = 28.0;
        let chips_y = r.y + r.h - 12.0 - chip_h;
        let banner = Rect::new(
            r.x + 1.5,
            r.y + 40.0 + 8.0 + 44.0 + 8.0,
            r.w - 3.0,
            (chips_y - 8.0 - (r.y + 40.0 + 8.0 + 44.0 + 8.0)).max(10.0),
        );
        frame.rect(banner, Color::BLACK);
        if let Some((tex, size)) = s.banner {
            // The whole logo, however wide the tile; a background standing in
            // for one is cropped to a banner's shape.
            let mut art = banner;
            if s.art_is_background {
                art.w = art.w.min(art.h * BANNER_ASPECT);
                art.x = banner.x + (banner.w - art.w) * 0.5;
            }
            ui::banner_sprite(frame, tex, size, art, 1.0, s.art_is_background);
        }
        let picked = on && self.multi() && self.picked_at.is_some();
        if picked {
            let left = 1.0
                - ((ctx.now - self.picked_at.unwrap_or(ctx.now)) / PICK_COUNTDOWN).clamp(0.0, 1.0);
            let bar = Rect::new(
                banner.x,
                banner.y + banner.h - 5.0,
                banner.w * left as f32,
                5.0,
            );
            ui::glow(frame, bar, 2.0, [0.0, 0.0], 6.0, pal().accent, 0.6);
            frame.rect(bar, pal().accent);
            // The seconds left, big over the banner.
            frame.rect(banner, Color::BLACK.with_alpha(0.55));
            countdown_dial(
                frame,
                f,
                [banner.x + banner.w * 0.5, banner.y + banner.h * 0.5],
                (banner.h * 0.5 - 12.0).clamp(24.0, 60.0),
                PICK_COUNTDOWN - (ctx.now - self.picked_at.unwrap_or(ctx.now)),
                PICK_COUNTDOWN,
            );
        }
        let n = s.charts.len().max(1);
        let cw = (inner - 6.0 * (n as f32 - 1.0)) / n as f32;
        for (p, (_, level)) in s.charts.iter().enumerate() {
            let pc = player_color(p + 1);
            let cr = Rect::new(r.x + 12.0 + p as f32 * (cw + 6.0), chips_y, cw, chip_h);
            let ready = on && self.ready.get(p).copied().unwrap_or(false);
            let adj = on && !ready;
            let strong = adj && picked;
            if strong {
                ui::glow(frame, cr, 7.0, [0.0, 0.0], 8.0, pc, 0.6);
            }
            frame.round_rect(cr, 7.0, pc.with_alpha(if on { 0.25 } else { 0.15 }));
            frame.round_border(cr, 7.0, if strong { 2.5 } else { 1.5 }, pc);
            let cy = cr.y + chip_h * 0.5;
            let pad = if cw < 100.0 { 7.0 } else { 10.0 };
            let tag = format!("P{}", p + 1);
            let tw = ui::spaced_width(frame, f.heavy, &tag, 13.0, 1.0);
            let extra = if adj { 14.0 } else { 0.0 };
            let mut end = draw_level(frame, f, cr, pad, level, extra, tw + 6.0);
            if adj {
                end -= 9.0;
                let ax = end;
                ui::tri(frame, [ax, cy - 5.0], 7.0, Dir::Up, pal().text);
                ui::tri(frame, [ax, cy + 5.0], 7.0, Dir::Down, pal().text);
            }
            // No room for the tag: the chip's colour says whose it is.
            let tag_end = cr.x + pad + tw + 3.0;
            if tag_end <= end - extra * 0.3 {
                ui::spaced(
                    frame,
                    f.heavy,
                    &tag,
                    cr.x + pad,
                    cy,
                    13.0,
                    1.0,
                    pc,
                    Align::Left,
                );
            }
            if ready && end - tag_end > 90.0 {
                let mx = (tag_end + end) * 0.5;
                let green = Color::hex(0x5BE37A);
                ui::polyline(
                    frame,
                    &[
                        [mx - 30.0, cy],
                        [mx - 26.0, cy + 4.0],
                        [mx - 19.0, cy - 5.0],
                    ],
                    2.5,
                    green,
                );
                ui::spaced(
                    frame,
                    f.heavy,
                    "READY",
                    mx - 14.0,
                    cy,
                    12.0,
                    1.0,
                    green,
                    Align::Left,
                );
            }
        }
    }

    /// Try again: the song's banner over a pink retry button (the countdown
    /// once P1 picked it), then each player's difficulty and level.
    fn draw_retry_tile(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, on: bool) {
        // One or two players get a full-width chip each, 3-4 two a row.
        let n = self.retry.len().max(1);
        let cols = if n > 2 { 2 } else { 1 };
        let rows = n.div_ceil(cols) as f32;
        let (chip_h, gap) = (28.0, 6.0);
        let chips_y = r.y + r.h - 12.0 - rows * chip_h - (rows - 1.0) * gap;
        let cw = (r.w - 24.0 - gap * (cols as f32 - 1.0)) / cols as f32;
        for (p, chart) in self.retry.iter().enumerate() {
            let (col, row) = ((p % cols) as f32, (p / cols) as f32);
            let cr = Rect::new(
                r.x + 12.0 + col * (cw + gap),
                chips_y + row * (chip_h + gap),
                cw,
                chip_h,
            );
            self.draw_retry_chip(ctx, frame, cr, p, chart, on);
        }
        // The banner and the button share what's left above the chips.
        let cx = r.x + r.w * 0.5;
        let top = r.y + 40.0 + 10.0;
        let thumb = Rect::new(cx - 55.0, top, 110.0, 34.0);
        frame.round_rect(thumb, 6.0, Color::BLACK);
        if let Some((t, size)) = self.banner {
            let crop = self.data.meta.banner.is_none();
            ui::banner_sprite(frame, t, size, thumb, 1.0, crop);
        }
        frame.round_border(thumb, 6.0, 1.5, LAVENDER);
        let (a, b) = (thumb.y + thumb.h + 8.0, chips_y - 8.0);
        let d = (b - a).clamp(30.0, 84.0);
        let c = [cx, (a + b) * 0.5];
        match self.picked_at.filter(|_| on) {
            Some(at) => countdown_dial(
                frame,
                &ctx.fonts,
                c,
                d * 0.5,
                PICK_COUNTDOWN - (ctx.now - at),
                PICK_COUNTDOWN,
            ),
            None => retry_button(frame, c, d),
        }
    }

    /// A player's chip on the Try again tile: their tag (multiplayer), the
    /// difficulty's name where it fits, and the level.
    fn draw_retry_chip(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        cr: Rect,
        p: usize,
        (chart, level): &(usize, Level),
        on: bool,
    ) {
        let f = &ctx.fonts;
        let pc = player_color(p + 1);
        let ready = on && self.ready.get(p).copied().unwrap_or(false);
        let adj = on && !ready;
        let strong = adj && self.picked_at.is_some();
        if strong {
            ui::glow(frame, cr, 7.0, [0.0, 0.0], 8.0, pc, 0.6);
        }
        frame.round_rect(cr, 7.0, pc.with_alpha(if on { 0.25 } else { 0.15 }));
        frame.round_border(cr, 7.0, if strong { 2.5 } else { 1.5 }, pc);
        let cy = cr.y + cr.h * 0.5;
        let pad = 7.0;
        let tag = format!("P{}", p + 1);
        let tw = if self.multi() {
            ui::spaced_width(frame, f.heavy, &tag, 13.0, 0.0) + 7.0
        } else {
            0.0
        };
        let extra = if adj {
            13.0
        } else if ready {
            20.0
        } else {
            0.0
        };
        let mut end = draw_level(frame, f, cr, pad, level, extra, tw);
        if adj {
            let ax = end - 8.0;
            ui::tri(frame, [ax, cy - 5.0], 7.0, Dir::Up, pal().text);
            ui::tri(frame, [ax, cy + 5.0], 7.0, Dir::Down, pal().text);
            end = ax - 5.0;
        } else if ready {
            let x = end - 18.0;
            ui::polyline(
                frame,
                &[[x, cy], [x + 4.0, cy + 4.0], [x + 11.0, cy - 5.0]],
                2.5,
                Color::hex(0x5BE37A),
            );
            end = x - 2.0;
        }
        let mut x = cr.x + pad;
        // No room for the tag: the chip's colour says whose it is.
        if self.multi() && x + tw - 5.0 <= end {
            ui::spaced(frame, f.heavy, &tag, x, cy, 13.0, 0.0, pc, Align::Left);
            x += tw;
        }
        let charts = &self.data.meta.summary.charts;
        if let Some(c) = charts.iter().find(|c| c.index == *chart) {
            let name = c.difficulty.as_str().to_uppercase();
            // The longest name (CHALLENGE) shrinks a little; two to a row
            // there's no room for names.
            let px = [13.0, 12.0, 11.0]
                .into_iter()
                .find(|&px| ui::spaced_width(frame, f.xbold, &name, px, 0.5) <= end - 4.0 - x);
            if let Some(px) = px {
                ui::spaced(
                    frame,
                    f.xbold,
                    &name,
                    x,
                    cy,
                    px,
                    0.5,
                    pal().text,
                    Align::Left,
                );
            }
        }
    }

    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let cy = H - 28.0;
        let px = 19.0;
        let mut x = 32.0;
        // START (filled) + what it does.
        let sw = frame.measure_text(f.xbold, "START", px)[0] + 24.0;
        let sr = Rect::new(x, cy - 15.0, sw, 30.0);
        frame.round_rect(sr, 9.0, pal().accent);
        ui::label(
            frame,
            f.xbold,
            "START",
            sr.x + sw * 0.5,
            cy,
            px,
            pal().text,
            Align::Center,
        );
        x += sw + 10.0;
        ui::label(
            frame,
            f.body,
            &self.start_label(ctx),
            x,
            cy,
            px,
            pal().text,
            Align::Left,
        );
        if self.show_next() {
            let mut hx = 32.0 + 330.0 + 40.0;
            for (dirs, word) in [
                ([Dir::Left, Dir::Right], "Song"),
                ([Dir::Up, Dir::Down], "Difficulty"),
            ] {
                let kr = Rect::new(hx, cy - 15.0, 58.0, 30.0);
                frame.round_border(kr, 9.0, 2.0, Color::hex(0x3A3A44));
                ui::tri(frame, [kr.x + 18.0, cy], 12.0, dirs[0], pal().text);
                ui::tri(frame, [kr.x + 40.0, cy], 12.0, dirs[1], pal().text);
                ui::label(
                    frame,
                    f.body,
                    word,
                    kr.x + 68.0,
                    cy,
                    px,
                    pal().text,
                    Align::Left,
                );
                hx += if word == "Song" {
                    130.0 + 40.0
                } else {
                    190.0 + 40.0
                };
            }
        }
        let bx = self.back_x();
        let bw = frame.measure_text(f.xbold, "BACK", px)[0] + 20.0;
        let br = Rect::new(bx, cy - 15.0, bw, 30.0);
        frame.round_border(br, 9.0, 2.0, LAVENDER);
        ui::label(
            frame,
            f.xbold,
            "BACK",
            br.x + bw * 0.5,
            cy,
            px,
            pal().text,
            Align::Center,
        );
        let back = if self.nonstop {
            "End run"
        } else {
            "Song wheel"
        };
        ui::label(
            frame,
            f.body,
            back,
            bx + bw + 10.0,
            cy,
            px,
            pal().text,
            Align::Left,
        );
        // Favorite: the FAVORITE tile on a pad, a key elsewhere.
        let mut hints_end = bx + bw + 10.0 + frame.measure_text(f.body, back, px)[0];
        let cap = super::wheel::shortcut(ctx, &[Action::Favorite]);
        if !cap.is_empty() && !ctx.kiosk {
            let fav = if self.fav { "Unfavorite" } else { "Favorite" };
            let kw = frame.measure_text(f.xbold, &cap, px)[0] + 20.0;
            let kr = Rect::new(hints_end + 40.0, cy - 15.0, kw, 30.0);
            frame.round_border(kr, 9.0, 2.0, Color::hex(0x3A3A44));
            ui::label(
                frame,
                f.xbold,
                &cap,
                kr.x + kw * 0.5,
                cy,
                px,
                pal().text,
                Align::Center,
            );
            ui::label(
                frame,
                f.body,
                fav,
                kr.x + kw + 10.0,
                cy,
                px,
                pal().text,
                Align::Left,
            );
            hints_end = kr.x + kw + 10.0 + frame.measure_text(f.body, fav, px)[0];
        }
        // The rest of the row is the status text's: smaller, then cut, when
        // it's long (several tired players), never over the hints.
        let room = W - 32.0 - hints_end - 40.0;
        let status = self.timer_label(ctx);
        let mut spx = px;
        while spx > 14.0 && frame.measure_text(f.body, &status, spx)[0] > room {
            spx -= 1.0;
        }
        let status = theme::fit_text(frame, f.body, &status, spx, room);
        ui::label(
            frame,
            f.body,
            &status,
            W - 32.0,
            cy,
            spx,
            pal().text,
            Align::Right,
        );
    }

    fn start_label(&self, ctx: &Ctx) -> String {
        if !self.show_next() {
            return "Next song".into();
        }
        if self.pending.is_some() {
            return "START again for modifiers".into();
        }
        let multi = self.multi();
        let twice = self.double_tap > 0.0;
        match self.tiles.get(self.sel) {
            Some(Tile::Song(_) | Tile::Retry) if !multi && twice => "Play \u{b7} twice: Modifiers",
            Some(Tile::Song(_)) if !multi => "Play highlighted song",
            Some(Tile::Song(_) | Tile::Retry) if self.picked_at.is_some() => {
                "Lock in your difficulty"
            }
            Some(Tile::Song(_) | Tile::Retry) if multi && twice => {
                "P1: pick \u{b7} twice: Modifiers"
            }
            Some(Tile::Song(_)) => "P1: pick this song",
            Some(Tile::Retry) if multi => "P1: play this song again",
            Some(Tile::Switch) if ctx.kiosk => "Start over",
            Some(Tile::Switch) if multi => "Switch profiles",
            Some(Tile::Switch) => "Switch profile",
            Some(Tile::Retry) => "Play this song again",
            Some(Tile::Favorite) if self.fav => "Remove from favorites",
            Some(Tile::Favorite) => "Add to favorites",
            _ => "Song wheel",
        }
        .into()
    }

    fn timer_label(&self, ctx: &Ctx) -> String {
        if self.nonstop {
            // The mode and song number are in the header, the countdown
            // beside the tiles, "End run" on the BACK hint.
            if self.sel_song().is_none() {
                return match self.tiles.get(self.sel) {
                    Some(Tile::Favorite) => "Pick a song to go on",
                    _ => "START ends the run",
                }
                .into();
            }
            return ctx
                .nonstop
                .as_ref()
                .map(|r| r.status(stepcraft_config::now_unix() as f64))
                .unwrap_or_default();
        }
        if let Some(at) = self.picked_at {
            let left = (PICK_COUNTDOWN - (ctx.now - at)).max(0.0).ceil() as u32;
            return format!("Choose your difficulty \u{b7} starts in {left} s");
        }
        if self.data.autoplay {
            let left = (AUTOPLAY_RETURN - (ctx.now - self.last_input))
                .max(0.0)
                .ceil() as u32;
            return format!("Autoplay: scores not saved \u{b7} song wheel in {left} s");
        }
        if self.multi() && self.show_next() {
            return "Waiting for P1".into();
        }
        String::new()
    }
}

/// Measured layout of the boards area.
struct Layout {
    boards: Vec<Rect>,
    /// Per player: their profile panel (1-2 players only).
    anas: Vec<Option<Rect>>,
    /// Header x and width.
    head: (f32, f32),
    /// 1P: the panel with the song's timing, life and combos.
    graphs: Option<Rect>,
    row_h: f32,
    grade_h: f32,
    grade_pad: f32,
    grade_px: f32,
    score_px: f32,
    judg_px: f32,
    pct_px: f32,
    pct_w: f32,
}

/// 1P: the song's timing, life and combos in a panel of their own, as in the
/// game (Lee, Dec 24).
fn draw_song_panel(ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, color: Color, p: &PlayerResult) {
    let radius = 16.0;
    ui::glow(frame, r, radius, [0.0, 0.0], 7.0, pal().outline, 0.3);
    frame.round_rect(r, radius, Color::BLACK.with_alpha(0.8));
    let (pad, strip) = (18.0, 28.0);
    let room = r.h - 2.0 * pad - 3.0 * strip;
    let timing_h = (room * 0.6).round();
    let life_h = (room * 0.27).round();
    let plot = Plot {
        x0: r.x + pad,
        x1: r.x + r.w - pad,
        top: r.y + pad,
        strip,
        timing_h,
        life_h,
        combo_h: room - timing_h - life_h,
    };
    draw_song_graphs(ctx, frame, &plot, color, p);
    ui::gradient_border(frame, r, radius, 1.5, &ui::ring_quiet());
}

/// A player's song in the in-game graphs.
fn draw_song_graphs(ctx: &Ctx, frame: &mut Frame<'_>, plot: &Plot, color: Color, p: &PlayerResult) {
    let span = p.life.len().saturating_sub(1) as f64 * LIFE_SAMPLE;
    let fail = p.fail_at.map(|f| f64::from(f) * span);
    let life: Vec<(f64, f32)> = p
        .life
        .iter()
        .enumerate()
        .map(|(k, v)| (k as f64 * LIFE_SAMPLE, *v))
        .collect();
    let graphs = Graphs {
        events: &p.song.events,
        runs: &p.song.runs,
        life: &life,
        end: p.song.end,
        edges: p.song.edges,
        fail,
        color,
    };
    graphs.draw(ctx, frame, plot);
}

/// The pink retry button, `d` wide: a circular arrow.
fn retry_button(frame: &mut Frame<'_>, c: [f32; 2], d: f32) {
    let k = d / 84.0;
    let b = Rect::new(c[0] - d * 0.5, c[1] - d * 0.5, d, d);
    ui::glow(frame, b, d * 0.5, [0.0, 0.0], 14.0 * k, pal().accent, 0.7);
    frame.round_rect(b, d * 0.5, pal().accent);
    // Most of a circle, the head at its top right.
    let rr = 15.6 * k;
    let pts: Vec<[f32; 2]> = (0..=40)
        .map(|i| {
            let a = (-50.0 + i as f32 * 7.6_f32).to_radians();
            [c[0] + a.cos() * rr, c[1] + a.sin() * rr]
        })
        .collect();
    ui::polyline(frame, &pts, 5.4 * k, Color::WHITE);
    let tip = [c[0] + 15.6 * k, c[1] - 19.2 * k];
    ui::polyline(
        frame,
        &[
            [tip[0], tip[1] - 2.4 * k],
            [tip[0], tip[1] + 9.6 * k],
            [tip[0] - 12.0 * k, tip[1] + 9.6 * k],
        ],
        5.4 * k,
        Color::WHITE,
    );
}

/// A big countdown: the whole seconds left in neon, jumping on each second
/// (harder in the last three), inside a ring that empties.
fn countdown_dial(
    frame: &mut Frame<'_>,
    f: &crate::theme::Fonts,
    c: [f32; 2],
    r: f32,
    left: f64,
    total: f64,
) {
    let left = left.clamp(0.0, total);
    let n = left.ceil().max(1.0);
    // 1 as a new second starts, 0 by a third of the way through it.
    let beat = (1.0 - (n - left) * 3.0).clamp(0.0, 1.0) as f32;
    let hot = n <= 3.0;
    let accent = pal().accent;
    let disc = Rect::new(c[0] - r, c[1] - r, 2.0 * r, 2.0 * r);
    let glow = if hot { 0.5 + 0.5 * beat } else { 0.5 };
    // A round glow (a soft rectangle's corners show around a circle).
    frame.shape(
        stepcraft_render::Shape::Flash,
        c,
        [3.6 * r, 3.6 * r],
        0.0,
        accent.with_alpha(glow),
        stepcraft_render::Blend::Additive,
    );
    frame.round_rect(disc, r, Color::hex(0x101014));
    let t = r * 0.13;
    let blend = stepcraft_render::Blend::Alpha;
    let rr = r - t * 0.5;
    ring(frame, c, rr, t, 1.0, Color::hex(0x34343E), blend);
    ring(frame, c, rr, t, (left / total) as f32, accent, blend);
    let number = ui::Neon {
        zoom: 1.0 + if hot { 0.28 } else { 0.12 } * beat,
        ..ui::Neon::new((r * 1.1).round(), pal().text, accent)
    };
    number.draw(frame, f.heavy, &format!("{n:.0}"), c);
}

/// A chart's two ratings, for the level chips.
#[derive(Debug, Clone, Default, PartialEq)]
struct Level {
    /// StepStream's rating, one decimal (None: not rated).
    calculated: Option<String>,
    /// The pack's meter.
    meter: i32,
}

/// A chart's ratings (0 if it's gone), StepStream's at song speed `speed`.
fn level_of(m: &SongMeta, chart: usize, speed: f64) -> Level {
    m.summary
        .charts
        .iter()
        .find(|c| c.index == chart)
        .map_or_else(Level::default, |c| Level {
            calculated: super::wheel::rating_text(&crate::skill::chart_at(c, speed)),
            meter: c.meter,
        })
}

/// A level chip's ratings at the right of `cr`: StepStream's, bright, then
/// the pack's meter, smaller and dimmer, as on the wheel (Lee, Dec 24).
/// `extra` px stay free for arrows or a tick; the pack's meter is left out
/// where it would also push out `tag` px of player tag. Returns the left end.
fn draw_level(
    frame: &mut Frame<'_>,
    f: &crate::theme::Fonts,
    cr: Rect,
    pad: f32,
    level: &Level,
    extra: f32,
    tag: f32,
) -> f32 {
    let cy = cr.y + cr.h * 0.5;
    let room = cr.w - 2.0 * pad - extra;
    let meter = level.meter.to_string();
    let main = level.calculated.as_deref().unwrap_or(&meter);
    let px = [18.0, 16.0, 14.0]
        .into_iter()
        .find(|&px| frame.measure_text(f.heavy, main, px)[0] <= room)
        .unwrap_or(12.0);
    let mut right = cr.x + cr.w - pad;
    let main_w = frame.measure_text(f.heavy, main, px)[0];
    if level.calculated.is_some() {
        let w = frame.measure_text(f.bold, &meter, 14.0)[0];
        if main_w + 6.0 + w + tag <= room {
            ui::label(
                frame,
                f.bold,
                &meter,
                right,
                cy,
                14.0,
                pal().muted,
                Align::Right,
            );
            right -= w + 6.0;
        }
    }
    ui::label(
        frame,
        f.heavy,
        main,
        right,
        cy,
        px,
        pal().text,
        Align::Right,
    );
    right - main_w
}

/// `12,345`.
fn group(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// "NEW 1X RECORD", "NEW BEST +1.24%", with " (85% SPEED)" off normal speed.
fn new_tag(p: &PlayerResult, music_rate: f64) -> Option<String> {
    if p.failed {
        return None;
    }
    let o = p.outcome.as_ref()?;
    let tail = if crate::speed::is_normal(music_rate) {
        String::new()
    } else {
        format!(" ({} SPEED)", crate::speed::label(music_rate))
    };
    let t = if p.tier.is_any() {
        String::new()
    } else {
        format!("{} ", p.tier.label())
    };
    if o.new_record {
        Some(format!("NEW {t}RECORD{tail}"))
    } else if o.new_best {
        let gain = o
            .previous_best
            .as_ref()
            .map(|b| p.percent * 100.0 - b.percent);
        Some(match gain {
            Some(g) => format!("NEW {t}BEST{tail} +{g:.2}%"),
            None => format!("NEW {t}BEST{tail}"),
        })
    } else {
        None
    }
}

/// The pink-to-cyan TOP SCORE pill.
fn gradient_pill(frame: &mut Frame<'_>, r: Rect) {
    frame.round_rect(r, 6.0, pal().accent);
    let n = 10;
    for k in 1..n {
        let a = k as f32 / n as f32;
        let c = pal().accent.lerp(pal().highlight_end, a);
        let x = r.x + r.w * a;
        let w = if k + 1 == n {
            r.x + r.w - x - 6.0
        } else {
            r.w / n as f32 + 0.5
        };
        frame.rect(Rect::new(x, r.y, w.max(0.0), r.h), c);
    }
    frame.round_rect(
        Rect::new(r.x + r.w - 12.0, r.y, 12.0, r.h),
        6.0,
        pal().highlight_end,
    );
}

/// A side tile's header strip, its words wrapped to fit.
fn side_head(frame: &mut Frame<'_>, f: &crate::theme::Fonts, r: Rect, text: &str) {
    let strip = Rect::new(r.x, r.y, r.w, 40.0);
    top_band(frame, strip, 14.0, LAVENDER.with_alpha(0.18));
    frame.rect(
        Rect::new(r.x, r.y + 39.0, r.w, 1.0),
        Color::WHITE.with_alpha(0.08),
    );
    let fits = ui::spaced_width(frame, f.heavy, text, 18.0, 1.5) <= r.w - 16.0;
    if fits {
        ui::spaced(
            frame,
            f.heavy,
            text,
            r.x + r.w * 0.5,
            r.y + 20.0,
            18.0,
            1.5,
            SIDE_TEXT,
            Align::Center,
        );
    } else {
        // Two lines ("SWITCH" over "PROFILES"), a little smaller.
        let (a, b) = text.split_once(' ').unwrap_or((text, ""));
        for (k, line) in [a, b].iter().enumerate() {
            ui::spaced(
                frame,
                f.heavy,
                line,
                r.x + r.w * 0.5,
                r.y + 11.0 + k as f32 * 18.0,
                15.0,
                1.5,
                SIDE_TEXT,
                Align::Center,
            );
        }
    }
}

/// The song wheel glyph: rows above and below a highlighted one.
fn wheel_icon(frame: &mut Frame<'_>, c: [f32; 2]) {
    let s = 120.0 / 84.0;
    let o = [c[0] - 42.0 * s, c[1] - 35.0 * s];
    let rr = |x: f32, y: f32, w: f32, h: f32| Rect::new(o[0] + x * s, o[1] + y * s, w * s, h * s);
    for (y, bar) in [(2.0, 22.0), (14.0, 28.0), (47.0, 18.0), (59.0, 25.0)] {
        let r = rr(22.0, y, 58.0, 9.0);
        frame.round_rect(r, 2.0 * s, Color::BLACK.with_alpha(0.8));
        frame.round_border(r, 2.0 * s, 1.5, LAVENDER);
        frame.rect(rr(26.0, y + 3.5, bar, 2.0), Color::WHITE.with_alpha(0.55));
    }
    let sel = rr(5.0, 27.0, 77.0, 16.0);
    ui::glow(frame, sel, 3.0 * s, [0.0, 0.0], 5.0, PINK, 0.6);
    frame.round_rect(sel, 3.0 * s, Color::hex(0x1F1E28));
    ui::gradient_border(frame, sel, 3.0 * s, 2.5, &ui::ring_hot());
    frame.round_rect(rr(11.0, 33.0, 34.0, 4.0), s, Color::WHITE);
    frame.round_rect(rr(58.0, 31.0, 18.0, 8.0), 1.5 * s, pal().accent);
}

/// Switch profile(s): two people and a pink arrow under them.
fn people_icon(frame: &mut Frame<'_>, c: [f32; 2]) {
    let s = 112.0 / 44.0;
    let o = [c[0] - 22.0 * s, c[1] - 20.0 * s];
    let p = |x: f32, y: f32| [o[0] + x * s, o[1] + y * s];
    let t = 2.6 * s * 0.8;
    for (hx, hy) in [(14.0, 12.0), (31.0, 12.0)] {
        ui::ellipse(frame, p(hx, hy), 5.0 * s, 5.0 * s, 0.0, t, Color::WHITE);
    }
    ui::bezier(
        frame,
        [p(5.0, 30.0), p(6.0, 24.0), p(10.0, 21.0), p(14.0, 21.0)],
        t,
        Color::WHITE,
    );
    ui::bezier(
        frame,
        [p(14.0, 21.0), p(18.0, 21.0), p(22.0, 24.0), p(23.0, 30.0)],
        t,
        Color::WHITE,
    );
    ui::bezier(
        frame,
        [p(26.0, 22.0), p(27.5, 21.3), p(29.0, 21.0), p(31.0, 21.0)],
        t,
        Color::WHITE,
    );
    ui::bezier(
        frame,
        [p(31.0, 21.0), p(35.0, 21.0), p(39.0, 24.0), p(40.0, 30.0)],
        t,
        Color::WHITE,
    );
    ui::polyline(
        frame,
        &[p(10.0, 36.0), p(32.0, 36.0), p(28.0, 33.0)],
        t,
        pal().accent,
    );
}

/// The fit's face (the emoji set Lee picked: 😌 Comfy, 😀 Solid, 🥵 Spicy),
/// drawn so it needs no emoji font.
fn fit_face(frame: &mut Frame<'_>, c: [f32; 2], r: f32, fit: Fit) {
    let (face, edge) = match fit {
        Fit::Spicy => (Color::hex(0xFF6B3D), Color::hex(0xC9401A)),
        _ => (Color::hex(0xFFCC4D), Color::hex(0xE39A12)),
    };
    let disc = Rect::new(c[0] - r, c[1] - r, 2.0 * r, 2.0 * r);
    frame.round_rect(disc, r, face);
    frame.round_border(disc, r, 1.0, edge);
    let ink = Color::hex(0x664500);
    let p = |x: f32, y: f32| [c[0] + x * r, c[1] + y * r];
    let t = (r * 0.14).max(1.4);
    match fit {
        Fit::Comfy => {
            // Closed, relaxed eyes and a small smile, rosy cheeks.
            for sx in [-1.0, 1.0] {
                ui::bezier(
                    frame,
                    [
                        p(sx * 0.55 - 0.25, -0.12),
                        p(sx * 0.55 - 0.1, 0.05),
                        p(sx * 0.55 + 0.1, 0.05),
                        p(sx * 0.55 + 0.25, -0.12),
                    ],
                    t,
                    ink,
                );
                let ch = Rect::new(
                    c[0] + sx * 0.62 * r - 0.18 * r,
                    c[1] + 0.18 * r,
                    0.36 * r,
                    0.2 * r,
                );
                frame.round_rect(ch, 0.1 * r, Color::hex(0xFF7A8A).with_alpha(0.55));
            }
            ui::bezier(
                frame,
                [p(-0.3, 0.42), p(-0.12, 0.58), p(0.12, 0.58), p(0.3, 0.42)],
                t,
                ink,
            );
        }
        Fit::Solid => {
            // Open eyes and a wide grin with teeth.
            for sx in [-1.0, 1.0] {
                frame.round_rect(
                    Rect::new(
                        c[0] + sx * 0.36 * r - 0.11 * r,
                        c[1] - 0.48 * r,
                        0.22 * r,
                        0.36 * r,
                    ),
                    0.11 * r,
                    ink,
                );
            }
            let m = Rect::new(c[0] - 0.58 * r, c[1] + 0.08 * r, 1.16 * r, 0.52 * r);
            frame.round_rect(m, 0.26 * r, ink);
            frame.round_rect(
                Rect::new(m.x + 0.1 * r, m.y + 0.04 * r, m.w - 0.2 * r, 0.16 * r),
                0.06 * r,
                Color::WHITE,
            );
        }
        Fit::Spicy => {
            // Squeezed eyes, open mouth with the tongue out, a sweat drop.
            for sx in [-1.0, 1.0] {
                ui::polyline(
                    frame,
                    &[p(sx * 0.62, -0.42), p(sx * 0.3, -0.25), p(sx * 0.62, -0.1)],
                    t,
                    ink,
                );
            }
            let m = Rect::new(c[0] - 0.36 * r, c[1] + 0.1 * r, 0.72 * r, 0.5 * r);
            frame.round_rect(m, 0.22 * r, ink);
            frame.round_rect(
                Rect::new(c[0] - 0.22 * r, c[1] + 0.36 * r, 0.44 * r, 0.42 * r),
                0.2 * r,
                Color::hex(0xFF5C7C),
            );
            frame.round_rect(
                Rect::new(c[0] + 0.62 * r, c[1] - 0.95 * r, 0.3 * r, 0.42 * r),
                0.15 * r,
                Color::hex(0x5DADEC),
            );
        }
    }
}

/// A band across the top of a rounded panel (its header): rounded at the
/// two top corners only. Drawn without overlaps, so a translucent colour
/// stays even.
fn top_band(frame: &mut Frame<'_>, r: Rect, radius: f32, color: Color) {
    let rad = radius.min(r.h);
    frame.set_clip(Some(Rect::new(r.x, r.y, r.w, rad)));
    frame.round_rect(Rect::new(r.x, r.y, r.w, rad * 2.0), rad, color);
    frame.set_clip(None);
    frame.rect(Rect::new(r.x, r.y + rad, r.w, r.h - rad), color);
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

/// The OVERALL SKILL graph: the profile's Overall after each recent play,
/// its range labelled, the last point marked; a "someone else?" note when
/// the last play was held.
fn draw_skill_line(
    frame: &mut Frame<'_>,
    f: &crate::theme::Fonts,
    bx: Rect,
    v: &[f64],
    held: bool,
) {
    let inner = Rect::new(
        bx.x + 44.0,
        bx.y + 12.0,
        bx.w - 58.0,
        bx.h - 24.0 - if held { 22.0 } else { 0.0 },
    );
    let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (lo, hi) = if hi - lo < 1.0 {
        let m = 0.5 * (lo + hi);
        (m - 0.5, m + 0.5)
    } else {
        (lo, hi)
    };
    let y_of = |x: f64| inner.y + inner.h * (1.0 - ((x - lo) / (hi - lo)) as f32);
    let x_of = |i: usize| {
        if v.len() < 2 {
            inner.x + inner.w
        } else {
            inner.x + inner.w * i as f32 / (v.len() - 1) as f32
        }
    };
    let muted = pal().text.with_alpha(0.55);
    for (val, y) in [(hi, inner.y), (lo, inner.y + inner.h)] {
        ui::label(
            frame,
            f.bold,
            &format!("{val:.1}"),
            bx.x + 10.0,
            y,
            12.0,
            muted,
            Align::Left,
        );
        frame.rect(
            Rect::new(inner.x, y, inner.w, 1.0),
            Color::WHITE.with_alpha(0.08),
        );
    }
    for w in 1..v.len() {
        let (a, b) = ([x_of(w - 1), y_of(v[w - 1])], [x_of(w), y_of(v[w])]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        frame.shape(
            stepcraft_render::Shape::White,
            [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
            [len + 1.0, 3.0],
            dy.atan2(dx),
            pal().accent,
            stepcraft_render::Blend::Alpha,
        );
    }
    if let Some(&last) = v.last() {
        let c = [x_of(v.len() - 1), y_of(last)];
        frame.round_rect(
            Rect::new(c[0] - 5.0, c[1] - 5.0, 10.0, 10.0),
            5.0,
            pal().highlight_end,
        );
    }
    if held {
        ui::spaced(
            frame,
            f.xbold,
            "LOOKS LIKE SOMEONE ELSE? \u{b7} NOT COUNTED YET",
            bx.x + bx.w * 0.5,
            bx.y + bx.h - 14.0,
            11.0,
            1.5,
            Color::hex(0xFFD23F),
            Align::Center,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_average_error_says_which_side() {
        let label = |o: &[f32]| TimingStats::new(o).error_label();
        assert_eq!(label(&[20.0, 22.0, -10.0]), "20 ms late");
        assert_eq!(label(&[-20.0, -22.0, 10.0]), "20 ms early");
        assert_eq!(label(&[-20.0, 20.0]), "20 ms");
        assert_eq!(label(&[0.0, 0.0]), "0 ms");
    }

    /// The verdict for `actual` where `expected` was expected (percent).
    fn verdict(expected: f64, actual: f64) -> usize {
        let before = stepcraft_gameplay::skill::Skill {
            top: 0.96,
            ..stepcraft_gameplay::skill::Skill::starting(8.2)
        };
        // The chart on which that is the expected score.
        let level = (0..2000)
            .map(|i| f64::from(i) * 0.01)
            .find(|l| before.expected(*l) * 100.0 <= expected)
            .unwrap();
        let change = SkillChange {
            before,
            after: before,
            held: false,
            level,
            expected: expected / 100.0,
            windows: crate::moments::RULER,
            song: (0.0, 0.0, 0.0),
            history: Vec::new(),
            played: SongPlayed {
                level: (level, level, level),
                accuracy: actual / 100.0,
                windows: crate::moments::RULER,
            },
        };
        expected_band(change.vs_expected(actual / 100.0))
    }

    #[test]
    fn ten_points_over_the_expected_score_is_a_peak() {
        // Lee's example, which read STRONG.
        assert_eq!(verdict(81.71, 93.88), 4);
        assert_eq!(verdict(70.0, 80.0), 4);
        assert_eq!(verdict(70.0, 79.0), 3);
        assert_eq!(verdict(70.0, 74.0), 2);
        assert_eq!(verdict(45.0, 56.0), 4);
        // Little is left above 90%: half of it is a peak.
        assert_eq!(verdict(90.0, 95.1), 4);
        assert_eq!(verdict(90.0, 94.0), 3);
        assert_eq!(verdict(90.0, 92.0), 2);
        // Under the expected score, levels decide as before.
        assert_eq!(verdict(80.0, 80.0), 2);
        assert_eq!(verdict(80.0, 73.0), 1);
        assert_eq!(verdict(80.0, 50.0), 0);
    }

    #[test]
    fn the_expected_line_sits_in_the_lit_segment() {
        assert_eq!(expected_mark(0.0), (2, 0.5));
        assert_eq!(expected_mark(-1.0), (1, 0.5));
        assert_eq!(expected_mark(0.5), (2, 1.0));
        assert_eq!(expected_mark(1.75), (4, 0.25));
        // Past the ends it stops at the end.
        assert_eq!(expected_mark(-9.0), (0, 0.0));
        assert_eq!(expected_mark(9.0), (4, 1.0));
    }

    #[test]
    fn timing_stats() {
        let t = TimingStats::new(&[-10.0, 0.0, 4.0, 12.0, 30.0, -80.0]);
        assert_eq!(t.hits, 6);
        // |x| sorted: 0, 4, 10, 12, 30, 80 -> median (10 + 12) / 2.
        assert!((t.median_abs_ms - 11.0).abs() < 1e-4);
        assert!((t.mean_ms - (-44.0 / 6.0)).abs() < 1e-4);
        assert_eq!(t.mean_label(), "7 ms early");
        // -80 is off the chart; the rest land in their 5 ms bins.
        assert_eq!(t.bins.iter().sum::<u32>(), 5);
        assert_eq!(t.bins[10], 1); // 0
        assert_eq!(t.bins[8], 1); // -10
        assert_eq!(t.bins[11], 1); // 4 -> +5
        assert_eq!(t.bins[12], 1); // 12 -> +10
        assert_eq!(t.bins[16], 1); // 30
        assert_eq!(TimingStats::new(&[]).hits, 0);
        assert_eq!(TimingStats::new(&[0.4, -0.3]).mean_label(), "on time");
        assert_eq!(TimingStats::new(&[6.0]).mean_label(), "6 ms late");
    }

    #[test]
    fn quarters_of_a_song() {
        use TapJudgment as J;
        let step = |t: f64, j| StepLog::tap(t, (t * 48.0) as i32, 0, j, None);
        let events = [
            step(10.0, J::Marvelous),
            step(12.0, J::Miss),
            // A jump counts as its worse arrow.
            step(50.0, J::Marvelous),
            step(50.0, J::Perfect),
            step(90.0, J::Marvelous),
        ];
        let parts = accuracy_in_parts(&events, 90.0);
        assert_eq!(parts, [Some(0.5), None, Some(2.0 / 3.0), Some(1.0)]);
        assert_eq!(accuracy_in_parts(&[], 90.0), [None; 4]);
    }

    #[test]
    fn grouping() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1215), "1,215");
        assert_eq!(group(1_234_567), "1,234,567");
    }
}
