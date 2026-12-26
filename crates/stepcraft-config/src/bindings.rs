//! Serializable input binding data. Shared by `stepcraft-input` (which resolves
//! live events against it) and the config API / MCP (which edit it).
//!
//! Devices are identified by stable keys, never by OS joystick index or path,
//! so bindings stay put across reboots, replugs and platforms.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How XInput and DirectInput / keyboard bindings coexist. Shown in
/// Settings > Controls and written as the header of `bindings.toml`.
pub const XINPUT_NOTE: &str = "NOTE: XInput controllers are matched by slot and ignore DirectInput dance pads and keyboard mappings, and the other way round. Plugging in XInput controllers or arcade encoders never displaces a dance pad mapped by DirectInput (VID/PID) or keyboard. Don't put dance pads in XInput mode.";

/// The comment block at the top of a saved `bindings.toml`.
pub fn file_header() -> String {
    let mut out = String::from("# StepStream input bindings.\n#\n");
    let mut line = String::from("#");
    for word in XINPUT_NOTE.split(' ') {
        if line.len() + 1 + word.len() > 78 {
            out.push_str(&line);
            out.push('\n');
            line = String::from("#");
        }
        line.push(' ');
        line.push_str(word);
    }
    out.push_str(&line);
    out.push_str("\n\n");
    out
}

/// The actions a player can perform. Menu and game actions share this set;
/// whether a binding is for menus or gameplay is decided by [`BindingLayer`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Left,
    Down,
    Up,
    Right,
    Start,
    Back,
    /// Song wheel only: previous group (XInput LB by default).
    PrevGroup,
    /// Song wheel only: next group (XInput RB by default).
    NextGroup,
    /// Song wheel only: jump to a random song (gamepad R3 by default).
    Random,
    /// Song wheel only: show all songs / back to the difficulty range filter
    /// (keyboard Tab and XInput L3 by default).
    ToggleFilter,
    /// Song wheel only: shift the difficulty range (min, nominal, max) down
    /// by one (keyboard Page Down and XInput LT by default).
    RangeDown,
    /// Song wheel only: shift the difficulty range up by one (keyboard
    /// Page Up and XInput RT by default).
    RangeUp,
    /// Song wheel only: search songs by title, artist or pack (keyboard /
    /// by default; the search box takes typing until Enter or Esc).
    Search,
    /// Song wheel and results: add the song to the favorites or take it out
    /// (keyboard F by default).
    Favorite,
}

impl Action {
    pub const ARROWS: [Action; 4] = [Action::Left, Action::Down, Action::Up, Action::Right];
}

/// Menu bindings fall back to game bindings for any action with no menu binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BindingLayer {
    Game,
    Menu,
}

/// A stable device identity.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeviceKey {
    /// The system keyboard (all keyboards are treated as one).
    Keyboard,
    /// A DirectInput / raw HID device locked by USB VID and PID. `instance`
    /// (serial number or USB port path) separates two identical devices.
    Hid {
        vid: u16,
        pid: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instance: Option<String>,
    },
    /// An XInput controller by slot (0-3): the player it is assigned (slot 0
    /// = P1), not the Windows user index. XInput controllers are matched by
    /// slot and ignore DirectInput dance pads and keyboard mappings, and the
    /// other way round. Plugging in XInput controllers or arcade encoders
    /// never displaces a dance pad mapped by DirectInput (VID/PID) or
    /// keyboard. Don't put dance pads in XInput mode.
    XInput { slot: u8 },
}

/// A control on a device.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", content = "id", rename_all = "snake_case")]
pub enum Control {
    /// Keyboard key by a platform-neutral name, e.g. "Left", "W", "Return", "Escape"
    /// (SDL keycode names).
    Key(String),
    /// HID button number, 1-based as Windows' game controller panel shows it.
    Button(u16),
    /// Standard gamepad button for XInput devices.
    Pad(PadButton),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PadButton {
    DpadLeft,
    DpadDown,
    DpadUp,
    DpadRight,
    /// X on Xbox layout.
    West,
    /// A on Xbox layout.
    South,
    /// B on Xbox layout.
    East,
    /// Y on Xbox layout.
    North,
    /// Menu / Start.
    Start,
    /// View / Back.
    Back,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    LeftStick,
    RightStick,
    Guide,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Binding {
    pub device: DeviceKey,
    pub control: Control,
}

/// How many people play and on which charts. See "Play modes" in docs/SPEC.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlayMode {
    /// One player on dance-single; any bound device of any mapping slot drives P1.
    #[default]
    Solo,
    /// One player on dance-double: mapping slot 1 = left pad, slot 2 = right pad.
    Doubles,
    TwoPlayer,
    ThreePlayer,
    FourPlayer,
    /// Two players on dance-double: player 1 = slots 1+2, player 2 = slots 3+4.
    TwoPlayerDouble,
}

impl PlayMode {
    /// Every mode, in main-menu launcher order: SOLO, DOUBLES, 2P, 3P, 4P, 2P DOUBLE.
    pub const ALL: [PlayMode; 6] = [
        PlayMode::Solo,
        PlayMode::Doubles,
        PlayMode::TwoPlayer,
        PlayMode::ThreePlayer,
        PlayMode::FourPlayer,
        PlayMode::TwoPlayerDouble,
    ];

