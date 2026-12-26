//! Settings (Unlocked launcher only): audio, video, song folders, the song
//! pack optimizer, controls, mice / spinner, theme (note skins per player
//! with a live preview, judgment graphic, fonts, player and theme colours as
//! hex), lights outputs and the offset tester. Every change goes through the
//! config store (the same get/set-by-path API the MCP server uses) and is
//! applied at once.
//!
//! Navigation: Up/Down pick a tab on the left; Right or Start enters it.
//! In a tab, Up/Down pick a row, Left/Right change its value (hold to
//! repeat), Start activates (buttons, remove, "+ Add" binding). Back returns
//! to the tabs, then to the launcher. Everything is clickable too; the scroll
//! wheel scrolls long lists; right click is Back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::json;
use stepcraft_config::bindings::{
    Action, Binding, BindingLayer, Control, DeviceKey, PlayerBinding,
};
use stepcraft_config::{
    assets, AccuracyPosition, CoachVoice, HeavyPresets, JudgeTiming, LightsDriver, MenuStyle,
    OptimizerVideo, Quality, Resolution, SongBackground, SpinAxis, SpinDevice, TargetFps,
    ThemeColors, UpdateMode, VisualizerKind, VisualizerPresets, VisualizerResolution,
};
use stepcraft_input::{control_name, known_device, DeviceInfo};
use stepcraft_pack_optimizer::job::{self, Phase};
use stepcraft_pack_optimizer::{Kind as FileKind, Totals};
use stepcraft_render::{
    dance_rotation, Align, Color, Explosion, Frame, HoldState, LaneView, NoteKind, NoteView,
    NotefieldView, Quant, Rect,
};

use super::Next;
use crate::app::{Ctx, Input, Request, TextKey};
use crate::pace::Detail;
use crate::theme::{self, pal, H, W};
use crate::ui::{self, hit, Dir};

// Layout from the Settings mockup: section list on the left, one big
// panel on the right, key hints along the bottom.
const TABS_X: f32 = 64.0;
const TABS_W: f32 = 360.0;
const TOP: f32 = 140.0;
const TAB_H: f32 = 54.0;
const TAB_GAP: f32 = 8.0;
const PANEL: Rect = Rect {
    x: 464.0,
    y: TOP,
    w: W - 64.0 - 464.0,
    h: H - 110.0 - TOP,
};
const CONTENT_X: f32 = PANEL.x + 40.0;
const CONTENT_W: f32 = PANEL.w - 80.0;
const ROW_H: f32 = 66.0;
const ROW_GAP: f32 = 10.0;
const BOTTOM: f32 = PANEL.y + PANEL.h - 28.0;
/// Height of the XInput note box under the Controls rows.
const NOTE_H: f32 = 124.0;
const REPEAT_DELAY: f64 = 0.38;
const REPEAT_EVERY: f64 = 0.05;
/// Press-to-bind waits this long.
const LISTEN_SECS: f64 = 6.0;
/// Width of the note skin preview on the right of the Theme rows.
const PREVIEW_W: f32 = 400.0;
/// Height of the live lights diagram under the Lights rows.
const LIGHTS_H: f32 = 166.0;
/// Seconds the Settings test pattern runs.
const TEST_SECS: f32 = 6.0;
/// Height of the optimizer's progress / result card under its rows.
const OPT_H: f32 = 330.0;
/// Settings > Report a problem: the report's card, its lines and their size.
const REPORT_H: f32 = 316.0;
const REPORT_LINES: usize = 11;
const REPORT_LINE_H: f32 = 23.0;
const REPORT_CHARS: usize = 125;

/// Settings tabs, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Audio,
    Video,
    Library,
    Controls,
    Mice,
    Theme,
    Lights,
    Offset,
    /// Menu style (modern launcher or traditional) and default speeds.
    Menus,
    /// The song pack optimizer.
    Optimize,
    /// Songs whose steps are off the music.
    Timing,
    /// Automatic updates.
    Updates,
    /// Where everything is saved, and how to back it up.
    Data,
    /// "Report a problem": a report to read, then GitHub's form.
    Report,
}

const TABS: [Tab; 14] = [
    Tab::Controls,
    Tab::Offset,
    Tab::Video,
    Tab::Menus,
    Tab::Audio,
    Tab::Library,
    Tab::Optimize,
    Tab::Timing,
    Tab::Theme,
    Tab::Lights,
    Tab::Mice,
    Tab::Updates,
    Tab::Data,
    Tab::Report,
];

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Audio => "Audio",
            Tab::Video => "Display",
            Tab::Library => "Songs",
            Tab::Controls => "Controls",
            Tab::Mice => "Controllers & mice",
            Tab::Theme => "Theme",
            Tab::Lights => "Lights",
            Tab::Offset => "Timing offset",
            Tab::Menus => "Game & menus",
            Tab::Optimize => "Optimize packs",
            Tab::Timing => "Song timing",
            Tab::Updates => "Updates",
            Tab::Data => "Your data",
            Tab::Report => "Report a problem",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowId {
    MenuSounds,
    LauncherMusic,
    ResultsMusic,
    CoachVoice,
    AudioDevice,
    AudioBuffer,
    GlobalOffset,
    VisualOffset,
    OffsetTester,
    Fullscreen,
    Vsync,
    Resolution,
    Quality,
    SongBackground,
    /// `video.visualizer` and the projectM preset rotation.
    Visualizer,
    VisualizerPresets,
    VisualizerShuffle,
    VisualizerSeconds,
    /// `video.target_fps`.
    TargetFps,
    /// `video.visualizer_resolution`.
    VisResolution,
    /// `video.visualizer_heavy`.
    HeavyPresets,
    /// `video.fps_warning`.
    FpsWarning,
    /// `video.auto_detail`.
    AutoDetail,
    /// Run the visualizer benchmark.
    VisBench,
    AccuracyPosition,
    /// `video.fast_slow`.
    FastSlow,
    /// `video.fast_slow_size`, `_height` and `_spread`.
    FastSlowSize,
    FastSlowHeight,
    FastSlowSpread,
    /// CoinOps export (logos and attract videos for every preset).
    CoinOps,
    /// `gameplay.timing`.
    JudgeTiming,
    /// `launcher.menu_style`.
    MenuStyle,
    /// `launcher.show_guest`.
    ShowGuest,
    /// `launcher.kiosk_idle_seconds`.
    KioskIdle,
    /// `update.mode`.
    UpdateMode,
    /// Check / download / restart to install.
    UpdateNow,
    /// `launcher.default_speed_p1..p4` (0-based player).
    DefaultSpeed(u8),
    Root(usize),
    /// A `--songs` folder from the command line (shown, not editable).
    ExtraRoot(usize),
    AddRoot,
    /// `library.hide_songs_without_audio`.
    HideNoAudio,
    /// `library.merge_pack_volumes`.
    MergeVolumes,
    Rescan,
    CtlSlot,
    CtlLayer,
    CtlAction(Action),
    CtlReset,
    /// `input.raw_hid` (Windows only).
    RawHid,
    /// Which player a connected controller plays as (index in `ctx.devices`).
    Device(usize),
    Mouse(usize),
    MouseSpeed(usize),
    MouseAxis(usize),
    MouseInvert(usize),
    Stale(usize),
    /// Note skin of player 1-4.
    NoteSkin(u8),
    Judgment,
    /// Font role: 0 heading, 1 body, 2 numbers.
    Font(u8),
    LightsEnabled,
    LightsAhead,
    /// A configured lights output.
    LightsOut(usize),
    LightsAdd,
    LightsTest,
    /// Player colour, 1-4.
    PlayerColor(u8),
    /// Theme colour: index into [`ThemeColors::KEYS`].
    ThemeColor(usize),
    ResetColors,
    /// Optimizer: the pack, video / images / audio choices, and the job's
    /// buttons.
    OptPack,
    OptVideo,
    OptImages,
    OptAudio,
    OptStart,
    OptCancel,
    OptApply,
    OptDiscard,
    /// Pick up a finished copy left by an earlier run.
    OptAdopt,
    /// Forget a job that is over.
    OptClear,
    /// Song timing: check the songs, stop, use the corrections or not.
    TimingCheck,
    TimingStop,
    TimingFix,
    TimingUndo,
    /// Your data: open the folder.
    DataFolder,
    /// Report a problem: open the form, the ideas form, the log in or out,
    /// the page of the report shown.
    ReportSend,
    ReportIdea,
    ReportLog,
    ReportPage,
    /// The songs that came with the game (Songs tab).
    IncludedSongs,
    /// Open the list of places with song packs in the browser.
    MoreSongs,
    Info,
}

