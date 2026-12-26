#!/bin/bash
# StepStream for a public cabinet with two pads: Solo, Doubles or 2 players.
# Everyone plays as Guest and no button quits it. Same game and data as
# StepStream.sh, started with --kiosk --pads=2. It has no .keys file on purpose:
# Hotkey + Start would let players out. Alt+F4 closes it.
DIR="$(dirname "$(readlink -f "$0")")"
STEPCRAFT_KIOSK=1 STEPCRAFT_PADS=2 exec bash "$DIR/StepStream.sh"
