STEPcraft @VERSION@ for Windows (x64)
=====================================

A clean, arcade-friendly 4-panel dance game. Free and MIT licensed.
Home page, help and source: https://github.com/leecyrille/STEPcraft

Getting started
---------------
1. Keep this folder together (the game needs assets\, fonts\ and images\ next to it).
   Put it somewhere you can write to (not Program Files) so it can update itself.
2. Songs: unzip STEPcraft-Starter-Songs.zip (from the release page) into
   %APPDATA%\STEPcraft\config\Songs, or add your StepMania / ITGmania / OutFox
   Songs folder in Settings > Songs.
3. Double-click "STEPcraft Unlocked" the first time to reach Settings
   (controls, song folders, audio offset). "STEPcraft Locked" is the kiosk
   mode for everyday play: presets only, nothing to break.
4. Optional: run "stepcraft.exe shortcuts" (or right-click either launcher >
   Send to > Desktop) to put both in the Start menu and on the desktop.

Keyboard: arrows or WASD to step, Enter = Start, Esc = Back. F11 = fullscreen.
In a song: tap Start to pause, hold Start for 3 s to leave the song.

Updates
-------
STEPcraft checks GitHub for a new release when it starts and every 12 hours,
downloads it in the background, checks it against the release's checksums and
installs it the next time it starts. Your settings, scores and songs are never
touched. Settings > Updates turns this into "Tell me only" or "Off".

Optional extras
---------------
- Visualizer: put MilkDrop presets (.milk) in %APPDATA%\STEPcraft\config\Visualizer,
  e.g. https://github.com/projectM-visualizer/presets-cream-of-the-crop
  projectM-4.dll and glew32.dll in this folder run them; delete both to use the
  built-in visualizer instead (updates won't bring them back).
- Song videos and the pack optimizer (stepcraft-pack-optimizer.exe) need FFmpeg:
  put ffmpeg.exe and ffprobe.exe next to stepcraft.exe or on PATH.

Licences
--------
STEPcraft is MIT licensed (LICENSE). Bundled third-party parts and their
licences are listed in NOTICE. projectM is LGPL 2.1 and is a separate,
unmodified DLL; its source is attached to the v0.1.0 release
(projectm-4.1.8-src.tar.gz) and at
https://github.com/projectM-visualizer/projectm/tree/v4.1.8