impl RowId {
    /// Config path of a colour row.
    fn color_path(self) -> Option<String> {
        match self {
            RowId::PlayerColor(p) => Some(format!("settings.theme.players.p{p}")),
            RowId::ThemeColor(i) => ThemeColors::KEYS
                .get(i)
                .map(|(k, _, _)| format!("settings.theme.colors.{k}")),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// ◀ value ▶
    Value { value: String, dec: bool, inc: bool },
    /// A button on the right.
    Button { label: String },
    /// Text with a Remove button.
    Item { value: String },
    /// Binding chips plus "+ Add".
    Bindings { chips: Vec<String>, fallback: bool },
    /// Text being typed.
    Entry { value: String },
    /// Plain information.
    Info { value: String },
    /// A colour swatch with its hex value and an Edit button.
    Swatch { hex: String, color: Color },
    /// A song folder card: number, path, kind, songs, status and (unless
    /// `fixed`) move up / move down / Remove buttons.
    Folder {
        n: usize,
        path: String,
        kind: String,
        count: String,
        status: String,
        status_color: Color,
        fixed: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct Row {
    id: RowId,
    label: String,
    kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Tabs,
    Rows,
}

struct Listen {
    action: Action,
    since: f64,
}

/// A pack's sizes by kind, read on a worker thread.
type ScanSlot = Arc<Mutex<Option<Result<HashMap<FileKind, Totals>, String>>>>;

/// Settings > Optimize packs: the packs and the selected one's size.
#[derive(Default)]
struct OptState {
    /// Packs in the song folders (read when the tab opens).
    packs: Option<Vec<job::Pack>>,
    /// The selected pack's folder.
    sel: Option<PathBuf>,
    /// `sel`'s sizes.
    scan: Option<(PathBuf, ScanSlot)>,
    /// For `sel`: a finished copy is waiting, another process is writing one.
    waiting: Option<(PathBuf, bool, bool)>,
    checked_at: f64,
    /// A job is shown (its card sits under the rows).
    live: bool,
}

/// Hits by simfile hash, read on a worker thread.
type HitsSlot = Arc<Mutex<Option<HashMap<String, stepcraft_sync::Hits>>>>;

/// Settings > Song timing: the results as last summed up.
#[derive(Default)]
struct TimingState {
    report: Option<crate::timing::Report>,
    /// The play log's opinion, once read.
    hits: Option<HitsSlot>,
    checked_at: f64,
}

/// Settings > Report a problem: the report as shown.
struct ReportState {
    report: crate::report::Report,
    lines: Vec<String>,
    page: usize,
}

impl ReportState {
    fn pages(&self) -> usize {
        self.lines.len().div_ceil(REPORT_LINES).max(1)
    }
}

pub struct SettingsScreen {
    tab: usize,
    column: Column,
    row: usize,
    /// Sub-cursor in a bindings row (chip index; == chips.len() is "+ Add").
    sub: usize,
    /// Repeats of the click being held on a value's arrows.
    held_steps: u32,
    scroll: usize,
    slot: u8,
    layer: BindingLayer,
    listen: Option<Listen>,
    /// Text being typed: a folder (Library "+ Add folder") or a colour.
    entry: Option<String>,
    /// The row the text goes to (`AddRoot` or a colour row).
    entry_row: RowId,
    devices: Vec<(Option<String>, String)>,
    message: Option<(String, f64, bool)>,
    confirm_reset: bool,
    repeat: Option<(Action, f64, u32)>,
    /// Bindings chip rects from the last draw (hit-testing needs measured text).
    chip_cache: std::cell::RefCell<Vec<(RowId, Vec<Rect>)>>,
    opt: OptState,
    timing: TimingState,
    /// Put together when its tab opens.
    report: Option<ReportState>,
    /// The player left the log out.
    report_no_log: bool,
    now: f64,
    /// A CoinOps export running in the background.
    coinops: Option<crate::coinops::Background>,
}

impl SettingsScreen {
    pub fn new(ctx: &mut Ctx, tab: Option<Tab>) -> Self {
        let mut devices = vec![(None, "System default".to_string())];
        match stepcraft_audio::list_output_devices() {
            Ok(list) => devices.extend(list.into_iter().map(|d| {
                let name = if d.is_default {
                    format!("{} (default)", d.name)
                } else {
                    d.name
                };
                (Some(d.id), name)
            })),
            Err(e) => log::warn!("audio devices: {e}"),
        }
        let tab = tab
            .and_then(|t| TABS.iter().position(|x| *x == t))
            .unwrap_or(0);
        SettingsScreen {
            tab,
            column: Column::Tabs,
            row: 0,
            sub: 0,
            scroll: 0,
            slot: 1,
            layer: BindingLayer::Game,
            listen: None,
            entry: None,
            entry_row: RowId::AddRoot,
            devices,
            message: None,
            confirm_reset: false,
            held_steps: 0,
            repeat: None,
            chip_cache: Default::default(),
            opt: OptState::default(),
            timing: TimingState::default(),
            report: None,
            report_no_log: false,
            now: ctx.now,
            coinops: None,
        }
    }

    fn tab(&self) -> Tab {
        TABS[self.tab]
    }

    /// Settings > Display > CoinOps: export every preset in the background.
    fn start_coinops(&mut self, ctx: &Ctx) {
        if self.coinops.is_some() {
            self.say("A CoinOps export is already running", false);
            return;
        }
        match crate::coinops::Background::spawn(ctx.store.dir(), &ctx.args.songs) {
            Ok(b) => {
                self.say(
                    format!("Exporting CoinOps logos and videos to {}", b.out.display()),
                    false,
                );
                self.coinops = Some(b);
            }
            Err(e) => self.say(format!("CoinOps export: {e:#}"), true),
        }
    }

    fn say(&mut self, msg: impl Into<String>, error: bool) {
        self.message = Some((msg.into(), self.now, error));
    }

    /// Stores a value through the config API; shows the error if refused.
    fn set(&mut self, ctx: &mut Ctx, path: &str, v: serde_json::Value) -> bool {
        match ctx.store.set(path, v) {
            Ok(_) => true,
            Err(e) => {
                self.say(e.to_string(), true);
                false
            }
        }
    }

    // ---- rows -------------------------------------------------------------------------

    fn rows(&self, ctx: &Ctx) -> Vec<Row> {
        let m = ctx.store.machine();
        let s = ctx.store.settings();
        let on_off = |b: bool| if b { "On" } else { "Off" }.to_string();
        let v = |value: String| Kind::Value {
            value,
            dec: true,
            inc: true,
        };
        let row = |id, label: &str, kind| Row {
            id,
            label: label.to_string(),
            kind,
        };
        match self.tab() {
            Tab::Audio => {
                let dev = self
                    .devices
                    .iter()
                    .find(|(id, _)| *id == m.audio.device)
                    .map_or_else(
                        || m.audio.device.clone().unwrap_or_default(),
                        |d| d.1.clone(),
                    );
                let pct = |v: u8| {
                    if v == 0 {
                        "Off".to_string()
                    } else {
                        format!("{v}%")
                    }
                };
                let buf = if m.audio.buffer_size == 0 {
                    "Driver default".to_string()
                } else {
                    format!("{} frames", m.audio.buffer_size)
                };
                vec![
                    row(RowId::AudioDevice, "Output device", v(dev)),
                    row(RowId::AudioBuffer, "Buffer", v(buf)),
                    row(
                        RowId::GlobalOffset,
                        "Global offset",
                        v(format!("{:+.0} ms", m.audio.global_offset_ms)),
                    ),
                    row(
                        RowId::VisualOffset,
                        "Visual offset",
                        v(format!("{:+.0} ms", m.audio.visual_offset_ms)),
                    ),
                    row(
                        RowId::MenuSounds,
                        "Menu sounds",
                        v(pct(m.audio.menu_sound_volume)),
                    ),
                    row(
                        RowId::LauncherMusic,
                        "Player select music",
                        v(pct(m.audio.launcher_music_volume)),
                    ),
                    row(
                        RowId::ResultsMusic,
                        "Results music",
                        v(pct(m.audio.results_music_volume)),
                    ),
                    row(
                        RowId::CoachVoice,
                        "Coach's voice",
                        v(match m.audio.coach_voice {
                            CoachVoice::Full => "Full".into(),
                            CoachVoice::Less => "Less".into(),
                            CoachVoice::Off => "Off (words only)".into(),
                        }),
                    ),
                    row(
                        RowId::OffsetTester,
                        "Find your offset",
                        Kind::Button {
                            label: "Offset tester".into(),
                        },
                    ),
                ]
            }
            Tab::Video => vec![
                row(
                    RowId::Fullscreen,
                    "Fullscreen",
                    v(on_off(s.video.fullscreen)),
                ),
                row(RowId::Vsync, "VSync", v(on_off(s.video.vsync))),
                row(
                    RowId::Resolution,
                    "Resolution",
                    v(m.video.resolution.to_string()),
                ),
                row(
                    RowId::Quality,
                    "Quality",
                    v(match m.video.quality {
                        Quality::High => "High: videos, visualizer and effects".into(),
                        Quality::Low => "Low: still backgrounds (Pi, TV sticks)".into(),
                    }),
                ),
                row(
                    RowId::SongBackground,
                    "Song background",
                    v(song_background_label(s.video.song_background).into()),
                ),
                row(
                    RowId::Visualizer,
                    "Visualizer",
                    v(match s.video.visualizer {
                        VisualizerKind::Projectm => {
                            "projectM (MilkDrop presets, if installed)".into()
                        }
                        VisualizerKind::BuiltIn => "Built-in lines".into(),
                    }),
                ),
                row(
                    RowId::VisualizerPresets,
                    "Visualizer presets",
                    v(match s.video.visualizer_presets {
                        VisualizerPresets::Curated => "Curated (lighter)".into(),
                        VisualizerPresets::All => "All installed".into(),
                    }),
                ),
                row(
                    RowId::VisualizerShuffle,
                    "Shuffle presets",
                    v(on_off(s.video.visualizer_shuffle)),
                ),
                row(
                    RowId::VisualizerSeconds,
                    "Preset length",
                    v(format!("{} s", s.video.visualizer_preset_seconds)),
                ),
                row(
                    RowId::TargetFps,
                    "Target frame rate",
                    v(match s.video.target_fps {
                        TargetFps::Display => match ctx.display_hz {
                            Some(hz) => format!("Display ({hz:.0} Hz)"),
                            None => "Display".into(),
                        },
                        TargetFps::Fps60 => "60 fps".into(),
                        TargetFps::Fps75 => "75 fps".into(),
                        TargetFps::Fps90 => "90 fps".into(),
                        TargetFps::Fps120 => "120 fps".into(),
                        TargetFps::Fps144 => "144 fps".into(),
                    }),
                ),
                row(
                    RowId::VisResolution,
                    "Visualizer resolution",
                    v(match s.video.visualizer_resolution {
                        VisualizerResolution::Auto => {
                            format!("Auto (up to {})", ctx.visualizer.largest_res().label())
                        }
                        VisualizerResolution::P2160 => "4K".into(),
                        VisualizerResolution::P1440 => "1440p".into(),
                        VisualizerResolution::P1080 => "1080p".into(),
                        VisualizerResolution::P720 => "720p".into(),
                        VisualizerResolution::P540 => "540p".into(),
                    }),
                ),
                row(
                    RowId::HeavyPresets,
                    "Heavy presets",
                    v(match s.video.visualizer_heavy {
                        HeavyPresets::Auto => "Auto: lighter version, else skip".into(),
                        HeavyPresets::Skip => "Skip them".into(),
                        HeavyPresets::Keep => "Keep them all".into(),
                    }),
                ),
                row(
                    RowId::AutoDetail,
                    "Hold the frame rate",
                    v(match (s.video.auto_detail, ctx.pace.detail()) {
                        (false, _) => "Off".into(),
                        (true, Detail::Full) if !ctx.pace.videos() => "On: no videos".into(),
                        (true, Detail::Full) => "On: lighter backgrounds if needed".into(),
                        (true, Detail::Light) => "On: softer visualizer".into(),
                        (true, Detail::Still) => "On: still backgrounds".into(),
                    }),
                ),
                row(
                    RowId::FpsWarning,
                    "Low frame rate warning",
                    v(on_off(s.video.fps_warning)),
                ),
                row(
                    RowId::VisBench,
                    "Benchmark visualizer",
                    Kind::Button {
                        label: match &ctx.vis_bench {
                            Some(job) if job.total > 0 => {
                                format!("Running {} / {}", job.done, job.total)
                            }
                            Some(_) => "Running...".into(),
                            None => "Run (about 30 s)".into(),
                        },
                    },
                ),
                row(
                    RowId::AccuracyPosition,
                    "Pace % in game",
                    v(match s.video.accuracy_position {
                        AccuracyPosition::Above => "Above arrows".into(),
                        AccuracyPosition::Below => "Below arrows".into(),
                        AccuracyPosition::Hidden => "Hidden".into(),
                    }),
                ),
                row(
                    RowId::FastSlow,
                    "FAST / SLOW on steps",
                    v(on_off(s.video.fast_slow)),
                ),
                row(
                    RowId::FastSlowSize,
                    "FAST / SLOW size",
                    v(format!("{}%", s.video.fast_slow_size)),
                ),
                row(
                    RowId::FastSlowHeight,
                    "FAST / SLOW height",
                    v(match s.video.fast_slow_height {
                        0 => "At the receptors".into(),
                        50 => "Halfway to the judgment".into(),
                        100 => "At the judgment".into(),
                        n => format!("{n}% of the way to the judgment"),
                    }),
                ),
                row(
                    RowId::FastSlowSpread,
                    "FAST / SLOW apart",
                    v(match s.video.fast_slow_spread {
                        0 => "Both in the middle".into(),
                        n => format!("{n}%"),
                    }),
                ),
                row(
                    RowId::CoinOps,
                    "CoinOps logos and 30 s videos",
                    Kind::Button {
                        label: if self.coinops.is_some() {
                            "Exporting...".into()
                        } else {
                            "Export".into()
                        },
                    },
                ),
            ],
            Tab::Library => {
                let infos = &ctx.library.roots;
                let folder = |n: usize, shown: String, full: std::path::PathBuf, fixed: bool| {
                    let info = infos.iter().find(|i| i.path == full);
                    let (count, status, status_color) = match info {
                        Some(i) if i.found => (
                            plural(i.songs, "song"),
                            "Up to date".to_string(),
                            pal().judgment_great,
                        ),
                        Some(_) => (
                            "\u{2014}".to_string(),
                            "Not found".to_string(),
                            pal().judgment_miss,
                        ),
                        None => (
                            "\u{2014}".to_string(),
                            "Not scanned".to_string(),
                            pal().judgment_perfect,
                        ),
                    };
                    let mut kind = folder_kind(&shown).to_string();
                    if fixed {
                        kind.push_str(" \u{b7} from the command line");
                    }
                    if let Some(i) = info.filter(|i| i.duplicates > 0) {
                        kind =
                            format!("{kind} \u{b7} {} hidden", plural(i.duplicates, "duplicate"));
                    }
                    if let Some(i) = info.filter(|i| i.missing_audio > 0) {
                        kind = format!("{kind} \u{b7} {} missing audio", i.missing_audio);
                    }
                    Kind::Folder {
                        n,
                        path: shown,
                        kind,
                        count,
                        status,
                        status_color,
                        fixed,
                    }
                };
                let dir = ctx.store.dir().to_path_buf();
                let mut rows: Vec<Row> = m
                    .library
                    .song_roots
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        row(
                            RowId::Root(i),
                            "",
                            folder(i + 1, r.clone(), dir.join(r), false),
                        )
                    })
                    .collect();
                let n0 = rows.len();
                for (i, extra) in ctx.args.songs.iter().enumerate() {
                    rows.push(row(
                        RowId::ExtraRoot(i),
                        "",
                        folder(n0 + i + 1, extra.display().to_string(), extra.clone(), true),
                    ));
                }
                // The songs that came with the game: always there, always last.
                if let Some(dir) = crate::assets::included_songs() {
                    if let Some(i) = infos.iter().find(|i| i.path == dir) {
                        let mut kind = "In the game's own folder".to_string();
                        if i.duplicates > 0 {
                            kind.push_str(&format!(
                                " \u{b7} {} hidden",
                                plural(i.duplicates, "duplicate")
                            ));
                        }
                        rows.push(row(
                            RowId::IncludedSongs,
                            "",
                            Kind::Folder {
                                n: n0 + ctx.args.songs.len() + 1,
                                path: "Songs that came with StepStream".into(),
                                kind,
                                count: plural(i.songs, "song"),
                                status: "Up to date".into(),
                                status_color: pal().judgment_great,
                                fixed: true,
                            },
                        ));
                    }
                }
                rows.push(
                    match self
                        .entry
                        .as_ref()
                        .filter(|_| self.entry_row == RowId::AddRoot)
                    {
                        Some(t) => row(
                            RowId::AddRoot,
                            "New folder",
                            Kind::Entry { value: t.clone() },
                        ),
                        None => row(
                            RowId::AddRoot,
                            "",
                            Kind::Button {
                                label: "+ Add folder\u{2026}".into(),
                            },
                        ),
                    },
                );
                let missing = ctx.library.stats.missing_audio;
                rows.push(row(
                    RowId::HideNoAudio,
                    "Songs without audio",
                    v(match (m.library.hide_songs_without_audio, missing) {
                        (true, 0) => "Hidden".into(),
                        (true, n) => format!("Hidden ({n})"),
                        (false, 0) => "Shown".into(),
                        (false, n) => format!("Shown ({n}, won't play)"),
                    }),
                ));
                rows.push(row(
                    RowId::MergeVolumes,
                    "Pack volumes",
                    v(if m.library.merge_pack_volumes {
                        "One group per series".into()
                    } else {
                        "A group each".into()
                    }),
                ));
                rows.push(row(
                    RowId::Rescan,
                    "Look for new and changed songs",
                    Kind::Button {
                        label: "Rescan now".into(),
                    },
                ));
                rows.push(row(
                    RowId::MoreSongs,
                    "Places to download song packs",
                    Kind::Button {
                        label: "Find more songs".into(),
                    },
                ));
                rows
            }
            Tab::Controls => {
                let mut rows = vec![
                    row(RowId::CtlSlot, "Mapping slot", v(format!("P{}", self.slot))),
                    row(
                        RowId::CtlLayer,
                        "Layer",
                        v(match self.layer {
                            BindingLayer::Game => "Game (in a song)".into(),
                            BindingLayer::Menu => "Menu (wheel and launcher)".into(),
                        }),
                    ),
                ];
                for a in self.actions() {
                    let list = self.bindings(ctx, a);
                    let fallback = list.is_empty() && self.layer == BindingLayer::Menu;
                    rows.push(row(
                        RowId::CtlAction(a),
                        action_label(a),
                        Kind::Bindings {
                            chips: list
                                .iter()
                                .map(|b| binding_label(ctx, &b.binding))
                                .collect(),
                            fallback,
                        },
                    ));
                }
                rows.push(row(
                    RowId::CtlReset,
                    "All slots and layers",
                    Kind::Button {
                        label: if self.confirm_reset {
                            "Really reset?".into()
                        } else {
                            "Reset to defaults".into()
                        },
                    },
                ));
                if cfg!(windows) {
                    rows.push(row(
                        RowId::RawHid,
                        "Read pads with raw HID",
                        v(if s.input.raw_hid {
                            "On (Raw Input; XInput and gamepads stay SDL)".into()
                        } else {
                            "Off (SDL reads every device)".into()
                        }),
                    ));
                }
                rows
            }
            Tab::Mice => {
                let mut players = Vec::new();
                for (i, d) in ctx.devices.iter().enumerate() {
                    if d.key == DeviceKey::Keyboard {
                        continue;
                    }
                    if players.is_empty() {
                        players.push(row(
                            RowId::Info,
                            "",
                            Kind::Info {
                                value: "Which player each controller plays as. Dance pads take P1, P2, ...; PactoTech encoders keep their own order and share players with pads; other gamepads take the first player no pad or encoder holds. \u{25C0} \u{25B6} to change.".into(),
                            },
                        ));
                    }
                    let choice = DeviceChoice::of(s.input.device_rule(d.vid, d.pid, &d.os_name));
                    let player = d.player.map_or("—".to_string(), |p| format!("P{p}"));
                    let value = match d.role {
                        stepcraft_input::Role::Bindings => "Placed by its bindings".to_string(),
                        r => format!("{player} \u{b7} {}", r.label()),
                    };
                    let value = match choice {
                        DeviceChoice::Auto => format!("{value} (auto)"),
                        c => format!("{value} \u{b7} set: {}", c.label()),
                    };
                    players.push(row(
                        RowId::Device(i),
                        &d.name,
                        Kind::Value {
                            value,
                            dec: true,
                            inc: true,
                        },
                    ));
                }
                let mut rows = vec![row(
                    RowId::Info,
                    "",
                    Kind::Info {
                        value: "Mark a trackball or spinner and it spins the song wheel (with momentum) instead of moving the pointer. Other mice stay normal.".into(),
                    },
                )];
                for (i, mouse) in ctx.mice.iter().enumerate() {
                    let spin = s
                        .input
                        .spin_device(mouse.vid, mouse.pid)
                        .filter(|_| mouse.has_ids());
                    let value = match (mouse.has_ids(), spin) {
                        (false, _) => "No USB id: can't be a spinner".to_string(),
                        (true, Some(_)) => "Spinner: spins the song wheel".to_string(),
                        (true, None) => "Pointer (normal mouse)".to_string(),
                    };
                    rows.push(row(
                        RowId::Mouse(i),
                        &mouse.to_string(),
                        Kind::Value {
                            value,
                            dec: mouse.has_ids(),
                            inc: mouse.has_ids(),
                        },
                    ));
                    if let Some(d) = spin {
                        rows.push(row(
                            RowId::MouseSpeed(i),
                            "    Speed",
                            v(format!("{:.2} rows per 100 counts", d.speed)),
                        ));
                        rows.push(row(
                            RowId::MouseAxis(i),
                            "    Axis",
                            v(match d.axis {
                                SpinAxis::X => "Horizontal (X)".into(),
                                SpinAxis::Y => "Vertical (Y)".into(),
                            }),
                        ));
                        rows.push(row(
                            RowId::MouseInvert(i),
                            "    Invert",
                            v(on_off(d.invert)),
                        ));
                    }
                }
                for (i, d) in s.input.spin_devices.iter().enumerate() {
                    if !ctx.mice.iter().any(|m| m.vid == d.vid && m.pid == d.pid) {
                        rows.push(row(
                            RowId::Stale(i),
                            "Not connected",
                            Kind::Item {
                                value: format!("Spinner {:04X}:{:04X}", d.vid, d.pid),
                            },
                        ));
                    }
                }
                if ctx.mice.is_empty() {
                    rows.clear();
                    let why = if cfg!(target_os = "linux") {
                        "No mice found. On Linux the spinner reads /dev/input/event*: add your user to the 'input' group."
                    } else if cfg!(windows) {
                        "No mice found."
                    } else {
                        "Per-mouse input is not available on this platform yet."
                    };
                    rows.push(row(RowId::Info, "", Kind::Info { value: why.into() }));
                }
                players.extend(rows);
                players
            }
            Tab::Theme => {
                let swatch = |id: RowId, label: &str, c: stepcraft_config::Rgb| -> Row {
                    match &self.entry {
                        Some(t) if self.entry_row == id => {
                            row(id, label, Kind::Entry { value: t.clone() })
                        }
                        _ => row(
                            id,
                            label,
                            Kind::Swatch {
                                hex: c.to_string(),
                                color: theme::rgb8(c.bytes()),
                            },
                        ),
                    }
                };
                let skins = ctx.store.noteskins();
                let skin_label = |name: &str| {
                    skins
                        .iter()
                        .find(|k| k.name.eq_ignore_ascii_case(name))
                        .map_or_else(|| name.to_string(), |k| k.label.clone())
                };
                let mut rows = vec![row(
                    RowId::NoteSkin(1),
                    "Note skin",
                    v(skin_label(&s.gameplay.noteskin)),
                )];
                for p in 2..=ctx.args.pads.players() {
                    let own = match p {
                        2 => &s.gameplay.noteskin_p2,
                        3 => &s.gameplay.noteskin_p3,
                        _ => &s.gameplay.noteskin_p4,
                    };
                    rows.push(row(
                        RowId::NoteSkin(p),
                        &format!("    Player {p}"),
                        v(own
                            .as_deref()
                            .map_or_else(|| "Same as player 1".to_string(), skin_label)),
                    ));
                }
                rows.push(row(
                    RowId::Judgment,
                    "Judgment graphic",
                    v(s.theme
                        .judgment
                        .clone()
                        .unwrap_or_else(|| "Built in (text)".into())),
                ));
                let fonts = &s.theme.fonts;
                for (k, (label, cur)) in [
                    ("Heading font", &fonts.heading),
                    ("Body font", &fonts.body),
                    ("Number font", &fonts.numbers),
                ]
                .into_iter()
                .enumerate()
                {
                    rows.push(row(
                        RowId::Font(k as u8),
                        label,
                        v(cur.clone().unwrap_or_else(|| "Built in".into())),
                    ));
                }
                for (k, c) in s
                    .theme
                    .players
                    .all()
                    .into_iter()
                    .enumerate()
                    .take(ctx.args.pads.players().into())
                {
                    rows.push(swatch(
                        RowId::PlayerColor(k as u8 + 1),
                        &format!("Player {}", k + 1),
                        c,
                    ));
                }
                for (i, (key, _, _)) in ThemeColors::KEYS.iter().enumerate() {
                    let c = s.theme.colors.get(key).unwrap_or(stepcraft_config::Rgb(0));
                    rows.push(swatch(RowId::ThemeColor(i), &color_label(key), c));
                }
                rows.push(row(
                    RowId::ResetColors,
                    if self.confirm_reset {
                        "Press again to reset every colour"
                    } else {
                        "All colours"
                    },
                    Kind::Button {
                        label: "Reset to defaults".into(),
                    },
                ));
                rows
            }
            Tab::Lights => {
                let st = ctx.lights.status();
                let mut rows = vec![
                    row(RowId::LightsEnabled, "Lights", v(on_off(m.lights.enabled))),
                    row(
                        RowId::LightsAhead,
                        "Light arrows ahead",
                        v(format!("{} ms", m.lights.ahead_ms)),
                    ),
                ];
                rows.push(row(
                    RowId::LightsTest,
                    "Every light in turn, then all on",
                    Kind::Button {
                        label: if st.testing_s > 0.0 {
                            format!("Testing\u{2026} {:.0} s", st.testing_s.ceil())
                        } else {
                            "Test pattern".into()
                        },
                    },
                ));
                for (i, d) in m.lights.drivers.iter().enumerate() {
                    let state = match st.outputs.get(i) {
                        Some(o) if o.connected => " \u{b7} sending".to_string(),
                        Some(o) => o
                            .error
                            .as_ref()
                            .map_or_else(String::new, |e| format!(" \u{b7} {e}")),
                        None => String::new(),
                    };
                    rows.push(row(
                        RowId::LightsOut(i),
                        &format!("Output {}", i + 1),
                        Kind::Item {
                            value: format!("{}{state}", d.summary()),
                        },
                    ));
                }
                rows.push(
                    match self
                        .entry
                        .as_ref()
                        .filter(|_| self.entry_row == RowId::LightsAdd)
                    {
                        Some(t) => row(
                            RowId::LightsAdd,
                            "New output",
                            Kind::Entry { value: t.clone() },
                        ),
                        None => row(
                            RowId::LightsAdd,
                            "",
                            Kind::Button {
                                label: "+ Add output\u{2026}".into(),
                            },
                        ),
                    },
                );
                rows
            }
            Tab::Menus => {
                let l = &s.launcher;
                let traditional = l.menu_style == MenuStyle::Traditional;
                let mut rows = vec![
                    row(
                        RowId::JudgeTiming,
                        "Step timing",
                        v(match s.gameplay.timing {
                            JudgeTiming::Itg => "ITG (In The Groove)".into(),
                            JudgeTiming::Ddr => "DDR (approximate, strictest)".into(),
                            JudgeTiming::Stepmania => "StepMania".into(),
                        }),
                    ),
                    row(
                        RowId::Info,
                        "",
                        Kind::Info {
                            value: timing_note(&super::gameplay::windows_from(&s.gameplay)),
                        },
                    ),
                    row(
                        RowId::MenuStyle,
                        "Menu style",
                        v(if traditional {
                            "Traditional: pick a style, then songs".into()
                        } else {
                            "Modern: preset launcher with profiles".into()
                        }),
                    ),
                    row(
                        RowId::Info,
                        "",
                        Kind::Info {
                            value: if traditional {
                                "Press START twice on a song for modifiers. They stay until the game restarts. Speeds below are where each player starts.".into()
                            } else {
                                "Speeds below apply to the traditional menu only. Modern presets keep their own speed.".into()
                            },
                        },
                    ),
                ];
                if !traditional {
                    // Above the note, which is about the speeds.
                    let shown = if l.show_guest { "Shown" } else { "Hidden" };
                    rows.insert(1, row(RowId::ShowGuest, "Guest profile", v(shown.into())));
                }
                let idle = match l.kiosk_idle_seconds {
                    0 => "Never".to_string(),
                    n => format!("{n} s without a press"),
                };
                let at = rows.len() - 1;
                rows.insert(
                    at,
                    row(RowId::KioskIdle, "Kiosk starts over after", v(idle)),
                );
                for p in 0..ctx.args.pads.players() {
                    rows.push(row(
                        RowId::DefaultSpeed(p),
                        &format!("P{} default speed", p + 1),
                        v(l.default_speed(p + 1).to_string()),
                    ));
                }
                rows
            }
            Tab::Optimize => self.optimize_rows(ctx),
            Tab::Timing => self.timing_rows(ctx),
            Tab::Updates => {
                let status = ctx.updater.status();
                vec![
                    row(
                        RowId::UpdateMode,
                        "Automatic updates",
                        v(match s.update.mode {
                            UpdateMode::Auto => "Download and install".into(),
                            UpdateMode::Notify => "Tell me only".into(),
                            UpdateMode::Off => "Off".into(),
                        }),
                    ),
                    row(
                        RowId::UpdateNow,
                        &format!("StepStream {}", stepcraft_config::version_label()),
                        Kind::Button {
                            label: crate::update::button_label(&status),
                        },
                    ),
                    row(
                        RowId::Info,
                        "",
                        Kind::Info {
                            value: format!(
                                "{}. New versions come from the StepStream releases on GitHub, are checked against their published checksums, and install the next time the game starts; your settings, scores and songs are never touched.",
                                crate::update::status_line(&status)
                            ),
                        },
                    ),
                ]
            }
            Tab::Data => {
                let info = |value: String| row(RowId::Info, "", Kind::Info { value });
                let mut rows = vec![
                    row(
                        RowId::DataFolder,
                        &ctx.store.dir().display().to_string(),
                        Kind::Button {
                            label: "Open the folder".into(),
                        },
                    ),
                    info("This folder has all your data: profiles, scores, settings, and the songs you put in its Songs folder. You don't need an account.".into()),
                    info("To back it up, close the game and copy the folder. To use the copy on another PC, put it in the same place there.".into()),
                ];
                if ctx.online.on() {
                    rows.push(info("You can also sign in to back up your scores and settings online. When choosing a song, hold Start and pick Online leaderboards.".into()));
                }
                rows
            }
            Tab::Report => self.report_rows(),
            Tab::Offset => vec![row(
                RowId::OffsetTester,
                "Tap along to a metronome",
                Kind::Button {
                    label: "Open the offset tester".into(),
                },
            )],
        }
    }

    // ---- report a problem -------------------------------------------------------------

    fn report_rows(&self) -> Vec<Row> {
        let row = |id, label: &str, kind| Row {
            id,
            label: label.into(),
            kind,
        };
        let (page, pages) = self.report.as_ref().map_or((0, 1), |r| (r.page, r.pages()));
        vec![
            row(
                RowId::Info,
                "",
                Kind::Info {
                    value: "Something off, confusing or missing? We'd love to know. Read what goes with it below, then finish it in your browser (GitHub, free account).".into(),
                },
            ),
            row(
                RowId::ReportSend,
                "Copy the report and open the form",
                Kind::Button {
                    label: "Report a problem".into(),
                },
            ),
            row(
                RowId::ReportIdea,
                "Something you'd like to see",
                Kind::Button {
                    label: "Share an idea".into(),
                },
            ),
            row(
                RowId::ReportLog,
                "Recent log",
                Kind::Value {
                    value: if self.report_no_log {
                        "Left out"
                    } else {
                        "Included"
                    }
                    .into(),
                    dec: true,
                    inc: true,
                },
            ),
            row(
                RowId::ReportPage,
                "Read the report",
                Kind::Value {
                    value: format!("Page {} of {pages}", page + 1),
                    dec: page > 0,
                    inc: page + 1 < pages,
                },
            ),
        ]
    }

    /// Puts the report together when its tab opens, drops it after.
    fn report_refresh(&mut self, ctx: &Ctx) {
        if self.tab() != Tab::Report {
            self.report = None;
            return;
        }
        if self.report.is_some() {
            return;
        }
        let mut more = Vec::new();
        let res = ctx.store.machine().video.resolution;
        more.push(("Screen".to_string(), res.to_string()));
        if let Some(hz) = ctx.display_hz {
            more[0].1.push_str(&format!(" at {hz:.0} Hz"));
        }
        let pads: Vec<String> = ctx
            .devices
            .iter()
            .filter(|d| !d.suppressed && d.vid != 0)
            .map(|d| {
                let name = known_device(d.vid, d.pid).map_or("Controller", |k| k.name);
                format!("{name} ({:04x}:{:04x})", d.vid, d.pid)
            })
            .collect();
        if !pads.is_empty() {
            more.push(("Controllers".into(), pads.join(", ")));
        }
        let report = crate::report::collect(&ctx.store, &ctx.args.songs, more, !self.report_no_log);
        self.report = Some(ReportState {
            lines: crate::report::wrap(&report.text, REPORT_CHARS),
            report,
            page: 0,
        });
    }

    /// Opens GitHub's form in the browser; a problem's report is copied (and
    /// saved, for machines without a browser) first.
    fn report_open(&mut self, ctx: &mut Ctx, form: crate::report::Form) {
        use crate::report::{self, Form};
        let Some(r) = self.report.as_ref().map(|s| s.report.clone()) else {
            return;
        };
        if form == Form::Problem {
            if let Err(e) = report::save(&ctx.store, &r) {
                log::warn!("problem report: {e:#}");
            }
            ctx.requests.push(Request::Clipboard(r.text.clone()));
        }
        match sdl3::url::open_url(&report::url(form, &r)) {
            Ok(()) if form == Form::Problem => self.say("Copied: paste it into the form", false),
            Ok(()) => self.say("Opened in your browser", false),
            Err(e) => {
                log::warn!("browser: {e}");
                self.say(
                    format!("No browser here: github.com/{}/issues", crate::update::REPO),
                    true,
                );
            }
        }
    }

    // ---- song timing ------------------------------------------------------------------

    /// Song timing: the check, the corrections, then every song that isn't
    /// on time.
    fn timing_rows(&self, ctx: &Ctx) -> Vec<Row> {
        /// Longest list shown; `stepcraft check-timing` prints them all.
        const LISTED: usize = 200;
        let info = |value: String| Row {
            id: RowId::Info,
            label: String::new(),
            kind: Kind::Info { value },
        };
        let button = |id, label: String, b: &str| Row {
            id,
            label,
            kind: Kind::Button { label: b.into() },
        };
        let Some(r) = &self.timing.report else {
            return vec![info("Reading the results\u{2026}".into())];
        };
        let s = ctx.timing.status();
        let c = r.counts;
        let mut v = Vec::new();
        if s.running {
            v.push(info(format!(
                "Listening to your songs: {} of {}. You can leave Settings or play; it waits while a song is played.",
                s.done, s.total
            )));
            v.push(button(
                RowId::TimingStop,
                "Keep what is checked and stop".into(),
                "Stop",
            ));
        } else if c.total() == 0 {
            v.push(info(
                "Listens to every song and compares the music with the steps, to find songs that are early, late or slightly off tempo. Song files are never changed.".into(),
            ));
        } else {
            v.push(info(format!(
                "{} checked: {} on time, {} off by a fixed amount, {} with the tempo slightly off, {} that change part way, {} with no clear beat.",
                plural(c.total(), "song"), c.on_time, c.offset, c.tempo, c.varies, c.unclear
            )));
        }
        if !s.running && r.unchecked > 0 {
            v.push(button(
                RowId::TimingCheck,
                if s.failed > 0 {
                    format!(
                        "{} to check, {} unreadable",
                        plural(r.unchecked, "song"),
                        s.failed
                    )
                } else {
                    format!("{} to check", plural(r.unchecked, "song"))
                },
                "Check songs",
            ));
        }
        if r.fixing {
            v.push(button(
                RowId::TimingUndo,
                format!("{} lined up when played", plural(c.fixable(), "song")),
                "Undo",
            ));
        } else if c.fixable() > 0 {
            v.push(button(
                RowId::TimingFix,
                format!("Line up {} when played", plural(c.fixable(), "song")),
                "Fix",
            ));
        }
        for f in r.flagged.iter().take(LISTED) {
            v.push(info(format!("{}: {}", f.song, f.describe())));
        }
        if r.flagged.len() > LISTED {
            v.push(info(format!(
                "and {} more (stepcraft check-timing lists them all)",
                r.flagged.len() - LISTED
            )));
        }
        v
    }

    /// Keeps the Song timing tab's summary fresh while it is open.
    fn timing_refresh(&mut self, ctx: &Ctx) {
        if self.tab() != Tab::Timing {
            self.timing = TimingState::default();
            return;
        }
        let slot = self.timing.hits.get_or_insert_with(|| {
            let slot = HitsSlot::default();
            let (out, dir) = (slot.clone(), ctx.store.dir().to_path_buf());
            std::thread::spawn(move || {
                let hits = stepcraft_sync::hits::read(&dir);
                *out.lock().unwrap_or_else(|p| p.into_inner()) = Some(hits);
            });
            slot
        });
        if self.timing.report.is_some() && self.now - self.timing.checked_at < 1.0 {
            return;
        }
        ctx.timing.refresh();
        let hits = slot.lock().unwrap_or_else(|p| p.into_inner());
        let none = HashMap::new();
        let report = crate::timing::report(
            &ctx.timing.timing(),
            &ctx.library,
            hits.as_ref().unwrap_or(&none),
        );
        drop(hits);
        self.timing.report = Some(report);
        self.timing.checked_at = self.now;
    }

    /// Check, stop, fix or undo.
    fn timing_action(&mut self, ctx: &mut Ctx, id: RowId) {
        let result = match id {
            RowId::TimingCheck => {
                let n = crate::timing::start(&ctx.timing, &ctx.library);
                Ok(format!("Checking {}", plural(n, "song")))
            }
            RowId::TimingStop => {
                ctx.timing.cancel();
                Ok("Stopping after the songs being checked now".to_string())
            }
            RowId::TimingFix => ctx
                .timing
                .set_enabled(true)
                .map(|()| "Corrections are used from the next song on".to_string()),
            _ => ctx
                .timing
                .set_enabled(false)
                .map(|()| "Songs play with their own timing again".to_string()),
        };
        // The rows change: start from the status line.
        self.row = 0;
        self.timing.report = None;
        self.timing_refresh(ctx);
        match result {
            Ok(m) => self.say(m, false),
            Err(e) => self.say(e, true),
        }
    }

    // ---- pack optimizer ---------------------------------------------------------------

    /// Optimize packs: the job's state, or the pack and options to start one.
    fn optimize_rows(&self, ctx: &Ctx) -> Vec<Row> {
        let row = |id, label: &str, kind| Row {
            id,
            label: label.to_string(),
            kind,
        };
        let info = |value: String| row(RowId::Info, "", Kind::Info { value });
        let button = |id, label: &str, b: &str| {
            row(
                id,
                label,
                Kind::Button {
                    label: b.to_string(),
                },
            )
        };
        if !ctx.unlocked {
            return vec![info(
                "The pack optimizer is only in the Unlocked launcher.".into(),
            )];
        }
        if let Some(s) = ctx.optimizer.status() {
            let name = pack_name(&s.input);
            return match s.phase {
                Phase::Running => vec![
                    info(format!(
                        "Optimizing {name}: {} of {} files \u{b7} {} \u{2192} {} so far \u{b7} {}",
                        s.files_done,
                        s.files_total,
                        size_label(s.media_before),
                        size_label(s.media_after),
                        clock(s.elapsed_s)
                    )),
                    button(
                        RowId::OptCancel,
                        "Stop and delete the copy (the pack stays as it is)",
                        "Cancel",
                    ),
                ],
                Phase::Cancelling => vec![info(format!(
                    "Stopping {name}: FFmpeg is being stopped and the copy deleted\u{2026}"
                ))],
                Phase::Finished => {
                    let o = s.outcome.clone().unwrap_or_default();
                    let pct = 100.0 * o.saved() as f64 / o.bytes_before.max(1) as f64;
                    let mut text = format!(
                        "{name} is ready: {} \u{2192} {}, saves {} ({pct:.0}% smaller).",
                        size_label(o.bytes_before),
                        size_label(o.bytes_after),
                        size_label(o.saved())
                    );
                    if !o.warnings.is_empty() {
                        text.push_str(&format!(
                            " {} (below).",
                            plural(o.warnings.len(), "warning")
                        ));
                    }
                    vec![
                        info(text),
                        button(
                            RowId::OptApply,
                            "Replace the pack; the original is kept as a backup",
                            "Use optimized copy",
                        ),
                        button(
                            RowId::OptDiscard,
                            "Delete the copy and keep the pack as it is",
                            "Discard",
                        ),
                    ]
                }
                Phase::Failed | Phase::Cancelled | Phase::Applied | Phase::Discarded => {
                    let text = match s.phase {
                        Phase::Failed => {
                            let e = s.error.as_deref().unwrap_or("unknown error");
                            let e: String = e.chars().take(160).collect();
                            format!("Optimizing {name} failed: {e}. The pack is unchanged.")
                        }
                        Phase::Cancelled => format!("Cancelled. {name} is unchanged."),
                        Phase::Applied => {
                            // Shown from the songs folder the pack is in.
                            let backup = s.backup.as_ref().map_or_else(String::new, |b| {
                                s.input
                                    .parent()
                                    .and_then(|p| b.strip_prefix(p).ok())
                                    .unwrap_or(b)
                                    .display()
                                    .to_string()
                            });
                            format!("{name} now uses the optimized copy. The original is kept in {backup}")
                        }
                        _ => format!("Copy deleted. {name} is unchanged."),
                    };
                    vec![
                        info(text),
                        button(RowId::OptClear, "Optimize another pack", "OK"),
                    ]
                }
            };
        }
        let mut v = vec![info(
            "Makes a smaller copy of a pack: Opus audio (sync kept), WebP images, smaller or no videos. Your pack stays as it is until you choose to use the copy.".into(),
        )];
        let packs = self.opt.packs.as_deref().unwrap_or(&[]);
        let Some(p) = packs
            .iter()
            .find(|p| Some(&p.path) == self.opt.sel.as_ref())
            .or(packs.first())
        else {
            v.push(info(if self.opt.packs.is_none() {
                "Looking for packs\u{2026}".into()
            } else {
                "No packs found in your song folders (see the Songs tab).".into()
            }));
            return v;
        };
        let many = packs.len() > 1;
        v.push(row(
            RowId::OptPack,
            "Pack",
            Kind::Value {
                value: format!("{} \u{b7} {}", p.name, plural(p.songs, "song")),
                dec: many,
                inc: many,
            },
        ));
        v.push(info(self.opt_size_text(ctx)));
        let o = &ctx.store.settings().optimizer;
        let value = |value: &str| Kind::Value {
            value: value.to_string(),
            dec: true,
            inc: true,
        };
        v.push(row(RowId::OptVideo, "Videos", value(video_label(o.video))));
        v.push(row(
            RowId::OptImages,
            "Images",
            value(if o.images_webp {
                "WebP (smaller, same look)"
            } else {
                "Keep as they are"
            }),
        ));
        v.push(row(
            RowId::OptAudio,
            "Audio",
            value(if o.audio_opus {
                "Opus (#OFFSET corrected, sync kept)"
            } else {
                "Keep as it is"
            }),
        ));
        match &self.opt.waiting {
            Some((path, _, true)) if *path == p.path => v.push(info(
                "Another StepStream is optimizing this pack right now.".into(),
            )),
            Some((path, true, _)) if *path == p.path => v.push(button(
                RowId::OptAdopt,
                "A finished copy from an earlier run is waiting",
                "Review it",
            )),
            _ => v.push(button(
                RowId::OptStart,
                "Make an optimized copy in the background",
                "Start",
            )),
        }
        v
    }

    /// "Now 1.2 GB (audio ... ) · about 480 MB after".
    fn opt_size_text(&self, ctx: &Ctx) -> String {
        let Some((_, slot)) = self
            .opt
            .scan
            .as_ref()
            .filter(|(p, _)| Some(p) == self.opt.sel.as_ref())
        else {
            return "Reading the pack's size\u{2026}".into();
        };
        let guard = slot.lock().unwrap_or_else(|p| p.into_inner());
        match guard.as_ref() {
            None => "Reading the pack's size\u{2026}".into(),
            Some(Err(e)) => format!("Couldn't read the pack: {e}"),
            Some(Ok(t)) => {
                let by = |k: FileKind| t.get(&k).map_or(0, |x| x.bytes_before);
                let total: u64 = t.values().map(|x| x.bytes_before).sum();
                let choices = stepcraft_mcp::optimizer::default_choices(&ctx.store);
                let est = job::estimate(t, &choices);
                format!(
                    "Now {} (audio {} \u{b7} video {} \u{b7} images {}) \u{b7} about {} after",
                    size_label(total),
                    size_label(by(FileKind::Audio)),
                    size_label(by(FileKind::Video)),
                    size_label(by(FileKind::Image)),
                    size_label(est)
                )
            }
        }
    }

    /// Keeps the optimizer tab's pack list, sizes and waiting-copy check
    /// fresh (file work on a thread, or a single stat a second).
    fn optimizer_refresh(&mut self, ctx: &Ctx) {
        self.opt.live = self.tab() == Tab::Optimize && ctx.optimizer.status().is_some();
        if self.tab() != Tab::Optimize {
            // Read again next time the tab opens.
            self.opt.packs = None;
            return;
        }
        if self.opt.packs.is_none() {
            let packs = job::list_packs(&ctx.scanned_roots);
            if !packs.iter().any(|p| Some(&p.path) == self.opt.sel.as_ref()) {
                self.opt.sel = packs.first().map(|p| p.path.clone());
            }
            self.opt.packs = Some(packs);
        }
        let Some(sel) = self.opt.sel.clone() else {
            return;
        };
        if self.opt.scan.as_ref().map(|s| &s.0) != Some(&sel) {
            let slot: ScanSlot = Arc::default();
            let out = slot.clone();
            let path = sel.clone();
            std::thread::spawn(move || {
                let r = stepcraft_pack_optimizer::scan(&path).map_err(|e| format!("{e:#}"));
                *out.lock().unwrap_or_else(|p| p.into_inner()) = Some(r);
            });
            self.opt.scan = Some((sel.clone(), slot));
        }
        let stale = self.opt.waiting.as_ref().map(|w| &w.0) != Some(&sel)
            || self.now - self.opt.checked_at > 1.0;
        if stale {
            self.opt.waiting = Some((sel.clone(), job::pending(&sel).is_some(), job::busy(&sel)));
            self.opt.checked_at = self.now;
        }
    }

    /// Start, cancel, use, discard, review or dismiss.
    fn optimizer_action(&mut self, ctx: &mut Ctx, id: RowId) {
        let jobs = ctx.optimizer.clone();
        let sel = self.opt.sel.clone();
        let result = match (id, &sel) {
            (RowId::OptStart, Some(p)) => {
                let choices = stepcraft_mcp::optimizer::default_choices(&ctx.store);
                jobs.start(p, choices)
                    .map(|_| "Optimizing in the background; you can leave Settings".to_string())
            }
            (RowId::OptAdopt, Some(p)) => jobs.adopt(p).map(|_| String::new()),
            (RowId::OptCancel, _) => jobs.cancel().map(|_| "Stopping".to_string()),
            (RowId::OptApply, _) => jobs.apply().map(|s| {
                ctx.requests.push(Request::Rescan);
                self.opt.packs = None;
                format!(
                    "Using the optimized copy of {}; rescanning",
                    pack_name(&s.input)
                )
            }),
            (RowId::OptDiscard, _) => jobs.discard().map(|_| "Copy deleted".to_string()),
            (RowId::OptClear, _) => {
                jobs.clear();
                self.opt.waiting = None;
                Ok(String::new())
            }
            _ => return,
        };
        // The rows change: start from the status line, away from buttons
        // a second press could hit.
        self.row = 0;
        match result {
            Ok(m) if m.is_empty() => {}
            Ok(m) => self.say(m, false),
            Err(e) => self.say(format!("{e:#}"), true),
        }
    }

    fn actions(&self) -> Vec<Action> {
        let mut v = vec![
            Action::Left,
            Action::Down,
            Action::Up,
            Action::Right,
            Action::Start,
            Action::Back,
        ];
        if self.layer == BindingLayer::Menu {
            v.extend([
                Action::PrevGroup,
                Action::NextGroup,
                Action::Random,
                Action::ToggleFilter,
                Action::RangeDown,
                Action::RangeUp,
                Action::Search,
                Action::Favorite,
            ]);
        }
        v
    }

    fn bindings(&self, ctx: &Ctx, a: Action) -> Vec<PlayerBinding> {
        ctx.store
            .bindings()
            .bindings
            .iter()
            .filter(|b| b.player == self.slot && b.layer == self.layer && b.action == a)
            .cloned()
            .collect()
    }

    // ---- actions ----------------------------------------------------------------------

    /// A held click on a value row's arrows (or the value) keeps stepping,
    /// counted like a held key so big ranges speed up.
    fn repeat_value(&mut self, ctx: &mut Ctx, c: [f32; 2]) {
        if self.entry.is_some() {
            return;
        }
        let rows = self.rows(ctx);
        for (i, row) in rows.iter().enumerate() {
            let Some(r) = self.row_rect(i) else { continue };
            if !r.contains(c) {
                continue;
            }
            if let Kind::Value { dec, inc, .. } = &row.kind {
                let (l, rr) = Self::value_arrows(r);
                let step = self.held_steps;
                if l.contains(c) && *dec {
                    self.change(ctx, row.id, -1, step);
                } else if *inc && (rr.contains(c) || (c[0] > l.x + l.w && c[0] < rr.x)) {
                    self.change(ctx, row.id, 1, step);
                }
            }
            return;
        }
    }

    fn change(&mut self, ctx: &mut Ctx, id: RowId, dir: i32, step: u32) {
        match id {
            RowId::NoteSkin(p) => {
                if step == 0 {
                    self.cycle_noteskin(ctx, p, dir);
                }
                return;
            }
            RowId::ReportLog => {
                if step == 0 {
                    self.report_no_log = !self.report_no_log;
                    self.report = None;
                    self.report_refresh(ctx);
                }
                return;
            }
            RowId::ReportPage => {
                if let Some(r) = &mut self.report {
                    let last = r.pages() - 1;
                    r.page = r.page.saturating_add_signed(dir as isize).min(last);
                }
                return;
            }
            RowId::Judgment => {
                if step == 0 {
                    let names: Vec<Option<String>> = std::iter::once(None)
                        .chain(
                            assets::list_judgments(ctx.store.dir())
                                .into_iter()
                                .map(|(n, _)| Some(n)),
                        )
                        .collect();
                    let cur = ctx.store.settings().theme.judgment.clone();
                    let next = cycle(&names, &cur, dir);
                    self.set(ctx, "settings.theme.judgment", json!(next));
                }
                return;
            }
            RowId::Font(k) => {
                if step == 0 {
                    let names: Vec<Option<String>> = std::iter::once(None)
                        .chain(assets::list_fonts(ctx.store.dir()).into_iter().map(Some))
                        .collect();
                    let f = &ctx.store.settings().theme.fonts;
                    let (key, cur) = match k {
                        0 => ("heading", f.heading.clone()),
                        1 => ("body", f.body.clone()),
                        _ => ("numbers", f.numbers.clone()),
                    };
                    if names.len() == 1 {
                        self.say(
                            format!(
                                "No fonts yet: put .ttf / .otf files in {}",
                                assets::user_dir(ctx.store.dir(), "Fonts").display()
                            ),
                            false,
                        );
                        return;
                    }
                    let next = cycle(&names, &cur, dir);
                    self.set(ctx, &format!("settings.theme.fonts.{key}"), json!(next));
                }
                return;
            }
            RowId::OptPack => {
                if step == 0 {
                    let packs = self.opt.packs.clone().unwrap_or_default();
                    let n = packs.len() as i32;
                    if n > 0 {
                        let i = packs
                            .iter()
                            .position(|p| Some(&p.path) == self.opt.sel.as_ref())
                            .unwrap_or(0) as i32;
                        self.opt.sel = Some(packs[(i + dir).rem_euclid(n) as usize].path.clone());
                    }
                }
                return;
            }
            RowId::OptVideo => {
                if step == 0 {
                    let all = OptimizerVideo::ALL;
                    let cur = ctx.store.settings().optimizer.video;
                    let i = all.iter().position(|v| *v == cur).unwrap_or(0) as i32;
                    let next = all[(i + dir).rem_euclid(all.len() as i32) as usize];
                    self.set(ctx, "settings.optimizer.video", json!(next.key()));
                }
                return;
            }
            RowId::OptImages | RowId::OptAudio => {
                if step == 0 {
                    let o = &ctx.store.settings().optimizer;
                    let (path, on) = if id == RowId::OptImages {
                        ("settings.optimizer.images_webp", o.images_webp)
                    } else {
                        ("settings.optimizer.audio_opus", o.audio_opus)
                    };
                    self.set(ctx, path, json!(!on));
                }
                return;
            }
            RowId::UpdateMode => {
                let all = UpdateMode::ALL;
                let i = all
                    .iter()
                    .position(|m| *m == ctx.store.settings().update.mode)
                    .unwrap_or(0) as i32;
                let next = all[(i + dir).rem_euclid(all.len() as i32) as usize];
                if self.set(ctx, "settings.update.mode", json!(next.as_str())) {
                    ctx.updater.set_mode(next);
                    if next == UpdateMode::Off {
                        crate::update::discard_staged(ctx.store.dir());
                    } else {
                        ctx.updater.check_now();
                    }
                }
                return;
            }
            RowId::LightsEnabled => {
                let on = !ctx.store.machine().lights.enabled;
                self.set(ctx, "settings.lights.enabled", json!(on));
                return;
            }
            RowId::LightsAhead => {
                let cur = ctx.store.machine().lights.ahead_ms as i32;
                let v = (cur + dir * 10).clamp(0, 1000);
                self.set(ctx, "settings.lights.ahead_ms", json!(v));
                return;
            }
            _ => {}
        }
        let m = ctx.store.machine();
        let s = ctx.store.settings().clone();
        match id {
            RowId::AudioDevice => {
                let n = self.devices.len() as i32;
                let i = self
                    .devices
                    .iter()
                    .position(|(d, _)| *d == m.audio.device)
                    .unwrap_or(0) as i32;
                let next = self.devices[(i + dir).rem_euclid(n) as usize].0.clone();
                if self.set(ctx, "settings.audio.device", json!(next)) {
                    ctx.requests.push(Request::ReopenAudio);
                }
            }
            RowId::AudioBuffer => {
                const SIZES: [u32; 8] = [0, 64, 128, 256, 512, 1024, 2048, 4096];
                let i = SIZES
                    .iter()
                    .position(|v| *v >= m.audio.buffer_size)
                    .unwrap_or(0) as i32;
                let v = SIZES[(i + dir).clamp(0, SIZES.len() as i32 - 1) as usize];
                if self.set(ctx, "settings.audio.buffer_size", json!(v)) {
                    ctx.requests.push(Request::ReopenAudio);
                }
            }
            RowId::GlobalOffset | RowId::VisualOffset => {
                let (path, cur) = if id == RowId::GlobalOffset {
                    ("settings.audio.global_offset_ms", m.audio.global_offset_ms)
                } else {
                    ("settings.audio.visual_offset_ms", m.audio.visual_offset_ms)
                };
                // Holding speeds up: 1 ms, then 5 ms steps.
                let d = if step > 12 { 5.0 } else { 1.0 };
                let v = (cur.round() + f64::from(dir) * d).clamp(-1000.0, 1000.0);
                if self.set(ctx, path, json!(v)) {
                    ctx.requests.push(Request::ApplyAudio);
                }
            }
            RowId::MenuSounds | RowId::LauncherMusic | RowId::ResultsMusic => {
                let (path, cur) = match id {
                    RowId::MenuSounds => (
                        "settings.audio.menu_sound_volume",
                        m.audio.menu_sound_volume,
                    ),
                    RowId::LauncherMusic => (
                        "settings.audio.launcher_music_volume",
                        m.audio.launcher_music_volume,
                    ),
                    _ => (
                        "settings.audio.results_music_volume",
                        m.audio.results_music_volume,
                    ),
                };
                let v = (i32::from(cur) + dir * 10).clamp(0, 100);
                if self.set(ctx, path, json!(v)) && id == RowId::MenuSounds {
                    // Let the new level be heard.
                    ctx.ui_sound(crate::uisound::UiSound::Move);
                }
            }
            RowId::CoachVoice => {
                const ALL: [&str; 3] = ["full", "less", "off"];
                let i = match m.audio.coach_voice {
                    CoachVoice::Full => 0,
                    CoachVoice::Less => 1,
                    CoachVoice::Off => 2,
                };
                let next = ALL[(i + dir).rem_euclid(3) as usize];
                self.set(ctx, "settings.audio.coach_voice", json!(next));
            }
            RowId::HideNoAudio => {
                let on = !m.library.hide_songs_without_audio;
                if self.set(ctx, "settings.library.hide_songs_without_audio", json!(on)) {
                    ctx.requests.push(Request::Rescan);
                }
            }
            RowId::MergeVolumes => {
                let on = !m.library.merge_pack_volumes;
                self.set(ctx, "settings.library.merge_pack_volumes", json!(on));
            }
            RowId::Fullscreen => {
                let on = !s.video.fullscreen;
                if self.set(ctx, "settings.video.fullscreen", json!(on)) {
                    ctx.requests.push(Request::Fullscreen(on));
                }
            }
            RowId::RawHid => {
                let on = !s.input.raw_hid;
                self.set(ctx, "settings.input.raw_hid", json!(on));
            }
            RowId::Vsync => {
                let on = !s.video.vsync;
                if self.set(ctx, "settings.video.vsync", json!(on)) {
                    ctx.requests.push(Request::Vsync(on));
                }
            }
            RowId::Resolution => {
                let mut list: Vec<Resolution> = [
                    (1280, 720),
                    (1600, 900),
                    (1920, 1080),
                    (2560, 1440),
                    (3840, 2160),
                ]
                .into_iter()
                .map(|(width, height)| Resolution { width, height })
                .collect();
                let cur = m.video.resolution;
                if !list.contains(&cur) {
                    list.push(cur);
                    list.sort_by_key(|r| r.width * r.height);
                }
                let i = list.iter().position(|r| *r == cur).unwrap_or(0) as i32;
                let r = list[(i + dir).clamp(0, list.len() as i32 - 1) as usize];
                if self.set(ctx, "settings.video.resolution", json!(r.to_string())) {
                    ctx.requests.push(Request::Resolution(r.width, r.height));
                }
            }
            RowId::Quality => {
                let q = match m.video.quality {
                    Quality::High => "low",
                    Quality::Low => "high",
                };
                if self.set(ctx, "settings.video.quality", json!(q)) {
                    let r = m.video.resolution;
                    ctx.requests.push(Request::Resolution(r.width, r.height));
                }
            }
            RowId::SongBackground => {
                const ALL: [&str; 3] = [
                    "videos_or_visualizer",
                    "videos_or_images",
                    "visualizer_only",
                ];
                let i = match s.video.song_background {
                    SongBackground::VideosOrVisualizer => 0,
                    SongBackground::VideosOrImages => 1,
                    SongBackground::VisualizerOnly => 2,
                };
                let next = ALL[(i + dir).rem_euclid(3) as usize];
                self.set(ctx, "settings.video.song_background", json!(next));
            }
            RowId::Visualizer => {
                let next = match s.video.visualizer {
                    VisualizerKind::Projectm => "built_in",
                    VisualizerKind::BuiltIn => "projectm",
                };
                self.set(ctx, "settings.video.visualizer", json!(next));
            }
            RowId::VisualizerPresets => {
                let next = match s.video.visualizer_presets {
                    VisualizerPresets::Curated => "all",
                    VisualizerPresets::All => "curated",
                };
                self.set(ctx, "settings.video.visualizer_presets", json!(next));
            }
            RowId::VisualizerShuffle => {
                let on = !s.video.visualizer_shuffle;
                self.set(ctx, "settings.video.visualizer_shuffle", json!(on));
            }
            RowId::TargetFps => {
                const ALL: [&str; 6] = ["display", "60", "75", "90", "120", "144"];
                let i = match s.video.target_fps {
                    TargetFps::Display => 0,
                    TargetFps::Fps60 => 1,
                    TargetFps::Fps75 => 2,
                    TargetFps::Fps90 => 3,
                    TargetFps::Fps120 => 4,
                    TargetFps::Fps144 => 5,
                };
                let next = ALL[(i + dir).rem_euclid(6) as usize];
                self.set(ctx, "settings.video.target_fps", json!(next));
            }
            RowId::VisResolution => {
                const ALL: [&str; 6] = ["auto", "2160p", "1440p", "1080p", "720p", "540p"];
                let i = match s.video.visualizer_resolution {
                    VisualizerResolution::Auto => 0,
                    VisualizerResolution::P2160 => 1,
                    VisualizerResolution::P1440 => 2,
                    VisualizerResolution::P1080 => 3,
                    VisualizerResolution::P720 => 4,
                    VisualizerResolution::P540 => 5,
                };
                let next = ALL[(i + dir).rem_euclid(6) as usize];
                self.set(ctx, "settings.video.visualizer_resolution", json!(next));
            }
            RowId::HeavyPresets => {
                const ALL: [&str; 3] = ["auto", "skip", "keep"];
                let i = match s.video.visualizer_heavy {
                    HeavyPresets::Auto => 0,
                    HeavyPresets::Skip => 1,
                    HeavyPresets::Keep => 2,
                };
                let next = ALL[(i + dir).rem_euclid(3) as usize];
                self.set(ctx, "settings.video.visualizer_heavy", json!(next));
            }
            RowId::AutoDetail => {
                let on = !s.video.auto_detail;
                self.set(ctx, "settings.video.auto_detail", json!(on));
            }
            RowId::FpsWarning => {
                let on = !s.video.fps_warning;
                self.set(ctx, "settings.video.fps_warning", json!(on));
            }
            RowId::VisualizerSeconds => {
                let secs = (s.video.visualizer_preset_seconds as i32 + 5 * dir).clamp(5, 600);
                self.set(ctx, "settings.video.visualizer_preset_seconds", json!(secs));
            }
            RowId::JudgeTiming => {
                let all = JudgeTiming::ALL;
                let i = all.iter().position(|t| *t == s.gameplay.timing);
                let next = all[(i.unwrap_or(0) as i32 + dir).rem_euclid(3) as usize];
                self.set(ctx, "settings.gameplay.timing", json!(next.key()));
            }
            RowId::MenuStyle => {
                let next = match s.launcher.menu_style {
                    MenuStyle::Modern => MenuStyle::Traditional,
                    MenuStyle::Traditional => MenuStyle::Modern,
                };
                self.set(ctx, "settings.launcher.menu_style", json!(next.key()));
            }
            RowId::ShowGuest => {
                let on = !s.launcher.show_guest;
                self.set(ctx, "settings.launcher.show_guest", json!(on));
            }
            RowId::KioskIdle => {
                const ALL: [u32; 7] = [0, 30, 60, 90, 120, 180, 300];
                let cur = s.launcher.kiosk_idle_seconds;
                let next = if dir < 0 {
                    ALL.iter().rev().find(|n| **n < cur)
                } else {
                    ALL.iter().find(|n| **n > cur)
                };
                if let Some(n) = next {
                    self.set(ctx, "settings.launcher.kiosk_idle_seconds", json!(n));
                }
            }
            RowId::DefaultSpeed(p) => {
                let cur = s.launcher.default_speed(p + 1);
                let next = super::modifiers::step_speed(cur, dir);
                self.set(
                    ctx,
                    &format!("settings.launcher.default_speed_p{}", p + 1),
                    json!(next.to_string()),
                );
            }
            RowId::AccuracyPosition => {
                const ALL: [&str; 3] = ["above", "below", "hidden"];
                let i = match s.video.accuracy_position {
                    AccuracyPosition::Above => 0,
                    AccuracyPosition::Below => 1,
                    AccuracyPosition::Hidden => 2,
                };
                let next = ALL[(i + dir).rem_euclid(3) as usize];
                self.set(ctx, "settings.video.accuracy_position", json!(next));
            }
            RowId::FastSlow => {
                self.set(ctx, "settings.video.fast_slow", json!(!s.video.fast_slow));
            }
            RowId::FastSlowSize => {
                let n = (s.video.fast_slow_size as i32 + 10 * dir).clamp(40, 250);
                self.set(ctx, "settings.video.fast_slow_size", json!(n));
            }
            RowId::FastSlowHeight => {
                let n = (s.video.fast_slow_height as i32 + 5 * dir).clamp(0, 200);
                self.set(ctx, "settings.video.fast_slow_height", json!(n));
            }
            RowId::FastSlowSpread => {
                let n = (s.video.fast_slow_spread as i32 + 10 * dir).clamp(0, 200);
                self.set(ctx, "settings.video.fast_slow_spread", json!(n));
            }
            RowId::CtlSlot => {
                let n = i32::from(ctx.args.pads.players());
                self.slot = ((i32::from(self.slot) - 1 + dir).rem_euclid(n) + 1) as u8;
            }
            RowId::CtlLayer => {
                self.layer = match self.layer {
                    BindingLayer::Game => BindingLayer::Menu,
                    BindingLayer::Menu => BindingLayer::Game,
                };
            }
            RowId::Device(i) => {
                let Some(d) = ctx.devices.get(i).cloned() else {
                    return;
                };
                let mut list = s.input.devices.clone();
                let now = DeviceChoice::of(s.input.device_rule(d.vid, d.pid, &d.os_name));
                let players = ctx.args.pads.players();
                let all: Vec<DeviceChoice> = DeviceChoice::ALL
                    .into_iter()
                    .filter(|c| !matches!(c, DeviceChoice::Player(p) if *p > players))
                    .collect();
                let k = all.iter().position(|c| *c == now).unwrap_or(0) as i32;
                let next = all[(k + dir).rem_euclid(all.len() as i32) as usize];
                list.retain(|r| !r.matches(d.vid, d.pid, &d.os_name));
                if let Some(rule) = next.rule(&d) {
                    list.push(rule);
                }
                let v = serde_json::to_value(&list).unwrap_or_else(|_| json!([]));
                self.set(ctx, "settings.input.devices", v);
            }
            RowId::Mouse(i) => {
                let Some(mouse) = ctx.mice.get(i).cloned() else {
                    return;
                };
                if !mouse.has_ids() {
                    return;
                }
                let mut list = s.input.spin_devices.clone();
                if let Some(k) = list
                    .iter()
                    .position(|d| d.vid == mouse.vid && d.pid == mouse.pid)
                {
                    list.remove(k);
                } else {
                    list.push(SpinDevice::new(mouse.vid, mouse.pid));
                }
                self.store_spinners(ctx, &list);
            }
            RowId::MouseSpeed(i) | RowId::MouseAxis(i) | RowId::MouseInvert(i) => {
                let Some(mouse) = ctx.mice.get(i).cloned() else {
                    return;
                };
                let mut list = s.input.spin_devices.clone();
                let Some(d) = list
                    .iter_mut()
                    .find(|d| d.vid == mouse.vid && d.pid == mouse.pid)
                else {
                    return;
                };
                match id {
                    RowId::MouseSpeed(_) => {
                        d.speed = ((d.speed * 4.0).round() + dir as f32).clamp(1.0, 32.0) / 4.0;
                    }
                    RowId::MouseAxis(_) => {
                        d.axis = match d.axis {
                            SpinAxis::X => SpinAxis::Y,
                            SpinAxis::Y => SpinAxis::X,
                        };
                    }
                    _ => d.invert = !d.invert,
                }
                self.store_spinners(ctx, &list);
            }
            _ => {}
        }
    }

    /// Next / previous note skin for a player; players 2-4 also have
    /// "same as player 1".
    fn cycle_noteskin(&mut self, ctx: &mut Ctx, player: u8, dir: i32) {
        let mut names: Vec<Option<String>> = ctx
            .store
            .noteskins()
            .into_iter()
            .map(|k| Some(k.name))
            .collect();
        let g = &ctx.store.settings().gameplay;
        let (path, cur) = match player {
            1 => (
                "settings.gameplay.noteskin".to_string(),
                Some(g.noteskin.clone()),
            ),
            p => {
                names.insert(0, None);
                let cur = match p {
                    2 => g.noteskin_p2.clone(),
                    3 => g.noteskin_p3.clone(),
                    _ => g.noteskin_p4.clone(),
                };
                (format!("settings.gameplay.noteskin_p{p}"), cur)
            }
        };
        let lower = cur.as_ref().map(|c| c.to_ascii_lowercase());
        let canon: Vec<Option<String>> = names
            .iter()
            .map(|n| n.as_ref().map(|n| n.to_ascii_lowercase()))
            .collect();
        let i = canon.iter().position(|n| *n == lower).unwrap_or(0) as i32;
        let next = names[(i + dir).rem_euclid(names.len().max(1) as i32) as usize].clone();
        self.set(ctx, &path, json!(next));
    }

    fn add_lights_output(&mut self, ctx: &mut Ctx, spec: &str) {
        match LightsDriver::parse_spec(spec) {
            Ok(d) => {
                let mut list = ctx.store.machine().lights.drivers;
                let summary = d.summary();
                list.push(d);
                let v = serde_json::to_value(&list).unwrap_or_else(|_| json!([]));
                if self.set(ctx, "settings.lights.drivers", v) {
                    self.say(format!("Added {summary}"), false);
                }
            }
            Err(e) => self.say(e, true),
        }
    }

    fn reset_colors(&mut self, ctx: &mut Ctx) {
        let d = stepcraft_config::ThemeSettings::default();
        let mut ok = true;
        for (p, c) in d.players.all().into_iter().enumerate() {
            ok &= self.set(
                ctx,
                &format!("settings.theme.players.p{}", p + 1),
                json!(c.to_string()),
            );
        }
        for (k, v, _) in ThemeColors::KEYS {
            ok &= self.set(
                ctx,
                &format!("settings.theme.colors.{k}"),
                json!(stepcraft_config::Rgb(*v).to_string()),
            );
        }
        if ok {
            self.say("Colours reset to the defaults", false);
        }
    }

    fn store_spinners(&mut self, ctx: &mut Ctx, list: &[SpinDevice]) {
        let v = serde_json::to_value(list).unwrap_or_else(|_| json!([]));
        self.set(ctx, "settings.input.spin_devices", v);
    }

    fn set_roots(&mut self, ctx: &mut Ctx, roots: Vec<String>) {
        if self.set(ctx, "settings.library.song_roots", json!(roots)) {
            ctx.requests.push(Request::Rescan);
        }
    }

    fn activate(&mut self, ctx: &mut Ctx, row: &Row) -> Next {
        match (row.id, &row.kind) {
            (RowId::OffsetTester, _) => return Next::Offset,
            (
                RowId::OptStart
                | RowId::OptCancel
                | RowId::OptApply
                | RowId::OptDiscard
                | RowId::OptAdopt
                | RowId::OptClear,
                _,
            ) => self.optimizer_action(ctx, row.id),
            (RowId::TimingCheck | RowId::TimingStop | RowId::TimingFix | RowId::TimingUndo, _) => {
                self.timing_action(ctx, row.id)
            }
            (RowId::Root(i), _) => {
                let mut roots = ctx.store.machine().library.song_roots;
                if i < roots.len() {
                    match self.sub {
                        // Move up / down: earlier folders win duplicates.
                        0 | 1 => {
                            let j = if self.sub == 0 {
                                i.checked_sub(1)
                            } else {
                                Some(i + 1)
                            };
                            if let Some(j) = j.filter(|j| *j < roots.len()) {
                                roots.swap(i, j);
                                self.set_roots(ctx, roots);
                                self.row = j;
                            }
                        }
                        _ => {
                            let gone = roots.remove(i);
                            self.set_roots(ctx, roots);
                            self.say(format!("Removed {gone}"), false);
                        }
                    }
                }
            }
            (RowId::AddRoot, Kind::Button { .. }) => {
                self.entry = Some(String::new());
                self.entry_row = RowId::AddRoot;
                ctx.set_text_input(true);
            }
            (RowId::PlayerColor(_) | RowId::ThemeColor(_), Kind::Swatch { hex, .. }) => {
                self.entry = Some(hex.clone());
                self.entry_row = row.id;
                ctx.set_text_input(true);
            }
            (RowId::PlayerColor(_) | RowId::ThemeColor(_), Kind::Entry { .. }) => {
                self.finish_entry(ctx, true)
            }
            (RowId::NoteSkin(p), _) => self.cycle_noteskin(ctx, p, 1),
            (RowId::LightsAdd, Kind::Button { .. }) => {
                self.entry = Some(String::new());
                self.entry_row = RowId::LightsAdd;
                ctx.set_text_input(true);
            }
            (RowId::LightsAdd, Kind::Entry { .. }) => self.finish_entry(ctx, true),
            (RowId::LightsOut(i), _) => {
                let mut list = ctx.store.machine().lights.drivers;
                if i < list.len() {
                    let gone = list.remove(i).summary();
                    let v = serde_json::to_value(&list).unwrap_or_else(|_| json!([]));
                    if self.set(ctx, "settings.lights.drivers", v) {
                        self.say(format!("Removed {gone}"), false);
                    }
                }
            }
            (RowId::LightsTest, _) => {
                if ctx.store.machine().lights.drivers.is_empty() {
                    self.say("Add an output first", true);
                } else {
                    ctx.lights.test(TEST_SECS);
                    self.say("Test pattern: every light in turn, then all on", false);
                }
            }
            (RowId::ResetColors, _) => {
                if self.confirm_reset {
                    self.confirm_reset = false;
                    self.reset_colors(ctx);
                } else {
                    self.confirm_reset = true;
                }
            }
            (RowId::AddRoot, Kind::Entry { .. }) => self.finish_entry(ctx, true),
            (RowId::Rescan, _) => {
                ctx.requests.push(Request::Rescan);
                self.say("Rescanning song folders", false);
            }
            (RowId::MoreSongs, _) => {
                let page = format!("github.com/{}/blob/main/docs/SONGS.md", crate::update::REPO);
                match sdl3::url::open_url(&format!("https://{page}")) {
                    Ok(()) => self.say("Opened in your browser", false),
                    Err(e) => {
                        log::warn!("browser: {e}");
                        self.say(format!("No browser here: {page}"), true);
                    }
                }
            }
            (RowId::CoinOps, _) => self.start_coinops(ctx),
            (RowId::DataFolder, _) => {
                let dir = ctx.store.dir();
                match crate::report::open_folder(dir) {
                    Ok(()) => self.say("Opened in your file manager", false),
                    Err(e) => {
                        log::warn!("file manager: {e}");
                        self.say(format!("No file manager here: {}", dir.display()), true);
                    }
                }
            }
            (RowId::ReportSend, _) => self.report_open(ctx, crate::report::Form::Problem),
            (RowId::ReportIdea, _) => self.report_open(ctx, crate::report::Form::Idea),
            (RowId::UpdateNow, _) => {
                use crate::update::Status;
                match ctx.updater.status() {
                    Status::Ready(_) => {
                        crate::update::request_restart();
                        return Next::Quit;
                    }
                    Status::Available(_, None) => {
                        ctx.updater.download_now();
                        self.say("Downloading the new version", false);
                    }
                    Status::Checking | Status::Downloading(_) | Status::Unsupported => {}
                    Status::Available(_, Some(_)) => self.say(
                        "Download it from github.com/leecyrille/StepStream/releases",
                        false,
                    ),
                    _ => {
                        ctx.updater.check_now();
                        self.say("Checking for updates", false);
                    }
                }
            }
            (RowId::VisBench, _) => {
                if ctx.vis_bench.is_none() {
                    ctx.requests.push(Request::VisualizerBench);
                    self.say(
                        "Benchmarking the visualizer: under a minute, the background pauses",
                        false,
                    );
                }
            }
            (RowId::CtlAction(a), Kind::Bindings { chips, .. }) => {
                if self.sub < chips.len() {
                    let list = self.bindings(ctx, a);
                    if let Some(b) = list.get(self.sub) {
                        match ctx.store.binding_remove(b) {
                            Ok(_) => {
                                ctx.requests.push(Request::Bindings);
                                self.say(format!("Removed {}", chips[self.sub]), false);
                            }
                            Err(e) => self.say(e.to_string(), true),
                        }
                    }
                    self.sub = self.sub.min(chips.len().saturating_sub(1));
                } else {
                    self.listen = Some(Listen {
                        action: a,
                        since: ctx.now,
                    });
                }
            }
            (RowId::CtlReset, _) => {
                if self.confirm_reset {
                    self.confirm_reset = false;
                    match ctx.store.bindings_reset() {
                        Ok(()) => {
                            ctx.requests.push(Request::Bindings);
                            self.say("Bindings reset to defaults", false);
                        }
                        Err(e) => self.say(e.to_string(), true),
                    }
                } else {
                    self.confirm_reset = true;
                }
            }
            (RowId::Stale(i), _) => {
                let mut list = ctx.store.settings().input.spin_devices.clone();
                if i < list.len() {
                    list.remove(i);
                    self.store_spinners(ctx, &list);
                }
            }
            (id, Kind::Value { .. }) => self.change(ctx, id, 1, 0),
            _ => {}
        }
        Next::Stay
    }

    fn finish_entry(&mut self, ctx: &mut Ctx, keep: bool) {
        let text = self.entry.take().unwrap_or_default();
        ctx.set_text_input(false);
        let t = text.trim();
        if !keep || t.is_empty() {
            return;
        }
        if self.entry_row == RowId::LightsAdd {
            self.add_lights_output(ctx, t);
            return;
        }
        if let Some(path) = self.entry_row.color_path() {
            if self.set(ctx, &path, json!(t)) {
                self.say(
                    format!(
                        "{} is now {}",
                        path.trim_start_matches("settings."),
                        ctx.store
                            .get(&path)
                            .map(|v| v.as_str().unwrap_or_default().to_string())
                            .unwrap_or_default()
                    ),
                    false,
                );
            }
            return;
        }
        let path = std::path::Path::new(t);
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            ctx.store.dir().join(path)
        };
        if !abs.is_dir() {
            self.say(format!("Not a folder: {}", abs.display()), true);
            return;
        }
        let mut roots = ctx.store.machine().library.song_roots;
        if roots.iter().any(|r| r == t) {
            self.say("That folder is already listed", true);
            return;
        }
        roots.push(t.to_string());
        self.set_roots(ctx, roots);
        self.say(format!("Added {t}; rescanning"), false);
    }

    // ---- input ------------------------------------------------------------------------

    fn update_text(&mut self, ctx: &mut Ctx) {
        for k in std::mem::take(&mut ctx.text) {
            let Some(e) = self.entry.as_mut() else { break };
            match k {
                TextKey::Char(s) => e.push_str(&s),
                TextKey::Backspace => {
                    e.pop();
                }
                TextKey::Enter => self.finish_entry(ctx, true),
                TextKey::Escape => self.finish_entry(ctx, false),
                _ => {}
            }
        }
    }

    fn listen_update(&mut self, ctx: &mut Ctx) {
        let Some(l) = &self.listen else { return };
        if ctx.now - l.since > LISTEN_SECS {
            self.listen = None;
            self.say("No press: nothing bound", false);
            return;
        }
        // Only presses after the frame that started listening.
        if ctx.now - l.since < 0.05 {
            return;
        }
        if let Some(p) = ctx.raw.first().cloned() {
            let action = l.action;
            self.listen = None;
            let b = PlayerBinding {
                player: self.slot,
                layer: self.layer,
                action,
                binding: Binding {
                    device: p.device,
                    control: p.control,
                },
            };
            match ctx.store.binding_add(b) {
                Ok(true) => {
                    ctx.requests.push(Request::Bindings);
                    self.say(
                        format!("{} now also {}", p.label, action_label(action)),
                        false,
                    );
                }
                Ok(false) => self.say(format!("{} was already bound", p.label), false),
                Err(e) => self.say(e.to_string(), true),
            }
        }
    }

    fn vertical(&mut self, ctx: &Ctx, d: i32) {
        match self.column {
            Column::Tabs => {
                self.tab = (self.tab as i32 + d).clamp(0, TABS.len() as i32 - 1) as usize;
                self.row = 0;
                self.scroll = 0;
            }
            Column::Rows => {
                let rows = self.rows(ctx);
                let n = rows.len() as i32;
                self.row = (self.row as i32 + d).clamp(0, (n - 1).max(0)) as usize;
                // Folder rows keep the column of buttons; others start left.
                if !matches!(
                    rows.get(self.row).map(|r| &r.kind),
                    Some(Kind::Folder { .. })
                ) {
                    self.sub = 0;
                }
            }
        }
        self.confirm_reset = false;
    }

    fn horizontal(&mut self, ctx: &mut Ctx, d: i32, step: u32) {
        if self.column == Column::Tabs {
            if d > 0 {
                self.enter_rows(ctx);
            }
            return;
        }
        let rows = self.rows(ctx);
        let Some(row) = rows.get(self.row).cloned() else {
            return;
        };
        match &row.kind {
            Kind::Value { dec, inc, .. } if (d < 0 && *dec) || (d > 0 && *inc) => {
                self.change(ctx, row.id, d, step);
            }
            Kind::Folder { fixed: false, .. } => {
                let s = self.sub as i32 + d;
                if s < 0 {
                    self.column = Column::Tabs;
                } else {
                    self.sub = s.min(2) as usize;
                }
            }
            Kind::Bindings { chips, .. } => {
                let n = chips.len() as i32 + 1;
                let s = self.sub as i32 + d;
                if s < 0 {
                    self.column = Column::Tabs;
                } else {
                    self.sub = s.min(n - 1) as usize;
                }
            }
            _ if d < 0 => self.column = Column::Tabs,
            _ => {}
        }
    }

    fn enter_rows(&mut self, ctx: &mut Ctx) -> Next {
        if self.tab() == Tab::Offset {
            return Next::Offset;
        }
        let _ = ctx;
        self.column = Column::Rows;
        self.row = 0;
        self.sub = 0;
        Next::Stay
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input]) -> Next {
        self.now = ctx.now;
        self.optimizer_refresh(ctx);
        self.timing_refresh(ctx);
        self.report_refresh(ctx);
        ctx.skins.preview = (self.tab() == Tab::Theme).then(|| self.preview_skin(ctx));
        if self.message.as_ref().is_some_and(|m| ctx.now - m.1 > 4.0) {
            self.message = None;
        }
        if let Some(done) = self.coinops.as_mut().and_then(|b| b.poll()) {
            let out = self.coinops.take().map(|b| b.out).unwrap_or_default();
            match done {
                Ok(()) => self.say(format!("CoinOps export done: {}", out.display()), false),
                Err(e) => self.say(e, true),
            }
        }
        if self.entry.is_some() {
            self.update_text(ctx);
        }
        if self.listen.is_some() {
            if ctx.pointer.take_click().is_some() || ctx.pointer.take_right_click() {
                self.listen = None;
            }
            self.listen_update(ctx);
            return Next::Stay;
        }
        let n = self.update_mouse(ctx);
        if !matches!(n, Next::Stay) {
            return n;
        }
        for i in inputs {
            if !i.pressed {
                if self.repeat.is_some_and(|r| r.0 == i.action) {
                    self.repeat = None;
                }
                continue;
            }
            if self.entry.is_some() {
                if matches!(i.action, Action::Back) {
                    self.finish_entry(ctx, false);
                } else if matches!(i.action, Action::Start) {
                    self.finish_entry(ctx, true);
                }
                continue;
            }
            match i.action {
                Action::Up => self.vertical(ctx, -1),
                Action::Down => self.vertical(ctx, 1),
                Action::Left | Action::Right => {
                    let d = if i.action == Action::Left { -1 } else { 1 };
                    self.horizontal(ctx, d, 0);
                    self.repeat = Some((i.action, ctx.now + REPEAT_DELAY, 1));
                }
                Action::PrevGroup => self.vertical_tab(-1),
                Action::NextGroup => self.vertical_tab(1),
                Action::Start => {
                    let n = match self.column {
                        Column::Tabs => self.enter_rows(ctx),
                        Column::Rows => {
                            let rows = self.rows(ctx);
                            match rows.get(self.row).cloned() {
                                Some(r) => self.activate(ctx, &r),
                                None => Next::Stay,
                            }
                        }
                    };
                    if !matches!(n, Next::Stay) {
                        return n;
                    }
                }
                Action::Back => match self.column {
                    Column::Rows => self.column = Column::Tabs,
                    Column::Tabs => return Next::Menu,
                },
                _ => {}
            }
        }
        if let Some((a, next, k)) = self.repeat {
            if ctx.now >= next && self.column == Column::Rows {
                let rows = self.rows(ctx);
                if matches!(
                    rows.get(self.row).map(|r| &r.kind),
                    Some(Kind::Value { .. })
                ) {
                    self.horizontal(ctx, if a == Action::Left { -1 } else { 1 }, k);
                }
                self.repeat = Some((a, next + REPEAT_EVERY, k + 1));
            }
        }
        self.keep_visible(ctx);
        Next::Stay
    }

