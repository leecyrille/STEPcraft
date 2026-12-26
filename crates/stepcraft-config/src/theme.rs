//! `[theme]` in `settings.toml`: every major theme colour and the player
//! marker colours, as `"#RRGGBB"` hex strings. The defaults are the stock
//! StepStream look (ink, white and the logo's pink).
//!
//! Each colour is a settable path, e.g. `settings.theme.colors.accent` or
//! `settings.theme.players.p2`, listed by [`crate::ConfigStore::list`] with a
//! description and validated as a colour.

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::catalog::{d, Desc, ValueKind};

/// An opaque sRGB colour, written `"#RRGGBB"` (also reads `"#RGB"` and
/// either form without the `#`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u32);

impl Rgb {
    /// The colour as `[r, g, b]` bytes.
    pub fn bytes(self) -> [u8; 3] {
        [(self.0 >> 16) as u8, (self.0 >> 8) as u8, self.0 as u8]
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:06X}", self.0 & 0xFF_FFFF)
    }
}

impl FromStr for Rgb {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("{s:?} is not a colour: use \"#RRGGBB\" hex, e.g. \"#EC008C\"");
        let t = s.trim();
        let t = t.strip_prefix('#').unwrap_or(t);
        if !t.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let v = u32::from_str_radix(t, 16).map_err(|_| bad())?;
        match t.len() {
            6 => Ok(Rgb(v)),
            3 => {
                let (r, g, b) = ((v >> 8) & 0xF, (v >> 4) & 0xF, v & 0xF);
                Ok(Rgb(((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11)))
            }
            _ => Err(bad()),
        }
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for Rgb {
    fn schema_name() -> String {
        "Rgb".into()
    }

    fn json_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
        let mut s = schemars::schema::SchemaObject {
            instance_type: Some(schemars::schema::InstanceType::String.into()),
            ..Default::default()
        };
        s.string().pattern = Some("^#?([0-9a-fA-F]{6}|[0-9a-fA-F]{3})$".into());
        s.metadata().description = Some("Hex colour \"#RRGGBB\", e.g. \"#EC008C\"".into());
        s.into()
    }
}

/// `[theme]`: theme colours and player colours, plus drop-in judgment
/// graphics and fonts (see [`crate::assets`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeSettings {
    pub colors: ThemeColors,
    pub players: PlayerColors,
    /// Judgment graphic: the name of a sheet in `<config>/Judgments`
    /// (`Love 2x6.png` → "Love"); none = StepStream's text judgments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judgment: Option<String>,
    /// Fonts from `<config>/Fonts`.
    pub fonts: ThemeFonts,
}

/// `[theme.fonts]`: font files in `<config>/Fonts` (none = the stock font).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeFonts {
    /// Titles, names, labels and grades: the bold weights (stock: Inter
    /// Bold / ExtraBold / Black).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// Running text, hints, artists (stock: Inter Regular / Medium / SemiBold).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Display face: speed mods and judgment text (stock: Titan One).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub numbers: Option<String>,
}

