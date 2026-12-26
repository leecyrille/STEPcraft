//! Descriptions of every settable config path: type, allowed values, help text.
//! Used by [`crate::ConfigStore::list`] and to validate [`crate::ConfigStore::set`].

use crate::launchers::FailSetting;
use serde::Serialize;
use serde_json::Value;

/// The type and allowed values of a settable path.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ValueKind {
    Bool,
    /// Whole number in `min..=max`.
    Integer {
        min: i64,
        max: i64,
    },
    /// Number in `min..=max`; `null` allowed (meaning "use the default") if `nullable`.
    Number {
        min: f64,
        max: f64,
        nullable: bool,
    },
    /// One of a fixed list of values.
    Choice {
        values: Vec<Value>,
    },
    /// Free text, optionally in a described `format`; `null` allowed if `nullable`.
    Text {
        #[serde(skip_serializing_if = "Option::is_none")]
        format: Option<&'static str>,
        nullable: bool,
    },
    /// A list of strings.
    TextList,
    /// A list of distinct values, each one of `values`.
    ChoiceList {
        values: Vec<Value>,
    },
    /// A list of objects shaped as described in `format` (checked in full
    /// when the value is stored).
    ObjectList {
        format: &'static str,
    },
    /// A colour as hex text, `"#RRGGBB"` (also `"#RGB"`, `#` optional).
    Color,
}

impl ValueKind {
    /// Check `v` against this kind. Returns a human-readable reason on failure.
    pub fn check(&self, v: &Value) -> Result<(), String> {
        match self {
            ValueKind::Bool => v
                .is_boolean()
                .then_some(())
                .ok_or_else(|| format!("expected true/false, got {v}")),
            ValueKind::Integer { min, max } => {
                let n = v
                    .as_i64()
                    .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
                    .ok_or_else(|| format!("expected a whole number, got {v}"))?;
                (min..=max)
                    .contains(&&n)
                    .then_some(())
                    .ok_or_else(|| format!("must be {min}..={max}, got {n}"))
            }
            ValueKind::Number { min, max, nullable } => {
                if v.is_null() && *nullable {
                    return Ok(());
                }
                let n = v
                    .as_f64()
                    .ok_or_else(|| format!("expected a number, got {v}"))?;
                (*min..=*max)
                    .contains(&n)
                    .then_some(())
                    .ok_or_else(|| format!("must be {min}..={max}, got {n}"))
            }
            ValueKind::Choice { values } => values
                .iter()
                .any(|a| a == v || (a.as_f64().is_some() && a.as_f64() == v.as_f64()))
                .then_some(())
                .ok_or_else(|| format!("must be one of {}, got {v}", Value::Array(values.clone()))),
            ValueKind::Text { nullable, .. } => (v.is_string() || (v.is_null() && *nullable))
                .then_some(())
                .ok_or_else(|| format!("expected text, got {v}")),
            ValueKind::TextList => v
                .as_array()
                .filter(|a| a.iter().all(Value::is_string))
                .map(|_| ())
                .ok_or_else(|| format!("expected a list of strings, got {v}")),
            ValueKind::ObjectList { .. } => v
                .as_array()
                .filter(|a| a.iter().all(Value::is_object))
                .map(|_| ())
                .ok_or_else(|| format!("expected a list of objects, got {v}")),
            ValueKind::Color => v
                .as_str()
                .ok_or_else(|| format!("expected a \"#RRGGBB\" colour, got {v}"))?
                .parse::<crate::theme::Rgb>()
                .map(|_| ()),
            ValueKind::ChoiceList { values } => {
                let items = v
                    .as_array()
                    .ok_or_else(|| format!("expected a list, got {v}"))?;
                for (i, item) in items.iter().enumerate() {
                    if !values.contains(item) {
                        return Err(format!(
                            "each item must be one of {}, got {item}",
                            Value::Array(values.clone())
                        ));
                    }
                    if items[..i].contains(item) {
                        return Err(format!("{item} is listed twice"));
                    }
                }
                Ok(())
            }
        }
    }
}