    fn vertical_tab(&mut self, d: i32) {
        self.tab = (self.tab as i32 + d).clamp(0, TABS.len() as i32 - 1) as usize;
        self.row = 0;
        self.scroll = 0;
        self.column = Column::Rows;
        if self.tab() == Tab::Offset {
            self.column = Column::Tabs;
        }
    }

    /// Top of the first row: under the section title (and, for Songs,
    /// under the "SONG FOLDERS" line).
    fn rows_top(&self) -> f32 {
        if self.tab() == Tab::Library {
            PANEL.y + 122.0
        } else {
            PANEL.y + 96.0
        }
    }

    /// Bottom of the row list: Controls keeps the XInput note under it.
    fn rows_bottom(&self) -> f32 {
        match self.tab() {
            Tab::Controls => BOTTOM - NOTE_H - 16.0,
            Tab::Lights => BOTTOM - LIGHTS_H - 16.0,
            Tab::Optimize if self.opt.live => BOTTOM - OPT_H - 16.0,
            Tab::Report => BOTTOM - REPORT_H - 16.0,
            _ => BOTTOM,
        }
    }

    fn per_page(&self) -> usize {
        ((self.rows_bottom() - self.rows_top() + ROW_GAP) / (ROW_H + ROW_GAP)).floor() as usize
    }

