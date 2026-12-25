//! Modifiers: the StepMania-style options a player keeps on their preset
//! (`[launcher.mods]` in `launchers.toml`). Speed and fail live on the
//! preset itself; everything else is here. The game's behaviour for each
//! one is in `stepcraft_gameplay::mods`.
//!
//! ```toml
//! [launcher.mods]
//! accel = "boost"
//! effects = ["drunk", "tipsy"]
//! mini = 35                 # percent (100 = half size); -25 = bigger
//! appearance = ["hidden"]
//! hide = ["dark"]
//! turn = "mirror"
//! remove = ["no_jumps"]
//! insert = ["wide"]
//! holds_to_rolls = true
//! scroll = "reverse"
//! perspective = "hallway"
//! lane_dim = 40             # percent (70 unless set)
//! music_rate = 1.0
//! ```

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Lowest and highest Mini, in percent.
pub const MINI_RANGE: std::ops::RangeInclusive<i32> = -100..=100;
/// Highest lane dim, in percent.
pub const MAX_LANE_DIM: u8 = 95;
/// Lane dim of plain play, percent.
pub const DEFAULT_LANE_DIM: u8 = 70;
/// Slowest and fastest music rate.
pub const MUSIC_RATE_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.0;

macro_rules! names {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident = $s:literal / $label:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
        pub enum $name { $($(#[$vm])* #[serde(rename = $s)] $v),+ }

        impl $name {
            /// Every value, in menu order.
            pub const ALL: &'static [$name] = &[$($name::$v),+];

            /// The name used in files and on the command line.
            pub fn key(self) -> &'static str {
                match self { $($name::$v => $s),+ }
            }

            /// The name shown in menus.
            pub fn label(self) -> &'static str {
                match self { $($name::$v => $label),+ }
            }

            /// Parse a file / command-line name (case-insensitive; spaces,
            /// dashes and underscores are ignored).
            pub fn parse(s: &str) -> Option<Self> {
                let want = squash(s);
                Self::ALL.iter().copied().find(|v| squash(v.key()) == want || squash(v.label()) == want)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.label())
            }
        }
    };
}

