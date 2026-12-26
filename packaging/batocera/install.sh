#!/bin/bash
# Installs or updates StepStream on Batocera. Run it on the Batocera machine
# (SSH as root, or a terminal there with Ctrl+Alt+F5 on x86_64):
#
#   curl -fsSL https://raw.githubusercontent.com/leecyrille/StepStream/main/packaging/batocera/install.sh | bash
#
# Options (after "bash -s --" when piped, e.g. "| bash -s -- --no-presets"):
#   --no-songs      skip the 16 free starter songs (the game's own songs come with it)
#   --no-presets    skip the MilkDrop presets for the visualizer (about 10,000 files)
#   --version TAG   install a given release (e.g. 20270105_0907 or v0.3.0) instead of the latest
#
# What goes where:
#   /userdata/roms/ports/StepStream.sh, "StepStream (Unlocked).sh"
#   and the other "StepStream (...).sh"                              launchers (Ports system)
#   /userdata/roms/ports/.data/STEPcraft                            the game
#   /userdata/roms/stepcraft                                        your songs
#   /userdata/system/configs/stepcraft                              settings, scores, presets, log
# Updating replaces only the game; songs and settings are kept.
set -euo pipefail

REPO="leecyrille/StepStream"
PORTS="/userdata/roms/ports"
SONGS="/userdata/roms/stepcraft"
CONFIG="/userdata/system/configs/stepcraft"
PRESETS_URL="https://github.com/projectM-visualizer/presets-cream-of-the-crop/archive/refs/heads/master.zip"

want_songs=1
want_presets=1
version=""
while [ $# -gt 0 ]; do
    case "$1" in
        --no-songs) want_songs=0 ;;
        --no-presets) want_presets=0 ;;
        --version) version="${2:?--version needs a tag}"; shift ;;
        -h|--help) sed -n '2,20p' "$0" 2>/dev/null || true; exit 0 ;;
        *) echo "Unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

case "$(uname -m)" in
    x86_64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) echo "StepStream has no build for $(uname -m) yet (x86_64 and aarch64 only)." >&2; exit 1 ;;
esac

if [ ! -d /userdata ]; then
    echo "This doesn't look like Batocera (no /userdata). For other Linux use STEPcraft-linux-x64.zip or STEPcraft-linux-arm64.zip." >&2
    exit 1
fi

if [ -n "${STEPCRAFT_BASE_URL:-}" ]; then
    base="$STEPCRAFT_BASE_URL" # testing: a folder of release files (file:// works)
elif [ -n "$version" ]; then
    # Release 20270105_0907 has the tag 20270105.0907.
    base="https://github.com/$REPO/releases/download/${version/_/.}"
else
    base="https://github.com/$REPO/releases/latest/download"
fi
# The starter songs are only on the first release.
songs_base="${STEPCRAFT_BASE_URL:-https://github.com/$REPO/releases/download/v0.1.0}"

tmp="$(mktemp -d /userdata/system/.stepcraft-install.XXXXXX)"
trap 'rm -rf "$tmp"' EXIT

fetch() { # url file
    echo "Downloading $(basename "$2")..."
    if command -v curl >/dev/null 2>&1; then
        curl -fL --retry 3 --progress-bar -o "$2" "$1"
    else
        wget -O "$2" "$1"
    fi
}

unpack() { # zip dir
    mkdir -p "$2"
    if command -v python3 >/dev/null 2>&1; then
        # Handles zips made on Windows (backslash paths) and keeps execute bits.
        python3 - "$1" "$2" <<'PY'
import os, shutil, sys, zipfile
src, dest = sys.argv[1], os.path.realpath(sys.argv[2])
with zipfile.ZipFile(src) as z:
    for info in z.infolist():
        name = info.filename.replace("\\", "/")
        path = os.path.realpath(os.path.join(dest, name))
        if not path.startswith(dest + os.sep):
            continue  # never write outside dest
        if name.endswith("/"):
            os.makedirs(path, exist_ok=True)
            continue
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with z.open(info) as f, open(path, "wb") as out:
            shutil.copyfileobj(f, out, 1 << 20)
        mode = (info.external_attr >> 16) & 0o777
        if mode:
            os.chmod(path, mode)
PY
    else
        # unzip exits 1 on a mere warning (e.g. backslash separators).
        unzip -qo "$1" -d "$2" || [ $? -eq 1 ]
    fi
}

