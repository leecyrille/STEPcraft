//! `launchers.toml`: launcher presets (`stepcraft --profile <name>`).

use std::cmp::Ordering;

use schemars::JsonSchema;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::mods::Modifiers;
use crate::sides::SideSettings;
use crate::speed::SpeedMod;

/// Allowed difficulty meters for min / nominal / max.
pub const METER_RANGE: std::ops::RangeInclusive<u8> = 1..=99;
/// Name of the built-in 1X preset: the main menu's fallback start, and the
/// preset put back when the last one is gone. It can be edited and deleted
/// like any other.
pub const FALLBACK_LAUNCHER: &str = "1X";
/// Name of the Guest profile: a system profile for whoever walks up to the
/// machine ([`Launcher::guest`]).
pub const GUEST_LAUNCHER: &str = "Guest";
/// What Guest was called while it was an ordinary built-in preset. Saved
/// copies are dropped; the name still finds Guest.
const OLD_GUEST_LAUNCHER: &str = "Guest - Beginner";
/// Longest allowed preset name.
pub const MAX_NAME_LEN: usize = 32;

/// One launcher preset. The play mode is not part of a preset: it is picked
/// in the launcher (see `settings.launcher`). Older files that still
/// name a mode load fine; the old field is ignored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "LauncherFile")]
pub struct Launcher {
    /// Unique name, used by `stepcraft --profile <name>`.
    pub name: String,
    /// Speed mod, e.g. "C450" or "1X".
    pub speed_mod: SpeedMod,
    /// Lowest meter shown on the wheel (1-99, <= nominal).
    pub min: u8,
    /// Preferred meter: the wheel picks the chart closest to it. Need not be
    /// centred between min and max.
    pub nominal: u8,
    /// Highest meter shown on the wheel (>= nominal).
    pub max: u8,
    /// What happens when the life bar empties ("When you fail").
    #[serde(default)]
    pub fail: FailSetting,
    /// Background brightness, 0 (black) to 1 (full). Drives the tone-map
    /// darkening of song backgrounds on the wheel and in gameplay.
    #[serde(default = "default_brightness")]
    pub background_brightness: f32,
    /// Modifiers kept with the preset (accel, effects, turn, ...).
    #[serde(default, skip_serializing_if = "Modifiers::is_default")]
    pub mods: Modifiers,
    /// Note skin for whoever plays this preset (`None` = the player's skin
    /// from Settings).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noteskin: Option<String>,
    /// FAST / SLOW on each step (`None` = as in Settings).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast_slow: Option<bool>,
    /// Fixed: min / nominal / max as set. Adaptive: they follow the learned
    /// skill rating (round(Overall) - 1 ..= + 2) once it has 5 songs.
    #[serde(default)]
    pub difficulty: DifficultyMode,
    /// The side in use, dance pad or keyboard (controllers count as one; see
    /// [`crate::sides`]): the speed, difficulty, noteskin, FAST / SLOW and
    /// modifiers above are this side's. Keyboard plays teach Technical only (no
    /// Fitness or fatigue), and the two never mix.
    #[serde(default)]
    pub play_style: PlayStyle,
    /// Learns during a session only and starts over after 2 hours idle.
    #[serde(default)]
    pub session_only: bool,
    /// Names this profile had before two were joined into it: they still find
    /// it (kiosk launchers, the play log).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joined: Vec<String>,
    /// The settings of the side not in use, once there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_side: Option<SideSettings>,
}

/// How a profile's difficulty range is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DifficultyMode {
    /// Min / nominal / max as set.
    #[default]
    Fixed,
    /// Follows the learned skill rating.
    Adaptive,
}

impl DifficultyMode {
    pub fn key(self) -> &'static str {
        match self {
            DifficultyMode::Fixed => "fixed",
            DifficultyMode::Adaptive => "adaptive",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            DifficultyMode::Fixed => "Fixed range",
            DifficultyMode::Adaptive => "Adaptive",
        }
    }
}

/// What a profile plays on.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PlayStyle {
    #[default]
    Pad,
    Keyboard,
}

