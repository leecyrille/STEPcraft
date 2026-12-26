//! `settings.toml`: video, audio, gameplay, library and MCP settings.
//!
//! Values that only make sense on one machine (resolution, quality tier, audio
//! device and buffer, audio/visual offsets, song folders) live under
//! `[machine.<platform>]`, keyed by [`crate::current_platform`]. The config
//! API exposes the current platform's copy at the short paths
//! (`settings.audio.global_offset_ms`) and every platform's copy at
//! `settings.machine.<platform>.audio.global_offset_ms`.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::bindings::PlayMode;
use crate::speed::SpeedMod;

/// The whole `settings.toml` file.
///
/// `Settings::default()` holds no per-machine blocks; [`crate::ConfigStore`]
/// adds the current platform's block (with [`MachineSettings::default_here`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub video: VideoSettings,
    pub gameplay: GameplaySettings,
    pub launcher: LauncherSettings,
    pub input: InputSettings,
    /// Theme and player colours.
    pub theme: crate::theme::ThemeSettings,
    pub mcp: McpSettings,
    /// Automatic updates from the GitHub releases.
    pub update: UpdateSettings,
    /// Defaults for the song pack optimizer (Settings > Optimize packs).
    pub optimizer: OptimizerSettings,
    /// Per-machine values keyed by platform ("windows", "linux", "android", ...).
    pub machine: BTreeMap<String, MachineSettings>,
}

impl Settings {
    /// This platform's per-machine settings, created with defaults if missing.
    pub fn machine_mut(&mut self, platform: &str) -> &mut MachineSettings {
        self.machine
            .entry(platform.to_string())
            .or_insert_with(|| MachineSettings::default_here(platform))
    }

    /// This platform's per-machine settings, or the platform defaults.
    pub fn machine(&self, platform: &str) -> MachineSettings {
        self.machine
            .get(platform)
            .cloned()
            .unwrap_or_else(|| MachineSettings::default_here(platform))
    }
}

/// Video settings shared by every machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct VideoSettings {
    pub fullscreen: bool,
    pub vsync: bool,
    /// Where each player's pace % sits during a song.
    pub accuracy_position: AccuracyPosition,
    /// FAST / SLOW on each step, for profiles that don't say themselves.
    pub fast_slow: bool,
    /// Size of FAST / SLOW, percent of the normal size.
    pub fast_slow_size: u32,
    /// Where FAST / SLOW sits, percent of the way from the receptors (0) to
    /// the judgment (100).
    pub fast_slow_height: u32,
    /// How far from the middle the word is at the edge of Marvelous and past
    /// it, percent of a lane.
    pub fast_slow_spread: u32,
    /// What plays behind the notefields during a song.
    pub song_background: SongBackground,
    /// Which visualizer draws song and wheel backdrops (High tier).
    pub visualizer: VisualizerKind,
    /// Which installed MilkDrop presets projectM rotates through.
    pub visualizer_presets: VisualizerPresets,
    /// Pick the next preset at random (else in name order).
    pub visualizer_shuffle: bool,
    /// Seconds each preset shows before the next.
    pub visualizer_preset_seconds: u32,
    /// The frame rate the game aims to hold; the visualizer's automatic
    /// quality keeps its cost well inside this frame budget.
    pub target_fps: TargetFps,
    /// projectM's render size, apart from the interface's, which is always
    /// the display's ("auto": the highest that fits the budget, up to the
    /// display's).
    pub visualizer_resolution: VisualizerResolution,
    /// What happens to presets too heavy for this machine.
    pub visualizer_heavy: HeavyPresets,
    /// A small warning in the corner during a song when the frame rate
    /// drops below the target.
    pub fps_warning: bool,
    /// Lower the song's background by itself when the frame rate can't be
    /// held.
    pub auto_detail: bool,
}

impl Default for VideoSettings {
    fn default() -> Self {
        VideoSettings {
            fullscreen: true,
            vsync: true,
            accuracy_position: AccuracyPosition::Above,
            fast_slow: false,
            fast_slow_size: 100,
            fast_slow_height: 50,
            fast_slow_spread: 100,
            song_background: SongBackground::VideosOrVisualizer,
            visualizer: VisualizerKind::Projectm,
            visualizer_presets: VisualizerPresets::Curated,
            visualizer_shuffle: true,
            visualizer_preset_seconds: 30,
            target_fps: TargetFps::Display,
            visualizer_resolution: VisualizerResolution::Auto,
            visualizer_heavy: HeavyPresets::Auto,
            fps_warning: true,
            auto_detail: true,
        }
    }
}

