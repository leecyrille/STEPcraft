#!/usr/bin/env bash
# Packages a Linux release build of StepStream for Batocera:
#   dist/STEPcraft-batocera-<arch>.zip    unzip into /userdata/roms/ports
# (Desktop Linux gets STEPcraft-linux-<x64|arm64>.zip from scripts/package.sh,
# the zip the in-game updater installs.)
#
# Usage: packaging/linux/package.sh <arch> <target-dir> [projectm-dir]
#   arch          x86_64 or aarch64 (only used in the file names)
#   target-dir    cargo's release dir holding stepcraft, stepcraft-pack-optimizer
#                 and stepcraft-visualizer (e.g. target/release)
#   projectm-dir  optional: folder with libprojectM-4.so* and LICENSE-projectM.txt
# With SONGS_DIR set (see scripts/songs.sh) the songs that come with the game go in too.
# Run from the repository root. See docs/BATOCERA.md.
set -euo pipefail

arch="${1:?arch}"
bin_dir="${2:?target dir}"
pm_dir="${3:-}"

root="$(pwd)"
dist="$root/dist"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

# ---- the game folder ---------------------------------------------------------
game="$stage/STEPcraft"
mkdir -p "$game"
for b in stepcraft stepcraft-pack-optimizer stepcraft-visualizer; do
    install -m 755 "$bin_dir/$b" "$game/$b"
    strip "$game/$b" 2>/dev/null || true
done
cp -r assets "$game/assets"
mkdir -p "$game/fonts" "$game/images"
cp brand/fonts/*.otf brand/fonts/*.ttf brand/fonts/*.txt "$game/fonts/"
cp -r brand/out/. "$game/images/"
cp LICENSE NOTICE THIRD-PARTY-LICENSES.txt README.md "$game/"
if [ -n "$pm_dir" ] && [ -e "$pm_dir/libprojectM-4.so" ]; then
    # One real file (no soname symlinks, which zips and Windows shares mangle);
    # the game dlopens it by this name.
    cp -L "$pm_dir/libprojectM-4.so" "$game/libprojectM-4.so"
    cp "$pm_dir"/LICENSE-projectM.txt "$game/"
    [ -f "$pm_dir/README-projectM.txt" ] && cp "$pm_dir/README-projectM.txt" "$game/"
fi

[ -n "${SONGS_DIR:-}" ] && cp -r "$SONGS_DIR" "$game/Songs"

mkdir -p "$dist"

# ---- Batocera ports zip ------------------------------------------------------
# Layout matches /userdata/roms/ports: the launchers at the top, the game in
# the hidden .data folder so EmulationStation lists only the launchers.
bato="$stage/batocera"
mkdir -p "$bato/.data"
cp -a "$game" "$bato/.data/STEPcraft"
install -m 755 packaging/batocera/StepStream.sh "$bato/StepStream.sh"
install -m 755 "packaging/batocera/StepStream (Unlocked).sh" "$bato/StepStream (Unlocked).sh"
for name in "1 Pad + Profiles" "2 Pads + Profiles" "Kiosk 1 Pad" "Kiosk 2 Pad" "Kiosk All Pads"; do
    install -m 755 "packaging/batocera/StepStream ($name).sh" "$bato/StepStream ($name).sh"
done
cp packaging/batocera/StepStream.sh.keys "$bato/StepStream.sh.keys"
for name in "Unlocked" "1 Pad + Profiles" "2 Pads + Profiles"; do
    cp packaging/batocera/StepStream.sh.keys "$bato/StepStream ($name).sh.keys"
done
cp packaging/batocera/install.sh "$bato/.data/STEPcraft/install-batocera.sh"
(cd "$bato" && rm -f "$dist/STEPcraft-batocera-$arch.zip" &&
    zip -qr -X "$dist/STEPcraft-batocera-$arch.zip" .)

ls -l "$dist"