impl PlayStyle {
    pub fn key(self) -> &'static str {
        match self {
            PlayStyle::Pad => "pad",
            PlayStyle::Keyboard => "keyboard",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            PlayStyle::Pad => "Dance pad",
            PlayStyle::Keyboard => "Keyboard",
        }
    }
}

/// What a preset looks like on disk: [`Launcher`] plus legacy fields that are
/// accepted and dropped. Unknown fields are still errors.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LauncherFile {
    name: String,
    speed_mod: SpeedMod,
    min: u8,
    nominal: u8,
    max: u8,
    #[serde(default)]
    fail: FailSetting,
    #[serde(default = "default_brightness")]
    background_brightness: f32,
    #[serde(default)]
    mods: Modifiers,
    #[serde(default)]
    noteskin: Option<String>,
    #[serde(default)]
    fast_slow: Option<bool>,
    #[serde(default)]
    difficulty: DifficultyMode,
    #[serde(default)]
    play_style: PlayStyle,
    #[serde(default)]
    session_only: bool,
    #[serde(default)]
    joined: Vec<String>,
    #[serde(default)]
    other_side: Option<SideSettings>,
    /// Presets used to carry their play mode; the launcher asks for it now.
    #[serde(default, rename = "play_mode", alias = "mode")]
    _play_mode: Option<IgnoredAny>,
}

impl From<LauncherFile> for Launcher {
    fn from(f: LauncherFile) -> Self {
        Launcher {
            name: f.name,
            speed_mod: f.speed_mod,
            min: f.min,
            nominal: f.nominal,
            max: f.max,
            fail: f.fail,
            background_brightness: f.background_brightness,
            mods: f.mods,
            noteskin: f.noteskin,
            fast_slow: f.fast_slow,
            difficulty: f.difficulty,
            play_style: f.play_style,
            session_only: f.session_only,
            joined: f.joined,
            other_side: f.other_side,
        }
    }
}

/// "When you fail" (Lee, Dec 20): what happens when a player's life bar
/// empties. Older files stored a bool: `true` (fail on) reads as
/// [`FailSetting::DropLevel`], the new default, and `false` (fail off, play
/// on and mark the fail) as [`FailSetting::AtEnd`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", try_from = "FailSettingFile")]
pub enum FailSetting {
    /// Switch to the next easier chart mid-song (once per song, not in the
    /// last 20%); still counts as a fail on the chart picked.
    #[default]
    DropLevel,
    /// Slow the song down by 20% and refill half the life bar, again each
    /// time life runs out (down to half speed). Not a fail; not saved.
    SlowDown,
    /// Play on to the end at zero life; the result shows a fail.
    AtEnd,
    /// The song stops the moment life runs out (the arcade rule).
    Immediately,
    /// Never fail: life can empty but the result is a pass.
    Off,
}

impl FailSetting {
    pub const ALL: [FailSetting; 5] = [
        FailSetting::DropLevel,
        FailSetting::SlowDown,
        FailSetting::AtEnd,
        FailSetting::Immediately,
        FailSetting::Off,
    ];

    /// The config value, e.g. "drop_level".
    pub fn key(self) -> &'static str {
        match self {
            FailSetting::DropLevel => "drop_level",
            FailSetting::SlowDown => "slow_down",
            FailSetting::AtEnd => "at_end",
            FailSetting::Immediately => "immediately",
            FailSetting::Off => "off",
        }
    }

    /// Menu label.
    pub fn label(self) -> &'static str {
        match self {
            FailSetting::DropLevel => "Drop level",
            FailSetting::SlowDown => "Slow down 20%",
            FailSetting::AtEnd => "At end of song",
            FailSetting::Immediately => "Immediately",
            FailSetting::Off => "Off",
        }
    }

    /// Parses a config value; the old bools are accepted too.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.key() == s)
    }
}

/// [`FailSetting`] on disk: its name, or an old bool.
#[derive(Deserialize)]
#[serde(untagged)]
enum FailSettingFile {
    Old(bool),
    Name(String),
}

