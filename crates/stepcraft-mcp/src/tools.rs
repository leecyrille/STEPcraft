//! MCP tool definitions and their implementations over [`ConfigStore`].

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use stepcraft_config::bindings::{
    Action, Binding, BindingLayer, Control, DeviceKey, PlayerBinding,
};
use stepcraft_config::{
    ConfigFile, ConfigStore, ExportOptions, ImportOptions, Launcher, PlayerColors, Rgb, ThemeColors,
};

use crate::GameControl;

/// Message for tools that need the running game.
pub const NOT_RUNNING: &str = "not available until the game is running";

/// Static description of one tool.
pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// Only reads state.
    pub read_only: bool,
    /// May delete or overwrite data.
    pub destructive: bool,
    /// Repeating the call with the same arguments has no further effect.
    pub idempotent: bool,
    /// Needs the running game ([`GameControl`]).
    pub needs_game: bool,
    schema: fn() -> Value,
}

pub(crate) fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

fn none() -> Value {
    obj(json!({}), &[])
}

fn name_only() -> Value {
    obj(
        json!({ "name": { "type": "string", "description": "Launcher preset name, e.g. \"C450\"." } }),
        &["name"],
    )
}

fn song_only() -> Value {
    obj(
        json!({ "song": { "type": "string", "description": "Song folder relative to its song root, e.g. \"Pack/Song\"." } }),
        &["song"],
    )
}

fn launcher_props() -> Value {
    json!({
        "name": { "type": "string", "description": "Unique preset name (1-32 chars, no '.', '/', '\\')." },
        "speed_mod": { "type": "string", "description": "xN in 0.25 steps (\"1X\", \"1.5X\") or constant speed CN (\"C450\")." },
        "min": { "type": "integer", "minimum": 1, "maximum": 99, "description": "Lowest difficulty meter shown on the wheel (min <= nominal <= max)." },
        "nominal": { "type": "integer", "minimum": 1, "maximum": 99, "description": "Preferred meter: the chart closest to it is picked (ties go to the lower meter). Need not be centred, e.g. min 5, nominal 9, max 11." },
        "max": { "type": "integer", "minimum": 1, "maximum": 99, "description": "Highest difficulty meter shown on the wheel." },
        "fail": { "type": "string", "enum": ["drop_level", "slow_down", "at_end", "immediately", "off"], "description": "When you fail: drop_level (default; switch to the next easier chart mid-song, still a fail), slow_down (the song slows by 20% each time life runs out, not a fail; the score counts as the easier, slower song's), at_end (play on, result shows a fail), immediately (the song stops), off (never fail). Old true/false still read as drop_level/at_end." },
        "background_brightness": { "type": "number", "minimum": 0, "maximum": 1, "description": "0 = black, 1 = full (default 0.5)." },
        "difficulty": { "type": "string", "enum": ["fixed", "adaptive"], "description": "fixed (min / nominal / max as set) or adaptive (the range follows the learned skill rating once it has 5 songs)." },
        "play_style": { "type": "string", "enum": ["pad", "keyboard"], "description": "The side of the profile in use, pad or keyboard (game controllers count as keyboard). Each side has its own speed_mod, min, nominal, max, difficulty, noteskin and mods, and its own skill and bests; changing play_style switches to the other side, and the changes sent with it go there." },
        "session_only": { "type": "boolean", "description": "Learn during one session only, starting over after 2 hours idle." }
    })
}

fn launcher_create_schema() -> Value {
    obj(
        launcher_props(),
        &["name", "speed_mod", "min", "nominal", "max"],
    )
}

fn launcher_update_schema() -> Value {
    obj(
        json!({
            "name": { "type": "string", "description": "Preset to change." },
            "changes": {
                "type": "object",
                "properties": launcher_props(),
                "additionalProperties": false,
                "description": "Fields to change; include \"name\" to rename."
            }
        }),
        &["name", "changes"],
    )
}

fn binding_schema() -> Value {
    obj(
        json!({
            "player": { "type": "integer", "minimum": 1, "maximum": 4, "description": "Mapping slot P1-P4." },
            "layer": { "type": "string", "enum": ["game", "menu"], "description": "Default game. Menu falls back to game when unset." },
            "action": {
                "type": "string",
                "enum": ["left", "down", "up", "right", "start", "back", "prev_group", "next_group", "random", "toggle_filter", "range_down", "range_up", "search", "favorite"]
            },
            "device": {
                "type": "object",
                "description": "{\"kind\":\"keyboard\"} | {\"kind\":\"hid\",\"vid\":\"03EB\",\"pid\":\"8041\",\"instance\"?:\"...\"} (vid/pid hex string or number) | {\"kind\":\"x_input\",\"slot\":0}",
                "properties": {
                    "kind": { "type": "string", "enum": ["keyboard", "hid", "x_input"] },
                    "vid": { "type": ["string", "integer"] },
                    "pid": { "type": ["string", "integer"] },
                    "instance": { "type": "string" },
                    "slot": { "type": "integer", "minimum": 0, "maximum": 3 }
                },
                "required": ["kind"]
            },
            "control": {
                "type": "object",
                "description": "{\"key\":\"Left\"} (SDL key name) | {\"button\":1} (HID button, 1-based) | {\"pad\":\"south\"} (dpad_left, west, south, east, north, start, back, left_shoulder, ...)",
                "properties": {
                    "key": { "type": "string" },
                    "button": { "type": "integer", "minimum": 1 },
                    "pad": { "type": "string" }
                }
            }
        }),
        &["player", "action", "device", "control"],
    )
}

const fn tool(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    (read_only, destructive, idempotent): (bool, bool, bool),
    schema: fn() -> Value,
) -> ToolDef {
    ToolDef {
        name,
        title,
        description,
        read_only,
        destructive,
        idempotent,
        needs_game: false,
        schema,
    }
}

const fn game(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    read_only: bool,
    schema: fn() -> Value,
) -> ToolDef {
    ToolDef {
        name,
        title,
        description,
        read_only,
        destructive: false,
        idempotent: read_only,
        needs_game: true,
        schema,
    }
}

const RO: (bool, bool, bool) = (true, false, true);
const WRITE: (bool, bool, bool) = (false, false, false);
const WRITE_IDEM: (bool, bool, bool) = (false, false, true);
const DESTRUCTIVE: (bool, bool, bool) = (false, true, true);

