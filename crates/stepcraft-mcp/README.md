# stepcraft-mcp

A [Model Context Protocol](https://modelcontextprotocol.io) server for StepStream.
It lets a local agent (Claude Desktop, Claude Code, ...) read and change every
StepStream setting, launcher preset, input binding and profile entry, and
export/import `.stepcraft` bundles. It is a thin layer over the one config API
in `stepcraft-config`, so changes are validated the same way as in the game and
launcher GUI, saved atomically, and picked up live by a running game.

- Transport: newline-delimited JSON-RPC 2.0 over stdin/stdout. Logs go to stderr.
- Protocol: `initialize` handshake (`2024-11-05` to `2025-11-25`) and the
  stateless `2026-07-28` lifecycle (`server/discover` plus per-request `_meta`).
- Localhost HTTP transport: not built yet (the `mcp.http_enabled` / `mcp.http_port`
  settings are reserved for it).

## Build

```sh
cargo build --release -p stepcraft-mcp
# binary: target/release/stepcraft-mcp (stepcraft-mcp.exe on Windows)
```

## Usage

```text
stepcraft-mcp [--config-dir <path>]
```

The config dir defaults to `$STEPCRAFT_HOME`, else the OS config directory for
`STEPcraft` (`%APPDATA%\STEPcraft\config` on Windows, `~/.config/stepcraft` on Linux).
Missing config files are created with defaults.

## Claude Code

```sh
claude mcp add stepcraft -- stepcraft-mcp
# or with an explicit config dir
claude mcp add stepcraft -- stepcraft-mcp --config-dir "C:\Games\StepStream\config"
```

Use the full path to the binary if it isn't on your `PATH`.

## Claude Desktop

Add to `claude_desktop_config.json` (Settings > Developer > Edit Config):

```json
{
  "mcpServers": {
    "stepcraft": {
      "command": "C:\\Games\\StepStream\\stepcraft-mcp.exe",
      "args": ["--config-dir", "C:\\Games\\StepStream\\config"]
    }
  }
}
```

Restart Claude Desktop afterwards. `args` can be omitted to use the default config dir.

## Tools

Every tool has a JSON input schema and `readOnlyHint` / `destructiveHint` /
`idempotentHint` annotations. Results are JSON (as text content and `structuredContent`).

| group | tools |
|---|---|
| settings | `settings_get`, `settings_set`, `settings_list`, `config_schema` |
| launchers | `launcher_list`, `launcher_create`, `launcher_update`, `launcher_delete`, `launcher_duplicate`, `profiles_join`, `profile_split` |
| input bindings | `bindings_list`, `binding_add`, `binding_remove` |
| profile | `favorites_list`, `favorite_add`, `favorite_remove`, `collections_list`, `collection_add`, `collection_remove`, `scores_get` |
| portability | `bundle_export`, `bundle_inspect`, `bundle_import` |
| pack optimizer | `optimizer_packs`, `optimizer_start`, `optimizer_status`, `optimizer_cancel`, `optimizer_apply`, `optimizer_discard` |
| game (need the running game) | `game_launch_profile`, `game_quit`, `game_screenshot`, `game_state`, `input_devices`, `input_live`, `songs_list`, `songs_rescan`, `calibration_run` |

The game tools answer "not available until the game is running" from the
standalone binary; the game provides them by embedding the server with a
`GameControl` implementation.

The pack optimizer tools run the job in the server's own process (FFmpeg as a
separate program, found next to the binary, at `STEPCRAFT_FFMPEG` or on PATH).
`optimizer_start` writes a copy beside the pack and never touches the pack;
`optimizer_apply` swaps the copy in and keeps the original under
`.stepcraft-originals/<date>/`, then asks a running game to rescan. A game that
embeds the server passes its own jobs with `with_optimizer(...)` so Settings and
MCP share one job.

### Paths

`settings_list` returns every settable path with its type, allowed values or
range, current value and description. Examples:

- `settings.audio.global_offset_ms`: this machine's value (per-machine values
  are stored per platform: `windows`, `linux`, `android`)
- `settings.machine.android.video.quality`: another platform's value
- `settings.gameplay.double_tap_ms`
- `settings.launcher.menu_style` (`modern` or `traditional`)
- `settings.launcher.default_speed_p1` (`p2`-`p4` too; xN or CN)
- `launchers.C450.nominal` (1-99; `min` <= `nominal` <= `max`)
- `settings.optimizer.video` (`keep`, `strip`, `h264`, `av1`), `settings.optimizer.images_webp`, `settings.optimizer.audio_opus`

### Example prompts

- "Set my global offset to -12 ms."
- "Make a 2P DOUBLE preset at C400, nominal 8, min 6, max 9."
- "Bind button 3 of my L-TEK pad (03EB:8041) to Up for player 2."
- "Export everything including songs to D:\\backup.stepcraft."
- "Optimize my DDR Extreme pack for the Pi (H.264), then use the copy if it saved more than half."

## Embedding

```rust,ignore
use std::sync::{Arc, Mutex};
let store = Arc::new(Mutex::new(stepcraft_config::ConfigStore::open_default()?));
let mut server = stepcraft_mcp::McpServer::shared(store.clone()).with_game(Box::new(my_game_hooks));
// feed lines from any transport:
if let Some(reply) = server.handle_line(&line) { /* send reply */ }
```

## License

MIT.