impl TryFrom<FailSettingFile> for FailSetting {
    type Error = String;
    fn try_from(f: FailSettingFile) -> Result<Self, String> {
        match f {
            FailSettingFile::Old(true) => Ok(FailSetting::DropLevel),
            FailSettingFile::Old(false) => Ok(FailSetting::AtEnd),
            FailSettingFile::Name(s) => FailSetting::parse(&s).ok_or_else(|| {
                format!(
                    "unknown fail setting \"{s}\" (drop_level, slow_down, at_end, immediately, off)"
                )
            }),
        }
    }
}
/// Background brightness of new and built-in presets.
pub const DEFAULT_BRIGHTNESS: f32 = 0.5;

fn default_brightness() -> f32 {
    DEFAULT_BRIGHTNESS
}

impl Launcher {
    /// A preset with default fail (drop a level) and brightness ([`DEFAULT_BRIGHTNESS`]).
    pub fn new(name: &str, speed_mod: SpeedMod, min: u8, nominal: u8, max: u8) -> Self {
        Launcher {
            name: name.into(),
            speed_mod,
            min,
            nominal,
            max,
            fail: FailSetting::default(),
            background_brightness: DEFAULT_BRIGHTNESS,
            mods: Modifiers::default(),
            noteskin: None,
            fast_slow: None,
            difficulty: DifficultyMode::Fixed,
            play_style: PlayStyle::Pad,
            session_only: false,
            joined: Vec::new(),
            other_side: None,
        }
    }

    /// Learns a skill rating and follows it (see [`DifficultyMode`]).
    pub fn adaptive(&self) -> bool {
        self.difficulty == DifficultyMode::Adaptive || self.session_only()
    }

    /// Learns during one session only.
    pub fn session_only(&self) -> bool {
        self.session_only
    }

    /// The Guest profile as every run of the game starts it: C150, all
    /// songs, the easiest chart first.
    pub fn guest_default() -> Self {
        Launcher::new(GUEST_LAUNCHER, SpeedMod::C(150), 1, 2, 99)
    }

    /// The Guest profile (Lee, Dec 26, 2026: "basically party mode"): shows
    /// every song, keeps no scores and learns nothing. It comes with the
    /// game, so it isn't in `launchers.toml` and can't be changed or
    /// deleted, only hidden (`settings.launcher.show_guest`).
    pub fn guest(&self) -> bool {
        self.name == GUEST_LAUNCHER
    }

    /// The inclusive meter range `(min, max)`.
    pub fn range(&self) -> (u8, u8) {
        (self.min, self.max)
    }

    /// "MIN-MAX" for logos and lists, e.g. "7-11" (just "4" if min == max,
    /// "ALL" for Guest).
    pub fn range_label(&self) -> String {
        if self.guest() {
            "ALL".into()
        } else if self.min == self.max {
            self.min.to_string()
        } else {
            format!("{}-{}", self.min, self.max)
        }
    }

    /// Speed as a comparable number: CN and MN count as N, xN as N x 150 (a
    /// multiplier read at 150 BPM, so 3X = 450 = C450).
    pub fn speed_value(&self) -> f32 {
        match self.speed_mod {
            SpeedMod::X(x) => x * 150.0,
            SpeedMod::C(c) | SpeedMod::M(c) => c as f32,
        }
    }

    /// Check every field; returns a message naming the bad field.
    pub fn validate(&self) -> Result<(), String> {
        validate_name(&self.name)?;
        if self.other_side.is_some() {
            let mut other = self.on(self.play_style.other());
            let side = other.play_style.key();
            other.other_side = None;
            other.validate().map_err(|e| format!("{side} side: {e}"))?;
        }
        for (field, v) in [
            ("min", self.min),
            ("nominal", self.nominal),
            ("max", self.max),
        ] {
            if !METER_RANGE.contains(&v) {
                return Err(format!(
                    "{field} must be {}..={}, got {v}",
                    METER_RANGE.start(),
                    METER_RANGE.end()
                ));
            }
        }
        if !(self.min <= self.nominal && self.nominal <= self.max) {
            return Err(format!(
                "difficulty must satisfy min <= nominal <= max, got {}/{}/{}",
                self.min, self.nominal, self.max
            ));
        }
        if !(0.0..=1.0).contains(&self.background_brightness) {
            return Err(format!(
                "background_brightness must be 0..=1, got {}",
                self.background_brightness
            ));
        }
        self.mods.validate()
    }
}