/// Every tool, in listing order.
pub const TOOLS: &[ToolDef] = &[
    tool(
        "settings_get",
        "Get settings",
        "Read config by dotted path, e.g. \"settings.audio.global_offset_ms\", \"settings\", \"launchers.C450\", \"bindings\", \"profile.favorites\". Omit path for everything.",
        RO,
        || obj(json!({ "path": { "type": "string" } }), &[]),
    ),
    tool(
        "settings_set",
        "Set a setting",
        "Set one value by path (see settings_list for every path, its type and allowed values). Short paths like settings.audio.global_offset_ms change this machine's per-machine values; settings.machine.<platform>.* changes another platform's. launchers.<name>.<field> edits a preset. Saved immediately.",
        WRITE_IDEM,
        || obj(json!({ "path": { "type": "string" }, "value": { "description": "New value (null clears optional values)." } }), &["path", "value"]),
    ),
    tool(
        "settings_list",
        "List settings",
        "Every settable path with type, allowed values or range, current value, description and whether it is per-machine.",
        RO,
        || obj(json!({ "prefix": { "type": "string", "description": "Only paths starting with this, e.g. \"settings.audio\"." } }), &[]),
    ),
    tool(
        "config_schema",
        "Config file JSON schema",
        "JSON schema of a config file (settings, launchers, bindings or profile).",
        RO,
        || obj(json!({ "file": { "type": "string", "enum": ["settings", "launchers", "bindings", "profile"] } }), &["file"]),
    ),
    tool(
        "theme_get",
        "Get theme colours",
        "The note skin, the player colours (P1-P4) and every theme colour as \"#RRGGBB\" with what it is used for. Each is also a settings path: settings.theme.colors.<key>, settings.theme.players.p1..p4, settings.gameplay.noteskin.",
        RO,
        none,
    ),
    tool(
        "theme_set",
        "Set theme colours",
        "Change several theme colours at once: colors maps keys (see theme_get) to \"#RRGGBB\" (or \"#RGB\"), players maps p1..p4 to colours, noteskin is a name from noteskins_list (\"cyber\" is the default; \"flat\", \"classic\" or a StepMania skin folder name) for everyone, or for one player with noteskin_player (2-4; null noteskin = same as P1), reset=true restores the default colours first. Everything is checked before anything is saved; a running game picks it up live.",
        WRITE_IDEM,
        || obj(json!({
            "colors": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Theme colour key -> \"#RRGGBB\", e.g. {\"accent\": \"#00C060\"}." },
            "players": { "type": "object", "properties": { "p1": { "type": "string" }, "p2": { "type": "string" }, "p3": { "type": "string" }, "p4": { "type": "string" } }, "additionalProperties": false },
            "noteskin": { "type": ["string", "null"], "description": "A note skin name from noteskins_list." },
            "noteskin_player": { "type": "integer", "minimum": 1, "maximum": 4, "description": "Set the note skin for this player only (1 = player 1, the default for everyone)." },
            "reset": { "type": "boolean", "description": "Restore every theme and player colour to the defaults before applying the rest." }
        }), &[]),
    ),
    tool(
        "noteskins_list",
        "List note skins",
        "Every note skin that can be picked, by name: StepStream's procedural flat and classic, the bundled cyber (default), StepMania 5 / ITGmania / OutFox dance skins in <config>/NoteSkins/dance/<name>/ and in the folders of settings.library.noteskin_dirs (e.g. an ITGmania install). Also which skin each player uses and the folders searched. Set one with theme_set {noteskin} or settings_set settings.gameplay.noteskin (noteskin_p2..p4 per player).",
        RO,
        none,
    ),
    tool(
        "theme_parts_list",
        "List drop-in theme parts",
        "Judgment sheets (<config>/Judgments, set settings.theme.judgment), fonts (<config>/Fonts, set settings.theme.fonts.heading / body / numbers) and backgrounds (<config>/Backgrounds, shown when a song has none), with the folder paths.",
        RO,
        none,
    ),
    tool(
        "lights_status",
        "Lights status",
        "Cabinet / pad lights: settings.lights (enabled, ahead_ms, drivers: SextetStream file or serial, WLED, E1.31), each output's connection state and errors, and which lights are on. Outputs are live only while the game runs; without it this lists the configuration.",
        RO,
        none,
    ),
    tool(
        "lights_test",
        "Lights test pattern",
        "Run the test pattern (every light alone in turn: marquee UL, UR, LL, LR, bass L, R, then each pad's Left, Down, Up, Right, Start; then all on) on every configured output, even when lights are disabled, and report each output's status. Waits for the pattern to finish. If the game is running and holds a serial port, use Settings > Lights > Test pattern instead.",
        WRITE,
        || obj(json!({ "seconds": { "type": "number", "minimum": 1, "maximum": 30, "description": "How long (default 5)." } }), &[]),
    ),
    tool(
        "skill_plays",
        "List a profile's skill plays",
        "The plays that teach a profile's learned skill (newest last, up to 150): time (Unix s), chart, the chart's Overall/Fitness/Technical rating, accuracy (steady early / late offset taken out), failed, keyboard (learned apart from the dance pad), weight and verdict (1 = kept, -1 = discarded or abandoned mid-song, 0 = none). Held \"someone else?\" plays are decided by skill_verdict.",
        RO,
        || obj(json!({ "profile": { "type": "string", "description": "Profile (launcher preset) name." } }), &["profile"]),
    ),
    tool(
        "skill_verdict",
        "Keep or discard a skill play",
        "Decide a play held as \"someone else?\" (or any play): keep counts it toward the learned skill, discard drops it, clear goes back to automatic. The play is found by its time from skill_plays.",
        WRITE_IDEM,
        || obj(json!({
            "profile": { "type": "string" },
            "at": { "type": "integer", "description": "The play's time (Unix seconds) from skill_plays." },
            "verdict": { "type": "string", "enum": ["keep", "discard", "clear"] }
        }), &["profile", "at", "verdict"]),
    ),
    tool(
        "launcher_list",
        "List launcher presets",
        "Launcher presets in main-menu order, top to bottom (hardest first, easiest at the bottom), with each preset's MIN-MAX range label, plus the play modes the preset tiles offer (settings.launcher.default_mode / hidden_modes).",
        RO,
        none,
    ),
    tool("launcher_create", "Create launcher preset", "Create a launcher preset (started with `stepcraft --profile <name>`).", WRITE, launcher_create_schema),
    tool(
        "launcher_update",
        "Update launcher preset",
        "Change fields of a preset. Change min, nominal and max together to move a range. Guest can't be changed: every run of the game starts it at C150 with all songs.",
        WRITE_IDEM,
        launcher_update_schema,
    ),
    tool("launcher_delete", "Delete launcher preset", "Delete a preset (built-ins included, but not Guest: hide that one with settings.launcher.show_guest). The last one besides Guest can't be deleted.", DESTRUCTIVE, name_only),
    tool(
        "launcher_duplicate",
        "Duplicate launcher preset",
        "Copy a preset under a new name (placed right after the original).",
        WRITE,
        || obj(json!({ "name": { "type": "string" }, "new_name": { "type": "string" } }), &["name", "new_name"]),
    ),
    tool(
        "profiles_join",
        "Join two profiles",
        "Make one profile of two that are the same person's, one set to play_style pad and one to keyboard. Each becomes a side of it with its settings, skill and bests. Ask the player first. The files are copied to a backups folder before (its path is returned); profile_split undoes it. Close the game first.",
        DESTRUCTIVE,
        || obj(json!({ "name": { "type": "string" }, "other": { "type": "string" }, "new_name": { "type": "string", "description": "What to call the profile. Default: the two names without words like Pad and Keyboard." } }), &["name", "other"]),
    ),
    tool(
        "profile_split",
        "Split a profile's sides",
        "Make the side of a profile that isn't in use a profile of its own, with its settings, skill and bests. The files are copied to a backups folder before (its path is returned). Close the game first.",
        DESTRUCTIVE,
        || obj(json!({ "name": { "type": "string" }, "new_name": { "type": "string" } }), &["name", "new_name"]),
    ),
    tool(
        "bindings_list",
        "List input bindings",
        "Input bindings per mapping slot (P1-P4), layer and action. Filters are optional.",
        RO,
        || {
            obj(
                json!({
                    "player": { "type": "integer", "minimum": 1, "maximum": 4 },
                    "layer": { "type": "string", "enum": ["game", "menu"] },
                    "action": { "type": "string" }
                }),
                &[],
            )
        },
    ),
    tool("binding_add", "Add input binding", "Bind a device control to an action for a mapping slot. Actions hold unlimited bindings.", WRITE_IDEM, binding_schema),
    tool("binding_remove", "Remove input binding", "Remove one binding (same fields as binding_add).", DESTRUCTIVE, binding_schema),
    tool("favorites_list", "List favorites", "Favorite songs.", RO, none),
    tool("favorite_add", "Add favorite", "Mark a song as a favorite.", WRITE_IDEM, song_only),
    tool("favorite_remove", "Remove favorite", "Unmark a favorite song.", DESTRUCTIVE, song_only),
    tool(
        "collections_list",
        "List collections",
        "User song collections (wheel groups after ALL / FAVORITES / MOST PLAYED / RECENTLY PLAYED).",
        RO,
        || obj(json!({ "name": { "type": "string", "description": "Only this collection." } }), &[]),
    ),
    tool(
        "collection_add",
        "Add to collection",
        "Add a song to a collection, creating the collection if needed. Omit song to just create it.",
        WRITE_IDEM,
        || obj(json!({ "collection": { "type": "string" }, "song": { "type": "string" } }), &["collection"]),
    ),
    tool(
        "collection_remove",
        "Remove from collection",
        "Remove a song from a collection. Omit song to delete the whole collection (songs are untouched).",
        DESTRUCTIVE,
        || obj(json!({ "collection": { "type": "string" }, "song": { "type": "string" } }), &["collection"]),
    ),
    tool(
        "song_roots_list",
        "List song folders",
        "This machine's song folders (settings.library.song_roots) in order, with the resolved path and whether it exists. Earlier folders win when the same song is in several (duplicates are shown once). Also hide_songs_without_audio (settings.library.hide_songs_without_audio, default true): songs whose #MUSIC file is missing and whose folder has no other audio file are left off the wheel; set it with settings_set.",
        RO,
        none,
    ),
    tool(
        "song_roots_add",
        "Add a song folder",
        "Add a song folder (a local folder, a Dropbox / Google Drive / OneDrive synced folder, a USB drive...). Relative paths resolve against the config directory. Optional 1-based position (default: last). A running game rescans.",
        WRITE_IDEM,
        || obj(json!({ "path": { "type": "string" }, "position": { "type": "integer", "minimum": 1 } }), &["path"]),
    ),
    tool(
        "song_roots_remove",
        "Remove a song folder",
        "Remove a song folder from the list, by path (as listed) or 1-based index. The folder itself is untouched. A running game rescans.",
        DESTRUCTIVE,
        || obj(json!({ "path": { "type": "string" }, "index": { "type": "integer", "minimum": 1 } }), &[]),
    ),
    tool(
        "scores_get",
        "Get best scores",
        "Best scores per player profile (the launcher preset's name), filtered by profile, song, chart style (dance-single / dance-double) and difficulty. `records` holds the machine record per matching chart (best of any profile, with the profile that set it). `steps` is the hash of the steps a best was made on: after a chart is edited the old bests stay listed under the old hash, but the game no longer shows them. Also returns play counts for matching songs.",
        RO,
        || {
            obj(
                json!({
                    "profile": { "type": "string", "description": "Launcher preset name, e.g. C450" },
                    "song": { "type": "string" },
                    "style": { "type": "string" },
                    "difficulty": { "type": "string" }
                }),
                &[],
            )
        },
    ),
    tool(
        "bundle_export",
        "Export .stepcraft bundle",
        "Write settings, launchers, bindings, offsets, scores and optionally songs to a .stepcraft file. Refuses to overwrite unless overwrite is true.",
        WRITE,
        || {
            obj(
                json!({
                    "path": { "type": "string", "description": "Output file path (absolute, or relative to the config dir)." },
                    "include_songs": { "type": "boolean", "description": "Include song folders (default false)." },
                    "overwrite": { "type": "boolean" }
                }),
                &["path"],
            )
        },
    ),
    tool(
        "bundle_inspect",
        "Inspect .stepcraft bundle",
        "Read a bundle's manifest (version, platform, files, songs) without importing.",
        RO,
        || obj(json!({ "path": { "type": "string" } }), &["path"]),
    ),
    tool(
        "bundle_import",
        "Import .stepcraft bundle",
        "Merge a .stepcraft bundle into this config: shared settings and launchers from the bundle, this machine's offsets/resolution kept unless override_machine, bindings merged per device, scores keep the best, songs already present (by content hash) skipped.",
        (false, true, true),
        || {
            obj(
                json!({
                    "path": { "type": "string" },
                    "override_machine": { "type": "boolean", "description": "Also replace this machine's per-machine values (default false)." },
                    "import_songs": { "type": "boolean", "description": "Copy songs into the first song folder (default true)." }
                }),
                &["path"],
            )
        },
    ),
    tool(
        "optimizer_packs",
        "List packs to optimize",
        "Song packs in the song folders (settings.library.song_roots) for the pack optimizer, with song counts, whether a job is writing a copy of one (busy) and whether a finished copy is waiting for optimizer_apply / optimizer_discard. sizes: true adds each pack's size by kind (audio, video, image, simfile, other) and a rough estimate of its size after optimizing with the defaults (settings.optimizer.*).",
        RO,
        crate::optimizer::packs_schema,
    ),
    tool(
        "optimizer_start",
        "Optimize a pack",
        "Start making a smaller copy of a pack in the background: audio to Opus (every #OFFSET corrected so sync holds), videos kept / stripped / re-encoded to H.264 or AV1, images to WebP. FFmpeg runs as a separate program (next to StepStream, STEPCRAFT_FFMPEG or PATH). The pack itself is not touched: the copy goes to .stepcraft-optimizer beside it. One job at a time. Poll optimizer_status; then optimizer_apply or optimizer_discard.",
        WRITE,
        crate::optimizer::start_schema,
    ),
    tool(
        "optimizer_status",
        "Optimizer progress",
        "The current optimizer job: phase (running, cancelling, finished, failed, cancelled, applied, discarded, or idle), files done / total, bytes before / after so far, per song folder progress, and when finished the total size before and after with warnings.",
        RO,
        crate::optimizer::status_schema,
    ),
    tool(
        "optimizer_cancel",
        "Cancel optimizing",
        "Stop the running optimizer job: FFmpeg is stopped and the half-made copy deleted. The pack is untouched.",
        WRITE_IDEM,
        none,
    ),
    tool(
        "optimizer_apply",
        "Use the optimized copy",
        "Replace the pack with its finished optimized copy. The original is not deleted: it moves to .stepcraft-originals/<date>/<pack> beside it (returned as backup). A running game rescans its songs.",
        (false, true, false),
        crate::optimizer::path_opt_schema,
    ),
    tool(
        "optimizer_discard",
        "Discard the optimized copy",
        "Delete the finished optimized copy; the pack stays as it was.",
        (false, true, false),
        crate::optimizer::path_opt_schema,
    ),
    tool(
        "coinops_export",
        "CoinOps export",
        "For each launcher preset (all, or those in profiles) write a front-end logo \"StepStream <preset>.png\" (1200x450, transparent: the StepStream logo with the speed mod and MIN-MAX range) and a \"StepStream <preset>.mp4\" of the preset playing a song on autoplay (H.264 / yuv420p with the song's audio from its preview point; default 30 s, 30 fps, 1920x1080), rendered offscreen at a fixed frame rate. Videos need FFmpeg (next to StepStream, on PATH or STEPCRAFT_FFMPEG) and a GPU or software renderer; logos_only writes just the logos. Runs `stepcraft coinops` and waits for it to finish (each video takes up to about as long as it plays). Existing files of the same name are replaced.",
        WRITE_IDEM,
        || {
            obj(
                json!({
                    "out": { "type": "string", "description": "Output folder (absolute, or relative to the config dir), e.g. \"CoinOps\"." },
                    "profiles": { "type": "array", "items": { "type": "string" }, "description": "Preset names (default: every preset)." },
                    "seconds": { "type": "number", "minimum": 1, "maximum": 600, "description": "Video length (default 30)." },
                    "fps": { "type": "integer", "enum": [30, 60], "description": "Frame rate (default 30)." },
                    "size": { "type": "string", "enum": ["1920x1080", "1280x720"], "description": "Video size (default 1920x1080)." },
                    "song": { "type": "string", "description": "Play this song for every preset (song id \"Pack/Song\" or part of a title) instead of one picked per preset." },
                    "logos_only": { "type": "boolean", "description": "Write the logos only (default false)." }
                }),
                &["out"],
            )
        },
    ),
    tool(
        "song_timing",
        "Check and fix song timing",
        "Find songs whose steps are early or late against the music, or whose tempo is slightly off, by listening to the audio, and correct them. action \"check\" checks the songs that weren't checked yet (a few seconds per ten songs; the first run on a large library takes minutes); \"fix\" also uses the corrections whenever a song is played; \"undo\" stops using them; \"report\" only reads the results. Song files are never changed: corrections are kept in song-timing.json in the config folder. Returns counts and every song that isn't on time: verdict (offset, tempo, varies, unclear), lag_ms (positive: steps early), drift_ms and, when the play log has a say, hits (how much later players hit it than their other songs of the same session on the same input). Runs `stepcraft check-timing`.",
        WRITE_IDEM,
        || {
            obj(
                json!({
                    "action": { "type": "string", "enum": ["check", "fix", "undo", "report"], "description": "What to do (default check)." }
                }),
                &[],
            )
        },
    ),
    tool(
        "clip_record",
        "Record a song clip",
        "Record a video of one song from any point, offline on autoplay: any play mode, a speed mod and modifiers per player, one chart for everyone, with or without the song background and music. Frames are exact (the song clock is stepped by hand), so clips of the same song and start time line up frame for frame. Intended for agents to rapidly make song previews for chart authors and promo or training material, e.g. a speed mod comparison: mode 4P with speeds [\"1X\", \"3X\", \"C450\", \"M500\"], one chart, background none, mute, then crop the four fields. Needs FFmpeg (next to StepStream, on PATH or STEPCRAFT_FFMPEG) and a GPU or software renderer. Runs `stepcraft clip` and waits (about as long as the clip plays, or less). Replaces an existing file.",
        WRITE_IDEM,
        || {
            obj(
                json!({
                    "out": { "type": "string", "description": "Output .mp4 (absolute, or relative to the config dir)." },
                    "song": { "type": "string", "description": "Song id \"Pack/Song\" or part of an id or title." },
                    "at": { "type": "number", "minimum": 0, "description": "Song time to start at, seconds (default: the song's preview point)." },
                    "seconds": { "type": "number", "minimum": 0.5, "maximum": 600, "description": "Clip length (default 8)." },
                    "fps": { "type": "integer", "enum": [30, 60], "description": "Frame rate (default 30)." },
                    "size": { "type": "string", "enum": ["1920x1080", "1280x720"], "description": "Video size (default 1920x1080)." },
                    "mode": { "type": "string", "enum": ["SOLO", "DOUBLES", "2P", "3P", "4P", "2P DOUBLE"], "description": "Play mode (default SOLO)." },
                    "profiles": { "type": "array", "items": { "type": "string" }, "description": "Launcher preset per player, P1 first (missing players use P1's)." },
                    "speeds": { "type": "array", "items": { "type": "string" }, "description": "Speed mod per player, P1 first: \"1.5X\", \"C450\" or \"M500\" (one speed: every player). Replaces the presets' speeds." },
                    "mods": { "type": "array", "items": { "type": "string" }, "description": "Modifiers per player, P1 first, as comma lists like \"boost,drunk,reverse,mini=35\" (one list: every player). Replaces the presets' modifiers; a 4P clip with four lists compares them side by side." },
                    "chart": { "type": "string", "description": "Chart for every player: a meter (\"9\") or a difficulty (\"Hard\"). Default: each preset's own pick." },
                    "background": { "type": "string", "enum": ["song", "none"], "description": "Song background (video, image or visualizer stand-in) or none (black). Default song." },
                    "mute": { "type": "boolean", "description": "Leave the music out (default false)." }
                }),
                &["out", "song"],
            )
        },
    ),
    game(
        "game_launch_profile",
        "Launch game with profile",
        "Start or switch the game to a launcher preset.",
        false,
        name_only,
    ),
    game("game_quit", "Quit game", "Quit the running game.", false, none),
    game("game_screenshot", "Game screenshot", "Capture the current game screen as PNG.", true, none),
    game("game_state", "Game state", "Current screen, song, difficulty range and players of the running game.", true, none),
    game("input_devices", "Input devices", "Connected input devices with their stable keys (VID/PID, XInput slot).", true, none),
    game(
        "input_live",
        "Live input presses",
        "Presses seen in the next few seconds, with the device, control and the player/action they map to.",
        true,
        || obj(json!({ "seconds": { "type": "number", "minimum": 0.5, "maximum": 30 } }), &[]),
    ),
    game(
        "songs_list",
        "List songs",
        "Songs in the library with their charts and meters.",
        true,
        || obj(json!({ "query": { "type": "string" }, "limit": { "type": "integer", "minimum": 1 } }), &[]),
    ),
    game("songs_rescan", "Rescan songs", "Rescan song folders and rebuild the song cache.", false, none),
    game("calibration_run", "Run offset calibration", "Start the metronome tap-along offset test.", false, none),
];