/// Where the in-game pace % goes (Settings > Display "Pace % in game").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccuracyPosition {
    /// Big, at the top of each player's field, above the arrows (default).
    #[default]
    Above,
    /// Near the bottom of the field, below the arrows.
    Below,
    /// Not shown.
    Hidden,
}

/// How much the training coach says aloud (Settings > Audio "Coach's voice").
/// The words are always on screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CoachVoice {
    /// Everything (default).
    #[default]
    Full,
    /// Only what teaches something, and the results.
    Less,
    /// Nothing.
    Off,
}

/// Song background (Settings > Display "Song background").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SongBackground {
    /// The song's video if it has one, else the visualizer (default).
    #[default]
    VideosOrVisualizer,
    /// The song's video, else its background image; the visualizer only
    /// when the song has neither.
    VideosOrImages,
    /// Always the visualizer.
    VisualizerOnly,
}

/// The visualizer (Settings > Display "Visualizer").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VisualizerKind {
    /// projectM (MilkDrop presets) when its library and presets are
    /// installed, else the built-in line backdrop (default).
    #[default]
    Projectm,
    /// Always the built-in line backdrop.
    BuiltIn,
}

/// Which MilkDrop presets projectM uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VisualizerPresets {
    /// The names in the presets folder's `curated.txt`, or without one the
    /// lighter half of the presets (default).
    #[default]
    Curated,
    /// Every preset found.
    All,
}

/// Settings > Display "Target frame rate".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum TargetFps {
    /// The display's refresh rate (default).
    #[default]
    #[serde(rename = "display")]
    Display,
    #[serde(rename = "60")]
    Fps60,
    #[serde(rename = "75")]
    Fps75,
    #[serde(rename = "90")]
    Fps90,
    #[serde(rename = "120")]
    Fps120,
    #[serde(rename = "144")]
    Fps144,
}

impl TargetFps {
    /// Frames per second, given the display's refresh rate (used for
    /// `Display`; 60 when unknown).
    pub fn fps(self, display_hz: Option<f32>) -> f32 {
        match self {
            TargetFps::Display => display_hz.filter(|h| *h >= 30.0).unwrap_or(60.0),
            TargetFps::Fps60 => 60.0,
            TargetFps::Fps75 => 75.0,
            TargetFps::Fps90 => 90.0,
            TargetFps::Fps120 => 120.0,
            TargetFps::Fps144 => 144.0,
        }
    }
}

/// Settings > Display "Visualizer resolution": projectM's render size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum VisualizerResolution {
    /// The highest size that fits the frame budget, up to the display's
    /// (default). Above 1080p only once the benchmark has run.
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "2160p")]
    P2160,
    #[serde(rename = "1440p")]
    P1440,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "540p")]
    P540,
}

/// Settings > Display "Heavy presets": presets too costly for this machine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeavyPresets {
    /// Show a lighter version (every other frame, smaller where that
    /// helps); skip it only if even that misses the budget (default).
    #[default]
    Auto,
    /// Leave every heavy preset out.
    Skip,
    /// Show every preset as it is (the low frame rate warning still works).
    Keep,
}