    fn keep_visible(&mut self, ctx: &Ctx) {
        let n = self.rows(ctx).len();
        let per = self.per_page();
        self.row = self.row.min(n.saturating_sub(1));
        if self.column == Column::Rows {
            if self.row < self.scroll {
                self.scroll = self.row;
            } else if self.row >= self.scroll + per {
                self.scroll = self.row + 1 - per;
            }
        }
        self.scroll = self.scroll.min(n.saturating_sub(per));
    }

    // ---- mouse ------------------------------------------------------------------------

    /// The BACK key hint in the footer (clicking it leaves Settings).
    fn back_button() -> Rect {
        Rect::new(BACK_HINT_X, H - 36.0 - 34.0, 160.0, 34.0)
    }

    fn tab_rect(i: usize) -> Rect {
        Rect::new(TABS_X, TOP + i as f32 * (TAB_H + TAB_GAP), TABS_W, TAB_H)
    }

    /// Width of the rows: Theme leaves room for the skin preview.
    fn content_w(&self) -> f32 {
        if self.tab() == Tab::Theme {
            CONTENT_W - PREVIEW_W - 24.0
        } else {
            CONTENT_W
        }
    }

    /// The note skin preview box (Theme).
    fn preview_rect(&self) -> Rect {
        let top = self.rows_top();
        Rect::new(
            CONTENT_X + CONTENT_W - PREVIEW_W,
            top,
            PREVIEW_W,
            BOTTOM - top,
        )
    }