/// Tool descriptors for `tools/list`.
pub fn list() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "title": t.title,
                "description": t.description,
                "inputSchema": (t.schema)(),
                "annotations": {
                    "title": t.title,
                    "readOnlyHint": t.read_only,
                    "destructiveHint": t.destructive,
                    "idempotentHint": t.idempotent,
                    "openWorldHint": false
                }
            })
        })
        .collect()
}

/// True if a tool with this name exists.
pub fn exists(name: &str) -> bool {
    TOOLS.iter().any(|t| t.name == name)
}

type R = Result<Value, String>;

fn s<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string argument {key:?}"))
}

fn opt_s<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn opt_b(args: &Value, key: &str) -> Option<bool> {
    args.get(key).and_then(Value::as_bool)
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Run a tool. `Err` is a tool-level failure reported with `isError: true`.
pub fn call(
    store: &mut ConfigStore,
    game: Option<&mut Box<dyn GameControl>>,
    name: &str,
    args: &Value,
) -> R {
    if let Some(def) = TOOLS
        .iter()
        .find(|t| t.name == name)
        .filter(|t| t.needs_game)
    {
        return match game {
            Some(g) => g
                .call(def.name, args)?
                .ok_or_else(|| format!("{}: not supported by the running game", def.name)),
            None => Err(format!("{}: {NOT_RUNNING}", def.name)),
        };
    }
    match name {
        "settings_get" => {
            let path = opt_s(args, "path").unwrap_or("");
            if path.is_empty() {
                Ok(json!({
                    "settings": store.get("settings").map_err(err)?,
                    "launchers": store.get("launchers").map_err(err)?,
                    "platform": store.platform(),
                    "config_dir": store.dir().display().to_string(),
                }))
            } else {
                Ok(json!({ "path": path, "value": store.get(path).map_err(err)? }))
            }
        }
        "settings_set" => {
            let path = s(args, "path")?;
            let value = args
                .get("value")
                .cloned()
                .ok_or("missing argument \"value\"")?;
            Ok(json!({ "path": path, "value": store.set(path, value).map_err(err)? }))
        }
        "settings_list" => {
            let prefix = opt_s(args, "prefix").unwrap_or("");
            let items: Vec<_> = store
                .list()
                .into_iter()
                .filter(|i| i.path.starts_with(prefix))
                .collect();
            Ok(json!({ "platform": store.platform(), "settings": items }))
        }
        "theme_get" => Ok(theme_get(store)),
        "noteskins_list" => Ok(noteskins_list(store)),
        "theme_parts_list" => Ok(theme_parts_list(store)),
        "lights_status" => Ok(lights_status(store, game)),
        "lights_test" => lights_test(store, game, args),
        "theme_set" => theme_set(store, args),
        "config_schema" => {
            let file = match s(args, "file")? {
                "settings" => ConfigFile::Settings,
                "launchers" => ConfigFile::Launchers,
                "bindings" => ConfigFile::Bindings,
                "profile" => ConfigFile::Profile,
                other => return Err(format!("unknown config file {other:?}")),
            };
            Ok(json!({ "file": file.file_name(), "schema": ConfigStore::json_schema(file) }))
        }
        "skill_plays" => {
            let name = s(args, "profile")?;
            let plays = store
                .profile()
                .players
                .get(name)
                .map(|d| d.skill.clone())
                .unwrap_or_default();
            Ok(json!({ "profile": name, "plays": plays }))
        }
        "skill_verdict" => {
            let name = s(args, "profile")?;
            let at = args
                .get("at")
                .and_then(Value::as_u64)
                .ok_or("missing integer argument \"at\"")?;
            let verdict = match s(args, "verdict")? {
                "keep" => 1,
                "discard" => -1,
                "clear" => 0,
                other => return Err(format!("unknown verdict {other:?}")),
            };
            let found = store
                .profile()
                .players
                .get(name)
                .is_some_and(|d| d.skill.iter().any(|p| p.at == at));
            if !found {
                return Err(format!("no skill play of {name:?} at {at}"));
            }
            store.set_skill_verdict(name, at, verdict).map_err(err)?;
            Ok(json!({ "profile": name, "at": at, "verdict": verdict }))
        }
        "launcher_list" => Ok(launcher_list(store)),
        "launcher_create" => {
            let l = parse_launcher(args)?;
            store.launcher_create(l.clone()).map_err(err)?;
            Ok(json!({ "created": launcher_json(&l) }))
        }
        "launcher_update" => {
            let name = s(args, "name")?;
            let changes = args
                .get("changes")
                .and_then(Value::as_object)
                .ok_or("missing object argument \"changes\"")?;
            let l = store.launcher_update(name, changes).map_err(err)?;
            Ok(json!({ "updated": launcher_json(&l) }))
        }
        "launcher_delete" => {
            let l = store.launcher_delete(s(args, "name")?).map_err(err)?;
            Ok(json!({ "deleted": launcher_json(&l) }))
        }
        "launcher_duplicate" => {
            let l = store
                .launcher_duplicate(s(args, "name")?, s(args, "new_name")?)
                .map_err(err)?;
            Ok(json!({ "created": launcher_json(&l) }))
        }
        "profiles_join" => {
            let (name, other) = (s(args, "name")?, s(args, "other")?);
            let new = match args.get("new_name").and_then(Value::as_str) {
                Some(n) => n.to_string(),
                None => store.joined_name(name, other),
            };
            let backup = store.join_profiles(name, other, &new).map_err(err)?;
            Ok(json!({ "joined": new, "backup": backup }))
        }
        "profile_split" => {
            let (name, new) = (s(args, "name")?, s(args, "new_name")?);
            let backup = store.split_profile(name, new).map_err(err)?;
            Ok(json!({ "split": [name, new], "backup": backup }))
        }
        "bindings_list" => bindings_list(store, args),
        "binding_add" => {
            let b = parse_binding(args)?;
            let added = store.binding_add(b.clone()).map_err(err)?;
            Ok(json!({ "added": added, "binding": b }))
        }
        "binding_remove" => {
            let b = parse_binding(args)?;
            let removed = store.binding_remove(&b).map_err(err)?;
            Ok(json!({ "removed": removed, "binding": b }))
        }
        "favorites_list" => Ok(json!({ "favorites": store.profile().favorites })),
        "favorite_add" => {
            Ok(json!({ "added": store.favorite_add(s(args, "song")?).map_err(err)? }))
        }
        "favorite_remove" => {
            Ok(json!({ "removed": store.favorite_remove(s(args, "song")?).map_err(err)? }))
        }
        "collections_list" => {
            let c = &store.profile().collections;
            match opt_s(args, "name") {
                Some(n) => c
                    .get(n)
                    .map(|songs| json!({ "name": n, "songs": songs }))
                    .ok_or_else(|| format!("no collection {n:?}")),
                None => Ok(json!({ "collections": c })),
            }
        }
        "collection_add" => {
            let c = s(args, "collection")?;
            match opt_s(args, "song") {
                Some(song) => Ok(json!({ "added": store.collection_add(c, song).map_err(err)? })),
                None => Ok(json!({ "created": store.collection_create(c).map_err(err)? })),
            }
        }
        "collection_remove" => {
            let c = s(args, "collection")?;
            match opt_s(args, "song") {
                Some(song) => {
                    Ok(json!({ "removed": store.collection_remove(c, song).map_err(err)? }))
                }
                None => Ok(
                    json!({ "deleted_collection": c, "songs": store.collection_delete(c).map_err(err)? }),
                ),
            }
        }
        "song_roots_list" => Ok(song_roots_json(store)),
        "song_roots_add" => {
            let path = s(args, "path")?.trim();
            if path.is_empty() {
                return Err("path is empty".into());
            }
            let mut roots = store.machine().library.song_roots;
            if roots.iter().any(|r| r == path) {
                return Ok(json!({ "added": false, "roots": song_roots_json(store)["roots"] }));
            }
            let at = args
                .get("position")
                .and_then(Value::as_u64)
                .map_or(roots.len(), |p| (p.max(1) as usize - 1).min(roots.len()));
            roots.insert(at, path.to_string());
            store
                .set("settings.library.song_roots", json!(roots))
                .map_err(err)?;
            let exists = resolve(store, path).is_dir();
            Ok(json!({ "added": true, "exists": exists, "roots": song_roots_json(store)["roots"] }))
        }
        "song_roots_remove" => {
            let mut roots = store.machine().library.song_roots;
            let idx = match (
                opt_s(args, "path"),
                args.get("index").and_then(Value::as_u64),
            ) {
                (Some(p), _) => roots.iter().position(|r| r == p),
                (None, Some(i)) => (i >= 1 && (i as usize) <= roots.len()).then(|| i as usize - 1),
                (None, None) => return Err("give path or index".into()),
            };
            let Some(i) = idx else {
                return Err("no such song folder".into());
            };
            let gone = roots.remove(i);
            store
                .set("settings.library.song_roots", json!(roots))
                .map_err(err)?;
            Ok(json!({ "removed": gone, "roots": song_roots_json(store)["roots"] }))
        }
        "scores_get" => {
            let (profile, song, style, diff) = (
                opt_s(args, "profile"),
                opt_s(args, "song"),
                opt_s(args, "style"),
                opt_s(args, "difficulty"),
            );
            let p = store.profile();
            let scores = p.scores_matching(profile, song, style, diff);
            let records = p.records_matching(song, style, diff);
            let plays: Map<String, Value> = p
                .songs
                .iter()
                .filter(|(k, _)| song.is_none_or(|s| s == k.as_str()))
                .map(|(k, v)| (k.clone(), json!(v)))
                .collect();
            Ok(json!({ "scores": scores, "records": records, "plays": plays }))
        }
        "bundle_export" => {
            let path = resolve(store, s(args, "path")?);
            if path.exists() && opt_b(args, "overwrite") != Some(true) {
                return Err(format!(
                    "{} already exists; pass overwrite: true to replace it",
                    path.display()
                ));
            }
            let opts = ExportOptions {
                include_songs: opt_b(args, "include_songs").unwrap_or(false),
            };
            let m = store.export_bundle(&path, &opts).map_err(err)?;
            Ok(json!({ "path": path.display().to_string(), "manifest": m }))
        }
        "bundle_inspect" => {
            let path = resolve(store, s(args, "path")?);
            Ok(json!({ "manifest": stepcraft_config::bundle::read_manifest(&path).map_err(err)? }))
        }
        "coinops_export" => coinops_export(store, args),
        "clip_record" => clip_record(store, args),
        "song_timing" => song_timing(store, args),
        "bundle_import" => {
            let path = resolve(store, s(args, "path")?);
            let opts = ImportOptions {
                override_machine: opt_b(args, "override_machine").unwrap_or(false),
                import_songs: opt_b(args, "import_songs").unwrap_or(true),
            };
            Ok(json!({ "report": store.import_bundle(&path, &opts).map_err(err)? }))
        }
        other => Err(format!("unknown tool {other:?}")),
    }
}

fn theme_get(store: &ConfigStore) -> Value {
    let t = &store.settings().theme;
    let colors: Map<String, Value> = ThemeColors::KEYS
        .iter()
        .map(|(k, default, desc)| {
            let v = t.colors.get(k).unwrap_or(Rgb(*default));
            (
                (*k).to_string(),
                json!({ "value": v.to_string(), "default": Rgb(*default).to_string(), "description": desc }),
            )
        })
        .collect();
    let d = PlayerColors::default().all();
    let players: Map<String, Value> = t
        .players
        .all()
        .iter()
        .enumerate()
        .map(|(i, c)| {
            (
                format!("p{}", i + 1),
                json!({ "value": c.to_string(), "default": d[i].to_string() }),
            )
        })
        .collect();
    let g = &store.settings().gameplay;
    let t = &store.settings().theme;
    json!({
        "noteskin": store.get("settings.gameplay.noteskin").unwrap_or(Value::Null),
        "noteskins_per_player": (1..=4).map(|p| g.noteskin_for(p).to_string()).collect::<Vec<_>>(),
        "players": players,
        "colors": colors,
        "judgment": t.judgment,
        "fonts": t.fonts,
    })
}

fn noteskins_list(store: &ConfigStore) -> Value {
    let g = &store.settings().gameplay;
    let extra = store.machine().library.noteskin_dirs;
    let roots: Vec<String> = stepcraft_config::assets::skin_roots(store.dir(), &extra)
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    json!({
        "noteskins": store.noteskins(),
        "selected": {
            "p1": g.noteskin_for(1), "p2": g.noteskin_for(2),
            "p3": g.noteskin_for(3), "p4": g.noteskin_for(4),
        },
        "folders": roots,
        "bundled": stepcraft_config::assets::bundled_skins_root().map(|p| p.display().to_string()),
    })
}

fn lights_palette(store: &ConfigStore) -> stepcraft_lights::Palette {
    stepcraft_lights::Palette::from_theme(&store.settings().theme)
}

fn lights_status(store: &ConfigStore, game: Option<&mut Box<dyn GameControl>>) -> Value {
    let cfg = store.machine().lights;
    let live = game.and_then(|g| g.call("lights_status", &json!({})).ok().flatten());
    json!({
        "settings": cfg,
        "drivers": cfg.drivers.iter().map(|d| d.summary()).collect::<Vec<_>>(),
        "live": live,
        "running": live.is_some(),
    })
}

fn lights_test(store: &ConfigStore, game: Option<&mut Box<dyn GameControl>>, args: &Value) -> R {
    let seconds = args
        .get("seconds")
        .and_then(Value::as_f64)
        .unwrap_or(5.0)
        .clamp(1.0, 30.0) as f32;
    if let Some(g) = game {
        if let Some(v) = g.call("lights_test", &json!({ "seconds": seconds }))? {
            return Ok(v);
        }
    }
    let cfg = store.machine().lights;
    if cfg.drivers.is_empty() {
        return Err("no lights outputs configured: add one to settings.lights.drivers (Settings > Lights > Add output)".into());
    }
    let status = stepcraft_lights::run_test(&cfg, lights_palette(store), store.dir(), seconds);
    Ok(json!({ "seconds": seconds, "status": status }))
}

fn theme_parts_list(store: &ConfigStore) -> Value {
    use stepcraft_config::assets;
    let dir = store.dir();
    let folder = |w: &str| assets::user_dir(dir, w).display().to_string();
    json!({
        "judgments": {
            "folder": folder("Judgments"),
            "available": assets::list_judgments(dir).into_iter().map(|(n, p)| json!({ "name": n, "file": p.display().to_string() })).collect::<Vec<_>>(),
            "selected": store.settings().theme.judgment,
        },
        "fonts": {
            "folder": folder("Fonts"),
            "available": assets::list_fonts(dir),
            "selected": store.settings().theme.fonts,
        },
        "backgrounds": {
            "folder": folder("Backgrounds"),
            "available": assets::list_backgrounds(dir).iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
        },
        "noteskins_folder": folder("NoteSkins"),
    })
}

fn theme_set(store: &mut ConfigStore, args: &Value) -> R {
    let parse = |what: &str, v: &Value| -> Result<Rgb, String> {
        v.as_str()
            .ok_or_else(|| format!("{what}: expected a \"#RRGGBB\" string, got {v}"))?
            .parse::<Rgb>()
            .map_err(|e| format!("{what}: {e}"))
    };
    // Check everything first so a bad entry changes nothing.
    let mut changes: Vec<(String, Value)> = Vec::new();
    if args.get("reset").and_then(Value::as_bool) == Some(true) {
        for (k, d, _) in ThemeColors::KEYS {
            changes.push((
                format!("settings.theme.colors.{k}"),
                json!(Rgb(*d).to_string()),
            ));
        }
        for (i, c) in PlayerColors::default().all().iter().enumerate() {
            changes.push((
                format!("settings.theme.players.p{}", i + 1),
                json!(c.to_string()),
            ));
        }
    }
    if let Some(c) = args.get("colors").filter(|v| !v.is_null()) {
        let map = c.as_object().ok_or("colors must be an object")?;
        for (k, v) in map {
            if ThemeColors::default().get(k).is_none() {
                let keys: Vec<&str> = ThemeColors::KEYS.iter().map(|k| k.0).collect();
                return Err(format!(
                    "unknown theme colour {k:?}; keys: {}",
                    keys.join(", ")
                ));
            }
            let rgb = parse(k, v)?;
            changes.push((format!("settings.theme.colors.{k}"), json!(rgb.to_string())));
        }
    }
    if let Some(p) = args.get("players").filter(|v| !v.is_null()) {
        let map = p.as_object().ok_or("players must be an object")?;
        for (k, v) in map {
            if !matches!(k.as_str(), "p1" | "p2" | "p3" | "p4") {
                return Err(format!("unknown player {k:?}; use p1..p4"));
            }
            let rgb = parse(k, v)?;
            changes.push((
                format!("settings.theme.players.{k}"),
                json!(rgb.to_string()),
            ));
        }
    }
    let player = args
        .get("noteskin_player")
        .and_then(Value::as_u64)
        .unwrap_or(1);
    if !(1..=4).contains(&player) {
        return Err("noteskin_player must be 1-4".into());
    }
    let skin_path = if player == 1 {
        "settings.gameplay.noteskin".to_string()
    } else {
        format!("settings.gameplay.noteskin_p{player}")
    };
    match args.get("noteskin") {
        Some(Value::Null) if player > 1 => changes.push((skin_path, Value::Null)),
        Some(n) if !n.is_null() => {
            let name = n.as_str().ok_or("noteskin must be a name")?;
            let found = stepcraft_config::assets::find_skin(
                store.dir(),
                &store.machine().library.noteskin_dirs,
                name,
            )
            .ok_or_else(|| {
                let names: Vec<String> = store.noteskins().into_iter().map(|s| s.name).collect();
                format!(
                    "no note skin named {name:?}; available: {}",
                    names.join(", ")
                )
            })?;
            changes.push((skin_path, json!(found.name)));
        }
        _ => {}
    }
    if changes.is_empty() {
        return Err("nothing to change: give colors, players, noteskin or reset".into());
    }
    let n = changes.len();
    for (path, v) in changes {
        store.set(&path, v).map_err(err)?;
    }
    let mut out = theme_get(store);
    out["changed"] = json!(n);
    Ok(out)
}

fn song_roots_json(store: &ConfigStore) -> Value {
    let roots: Vec<Value> = store
        .machine()
        .library
        .song_roots
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let abs = resolve(store, r);
            json!({
                "index": i + 1,
                "path": r,
                "resolved": abs.display().to_string(),
                "exists": abs.is_dir(),
            })
        })
        .collect();
    json!({
        "roots": roots,
        "hide_songs_without_audio": store.machine().library.hide_songs_without_audio,
    })
}

