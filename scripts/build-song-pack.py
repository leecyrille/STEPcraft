#!/usr/bin/env python3
"""Build the StepStream Song Pack from its source.

    python3 scripts/build-song-pack.py OUT_DIR [song-id ...]

Renders the songs (crates/stepcraft-songs), encodes them as Ogg Vorbis and writes a
folder per song with an .ssc that has its tempo, offset, preview and section labels,
and notes.json, everything the music plays by beat, to make steps from. Needs cargo
and ffmpeg. The .ssc files have no charts yet.
"""
import json
import pathlib
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
PACK = "StepStream Song Pack"


def ssc(d: dict, sid: str) -> str:
    beat = 60 / d["bpm"]
    labels = ",\n".join(f"{s['beat']:.3f}={s['name'].replace(',', '')}" for s in d["sections"])
    tags = {
        "VERSION": "0.83",
        "TITLE": d["title"],
        "ARTIST": "StepStream",
        "GENRE": d["genre"],
        "CREDIT": "",
        "MUSIC": f"{sid}.ogg",
        "OFFSET": f"{-d['beat0_seconds']:.6f}",
        "SAMPLESTART": f"{d['beat0_seconds'] + d['sample_beat'] * beat:.3f}",
        "SAMPLELENGTH": f"{32 * beat:.3f}",
        "SELECTABLE": "YES",
        "DISPLAYBPM": f"{d['bpm']:.3f}",
        "BPMS": f"0.000={d['bpm']:.3f}",
        "STOPS": "",
        "LABELS": labels,
    }
    return "".join(f"#{k}:{v};\n" for k, v in tags.items())


def main() -> None:
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    out = pathlib.Path(sys.argv[1]) / PACK
    with tempfile.TemporaryDirectory() as tmp:
        run = ["cargo", "run", "--release", "-p", "stepcraft-songs", "--", tmp, *sys.argv[2:]]
        subprocess.run(run, cwd=ROOT, check=True)
        for f in sorted(pathlib.Path(tmp).glob("*.json")):
            d = json.loads(f.read_text())
            to = out / d["title"]
            to.mkdir(parents=True, exist_ok=True)
            subprocess.run(
                ["ffmpeg", "-v", "error", "-y", "-i", str(f.with_suffix(".wav")), "-c:a", "libvorbis", "-q:a", "6",
                 "-metadata", f"title={d['title']}", "-metadata", "artist=StepStream",
                 "-metadata", f"album={PACK}", str(to / f"{f.stem}.ogg")],
                check=True,
            )
            (to / f"{f.stem}.ssc").write_text(ssc(d, f.stem))
            (to / "notes.json").write_text(f.read_text())


if __name__ == "__main__":
    main()
