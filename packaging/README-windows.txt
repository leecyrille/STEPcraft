StepStream @VERSION@ for Windows (x64)
=====================================

A clean, arcade-friendly 4-panel dance game. Free and MIT licensed.
Home page, help and source: https://github.com/leecyrille/StepStream

Getting started
---------------
1. Keep this folder together (the game needs assets\, fonts\ and images\ next to it).
   Put it somewhere you can write to (not Program Files) so it can update itself.
2. Songs: StepStream-windows-x64.zip comes with seven songs, in this folder's
   Songs folder. Put more song packs in %APPDATA%\STEPcraft\config\Songs, or add
   your StepMania / ITGmania / OutFox Songs folder in Settings > Songs.
   "Find more songs" there lists places to download packs.
3. Double-click "StepStream Unlocked" the first time to reach Settings
   (controls, song folders, audio offset). "StepStream Locked" is for
   everyday play: presets only, nothing to break. "StepStream 1 Pad +
   Profiles" and "2 Pads + Profiles" are like Unlocked, without what needs
   more pads. The "StepStream Kiosk"
   ones are for a public cabinet: everyone plays as Guest, no button on the
   cabinet closes it (Alt+F4 does), and it starts over when nobody plays.
   "1 Pad" opens on the songs, "2 Pad" offers Solo, Doubles and 2 players,
   "All Pads" every play mode.
4. Optional: run "stepcraft.exe shortcuts" (or right-click a launcher >
   Send to > Desktop) to put them in the Start menu and on the desktop.

Keyboard: arrows or WASD to step, Enter = Start, Esc = Back. F11 = fullscreen.
In a song: tap Start to pause, hold Start for 3 s to leave the song.

Updates
-------
StepStream checks GitHub for a new release when it starts and every 12 hours,
downloads it in the background, checks it against the release's checksums and
installs it the next time it starts. Your settings, scores and songs are never
touched. Settings > Updates turns this into "Tell me only" or "Off".

Optional extras
---------------
- Visualizer: put MilkDrop presets (.milk) in %APPDATA%\STEPcraft\config\Visualizer,
  e.g. https://github.com/projectM-visualizer/presets-cream-of-the-crop
  projectM-4.dll in this folder runs them; delete it to use the built-in
  visualizer instead (updates won't bring it back).
- Song videos and the pack optimizer (stepcraft-pack-optimizer.exe) need FFmpeg:
  put ffmpeg.exe and ffprobe.exe next to stepcraft.exe or on PATH.

Licences
--------
StepStream is MIT licensed (LICENSE). The music in Songs is not: see
LICENSE.txt in the song pack's folder. Bundled third-party parts and their
licences are listed in NOTICE, and the libraries in
THIRD-PARTY-LICENSES.txt. projectM is LGPL 2.1 and is a separate DLL:
README-projectM.txt says which version it is and where its source is.