fn resolve(store: &ConfigStore, p: &str) -> PathBuf {
    let p = PathBuf::from(p);
    if p.is_absolute() {
        p
    } else {
        store.dir().join(p)
    }
}

/// The game program for `coinops_export`: `STEPCRAFT_EXE`, this program
/// when it is the game (`stepcraft mcp`), else `stepcraft` next to it (the
/// standalone `stepcraft-mcp`), else `stepcraft` on `PATH`.
fn game_exe() -> PathBuf {
    let name = if cfg!(windows) {
        "stepcraft.exe"
    } else {
        "stepcraft"
    };
    if let Some(p) = std::env::var_os("STEPCRAFT_EXE") {
        return PathBuf::from(p);
    }
    if let Ok(me) = std::env::current_exe() {
        if me.file_stem().is_some_and(|s| s == "stepcraft") {
            return me;
        }
        let beside = me.with_file_name(name);
        if beside.is_file() {
            return beside;
        }
    }
    PathBuf::from(name)
}

/// `stepcraft` arguments for a `coinops_export` call.
pub fn coinops_args(config_dir: &Path, out: &Path, args: &Value) -> Result<Vec<String>, String> {
    let mut a = vec![
        "--config-dir".to_string(),
        config_dir.display().to_string(),
        "coinops".into(),
        "--json".into(),
        "--out".into(),
        out.display().to_string(),
    ];
    if let Some(list) = args.get("profiles") {
        let list = list.as_array().ok_or("profiles must be a list of names")?;
        for p in list {
            let p = p.as_str().ok_or("profiles must be a list of names")?;
            a.extend(["--profile".into(), p.to_string()]);
        }
    }
    if let Some(v) = args.get("seconds") {
        let v = v
            .as_f64()
            .filter(|v| (1.0..=600.0).contains(v))
            .ok_or("seconds must be 1 to 600")?;
        a.extend(["--seconds".into(), v.to_string()]);
    }
    if let Some(v) = args.get("fps") {
        let v = v
            .as_u64()
            .filter(|v| [30, 60].contains(v))
            .ok_or("fps must be 30 or 60")?;
        a.extend(["--fps".into(), v.to_string()]);
    }
    if let Some(v) = opt_s(args, "size") {
        if !["1920x1080", "1280x720"].contains(&v) {
            return Err("size must be 1920x1080 or 1280x720".into());
        }
        a.extend(["--size".into(), v.to_string()]);
    }
    if let Some(v) = opt_s(args, "song") {
        a.extend(["--song".into(), v.to_string()]);
    }
    if opt_b(args, "logos_only") == Some(true) {
        a.push("--logos-only".into());
    }
    Ok(a)
}