fn squash(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

names! {
    /// How the arrows travel up the screen.
    #[derive(Default)]
    Accel {
        /// Steady scroll.
        #[default]
        Normal = "normal" / "Normal",
        /// Arrows speed up as they near the receptors.
        Boost = "boost" / "Boost",
        /// Arrows slow down as they near the receptors.
        Brake = "brake" / "Brake",
        /// Arrows surge and slow in waves.
        Wave = "wave" / "Wave",
        /// The scroll speed swells and shrinks over time.
        Expand = "expand" / "Expand",
        /// Arrows fly in from the top, then turn around.
        Boomerang = "boomerang" / "Boomerang",
    }
}

names! {
    /// Effects that move, spin or shrink the arrows. Several can be on.
    Effect {
        Drunk = "drunk" / "Drunk",
        Dizzy = "dizzy" / "Dizzy",
        Confusion = "confusion" / "Confusion",
        Tiny = "tiny" / "Tiny",
        Flip = "flip" / "Flip",
        Invert = "invert" / "Invert",
        Tornado = "tornado" / "Tornado",
        Tipsy = "tipsy" / "Tipsy",
        Bumpy = "bumpy" / "Bumpy",
        Beat = "beat" / "Beat",
    }
}

names! {
    /// Arrows fading in or out. Several can be on.
    Appearance {
        Hidden = "hidden" / "Hidden",
        Sudden = "sudden" / "Sudden",
        Stealth = "stealth" / "Stealth",
        Blink = "blink" / "Blink",
        RandomVanish = "random_vanish" / "R.Vanish",
    }
}

names! {
    /// Parts of the screen to hide. Several can be on.
    Hide {
        /// No receptors.
        Dark = "dark" / "Dark",
        /// No judgments or combo.
        Blind = "blind" / "Blind",
        /// No song background.
        Cover = "cover" / "Cover",
    }
}

names! {
    /// Rearrange the columns.
    #[derive(Default)]
    Turn {
        #[default]
        Off = "off" / "Off",
        Mirror = "mirror" / "Mirror",
        Left = "left" / "Left",
        Right = "right" / "Right",
        Shuffle = "shuffle" / "Shuffle",
        SoftShuffle = "soft_shuffle" / "Soft Shuffle",
        SuperShuffle = "super_shuffle" / "Super Shuffle",
    }
}

names! {
    /// Take notes out of the chart. Several can be on.
    Remove {
        Little = "little" / "Little",
        NoJumps = "no_jumps" / "No Jumps",
        NoHands = "no_hands" / "No Hands",
        NoQuads = "no_quads" / "No Quads",
        NoHolds = "no_holds" / "No Holds",
        NoRolls = "no_rolls" / "No Rolls",
        NoMines = "no_mines" / "No Mines",
        NoStretch = "no_stretch" / "No Stretch",
    }
}

names! {
    /// Add notes to the chart. Several can be on.
    Insert {
        Wide = "wide" / "Wide",
        Big = "big" / "Big",
        Quick = "quick" / "Quick",
        BmRize = "bmrize" / "BMRize",
        Skippy = "skippy" / "Skippy",
        Echo = "echo" / "Echo",
        Stomp = "stomp" / "Stomp",
        Mines = "mines" / "Mines",
        Planted = "planted" / "Planted",
        Floored = "floored" / "Floored",
        Twister = "twister" / "Twister",
    }
}

names! {
    /// Which way the arrows scroll.
    #[derive(Default)]
    Scroll {
        /// Up to receptors at the top.
        #[default]
        Standard = "standard" / "Standard",
        /// Down to receptors at the bottom.
        Reverse = "reverse" / "Reverse",
        /// Right half reversed.
        Split = "split" / "Split",
        /// Every other column reversed.
        Alternate = "alternate" / "Alternate",
        /// Middle columns reversed.
        Cross = "cross" / "Cross",
        /// Receptors in the middle of the screen.
        Centered = "centered" / "Centered",
    }
}

names! {
    /// Camera angle on the notefield.
    #[derive(Default)]
    Perspective {
        #[default]
        Overhead = "overhead" / "Overhead",
        Hallway = "hallway" / "Hallway",
        Distant = "distant" / "Distant",
        Incoming = "incoming" / "Incoming",
        Space = "space" / "Space",
    }
}

/// A preset's modifiers. The default is plain play: nothing changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Modifiers {
    /// How arrows travel.
    pub accel: Accel,
    /// Effects (stack).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub effects: BTreeSet<Effect>,
    /// Mini in percent, StepMania's scale: 100 = half size, 50 = three
    /// quarters, -25 = bigger.
    pub mini: i32,
    /// Appearance (stacks).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub appearance: BTreeSet<Appearance>,
    /// Hidden parts of the screen (stack).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub hide: BTreeSet<Hide>,
    /// Column turn.
    pub turn: Turn,
    /// Removed notes (stack).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub remove: BTreeSet<Remove>,
    /// Inserted notes (stack).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub insert: BTreeSet<Insert>,
    /// Every hold becomes a roll.
    pub holds_to_rolls: bool,
    /// Scroll direction.
    pub scroll: Scroll,
    /// Camera angle.
    pub perspective: Perspective,
    /// Darkens the song background behind the notefield, in percent (0-95;
    /// [`DEFAULT_LANE_DIM`] unless changed).
    pub lane_dim: u8,
    /// Music rate, 0.5-2.0 (pitch kept), from the `--mods` list. The song
    /// speed picked in the menus is the game's, never a preset's.
    #[serde(skip)]
    pub music_rate: f32,
}

impl Default for Modifiers {
    fn default() -> Self {
        Modifiers {
            accel: Accel::Normal,
            effects: BTreeSet::new(),
            mini: 0,
            appearance: BTreeSet::new(),
            hide: BTreeSet::new(),
            turn: Turn::Off,
            remove: BTreeSet::new(),
            insert: BTreeSet::new(),
            holds_to_rolls: false,
            scroll: Scroll::Standard,
            perspective: Perspective::Overhead,
            lane_dim: DEFAULT_LANE_DIM,
            music_rate: 1.0,
        }
    }
}

impl Modifiers {
    /// Nothing changed (serde skips it on presets).
    pub fn is_default(&self) -> bool {
        *self == Modifiers::default()
    }

    /// Effect `e` is on.
    pub fn has(&self, e: Effect) -> bool {
        self.effects.contains(&e)
    }

    /// The chart itself changes (turn, remove, insert or holds to rolls):
    /// scores on it are not comparable with plain play.
    pub fn changes_notes(&self) -> bool {
        self.turn != Turn::Off
            || !self.remove.is_empty()
            || !self.insert.is_empty()
            || self.holds_to_rolls
    }

    /// The chart gets easier or harder: Remove, Insert, holds to rolls, and
    /// the shuffles (Shuffle, Soft Shuffle, Super Shuffle rewrite the
    /// patterns; Lee, Dec 20). Mirror, Left and Right only turn the chart
    /// and still save. Such plays don't save scores.
    pub fn changes_difficulty(&self) -> bool {
        !self.remove.is_empty()
            || !self.insert.is_empty()
            || self.holds_to_rolls
            || matches!(
                self.turn,
                Turn::Shuffle | Turn::SoftShuffle | Turn::SuperShuffle
            )
    }

