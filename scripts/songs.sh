#!/usr/bin/env bash
# The song pack that comes with the downloads (docs/SPEC.md "Songs in the download").
#
#   scripts/songs.sh pack <folder> <zip>   make the zip from a "StepStream Song Pack" folder
#   scripts/songs.sh fetch <out dir>       download the zip packaging/songs/pack.env names,
#                                          check it and unzip it into <out dir>
#
# SONGS_FILE=<zip> makes fetch use a local file, checked the same way.
set -euo pipefail
cd "$(dirname "$0")/.."
source packaging/songs/pack.env

case "${1:-}" in
  pack)
    src=${2:?folder}
    out=$(realpath -m "${3:?zip}")
    name=$(basename "$src")
    stage=$(mktemp -d)
    trap 'rm -rf "$stage"' EXIT
    cp -r "$src" "$stage/$name"
    cp packaging/songs/LICENSE.txt "$stage/$name/LICENSE.txt"
    # The same files always make the same zip.
    find "$stage/$name" -exec touch -d "2026-12-26 00:00:00 UTC" {} +
    rm -f "$out"
    (cd "$stage" && find "$name" -type f | LC_ALL=C sort | TZ=UTC zip -X -q "$out" -@)
    sha256sum "$out"
    ;;
  fetch)
    out=${2:?out dir}
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    if [[ -n "${SONGS_FILE:-}" ]]; then
      cp "$SONGS_FILE" "$tmp/songs.zip"
    else
      repo=${GITHUB_REPOSITORY:-leecyrille/STEPcraft}
      curl -fsSL --retry 3 -o "$tmp/songs.zip" \
        "https://github.com/$repo/releases/download/$SONGS_TAG/$SONGS_ZIP"
    fi
    echo "$SONGS_SHA256  $tmp/songs.zip" | sha256sum -c - >&2
    mkdir -p "$out"
    unzip -q -o "$tmp/songs.zip" -d "$out"
    ;;
  *) sed -n '2,9p' "$0"; exit 2 ;;
esac