    /// The name used in TOML/JSON, e.g. `"two_player_double"`.
    pub fn key(self) -> &'static str {
        match self {
            PlayMode::Solo => "solo",
            PlayMode::Doubles => "doubles",
            PlayMode::TwoPlayer => "two_player",
            PlayMode::ThreePlayer => "three_player",
            PlayMode::FourPlayer => "four_player",
            PlayMode::TwoPlayerDouble => "two_player_double",
        }
    }

    /// Parse either the serialized key (`"two_player"`) or the launcher label
    /// (`"2P"`), case-insensitively.
    pub fn parse(s: &str) -> Option<PlayMode> {
        let t = s.trim();
        PlayMode::ALL
            .into_iter()
            .find(|m| m.key().eq_ignore_ascii_case(t) || m.label().eq_ignore_ascii_case(t))
    }

    /// Number of people playing.
    pub fn players(self) -> u8 {
        match self {
            PlayMode::Solo | PlayMode::Doubles => 1,
            PlayMode::TwoPlayer | PlayMode::TwoPlayerDouble => 2,
            PlayMode::ThreePlayer => 3,
            PlayMode::FourPlayer => 4,
        }
    }

    /// True when charts are dance-double (8 panels).
    pub fn is_double(self) -> bool {
        matches!(self, PlayMode::Doubles | PlayMode::TwoPlayerDouble)
    }

    /// For a binding in mapping slot `slot` (1-4): which player it drives and,
    /// for doubles, which pad side (0 = left, 1 = right). `None` if the slot is
    /// unused in this mode. In Solo every slot drives player 1 on side 0.
    pub fn route(self, slot: u8) -> Option<(u8, u8)> {
        match self {
            PlayMode::Solo => Some((1, 0)),
            PlayMode::Doubles => match slot {
                1 => Some((1, 0)),
                2 => Some((1, 1)),
                _ => None,
            },
            PlayMode::TwoPlayerDouble => match slot {
                1..=4 => Some((slot.div_ceil(2), (slot + 1) % 2)),
                _ => None,
            },
            m => (slot >= 1 && slot <= m.players()).then_some((slot, 0)),
        }
    }

    /// Label for the main-menu launcher.
    pub fn label(self) -> &'static str {
        match self {
            PlayMode::Solo => "SOLO",
            PlayMode::Doubles => "DOUBLES",
            PlayMode::TwoPlayer => "2P",
            PlayMode::ThreePlayer => "3P",
            PlayMode::FourPlayer => "4P",
            PlayMode::TwoPlayerDouble => "2P DOUBLE",
        }
    }
}

/// One binding in a mapping slot. `player` is the mapping slot P1-P4 (1-based);
/// [`PlayMode::route`] turns a slot into an actual player and pad side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PlayerBinding {
    pub player: u8,
    pub layer: BindingLayer,
    pub action: Action,
    pub binding: Binding,
}

/// The full binding table. Unlimited bindings per (player, layer, action).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BindingTable {
    #[serde(default)]
    pub bindings: Vec<PlayerBinding>,
}

impl BindingTable {
    /// Bindings for an action, applying the menu-falls-back-to-game rule.
    pub fn for_action(&self, player: u8, layer: BindingLayer, action: Action) -> Vec<&Binding> {
        let pick = |l: BindingLayer| -> Vec<&Binding> {
            self.bindings
                .iter()
                .filter(|b| b.player == player && b.layer == l && b.action == action)
                .map(|b| &b.binding)
                .collect()
        };
        let found = pick(layer);
        if found.is_empty() && layer == BindingLayer::Menu {
            pick(BindingLayer::Game)
        } else {
            found
        }
    }

