StepStream @VERSION@ for Linux (@ARCH@)
======================================

A clean, arcade-friendly 4-panel dance game. Free and MIT licensed.
Home page, help and source: https://github.com/leecyrille/StepStream

The arm64 build is for a Raspberry Pi 4 or 5 running a 64-bit OS (Raspberry Pi
OS Bookworm or newer) and other 64-bit ARM boards.

Getting started
---------------
1. Keep this folder together (the game needs assets/, fonts/ and images/ next
   to it). Put it somewhere you own, e.g. ~/StepStream, so it can update itself.
2. Songs: StepStream-linux-*.zip comes with eight songs, in this folder's Songs
   folder. Put more song packs in ~/.config/stepcraft/Songs, or add your
   StepMania / ITGmania / OutFox Songs folder in Settings > Songs.
   "Find more songs" there lists places to download packs.
3. Open "StepStream Unlocked" the first time to reach Settings (controls,
   song folders, audio offset). "StepStream Locked" is for
   everyday play: presets only, nothing to break. "StepStream 1 Pad +
   Profiles" and "2 Pads + Profiles" are like Unlocked, without what needs
   more pads. The "StepStream Kiosk"
   ones are for a public cabinet: everyone plays as Guest, no button on the
   cabinet closes it (Alt+F4 does), and it starts over when nobody plays.
   "1 Pad" opens on the songs, "2 Pad" offers Solo, Doubles and 2 players,
   "All Pads" every play mode.
4. Optional: run "./stepcraft shortcuts" to add them to the applications menu
   and the desktop.

Keyboard: arrows or WASD to step, Enter = Start, Esc = Back. F11 = fullscreen.
In a song: tap Start to pause, hold Start for 3 s to leave the song.

Updates
-------
StepStream checks GitHub for a new release when it starts and every 12 hours,
downloads it in the background with curl or wget, checks it against the release's
checksums and installs it the next time it starts. Your settings, scores and
songs are never touched. Settings > Updates turns this into "Tell me only" or
"Off".

Optional extras
---------------
- Visualizer: install projectM 4 (libprojectM-4.so) and put MilkDrop presets
  (.milk) in ~/.config/stepcraft/Visualizer; without it the built-in
  visualizer runs.
- Song videos and the pack optimizer (stepcraft-pack-optimizer) need FFmpeg
  (e.g. "sudo apt install ffmpeg").

Licences
--------
StepStream is MIT licensed (LICENSE). The music in Songs is not: see
LICENSE.txt in the song pack's folder. Bundled third-party parts and their
licences are listed in NOTICE, and the libraries in
THIRD-PARTY-LICENSES.txt.