    fn row_rect(&self, i: usize) -> Option<Rect> {
        let k = i.checked_sub(self.scroll)?;
        (k < self.per_page()).then(|| {
            Rect::new(
                CONTENT_X,
                self.rows_top() + k as f32 * (ROW_H + ROW_GAP),
                self.content_w(),
                ROW_H,
            )
        })
    }

    fn value_arrows(r: Rect) -> (Rect, Rect) {
        let s = 44.0;
        let y = r.y + (r.h - s) * 0.5;
        (
            Rect::new(r.x + (r.w - 470.0).min(560.0), y, s, s),
            Rect::new(r.x + r.w - 20.0 - s, y, s, s),
        )
    }

    fn right_button(r: Rect, w: f32) -> Rect {
        Rect::new(r.x + r.w - 12.0 - w, r.y + (r.h - 44.0) * 0.5, w, 44.0)
    }

    /// Move up, move down and Remove on a folder card.
    fn folder_buttons(r: Rect) -> [Rect; 3] {
        let y = r.y + (r.h - 44.0) * 0.5;
        let rm = Rect::new(r.x + r.w - 12.0 - 104.0, y, 104.0, 44.0);
        let dn = Rect::new(rm.x - 16.0 - 44.0, y, 44.0, 44.0);
        let up = Rect::new(dn.x - 16.0 - 44.0, y, 44.0, 44.0);
        [up, dn, rm]
    }

