//! `launchers.toml`: launcher presets (`stepcraft --profile <name>`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::bindings::PlayMode;
use crate::speed::SpeedMod;

/// Allowed difficulty meters for min / nominal / max.
pub const METER_RANGE: std::ops::RangeInclusive<u8> = 1..=99;
/// Name of the built-in preset that always exists and can't be deleted.
pub const PROTECTED_LAUNCHER: &str = "1X";
/// Longest allowed preset name.
pub const MAX_NAME_LEN: usize = 32;

/// One launcher preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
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
    /// Fail On stops the song when the life bar empties.
    #[serde(default = "yes")]
    pub fail: bool,
    #[serde(default)]
    pub play_mode: PlayMode,
    /// Background brightness, 0 (black) to 1 (full).
    #[serde(default = "full")]
    pub background_brightness: f32,
}

fn yes() -> bool {
    true
}
fn full() -> f32 {
    1.0
}

impl Launcher {
    /// A preset with default fail (on), mode (SOLO) and brightness (1.0).
    pub fn new(name: &str, speed_mod: SpeedMod, min: u8, nominal: u8, max: u8) -> Self {
        Launcher {
            name: name.into(),
            speed_mod,
            min,
            nominal,
            max,
            fail: true,
            play_mode: PlayMode::Solo,
            background_brightness: 1.0,
        }
    }

    /// The inclusive meter range `(min, max)`.
    pub fn range(&self) -> (u8, u8) {
        (self.min, self.max)
    }

    /// "MIN-MAX" for logos and lists, e.g. "7-11" (just "4" if min == max).
    pub fn range_label(&self) -> String {
        if self.min == self.max {
            self.min.to_string()
        } else {
            format!("{}-{}", self.min, self.max)
        }
    }

    /// Check every field; returns a message naming the bad field.
    pub fn validate(&self) -> Result<(), String> {
        validate_name(&self.name)?;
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
        Ok(())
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

/// One group of the main-menu launcher: a play mode and its presets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModeGroup<'a> {
    pub mode: PlayMode,
    pub label: &'static str,
    pub launchers: Vec<&'a Launcher>,
}

impl Launchers {
    /// Built-in presets (min / nominal / max): C450 (7/9/11), 1X (3/4/5)
    /// and C150 (1/2/3).
    pub fn builtins() -> Vec<Launcher> {
        vec![
            Launcher::new("C450", SpeedMod::C(450), 7, 9, 11),
            Self::protected_default(),
            Launcher::new("C150", SpeedMod::C(150), 1, 2, 3),
        ]
    }

    /// The protected 1X preset as shipped.
    pub fn protected_default() -> Launcher {
        Launcher::new(PROTECTED_LAUNCHER, SpeedMod::X(1.0), 3, 4, 5)
    }

    /// Find a preset by exact name.
    pub fn get(&self, name: &str) -> Option<&Launcher> {
        self.launchers.iter().find(|l| l.name == name)
    }

    /// Index of a preset by name; names match case-insensitively for
    /// uniqueness checks but lookups are exact.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.launchers.iter().position(|l| l.name == name)
    }

    /// True if any preset other than `except` has this name (case-insensitive).
    pub fn name_taken(&self, name: &str, except: Option<usize>) -> bool {
        self.launchers
            .iter()
            .enumerate()
            .any(|(i, l)| Some(i) != except && l.name.eq_ignore_ascii_case(name))
    }

    /// Presets grouped for the main-menu launcher, in the order SOLO, DOUBLES,
    /// 2P, 3P, 4P, 2P DOUBLE. Modes with no presets are left out.
    pub fn by_mode(&self) -> Vec<ModeGroup<'_>> {
        PlayMode::ALL
            .into_iter()
            .filter_map(|mode| {
                let launchers: Vec<&Launcher> = self
                    .launchers
                    .iter()
                    .filter(|l| l.play_mode == mode)
                    .collect();
                (!launchers.is_empty()).then(|| ModeGroup {
                    mode,
                    label: mode.label(),
                    launchers,
                })
            })
            .collect()
    }

    /// Validate every preset, unique names, and that the protected 1X exists.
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

    /// Re-add the protected 1X preset if it is missing. Returns true if added.
    pub fn ensure_protected(&mut self) -> bool {
        if self.get(PROTECTED_LAUNCHER).is_some() {
            return false;
        }
        self.launchers
            .retain(|l| !l.name.eq_ignore_ascii_case(PROTECTED_LAUNCHER));
        let pos = self.launchers.len().min(1);
        self.launchers.insert(pos, Self::protected_default());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_ranges() {
        let l = Launchers::default();
        assert_eq!(l.get("C450").unwrap().range(), (7, 11));
        assert_eq!(l.get("C450").unwrap().nominal, 9);
        assert_eq!(l.get("1X").unwrap().range(), (3, 5));
        assert_eq!(l.get("1X").unwrap().nominal, 4);
        assert_eq!(l.get("C150").unwrap().range(), (1, 3));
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
    fn groups_skip_empty_modes_in_order() {
        let mut l = Launchers::default();
        let mut d = Launcher::new("2PD", SpeedMod::C(300), 4, 5, 6);
        d.play_mode = PlayMode::TwoPlayerDouble;
        l.launchers.insert(0, d);
        let mut dbl = Launcher::new("DBL", SpeedMod::C(300), 4, 5, 6);
        dbl.play_mode = PlayMode::Doubles;
        l.launchers.push(dbl);
        let groups = l.by_mode();
        let labels: Vec<_> = groups.iter().map(|g| g.label).collect();
        assert_eq!(labels, ["SOLO", "DOUBLES", "2P DOUBLE"]);
        assert_eq!(groups[0].launchers.len(), 3);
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
