# STEPcraft

A clean, arcade-friendly 4-panel dance game, built from scratch in Rust.
Part of the "craft" suite. MIT licensed; bundled fonts and the Cyber note skin
keep their own licences and credits (see [NOTICE](NOTICE)).

- Boots straight to a song wheel from a launcher preset (C450, 1X, C150...).
- Difficulty-range wheel (min / nominal / max) that finds songs at your level fast.
- Stable input: dance pads locked by USB VID/PID, XInput by slot, keyboard always on.
  XInput controllers never displace a DirectInput dance pad or the keyboard (and the
  other way round); don't put dance pads in XInput mode.
- Several song folders (local, Dropbox, Google Drive...); a song found twice is shown once.
- Best scores per preset and machine records, shown on the wheel and the results.
- Player colours (P1 pink, P2 blue, P3 green, P4 amber), every theme colour and the
  note skin ("cyber" by LightningXCE by default; "flat" and "classic" selectable) are
  plain config.
- Drop-in theme parts: StepMania 5 / ITGmania / OutFox dance note skins (per player),
  judgment sheets, fonts and backgrounds from folders in the config dir.
- Cabinet and pad lights: StepMania SextetStream (file, pipe or serial), WLED and
  E1.31 / sACN.
- Built-in MCP server so a local agent can change anything.
- One-file `.stepcraft` export/import of settings (and songs) across machines.

See [docs/SPEC.md](docs/SPEC.md) for the full spec.

| Launcher (Locked) | Launcher (Unlocked) | New preset |
|---|---|---|
| ![launcher-locked](docs/screenshots/launcher-locked.png) | ![launcher-unlocked](docs/screenshots/launcher-unlocked.png) | ![new-preset](docs/screenshots/new-preset.png) |

| Settings | Controls (with the XInput note) | Settings: display |
|---|---|---|
| ![settings](docs/screenshots/settings.png) | ![controls](docs/screenshots/controls.png) | ![settings-display](docs/screenshots/settings-display.png) |

| Song wheel | Song wheel, 2 players (P2 picked HARD with Down) | 2 players joining |
|---|---|---|
| ![wheel](docs/screenshots/wheel.png) | ![wheel-2p](docs/screenshots/wheel-2p.png) | ![launcher-2p-join](docs/screenshots/launcher-2p-join.png) |

| Gameplay, 1 player (Cyber) | Gameplay, 2 players | Gameplay, 3 players |
|---|---|---|
| ![gameplay-1p](docs/screenshots/gameplay-1p.png) | ![gameplay-2p](docs/screenshots/gameplay-2p.png) | ![gameplay-3p](docs/screenshots/gameplay-3p.png) |

| Gameplay, 4 players | Note skins (cyber, flat, classic; every quantization) | Settings: theme & colours |
|---|---|---|
| ![gameplay-4p](docs/screenshots/gameplay-4p.png) | ![noteskin](docs/screenshots/noteskin.png) | ![settings-theme](docs/screenshots/settings-theme.png) |

| Results | Results, 2 players | Settings: lights |
|---|---|---|
| ![results](docs/screenshots/results.png) | ![results-2p](docs/screenshots/results-2p.png) | ![settings-lights](docs/screenshots/settings-lights.png) |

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
stepcraft coinops --out DIR [--profile C450 ...] [--seconds 30] [--fps 30|60]
                  [--size 1920x1080|1280x720] [--song "Pack/Song"] [--logos-only]