    /// Chip rects of a bindings row (the last is "+ Add", kept at the right
    /// end; chips that do not fit before it get an empty rect).
    fn chip_rects(frame_measure: &dyn Fn(&str) -> f32, r: Rect, chips: &[String]) -> Vec<Rect> {
        let (y, h) = (r.y + 10.0, r.h - 20.0);
        let add_w = frame_measure("+ Add") + 40.0;
        let mut x = r.x + 260.0;
        let mut out = Vec::new();
        let mut full = false;
        for c in chips {
            let w = frame_measure(c) + 40.0;
            if full || x + w > r.x + r.w - 12.0 - add_w - 10.0 {
                full = true;
                out.push(Rect::new(x, y, 0.0, 0.0));
                continue;
            }
            out.push(Rect::new(x, y, w, h));
            x += w + 10.0;
        }
        out.push(Rect::new(x, y, add_w, h));
        out
    }

    fn update_mouse(&mut self, ctx: &mut Ctx) -> Next {
        let scroll = ctx.pointer.take_scroll();
        if scroll != 0 {
            let n = self.rows(ctx).len();
            let per = self.per_page();
            self.scroll =
                (self.scroll as i32 + scroll).clamp(0, n.saturating_sub(per) as i32) as usize;
        }
        if ctx.pointer.take_right_click() {
            if self.entry.is_some() {
                self.finish_entry(ctx, false);
                return Next::Stay;
            }
            return Next::Menu;
        }
        let Some((c, held)) = ctx.pointer.take_press() else {
            return Next::Stay;
        };
        if held {
            // A held click repeats only on a value's arrows (and the value).
            self.held_steps += 1;
            self.repeat_value(ctx, c);
            return Next::Stay;
        }
        self.held_steps = 0;
        if self.entry.is_some() {
            let on_entry = self
                .rows(ctx)
                .iter()
                .position(|r| r.id == self.entry_row)
                .and_then(|i| self.row_rect(i))
                .is_some_and(|r| r.contains(c));
            if !on_entry {
                self.finish_entry(ctx, false);
            } else {
                // Click on the entry's button = add.
                if let Some(r) = self
                    .rows(ctx)
                    .iter()
                    .position(|r| r.id == self.entry_row)
                    .and_then(|i| self.row_rect(i))
                {
                    if Self::right_button(r, 160.0).contains(c) {
                        self.finish_entry(ctx, true);
                    }
                }
                return Next::Stay;
            }
        }
        if Self::back_button().contains(c) {
            return Next::Menu;
        }
        for (i, tab) in TABS.iter().enumerate() {
            if Self::tab_rect(i).contains(c) {
                self.tab = i;
                self.row = 0;
                self.scroll = 0;
                self.column = Column::Tabs;
                if *tab == Tab::Offset {
                    return Next::Offset;
                }
                return Next::Stay;
            }
        }
        let rows = self.rows(ctx);
        for (i, row) in rows.iter().enumerate() {
            let Some(r) = self.row_rect(i) else { continue };
            if !r.contains(c) {
                continue;
            }
            self.column = Column::Rows;
            self.row = i;
            match &row.kind {
                Kind::Value { dec, inc, .. } => {
                    let (l, rr) = Self::value_arrows(r);
                    if l.contains(c) && *dec {
                        self.change(ctx, row.id, -1, 0);
                    } else if *inc && (rr.contains(c) || (c[0] > l.x + l.w && c[0] < rr.x)) {
                        // The right arrow, or the value itself, steps forward;
                        // the label only focuses the row.
                        self.change(ctx, row.id, 1, 0);
                    }
                }
                Kind::Button { .. } => {
                    if row.label.is_empty() || Self::right_button(r, 320.0).contains(c) {
                        return self.activate(ctx, row);
                    }
                }
                Kind::Item { .. } => {
                    if Self::right_button(r, 160.0).contains(c) {
                        return self.activate(ctx, row);
                    }
                }
                Kind::Folder { fixed: false, .. } => {
                    for (k, b) in Self::folder_buttons(r).iter().enumerate() {
                        if b.contains(c) {
                            self.sub = k;
                            return self.activate(ctx, row);
                        }
                    }
                }
                Kind::Swatch { .. } => {
                    if c[0] > r.x + 240.0 {
                        return self.activate(ctx, row);
                    }
                }
                Kind::Bindings { .. } => {
                    // Chip widths depend on measured text: use the last draw's.
                    let rects = self
                        .chip_cache
                        .borrow()
                        .iter()
                        .find(|(id, _)| *id == row.id)
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default();
                    for (k, cr) in rects.iter().enumerate() {
                        if cr.contains(c) {
                            self.sub = k;
                            return self.activate(ctx, row);
                        }
                    }
                }
                _ => {}
            }
            return Next::Stay;
        }
        Next::Stay
    }

    // ---- drawing ----------------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        theme::backdrop(frame);
        ui::visualizer_lines(frame, [1200.0, 560.0], 1.3, [900.0, 2000.0]);

        // Title line.
        ui::label(
            frame,
            f.bold,
            "Settings",
            TABS_X,
            77.0,
            48.0,
            pal().text,
            Align::Left,
        );
        let tw = frame.measure_text(f.bold, "Settings", 48.0)[0];
        ui::label(
            frame,
            f.semi,
            "Saved as you change things",
            TABS_X + tw + 20.0,
            84.0,
            20.0,
            pal().text,
            Align::Left,
        );

        // The logo, small, at the right end of the title line.
        ui::brand_logo(
            frame,
            ctx.logo,
            PANEL.x + PANEL.w,
            77.0,
            ui::BRAND_LOGO_H + 10.0,
            Align::Right,
            1.0,
        );

        // Section list.
        for (i, t) in TABS.iter().enumerate() {
            let r = Self::tab_rect(i);
            let sel = i == self.tab;
            let focused = sel && self.column == Column::Tabs;
            let hot = hit(ctx.pointer.pos, r);
            if sel {
                ui::glow(frame, r, 12.0, [-4.0, 4.0], 14.0, pal().accent, 0.4);
                ui::glow(frame, r, 12.0, [4.0, -4.0], 14.0, pal().highlight_end, 0.3);
            }
            let fill = if sel {
                pal().row.lerp(pal().accent, 0.04).with_alpha(0.85)
            } else if hot {
                pal().tile_active
            } else {
                pal().row.with_alpha(0.75)
            };
            frame.round_rect(r, 12.0, fill);
            if sel {
                ui::gradient_border(
                    frame,
                    r,
                    12.0,
                    if focused { 3.0 } else { 2.0 },
                    &ui::ring_hot(),
                );
                frame.round_rect(
                    Rect::new(r.x + 20.0, r.y + r.h * 0.5 - 12.0, 8.0, 24.0),
                    4.0,
                    pal().accent,
                );
            } else {
                ui::gradient_border(frame, r, 12.0, 1.5, &ui::ring_quiet());
            }
            ui::label(
                frame,
                f.semi,
                t.label(),
                r.x + 42.0,
                r.y + r.h * 0.5,
                21.0,
                pal().text,
                Align::Left,
            );
        }

        // The panel.
        frame.round_rect(PANEL, 16.0, pal().row.with_alpha(0.8));
        ui::gradient_border(frame, PANEL, 16.0, 1.5, &ui::ring_quiet());
        let title_cy = PANEL.y + 32.0 + 20.0;
        ui::label(
            frame,
            f.bold,
            self.tab().label(),
            CONTENT_X,
            title_cy,
            32.0,
            pal().text,
            Align::Left,
        );
        if self.tab() == Tab::Library {
            let shown = ctx.library.songs.len();
            let dups: usize = ctx.library.roots.iter().map(|r| r.duplicates).sum();
            let missing = ctx.library.stats.missing_audio;
            let mut total = plural(shown, "song");
            if dups > 0 {
                total.push_str(&format!(" \u{b7} {} hidden", plural(dups, "duplicate")));
            }
            if missing > 0 {
                total.push_str(&format!(" \u{b7} {missing} missing audio"));
            }
            ui::label(
                frame,
                f.semi,
                &total,
                CONTENT_X + CONTENT_W,
                title_cy,
                20.0,
                pal().text,
                Align::Right,
            );
            ui::spaced(
                frame,
                f.bold,
                "SONG FOLDERS \u{b7} TOP FOLDER WINS WHEN A SONG IS IN MORE THAN ONE",
                CONTENT_X,
                self.rows_top() - 20.0,
                15.0,
                3.0,
                pal().text,
                Align::Left,
            );
        }

        let rows = self.rows(ctx);
        for (i, row) in rows.iter().enumerate() {
            if let Some(r) = self.row_rect(i) {
                self.draw_row(ctx, frame, i, row, r);
            }
        }
        let per = self.per_page();
        if rows.len() > per {
            let top = self.rows_top();
            let track = Rect::new(
                CONTENT_X + self.content_w() + 18.0,
                top,
                6.0,
                per as f32 * (ROW_H + ROW_GAP) - ROW_GAP,
            );
            frame.round_rect(track, 3.0, pal().outline.with_alpha(0.25));
            let h = track.h * per as f32 / rows.len() as f32;
            let y = track.y + (track.h - h) * self.scroll as f32 / (rows.len() - per) as f32;
            frame.round_rect(Rect::new(track.x, y, 6.0, h), 3.0, pal().outline);
        }