/// `stepcraft` arguments for a `song_timing` call.
pub fn song_timing_args(config_dir: &Path, args: &Value) -> Result<Vec<String>, String> {
    let mut a = vec![
        "--config-dir".to_string(),
        config_dir.display().to_string(),
        "check-timing".into(),
        "--json".into(),
    ];
    match opt_s(args, "action").unwrap_or("check") {
        "check" => {}
        "fix" => a.push("--fix".into()),
        "undo" => a.extend(["--undo".into(), "--no-check".into()]),
        "report" => a.push("--no-check".into()),
        _ => return Err("action must be check, fix, undo or report".into()),
    }
    Ok(a)
}

fn song_timing(store: &ConfigStore, args: &Value) -> R {
    let cmd = song_timing_args(store.dir(), args)?;
    let exe = game_exe();
    let o = std::process::Command::new(&exe)
        .args(&cmd)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("couldn't run {}: {e}", exe.display()))?;
    if !o.status.success() {
        let stderr = String::from_utf8_lossy(&o.stderr);
        let tail = stderr.lines().last().unwrap_or_default();
        return Err(format!("song timing check failed: {tail}"));
    }
    let stdout = String::from_utf8_lossy(&o.stdout);
    stdout
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str(l).ok())
        .ok_or_else(|| "song timing check printed no report".to_string())
}