/// Gameplay tuning shared by every machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GameplaySettings {
    /// How exact a step must be for each judgment: ITG's, DDR's or
    /// StepMania's timing.
    pub timing: JudgeTiming,
    /// Judge window overrides in ms; unset values are the timing's.
    pub judge_windows: JudgeWindows,
    /// Size of the MOST PLAYED wheel group.
    pub most_played_n: u32,
    /// Size of the RECENTLY PLAYED wheel group.
    pub recent_n: u32,
    /// How quickly a second Start press on a song opens the Modifiers
    /// screen instead of starting the song.
    pub double_tap_ms: u32,
    /// Holding Start this long exits a song.
    pub hold_start_exit_ms: u32,
    /// Holding Back (Esc) this long exits a song mid-play; a tap does
    /// nothing, so a stray press can't end it (Lee, Dec 20).
    pub hold_back_exit_ms: u32,
    /// Release debounce in ms (presses are never delayed).
    pub debounce_release_ms: u32,
    /// Note skin by name: "cyber" (default), "flat", "classic", or a
    /// StepMania skin's folder name from a NoteSkins folder. Player 1's,
    /// and everyone's unless set per player below.
    #[serde(deserialize_with = "noteskin_name")]
    pub noteskin: String,
    /// Player 2's note skin (none = the same as player 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noteskin_p2: Option<String>,
    /// Player 3's note skin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noteskin_p3: Option<String>,
    /// Player 4's note skin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noteskin_p4: Option<String>,
}

impl GameplaySettings {
    /// The note skin of player `p` (1-4).
    pub fn noteskin_for(&self, p: u8) -> &str {
        let own = match p {
            2 => self.noteskin_p2.as_deref(),
            3 => self.noteskin_p3.as_deref(),
            4 => self.noteskin_p4.as_deref(),
            _ => None,
        };
        own.filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.noteskin)
    }
}

/// Note skin names: "cel" (the default before Cyber replaced it, Dec 2026)
/// reads as the default skin, Cyber.
fn noteskin_name<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = String::deserialize(d)?;
    Ok(if s.trim().eq_ignore_ascii_case("cel") {
        crate::assets::DEFAULT_SKIN.into()
    } else {
        s.trim().to_string()
    })
}

impl Default for GameplaySettings {
    fn default() -> Self {
        GameplaySettings {
            timing: JudgeTiming::default(),
            judge_windows: JudgeWindows::default(),
            most_played_n: 30,
            recent_n: 30,
            double_tap_ms: 300,
            hold_start_exit_ms: 2000,
            hold_back_exit_ms: 2000,
            debounce_release_ms: 20,
            noteskin: crate::assets::DEFAULT_SKIN.into(),
            noteskin_p2: None,
            noteskin_p3: None,
            noteskin_p4: None,
        }
    }
}

/// Whose timing windows steps are judged by (Settings > Game & menus "Timing";
/// Lee, Dec 26: "let's go with ITG", with DDR and StepMania to choose from).
/// The numbers are `stepcraft_gameplay::TimingWindows`'.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum JudgeTiming {
    /// In The Groove (default).
    #[default]
    Itg,
    /// Dance Dance Revolution, as measured by players.
    Ddr,
    /// StepMania 5's defaults.
    Stepmania,
}

impl JudgeTiming {
    pub const ALL: [JudgeTiming; 3] = [JudgeTiming::Itg, JudgeTiming::Ddr, JudgeTiming::Stepmania];

    /// The settings value: "itg", "ddr" or "stepmania".
    pub fn key(self) -> &'static str {
        match self {
            JudgeTiming::Itg => "itg",
            JudgeTiming::Ddr => "ddr",
            JudgeTiming::Stepmania => "stepmania",
        }
    }

    pub fn from_key(key: &str) -> Option<JudgeTiming> {
        JudgeTiming::ALL.into_iter().find(|t| t.key() == key)
    }
}

/// Optional judge window overrides (ms). `None` keeps the timing's own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct JudgeWindows {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marvelous_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub perfect_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub great_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub good_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boo_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roll_ms: Option<f64>,
}

/// Main-menu launcher settings: which play modes it offers,
/// and the menu style.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LauncherSettings {
    /// Mode the launcher starts on.
    pub default_mode: PlayMode,
    /// Modes left out of the launcher (all are shown by default).
    /// The default mode is always offered.
    pub hidden_modes: Vec<PlayMode>,
    /// Preset the menu cursor starts on (None = the 1X preset).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_preset: Option<String>,
    /// Offer the Guest profile (it can't be deleted, only hidden).
    pub show_guest: bool,
    /// Kiosk (`--kiosk`): back to the start after this many seconds without
    /// a press (0 = never). A song that is being played doesn't count.
    pub kiosk_idle_seconds: u32,
    /// Modern (preset launcher) or traditional (play style, then the wheel,
    /// with per-player options behind a double-tap of Start).
    pub menu_style: MenuStyle,
    /// Traditional menu: player 1's speed mod until they change it in the
    /// player options. Same for `default_speed_p2..p4`.
    pub default_speed_p1: SpeedMod,
    pub default_speed_p2: SpeedMod,
    pub default_speed_p3: SpeedMod,
    pub default_speed_p4: SpeedMod,
}