```
`stepcraft coinops` writes, for every launcher preset (or those given with
`--profile`), a front-end logo `STEPcraft <preset>.png` (1200x450, transparent: the
logo with the speed mod and MIN-MAX range, the layout of `brand/stepcraft_brand.py`)
and `STEPcraft <preset>.mp4`: 30 s of the preset playing a song on autoplay from its
preview point, H.264 / yuv420p with the song's audio. The video is rendered offscreen
(no window; needs a GPU or a software Vulkan / GL driver) at a fixed frame rate, so it
is smooth whatever the machine's speed, and encoded by FFmpeg (next to `stepcraft`, on
`PATH` or `STEPCRAFT_FFMPEG`; run as a separate program, never linked) with the
first H.264 encoder it has: libx264, NVENC, Quick Sync, AMF, Media Foundation,
VideoToolbox or OpenH264. Each preset plays a song from its range picked by its name
(the same one every time) unless `--song` names one. Also in Settings > Display
("CoinOps logos and 30 s videos", into `<config>/CoinOps`) and as the MCP tool
`coinops_export`.

`stepcraft shortcuts` makes two launchers with the STEPcraft icon that run the game
with `--locked` or `--unlocked` (plus `--config-dir` if you gave one): `.lnk` files on
the desktop and in the Start menu on Windows (via PowerShell), `.desktop` files in
the applications menu and on the desktop elsewhere.

Song folders come from `settings.machine.<platform>.library.song_roots` plus any
`--songs`; add several (a Dropbox or Google Drive folder works like any other) in
Settings > Songs or with the MCP tools `song_roots_list` / `song_roots_add` /
`song_roots_remove`. A song that is in two folders (same simfile, or same pack, title,
artist and charts) is shown once, from the folder listed first. A song's audio is its
`#MUSIC` file (any letter case), else the first audio file in its folder, as in
StepMania; songs with no audio at all (e.g. a clone of a pack without its `.opus`
files) are left off the wheel and counted in the Settings > Songs header ("N missing
audio"), with a warning per song in the log. Turn that off with
`settings.library.hide_songs_without_audio = false` (Settings > Songs, "Songs without
audio"). A song whose audio can't be decoded is never played silently: the game says
"Couldn't play this song's audio" and goes back to the wheel. The first scan is cached in `song-cache.json` in the config folder, so
later boots open the wheel instantly. Config changes (from the MCP server, the
Settings screen or by hand) are picked up within a second. F11 toggles fullscreen.

### Controls
Defaults: arrows / WASD, Enter = Start, Esc = Back (pads and gamepads per the
bindings). Back + Start quits from anywhere.

- **Launcher:** Up/Down picks a preset (easiest at the bottom), Left/Right the play
  mode, Start goes (or click a preset, then click its play-mode tile). In a multiplayer mode players join one after another: P1's
  Start (or one click on a preset) is P1's pick, then a "P2 pick your preset"
  prompt in P2's colour asks for the next one, and so on. Whoever's turn it is
  can use any controller or the mouse; picked rows show "P1 ✓" markers; Back or
  right click undoes the last pick. Unlocked only: hold Start on a preset to edit
  it, hold Back then press Left, Up, Down within 10 s to delete it (any preset,
  the built-in ones too, except the last one left), "+ New preset" at the bottom, and the Settings button.
- **Song wheel** (pad, keyboard and XInput alike): Left/Right change song (hold to
  repeat), Up/Down change your difficulty (Up easier, Down harder), Up+Down
  together jumps to the next group, Left+Right together (or Tab / L3) shows all
  songs (out-of-range ones dimmed), PageUp/PageDown or XInput RT/LT shift the
  difficulty range by one, LB/RB change group, R3 picks a random song, Start
  plays, Back returns to the launcher (it quits when started with `--profile`).
  In multiplayer Player 1 drives the wheel and each player's Up/Down changes
  their own difficulty.
- **In a song:** tap Start to pause, hold Start 3 s or press Back to leave. The
  top bar shows the time left; each player's accuracy % floats over their arrows
  (Settings > Display can move it below the arrows or hide it). In 1 player the
  right panel shows score, PACE (the % you are on course for), BEST (your best for
  this preset) and EX (ITG-style score), judgment counts, combo, holds and life.
- **Results:** Start goes to the next song (the wheel), Back to the launcher; after
  20 s it goes back to the wheel by itself. Each player's score is saved as the best
  for their preset (shown as BEST on the wheel); beating every preset's best is a
  NEW RECORD. `scores_get` over MCP reads both.
- **Settings (Unlocked):** Up/Down picks a section, Right / Start opens it;
  inside, Up/Down picks a row, Left/Right changes it, Start presses buttons,
  removes a binding or starts "+ Add" (press the new button or key within 6 s).
  Sections: controls (P1-P4, Game / Menu layer), timing offset, display
  (fullscreen, vsync, resolution, quality, song background, accuracy % position), audio (device, buffer, global and
  visual offset), songs (folders: add by typing a path, move up / down, remove,
  rescan), theme (note skin, player colours and every theme colour as hex), mouse
  & spinner. Timing offset opens the offset tester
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

Raw HID pads (Windows): `input.raw_hid = true` (Settings > Controls "Read pads with
raw HID", or MCP `settings_set`; off by default, applies at once) reads dance pads
and other HID joysticks through Raw Input instead of SDL: pads SDL doesn't list are
found, two identical pads are told apart by USB port, and presses are timestamped
when Windows delivers them. XInput controllers and gamepads SDL maps (PlayStation,
8BitDo...) stay with SDL, and no device is ever read by both. Button numbers are
the same either way, so bindings carry over. `stepcraft-input-probe --raw-hid`
lists what each side reads.

### Theme, player colours and note skins
All colours are config (hot-reloaded, also from MCP with `settings_set` or the
`theme_get` / `theme_set` shortcuts):
```toml
[gameplay]
noteskin = "cyber"        # or "flat" ("cel" still loads as flat), "classic" or a skin folder name
noteskin_p2 = "Metal"     # optional per player (p2..p4); unset = player 1's

[theme]
judgment = "Love"         # a sheet from <config>/Judgments (unset = built-in text)

[theme.fonts]
heading = "Righteous-Regular.ttf"   # from <config>/Fonts: bold titles and labels
body = "Lato-Regular.ttf"           # regular text
numbers = "Bebas-Regular.ttf"       # speeds and big numbers (Titan One by default)

[video]
song_background = "videos_or_visualizer"  # or "videos_or_images", "visualizer_only"
accuracy_position = "above"               # or "below", "hidden"

[theme.players]
p1 = "#EC008C"            # pink
p2 = "#3FA9FF"            # blue
p3 = "#2ED18A"            # green
p4 = "#FFB21A"            # amber

[theme.colors]
background = "#07070B"
accent = "#EC008C"        # selection / focus (the logo pink)
text = "#FFFFFF"
judgment_miss = "#EF4B3A"
life_normal = "#4AD8FF"
# ... `stepcraft mcp` -> settings_list prefix "settings.theme" lists all of them
```
The default "cyber" skin is LightningXCE's Cyber note skin from ITGmania, bundled
unchanged in `assets/noteskins/cyber/` (credits and licence notes in its
`CREDITS.md` and in [NOTICE](NOTICE)); STEPcraft renders its MilkShape models and
animated textures itself the way StepMania does (depth buffer and alpha test: hollow
neon outlines, untinted silver receptors), baking them into sprite atlases at
startup, and a test compares the result with a screenshot of the real skin. "flat"
(formerly "cel") is STEPcraft's own procedural, flat design (thick dark outline,
flat quantization colour, one highlight band) and "classic" its gradient variant.
`cargo run -p stepcraft-render --example noteskin_sheet -- out.png` renders all
three. The `assets/` folder is found next to the executable (or in the repo when
run with cargo), like the fonts.

### Drop-in theme parts (skins, judgments, fonts, backgrounds)
Put parts of other themes in the config dir (`--config-dir`, `$STEPCRAFT_HOME`, or
the OS config dir: `%APPDATA%\STEPcraft\config` on Windows, `~/.config/stepcraft`
on Linux; Settings > Theme shows the exact path); Settings > Theme and MCP
(`noteskins_list`, `theme_parts_list`) list them:
```text
<config dir>/
  NoteSkins/dance/<name>/   StepMania 5 / ITGmania / OutFox dance note skins
                            (metrics.ini, NoteSkin.lua, textures, .txt models)
  Judgments/                judgment sheets: "Love 1x6.png", "ITG 2x6 (doubleres).png"
                            (6 rows Marvelous..Miss; 2 columns = early / late)
  Fonts/                    .ttf / .otf files for theme.fonts.heading / body / numbers
  Backgrounds/              .png / .jpg / .webp shown when a song has no background
                            ("Videos or images" mode; picked by song title)
```
To use the skins of an existing install without copying, add its folder to
`settings.library.noteskin_dirs` (per machine), e.g.
`["C:/Games/ITGmania/NoteSkins"]`. Skins are read directly, without running Lua:
metrics, element redirects and the simple `Def.Sprite` / `LoadActor` Lua files are
understood; anything the loader can't follow (Lua logic, missing parts) comes from
the skin's fallback skin, then StepMania's `common` / `default` if present, then
the bundled Cyber, and is listed as a warning under the preview. These files stay
yours: they are never bundled or exported with the game.

### Lights
Cabinet lights (marquee, bass) and pad lights (arrows, Start) follow the notes in
songs (lit `ahead_ms` before each note), the beat, menus (a marquee chase) and
presses. Configure outputs per machine in Settings > Lights (with a test pattern) or
in `settings.toml`:
```toml
[machine.windows.lights]
enabled = true
ahead_ms = 50

[[machine.windows.lights.drivers]]
kind = "sextet_serial"          # StepMania SextetStream to a LitBoard / Arduino
port = "COM3"
baud = 115200

[[machine.windows.lights.drivers]]
kind = "sextet_file"            # or a file / named pipe, like StepMania's
path = '\\.\pipe\StepMania-Lights-SextetStream'

[[machine.windows.lights.drivers]]
kind = "wled"                   # WLED UDP realtime (drgb or warls)
host = "192.168.1.50"
leds = 60
map = [ { light = "p1_left", start = 0, count = 15 },
        { light = "marquee_ul", start = 15, count = 15, color = "#FF0000" } ]

[[machine.windows.lights.drivers]]
kind = "e131"                   # E1.31 / sACN; no host = multicast
universe = 1
leds = 170
```
Light names: `marquee_ul/ur/ll/lr`, `bass_l/r`, `p1_left/down/up/right/start` .. `p4_*`.
Without a `map`, the marquee, bass and pads 1-2's arrows share the strip evenly. LED
colours are the player colours (pads), the theme accent (marquee) and accent 2 (bass).
MCP: `lights_status`, `lights_test`.

Song background: "Videos or visualizer" (default) plays the song's video, else the
visualizer; "Videos or images" plays the video, else shows the background
image (the visualizer when it has neither); "Visualizer only" never plays video. The
video is the first `#BGCHANGES` entry naming a video file in the song folder (from its
beat, at its rate), else a `#BACKGROUND` video, else the first video file in the
folder (mp4, avi, mpg, mkv, webm, mov, wmv, flv, ogv...). It is decoded by FFmpeg
(found like the pack optimizer finds it) to 1280x720 at 30 fps, darkened like the
images, kept in sync with the music (late frames are dropped, early ones held) and
looped if shorter than the song. Low quality tier never plays video; without FFmpeg,
or for a video that won't decode, the fallback is shown (logged once).

Visualizer: on the High tier STEPcraft uses projectM (MilkDrop presets) when it is
installed, else its built-in lines. projectM is optional and LGPL, so it is a
separate download: put `projectM-4.dll` and `glew32.dll` next to `stepcraft.exe`
(Linux: `libprojectM-4.so` next to the binary, or set `STEPCRAFT_PROJECTM`), and
`.milk` presets (e.g. projectM's "Cream of the Crop" pack) in
`<config>/Visualizer/`. A `curated.txt` there picks which presets play; without
one the lighter half is used. Settings > Display: Visualizer, Visualizer presets
(curated / all), Shuffle presets, Preset length. Both the visualizer and song
backgrounds are darkened by a tone map driven by the preset's background
brightness. Details: docs/SPEC.md "Backgrounds and visualizer".

Song art: banners, backgrounds and jackets load PNG, JPEG, WebP (lossy and
lossless), GIF (first frame) and BMP; `*banner*` / `*bn*` images are picked up when
a simfile names none. In songs the background is darkened by a tone map driven by
the preset's background brightness (new presets default to 50%).

Audio: OGG Vorbis/Opus, MP3, MP1/MP2, FLAC, WAV, AIFF, CAF, M4A (AAC/ALAC) and
WebM/MKV. Opus uses libopus, built from source (needs CMake, like SDL3); it is the default
`opus` feature, so `--no-default-features --features bundled` builds without it.

## Layout
- `crates/` Rust workspace (chart, gameplay, config, input, audio, render, mcp, lights, game)
- `brand/` the STEPcraft logo: `STEPcraft-logo.designcraft` (DesignCraft source) and
  its export `out/STEPcraft-logo.png`, which the game loads at runtime (found like the
  fonts: next to the executable in `images/` or `brand/out/`, else the repo) for the
  launcher header and the small logo on the wheel, Settings, Results and pause
  screens, drawn from Lanczos mip levels so it stays crisp at any size. The app icon
  and favicon are in `out/icons/` (see "Branding" in docs/SPEC.md): `build.rs` embeds
  `STEPcraft.ico` in `stepcraft.exe` (needs `windres` from mingw-w64, or `rc.exe`
  from the Windows SDK for MSVC; without one the exe just has no icon), and the
  window and Linux shortcut icons use `STEPcraft-icon-1024.png`. A packaged build
  ships `brand/out` as `images/` (with `images/icons/`) next to the executable. `stepcraft_brand.py` makes front-end
  (CoinOps) launcher logos from it (`stepcraft coinops` draws the same layout). Bauhaus 93 and Freestyle Script are Microsoft
  fonts and are never committed.
  The UI font is Inter (`brand/fonts/Inter-*.otf`, Regular to Black, Latin / Greek /
  Cyrillic subsets, SIL OFL 1.1, `OFL-Inter.txt`); speeds and big numbers use Titan
  One (OFL), standing in for Bauhaus 93.