        match self.tab() {
            Tab::Controls => draw_xinput_note(ctx, frame),
            Tab::Theme => self.draw_skin_preview(ctx, frame),
            Tab::Lights => draw_lights_live(ctx, frame),
            Tab::Optimize if self.opt.live => draw_optimizer_live(ctx, frame),
            Tab::Report => self.draw_report(ctx, frame),
            _ => {}
        }
        self.draw_footer(ctx, frame);
    }

    /// The report, a page at a time, under its rows.
    fn draw_report(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let Some(s) = &self.report else {
            return;
        };
        let f = &ctx.fonts;
        let r = Rect::new(CONTENT_X, BOTTOM - REPORT_H, CONTENT_W, REPORT_H);
        frame.round_rect(r, 12.0, pal().card);
        ui::spaced(
            frame,
            f.bold,
            "THE REPORT \u{b7} NOTHING IS POSTED UNTIL YOU SUBMIT IT IN YOUR BROWSER",
            r.x + 24.0,
            r.y + 26.0,
            14.0,
            3.0,
            pal().text,
            Align::Left,
        );
        let lines = s.lines.iter().skip(s.page * REPORT_LINES);
        for (i, l) in lines.take(REPORT_LINES).enumerate() {
            let y = r.y + 62.0 + i as f32 * REPORT_LINE_H;
            let l = theme::fit_text(frame, f.body, l, 17.0, r.w - 48.0);
            ui::label(
                frame,
                f.body,
                &l,
                r.x + 24.0,
                y,
                17.0,
                pal().text,
                Align::Left,
            );
        }
    }

    /// Key hints along the bottom; a message or the bind prompt on the right.
    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let cy = H - 36.0 - 17.0;
        let px = 19.0;
        let mut x = TABS_X;
        let cap = |frame: &mut Frame<'_>,
                   x: &mut f32,
                   cap: &str,
                   arrows: Option<[Dir; 2]>,
                   filled: bool,
                   text: &str| {
            let cw = match arrows {
                Some(_) => 68.0,
                None => frame.measure_text(f.xbold, cap, px)[0] + if filled { 24.0 } else { 20.0 },
            };
            let r = Rect::new(*x, cy - 16.0, cw, 32.0);
            if filled {
                frame.round_rect(r, 9.0, pal().accent);
            } else {
                frame.round_border(r, 9.0, 2.0, pal().outline);
            }
            match arrows {
                Some([a, b]) => {
                    ui::tri(frame, [r.x + 21.0, cy], 12.0, a, pal().text);
                    ui::tri(frame, [r.x + 47.0, cy], 12.0, b, pal().text);
                }
                None => ui::label(
                    frame,
                    f.xbold,
                    cap,
                    r.x + cw * 0.5,
                    cy,
                    px,
                    pal().text,
                    Align::Center,
                ),
            }
            *x += cw + 10.0;
            ui::label(frame, f.body, text, *x, cy, px, pal().text, Align::Left);
            *x += frame.measure_text(f.body, text, px)[0] + 40.0;
        };
        let rows_col = self.column == Column::Rows;
        cap(frame, &mut x, "", Some([Dir::Up, Dir::Down]), false, "Move");
        cap(
            frame,
            &mut x,
            "",
            Some([Dir::Left, Dir::Right]),
            false,
            if rows_col { "Change" } else { "Open" },
        );
        cap(
            frame,
            &mut x,
            "START",
            None,
            true,
            if rows_col { "Select / rebind" } else { "Open" },
        );
        cap(
            frame,
            &mut x,
            "BACK",
            None,
            false,
            if rows_col { "Sections" } else { "Done" },
        );
        let (text, color) = match (&self.listen, &self.message) {
            (Some(l), _) => (
                format!(
                    "Press any button or key for P{} {} ({:.0} s) \u{b7} click to cancel",
                    self.slot,
                    action_label(l.action),
                    (LISTEN_SECS - (self.now - l.since)).max(0.0).ceil()
                ),
                pal().accent,
            ),
            (None, Some((m, _, err))) => (m.clone(), if *err { pal().accent } else { pal().text }),
            (None, None) => (
                "Mouse: click anything \u{b7} scroll to move \u{b7} right-click = Back".to_string(),
                pal().text,
            ),
        };
        let room = W - 64.0 - x;
        let text = theme::fit_text(frame, f.body, &text, px, room.max(100.0));
        ui::label(frame, f.body, &text, W - 64.0, cy, px, color, Align::Right);
    }

    /// The skin the Theme preview shows: the focused skin row's, else
    /// player 1's.
    fn preview_skin(&self, ctx: &Ctx) -> String {
        let g = &ctx.store.settings().gameplay;
        let p = match self.rows(ctx).get(self.row).map(|r| r.id) {
            Some(RowId::NoteSkin(p)) if self.column == Column::Rows => p,
            _ => 1,
        };
        g.noteskin_for(p).to_string()
    }

    /// Theme: notes scrolling past receptors in the previewed skin (120
    /// BPM: 4ths, 8ths, 16ths, a hold and a mine), its status and where
    /// skins go.
    fn draw_skin_preview(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let b = self.preview_rect();
        frame.round_rect(b, 14.0, pal().card.with_alpha(0.9));
        frame.round_border(b, 14.0, 1.5, pal().outline.with_alpha(0.45));
        let name = self.preview_skin(ctx);
        let info = ctx
            .store
            .noteskins()
            .into_iter()
            .find(|k| k.name.eq_ignore_ascii_case(&name));
        let label = info.as_ref().map_or(name.clone(), |k| k.label.clone());
        ui::spaced(
            frame,
            f.bold,
            "PREVIEW",
            b.x + 24.0,
            b.y + 30.0,
            14.0,
            3.0,
            pal().text,
            Align::Left,
        );
        let title = theme::fit_text(frame, f.bold, &label, 22.0, b.w - 48.0);
        ui::label(
            frame,
            f.bold,
            &title,
            b.x + 24.0,
            b.y + 60.0,
            22.0,
            pal().text,
            Align::Left,
        );
        let (status, status_color) = match ctx.skins.status(&name) {
            crate::skins::SkinStatus::Builtin => ("Built in".to_string(), pal().text),
            crate::skins::SkinStatus::Loading | crate::skins::SkinStatus::Unknown => {
                ("Loading\u{2026}".to_string(), pal().judgment_perfect)
            }
            crate::skins::SkinStatus::Ready(w) if w.is_empty() => {
                ("Ready".to_string(), pal().judgment_great)
            }
            crate::skins::SkinStatus::Ready(w) => (
                format!("Ready \u{b7} {}", w.join("; ")),
                pal().judgment_perfect,
            ),
            crate::skins::SkinStatus::Failed(e) => (
                format!("Can't load: {e} (Cyber shown)"),
                pal().judgment_miss,
            ),
        };
        let source = info.as_ref().map_or("", |k| match k.source {
            assets::SkinSource::Builtin => "StepStream",
            assets::SkinSource::Bundled => "Bundled",
            assets::SkinSource::User => "Your NoteSkins folder",
            assets::SkinSource::Folder => "Extra skin folder",
        });

        // The field: receptors near the top, notes rising from below.
        let field = Rect::new(b.x + 16.0, b.y + 84.0, b.w - 32.0, b.h - 84.0 - 150.0);
        let size = 72.0f32.min((field.w - 24.0) / 4.0);
        let receptor_y = field.y + size * 0.5 + 12.0;
        let ppb = size * 1.6;
        let beat = (self.now * 2.0) as f32;
        let lanes_x: Vec<f32> = (0..4)
            .map(|c| field.x + field.w * 0.5 + (c as f32 - 1.5) * size)
            .collect();
        // One bar, repeating: (beat in bar, column, kind, hold beats).
        const BAR: [(f32, u8, NoteKind, f32); 9] = [
            (0.0, 0, NoteKind::Tap, 0.0),
            (0.5, 2, NoteKind::Tap, 0.0),
            (1.0, 1, NoteKind::Tap, 0.0),
            (1.5, 3, NoteKind::Tap, 0.0),
            (2.0, 0, NoteKind::Hold, 1.5),
            (2.25, 2, NoteKind::Tap, 0.0),
            (2.75, 3, NoteKind::Tap, 0.0),
            (3.0, 3, NoteKind::Mine, 0.0),
            (3.5, 1, NoteKind::Tap, 0.0),
        ];
        let quant = |nb: f32| match ((nb.fract() * 4.0).round() as i32) % 4 {
            0 => Quant::Q4,
            2 => Quant::Q8,
            _ => Quant::Q16,
        };
        let mut lanes: Vec<LaneView> = lanes_x
            .iter()
            .enumerate()
            .map(|(c, x)| LaneView::new(*x, dance_rotation(c)))
            .collect();
        let mut notes = Vec::new();
        let bar0 = (beat / 4.0).floor() * 4.0;
        let visible = (field.y + field.h - receptor_y) / ppb + 1.0;
        let mut k = bar0 - 4.0;
        while k < beat + visible {
            for (nb, col, kind, len) in BAR {
                let at = k + nb;
                let lane = &mut lanes[usize::from(col)];
                if kind != NoteKind::Mine && at <= beat {
                    // Already hit: an explosion and a press glow.
                    let age = (beat - at) * 0.5;
                    let done = (beat - (at + len)).max(0.0) * 0.5;
                    if done < 0.4 {
                        lane.explosion = Some(Explosion {
                            tier: 0,
                            age: if len > 0.0 { done } else { age },
                            bright: false,
                            grey: false,
                        });
                        lane.glow = (1.0 - done * 4.0).clamp(0.0, 1.0);
                    }
                }
                if kind == NoteKind::Hold && at <= beat && beat < at + len {
                    lane.holding = true;
                    notes.push(NoteView {
                        column: col,
                        y: receptor_y,
                        quant: quant(nb),
                        kind,
                        hold_length: (at + len - beat) * ppb,
                        hold_state: HoldState::Held,
                        alpha: 1.0,
                        dx: 0.0,
                        zoom: 1.0,
                        spin: 0.0,
                        glow: 0.0,
                        path: Default::default(),
                        grey: false,
                    });
                    continue;
                }
                if at < beat || at > beat + visible {
                    continue;
                }
                let y = receptor_y + (at - beat) * ppb;
                let bottom = field.y + field.h;
                if y > bottom - size * 0.25 {
                    continue;
                }
                notes.push(NoteView {
                    column: col,
                    y,
                    quant: quant(nb),
                    kind,
                    // Hold bodies stop at the info card.
                    hold_length: (len * ppb).min(bottom - y),
                    hold_state: HoldState::Pending,
                    alpha: ((field.y + field.h - y) / (size * 0.8)).clamp(0.0, 1.0),
                    dx: 0.0,
                    zoom: 1.0,
                    spin: 0.0,
                    glow: 0.0,
                    path: Default::default(),
                    grey: false,
                });
            }
            k += 4.0;
        }
        notes.sort_by(|a, b| a.y.total_cmp(&b.y));
        frame.notefield(&NotefieldView {
            lanes: &lanes,
            receptor_y,
            note_size: size,
            notes: &notes,
            beat_pulse: (1.0 - beat.fract()).powi(3),
            beat,
            alpha: 1.0,
            skin: ctx.skins.resolve(&name),
            accent: theme::player_color(1),
            hold_path: &[],
        });
        // Notes slide under the info card at the bottom.
        let card = Rect::new(b.x + 1.0, b.y + b.h - 150.0, b.w - 2.0, 149.0);
        frame.round_rect(card, 14.0, pal().card);
        frame.rect(
            Rect::new(card.x + 16.0, card.y, card.w - 32.0, 1.5),
            pal().outline.with_alpha(0.35),
        );
        let mut y = card.y + 26.0;
        let line = |frame: &mut Frame<'_>,
                    y: &mut f32,
                    font,
                    text: &str,
                    px: f32,
                    color: Color,
                    max: usize| {
            for l in ui::wrap(frame, font, text, px, card.w - 48.0)
                .iter()
                .take(max)
            {
                ui::label(frame, font, l, card.x + 24.0, *y, px, color, Align::Left);
                *y += px + 7.0;
            }
        };
        let st = if source.is_empty() {
            status
        } else {
            format!("{source} \u{b7} {status}")
        };
        line(frame, &mut y, f.semi, &st, 17.0, status_color, 2);
        let folder = assets::user_dir(ctx.store.dir(), "NoteSkins");
        line(
            frame,
            &mut y,
            f.body,
            &format!(
                "Add StepMania 5 / ITGmania / OutFox dance skins to {}",
                folder.display()
            ),
            16.0,
            pal().faint,
            3,
        );
    }

    fn draw_row(&self, ctx: &Ctx, frame: &mut Frame<'_>, i: usize, row: &Row, r: Rect) {
        let f = &ctx.fonts;
        let focused = self.column == Column::Rows && i == self.row;
        let hot = hit(ctx.pointer.pos, r);
        let cy = r.y + r.h * 0.5;
        let pointer = ctx.pointer.pos;
        // The full-width dashed "+ Add folder" button.
        if let (RowId::AddRoot | RowId::LightsAdd, Kind::Button { label }) = (row.id, &row.kind) {
            if hot || focused {
                frame.round_rect(r, 12.0, pal().tile);
            }
            if focused {
                ui::gradient_border(frame, r, 12.0, 3.0, &ui::ring_hot());
            } else {
                ui::dashed_border(frame, r, 12.0, 2.0, pal().outline);
            }
            ui::label(
                frame,
                f.bold,
                label,
                r.x + r.w * 0.5,
                cy,
                20.0,
                pal().text,
                Align::Center,
            );
            return;
        }
        match &row.kind {
            Kind::Info { .. } => {}
            Kind::Folder { .. } => {
                frame.round_rect(r, 12.0, pal().tile);
                if !focused {
                    frame.round_border(
                        r,
                        12.0,
                        1.5,
                        pal().outline.with_alpha(if hot { 0.8 } else { 0.45 }),
                    );
                }
            }
            _ => {
                frame.round_rect(
                    r,
                    12.0,
                    if hot && !focused {
                        pal().tile_active
                    } else {
                        pal().tile
                    },
                );
            }
        }
        if focused && !matches!(row.kind, Kind::Info { .. }) {
            ui::gradient_border(frame, r, 12.0, 3.0, &ui::ring_hot());
        }
        if !row.label.is_empty() {
            let label = theme::fit_text(frame, f.semi, &row.label, 21.0, (r.w - 510.0).min(520.0));
            ui::label(
                frame,
                f.semi,
                &label,
                r.x + 20.0,
                cy,
                21.0,
                pal().text,
                Align::Left,
            );
        }
        match &row.kind {
            Kind::Value { value, dec, inc } => {
                let (l, rr) = Self::value_arrows(r);
                square_arrow(frame, l, Dir::Left, *dec, hit(pointer, l));
                square_arrow(frame, rr, Dir::Right, *inc, hit(pointer, rr));
                let cx = (l.x + l.w + rr.x) * 0.5;
                let v = theme::fit_text(frame, f.bold, value, 22.0, rr.x - l.x - l.w - 30.0);
                ui::label(frame, f.bold, &v, cx, cy, 22.0, pal().text, Align::Center);
                // Live motion meter for mice.
                if let RowId::Mouse(m) = row.id {
                    if let Some(mouse) = ctx.mice.get(m) {
                        let act = ctx
                            .mouse_activity
                            .iter()
                            .find(|a| a.backend_id == mouse.backend_id)
                            .map_or(0.0, |a| {
                                let fade = (1.0 - (ctx.now - a.at) / 0.4).clamp(0.0, 1.0) as f32;
                                (a.amount / 20.0).min(1.0) * fade
                            });
                        let mx = l.x - 90.0;
                        frame.round_rect(
                            Rect::new(mx, cy - 5.0, 60.0, 10.0),
                            5.0,
                            pal().outline.with_alpha(0.3),
                        );
                        if act > 0.0 {
                            frame.round_rect(
                                Rect::new(mx, cy - 5.0, 60.0 * act, 10.0),
                                5.0,
                                pal().accent,
                            );
                        }
                    }
                }
            }
            Kind::Button { label } => {
                let w = (frame.measure_text(f.bold, label, 17.0)[0] + 48.0).max(180.0);
                let b = Self::right_button(r, w);
                outline_button(frame, f, b, label, pal().outline, focused, hit(pointer, b));
            }
            Kind::Item { value } => {
                let v = theme::fit_text(frame, f.semi, value, 20.0, r.w - 200.0 - 260.0);
                ui::label(
                    frame,
                    f.semi,
                    &v,
                    r.x + 260.0,
                    cy,
                    20.0,
                    pal().text,
                    Align::Left,
                );
                let b = Self::right_button(r, 104.0);
                outline_button(
                    frame,
                    f,
                    b,
                    "Remove",
                    pal().judgment_miss,
                    focused,
                    hit(pointer, b),
                );
            }
            Kind::Folder {
                n,
                path,
                kind,
                count,
                status,
                status_color,
                fixed,
            } => {
                ui::label(
                    frame,
                    f.xbold,
                    &n.to_string(),
                    r.x + 34.0,
                    cy,
                    20.0,
                    pal().text,
                    Align::Center,
                );
                let [up, dn, rm] = Self::folder_buttons(r);
                let status_r = up.x - 16.0;
                let count_r = status_r - 150.0 - 16.0;
                let path_w = count_r - 150.0 - 16.0 - (r.x + 64.0);
                let pv = theme::fit_text(frame, f.semi, path, 20.0, path_w);
                ui::label(
                    frame,
                    f.semi,
                    &pv,
                    r.x + 64.0,
                    cy - 11.0,
                    20.0,
                    pal().text,
                    Align::Left,
                );
                let kv = theme::fit_text(frame, f.medium, kind, 16.0, path_w);
                ui::label(
                    frame,
                    f.medium,
                    &kv,
                    r.x + 64.0,
                    cy + 13.0,
                    16.0,
                    pal().text,
                    Align::Left,
                );
                ui::label(
                    frame,
                    f.semi,
                    count,
                    count_r,
                    cy,
                    20.0,
                    pal().text,
                    Align::Right,
                );
                ui::label(
                    frame,
                    f.semi,
                    status,
                    status_r,
                    cy,
                    17.0,
                    *status_color,
                    Align::Right,
                );
                if !*fixed {
                    let sel = |k: usize| focused && self.sub == k;
                    square_arrow(frame, up, Dir::Up, *n > 1, hit(pointer, up));
                    square_arrow(frame, dn, Dir::Down, true, hit(pointer, dn));
                    for (k, b) in [up, dn].iter().enumerate() {
                        if sel(k) {
                            frame.round_border(ui::inset(*b, -4.0), 12.0, 2.0, pal().text);
                        }
                    }
                    outline_button(
                        frame,
                        f,
                        rm,
                        "Remove",
                        pal().judgment_miss,
                        sel(2),
                        hit(pointer, rm),
                    );
                }
            }
            Kind::Entry { value } => {
                let tr = Rect::new(r.x + 250.0, r.y + 10.0, r.w - 250.0 - 140.0, r.h - 20.0);
                frame.round_rect(tr, 10.0, pal().row);
                frame.round_border(tr, 10.0, 2.0, pal().accent);
                let colour = row.id.color_path().is_some();
                let lights = row.id == RowId::LightsAdd;
                let shown = if value.is_empty() {
                    if colour {
                        "Type a colour like #EC008C, Enter saves it"
                    } else if lights {
                        "sextet:COM3  \u{b7}  sextet-file:PATH  \u{b7}  wled:192.168.1.50/60  \u{b7}  e131:multicast/1/170  \u{b7}  pacto"
                    } else {
                        "Type a folder path (a Dropbox or Google Drive folder works), Enter adds it"
                    }
                } else {
                    value
                };
                let col = if value.is_empty() {
                    pal().faint
                } else {
                    pal().text
                };
                let v = theme::fit_text(frame, f.body, shown, 20.0, tr.w - 30.0);
                ui::label(frame, f.body, &v, tr.x + 14.0, cy, 20.0, col, Align::Left);
                if !value.is_empty() && (self.now * 2.0).fract() < 0.6 {
                    let w = frame.measure_text(f.body, &v, 20.0)[0];
                    frame.rect(
                        Rect::new(tr.x + 16.0 + w, cy - 13.0, 2.0, 26.0),
                        pal().accent,
                    );
                }
                let b = Self::right_button(r, 104.0);
                let hb = hit(pointer, b);
                frame.round_rect(
                    b,
                    10.0,
                    if hb {
                        pal().accent.lerp(Color::WHITE, 0.12)
                    } else {
                        pal().accent
                    },
                );
                ui::label(
                    frame,
                    f.bold,
                    if colour { "Save" } else { "Add" },
                    b.x + b.w * 0.5,
                    cy,
                    18.0,
                    pal().text,
                    Align::Center,
                );
            }
            Kind::Bindings { chips, fallback } => {
                let measure = |s: &str| frame.measure_text(f.semi, s, 18.0)[0];
                let rects = Self::chip_rects(&measure, r, chips);
                {
                    let mut cache = self.chip_cache.borrow_mut();
                    cache.retain(|(id, _)| *id != row.id);
                    cache.push((row.id, rects.clone()));
                }
                for (k, cr) in rects.iter().enumerate() {
                    if cr.w <= 0.0 {
                        continue;
                    }
                    let is_add = k == chips.len();
                    let sel = focused && self.sub == k;
                    let chot = hit(pointer, *cr);
                    let listening = is_add
                        && self
                            .listen
                            .as_ref()
                            .is_some_and(|l| RowId::CtlAction(l.action) == row.id);
                    let fill = if sel || chot {
                        pal().tile_active
                    } else {
                        pal().row.lerp(pal().tile, 0.6)
                    };
                    frame.round_rect(*cr, 10.0, fill);
                    let (bcol, bwid) = if sel {
                        (pal().accent, 2.5)
                    } else if is_add {
                        (pal().outline, 1.5)
                    } else {
                        (pal().outline.with_alpha(0.45), 1.5)
                    };
                    frame.round_border(*cr, 10.0, bwid, bcol);
                    let text = if listening {
                        "Press...".to_string()
                    } else if is_add {
                        "+ Add".to_string()
                    } else {
                        chips[k].clone()
                    };
                    let col = if is_add { pal().accent } else { pal().text };
                    ui::label(
                        frame,
                        f.semi,
                        &text,
                        cr.x + 16.0,
                        cy,
                        18.0,
                        col,
                        Align::Left,
                    );
                    if !is_add && (sel || chot) {
                        ui::cross(frame, [cr.x + cr.w - 20.0, cy], 12.0, 3.0, pal().accent);
                    }
                }
                if *fallback && chips.is_empty() {
                    let x = rects.last().map_or(r.x + 400.0, |c| c.x + c.w + 20.0);
                    ui::label(
                        frame,
                        f.body,
                        "uses the Game binding",
                        x,
                        cy,
                        18.0,
                        pal().faint,
                        Align::Left,
                    );
                }
            }
            Kind::Swatch { hex, color } => {
                let sw = Rect::new(r.x + 300.0, cy - 20.0, 48.0, 40.0);
                frame.round_rect(sw, 9.0, *color);
                frame.round_border(sw, 9.0, 2.0, Color::WHITE.with_alpha(0.35));
                ui::label(
                    frame,
                    f.bold,
                    hex,
                    sw.x + sw.w + 20.0,
                    cy,
                    19.0,
                    pal().text,
                    Align::Left,
                );
                let b = Self::right_button(r, 104.0);
                outline_button(frame, f, b, "Edit", pal().outline, focused, hit(pointer, b));
            }
            Kind::Info { value } => {
                for (k, line) in ui::wrap(frame, f.semi, value, 20.0, r.w - 40.0)
                    .iter()
                    .enumerate()
                {
                    ui::label(
                        frame,
                        f.semi,
                        line,
                        r.x,
                        r.y + 20.0 + k as f32 * 30.0,
                        20.0,
                        pal().text,
                        Align::Left,
                    );
                }
            }
        }
    }
}