impl Default for LauncherSettings {
    fn default() -> Self {
        LauncherSettings {
            default_mode: PlayMode::default(),
            hidden_modes: Vec::new(),
            default_preset: None,
            show_guest: true,
            kiosk_idle_seconds: 60,
            menu_style: MenuStyle::Modern,
            default_speed_p1: SpeedMod::X(1.0),
            default_speed_p2: SpeedMod::X(1.0),
            default_speed_p3: SpeedMod::X(1.0),
            default_speed_p4: SpeedMod::X(1.0),
        }
    }
}

/// How the game starts (Settings > Game & menus "Menu style").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MenuStyle {
    /// The preset launcher: pick a preset (speed, difficulty range) and mode,
    /// players join one after another (default).
    #[default]
    Modern,
    /// StepMania / OutFox style: pick the play style, go straight to the
    /// song wheel, double-tap Start on a song for per-player options.
    Traditional,
}

impl MenuStyle {
    /// The settings value: "modern" or "traditional".
    pub fn key(self) -> &'static str {
        match self {
            MenuStyle::Modern => "modern",
            MenuStyle::Traditional => "traditional",
        }
    }
}

impl LauncherSettings {
    /// Traditional menu: player `p`'s (1..=4) starting speed mod.
    pub fn default_speed(&self, p: u8) -> SpeedMod {
        match p {
            2 => self.default_speed_p2,
            3 => self.default_speed_p3,
            4 => self.default_speed_p4,
            _ => self.default_speed_p1,
        }
    }

    /// Modes offered by the launcher, in SOLO, DOUBLES, 2P, 3P, 4P, 2P DOUBLE
    /// order. Never empty: the default mode is always included.
    pub fn visible_modes(&self) -> Vec<PlayMode> {
        PlayMode::ALL
            .into_iter()
            .filter(|m| *m == self.default_mode || !self.hidden_modes.contains(m))
            .collect()
    }
}

/// Input settings beyond the binding table: mice mapped as wheel spinners,
/// the raw HID reader.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct InputSettings {
    /// Mice / trackballs (by USB VID/PID) whose motion spins the song wheel
    /// and moves the launcher cursor like an arcade spinner instead of
    /// moving the pointer. Other mice behave normally.
    pub spin_devices: Vec<SpinDevice>,
    /// Windows: read HID joysticks and dance pads through Raw Input
    /// instead of SDL (pads SDL doesn't list, identical pads told apart by
    /// USB port, timestamps at receipt). XInput controllers and gamepads SDL
    /// maps stay with SDL. Off by default; ignored on other systems.
    pub raw_hid: bool,
    /// Windows: read the keyboard and controllers on threads of their own,
    /// so presses are timed when they happen and not once a frame.
    pub own_thread: bool,
    /// Per-device player overrides (Settings > Controls > Players). Devices
    /// without one follow the automatic rules: dance pads take P1, P2, ...;
    /// PactoTech encoders keep their XInput order and share players with
    /// pads; other gamepads take the first player no pad or encoder holds.
    pub devices: Vec<DeviceRule>,
}

impl Default for InputSettings {
    fn default() -> Self {
        InputSettings {
            spin_devices: Vec::new(),
            raw_hid: false,
            own_thread: true,
            devices: Vec::new(),
        }
    }
}

/// How a controller claims a player (see [`InputSettings::devices`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceRole {
    /// Decide from the device: known dance pads are pads, PactoTech
    /// encoders are encoders, the rest gamepads.
    #[default]
    Auto,
    /// A dance pad: claims the next player in order (P1 first).
    Pad,
    /// An arcade encoder: its controllers keep their XInput order (P1, P2,
    /// ...) and share those players with dance pads.
    Encoder,
    /// A gamepad: takes the first player no pad or encoder holds.
    Gamepad,
}

