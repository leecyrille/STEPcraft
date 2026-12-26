#!/usr/bin/env bash
# Gets the song pack ready for the downloads (docs/SPEC.md "Songs in the download").
#
#   scripts/songs.sh <songs repo> <out dir>
#
# <songs repo>: a checkout of leecyrille/stepstream-songs, which holds the "StepStream Song
# Pack" folder. Copies the pack into <out dir>, for SONGS_DIR in scripts/package.sh. Stops if a
# song has no steps or no audio, or if the licence is missing.
set -euo pipefail
src=${1:?songs repo}
out=${2:?out dir}
pack="StepStream Song Pack"

songs=0
for song in "$src/$pack"/*/; do
  for kind in ssc ogg; do
    if ! compgen -G "$song*.$kind" > /dev/null; then
      echo "no .$kind file in $song" >&2
      exit 1
    fi
  done
  songs=$((songs + 1))
done

if [[ ! -f $src/$pack/LICENSE.txt ]]; then
  echo "no LICENSE.txt in $src/$pack" >&2
  exit 1
fi

mkdir -p "$out"
cp -r "$src/$pack" "$out/"
echo "$songs songs in $out/$pack"
