#!/bin/bash
# StepStream launcher for Batocera (EmulationStation > Ports).
# Lives in /userdata/roms/ports; the game is in .data/STEPcraft next to it.
# Settings, scores and presets:  /userdata/system/configs/stepcraft
# Songs:                         /userdata/roms/stepcraft  (plus /userdata/roms/stepmania if present)
# Log:                           /userdata/system/configs/stepcraft/logs/stepcraft.log
DIR="$(dirname "$(readlink -f "$0")")"
GAME="$DIR/.data/STEPcraft"

export STEPCRAFT_HOME="${STEPCRAFT_HOME:-/userdata/system/configs/stepcraft}"
SONGS="/userdata/roms/stepcraft"
mkdir -p "$STEPCRAFT_HOME" "$SONGS"

# Files copied over the network share can lose their execute bit.
chmod +x "$GAME/stepcraft" "$GAME/stepcraft-pack-optimizer" "$GAME/stepcraft-visualizer" 2>/dev/null

# Started from SSH there is no display set; under Wayland (LabWC images)
# WAYLAND_DISPLAY is already there and SDL uses it.
if [ -z "$DISPLAY" ] && [ -z "$WAYLAND_DISPLAY" ]; then
    export DISPLAY=:0.0
fi

# Arguments from EmulationStation are not passed on (it may add its own);
# the other launchers set STEPCRAFT_UNLOCKED=1, STEPCRAFT_KIOSK=1 and
# STEPCRAFT_PADS=1, 2 or all.
ARGS=(--songs "$SONGS")
[ "${STEPCRAFT_UNLOCKED:-}" = 1 ] && ARGS+=(--unlocked)
[ "${STEPCRAFT_KIOSK:-}" = 1 ] && ARGS+=(--kiosk)
[ -n "${STEPCRAFT_PADS:-}" ] && ARGS+=("--pads=$STEPCRAFT_PADS")
[ -d /userdata/roms/stepmania ] && ARGS+=(--songs /userdata/roms/stepmania)

cd "$GAME" || exit 1
exec ./stepcraft "${ARGS[@]}"
