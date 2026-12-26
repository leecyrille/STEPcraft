#!/usr/bin/env bash
# Builds a release zip: dist/STEPcraft-<platform>.zip with everything in a
# top STEPcraft/ folder (the layout the in-game updater expects; see
# docs/SPEC.md "Updates").
#
#   scripts/package.sh <platform> <bin dir> [extras dir]
#
# With SONGS_DIR set (a folder holding "StepStream Song Pack", see scripts/songs.sh) it
# also builds dist/StepStream-<platform>.zip: the same with the songs, for people to
# download. The updater takes the first one, so updates don't fetch the songs again.
#
# platform: windows-x64, linux-x64 or linux-arm64. bin dir: where cargo put
# stepcraft, stepcraft-launcher and stepcraft-pack-optimizer (and
# stepcraft-visualizer, if built). extras dir: more files to copy into the top
# folder (projectM: projectM-4.dll on Windows, libprojectM-4.so on Linux,
# with its licence).
set -euo pipefail

platform=$1
bin=$2
extras=${3:-}
cd "$(dirname "$0")/.."
version=$(scripts/version.sh label)

exe=""
case "$platform" in
  windows-*) exe=".exe"; readme=packaging/README-windows.txt ;;
  linux-*) readme=packaging/README-linux.txt ;;
  *) echo "unknown platform $platform" >&2; exit 1 ;;
esac
arch=${platform#*-}

stage=$(mktemp -d)
root="$stage/STEPcraft"
mkdir -p "$root/fonts" "$root/images/icons" "$root/assets"
cp "$bin/stepcraft$exe" "$bin/stepcraft-pack-optimizer$exe" "$root/"
# The standalone visualizer, where it was built.
if [[ -f "$bin/stepcraft-visualizer$exe" ]]; then
  cp "$bin/stepcraft-visualizer$exe" "$root/"
fi
# Double-click launchers (docs/SPEC.md "Locked and Unlocked launchers" and "Kiosk").
cp "$bin/stepcraft-launcher$exe" "$root/StepStream Locked$exe"
cp "$bin/stepcraft-launcher$exe" "$root/StepStream Unlocked$exe"
for name in "1 Pad + Profiles" "2 Pads + Profiles" "Kiosk 1 Pad" "Kiosk 2 Pad" "Kiosk All Pads"; do
  cp "$bin/stepcraft-launcher$exe" "$root/StepStream $name$exe"
done
cp LICENSE NOTICE THIRD-PARTY-LICENSES.txt "$root/"
sed -e "s/@VERSION@/$version/" -e "s/@ARCH@/$arch/" "$readme" > "$root/README.txt"
if [[ -n "$exe" ]]; then
  # Windows line endings for Notepad.
  sed -i 's/$/\r/' "$root/README.txt"
fi
cp brand/fonts/*.otf brand/fonts/*.ttf brand/fonts/*.txt "$root/fonts/"
# Never ship Microsoft fonts that may sit in a maintainer's checkout.
rm -f "$root/fonts/BAUHS93.TTF" "$root/fonts/FREESCPT.TTF"
cp brand/out/StepStream-logo.png "$root/images/"
cp brand/out/icons/* "$root/images/icons/"
cp -r assets/coach assets/noteskins assets/sounds assets/visualizer "$root/assets/"
if [[ -n "$extras" ]]; then
  cp -r "$extras"/. "$root/"
fi

mkdir -p dist
out="$PWD/dist/STEPcraft-$platform.zip"
rm -f "$out"
(cd "$stage" && zip -r -X -q "$out" STEPcraft)
echo "$out"
if [[ -n "${SONGS_DIR:-}" ]]; then
  cp -r "$SONGS_DIR" "$root/Songs"
  full="$PWD/dist/StepStream-$platform.zip"
  rm -f "$full"
  (cd "$stage" && zip -r -X -q "$full" STEPcraft)
  echo "$full"
fi
rm -rf "$stage"