impl DeviceRole {
    pub const ALL: [DeviceRole; 4] = [
        DeviceRole::Auto,
        DeviceRole::Pad,
        DeviceRole::Encoder,
        DeviceRole::Gamepad,
    ];

    pub fn key(self) -> &'static str {
        match self {
            DeviceRole::Auto => "auto",
            DeviceRole::Pad => "pad",
            DeviceRole::Encoder => "encoder",
            DeviceRole::Gamepad => "gamepad",
        }
    }
}

/// A player override for one controller, matched by USB VID/PID and,
/// when set, a piece of its name (XInput controllers of different makes
/// can share the Xbox 360 VID/PID).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeviceRule {
    /// USB vendor id, written as hex text ("045E") or a number.
    #[serde(with = "hex_u16")]
    #[schemars(with = "String")]
    pub vid: u16,
    /// USB product id, written as hex text ("028E") or a number.
    #[serde(with = "hex_u16")]
    #[schemars(with = "String")]
    pub pid: u16,
    /// Only devices whose name contains this (any case); empty = any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub role: DeviceRole,
    /// Pin to a player (1-4). An encoder's first controller takes this
    /// player and the rest follow in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<u8>,
}

impl DeviceRule {
    /// Whether this rule is for a device with these ids and name.
    pub fn matches(&self, vid: u16, pid: u16, name: &str) -> bool {
        self.vid == vid
            && self.pid == pid
            && (self.name.is_empty() || name.to_lowercase().contains(&self.name.to_lowercase()))
    }
}

impl InputSettings {
    /// The override for a device, if any (the first match wins).
    pub fn device_rule(&self, vid: u16, pid: u16, name: &str) -> Option<&DeviceRule> {
        self.devices.iter().find(|r| r.matches(vid, pid, name))
    }

    /// The spinner entry for a device, if it is mapped.
    pub fn spin_device(&self, vid: u16, pid: u16) -> Option<&SpinDevice> {
        self.spin_devices
            .iter()
            .find(|d| d.vid == vid && d.pid == pid)
    }
}

/// Which motion axis of a spinner mouse drives the wheel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpinAxis {
    X,
    #[default]
    Y,
}

/// A mouse or trackball mapped to wheel spin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpinDevice {
    /// USB vendor id, written as hex text ("046D") or a number.
    #[serde(with = "hex_u16")]
    #[schemars(with = "String")]
    pub vid: u16,
    /// USB product id, written as hex text ("C408") or a number.
    #[serde(with = "hex_u16")]
    #[schemars(with = "String")]
    pub pid: u16,
    /// Rows per 100 counts of motion (1.0 = 100 counts per song).
    #[serde(default = "one")]
    pub speed: f32,
    /// Motion axis that spins the wheel.
    #[serde(default)]
    pub axis: SpinAxis,
    /// Reverse the direction.
    #[serde(default)]
    pub invert: bool,
}

fn one() -> f32 {
    1.0
}

impl SpinDevice {
    /// A spinner entry with default speed and the Y axis.
    pub fn new(vid: u16, pid: u16) -> Self {
        SpinDevice {
            vid,
            pid,
            speed: 1.0,
            axis: SpinAxis::Y,
            invert: false,
        }
    }
}

/// `u16` as four hex digits ("046D"); reads hex text or a plain number.
mod hex_u16 {
    use serde::{de, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &u16, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{v:04X}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            N(u64),
            S(String),
        }
        match Raw::deserialize(d)? {
            Raw::N(n) => u16::try_from(n).map_err(|_| de::Error::custom("id must be 0-FFFF")),
            Raw::S(s) => {
                let t = s.trim();
                let t = t
                    .strip_prefix("0x")
                    .or_else(|| t.strip_prefix("0X"))
                    .unwrap_or(t);
                u16::from_str_radix(t, 16)
                    .map_err(|_| de::Error::custom(format!("bad hex id {s:?} (use e.g. \"046D\")")))
            }
        }
    }
}

/// Local MCP server settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct McpSettings {
    /// Serve MCP over localhost HTTP as well as stdio.
    pub http_enabled: bool,
    pub http_port: u16,
}

impl Default for McpSettings {
    fn default() -> Self {
        McpSettings {
            http_enabled: false,
            http_port: 47_800,
        }
    }
}

