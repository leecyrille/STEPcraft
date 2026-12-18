# STEPcraft

A clean, arcade-friendly 4-panel dance game, built from scratch in Rust.
Part of the "craft" suite. MIT licensed.

- Boots straight to a song wheel from a launcher preset (C450, 1X, C150...).
- Difficulty-range wheel (min / nominal / max) that finds songs at your level fast.
- Stable input: dance pads locked by USB VID/PID, XInput by slot, keyboard always on.
- Built-in MCP server so a local agent can change anything.
- One-file `.stepcraft` export/import of settings (and songs) across machines.

See [docs/SPEC.md](docs/SPEC.md) for the full spec.

| Preset picker | Song wheel | Song wheel, 2 players |
|---|---|---|
| ![menu](docs/screenshots/menu.png) | ![wheel](docs/screenshots/wheel.png) | ![wheel-2p](docs/screenshots/wheel-2p.png) |

| Gameplay | Results |
|---|---|
| ![gameplay](docs/screenshots/gameplay.png) | ![results](docs/screenshots/results.png) |

(Captured with `--autoplay` on the generated test songs: `stepcraft gen-test-song DIR`.)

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
stepcraft                          # main-menu preset picker
stepcraft --profile C450           # straight to the song wheel with the C450 preset
stepcraft --profile 1X --songs D:\Songs --windowed
stepcraft --mode 2p --profile C450 --profile 1X   # 2 players, one preset each
stepcraft gen-test-song DIR        # a few test songs (banners in several shapes)
stepcraft --autoplay --profile C450 --screenshot-after 10 --screenshot-path shot.png --quit-after 12
stepcraft export backup.stepcraft [--songs]
stepcraft import backup.stepcraft [--override-machine]
stepcraft mcp                      # MCP server on stdio (config tools)
```
Song folders come from `settings.machine.<platform>.library.song_roots` plus any
`--songs`. The first scan is cached in `song-cache.json` in the config folder, so
later boots open the wheel instantly. Config changes (from the MCP server or by
hand) are picked up within a second. F11 toggles fullscreen.

Controls (defaults): arrows / WASD, Enter = Start, Esc = Back. Main menu: Up/Down
picks a preset (easiest at the bottom), Left/Right changes the play mode; in
multiplayer each player then picks their own preset. On the wheel:
Up/Down scroll, double-tap Up/Down shifts the difficulty range, Up+Down together
jumps to the next group, LB/RB change group, R3 picks a random song, Tab / L3 shows
all songs (out-of-range ones dimmed). In multiplayer, Player 1 drives the wheel and
each player's Left/Right changes their own difficulty. In a song: tap Start to
pause, hold Start 3 s or press Back to leave, Back + Start quits.

Audio: OGG Vorbis/Opus, MP3, MP1/MP2, FLAC, WAV, AIFF, CAF, M4A (AAC/ALAC) and
WebM/MKV. Opus uses libopus, built from source (needs CMake, like SDL3); it is the default
`opus` feature, so `--no-default-features --features bundled` builds without it.

## Layout
- `crates/` Rust workspace (chart, gameplay, config, input, audio, render, mcp, game)
- `brand/` logo generator and sources. Bauhaus 93 and Freestyle Script are Microsoft
  fonts and are never committed; the generator falls back to the bundled OFL fonts.
