#!/bin/bash
# StepStream with Settings: controls, song folders, audio offset, presets.
# Same game and data as StepStream.sh, started with --unlocked.
DIR="$(dirname "$(readlink -f "$0")")"
STEPCRAFT_UNLOCKED=1 exec bash "$DIR/StepStream.sh"