/// Check a preset name: 1-32 chars, no `.`, `/`, `\` or control characters
/// (names appear in config paths and on the command line).
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.trim() != name {
        return Err("launcher name must be non-empty without leading/trailing spaces".into());
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(format!(
            "launcher name must be at most {MAX_NAME_LEN} characters"
        ));
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '.' | '/' | '\\' | '"'))
    {
        return Err(format!(
            "launcher name {name:?} may not contain '.', '/', '\\', '\"' or control characters"
        ));
    }
    Ok(())
}

/// Difficulty order of presets, easiest first: by nominal, then min, then
/// max, then speed ([`Launcher::speed_value`]). On equal speed an xN mod ranks
/// higher (harder) than a CN mod, because it speeds up with the BPM. Names
/// break any remaining tie so the order is stable.
pub fn preset_order(a: &Launcher, b: &Launcher) -> Ordering {
    let is_x = |l: &Launcher| matches!(l.speed_mod, SpeedMod::X(_));
    a.nominal
        .cmp(&b.nominal)
        .then(a.min.cmp(&b.min))
        .then(a.max.cmp(&b.max))
        .then(a.speed_value().total_cmp(&b.speed_value()))
        .then(is_x(a).cmp(&is_x(b)))
        .then_with(|| a.name.cmp(&b.name))
}

/// The whole `launchers.toml` file. Order is the order shown in pickers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Launchers {
    #[serde(default, rename = "launcher")]
    pub launchers: Vec<Launcher>,
}

impl Default for Launchers {
    fn default() -> Self {
        Launchers {
            launchers: Launchers::builtins(),
        }
    }
}

impl Launchers {
    /// Built-in presets (min / nominal / max): C450 (7/9/11), 1X (3/4/5)
    /// and Guest.
    pub fn builtins() -> Vec<Launcher> {
        vec![
            Launcher::new("C450", SpeedMod::C(450), 7, 9, 11),
            Self::fallback_default(),
            Launcher::guest_default(),
        ]
    }

    /// The built-in 1X preset as shipped (3 / 4 / 5).
    pub fn fallback_default() -> Launcher {
        Launcher::new(FALLBACK_LAUNCHER, SpeedMod::X(1.0), 3, 4, 5)
    }

    /// Find a preset by exact name.
    pub fn get(&self, name: &str) -> Option<&Launcher> {
        self.index_of(name).map(|i| &self.launchers[i])
    }

    /// Find a preset by its name, or by one it had before it was joined with
    /// another ([`Launcher::joined`]).
    pub fn find(&self, name: &str) -> Option<&Launcher> {
        let had = |l: &&Launcher| l.joined.iter().any(|n| n == name);
        self.get(name).or_else(|| self.launchers.iter().find(had))
    }

    /// What the profile called `name` in old play logs is called now: another
    /// name only where it was joined into one.
    pub fn current_name<'a>(&'a self, name: &'a str) -> &'a str {
        match self.get(name) {
            Some(_) => name,
            None => self.find(name).map_or(name, |l| &l.name),
        }
    }

