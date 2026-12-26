# stepcraft-pack-optimizer

Makes a smaller copy of a StepMania-style song pack (or a whole Songs folder).
The input is never changed; everything goes to a new folder, with a
`stepcraft-optimize-report.json` describing every file.

```
stepcraft-pack-optimizer scan  "C:\Songs\My Pack"
stepcraft-pack-optimizer optimize "C:\Songs\My Pack" "D:\Optimized\My Pack" --profile low-end
```

## Profiles

| Profile | Audio | Video | Images | For |
|---|---|---|---|---|
| `pc` | Opus 128k | AV1, up to 1080p | WebP, full size | Gaming / recent PCs |
| `low-end` (default) | Opus 128k | H.264, up to 720p | WebP, max 1920 px | Raspberry Pi 4, Fire TV / Android TV, older PCs |
| `static` | Opus 112k | Stripped (a still image replaces each video) | WebP, max 1280 px | Smallest size; static backgrounds |
| `stepmania` | Ogg Vorbis | H.264, up to 720p | unchanged | Packs that must still load in StepMania 5 / ITGmania |

Every setting can be overridden: `--audio opus|vorbis|keep`, `--audio-kbps`,
`--video keep|strip|h264|av1`, `--video-max-height`, `--video-crf`,
`--images webp|keep`, `--image-quality`, `--image-lossless`,
`--image-max-dim` (0 = no limit), `--jobs`, `--always-convert`.

## Sync correction

Charts were synced by ear against how StepMania played the original file.
StepMania's MP3 reader does not trim LAME's encoder/decoder delay (about
25 ms) and plays a CBR file's Info frame as 1152 samples of silence (about
26 ms more). Opus and FFmpeg trim both, so a converted MP3 plays 25 to 51 ms
earlier. The optimizer decodes the original the way StepMania does and the
new file the way StepStream does, lines them up by cross-correlation, and
moves every `#OFFSET` (song and per-chart) by the measured amount, to a
fraction of a millisecond. OGG and WAV sources measure as 0 ms and are left
alone. If the match is weak the offset is not changed and the report warns.
Use `--mp3-reference gapless` for packs synced in a gapless-aware player,
or `--no-sync-fix` to turn this off.

## Safety

- Files named by Lua, XML, BMS/PMS or other non-.sm/.ssc files in a song
  folder keep their names and formats, since those references can't be
  rewritten.
- Sprite sheets (`name 4x4.png`) are never resized.
- If a converted image, video or lossy audio file is not smaller, the
  original is kept (unless `--always-convert`).
- A failed conversion copies the original, so the output pack is always
  complete.

## FFmpeg

FFmpeg runs as a separate program (never linked). It is looked for at
`--ffmpeg`, `STEPCRAFT_FFMPEG`, next to this program, then on `PATH`.
It needs libopus, libwebp, libx264, and libsvtav1 or libaom for AV1; the
gyan.dev and BtbN Windows builds have all of them.

## GUI integration

`--json` prints one JSON event per line (`started`, `media`, `simfile`,
`finished` with the full report). The same events are available from the
library through `optimize(..., progress)`.
`optimize_with_cancel(..., cancel)` stops early when the flag is set (running
FFmpeg processes are killed).

The `job` module is what the game (Settings > Optimize packs) and the MCP
server use: `job::Manager` runs one job at a time on a worker thread with
live progress (`status()`: files and bytes so far, per song folder), `cancel`,
then `apply` (the pack moves to `.stepcraft-originals/<date>/<Pack>` and the
copy from `.stepcraft-optimizer/<Pack>` takes its place) or `discard`. See
docs/SPEC.md, "Song pack optimizer".