fn coinops_export(store: &ConfigStore, args: &Value) -> R {
    let out = resolve(store, s(args, "out")?);
    let cmd = coinops_args(store.dir(), &out, args)?;
    let exe = game_exe();
    let o = std::process::Command::new(&exe)
        .args(&cmd)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("couldn't run {}: {e}", exe.display()))?;
    let stderr = String::from_utf8_lossy(&o.stderr);
    if !o.status.success() {
        let tail: Vec<&str> = stderr.lines().rev().take(8).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(format!("coinops export failed: {}", tail.join("\n")));
    }
    let stdout = String::from_utf8_lossy(&o.stdout);
    let report: Value = stdout
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str(l).ok())
        .ok_or("coinops export printed no report")?;
    Ok(json!({ "out": out.display().to_string(), "exported": report["exported"] }))
}

/// `stepcraft` arguments for a `clip_record` call.
pub fn clip_args(config_dir: &Path, out: &Path, args: &Value) -> Result<Vec<String>, String> {
    let mut a = vec!["--config-dir".to_string(), config_dir.display().to_string()];
    if let Some(m) = opt_s(args, "mode") {
        a.extend(["--mode".into(), m.to_string()]);
    }
    let list = |key: &str| -> Result<Vec<String>, String> {
        match args.get(key) {
            None => Ok(Vec::new()),
            Some(v) => v
                .as_array()
                .ok_or(format!("{key} must be a list of strings"))?
                .iter()
                .map(|x| {
                    x.as_str()
                        .map(str::to_string)
                        .ok_or(format!("{key} must be a list of strings"))
                })
                .collect(),
        }
    };
    for p in list("profiles")? {
        a.extend(["--profile".into(), p]);
    }
    a.extend([
        "clip".into(),
        "--json".into(),
        "--out".into(),
        out.display().to_string(),
        "--song".into(),
        s(args, "song")?.to_string(),
    ]);
    if let Some(v) = args.get("at") {
        let v = v
            .as_f64()
            .filter(|v| *v >= 0.0)
            .ok_or("at must be a song time in seconds")?;
        a.extend(["--at".into(), v.to_string()]);
    }
    if let Some(v) = args.get("seconds") {
        let v = v
            .as_f64()
            .filter(|v| (0.5..=600.0).contains(v))
            .ok_or("seconds must be 0.5 to 600")?;
        a.extend(["--seconds".into(), v.to_string()]);
    }
    if let Some(v) = args.get("fps") {
        let v = v
            .as_u64()
            .filter(|v| [30, 60].contains(v))
            .ok_or("fps must be 30 or 60")?;
        a.extend(["--fps".into(), v.to_string()]);
    }
    if let Some(v) = opt_s(args, "size") {
        if !["1920x1080", "1280x720"].contains(&v) {
            return Err("size must be 1920x1080 or 1280x720".into());
        }
        a.extend(["--size".into(), v.to_string()]);
    }
    for sp in list("speeds")? {
        sp.parse::<stepcraft_config::SpeedMod>().map_err(err)?;
        a.extend(["--speed".into(), sp]);
    }
    for m in list("mods")? {
        stepcraft_config::Modifiers::parse_list(&m)?;
        a.extend(["--mods".into(), m]);
    }
    if let Some(v) = opt_s(args, "chart") {
        a.extend(["--chart".into(), v.to_string()]);
    }
    if let Some(v) = opt_s(args, "background") {
        if !["song", "none"].contains(&v) {
            return Err("background must be song or none".into());
        }
        a.extend(["--background".into(), v.to_string()]);
    }
    if opt_b(args, "mute") == Some(true) {
        a.push("--mute".into());
    }
    Ok(a)
}