/// One settable path, as returned by [`crate::ConfigStore::list`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingInfo {
    /// Full path for `get`/`set`, e.g. `settings.audio.global_offset_ms`.
    pub path: String,
    #[serde(flatten)]
    pub kind: ValueKind,
    /// Current value.
    pub value: Value,
    pub description: String,
    /// True if stored per platform (not overwritten by bundle import).
    pub per_machine: bool,
}

/// A static descriptor: path relative to its file root.
pub(crate) struct Desc {
    pub rel: &'static str,
    pub kind: fn() -> ValueKind,
    pub description: &'static str,
}

pub(crate) const fn d(
    rel: &'static str,
    kind: fn() -> ValueKind,
    description: &'static str,
) -> Desc {
    Desc {
        rel,
        kind,
        description,
    }
}

fn bool_k() -> ValueKind {
    ValueKind::Bool
}
fn judge_k() -> ValueKind {
    ValueKind::Number {
        min: 0.5,
        max: 1000.0,
        nullable: true,
    }
}
fn list_n_k() -> ValueKind {
    ValueKind::Integer { min: 1, max: 500 }
}
fn mode_values() -> Vec<Value> {
    crate::bindings::PlayMode::ALL
        .into_iter()
        .map(|m| Value::from(m.key()))
        .collect()
}
fn mode_k() -> ValueKind {
    ValueKind::Choice {
        values: mode_values(),
    }
}
fn skin_k() -> ValueKind {
    ValueKind::Text {
        format: Some("a note skin name, see noteskins_list"),
        nullable: false,
    }
}
fn skin_opt_k() -> ValueKind {
    ValueKind::Text {
        format: Some("a note skin name, see noteskins_list"),
        nullable: true,
    }
}
fn font_k() -> ValueKind {
    ValueKind::Text {
        format: Some("a font file name in <config>/Fonts"),
        nullable: true,
    }
}
fn speed_k() -> ValueKind {
    ValueKind::Text {
        format: Some("xN in 0.25 steps (\"1.5X\") or CN (\"C450\")"),
        nullable: false,
    }
}
fn offset_k() -> ValueKind {
    ValueKind::Number {
        min: -1000.0,
        max: 1000.0,
        nullable: false,
    }
}