    /// Adds the default bindings of `action` if the table has none for it in
    /// any slot (tables saved before the action existed). Returns true if
    /// anything was added.
    /// Tables saved before the range-shift actions existed: the XInput
    /// triggers move from group change (their old default, kept on the
    /// shoulders) to range down / up, and the keyboard gets Page Down / Up.
    /// Returns true if anything changed.
    pub fn migrate_range_actions(&mut self) -> bool {
        if self
            .bindings
            .iter()
            .any(|b| matches!(b.action, Action::RangeDown | Action::RangeUp))
        {
            return false;
        }
        self.bindings.retain(|b| {
            !matches!(
                (b.action, &b.binding.device, &b.binding.control),
                (
                    Action::PrevGroup,
                    DeviceKey::XInput { .. },
                    Control::Pad(PadButton::LeftTrigger)
                ) | (
                    Action::NextGroup,
                    DeviceKey::XInput { .. },
                    Control::Pad(PadButton::RightTrigger)
                )
            )
        });
        let down = self.add_missing_defaults(Action::RangeDown);
        let up = self.add_missing_defaults(Action::RangeUp);
        down || up
    }

    pub fn add_missing_defaults(&mut self, action: Action) -> bool {
        if self.bindings.iter().any(|b| b.action == action) {
            return false;
        }
        let defaults = BindingTable::defaults();
        let mut added = false;
        for b in defaults.bindings.into_iter().filter(|b| b.action == action) {
            self.bindings.push(b);
            added = true;
        }
        added
    }

    pub fn add(&mut self, player: u8, layer: BindingLayer, action: Action, binding: Binding) {
        let pb = PlayerBinding {
            player,
            layer,
            action,
            binding,
        };
        if !self.bindings.contains(&pb) {
            self.bindings.push(pb);
        }
    }