/// Lights: every light as a lamp, lit live (the cabinet's marquee and
/// bass, then pads 1-4), under the rows.
fn draw_lights_live(ctx: &Ctx, frame: &mut Frame<'_>) {
    let f = &ctx.fonts;
    let r = Rect::new(CONTENT_X, BOTTOM - LIGHTS_H, CONTENT_W, LIGHTS_H);
    frame.round_rect(r, 12.0, pal().card);
    let st = ctx.lights.status();
    let lit = |name: &str| st.lit.contains(&name);
    let headline = if st.testing_s > 0.0 {
        "LIVE \u{b7} TEST PATTERN"
    } else if st.enabled {
        "LIVE"
    } else {
        "LIVE \u{b7} LIGHTS OFF (TURN ON ABOVE)"
    };
    ui::spaced(
        frame,
        f.bold,
        headline,
        r.x + 24.0,
        r.y + 24.0,
        14.0,
        3.0,
        pal().text,
        Align::Left,
    );
    let lamp = |frame: &mut Frame<'_>, rr: Rect, on: bool, color: Color| {
        if on {
            ui::glow(frame, rr, 8.0, [0.0, 0.0], 12.0, color, 0.6);
            frame.round_rect(rr, 8.0, color);
        } else {
            frame.round_rect(rr, 8.0, pal().row);
            frame.round_border(rr, 8.0, 1.5, pal().outline.with_alpha(0.4));
        }
    };
    let top = r.y + 44.0;
    // Cabinet: marquee 2x2 and the two bass lamps.
    let cx = r.x + 24.0;
    let marquee = ["marquee_ul", "marquee_ur", "marquee_ll", "marquee_lr"];
    for (k, name) in marquee.iter().enumerate() {
        let (gx, gy) = ((k % 2) as f32, (k / 2) as f32);
        let rr = Rect::new(cx + gx * 64.0, top + gy * 32.0, 56.0, 26.0);
        lamp(frame, rr, lit(name), pal().accent);
    }
    for (k, name) in ["bass_l", "bass_r"].iter().enumerate() {
        let rr = Rect::new(cx + k as f32 * 64.0, top + 68.0, 56.0, 20.0);
        lamp(frame, rr, lit(name), pal().accent2);
    }
    let caption_y = r.y + r.h - 16.0;
    ui::label(
        frame,
        f.semi,
        "Cabinet",
        cx + 60.0,
        caption_y,
        15.0,
        pal().text,
        Align::Center,
    );
    // Pads: a 3x3 grid each, arrows in the edges and Start in the middle.
    let pad_w = 120.0;
    let gap = (r.w - 200.0 - 4.0 * pad_w) / 4.0;
    let cell = 30.0;
    let places = [(0.0, 1.0), (1.0, 2.0), (1.0, 0.0), (2.0, 1.0), (1.0, 1.0)];
    let buttons = ["left", "down", "up", "right", "start"];
    for p in 0..usize::from(ctx.args.pads.players()) {
        let px = r.x + 200.0 + gap * 0.5 + p as f32 * (pad_w + gap);
        let color = theme::player_color(p + 1);
        for (b, (gx, gy)) in places.iter().enumerate() {
            let name = format!("p{}_{}", p + 1, buttons[b]);
            let rr = Rect::new(
                px + gx * (cell + 6.0),
                top + gy * (cell + 2.0) - 6.0,
                cell,
                cell,
            );
            let c = if b == 4 { pal().text } else { color };
            lamp(frame, rr, lit(&name), c);
        }
        ui::label(
            frame,
            f.semi,
            &format!("Pad {}", p + 1),
            px + 1.5 * cell + 6.0,
            caption_y,
            15.0,
            pal().text,
            Align::Center,
        );
    }
}

/// Optimize packs: progress (or the result) of the job, its songs as they
/// finish and any warnings, under the rows.
fn draw_optimizer_live(ctx: &Ctx, frame: &mut Frame<'_>) {
    let Some(s) = ctx.optimizer.status() else {
        return;
    };
    let f = &ctx.fonts;
    let r = Rect::new(CONTENT_X, BOTTOM - OPT_H, CONTENT_W, OPT_H);
    frame.round_rect(r, 12.0, pal().card);
    let head = match s.phase {
        Phase::Running => "PROGRESS",
        Phase::Cancelling => "STOPPING",
        Phase::Finished => "RESULT \u{b7} WAITING FOR YOUR CHOICE",
        Phase::Applied => "DONE \u{b7} USING THE OPTIMIZED COPY",
        Phase::Discarded => "DONE \u{b7} COPY DELETED",
        Phase::Cancelled => "CANCELLED",
        Phase::Failed => "FAILED",
    };
    ui::spaced(
        frame,
        f.bold,
        head,
        r.x + 24.0,
        r.y + 26.0,
        14.0,
        3.0,
        pal().text,
        Align::Left,
    );
    ui::label(
        frame,
        f.semi,
        &pack_name(&s.input),
        r.x + r.w - 24.0,
        r.y + 26.0,
        17.0,
        pal().text,
        Align::Right,
    );
    // The bar: files converted.
    let bar = Rect::new(r.x + 24.0, r.y + 48.0, r.w - 48.0, 18.0);
    frame.round_rect(bar, 9.0, pal().row);
    let frac = match s.phase {
        Phase::Finished | Phase::Applied | Phase::Discarded => 1.0,
        _ => s.fraction(),
    };
    if frac > 0.0 {
        let color = match s.phase {
            Phase::Failed | Phase::Cancelled | Phase::Cancelling => pal().judgment_miss,
            Phase::Finished | Phase::Applied => pal().judgment_great,
            _ => pal().accent,
        };
        frame.round_rect(
            Rect::new(bar.x, bar.y, (bar.w * frac).max(18.0), bar.h),
            9.0,
            color,
        );
    }
    let pct = |b: u64, a: u64| {
        if b == 0 {
            String::new()
        } else {
            format!(" ({:+.0}%)", 100.0 * (a as f64 - b as f64) / b as f64)
        }
    };
    let line = match &s.outcome {
        // A copy picked up from an earlier run: only its totals are known.
        Some(o) if s.files_total == 0 => format!(
            "Whole pack {} \u{2192} {}{}",
            size_label(o.bytes_before),
            size_label(o.bytes_after),
            pct(o.bytes_before, o.bytes_after)
        ),
        _ => format!(
            "{} of {} media files \u{b7} {} \u{2192} {}{} \u{b7} {}",
            s.files_done,
            s.files_total,
            size_label(s.media_before),
            size_label(s.media_after),
            pct(s.media_before, s.media_after),
            clock(s.elapsed_s)
        ),
    };
    ui::label(
        frame,
        f.semi,
        &line,
        r.x + 24.0,
        r.y + 90.0,
        17.0,
        pal().text,
        Align::Left,
    );
    // Songs, newest first, then warnings.
    let warnings: Vec<String> = s
        .outcome
        .as_ref()
        .map(|o| o.warnings.iter().take(3).cloned().collect())
        .unwrap_or_default();
    let line_h = 27.0;
    let top = r.y + 126.0;
    let rows = ((r.y + r.h - 14.0 - top) / line_h).floor() as usize;
    let song_rows = rows.saturating_sub(warnings.len());
    let right = r.x + r.w - 24.0;
    for (k, p) in s.songs.iter().rev().take(song_rows).enumerate() {
        let y = top + k as f32 * line_h;
        let sizes = format!(
            "{} \u{2192} {}{}",
            size_label(p.bytes_before),
            size_label(p.bytes_after),
            pct(p.bytes_before, p.bytes_after)
        );
        let sw = frame.measure_text(f.body, &sizes, 17.0)[0];
        let name = if p.song.is_empty() {
            "(pack folder)".to_string()
        } else {
            p.song.clone()
        };
        let name = theme::fit_text(frame, f.medium, &name, 17.0, r.w - 48.0 - sw - 24.0);
        ui::label(
            frame,
            f.medium,
            &name,
            r.x + 24.0,
            y,
            17.0,
            pal().text,
            Align::Left,
        );
        let color = if p.bytes_after < p.bytes_before {
            pal().judgment_great
        } else {
            pal().faint
        };
        ui::label(frame, f.body, &sizes, right, y, 17.0, color, Align::Right);
    }
    let shown = s.songs.len().min(song_rows);
    for (k, w) in warnings.iter().enumerate() {
        let y = top + (shown + k) as f32 * line_h;
        let w = theme::fit_text(frame, f.body, &format!("\u{26a0} {w}"), 16.0, r.w - 48.0);
        ui::label(
            frame,
            f.body,
            &w,
            r.x + 24.0,
            y,
            16.0,
            pal().judgment_perfect,
            Align::Left,
        );
    }
}

/// The last part of a pack's folder.
fn pack_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// "1.2 GB", "480 MB", "12.3 MB", "800 KB".
fn size_label(b: u64) -> String {
    let mb = b as f64 / 1_048_576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 100.0 {
        format!("{mb:.0} MB")
    } else if mb >= 1.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{:.0} KB", b as f64 / 1024.0)
    }
}

/// "1:05", "1:02:05".
fn clock(secs: f64) -> String {
    let t = secs.max(0.0) as u64;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

/// The optimizer's video choice, for its row.
fn video_label(v: OptimizerVideo) -> &'static str {
    match v {
        OptimizerVideo::Keep => "Keep as they are",
        OptimizerVideo::Strip => "Strip (a still image instead)",
        OptimizerVideo::H264 => "H.264 720p (Pi 4, TV sticks, any PC)",
        OptimizerVideo::Av1 => "AV1 1080p (smallest, recent PCs)",
    }
}

/// The always-visible XInput / DirectInput note at the bottom of Controls.
/// What the chosen timing means, under its row.
fn timing_note(w: &stepcraft_gameplay::TimingWindows) -> String {
    let ms = [w.marvelous, w.perfect, w.great, w.good, w.boo].map(|s| (s + w.add) * 1000.0);
    let [a, b, c, d, e] = ms.map(|ms| format!("{}", (ms * 10.0).round() / 10.0));
    format!(
        "Marvelous within {a} ms, Perfect {b}, Great {c}, Good {d}, Boo {e}. Every play is saved under all three timings, so your best scores switch too."
    )
}

fn draw_xinput_note(ctx: &Ctx, frame: &mut Frame<'_>) {
    let f = &ctx.fonts;
    let r = Rect::new(CONTENT_X, BOTTOM - NOTE_H, CONTENT_W, NOTE_H);
    frame.round_rect(r, 12.0, pal().card);
    frame.round_rect(Rect::new(r.x, r.y, 6.0, r.h), 3.0, pal().accent2);
    let text = XINPUT_NOTE.trim_start_matches("NOTE:").trim();
    let tx = r.x + 96.0;
    ui::spaced(
        frame,
        f.xbold,
        "NOTE",
        r.x + 24.0,
        r.y + 35.0,
        17.0,
        3.0,
        pal().text,
        Align::Left,
    );
    let lines = ui::wrap(frame, f.semi, text, 19.0, r.x + r.w - 24.0 - tx);
    for (k, line) in lines.iter().enumerate() {
        ui::label(
            frame,
            f.semi,
            line,
            tx,
            r.y + 35.0 + k as f32 * 27.0,
            19.0,
            pal().text,
            Align::Left,
        );
    }
}

/// Where the BACK hint sits in the footer (after the arrows and START hints).
const BACK_HINT_X: f32 = 690.0;

/// A square outlined button with a triangle (the mockup's arrow buttons).
fn square_arrow(frame: &mut Frame<'_>, r: Rect, dir: Dir, enabled: bool, hot: bool) {
    if hot && enabled {
        frame.round_rect(r, 9.0, pal().tile_active);
    }
    let c = if enabled {
        pal().outline
    } else {
        pal().outline.with_alpha(0.3)
    };
    frame.round_border(r, 9.0, 1.5, c);
    let tc = if enabled { pal().text } else { pal().faint };
    ui::tri(
        frame,
        [r.x + r.w * 0.5, r.y + r.h * 0.5],
        r.h * 0.3,
        dir,
        tc,
    );
}

/// An outlined button in `color`; filled with it when focused.
fn outline_button(
    frame: &mut Frame<'_>,
    f: &theme::Fonts,
    r: Rect,
    text: &str,
    color: Color,
    focused: bool,
    hot: bool,
) {
    if focused {
        frame.round_rect(r, 10.0, color.with_alpha(0.35));
        frame.round_border(r, 10.0, 2.5, color.lerp(Color::WHITE, 0.3));
    } else {
        if hot {
            frame.round_rect(r, 10.0, pal().tile_active);
        }
        frame.round_border(r, 10.0, 1.5, color);
    }
    ui::label(
        frame,
        f.bold,
        text,
        r.x + r.w * 0.5,
        r.y + r.h * 0.5,
        17.0,
        pal().text,
        Align::Center,
    );
}

/// "1 song", "3 songs".
/// The entry after (or before) `cur` in `list`, wrapping; the first when
/// `cur` is not in it. Names compare case-insensitively.
fn cycle(list: &[Option<String>], cur: &Option<String>, dir: i32) -> Option<String> {
    let lower = |o: &Option<String>| o.as_ref().map(|s| s.to_ascii_lowercase());
    let i = list
        .iter()
        .position(|n| lower(n) == lower(cur))
        .map_or(if dir > 0 { -1 } else { 0 }, |i| i as i32);
    list[(i + dir).rem_euclid(list.len().max(1) as i32) as usize].clone()
}

fn plural(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

/// What kind of folder a song root looks like, from its path.
fn folder_kind(path: &str) -> &'static str {
    let p = path.to_lowercase().replace('\\', "/");
    if p.contains("dropbox") {
        "Dropbox (synced folder)"
    } else if p.contains("google drive") || p.contains("my drive") || p.contains("googledrive") {
        "Google Drive"
    } else if p.contains("onedrive") {
        "OneDrive (synced folder)"
    } else if p.contains("icloud") {
        "iCloud Drive"
    } else if p.starts_with("//") {
        "Network folder"
    } else {
        "Local folder"
    }
}

/// "judgment_miss" -> "Judgment miss".
fn color_label(key: &str) -> String {
    let t = key.replace('_', " ");
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => t,
    }
}

/// "Left", "Prev group", ...
fn action_label(a: Action) -> &'static str {
    match a {
        Action::Left => "Left",
        Action::Down => "Down",
        Action::Up => "Up",
        Action::Right => "Right",
        Action::Start => "Start",
        Action::Back => "Back",
        Action::PrevGroup => "Previous group",
        Action::NextGroup => "Next group",
        Action::Random => "Random song",
        Action::ToggleFilter => "Show all songs",
        Action::RangeDown => "Range down",
        Action::RangeUp => "Range up",
        Action::Search => "Search songs",
        Action::Favorite => "Favorite song",
    }
}

/// The note under Settings > Controls (also in the bindings file's schema
/// description, `stepcraft_config::bindings`).
pub use stepcraft_config::bindings::XINPUT_NOTE;

/// "Key Left", "XInput P1 A", "L-TEK Dance Pad PRO Start".
fn binding_label(ctx: &Ctx, b: &Binding) -> String {
    let dev = match &b.device {
        DeviceKey::Keyboard => "Key".to_string(),
        DeviceKey::XInput { slot } => format!("XInput P{}", slot + 1),
        DeviceKey::Hid { vid, pid, .. } => known_device(*vid, *pid)
            .map(|d| d.name.to_string())
            .or_else(|| {
                ctx.devices
                    .iter()
                    .find(|d| d.vid == *vid && d.pid == *pid)
                    .map(|d| d.name.clone())
            })
            .unwrap_or_else(|| format!("{vid:04X}:{pid:04X}")),
    };
    let ctl = match &b.control {
        Control::Key(_) | Control::Pad(_) | Control::Button(_) => {
            control_name(&b.device, &b.control)
        }
    };
    format!("{dev} {ctl}")
}

/// Settings label of a song background choice.
fn song_background_label(b: SongBackground) -> &'static str {
    match b {
        SongBackground::VideosOrVisualizer => "Videos or visualizer",
        SongBackground::VideosOrImages => "Videos or images",
        SongBackground::VisualizerOnly => "Visualizer only",
    }
}

/// A controller's player setting in Settings > Controllers & mice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeviceChoice {
    Auto,
    Role(stepcraft_config::DeviceRole),
    Player(u8),
}

impl DeviceChoice {
    const ALL: [DeviceChoice; 8] = [
        DeviceChoice::Auto,
        DeviceChoice::Role(stepcraft_config::DeviceRole::Pad),
        DeviceChoice::Role(stepcraft_config::DeviceRole::Encoder),
        DeviceChoice::Role(stepcraft_config::DeviceRole::Gamepad),
        DeviceChoice::Player(1),
        DeviceChoice::Player(2),
        DeviceChoice::Player(3),
        DeviceChoice::Player(4),
    ];

    fn of(rule: Option<&stepcraft_config::DeviceRule>) -> Self {
        match rule {
            None => DeviceChoice::Auto,
            Some(r) => match (r.player, r.role) {
                (Some(p), _) => DeviceChoice::Player(p),
                (None, stepcraft_config::DeviceRole::Auto) => DeviceChoice::Auto,
                (None, role) => DeviceChoice::Role(role),
            },
        }
    }

    fn label(self) -> String {
        match self {
            DeviceChoice::Auto => "auto".into(),
            DeviceChoice::Role(stepcraft_config::DeviceRole::Pad) => "dance pad".into(),
            DeviceChoice::Role(stepcraft_config::DeviceRole::Encoder) => {
                "encoder (own order)".into()
            }
            DeviceChoice::Role(_) => "gamepad".into(),
            DeviceChoice::Player(p) => format!("always P{p}"),
        }
    }

    /// The rule to save for `d`, `None` for automatic.
    fn rule(self, d: &DeviceInfo) -> Option<stepcraft_config::DeviceRule> {
        let (role, player) = match self {
            DeviceChoice::Auto => return None,
            DeviceChoice::Role(r) => (r, None),
            DeviceChoice::Player(p) => (stepcraft_config::DeviceRole::Auto, Some(p)),
        };
        // XInput controllers of different makes share the Xbox 360 ids, so
        // their rule also names the device.
        let name = if stepcraft_input::is_pacto_encoder(&d.os_name) {
            "PactoTech".to_string()
        } else if matches!(d.key, DeviceKey::XInput { .. }) {
            d.os_name.clone()
        } else {
            String::new()
        };
        Some(stepcraft_config::DeviceRule {
            vid: d.vid,
            pid: d.pid,
            name,
            role,
            player,
        })
    }
}