/// Settings shared by all machines, relative to `settings.`.
pub(crate) const SHARED: &[Desc] = &[
    d("video.fullscreen", bool_k, "Run fullscreen."),
    d("video.vsync", bool_k, "Wait for vertical sync."),
    d(
        "video.accuracy_position",
        || ValueKind::Choice {
            values: vec!["above".into(), "below".into(), "hidden".into()],
        },
        "Pace % (the final score the player is on course for) in game: \"above\" the arrows at the top of each player's field (default), \"below\" the arrows near the bottom, or \"hidden\".",
    ),
    d(
        "video.fast_slow",
        bool_k,
        "FAST (right, red) / SLOW (left, green) on each step, between the receptors and the judgment; further from the middle the further off the beat, ON TIME in the middle within 8 ms (default off). A profile's own fast_slow wins over this.",
    ),
    d(
        "video.fast_slow_size",
        || ValueKind::Integer { min: 40, max: 250 },
        "Size of the FAST / SLOW words, percent (default 100).",
    ),
    d(
        "video.fast_slow_height",
        || ValueKind::Integer { min: 0, max: 200 },
        "Height of the FAST / SLOW words: percent of the way from the receptors (0) to the judgment (100); more goes past it (default 50, halfway).",
    ),
    d(
        "video.fast_slow_spread",
        || ValueKind::Integer { min: 0, max: 200 },
        "How far SLOW goes left and FAST right of the middle of the field at the edge of Marvelous (and past it), percent of an arrow lane (default 100; 0 keeps them in the middle).",
    ),
    d(
        "video.song_background",
        || ValueKind::Choice {
            values: vec![
                "videos_or_visualizer".into(),
                "videos_or_images".into(),
                "visualizer_only".into(),
            ],
        },
        "Song background: \"videos_or_visualizer\" (the song's video, else the visualizer; default), \"videos_or_images\" (the video, else the background image; the visualizer only when a song has neither) or \"visualizer_only\". Low quality tier never plays video.",
    ),
    d(
        "video.visualizer",
        || ValueKind::Choice {
            values: vec!["projectm".into(), "built_in".into()],
        },
        "Visualizer on the High tier: \"projectm\" (MilkDrop presets through projectM when projectM-4.dll / libprojectM-4.so and presets are installed, else the built-in lines; default) or \"built_in\" (always the built-in lines). The Low tier always uses still images.",
    ),
    d(
        "video.visualizer_presets",
        || ValueKind::Choice {
            values: vec!["curated".into(), "all".into()],
        },
        "projectM presets to use: \"curated\" (the names listed in the presets folder's curated.txt, or without one the lighter half of the presets; default) or \"all\".",
    ),
    d(
        "video.visualizer_shuffle",
        bool_k,
        "projectM: pick the next preset at random (true, default) or go through them in name order.",
    ),
    d(
        "video.visualizer_preset_seconds",
        || ValueKind::Integer { min: 5, max: 600 },
        "projectM: seconds each preset shows before the next (default 30).",
    ),
    d(
        "video.target_fps",
        || ValueKind::Choice {
            values: vec![
                "display".into(),
                "60".into(),
                "75".into(),
                "90".into(),
                "120".into(),
                "144".into(),
            ],
        },
        "Target frame rate: \"display\" (the display's refresh rate; default) or 60, 75, 90, 120 or 144. The visualizer's automatic quality keeps its cost well inside this frame budget, and the low frame rate warning uses it.",
    ),
    d(
        "video.visualizer_resolution",
        || ValueKind::Choice {
            values: vec![
                "auto".into(),
                "2160p".into(),
                "1440p".into(),
                "1080p".into(),
                "720p".into(),
                "540p".into(),
            ],
        },
        "projectM render size: \"auto\" (the highest that fits the frame budget, up to the display's resolution, and above 1080p only once the visualizer benchmark has run; default), \"2160p\", \"1440p\", \"1080p\", \"720p\" or \"540p\". Text and the rest of the interface always draw at the display's resolution.",
    ),
    d(
        "video.visualizer_heavy",
        || ValueKind::Choice {
            values: vec!["auto".into(), "skip".into(), "keep".into()],
        },
        "Presets too heavy for this machine: \"auto\" (show a lighter version, smaller and at half rate, and skip it only if even that is too heavy; default), \"skip\" or \"keep\" (show them as they are).",
    ),
    d(
        "video.fps_warning",
        bool_k,
        "Show a small warning in the corner during a song when the frame rate drops below the target (default true).",
    ),
    d(
        "video.auto_detail",
        bool_k,
        "Lower a song's background by itself when the frame rate can't be held: first a softer visualizer, then a still picture. Notes and timing are never touched (default true).",
    ),
    d(
        "gameplay.timing",
        || ValueKind::Choice {
            values: vec!["itg".into(), "ddr".into(), "stepmania".into()],
        },
        "How exact a step must be for each judgment: \"itg\" (In The Groove, default), \"ddr\" (strictest; players' measurements, Konami publishes none) or \"stepmania\". Every play is scored under all three, so best scores switch with it. The skill rating doesn't depend on it.",
    ),
    d(
        "gameplay.judge_windows.marvelous_ms",
        judge_k,
        "Marvelous window in ms (null = the chosen timing's own).",
    ),
    d(
        "gameplay.judge_windows.perfect_ms",
        judge_k,
        "Perfect window in ms (null = the chosen timing's own).",
    ),
    d(
        "gameplay.judge_windows.great_ms",
        judge_k,
        "Great window in ms (null = the chosen timing's own).",
    ),
    d(
        "gameplay.judge_windows.good_ms",
        judge_k,
        "Good window in ms (null = the chosen timing's own).",
    ),
    d(
        "gameplay.judge_windows.boo_ms",
        judge_k,
        "Boo window in ms (null = the chosen timing's own).",
    ),
    d(
        "gameplay.judge_windows.hold_ms",
        judge_k,
        "Hold OK window in ms (null = the chosen timing's own).",
    ),
    d(
        "gameplay.judge_windows.roll_ms",
        judge_k,
        "Roll OK window in ms (null = the chosen timing's own).",
    ),
    d(
        "gameplay.most_played_n",
        list_n_k,
        "Songs in the MOST PLAYED wheel group.",
    ),
    d(
        "gameplay.recent_n",
        list_n_k,
        "Songs in the RECENTLY PLAYED wheel group.",
    ),
    d(
        "gameplay.double_tap_ms",
        || ValueKind::Integer { min: 50, max: 1000 },
        "A second Start press on a song within this many ms opens the Modifiers screen instead of starting the song (default 300).",
    ),
    d(
        "gameplay.hold_start_exit_ms",
        || ValueKind::Integer {
            min: 500,
            max: 10_000,
        },
        "Hold Start this long (ms) to exit a song (default 2000).",
    ),
    d(
        "gameplay.hold_back_exit_ms",
        || ValueKind::Integer {
            min: 500,
            max: 10_000,
        },
        "Hold Back (Esc) this long (ms) to exit a song while it plays; a tap does nothing (default 2000).",
    ),
    d(
        "gameplay.debounce_release_ms",
        || ValueKind::Integer { min: 0, max: 100 },
        "Release debounce in ms; presses are never delayed.",
    ),
    d(
        "gameplay.noteskin",
        skin_k,
        "Note skin by name (noteskins_list lists them): \"cyber\" (Cyber by LightningXCE, the default), \"flat\" (StepStream's own flat outlined arrows; \"cel\" is accepted as an old name), \"classic\" (gradient arrows), or a StepMania 5 / ITGmania / OutFox dance note skin's folder name from <config>/NoteSkins/dance or settings.library.noteskin_dirs. Player 1's, and everyone's unless noteskin_p2..p4 are set.",
    ),
    d(
        "gameplay.noteskin_p2",
        skin_opt_k,
        "Player 2's note skin (null = the same as player 1).",
    ),
    d(
        "gameplay.noteskin_p3",
        skin_opt_k,
        "Player 3's note skin (null = the same as player 1).",
    ),
    d(
        "gameplay.noteskin_p4",
        skin_opt_k,
        "Player 4's note skin (null = the same as player 1).",
    ),
    d(
        "theme.judgment",
        || ValueKind::Text {
            format: Some("a judgment sheet name from <config>/Judgments"),
            nullable: true,
        },
        "Judgment graphic: a StepMania judgment sprite sheet in <config>/Judgments (\"Love 2x6.png\" is \"Love\"; rows Marvelous, Perfect, Great, Good, Boo, Miss; 2 columns = early / late). null = StepStream's text judgments.",
    ),
    d(
        "theme.fonts.heading",
        font_k,
        "Heading font for titles, names, labels and grades (the bold weights): a .ttf / .otf file name in <config>/Fonts (null = Inter Bold / ExtraBold / Black).",
    ),
    d(
        "theme.fonts.body",
        font_k,
        "Body font for running text, hints and artists: a file name in <config>/Fonts (null = Inter Regular / Medium / SemiBold).",
    ),
    d(
        "theme.fonts.numbers",
        font_k,
        "Display font for speed mods and the judgment text: a file name in <config>/Fonts (null = Titan One).",
    ),
    d(
        "launcher.default_mode",
        mode_k,
        "Play mode the launcher starts on (solo, doubles, two_player, three_player, four_player, two_player_double; labels like \"2P\" are accepted).",
    ),
    d(
        "launcher.hidden_modes",
        || ValueKind::ChoiceList {
            values: mode_values(),
        },
        "Play modes left out of the launcher (default: none hidden). The default mode is always shown.",
    ),
    d(
        "launcher.default_preset",
        || ValueKind::Text {
            format: Some("a launcher preset name"),
            nullable: true,
        },
        "Preset the main-menu cursor starts on (null = the 1X preset).",
    ),
    d(
        "launcher.show_guest",
        bool_k,
        "Offer the Guest profile (default true): party mode for whoever walks up, with every song, C150 each time the game starts, and no scores or skill kept. It can't be edited or deleted, only hidden.",
    ),
    d(
        "launcher.kiosk_idle_seconds",
        || ValueKind::Integer { min: 0, max: 3600 },
        "Kiosk mode (`stepcraft --kiosk`, everyone plays as Guest): go back to the start after this many seconds without a press, with a countdown first (default 60; 0 = never). A song being played doesn't count.",
    ),
    d(
        "launcher.menu_style",
        || ValueKind::Choice {
            values: vec!["modern".into(), "traditional".into()],
        },
        "Menu style: \"modern\" (the preset launcher, default) or \"traditional\" (pick SOLO / DOUBLES / 2P / 3P / 4P, go straight to the song wheel, Up/Down picks the difficulty, double-tap Start on a song for modifiers that last until the game restarts).",
    ),
    d(
        "launcher.default_speed_p1",
        speed_k,
        "Traditional menu: player 1's speed mod until changed in the Modifiers screen (default 1X).",
    ),
    d(
        "launcher.default_speed_p2",
        speed_k,
        "Traditional menu: player 2's speed mod until changed in the Modifiers screen (default 1X).",
    ),
    d(
        "launcher.default_speed_p3",
        speed_k,
        "Traditional menu: player 3's speed mod until changed in the Modifiers screen (default 1X).",
    ),
    d(
        "launcher.default_speed_p4",
        speed_k,
        "Traditional menu: player 4's speed mod until changed in the Modifiers screen (default 1X).",
    ),
    d(
        "input.spin_devices",
        || ValueKind::ObjectList {
            format: "[{vid: \"046D\", pid: \"C408\", speed: 1.0, axis: \"y\"|\"x\", invert: false}]",
        },
        "Mice / trackballs (by USB VID/PID) that spin the song wheel like an arcade spinner instead of moving the pointer. speed = rows per 100 counts of motion.",
    ),
    d(
        "optimizer.video",
        || ValueKind::Choice {
            values: vec!["keep".into(), "strip".into(), "h264".into(), "av1".into()],
        },
        "Song pack optimizer default for videos: \"keep\", \"strip\" (a still image replaces each video), \"h264\" (up to 720p; plays on a Raspberry Pi 4, TV sticks and any PC; default) or \"av1\" (up to 1080p, smallest, recent PCs).",
    ),
    d(
        "optimizer.images_webp",
        bool_k,
        "Song pack optimizer default: convert PNG / JPEG / BMP images to WebP. Default true.",
    ),
    d(
        "optimizer.audio_opus",
        bool_k,
        "Song pack optimizer default: convert audio to Opus, correcting every #OFFSET so sync holds. Default true.",
    ),
    d(
        "input.devices",
        || ValueKind::ObjectList {
            format: "[{vid: \"045E\", pid: \"028E\", name: \"PactoTech\", role: \"auto\"|\"pad\"|\"encoder\"|\"gamepad\", player: 1-4}]",
        },
        "Controller player overrides. Without one: dance pads take P1, P2, ...; PactoTech encoders keep their XInput order (2000T = P1-P2, 4000T = P1-P4) and share players with pads; other gamepads take the first player no pad or encoder holds. name matches part of the device name (XInput pads of different makes share VID/PID); player pins the device (an encoder's first controller) to a player.",
    ),
    d(
        "input.raw_hid",
        bool_k,
        "Windows: read HID joysticks and dance pads through Raw Input instead of SDL (pads SDL doesn't list; two identical pads told apart by USB port; timestamps at receipt). XInput controllers and gamepads SDL maps stay with SDL. Off by default; no effect on other systems. Applies at once.",
    ),
    d(
        "input.own_thread",
        bool_k,
        "Windows: read the keyboard and controllers on threads of their own, so presses are timed when they happen instead of once a frame. On by default; turn it off if a key remapping program stops working in the game. No effect on other systems. Applies at once.",
    ),
    d(
        "update.mode",
        || ValueKind::Choice {
            values: vec!["auto".into(), "notify".into(), "off".into()],
        },
        "Updates from the StepStream releases on GitHub: \"auto\" (download in the background, checked at start and every 12 hours, and install at the next start; default), \"notify\" (only say a new version is out; Settings > Updates downloads it) or \"off\" (never look). Development builds and installs in folders the game can't write to never install by themselves.",
    ),
    d(
        "mcp.http_enabled",
        bool_k,
        "Also serve MCP over localhost HTTP.",
    ),
    d(
        "mcp.http_port",
        || ValueKind::Integer {
            min: 1024,
            max: 65_535,
        },
        "Localhost HTTP port for MCP.",
    ),
];