/// Declares [`ThemeColors`] (one `Rgb` per name with its default), its key
/// table and the catalog entries, from a single list.
macro_rules! theme_colors {
    ($( $field:ident = $default:literal : $desc:literal; )*) => {
        /// The theme palette (`settings.theme.colors.*`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        #[serde(default, deny_unknown_fields)]
        pub struct ThemeColors {
            $( #[doc = $desc] pub $field: Rgb, )*
        }

        impl Default for ThemeColors {
            fn default() -> Self {
                ThemeColors { $( $field: Rgb($default), )* }
            }
        }

        impl ThemeColors {
            /// Every colour: (key, default, description), in display order.
            pub const KEYS: &'static [(&'static str, u32, &'static str)] =
                &[ $( (stringify!($field), $default, $desc), )* ];

            /// A colour by key.
            pub fn get(&self, key: &str) -> Option<Rgb> {
                match key {
                    $( stringify!($field) => Some(self.$field), )*
                    _ => None,
                }
            }
        }

        /// Catalog entries, relative to `settings.`.
        pub(crate) const THEME_DESCS: &[Desc] = &[
            $( d(concat!("theme.colors.", stringify!($field)), color_k, $desc), )*
            d("theme.players.p1", color_k, "Player 1 colour: launcher picks, wheel chart tags, receptors and HUD (default pink)."),
            d("theme.players.p2", color_k, "Player 2 colour (default cyan)."),
            d("theme.players.p3", color_k, "Player 3 colour (default lime)."),
            d("theme.players.p4", color_k, "Player 4 colour (default amber)."),
        ];
    };
}

fn color_k() -> ValueKind {
    ValueKind::Color
}

theme_colors! {
    background = 0x07070B: "Song wheel, results, settings and gameplay background (the logo's ink).";
    menu_background = 0x0E0E12: "Launcher and settings background.";
    panel = 0x18181E: "Panels and unselected tiles.";
    panel_raised = 0x26262F: "Raised / focused panels.";
    card = 0x16161B: "Cards: preset rows, dialogs, wheel rows without a banner.";
    card_selected = 0x1F1E26: "Selected or hovered card.";
    field = 0x1B1A20: "Form field background.";
    field_button = 0x26252D: "Small buttons inside fields.";
    line = 0x34343E: "Thin rules and empty slots.";
    border = 0x2A2A32: "Card borders and the empty difficulty track.";
    border_strong = 0x34343E: "Field borders.";
    keycap = 0x3A3A44: "Key-cap outlines and hover borders.";
    chip = 0x3A3946: "In-range difficulty chips.";
    text = 0xFFFFFF: "Main text.";
    text_dim = 0x9A9AAA: "Dim text on the wheel and in songs.";
    muted = 0xA9A9B6: "Secondary text.";
    label = 0xC9C9D3: "Field labels.";
    faint = 0x6E6E7C: "Faint labels (HARDER / EASIER rail).";
    accent = 0xEC008C: "Accent: selection, focus and highlights (the logo's pink).";
    selection = 0x2A1023: "Fill of the selected mode tile and pressed buttons.";
    accent2 = 0x3CC8FF: "Secondary accent (cyan).";
    highlight = 0xFFC83C: "Numbers that need to pop (nominal difficulty).";
    highlight_mid = 0x9B5CFF: "Middle of the selection ring gradient (accent, then this, then highlight_end) and the grade gradient.";
    highlight_end = 0x3FD4E8: "End of the selection ring gradient: the selected song row, best results panel, NEW BEST / RECORD tags.";
    outline = 0x9EA3D8: "Row outline: thin lavender ring round wheel rows, results panels and settings cards (fades darker to the left).";
    row = 0x000000: "Song wheel rows, results and settings panels (drawn at 80% opacity over the visualizer).";
    tile = 0x121217: "Mode tiles, wheel chart rows and pills.";
    tile_active = 0x1C1B24: "A wheel chart row a player has picked.";
    border_active = 0x4A4A56: "Border of picked chart rows and the Cancel button.";
    backdrop_line = 0x3B1D63: "Visualizer stand-in lines behind the wheel and results (purple).";
    backdrop_line2 = 0x1B2F5E: "Visualizer stand-in lines (blue).";
    judgment_marvelous = 0xFFFFFF: "Marvelous judgment text.";
    judgment_perfect = 0xFFD23F: "Perfect judgment text.";
    judgment_great = 0x4CC765: "Great judgment text.";
    judgment_good = 0x3FA9FF: "Good judgment text.";
    judgment_boo = 0xC21FB0: "Boo judgment text.";
    judgment_miss = 0xEF4B3A: "Miss judgment text (also FAILED).";
    hold_ok = 0x8CFF8C: "Hold / roll OK text and flash.";
    hold_ng = 0xFF6A6A: "Hold / roll NG text.";
    life_normal = 0x4AD8FF: "Life bar fill.";
    life_hot = 0xFFF27A: "Life bar fill when full.";
    life_danger = 0xFF4A4A: "Life bar fill when nearly empty.";
    life_failed = 0x555555: "Life bar fill after failing.";
    grade_aaaa = 0xA8F0FF: "AAAA grade.";
    grade_aaa = 0xFFE45A: "AAA grade.";
    grade_aa = 0xFFD070: "AA grade.";
    grade_a = 0x6CF078: "A grade.";
    grade_b = 0x5AA8FF: "B grade.";
    grade_c = 0xC88CFF: "C grade.";
    grade_d = 0xB0B0B0: "D grade.";
    grade_f = 0xFF4A4A: "F grade.";
    difficulty_beginner = 0x6CE0FF: "Beginner charts.";
    difficulty_easy = 0x5BE36A: "Easy charts.";
    difficulty_medium = 0xFFE04A: "Medium charts.";
    difficulty_hard = 0xFF5A5A: "Hard charts.";
    difficulty_challenge = 0xC77DFF: "Challenge charts.";
    difficulty_edit = 0xB0B0B0: "Edit charts.";
}

/// Player marker colours (`settings.theme.players.p1`..`p4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerColors {
    /// Player 1 (pink).
    pub p1: Rgb,
    /// Player 2 (cyan).
    pub p2: Rgb,
    /// Player 3 (lime).
    pub p3: Rgb,
    /// Player 4 (amber).
    pub p4: Rgb,
}