/// Automatic updates (docs/SPEC.md "Updates").
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct UpdateSettings {
    /// What happens when a newer release is out.
    pub mode: UpdateMode,
}

/// What the game does about newer releases.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateMode {
    /// Download it in the background and install it at the next start
    /// (default).
    #[default]
    Auto,
    /// Only say that it is out (Settings > Updates downloads it).
    Notify,
    /// Never look.
    Off,
}

impl UpdateMode {
    pub const ALL: [UpdateMode; 3] = [UpdateMode::Auto, UpdateMode::Notify, UpdateMode::Off];

    /// The config value: "auto", "notify" or "off".
    pub fn as_str(self) -> &'static str {
        match self {
            UpdateMode::Auto => "auto",
            UpdateMode::Notify => "notify",
            UpdateMode::Off => "off",
        }
    }
}

/// Song pack optimizer defaults (Settings > Optimize packs, MCP
/// `optimizer_start`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OptimizerSettings {
    /// What happens to background videos.
    pub video: OptimizerVideo,
    /// Convert PNG / JPEG / BMP images to WebP.
    pub images_webp: bool,
    /// Convert audio to Opus (with automatic `#OFFSET` correction).
    pub audio_opus: bool,
}

impl Default for OptimizerSettings {
    fn default() -> Self {
        OptimizerSettings {
            video: OptimizerVideo::H264,
            images_webp: true,
            audio_opus: true,
        }
    }
}

/// The optimizer's video choice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OptimizerVideo {
    /// Leave videos as they are.
    Keep,
    /// Remove videos; a still image from each takes its place.
    Strip,
    /// H.264 up to 720p: plays on a Raspberry Pi 4, TV sticks and any PC (default).
    #[default]
    H264,
    /// AV1 up to 1080p: smallest, for recent PCs.
    Av1,
}

impl OptimizerVideo {
    pub const ALL: [OptimizerVideo; 4] = [
        OptimizerVideo::Keep,
        OptimizerVideo::Strip,
        OptimizerVideo::H264,
        OptimizerVideo::Av1,
    ];

    /// The config value: "keep", "strip", "h264" or "av1".
    pub fn key(self) -> &'static str {
        match self {
            OptimizerVideo::Keep => "keep",
            OptimizerVideo::Strip => "strip",
            OptimizerVideo::H264 => "h264",
            OptimizerVideo::Av1 => "av1",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let t = s.trim().to_ascii_lowercase().replace(['.', '-', ' '], "");
        Self::ALL.into_iter().find(|v| v.key() == t)
    }
}

/// Values stored separately per platform.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MachineSettings {
    pub video: MachineVideo,
    pub audio: MachineAudio,
    pub library: MachineLibrary,
    /// Cabinet / pad lights.
    pub lights: crate::lights::LightsSettings,
    /// The standalone visualizer (stepcraft-visualizer).
    pub visualizer_app: MachineVisualizerApp,
}

/// The standalone visualizer's sound sources (devices differ per machine).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MachineVisualizerApp {
    /// Start with `sources` without asking.
    pub remember: bool,
    /// "everything", "outputs", "inputs", or devices as "output:<id>" /
    /// "input:<id>".
    pub sources: Vec<String>,
}

impl Default for MachineSettings {
    fn default() -> Self {
        MachineSettings::default_for(crate::current_platform())
    }
}

impl MachineSettings {
    /// Defaults for a platform: Android starts at 720p / Low, others 1080p / High.
    pub fn default_for(platform: &str) -> Self {
        Self::defaults(platform == "android")
    }

    /// Defaults for the machine the game is running on, stored under
    /// `platform`: like [`default_for`](Self::default_for), but a small board
    /// (see [`small_board`]) also starts at 720p; one older than a Pi 4 at Low too.
    pub fn default_here(platform: &str) -> Self {
        let board = board_model().filter(|_| platform == crate::current_platform());
        let mut s = Self::defaults(platform == "android" || board.is_some_and(small_board));
        if board.is_some_and(pi_4) {
            s.video.quality = Quality::High;
        }
        s
    }