/// Per-machine settings, relative to `settings.machine.<platform>.`; the
/// current platform's copy is also reachable as `settings.<rel>`.
pub(crate) const MACHINE: &[Desc] = &[
    d(
        "video.resolution",
        || ValueKind::Text {
            format: Some("WIDTHxHEIGHT, e.g. 1920x1080"),
            nullable: false,
        },
        "Render resolution.",
    ),
    d(
        "video.quality",
        || ValueKind::Choice {
            values: vec!["high".into(), "low".into()],
        },
        "Quality tier: high (video backgrounds, visualizer) or low (static backgrounds).",
    ),
    d(
        "audio.device",
        || ValueKind::Text {
            format: None,
            nullable: true,
        },
        "Audio output device name (null = system default).",
    ),
    d(
        "audio.buffer_size",
        || ValueKind::Integer {
            min: 0,
            max: 16_384,
        },
        "Audio buffer size in frames (0 = driver default).",
    ),
    d(
        "audio.global_offset_ms",
        offset_k,
        "Global offset in ms: shifts judging against the audio clock.",
    ),
    d(
        "audio.visual_offset_ms",
        offset_k,
        "Visual offset in ms: shifts only where notes are drawn.",
    ),
    d(
        "audio.menu_sound_volume",
        || ValueKind::Integer { min: 0, max: 100 },
        "Menu sounds in percent (0 = off): a light click when moving, a thunk on select, a softer sound on back / exit. Never during a song or on the pause screen. Default 80.",
    ),
    d(
        "audio.launcher_music_volume",
        || ValueKind::Integer { min: 0, max: 100 },
        "Quiet music on the player and profile pickers, in percent (0 = off): the last song played, then random ones. The visualizer behind the pickers follows it. Default 40.",
    ),
    d(
        "audio.coach_voice",
        || ValueKind::Choice {
            values: vec!["full".into(), "less".into(), "off".into()],
        },
        "How much the training coach says aloud: \"full\" (default), \"less\" (only what teaches something, and the results) or \"off\". The words are always on screen.",
    ),
    d(
        "audio.results_music_volume",
        || ValueKind::Integer { min: 0, max: 100 },
        "The song just played, replayed on the results screen, in percent (0 = off). Default 50.",
    ),
    d(
        "audio.results_music_start_s",
        || ValueKind::Number {
            min: 0.0,
            max: 600.0,
            nullable: false,
        },
        "Where the results-screen replay starts in the song, seconds. Default 15.",
    ),
    d(
        "library.song_roots",
        || ValueKind::TextList,
        "Song folders; relative paths resolve against the config directory.",
    ),
    d(
        "library.noteskin_dirs",
        || ValueKind::TextList,
        "More note skin folders besides <config>/NoteSkins/dance: e.g. a StepMania, ITGmania or OutFox install (or its NoteSkins folder); its dance skins become selectable. Relative paths resolve against the config directory.",
    ),
    d(
        "library.hide_songs_without_audio",
        bool_k,
        "Leave songs with no playable audio off the song wheel (their #MUSIC file is missing and the folder has no other audio file; a warning is logged for each). Default true.",
    ),
    d(
        "library.merge_pack_volumes",
        bool_k,
        "Song wheel: packs whose names differ only by a trailing Volume/Vol./Season/Part number (\"OutFox Serenity Volume 1\", \"... Volume 2.5\") share one group named after the series. Default true.",
    ),
    d(
        "visualizer_app.remember",
        bool_k,
        "Standalone visualizer: start with visualizer_app.sources without showing the source picker.",
    ),
    d(
        "visualizer_app.sources",
        || ValueKind::TextList,
        "Standalone visualizer sound sources: \"everything\", \"outputs\" (what the speakers play; Windows), \"inputs\" (microphones, line in), or devices as \"output:<id>\" / \"input:<id>\".",
    ),
    d("lights.enabled", bool_k, "Send cabinet and pad lights to the outputs in lights.drivers."),
    d(
        "lights.ahead_ms",
        || ValueKind::Integer { min: 0, max: 1000 },
        "Light arrows this many ms before their notes arrive (StepMania's LightsAheadSeconds).",
    ),
    d(
        "lights.drivers",
        || ValueKind::ObjectList {
            format: "[{kind: \"sextet_file\", path}, {kind: \"sextet_serial\", port: \"COM3\", baud: 115200}, {kind: \"wled\", host, port: 21324, protocol: \"drgb\"|\"warls\", leds, map: [{light: \"p1_left\", start: 0, count: 10, color?: \"#RRGGBB\"}]}, {kind: \"e131\", host?: (none = multicast), universe: 1, start_channel: 1, leds, priority: 100, map}, {kind: \"pacto\", host: \"127.117.73.87\", port: 47392}]",
        },
        "Lights outputs: SextetStream (StepMania's format) to a file / named pipe or a serial port (Arduino, LitBoard), WLED over UDP (DRGB / WARLS), E1.31 / sACN, and Pacto Game Signals (game events and music as JSON over UDP for the Pacto Tech Utility). Light names: marquee_ul/ur/ll/lr, bass_l/r, p1..p4_left/down/up/right/start. An empty map splits the strip evenly.",
    ),
];