impl PlayerColors {
    /// P1-P4 in order.
    pub fn all(&self) -> [Rgb; 4] {
        [self.p1, self.p2, self.p3, self.p4]
    }

    /// Settings saved with the stock colours from before December 2026 (pink,
    /// blue, green, amber) get today's. Colours somebody picked stay.
    /// Returns whether anything changed.
    pub fn update_old_stock(&mut self) -> bool {
        // Player 4 was yellow in the first builds, then amber.
        let stock = [0xFFD21A, 0xFFB21A]
            .into_iter()
            .any(|p4| self.all() == [0xEC008C, 0x3FA9FF, 0x2ED18A, p4].map(Rgb));
        if stock {
            *self = PlayerColors::default();
        }
        stock
    }
}

impl Default for PlayerColors {
    fn default() -> Self {
        PlayerColors {
            p1: Rgb(0xEC008C),
            p2: Rgb(0x3BC6F3),
            p3: Rgb(0xA6E64A),
            p4: Rgb(0xFFB547),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parse_and_print() {
        assert_eq!("#EC008C".parse(), Ok(Rgb(0xEC008C)));
        assert_eq!("ec008c".parse(), Ok(Rgb(0xEC008C)));
        assert_eq!("#f0a".parse(), Ok(Rgb(0xFF00AA)));
        assert!("#12345".parse::<Rgb>().is_err());
        assert!("pink".parse::<Rgb>().is_err());
        assert!("#+12345".parse::<Rgb>().is_err());
        assert_eq!(Rgb(0x0A0B0C).to_string(), "#0A0B0C");
    }

    #[test]
    fn defaults_round_trip_and_keys_match() {
        let t = ThemeSettings::default();
        let text = toml::to_string(&t).unwrap();
        assert!(text.contains("accent = \"#EC008C\""), "{text}");
        let back: ThemeSettings = toml::from_str(&text).unwrap();
        assert_eq!(t, back);
        for (k, v, _) in ThemeColors::KEYS {
            assert_eq!(t.colors.get(k), Some(Rgb(*v)));
        }
        assert_eq!(
            THEME_DESCS.len(),
            ThemeColors::KEYS.len() + 4,
            "every colour has a catalog entry"
        );
        let partial: ThemeSettings = toml::from_str("[colors]\naccent = \"#00FF00\"\n").unwrap();
        assert_eq!(partial.colors.accent, Rgb(0x00FF00));
        assert_eq!(partial.colors.text, ThemeColors::default().text);
        assert!(toml::from_str::<ThemeSettings>("[colors]\nbogus = \"#000\"\n").is_err());
        assert!(toml::from_str::<ThemeSettings>("[colors]\ntext = \"white\"\n").is_err());
    }
}