fn clip_record(store: &ConfigStore, args: &Value) -> R {
    let out = resolve(store, s(args, "out")?);
    let cmd = clip_args(store.dir(), &out, args)?;
    let exe = game_exe();
    let o = std::process::Command::new(&exe)
        .args(&cmd)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("couldn't run {}: {e}", exe.display()))?;
    if !o.status.success() {
        let stderr = String::from_utf8_lossy(&o.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(8).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(format!("clip failed: {}", tail.join("\n")));
    }
    let stdout = String::from_utf8_lossy(&o.stdout);
    let report: Value = stdout
        .lines()
        .rev()
        .find_map(|l| {
            serde_json::from_str::<Value>(l)
                .ok()
                .filter(|v| v.get("clip").is_some())
        })
        .ok_or("clip printed no report")?;
    Ok(report)
}

fn launcher_json(l: &Launcher) -> Value {
    let mut v = json!(l);
    v["range_label"] = json!(l.range_label());
    v
}

/// Presets in main-menu order, top to bottom (hardest first; the easiest
/// sits at the bottom), plus the play modes the tiles offer.
fn launcher_list(store: &ConfigStore) -> Value {
    let launchers: Vec<Value> = store
        .launchers_sorted()
        .iter()
        .rev()
        .map(|l| launcher_json(l))
        .collect();
    let ls = &store.settings().launcher;
    let modes: Vec<Value> = ls
        .visible_modes()
        .into_iter()
        .map(|m| json!({ "mode": m, "label": m.label() }))
        .collect();
    json!({
        "launchers": launchers,
        "order": "top to bottom as shown in the main menu: hardest first (by nominal, min, max, then speed; xN counts as N x 150 and beats an equal CN)",
        "modes": modes,
        "default_mode": ls.default_mode,
        "default_preset": store.default_launcher().name
    })
}

