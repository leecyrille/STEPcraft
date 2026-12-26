#!/bin/bash
# STEPcraft for a public cabinet: everyone plays as Guest, no button quits it.
# Same game and data as STEPcraft.sh, started with --kiosk. It has no .keys
# file on purpose: Hotkey + Start would let players out. Alt+F4 closes it.
DIR="$(dirname "$(readlink -f "$0")")"
STEPCRAFT_KIOSK=1 exec bash "$DIR/STEPcraft.sh"
