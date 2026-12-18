# STEPcraft

A clean, arcade-friendly 4-panel dance game, built from scratch in Rust.
Part of the "craft" suite. MIT licensed.

- Boots straight to a song wheel from a launcher preset (C450, 1X, C150...).
- Difficulty-range wheel (min / nominal / max) that finds songs at your level fast.
- Stable input: dance pads locked by USB VID/PID, XInput by slot, keyboard always on.
- Player colours (P1 pink, P2 blue, P3 green, P4 yellow), every theme colour and the
  note skin (flat "cel" by default, "classic" selectable) are plain config.
- Built-in MCP server so a local agent can change anything.
- One-file `.stepcraft` export/import of settings (and songs) across machines.

See [docs/SPEC.md](docs/SPEC.md) for the full spec.

| Launcher (Locked) | Launcher (Unlocked) | New preset |
|---|---|---|
| ![launcher-locked](docs/screenshots/launcher-locked.png) | ![launcher-unlocked](docs/screenshots/launcher-unlocked.png) | ![new-preset](docs/screenshots/new-preset.png) |

| Settings | Controls | Song wheel |
|---|---|---|
| ![settings](docs/screenshots/settings.png) | ![controls](docs/screenshots/controls.png) | ![wheel](docs/screenshots/wheel.png) |

