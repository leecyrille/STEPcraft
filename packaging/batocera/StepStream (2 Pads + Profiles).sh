#!/bin/bash
# StepStream for two pads: Solo, Doubles or 2 players.
# With profiles and Settings, like StepStream (Unlocked).sh. Same game and data
# as StepStream.sh, started with --unlocked --pads=2.
DIR="$(dirname "$(readlink -f "$0")")"
STEPCRAFT_UNLOCKED=1 STEPCRAFT_PADS=2 exec bash "$DIR/StepStream.sh"
