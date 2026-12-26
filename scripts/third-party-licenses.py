#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.txt: every library built into StepStream on
Windows and Linux, with its licence. Run it after changing dependencies:

    python3 scripts/third-party-licenses.py

It reads the crates cargo has downloaded, so it needs no network after a build.
"""
import json
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGETS = [
    "x86_64-pc-windows-gnu",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
]
SHIPPED = ["stepcraft", "stepcraft-visualizer", "stepcraft-pack-optimizer"]
# The C libraries some crates build and link: name, licence, file in the crate.
C_LIBRARIES = {
    "sdl3-src": ("SDL 3 (https://libsdl.org)", "Zlib", "SDL/LICENSE.txt"),
    "opusic-sys": ("libopus (https://opus-codec.org)", "BSD-3-Clause", "opus/COPYING"),
}
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.I)
RULE = "=" * 78


def cargo(*args):
    return subprocess.check_output(["cargo", *args, "--locked"], cwd=ROOT, text=True)


def shipped_crates():
    """Every outside crate that ends up in a program we ship."""
    names = set()
    for target in TARGETS:
        # Build tools don't ship, so normal dependencies only.
        tree = cargo("tree", "--target", target, "-e", "normal", "--prefix", "none",
                     "-f", "{p}", *(a for p in SHIPPED for a in ("-p", p)))
        names |= {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    crates = [
        p for p in json.loads(cargo("metadata", "--format-version", "1"))["packages"]
        # The C source comes in as a build dependency.
        if p["source"] and ((p["name"], "v" + p["version"]) in names or p["name"] in C_LIBRARIES)
    ]
    return sorted(crates, key=lambda p: (p["name"], p["version"]))


def texts(folder):
    for f in sorted(folder.iterdir()):
        if f.is_file() and LICENCE_FILE.match(f.name):
            yield f.read_text("utf-8", "replace").strip().replace("\r\n", "\n")


def main():
    listing, by_text, missing = [], {}, []
    for p in shipped_crates():
        label = f"{p['name']} {p['version']}"
        folder = pathlib.Path(p["manifest_path"]).parent
        licence = p["license"] or "see its licence text"
        listing.append(f"{label}  ({licence})\n    {p['repository'] or 'https://crates.io/crates/' + p['name']}")
        own = list(texts(folder))
        if not own:
            missing.append(label)
            authors = ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in p["authors"])
            listing[-1] += f"\n    By {authors or 'the ' + p['name'] + ' authors'}. No licence file in the crate."
        for t in own:
            by_text.setdefault(t, []).append(label)
        if p["name"] in C_LIBRARIES:
            name, licence, file = C_LIBRARIES[p["name"]]
            listing.append(f"{name}, built from {label}  ({licence})")
            text = (folder / file).read_text("utf-8", "replace").strip().replace("\r\n", "\n")
            by_text.setdefault(text, []).append(name)
    out = [
        "Libraries built into StepStream",
        "",
        "StepStream itself is MIT licensed (LICENSE). Fonts, sounds, note skins, ported",
        "code and projectM are in NOTICE. These are the libraries compiled into the",
        "programs, on Windows or Linux, followed by their licence texts. The source of",
        "each one is at its address and on https://crates.io.",
        "",
        "Made by scripts/third-party-licenses.py; don't edit by hand.",
        "",
        *listing,
    ]
    for text, users in by_text.items():
        out += ["", RULE, "For: " + ", ".join(users), RULE, "", text]
    path = ROOT / "THIRD-PARTY-LICENSES.txt"
    path.write_text("\n".join(line.rstrip() for line in "\n".join(out).split("\n")) + "\n", "utf-8")
    print(f"{path.name}: {len(listing)} libraries, {len(by_text)} licence texts")
    if missing:
        print("No licence file in: " + ", ".join(missing))


if __name__ == "__main__":
    main()
