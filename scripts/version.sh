#!/usr/bin/env bash
# The release version in its three spellings (docs/SPEC.md "Updates"):
#
#   scripts/version.sh label   20270105_0907    what people see
#   scripts/version.sh tag     20270105.0907    the git tag (0.3.0's updater needs the dot)
#   scripts/version.sh crate   20270105.907.0   `version` in Cargo.toml
#
#   scripts/version.sh set [YYYYMMDD_HHMM]      start a release: writes Cargo.toml and
#                                               Cargo.lock; now, in Edmonton, by default
set -euo pipefail
cd "$(dirname "$0")/.."

crate=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
IFS=. read -r date time patch <<<"$crate"

# crate version -> date, separator, four-digit time; numbered versions as they are.
spell() {
  if ((date >= 20000101)); then
    printf '%s%s%04d\n' "$date" "$1" "$time"
  else
    echo "$2$date.$time.$patch"
  fi
}

case "${1:-}" in
  label) spell _ "" ;;
  tag) spell . v ;;
  crate) echo "$crate" ;;
  set)
    label=${2:-$(TZ=America/Edmonton date +%Y%m%d_%H%M)}
    if ! [[ "$label" =~ ^(20[0-9]{6})_([0-9]{4})$ ]]; then
      echo "not YYYYMMDD_HHMM: $label" >&2
      exit 1
    fi
    # 10#: 0907 is a decimal number, and Cargo takes no leading zeros.
    new="${BASH_REMATCH[1]}.$((10#${BASH_REMATCH[2]})).0"
    sed -i "0,/^version = \"$crate\"/s//version = \"$new\"/" Cargo.toml
    # The workspace's own crates in the lock file.
    sed -i "/^name = \"stepcraft/{n;s/^version = \"$crate\"/version = \"$new\"/}" Cargo.lock
    echo "$label"
    ;;
  *)
    sed -n '2,10s/^# \{0,1\}//p' "$0" >&2
    exit 2
    ;;
esac
