#!/bin/bash
# StepStream for a public cabinet with any number of pads: every play mode.
# Everyone plays as Guest and no button quits it. Same game and data as
# StepStream.sh, started with --kiosk --pads=all. It has no .keys file on purpose:
# Hotkey + Start would let players out. Alt+F4 closes it.
DIR="$(dirname "$(readlink -f "$0")")"
STEPCRAFT_KIOSK=1 STEPCRAFT_PADS=all exec bash "$DIR/StepStream.sh"
