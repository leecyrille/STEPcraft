//! Settings (Unlocked launcher only): audio, video, song folders, controls,
//! mice / spinner, theme (note skin, player and theme colours as hex) and
//! the offset tester. Every change goes through the
//! config store (the same get/set-by-path API the MCP server uses) and is
//! applied at once.
//!
//! Navigation: Up/Down pick a tab on the left; Right or Start enters it.
//! In a tab, Up/Down pick a row, Left/Right change its value (hold to
//! repeat), Start activates (buttons, remove, "+ Add" binding). Back returns
//! to the tabs, then to the launcher. Everything is clickable too; the scroll
//! wheel scrolls long lists; right click is Back.

use serde_json::json;
use stepcraft_config::bindings::{
    Action, Binding, BindingLayer, Control, DeviceKey, PlayerBinding,
};
use stepcraft_config::{NoteSkin, Quality, Resolution, SpinAxis, SpinDevice, ThemeColors};
use stepcraft_input::{control_name, known_device};
use stepcraft_render::{Align, Color, Frame, Rect};

use super::Next;
use crate::app::{Ctx, Input, Request, TextKey};
use crate::theme::{self, pal, H, W};
use crate::ui::{self, hit, Dir};

const TABS_X: f32 = 80.0;
const TABS_W: f32 = 380.0;
const TOP: f32 = 190.0;
const CONTENT_X: f32 = 520.0;
const CONTENT_W: f32 = W - CONTENT_X - 80.0;
const ROW_H: f32 = 64.0;
const ROW_GAP: f32 = 8.0;
const BOTTOM: f32 = H - 96.0;
const REPEAT_DELAY: f64 = 0.38;
const REPEAT_EVERY: f64 = 0.05;
/// Press-to-bind waits this long.
const LISTEN_SECS: f64 = 6.0;

/// Settings tabs, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Audio,
    Video,
    Library,
    Controls,
    Mice,
    Theme,
    Offset,
}