    /// Defaults from the spec: P1 keyboard arrows + WASD, Enter = Start, Esc = Back,
    /// Tab = show all songs, F = favorite; XInput slot N drives player N+1 with D-pad + X/A/B/Y,
    /// Start, Back, shoulders, R3 (random), L3 (show all songs);
    /// the L-TEK EX PRO 2 (03EB:8041) drives P1.
    pub fn defaults() -> Self {
        use Action::*;
        let mut t = BindingTable::default();
        let key = |k: &str| Binding {
            device: DeviceKey::Keyboard,
            control: Control::Key(k.into()),
        };
        for (a, keys) in [
            (Left, ["Left", "A"]),
            (Down, ["Down", "S"]),
            (Up, ["Up", "W"]),
            (Right, ["Right", "D"]),
        ] {
            for k in keys {
                t.add(1, BindingLayer::Game, a, key(k));
            }
        }
        t.add(1, BindingLayer::Game, Start, key("Return"));
        t.add(1, BindingLayer::Game, Back, key("Escape"));
        t.add(1, BindingLayer::Game, ToggleFilter, key("Tab"));
        t.add(1, BindingLayer::Game, RangeDown, key("PageDown"));
        t.add(1, BindingLayer::Game, RangeUp, key("PageUp"));
        t.add(1, BindingLayer::Game, Search, key("/"));
        t.add(1, BindingLayer::Game, Favorite, key("F"));

        for slot in 0..4u8 {
            let pad = |b: PadButton| Binding {
                device: DeviceKey::XInput { slot },
                control: Control::Pad(b),
            };
            let p = slot + 1;
            use PadButton as P;
            for (a, btns) in [
                (Left, vec![P::DpadLeft, P::West]),
                (Down, vec![P::DpadDown, P::South]),
                (Up, vec![P::DpadUp, P::North]),
                (Right, vec![P::DpadRight, P::East]),
                (Start, vec![P::Start]),
                (Back, vec![P::Back]),
                (PrevGroup, vec![P::LeftShoulder]),
                (NextGroup, vec![P::RightShoulder]),
                (Random, vec![P::RightStick]),
                (ToggleFilter, vec![P::LeftStick]),
                (RangeDown, vec![P::LeftTrigger]),
                (RangeUp, vec![P::RightTrigger]),
            ] {
                for b in btns {
                    t.add(p, BindingLayer::Game, a, pad(b));
                }
            }
        }

        let ltek = |n: u16| Binding {
            device: DeviceKey::Hid {
                vid: 0x03EB,
                pid: 0x8041,
                instance: None,
            },
            control: Control::Button(n),
        };
        for (a, n) in [
            (Left, 1),
            (Right, 2),
            (Up, 3),
            (Down, 4),
            (Back, 11),
            (Start, 12),
        ] {
            t.add(1, BindingLayer::Game, a, ltek(n));
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_falls_back_to_game() {
        let t = BindingTable::defaults();
        assert_eq!(
            t.for_action(1, BindingLayer::Menu, Action::Start),
            t.for_action(1, BindingLayer::Game, Action::Start)
        );
        assert!(!t.for_action(1, BindingLayer::Menu, Action::Left).is_empty());
    }

    #[test]
    fn file_header_is_a_toml_comment_with_the_xinput_note() {
        let h = file_header();
        assert!(h.lines().all(|l| l.is_empty() || l.starts_with('#')));
        assert!(h.lines().all(|l| l.len() <= 80));
        let joined: String = h
            .lines()
            .skip(2)
            .map(|l| l.trim_start_matches('#').trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(joined.trim(), XINPUT_NOTE);
        let text = h + &toml::to_string_pretty(&BindingTable::defaults()).unwrap();
        let back: BindingTable = toml::from_str(&text).unwrap();
        assert_eq!(back, BindingTable::defaults());
    }

    #[test]
    fn range_actions_take_the_triggers_from_group_change() {
        let d = BindingTable::defaults();
        let pad = |b: PadButton| Binding {
            device: DeviceKey::XInput { slot: 0 },
            control: Control::Pad(b),
        };
        let has = |t: &BindingTable, a: Action, b: &Binding| {
            t.bindings
                .iter()
                .any(|pb| pb.player == 1 && pb.action == a && pb.binding == *b)
        };
        assert!(has(&d, Action::RangeDown, &pad(PadButton::LeftTrigger)));
        assert!(has(&d, Action::RangeUp, &pad(PadButton::RightTrigger)));
        assert!(!has(&d, Action::PrevGroup, &pad(PadButton::LeftTrigger)));
        assert!(has(&d, Action::PrevGroup, &pad(PadButton::LeftShoulder)));
        // An old table: triggers on group change, no range actions.
        let mut old = d.clone();
        old.bindings
            .retain(|b| !matches!(b.action, Action::RangeDown | Action::RangeUp));
        old.add(
            1,
            BindingLayer::Game,
            Action::PrevGroup,
            pad(PadButton::LeftTrigger),
        );
        old.add(
            1,
            BindingLayer::Game,
            Action::NextGroup,
            pad(PadButton::RightTrigger),
        );
        assert!(old.migrate_range_actions());
        assert!(!has(&old, Action::PrevGroup, &pad(PadButton::LeftTrigger)));
        assert!(!has(&old, Action::NextGroup, &pad(PadButton::RightTrigger)));
        assert!(has(&old, Action::RangeDown, &pad(PadButton::LeftTrigger)));
        let kb = Binding {
            device: DeviceKey::Keyboard,
            control: Control::Key("PageUp".into()),
        };
        assert!(has(&old, Action::RangeUp, &kb));
        // Only once: a user who later rebinds keeps their choice.
        assert!(!old.migrate_range_actions());
    }

    #[test]
    fn toggle_filter_defaults_and_migration() {
        let t = BindingTable::defaults();
        let tf = |t: &BindingTable, p| {
            t.for_action(p, BindingLayer::Game, Action::ToggleFilter)
                .len()
        };
        assert_eq!(tf(&t, 1), 2); // Tab + XInput slot 0 L3
        assert_eq!(tf(&t, 4), 1);
        let mut old = t.clone();
        old.bindings.retain(|b| b.action != Action::ToggleFilter);
        assert!(old.add_missing_defaults(Action::ToggleFilter));
        assert_eq!(tf(&old, 1), 2);
        assert!(!old.add_missing_defaults(Action::ToggleFilter));
    }

    #[test]
    fn play_mode_routes() {
        assert_eq!(PlayMode::Solo.route(3), Some((1, 0)));
        assert_eq!(PlayMode::Doubles.route(2), Some((1, 1)));
        assert_eq!(PlayMode::Doubles.route(3), None);
        assert_eq!(PlayMode::TwoPlayerDouble.route(1), Some((1, 0)));
        assert_eq!(PlayMode::TwoPlayerDouble.route(2), Some((1, 1)));
        assert_eq!(PlayMode::TwoPlayerDouble.route(3), Some((2, 0)));
        assert_eq!(PlayMode::TwoPlayerDouble.route(4), Some((2, 1)));
        assert_eq!(PlayMode::ThreePlayer.route(4), None);
    }

    #[test]
    fn play_mode_keys_match_serde() {
        for m in PlayMode::ALL {
            assert_eq!(serde_json::to_value(m).unwrap(), m.key());
            assert_eq!(PlayMode::parse(m.label()), Some(m));
            assert_eq!(PlayMode::parse(m.key()), Some(m));
        }
        assert_eq!(
            PlayMode::parse("2p double"),
            Some(PlayMode::TwoPlayerDouble)
        );
        assert_eq!(PlayMode::parse("5P"), None);
    }

    #[test]
    fn toml_round_trip() {
        let t = BindingTable::defaults();
        let s = toml::to_string(&t).unwrap();
        let back: BindingTable = toml::from_str(&s).unwrap();
        assert_eq!(t, back);
    }
}