    fn defaults(low: bool) -> Self {
        let video = if low {
            MachineVideo {
                resolution: Resolution {
                    width: 1280,
                    height: 720,
                },
                quality: Quality::Low,
            }
        } else {
            MachineVideo::default()
        };
        MachineSettings {
            video,
            audio: MachineAudio::default(),
            library: MachineLibrary::default(),
            lights: crate::lights::LightsSettings::default(),
            visualizer_app: MachineVisualizerApp::default(),
        }
    }
}

/// The board's own name on ARM Linux, e.g. "Raspberry Pi 4 Model B Rev 1.4".
fn board_model() -> Option<&'static str> {
    static MODEL: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    MODEL
        .get_or_init(|| {
            let s = std::fs::read_to_string("/proc/device-tree/model").ok()?;
            Some(s.trim_end_matches('\0').trim().to_string())
        })
        .as_deref()
}

/// This machine is a [`small_board`].
pub fn on_small_board() -> bool {
    board_model().is_some_and(small_board)
}

/// Boards that start at 720p: the Raspberry Pi 4 family and older. Measured on
/// an overclocked Pi 4 (Dec 2026): 1080p is close to its limit, 720p leaves room
/// for a stock one and for 120 Hz displays. The Pi 5 and other boards are not
/// measured and keep the normal defaults.
fn small_board(model: &str) -> bool {
    model.starts_with("Raspberry Pi")
        && !model.starts_with("Raspberry Pi 5")
        && !model.starts_with("Raspberry Pi 500")
        && !model.starts_with("Raspberry Pi Compute Module 5")
}