fn parse_launcher(args: &Value) -> Result<Launcher, String> {
    let v = args.as_object().cloned().unwrap_or_default();
    let l: Launcher = serde_json::from_value(Value::Object(v)).map_err(err)?;
    l.validate()?;
    Ok(l)
}

fn parse_enum<T: serde::de::DeserializeOwned>(what: &str, s: &str) -> Result<T, String> {
    let key = s.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    serde_json::from_value(json!(key)).map_err(|_| format!("unknown {what} {s:?}"))
}

fn parse_hex16(v: &Value, what: &str) -> Result<u16, String> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .ok_or_else(|| format!("{what} out of range")),
        Value::String(s) => {
            let t = s.trim().trim_start_matches("0x").trim_start_matches("0X");
            u16::from_str_radix(t, 16).map_err(|_| format!("{what} {s:?} is not a 4-digit hex id"))
        }
        _ => Err(format!(
            "{what} must be a hex string like \"03EB\" or a number"
        )),
    }
}

fn parse_device(v: &Value) -> Result<DeviceKey, String> {
    let kind = v
        .get("kind")
        .and_then(Value::as_str)
        .ok_or("device.kind is required")?;
    match kind.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
        "keyboard" => Ok(DeviceKey::Keyboard),
        "hid" => Ok(DeviceKey::Hid {
            vid: parse_hex16(v.get("vid").ok_or("device.vid is required")?, "vid")?,
            pid: parse_hex16(v.get("pid").ok_or("device.pid is required")?, "pid")?,
            instance: v.get("instance").and_then(Value::as_str).map(String::from),
        }),
        "x_input" | "xinput" => {
            let slot = v
                .get("slot")
                .and_then(Value::as_u64)
                .filter(|s| *s < 4)
                .ok_or("device.slot must be 0-3")?;
            Ok(DeviceKey::XInput { slot: slot as u8 })
        }
        other => Err(format!(
            "unknown device kind {other:?} (keyboard, hid, x_input)"
        )),
    }
}

fn parse_control(v: &Value) -> Result<Control, String> {
    if let Some(k) = v.get("key").and_then(Value::as_str) {
        return Ok(Control::Key(k.to_string()));
    }
    if let Some(b) = v.get("button") {
        let n = b
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| *n >= 1)
            .ok_or("control.button must be >= 1")?;
        return Ok(Control::Button(n));
    }
    if let Some(p) = v.get("pad").and_then(Value::as_str) {
        return Ok(Control::Pad(parse_enum("pad button", p)?));
    }
    // Also accept the stored form {"type": "...", "id": ...}.
    serde_json::from_value(v.clone())
        .map_err(|_| "control must be {\"key\":..}, {\"button\":..} or {\"pad\":..}".to_string())
}

fn parse_binding(args: &Value) -> Result<PlayerBinding, String> {
    let player = args
        .get("player")
        .and_then(Value::as_u64)
        .filter(|p| (1..=4).contains(p))
        .ok_or("player must be 1-4")? as u8;
    let layer: BindingLayer = parse_enum("layer", opt_s(args, "layer").unwrap_or("game"))?;
    let action: Action = parse_enum("action", s(args, "action")?)?;
    let device = parse_device(args.get("device").ok_or("device is required")?)?;
    let control = parse_control(args.get("control").ok_or("control is required")?)?;
    Ok(PlayerBinding {
        player,
        layer,
        action,
        binding: Binding { device, control },
    })
}

fn bindings_list(store: &ConfigStore, args: &Value) -> R {
    let player = args.get("player").and_then(Value::as_u64);
    let layer: Option<BindingLayer> = opt_s(args, "layer")
        .map(|l| parse_enum("layer", l))
        .transpose()?;
    let action: Option<Action> = opt_s(args, "action")
        .map(|a| parse_enum("action", a))
        .transpose()?;
    let items: Vec<&PlayerBinding> = store
        .bindings()
        .bindings
        .iter()
        .filter(|b| player.is_none_or(|p| u64::from(b.player) == p))
        .filter(|b| layer.is_none_or(|l| b.layer == l))
        .filter(|b| action.is_none_or(|a| b.action == a))
        .collect();
    Ok(json!({ "count": items.len(), "bindings": items }))
}