/// Launcher fields, relative to `launchers.<name>.`.
pub(crate) const LAUNCHER: &[Desc] = &[
    d(
        "name",
        || ValueKind::Text {
            format: Some("1-32 chars, no '.', '/', '\\'"),
            nullable: false,
        },
        "Preset name (renames it).",
    ),
    d(
        "speed_mod",
        || ValueKind::Text {
            format: Some("xN in 0.25 steps (\"1.5X\") or CN (\"C450\")"),
            nullable: false,
        },
        "Speed mod.",
    ),
    d(
        "min",
        || ValueKind::Integer { min: 1, max: 99 },
        "Lowest difficulty meter shown on the wheel (min <= nominal).",
    ),
    d(
        "nominal",
        || ValueKind::Integer { min: 1, max: 99 },
        "Preferred difficulty meter: the chart closest to it is picked; need not be centred.",
    ),
    d(
        "max",
        || ValueKind::Integer { min: 1, max: 99 },
        "Highest difficulty meter shown on the wheel (nominal <= max).",
    ),
    d(
        "fail",
        || ValueKind::Choice {
            values: FailSetting::ALL
                .iter()
                .map(|f| Value::String(f.key().into()))
                .collect(),
        },
        "When you fail: drop_level (switch to the next easier chart mid-song, still a fail; default), slow_down (the song slows by 20% each time life runs out, not a fail; the score counts as the easier, slower song's), at_end (play on, result shows a fail), immediately (the song stops), off (never fail).",
    ),
    d(
        "background_brightness",
        || ValueKind::Number {
            min: 0.0,
            max: 1.0,
            nullable: false,
        },
        "Background brightness, 0 (black) to 1.",
    ),
    d(
        "noteskin",
        || ValueKind::Text {
            format: Some("a note skin name, e.g. \"cyber\" (null = the player's skin from Settings)"),
            nullable: true,
        },
        "Note skin for whoever plays this preset.",
    ),
    d(
        "fast_slow",
        || ValueKind::Choice {
            values: vec![Value::Null, Value::Bool(true), Value::Bool(false)],
        },
        "FAST / SLOW on each step for whoever plays this preset (null = settings.video.fast_slow).",
    ),
    d(
        "mods",
        || ValueKind::TextList,
        "Modifiers by menu name, e.g. [\"Reverse\", \"Drunk\", \"Mirror\", \"Mini 35%\", \"No Mines\"] (empty = none).",
    ),
    d(
        "difficulty",
        || ValueKind::Choice {
            values: vec![Value::String("fixed".into()), Value::String("adaptive".into())],
        },
        "fixed (min / nominal / max as set) or adaptive (the range follows the learned skill rating once it has 5 songs).",
    ),
    d(
        "play_style",
        || ValueKind::Choice {
            values: vec![Value::String("pad".into()), Value::String("keyboard".into())],
        },
        "The side in use, pad or keyboard (controllers count as keyboard). Each has its own speed, difficulty, noteskin, FAST / SLOW, modifiers, skill and bests; changing this switches to the other side's, and a side used for the first time starts with a copy. Other fields in the same change go to the side switched to.",
    ),
    d(
        "session_only",
        bool_k,
        "Learn during one session only, starting over after 2 hours idle.",
    ),
];

