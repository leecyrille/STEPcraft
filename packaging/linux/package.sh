#!/usr/bin/env bash
# Packages a Linux release build of STEPcraft into
#   dist/STEPcraft-linux-<arch>.tar.gz    any desktop Linux (unpack anywhere)
#   dist/STEPcraft-batocera-<arch>.zip    Batocera: unzip into /userdata/roms/ports
#
# Usage: packaging/linux/package.sh <arch> <target-dir> [projectm-dir]
#   arch          x86_64 or aarch64 (only used in the file names)
#   target-dir    cargo's release dir holding stepcraft, stepcraft-pack-optimizer
#                 and stepcraft-visualizer (e.g. target/release)
#   projectm-dir  optional: folder with libprojectM-4.so* and LICENSE-projectM.txt
# Run from the repository root. See docs/BATOCERA.md.
set -euo pipefail

arch="${1:?arch}"
bin_dir="${2:?target dir}"
pm_dir="${3:-}"

root="$(pwd)"
dist="$root/dist"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

# ---- the game folder, shared by both packages --------------------------------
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
cp LICENSE NOTICE README.md "$game/"
if [ -n "$pm_dir" ] && [ -e "$pm_dir/libprojectM-4.so" ]; then
    # One real file (no soname symlinks, which zips and Windows shares mangle);
    # the game dlopens it by this name.
    cp -L "$pm_dir/libprojectM-4.so" "$game/libprojectM-4.so"
    cp "$pm_dir"/LICENSE-projectM.txt "$game/"
    [ -f "$pm_dir/README-projectM.txt" ] && cp "$pm_dir/README-projectM.txt" "$game/"
fi

mkdir -p "$dist"

# ---- generic Linux tarball ---------------------------------------------------
tar -C "$stage" -czf "$dist/STEPcraft-linux-$arch.tar.gz" STEPcraft

# ---- Batocera ports zip ------------------------------------------------------
# Layout matches /userdata/roms/ports: the launchers at the top, the game in
# the hidden .data folder so EmulationStation lists only the launchers.
bato="$stage/batocera"
mkdir -p "$bato/.data"
cp -a "$game" "$bato/.data/STEPcraft"
install -m 755 packaging/batocera/STEPcraft.sh "$bato/STEPcraft.sh"
install -m 755 "packaging/batocera/STEPcraft (Unlocked).sh" "$bato/STEPcraft (Unlocked).sh"
cp packaging/batocera/STEPcraft.sh.keys "$bato/STEPcraft.sh.keys"
cp packaging/batocera/STEPcraft.sh.keys "$bato/STEPcraft (Unlocked).sh.keys"
cp packaging/batocera/install.sh "$bato/.data/STEPcraft/install-batocera.sh"
(cd "$bato" && rm -f "$dist/STEPcraft-batocera-$arch.zip" &&
    zip -qr -X "$dist/STEPcraft-batocera-$arch.zip" .)

ls -l "$dist"