const TABS: [Tab; 7] = [
    Tab::Audio,
    Tab::Video,
    Tab::Library,
    Tab::Controls,
    Tab::Mice,
    Tab::Theme,
    Tab::Offset,
];

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Audio => "Audio",
            Tab::Video => "Video",
            Tab::Library => "Song folders",
            Tab::Controls => "Controls",
            Tab::Mice => "Mice & spinner",
            Tab::Theme => "Theme & colours",
            Tab::Offset => "Offset tester",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowId {
    AudioDevice,
    AudioBuffer,
    GlobalOffset,
    VisualOffset,
    OffsetTester,
    Fullscreen,
    Vsync,
    Resolution,
    Quality,
    Root(usize),
    AddRoot,
    Rescan,
    CtlSlot,
    CtlLayer,
    CtlAction(Action),
    CtlReset,
    Mouse(usize),
    MouseSpeed(usize),
    MouseAxis(usize),
    MouseInvert(usize),
    Stale(usize),
    NoteSkin,
    /// Player colour, 1-4.
    PlayerColor(u8),
    /// Theme colour: index into [`ThemeColors::KEYS`].
    ThemeColor(usize),
    ResetColors,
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

pub struct SettingsScreen {
    tab: usize,
    column: Column,
    row: usize,
    /// Sub-cursor in a bindings row (chip index; == chips.len() is "+ Add").
    sub: usize,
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
    now: f64,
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
            repeat: None,
            chip_cache: Default::default(),
            now: ctx.now,
        }
    }

    fn tab(&self) -> Tab {
        TABS[self.tab]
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
                        Quality::High => "High: video backgrounds, visualizer".into(),
                        Quality::Low => "Low: still backgrounds (Pi, TV sticks)".into(),
                    }),
                ),
            ],
            Tab::Library => {
                let mut rows: Vec<Row> = m
                    .library
                    .song_roots
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        row(
                            RowId::Root(i),
                            &format!("Folder {}", i + 1),
                            Kind::Item { value: r.clone() },
                        )
                    })
                    .collect();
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
                                label: "+ Add folder".into(),
                            },
                        ),
                    },
                );
                rows.push(row(
                    RowId::Rescan,
                    &format!("{} songs", ctx.library.songs.len()),
                    Kind::Button {
                        label: "Rescan".into(),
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
                rows
            }
            Tab::Mice => {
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
                rows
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
                let mut rows = vec![row(
                    RowId::NoteSkin,
                    "Note skin",
                    v(match s.gameplay.noteskin {
                        NoteSkin::Cel => "Cel (flat, outlined)".into(),
                        NoteSkin::Classic => "Classic (gradient)".into(),
                    }),
                )];
                for (k, c) in s.theme.players.all().into_iter().enumerate() {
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
            Tab::Offset => vec![row(
                RowId::OffsetTester,
                "Tap along to a metronome",
                Kind::Button {
                    label: "Open the offset tester".into(),
                },
            )],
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

    fn change(&mut self, ctx: &mut Ctx, id: RowId, dir: i32, step: u32) {
        if id == RowId::NoteSkin {
            if step == 0 {
                self.toggle_noteskin(ctx);
            }
            return;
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
            RowId::Fullscreen => {
                let on = !s.video.fullscreen;
                if self.set(ctx, "settings.video.fullscreen", json!(on)) {
                    ctx.requests.push(Request::Fullscreen(on));
                }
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
                self.set(ctx, "settings.video.quality", json!(q));
            }
            RowId::CtlSlot => {
                self.slot = ((i32::from(self.slot) - 1 + dir).rem_euclid(4) + 1) as u8;
            }
            RowId::CtlLayer => {
                self.layer = match self.layer {
                    BindingLayer::Game => BindingLayer::Menu,
                    BindingLayer::Menu => BindingLayer::Game,
                };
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

    fn toggle_noteskin(&mut self, ctx: &mut Ctx) {
        let next = match ctx.store.settings().gameplay.noteskin {
            NoteSkin::Cel => "classic",
            NoteSkin::Classic => "cel",
        };
        self.set(ctx, "settings.gameplay.noteskin", json!(next));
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
            (RowId::Root(i), _) => {
                let mut roots = ctx.store.machine().library.song_roots;
                if i < roots.len() {
                    let gone = roots.remove(i);
                    self.set_roots(ctx, roots);
                    self.say(format!("Removed {gone}"), false);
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
            (RowId::NoteSkin, _) => self.toggle_noteskin(ctx),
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
                let n = self.rows(ctx).len() as i32;
                self.row = (self.row as i32 + d).clamp(0, (n - 1).max(0)) as usize;
                self.sub = 0;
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
        if self.message.as_ref().is_some_and(|m| ctx.now - m.1 > 4.0) {
            self.message = None;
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

    fn per_page() -> usize {
        ((BOTTOM - TOP + ROW_GAP) / (ROW_H + ROW_GAP)).floor() as usize
    }

    fn keep_visible(&mut self, ctx: &Ctx) {
        let n = self.rows(ctx).len();
        let per = Self::per_page();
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

    fn back_button() -> Rect {
        Rect::new(TABS_X, 64.0, 132.0, 50.0)
    }

    fn tab_rect(i: usize) -> Rect {
        Rect::new(TABS_X, TOP + i as f32 * (ROW_H + ROW_GAP), TABS_W, ROW_H)
    }

    fn row_rect(&self, i: usize) -> Option<Rect> {
        let k = i.checked_sub(self.scroll)?;
        (k < Self::per_page()).then(|| {
            Rect::new(
                CONTENT_X,
                TOP + k as f32 * (ROW_H + ROW_GAP),
                CONTENT_W,
                ROW_H,
            )
        })
    }

    fn value_arrows(r: Rect) -> (Rect, Rect) {
        let s = r.h - 12.0;
        (
            Rect::new(r.x + 470.0, r.y + 6.0, s, s),
            Rect::new(r.x + r.w - 16.0 - s, r.y + 6.0, s, s),
        )
    }

    fn right_button(r: Rect, w: f32) -> Rect {
        Rect::new(r.x + r.w - 12.0 - w, r.y + 8.0, w, r.h - 16.0)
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
            let per = Self::per_page();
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
        let Some(c) = ctx.pointer.take_click() else {
            return Next::Stay;
        };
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
                    if Self::right_button(r, 320.0).contains(c) {
                        return self.activate(ctx, row);
                    }
                }
                Kind::Item { .. } => {
                    if Self::right_button(r, 160.0).contains(c) {
                        return self.activate(ctx, row);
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
        frame.rect(Rect::new(0.0, 0.0, W, H), pal().menu_background);
        // Back button and title.
        let bb = Self::back_button();
        let hot = hit(ctx.pointer.pos, bb);
        ui::card(
            frame,
            bb,
            12.0,
            if hot { pal().card_selected } else { pal().card },
            if hot { pal().text } else { pal().keycap },
            2.0,
        );
        ui::chevron(
            frame,
            [bb.x + 26.0, bb.y + 25.0],
            16.0,
            Dir::Left,
            pal().text,
            3.0,
        );
        ui::label(
            frame,
            f.bold,
            "Back",
            bb.x + 44.0,
            bb.y + 25.0,
            20.0,
            pal().text,
            Align::Left,
        );
        let tx = TABS_X + 164.0;
        ui::label(
            frame,
            f.bold,
            "Settings",
            tx,
            bb.y + 25.0,
            52.0,
            pal().text,
            Align::Left,
        );
        let bx = tx + frame.measure_text(f.bold, "Settings", 52.0)[0] + 24.0;
        let bw = ui::spaced_width(frame, f.bold, "UNLOCKED", 15.0, 3.0) + 20.0;
        frame.round_rect(Rect::new(bx, bb.y + 9.0, bw, 32.0), 8.0, pal().text);
        ui::spaced(
            frame,
            f.bold,
            "UNLOCKED",
            bx + 10.0,
            bb.y + 25.0,
            15.0,
            3.0,
            pal().menu_background,
            Align::Left,
        );

        for (i, t) in TABS.iter().enumerate() {
            let r = Self::tab_rect(i);
            let sel = i == self.tab;
            let focused = sel && self.column == Column::Tabs;
            let hot = hit(ctx.pointer.pos, r);
            let fill = if sel {
                pal().card_selected
            } else if hot {
                pal().card
            } else {
                pal().menu_background
            };
            let (bc, bw) = if focused {
                (pal().accent, 4.0)
            } else if sel {
                (pal().text, 2.0)
            } else {
                (pal().border, 2.0)
            };
            ui::card(frame, r, 16.0, fill, bc, bw);
            ui::label(
                frame,
                f.bold,
                t.label(),
                r.x + 28.0,
                r.y + r.h * 0.5,
                24.0,
                if sel { pal().text } else { pal().label },
                Align::Left,
            );
            if sel {
                ui::chevron(
                    frame,
                    [r.x + r.w - 30.0, r.y + r.h * 0.5],
                    14.0,
                    Dir::Right,
                    if focused { pal().accent } else { pal().muted },
                    3.0,
                );
            }
        }
        // Section title over the rows.
        ui::spaced(
            frame,
            f.bold,
            &self.tab().label().to_uppercase(),
            CONTENT_X,
            TOP - 30.0,
            16.0,
            4.0,
            pal().muted,
            Align::Left,
        );

        let rows = self.rows(ctx);
        for (i, row) in rows.iter().enumerate() {
            if let Some(r) = self.row_rect(i) {
                self.draw_row(ctx, frame, i, row, r);
            }
        }
        let per = Self::per_page();
        if rows.len() > per {
            let track = Rect::new(
                CONTENT_X + CONTENT_W + 18.0,
                TOP,
                6.0,
                per as f32 * (ROW_H + ROW_GAP) - ROW_GAP,
            );
            frame.round_rect(track, 3.0, pal().border);
            let h = track.h * per as f32 / rows.len() as f32;
            let y = track.y + (track.h - h) * self.scroll as f32 / (rows.len() - per) as f32;
            frame.round_rect(Rect::new(track.x, y, 6.0, h), 3.0, pal().muted);
        }

        // Footer: hints or a message.
        frame.rect(Rect::new(0.0, H - 72.0, W, 72.0), pal().background);
        let (text, color) = match (&self.listen, &self.message) {
            (Some(l), _) => (
                format!(
                    "Press any button or key for P{} {} ({:.0} s)  \u{b7}  click to cancel",
                    self.slot,
                    action_label(l.action),
                    (LISTEN_SECS - (self.now - l.since)).max(0.0).ceil()
                ),
                pal().accent,
            ),
            (None, Some((m, _, err))) => (m.clone(), if *err { pal().accent } else { pal().text }),
            (None, None) => (
                match self.column {
                    Column::Tabs => "Up/Down: section   Right / Start: open   Back: launcher".to_string(),
                    Column::Rows => "Up/Down: choose   Left/Right: change   Start: select / remove / add   Back: sections".to_string(),
                },
                pal().muted,
            ),
        };
        ui::label(
            frame,
            f.body,
            &text,
            W * 0.5,
            H - 36.0,
            24.0,
            color,
            Align::Center,
        );
    }

    fn draw_row(&self, ctx: &Ctx, frame: &mut Frame<'_>, i: usize, row: &Row, r: Rect) {
        let f = &ctx.fonts;
        let focused = self.column == Column::Rows && i == self.row;
        let hot = hit(ctx.pointer.pos, r);
        let (bc, bw) = if focused {
            (pal().accent, 4.0)
        } else if hot {
            (pal().keycap, 2.0)
        } else {
            (pal().border_strong, 2.0)
        };
        if !matches!(row.kind, Kind::Info { .. }) {
            ui::card(frame, r, 18.0, pal().field, bc, bw);
        }
        let cy = r.y + r.h * 0.5;
        let label = theme::fit_text(frame, f.body, &row.label, 22.0, 420.0);
        ui::label(
            frame,
            f.body,
            &label,
            r.x + 28.0,
            cy,
            22.0,
            pal().label,
            Align::Left,
        );
        match &row.kind {
            Kind::Value { value, dec, inc } => {
                let (l, rr) = Self::value_arrows(r);
                ui::arrow_button(frame, l, Dir::Left, *dec, hit(ctx.pointer.pos, l));
                ui::arrow_button(frame, rr, Dir::Right, *inc, hit(ctx.pointer.pos, rr));
                let cx = (l.x + l.w + rr.x) * 0.5;
                let v = theme::fit_text(frame, f.bold, value, 24.0, rr.x - l.x - l.w - 30.0);
                ui::label(frame, f.bold, &v, cx, cy, 24.0, pal().text, Align::Center);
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
                        let mx = r.x + 440.0 - 70.0;
                        frame.round_rect(Rect::new(mx, cy - 5.0, 60.0, 10.0), 5.0, pal().border);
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
                let b = Self::right_button(r, 320.0);
                let bh = hit(ctx.pointer.pos, b);
                ui::text_button(frame, f, b, label, 20.0, focused, false, bh);
            }
            Kind::Item { value } => {
                let v = theme::fit_text(frame, f.bold, value, 22.0, r.w - 200.0 - 260.0);
                ui::label(
                    frame,
                    f.bold,
                    &v,
                    r.x + 260.0,
                    cy,
                    22.0,
                    pal().text,
                    Align::Left,
                );
                let b = Self::right_button(r, 160.0);
                let bh = hit(ctx.pointer.pos, b);
                ui::text_button(frame, f, b, "Remove", 19.0, false, focused, bh);
            }
            Kind::Entry { value } => {
                let tr = Rect::new(r.x + 250.0, r.y + 8.0, r.w - 250.0 - 190.0, r.h - 16.0);
                frame.round_rect(tr, 10.0, pal().menu_background);
                frame.round_border(tr, 10.0, 2.0, pal().accent);
                let colour = row.id.color_path().is_some();
                let shown = if value.is_empty() {
                    if colour {
                        "Type a colour like #EC008C, Enter saves it"
                    } else {
                        "Type a folder path, Enter adds it"
                    }
                } else {
                    value
                };
                let col = if value.is_empty() {
                    pal().faint
                } else {
                    pal().text
                };
                let v = theme::fit_text(frame, f.body, shown, 22.0, tr.w - 30.0);
                ui::label(frame, f.body, &v, tr.x + 14.0, cy, 22.0, col, Align::Left);
                if !value.is_empty() && (self.now * 2.0).fract() < 0.6 {
                    let w = frame.measure_text(f.body, &v, 22.0)[0];
                    frame.rect(
                        Rect::new(tr.x + 16.0 + w, cy - 14.0, 2.0, 28.0),
                        pal().accent,
                    );
                }
                let b = Self::right_button(r, 160.0);
                ui::text_button(
                    frame,
                    f,
                    b,
                    if colour { "Save" } else { "Add" },
                    19.0,
                    true,
                    false,
                    hit(ctx.pointer.pos, b),
                );
            }
            Kind::Bindings { chips, fallback } => {
                let measure = |s: &str| frame.measure_text(f.body, s, 18.0)[0];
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
                    let chot = hit(ctx.pointer.pos, *cr);
                    let listening = is_add
                        && self
                            .listen
                            .as_ref()
                            .is_some_and(|l| RowId::CtlAction(l.action) == row.id);
                    let fill = if sel || chot {
                        pal().card_selected
                    } else {
                        pal().card
                    };
                    let (bcol, bwid) = if sel {
                        (pal().accent, 3.0)
                    } else {
                        (pal().keycap, 2.0)
                    };
                    ui::card(frame, *cr, 12.0, fill, bcol, bwid);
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
                        f.body,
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
                let sw = Rect::new(r.x + 260.0, r.y + 12.0, 80.0, r.h - 24.0);
                frame.round_rect(sw, 8.0, *color);
                frame.round_border(sw, 8.0, 2.0, pal().keycap);
                ui::label(
                    frame,
                    f.bold,
                    hex,
                    sw.x + sw.w + 24.0,
                    cy,
                    24.0,
                    pal().text,
                    Align::Left,
                );
                let b = Self::right_button(r, 160.0);
                let bh = hit(ctx.pointer.pos, b);
                ui::text_button(frame, f, b, "Edit", 19.0, focused, false, bh);
            }
            Kind::Info { value } => {
                for (k, line) in ui::wrap(frame, f.body, value, 22.0, r.w - 40.0)
                    .iter()
                    .enumerate()
                {
                    ui::label(
                        frame,
                        f.body,
                        line,
                        r.x + 10.0,
                        r.y + 20.0 + k as f32 * 32.0,
                        22.0,
                        pal().muted,
                        Align::Left,
                    );
                }
            }
        }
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
    }
}

/// "Key Left", "Gamepad 1 A", "L-TEK Dance Pad PRO Start".
fn binding_label(ctx: &Ctx, b: &Binding) -> String {
    let dev = match &b.device {
        DeviceKey::Keyboard => "Key".to_string(),
        DeviceKey::XInput { slot } => format!("Gamepad {}", slot + 1),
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