/// The small boards measured to hold 120 fps with the built-in visualizer.
fn pi_4(model: &str) -> bool {
    model.starts_with("Raspberry Pi 4") || model.starts_with("Raspberry Pi Compute Module 4")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MachineVideo {
    pub resolution: Resolution,
    pub quality: Quality,
}

impl Default for MachineVideo {
    fn default() -> Self {
        MachineVideo {
            resolution: Resolution {
                width: 1920,
                height: 1080,
            },
            quality: Quality::High,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MachineAudio {
    /// Output device name; `None` = system default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Buffer size in frames; 0 = driver default.
    pub buffer_size: u32,
    /// Shifts judging against the audio clock (ms, positive = notes later).
    pub global_offset_ms: f64,
    /// Shifts only where notes are drawn (ms).
    pub visual_offset_ms: f64,
    /// Menu click / select / back sounds, percent (0 = off). Never in a song
    /// or on the pause screen.
    pub menu_sound_volume: u8,
    /// Quiet music on the player and profile pickers, percent (0 = off). The
    /// visualizer behind them follows it.
    pub launcher_music_volume: u8,
    /// The song just played, replayed on the results screen, percent (0 = off).
    pub results_music_volume: u8,
    /// Where that replay starts in the song, seconds.
    pub results_music_start_s: f64,
    /// How much the training coach says aloud.
    pub coach_voice: CoachVoice,
}

impl Default for MachineAudio {
    fn default() -> Self {
        MachineAudio {
            device: None,
            buffer_size: 0,
            global_offset_ms: 0.0,
            visual_offset_ms: 0.0,
            menu_sound_volume: 80,
            launcher_music_volume: 40,
            results_music_volume: 50,
            results_music_start_s: 15.0,
            coach_voice: CoachVoice::Full,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MachineLibrary {
    /// Song folders. Relative paths resolve against the config directory.
    pub song_roots: Vec<String>,
    /// More note skin folders besides `<config>/NoteSkins/dance`, e.g. a
    /// StepMania / ITGmania / OutFox install's `NoteSkins` folder.
    pub noteskin_dirs: Vec<String>,
    /// Leave songs whose music file is missing (and that have no other
    /// audio file in their folder) off the song wheel.
    pub hide_songs_without_audio: bool,
    /// Packs that differ only by a trailing volume ("OutFox Serenity
    /// Volume 1", "... Volume 2.5", "Club Fantastic Season 2") share one
    /// song wheel group named after the series.
    pub merge_pack_volumes: bool,
}

impl Default for MachineLibrary {
    fn default() -> Self {
        MachineLibrary {
            song_roots: vec!["Songs".into()],
            noteskin_dirs: Vec::new(),
            hide_songs_without_audio: true,
            merge_pack_volumes: true,
        }
    }
}

/// Rendering quality tier.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    /// Full detail: animated visualizer and effects.
    #[default]
    High,
    /// Lighter: still backgrounds (Pi, TV sticks).
    Low,
}

/// A window/render resolution, written `"1920x1080"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolution {
    pub width: u32,
    pub height: u32,
}

impl fmt::Display for Resolution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

impl FromStr for Resolution {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("invalid resolution {s:?}: use WIDTHxHEIGHT, e.g. \"1920x1080\"");
        let (w, h) = s.trim().split_once(['x', 'X']).ok_or_else(bad)?;
        let width: u32 = w.trim().parse().map_err(|_| bad())?;
        let height: u32 = h.trim().parse().map_err(|_| bad())?;
        if !(320..=7680).contains(&width) || !(240..=4320).contains(&height) {
            return Err(format!(
                "resolution {width}x{height} out of range (320x240 to 7680x4320)"
            ));
        }
        Ok(Resolution { width, height })
    }
}

impl Serialize for Resolution {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Resolution {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for Resolution {
    fn schema_name() -> String {
        "Resolution".into()
    }

    fn json_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
        let mut s = schemars::schema::SchemaObject {
            instance_type: Some(schemars::schema::InstanceType::String.into()),
            ..Default::default()
        };
        s.string().pattern = Some("^[0-9]+[xX][0-9]+$".into());
        s.metadata().description = Some("WIDTHxHEIGHT, e.g. \"1920x1080\"".into());
        s.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_toml() {
        let mut s = Settings::default();
        s.machine_mut("windows");
        let text = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(s, back);
        assert!(text.contains("resolution = \"1920x1080\""), "{text}");
    }

    #[test]
    fn partial_file_fills_defaults() {
        let s: Settings = toml::from_str("[gameplay]\nrecent_n = 10\n").unwrap();
        assert_eq!(s.gameplay.recent_n, 10);
        assert_eq!(s.gameplay.most_played_n, 30);
        assert_eq!(
            MachineSettings::default_for("android").video.quality,
            Quality::Low
        );
    }

    #[test]
    fn small_boards_are_the_pi_4_and_older() {
        assert!(small_board("Raspberry Pi 4 Model B Rev 1.4"));
        assert!(small_board("Raspberry Pi 400 Rev 1.0"));
        assert!(small_board("Raspberry Pi Compute Module 4 Rev 1.0"));
        assert!(small_board("Raspberry Pi 3 Model B Plus Rev 1.3"));
        assert!(!small_board("Raspberry Pi 5 Model B Rev 1.0"));
        assert!(!small_board("Raspberry Pi 500 Rev 1.0"));
        assert!(!small_board("Raspberry Pi Compute Module 5 Rev 1.0"));
        assert!(!small_board("Radxa ROCK 5B"));
        assert!(pi_4("Raspberry Pi 400 Rev 1.0"));
        assert!(!pi_4("Raspberry Pi 3 Model B Plus Rev 1.3"));
        // Another platform's block never depends on this machine.
        assert_eq!(
            MachineSettings::default_here("other"),
            MachineSettings::default_for("other")
        );
    }

    #[test]
    fn launcher_modes() {
        let s: Settings = toml::from_str(
            "[launcher]\ndefault_mode = \"doubles\"\nhidden_modes = [\"doubles\", \"four_player\"]\n",
        )
        .unwrap();
        assert_eq!(s.launcher.default_mode, PlayMode::Doubles);
        assert_eq!(
            s.launcher.visible_modes(),
            [
                PlayMode::Solo,
                PlayMode::Doubles,
                PlayMode::TwoPlayer,
                PlayMode::ThreePlayer,
                PlayMode::TwoPlayerDouble
            ]
        );
        assert_eq!(Settings::default().launcher.visible_modes().len(), 6);
        assert_eq!(Settings::default().launcher.default_mode, PlayMode::Solo);
    }

    #[test]
    fn resolution_parse() {
        assert_eq!(
            "1280x720".parse(),
            Ok(Resolution {
                width: 1280,
                height: 720
            })
        );
        assert!("12x7".parse::<Resolution>().is_err());
        assert!("big".parse::<Resolution>().is_err());
    }
}
