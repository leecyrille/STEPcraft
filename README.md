# STEPcraft

A clean, arcade-friendly 4-panel dance game, built from scratch in Rust.
Part of the "craft" suite. MIT licensed.

- Boots straight to a song wheel from a launcher preset (C450, 1X, C150...).
- Difficulty-range wheel (min / nominal / max) that finds songs at your level fast.
- Stable input: dance pads locked by USB VID/PID, XInput by slot, keyboard always on.
- Built-in MCP server so a local agent can change anything.
- One-file `.stepcraft` export/import of settings (and songs) across machines.

See [docs/SPEC.md](docs/SPEC.md) for the full spec.

## Build
```
cargo build --release
cargo run -p stepcraft -- --profile C450
```

## Layout
- `crates/` Rust workspace (chart, gameplay, config, input, audio, render, mcp, game)
- `brand/` logo generator and sources. Bauhaus 93 and Freestyle Script are Microsoft
  fonts and are never committed; the generator falls back to the bundled OFL fonts.