    /// Check the numbers; returns a message naming the bad field.
    pub fn validate(&self) -> Result<(), String> {
        if !MINI_RANGE.contains(&self.mini) {
            return Err(format!(
                "mods.mini must be {}..={} (percent), got {}",
                MINI_RANGE.start(),
                MINI_RANGE.end(),
                self.mini
            ));
        }
        if self.lane_dim > MAX_LANE_DIM {
            return Err(format!(
                "mods.lane_dim must be 0..={MAX_LANE_DIM} (percent), got {}",
                self.lane_dim
            ));
        }
        if !MUSIC_RATE_RANGE.contains(&self.music_rate) {
            return Err(format!(
                "mods.music_rate must be 0.5..=2.0, got {}",
                self.music_rate
            ));
        }
        Ok(())
    }

    /// Parse a comma-separated list such as `"boost, drunk, reverse,
    /// mirror, mini=35, lane_dim=20, holds_to_rolls"` (any order; names as
    /// in files or menus, case-insensitive). Starts from plain play.
    pub fn parse_list(list: &str) -> Result<Modifiers, String> {
        let mut m = Modifiers::default();
        for raw in list.split(',') {
            let tok = raw.trim();
            if tok.is_empty() {
                continue;
            }
            let lower = tok.to_ascii_lowercase();
            let number = |prefix: &str| -> Option<Result<i32, String>> {
                let rest = lower.strip_prefix(prefix)?;
                let rest = rest
                    .trim_start_matches(['=', ' ', ':'])
                    .trim_end_matches('%');
                Some(
                    rest.parse::<i32>()
                        .map_err(|_| format!("{tok:?}: expected a number")),
                )
            };
            if let Some(n) = number("mini") {
                m.mini = n?;
            } else if let Some(n) = number("lane_dim")
                .or_else(|| number("lane dim"))
                .or_else(|| number("lanedim"))
            {
                m.lane_dim = u8::try_from(n?).map_err(|_| format!("{tok:?}: 0-95"))?;
            } else if let Some(r) = lower.strip_prefix("rate") {
                let r = r.trim_start_matches(['=', ' ', ':']).trim_end_matches('x');
                m.music_rate = r.parse().map_err(|_| format!("{tok:?}: expected a rate"))?;
            } else if squash(tok) == "holdstorolls" {
                m.holds_to_rolls = true;
            } else if let Some(v) = Accel::parse(tok) {
                m.accel = v;
            } else if let Some(v) = Effect::parse(tok) {
                m.effects.insert(v);
            } else if let Some(v) = Appearance::parse(tok) {
                m.appearance.insert(v);
            } else if let Some(v) = Hide::parse(tok) {
                m.hide.insert(v);
            } else if let Some(v) = Turn::parse(tok) {
                m.turn = v;
            } else if let Some(v) = Remove::parse(tok) {
                m.remove.insert(v);
            } else if let Some(v) = Insert::parse(tok) {
                m.insert.insert(v);
            } else if let Some(v) = Scroll::parse(tok) {
                m.scroll = v;
            } else if let Some(v) = Perspective::parse(tok) {
                m.perspective = v;
            } else {
                return Err(format!("unknown modifier {tok:?}"));
            }
        }
        m.validate()?;
        Ok(m)
    }

    /// Short list for score sheets and logs, e.g. "Boost, Drunk, Mirror,
    /// Mini 35%" (empty for plain play). [`parse_list`](Self::parse_list)
    /// reads it back.
    pub fn summary(&self) -> String {
        self.to_list().join(", ")
    }