| 2 players joining (P1 picked, P2's turn) | Song wheel, 2 players | Gameplay (cel skin) |
|---|---|---|
| ![launcher-2p-join](docs/screenshots/launcher-2p-join.png) | ![wheel-2p](docs/screenshots/wheel-2p.png) | ![gameplay](docs/screenshots/gameplay.png) |

| Gameplay, 2 players | Note skins (cel and classic, every quantization) | Settings: theme & colours |
|---|---|---|
| ![gameplay-2p](docs/screenshots/gameplay-2p.png) | ![noteskin](docs/screenshots/noteskin.png) | ![settings-theme](docs/screenshots/settings-theme.png) |

| Results |
|---|
| ![results](docs/screenshots/results.png) |

(Captured on the generated test songs, `stepcraft gen-test-song DIR`, with
`--autoplay` and the hidden `--inject` / `--pointer` input scripts.)

## Build
```
cargo build --release
cargo run --release -p stepcraft -- --profile C450 --songs path/to/Songs
```

The game uses SDL3 for its window and input. By default (`bundled` feature) SDL3 is
compiled from source and linked statically, so a plain `cargo build` works on
Windows and Linux as long as **CMake** and a **C compiler** are installed
(Visual Studio Build Tools or MinGW on Windows; `build-essential` plus the X11 /
Wayland dev headers on Linux). To link a system SDL3 instead:
`cargo build -p stepcraft --no-default-features --features opus`.

## Run
```
stepcraft                          # launcher, Locked (the default): presets + play mode only
stepcraft --unlocked               # launcher with + New preset, edit / delete and Settings
stepcraft --profile C450           # straight to the song wheel with the C450 preset
stepcraft --profile 1X --songs D:\Songs --windowed
stepcraft --mode 2p --profile C450 --profile 1X   # 2 players, one preset each
stepcraft shortcuts                # "STEPcraft Locked" / "STEPcraft Unlocked" launchers
stepcraft shortcuts --dir DIR      # ... written into DIR only (--no-desktop, --no-menu)
stepcraft gen-test-song DIR        # a few test songs (banners in several shapes)
stepcraft --autoplay --profile C450 --screenshot-after 10 --screenshot-path shot.png --quit-after 12
stepcraft export backup.stepcraft [--songs]
stepcraft import backup.stepcraft [--override-machine]
stepcraft mcp                      # MCP server on stdio (config tools)
```
`stepcraft shortcuts` makes two launchers with the STEPcraft icon that run the game
with `--locked` or `--unlocked` (plus `--config-dir` if you gave one): `.lnk` files on
the desktop and in the Start menu on Windows (via PowerShell), `.desktop` files in
the applications menu and on the desktop elsewhere.

Song folders come from `settings.machine.<platform>.library.song_roots` plus any
`--songs`. The first scan is cached in `song-cache.json` in the config folder, so
later boots open the wheel instantly. Config changes (from the MCP server, the
Settings screen or by hand) are picked up within a second. F11 toggles fullscreen.

### Controls
Defaults: arrows / WASD, Enter = Start, Esc = Back (pads and gamepads per the
bindings). Back + Start quits from anywhere.

- **Launcher:** Up/Down picks a preset (easiest at the bottom), Left/Right the play
  mode, Start goes. In a multiplayer mode players join one after another: P1's
  Start (or one click on a preset) is P1's pick, then a "P2 pick your preset"
  prompt in P2's colour asks for the next one, and so on. Whoever's turn it is
  can use any controller or the mouse; picked rows show "P1 ✓" markers; Back or
  right click undoes the last pick. Unlocked only: hold Start on a preset to edit
  it, hold Back then press Left, Up, Down within 10 s to delete it (1X can't be
  deleted), "+ New preset" at the bottom, and the Settings button.
- **Song wheel:** Up/Down scroll (hold to repeat), double-tap Up/Down shifts the
  difficulty range, Up+Down together jumps to the next group, LB/RB change group,
  R3 picks a random song, Tab / L3 shows all songs (out-of-range ones dimmed),
  Start plays, Back returns to the launcher (it quits when started with
  `--profile`). In multiplayer Player 1 drives the wheel and each player's
  Left/Right changes their own difficulty.
- **In a song:** tap Start to pause, hold Start 3 s or press Back to leave.
- **Settings (Unlocked):** Up/Down picks a section, Right / Start opens it;
  inside, Up/Down picks a row, Left/Right changes it, Start presses buttons,
  removes a binding or starts "+ Add" (press the new button or key within 6 s).
  Sections: audio (device, buffer, global and visual offset), video (fullscreen,
  vsync, resolution, quality), song folders (type a path, remove, rescan),
  controls (P1-P4, Game / Menu layer), mice & spinner, theme & colours (note
  skin, player colours and every theme colour as hex), and the offset tester
  (tap along to a metronome; the average error suggests a global offset, hold
  Start or click Apply to save it).

### Mouse, trackball and spinner
Everything works with a mouse: click presets, mode tiles, buttons, settings rows
and wheel rows (click selects, click the selected row or double-click to play);
right click is Back. The scroll wheel moves the song wheel one song per notch,
accelerating on fast flicks; horizontal scroll changes group. The cursor hides
after 2 s without moving and during songs.

A trackball or spinner can drive the wheel like an arcade spinner: in Settings >
Mice & spinner mark it (it is matched by USB VID/PID), then set speed, axis and
direction. Its motion then spins the song wheel and launcher with momentum and
never moves the pointer; other mice behave normally. The same list lives in the
config as `input.spin_devices` (also reachable from MCP):
```toml
[[input.spin_devices]]
vid = "046D"
pid = "C408"
speed = 1.0      # rows per 100 counts
axis = "y"       # or "x"
invert = false
```
On Windows the mice are read with Raw Input; on Linux from `/dev/input/event*`
(your user needs to be in the `input` group).

### Theme, player colours and note skin
All colours are config (hot-reloaded, also from MCP with `settings_set` or the
`theme_get` / `theme_set` shortcuts):
```toml
[gameplay]
noteskin = "cel"          # or "classic"

[theme.players]
p1 = "#EC008C"            # pink
p2 = "#3FA9FF"            # blue
p3 = "#2ED18A"            # green
p4 = "#FFD21A"            # yellow

[theme.colors]
background = "#0A0A0E"
accent = "#EC008C"        # selection / focus (the logo pink)
text = "#F4F4F8"
judgment_miss = "#FF4A4A"
life_normal = "#4AD8FF"
# ... `stepcraft mcp` -> settings_list prefix "settings.theme" lists all of them
```
The "cel" skin is STEPcraft's own procedural, flat cel-shaded design (thick dark
outline, flat quantization colour, one highlight band); no ITGmania / StepMania
note-skin art is bundled. `cargo run -p stepcraft-render --example noteskin_sheet --
out.png` renders both skins.

Song art: banners, backgrounds and jackets load PNG, JPEG, WebP (lossy and
lossless), GIF (first frame) and BMP; `*banner*` / `*bn*` images are picked up when
a simfile names none. In songs the background is darkened by a tone map driven by
the preset's background brightness (new presets default to 50%).

Audio: OGG Vorbis/Opus, MP3, MP1/MP2, FLAC, WAV, AIFF, CAF, M4A (AAC/ALAC) and
WebM/MKV. Opus uses libopus, built from source (needs CMake, like SDL3); it is the default
`opus` feature, so `--no-default-features --features bundled` builds without it.

## Layout
- `crates/` Rust workspace (chart, gameplay, config, input, audio, render, mcp, game)
- `brand/` logo generator and sources. Bauhaus 93 and Freestyle Script are Microsoft
  fonts and are never committed; the generator falls back to the bundled OFL fonts.
  `brand/fonts/ArchivoBlack-Regular.ttf` (SIL OFL 1.1, license next to it) is the
  heavy font for difficulty numbers.
