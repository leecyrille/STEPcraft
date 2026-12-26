#!/bin/bash
# StepStream for one pad: one player, no play mode screen.
# With profiles and Settings, like StepStream (Unlocked).sh. Same game and data
# as StepStream.sh, started with --unlocked --pads=1.
DIR="$(dirname "$(readlink -f "$0")")"
STEPCRAFT_UNLOCKED=1 STEPCRAFT_PADS=1 exec bash "$DIR/StepStream.sh"