# ---- the game ----------------------------------------------------------------
fetch "$base/STEPcraft-batocera-$arch.zip" "$tmp/game.zip"
unpack "$tmp/game.zip" "$tmp/game"
mkdir -p "$PORTS/.data"
rm -rf "$PORTS/.data/STEPcraft.old"
[ -d "$PORTS/.data/STEPcraft" ] && mv "$PORTS/.data/STEPcraft" "$PORTS/.data/STEPcraft.old"
mv "$tmp/game/.data/STEPcraft" "$PORTS/.data/STEPcraft"
rm -rf "$PORTS/.data/STEPcraft.old"
# The game was called STEPcraft before, and older releases still bring launchers
# with that name. Clear the other set so Ports doesn't list both, unless Batocera
# starts an old launcher by itself ("Launch at start").
old_names="STEPcraft StepStream"
if grep -qs "^[^#]*ports/STEPcraft" /userdata/system/batocera.conf; then
    old_names="StepStream"
fi
for n in $old_names; do
    for kind in "" " (Unlocked)" " (1 Pad + Profiles)" " (2 Pads + Profiles)" \
        " (Kiosk 1 Pad)" " (Kiosk 2 Pad)" " (Kiosk All Pads)"; do
        rm -f "$PORTS/$n$kind.sh" "$PORTS/$n$kind.sh.keys"
    done
done
for f in "$tmp/game/"*.sh "$tmp/game/"*.keys; do
    cp "$f" "$PORTS/"
done
name=StepStream
[ -f "$PORTS/StepStream.sh" ] || name=STEPcraft
chmod +x "$PORTS/$name"*.sh \
    "$PORTS/.data/STEPcraft/stepcraft" "$PORTS/.data/STEPcraft/stepcraft-pack-optimizer" \
    "$PORTS/.data/STEPcraft/stepcraft-visualizer"
mkdir -p "$SONGS" "$CONFIG"
echo "Game installed in $PORTS/.data/STEPcraft"

# ---- starter songs -------------------------------------------------------------
if [ "$want_songs" = 1 ]; then
    if [ -n "$(ls -A "$SONGS" 2>/dev/null)" ]; then
        echo "Songs folder $SONGS isn't empty: starter songs skipped."
    elif fetch "$songs_base/STEPcraft-Starter-Songs.zip" "$tmp/songs.zip"; then
        unpack "$tmp/songs.zip" "$SONGS"
        echo "Starter songs in $SONGS"
    else
        echo "Couldn't download the starter songs; the game is installed anyway." >&2
    fi
fi

# ---- visualizer presets --------------------------------------------------------
if [ "$want_presets" = 1 ]; then
    dest="$CONFIG/Visualizer/cream-of-the-crop"
    if [ -d "$dest" ]; then
        echo "Visualizer presets already in $dest"
    elif fetch "$PRESETS_URL" "$tmp/presets.zip"; then
        unpack "$tmp/presets.zip" "$tmp/presets"
        mkdir -p "$CONFIG/Visualizer"
        mv "$tmp/presets/"* "$dest"
        echo "Visualizer presets in $dest"
    else
        echo "Couldn't download the visualizer presets; the built-in visualizer is used." >&2
    fi
fi

cat <<DONE

$name is installed. On the TV: Start > Game settings > Update gamelists,
then open Ports and pick $name (Unlocked) once to set up your pad
(Settings > Controls). After that, $name is the everyday launcher.
Back + Start quits to EmulationStation. With one or two pads, $name
(1 Pad + Profiles) and (2 Pads + Profiles) hide what needs more. For a public cabinet use
$name (Kiosk 1 Pad), (Kiosk 2 Pad) or (Kiosk All Pads): everyone plays as
Guest and no button quits it.
DONE