pub(crate) fn find(table: &'static [Desc], rel: &str) -> Option<&'static Desc> {
    table.iter().find(|d| d.rel == rel)
}

/// Shared settings, theme colours included.
pub(crate) fn shared() -> impl Iterator<Item = &'static Desc> {
    SHARED.iter().chain(crate::theme::THEME_DESCS)
}

/// A shared setting (theme colours included) by path relative to `settings.`.
pub(crate) fn find_shared(rel: &str) -> Option<&'static Desc> {
    shared().find(|d| d.rel == rel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn kinds_check() {
        assert!(ValueKind::Integer { min: 1, max: 3 }
            .check(&json!(2))
            .is_ok());
        assert!(ValueKind::Integer { min: 1, max: 3 }
            .check(&json!(2.0))
            .is_ok());
        assert!(ValueKind::Integer { min: 1, max: 3 }
            .check(&json!(4))
            .is_err());
        assert!(ValueKind::Integer { min: 1, max: 3 }
            .check(&json!("2"))
            .is_err());
        assert!(judge_k().check(&json!(null)).is_ok());
        assert!(offset_k().check(&json!(null)).is_err());
        let w = (find(LAUNCHER, "nominal").unwrap().kind)();
        assert!(w.check(&json!(9)).is_ok());
        assert!(w.check(&json!(0)).is_err());
        assert!(w.check(&json!(100)).is_err());
        let l = (find(SHARED, "launcher.hidden_modes").unwrap().kind)();
        assert!(l.check(&json!(["doubles", "four_player"])).is_ok());
        assert!(l.check(&json!([])).is_ok());
        assert!(l.check(&json!(["5P"])).is_err());
        assert!(l.check(&json!(["solo", "solo"])).is_err());
        let c = (find_shared("theme.colors.accent").unwrap().kind)();
        assert_eq!(c, ValueKind::Color);
        assert!(c.check(&json!("#EC008C")).is_ok());
        assert!(c.check(&json!("fff")).is_ok());
        assert!(c.check(&json!("#GG0000")).is_err());
        assert!(c.check(&json!(12)).is_err());
        assert!(find_shared("theme.players.p4").is_some());
        assert!(find_shared("gameplay.noteskin").is_some());
    }
}