    /// Index of a preset by name; names match case-insensitively for
    /// uniqueness checks but lookups are exact.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        let name = if name == OLD_GUEST_LAUNCHER {
            GUEST_LAUNCHER
        } else {
            name
        };
        self.launchers.iter().position(|l| l.name == name)
    }

    /// True if any preset other than `except` has this name (case-insensitive).
    /// Guest's old name stays Guest's.
    pub fn name_taken(&self, name: &str, except: Option<usize>) -> bool {
        let old_guest = except.is_some_and(|i| self.launchers[i].name == OLD_GUEST_LAUNCHER);
        if name.eq_ignore_ascii_case(OLD_GUEST_LAUNCHER) && !old_guest {
            return true;
        }
        self.launchers
            .iter()
            .enumerate()
            .any(|(i, l)| Some(i) != except && l.name.eq_ignore_ascii_case(name))
    }

    /// Presets sorted easiest first (see [`preset_order`]). The main-menu
    /// launcher draws them bottom-up, so the easiest sits at the bottom.
    pub fn sorted(&self) -> Vec<&Launcher> {
        let mut v: Vec<&Launcher> = self.launchers.iter().collect();
        v.sort_by(|a, b| preset_order(a, b));
        v
    }

    /// Validate every preset and that names are unique.
    pub fn validate(&self) -> Result<(), String> {
        for (i, l) in self.launchers.iter().enumerate() {
            l.validate()
                .map_err(|e| format!("launcher {:?}: {e}", l.name))?;
            if self.name_taken(&l.name, Some(i)) {
                return Err(format!("duplicate launcher name {:?}", l.name));
            }
        }
        Ok(())
    }

    /// The players' own presets: all but Guest.
    pub fn own(&self) -> impl Iterator<Item = &Launcher> {
        self.launchers.iter().filter(|l| !l.guest())
    }

    /// Put the built-in 1X preset back if there are none but Guest (the
    /// main menu needs one, as Guest can be hidden). Returns true if added.
    pub fn ensure_not_empty(&mut self) -> bool {
        if self.own().next().is_some() {
            return false;
        }
        self.launchers.push(Self::fallback_default());
        true
    }

    /// Adds Guest to presets read from a file, which never holds it. A saved
    /// copy of the old "Guest - Beginner" preset goes; a player's own preset
    /// that happens to be called Guest gets a free name. Returns true if the
    /// file needs saving again.
    pub fn add_guest(&mut self) -> bool {
        let saved = self.launchers.len();
        self.launchers.retain(|l| l.name != OLD_GUEST_LAUNCHER);
        let mut changed = self.launchers.len() != saved;
        let own = self
            .launchers
            .iter()
            .position(|l| l.name.eq_ignore_ascii_case(GUEST_LAUNCHER));
        if let Some(i) = own {
            let free = (2..)
                .map(|n| format!("{GUEST_LAUNCHER} {n}"))
                .find(|n| !self.name_taken(n, None));
            self.launchers[i].name = free.expect("some number is free");
            changed = true;
        }
        self.launchers.push(Launcher::guest_default());
        changed
    }

    /// Adds a player's own preset. Guest stays last, as it is after a restart.
    pub(crate) fn add(&mut self, launcher: Launcher) {
        let end = self
            .launchers
            .iter()
            .position(Launcher::guest)
            .unwrap_or(self.launchers.len());
        self.launchers.insert(end, launcher);
    }

    /// As written to `launchers.toml`: without Guest.
    pub fn saved(&self) -> Launchers {
        Launchers {
            launchers: self.own().cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fail_setting_reads_old_bools_and_names() {
        let read = |v: &str| -> Launcher {
            toml::from_str(&format!(
                "name = \"A\"\nspeed_mod = \"C450\"\nmin = 1\nnominal = 2\nmax = 3\nfail = {v}\n"
            ))
            .unwrap()
        };
        assert_eq!(read("true").fail, FailSetting::DropLevel);
        assert_eq!(read("false").fail, FailSetting::AtEnd);
        assert_eq!(read("\"immediately\"").fail, FailSetting::Immediately);
        assert_eq!(read("\"off\"").fail, FailSetting::Off);
        assert_eq!(read("\"slow_down\"").fail, FailSetting::SlowDown);
        let mut l = read("\"at_end\"");
        assert_eq!(l.fail, FailSetting::AtEnd);
        l.fail = FailSetting::DropLevel;
        assert!(toml::to_string(&l)
            .unwrap()
            .contains("fail = \"drop_level\""));
        assert!(toml::from_str::<Launcher>(
            "name = \"A\"\nspeed_mod = \"C450\"\nmin = 1\nnominal = 2\nmax = 3\nfail = \"maybe\"\n"
        )
        .is_err());
    }

    #[test]
    fn builtin_ranges() {
        let l = Launchers::default();
        assert_eq!(l.get("C450").unwrap().range(), (7, 11));
        assert_eq!(l.get("C450").unwrap().nominal, 9);
        assert_eq!(l.get("1X").unwrap().range(), (3, 5));
        assert_eq!(l.get("1X").unwrap().nominal, 4);
        assert_eq!(l.get(GUEST_LAUNCHER).unwrap().range(), (1, 99));
        assert!(l.get(OLD_GUEST_LAUNCHER).unwrap().guest());
        assert_eq!(l.get("C450").unwrap().range_label(), "7-11");
        l.validate().unwrap();
    }

    #[test]
    fn range_validation() {
        let ok = Launcher::new("S", SpeedMod::C(400), 5, 9, 11);
        ok.validate().unwrap();
        assert!(Launcher::new("S", SpeedMod::C(400), 9, 5, 11)
            .validate()
            .unwrap_err()
            .contains("min <= nominal <= max"));
        assert!(Launcher::new("S", SpeedMod::C(400), 5, 12, 11)
            .validate()
            .is_err());
        assert!(Launcher::new("S", SpeedMod::C(400), 0, 1, 2)
            .validate()
            .unwrap_err()
            .starts_with("min"));
        assert!(Launcher::new("S", SpeedMod::C(400), 5, 9, 100)
            .validate()
            .is_err());
        assert_eq!(
            Launcher::new("S", SpeedMod::C(400), 4, 4, 4).range_label(),
            "4"
        );
    }

    #[test]
    fn preset_sort_order() {
        let l = |name: &str, speed: &str, min, nom, max| {
            Launcher::new(name, speed.parse().unwrap(), min, nom, max)
        };
        // Same range: speed decides; 3X (=450) ties C450 and ranks above it,
        // 2X (=300) sits below C450.
        let mut v = [
            l("3X", "3X", 7, 9, 11),
            l("C450", "C450", 7, 9, 11),
            l("2X", "2X", 7, 9, 11),
            l("C500", "C500", 7, 9, 11),
        ];
        v.sort_by(preset_order);
        let names: Vec<_> = v.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["2X", "C450", "3X", "C500"]);

        // Nominal first, then min, then max, then speed.
        let mut v = [
            l("hard", "C200", 7, 9, 11),
            l("wide", "C900", 2, 4, 9),
            l("easy", "C900", 3, 4, 5),
            l("lowmin", "C900", 2, 4, 5),
            l("slow", "C100", 3, 4, 5),
        ];
        v.sort_by(preset_order);
        let names: Vec<_> = v.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["lowmin", "wide", "slow", "easy", "hard"]);

        let d = Launchers::default();
        let names: Vec<_> = d.sorted().iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, [GUEST_LAUNCHER, "1X", "C450"]);
    }

    #[test]
    fn legacy_play_mode_is_ignored() {
        let text = "[[launcher]]
name = \"Duo\"
speed_mod = \"C400\"
min = 5
nominal = 6
max = 7
play_mode = \"two_player\"

[[launcher]]
name = \"Old\"
speed_mod = \"2X\"
min = 5
nominal = 6
max = 7
mode = \"solo\"
";
        let l: Launchers = toml::from_str(text).unwrap();
        assert_eq!(l.launchers.len(), 2);
        assert_eq!(l.launchers[0].nominal, 6);
        let out = toml::to_string(&l).unwrap();
        assert!(!out.contains("mode"), "{out}");
        // Unknown fields are still rejected.
        assert!(toml::from_str::<Launchers>(&text.replace("mode = ", "colour = ")).is_err());
    }

    #[test]
    fn toml_round_trip() {
        let l = Launchers::default();
        let text = toml::to_string_pretty(&l).unwrap();
        assert!(text.contains("[[launcher]]"));
        assert!(text.contains("speed_mod = \"C450\""));
        let back: Launchers = toml::from_str(&text).unwrap();
        assert_eq!(l, back);
    }

    #[test]
    fn names_validated() {
        assert!(validate_name("My Preset").is_ok());
        assert!(validate_name("a.b").is_err());
        assert!(validate_name("").is_err());
        assert!(validate_name(" x").is_err());
    }
}