    /// The modifiers as menu names, one per entry (see [`summary`](Self::summary)).
    /// Music rate belongs to the session and is left out.
    pub fn to_list(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if self.accel != Accel::Normal {
            out.push(self.accel.label().into());
        }
        out.extend(self.effects.iter().map(|e| e.label().to_string()));
        if self.mini != 0 {
            out.push(format!("Mini {}%", self.mini));
        }
        out.extend(self.appearance.iter().map(|e| e.label().to_string()));
        out.extend(self.hide.iter().map(|e| e.label().to_string()));
        if self.turn != Turn::Off {
            out.push(self.turn.label().into());
        }
        out.extend(self.remove.iter().map(|e| e.label().to_string()));
        out.extend(self.insert.iter().map(|e| e.label().to_string()));
        if self.holds_to_rolls {
            out.push("Holds to rolls".into());
        }
        if self.scroll != Scroll::Standard {
            out.push(self.scroll.label().into());
        }
        if self.perspective != Perspective::Overhead {
            out.push(self.perspective.label().into());
        }
        if self.lane_dim != DEFAULT_LANE_DIM {
            out.push(format!("Lane dim {}%", self.lane_dim));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_plain_and_round_trips_empty() {
        let m = Modifiers::default();
        assert!(m.is_default());
        assert!(!m.changes_notes());
        assert_eq!(m.summary(), "");
        let s = toml::to_string(&m).unwrap();
        let back: Modifiers = toml::from_str(&s).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn summary_reads_back() {
        let m = Modifiers::parse_list(
            "boost, drunk, tipsy, mini 35, hidden, dark, mirror, no mines, echo, \
             holds to rolls, reverse, hallway, lane dim 20",
        )
        .unwrap();
        assert_eq!(Modifiers::parse_list(&m.summary()).unwrap(), m);
        assert_eq!(m.to_list().len(), 13);
    }

    #[test]
    fn toml_names() {
        let m: Modifiers = toml::from_str(
            "accel = \"boost\"\neffects = [\"tipsy\", \"drunk\"]\nmini = 35\n\
             appearance = [\"random_vanish\"]\nturn = \"soft_shuffle\"\n\
             insert = [\"bmrize\"]\nscroll = \"reverse\"\nperspective = \"space\"\n",
        )
        .unwrap();
        assert_eq!(m.accel, Accel::Boost);
        assert!(m.has(Effect::Drunk) && m.has(Effect::Tipsy));
        assert!(m.appearance.contains(&Appearance::RandomVanish));
        assert_eq!(m.turn, Turn::SoftShuffle);
        assert!(m.insert.contains(&Insert::BmRize));
        assert!(m.changes_notes());
        assert_eq!(
            m.summary(),
            "Boost, Drunk, Tipsy, Mini 35%, R.Vanish, Soft Shuffle, BMRize, Reverse, Space"
        );
        assert!(toml::from_str::<Modifiers>("bogus = 1").is_err());
        // Music rate is never written to a preset.
        let r = Modifiers {
            music_rate: 1.5,
            ..Modifiers::default()
        };
        assert!(!toml::to_string(&r).unwrap().contains("music_rate"));
    }

    #[test]
    fn parse_menu_and_file_names() {
        assert_eq!(Turn::parse("Super Shuffle"), Some(Turn::SuperShuffle));
        assert_eq!(Turn::parse("super-shuffle"), Some(Turn::SuperShuffle));
        assert_eq!(
            Appearance::parse("R.Vanish"),
            Some(Appearance::RandomVanish)
        );
        assert_eq!(Remove::parse("nojumps"), Some(Remove::NoJumps));
        assert_eq!(Effect::parse("wobble"), None);
    }

    #[test]
    fn parse_lists() {
        let m = Modifiers::parse_list("Boost, drunk, reverse, Mirror, mini=35, lane_dim 20, holds to rolls, no-jumps, rate 1.5x").unwrap();
        assert_eq!(m.accel, Accel::Boost);
        assert!(m.has(Effect::Drunk));
        assert_eq!(m.scroll, Scroll::Reverse);
        assert_eq!(m.turn, Turn::Mirror);
        assert_eq!((m.mini, m.lane_dim), (35, 20));
        assert!(m.holds_to_rolls && m.remove.contains(&Remove::NoJumps));
        assert_eq!(m.music_rate, 1.5);
        assert!(Modifiers::parse_list("wobble").is_err());
        assert!(Modifiers::parse_list("mini=500").is_err());
        assert!(Modifiers::parse_list("").unwrap().is_default());
    }

    #[test]
    fn validate_ranges() {
        let mut m = Modifiers {
            mini: 150,
            ..Modifiers::default()
        };
        assert!(m.validate().unwrap_err().contains("mini"));
        m.mini = -25;
        m.lane_dim = 96;
        assert!(m.validate().unwrap_err().contains("lane_dim"));
        m.lane_dim = 80;
        assert!(m.validate().is_ok());
    }

    #[test]
    fn shuffles_save_no_score_turns_do() {
        let mut m = Modifiers::default();
        assert!(!m.changes_difficulty());
        for t in [Turn::Mirror, Turn::Left, Turn::Right] {
            m.turn = t;
            assert!(!m.changes_difficulty(), "{t:?}");
        }
        for t in [Turn::Shuffle, Turn::SoftShuffle, Turn::SuperShuffle] {
            m.turn = t;
            assert!(m.changes_difficulty(), "{t:?}");
        }
    }
}
