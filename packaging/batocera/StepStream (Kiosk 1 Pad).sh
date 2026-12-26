#!/bin/bash
# StepStream for a public cabinet with one pad: straight to the songs, one player.
# Everyone plays as Guest and no button quits it. Same game and data as
# StepStream.sh, started with --kiosk --pads=1. It has no .keys file on purpose:
# Hotkey + Start would let players out. Alt+F4 closes it.
DIR="$(dirname "$(readlink -f "$0")")"
STEPCRAFT_KIOSK=1 STEPCRAFT_PADS=1 exec bash "$DIR/StepStream.sh"
