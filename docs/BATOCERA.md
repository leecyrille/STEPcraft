# StepStream on Batocera

[Batocera](https://batocera.org) is a Linux distribution for game cabinets and
living-room PCs. StepStream runs on it as a native Linux game in the **Ports**
system. The build is the same as the desktop Linux one; what differs is where
things go:

| | Desktop Linux | Batocera |
|---|---|---|
| Package | `STEPcraft-linux-x64.zip` / `-arm64.zip` | `STEPcraft-batocera-<arch>.zip` |
| Game | anywhere you unpack it | `/userdata/roms/ports/.data/STEPcraft` |
| Started from | a terminal or `stepcraft shortcuts` | EmulationStation > Ports > StepStream |
| Settings, scores, presets, log | `~/.config/stepcraft` | `/userdata/system/configs/stepcraft` |
| Songs | `~/.config/stepcraft/Songs` or Settings > Songs | `/userdata/roms/stepcraft` (and `/userdata/roms/stepmania` if you have it) |

Batocera's system files are read-only and replaced by its updates; everything
StepStream writes is under `/userdata`, so Batocera upgrades keep it.

## What you need

- Batocera 39 or newer (any recent release; the build needs glibc 2.35).
- **x86_64** PC: supported. Needs a GPU with Vulkan or OpenGL 3.3 (anything from
  the last ten years; Nvidia users stay on the standard x86_64 image).
  Tested on Batocera 43.1 in a virtual machine: see [What has been tested](../README.md#what-has-been-tested-on-linux).
- **aarch64**: tested on a **Raspberry Pi 4** (4 GB, overclocked, Batocera 43.1). It holds
  60 fps, and 120 on a 120 Hz display, at 1280x720 with the built-in visualizer, which is
  how StepStream starts there: see [Raspberry Pi 4: 60 and 120 fps](../README.md#raspberry-pi-4-60-and-120-fps).
  The projectM visualizer needs more than a Pi 4 has; `--no-presets` in the installer below saves
  downloading presets for it. Other boards (Raspberry Pi 5, Rockchip, etc.) are untested; they
  need working Vulkan or OpenGL ES 3.
- A dance pad, a controller or a keyboard.

## Install (one command, recommended)

1. On the Batocera machine, make sure it's on the network (Main menu > Network).
2. From a PC on the same network, open a terminal (Windows: PowerShell) and
   connect over SSH. The default password is `linux`:
   ```
   ssh root@batocera.local
   ```
   (Use the IP address from Main menu > Network if `batocera.local` isn't found.)
3. Run the installer:
   ```
   curl -fsSL https://raw.githubusercontent.com/leecyrille/StepStream/main/packaging/batocera/install.sh | bash
   ```
   It downloads the right build for the machine, installs it into Ports with its own songs, adds the
   16 free starter songs to `/userdata/roms/stepcraft` and the
   [Cream of the Crop](https://github.com/projectM-visualizer/presets-cream-of-the-crop)
   MilkDrop presets for the visualizer. Skip either with
   `| bash -s -- --no-songs --no-presets`.
4. On the TV: **Start > Game settings > Update gamelists**. **Ports** now lists
   **StepStream**, **StepStream (Unlocked)**, **StepStream (1 Pad + Profiles)**, **StepStream (2 Pads + Profiles)**
   and three **StepStream (Kiosk ...)** ones.

From 0.2.0 StepStream also updates itself, like on Windows: it downloads a new
release in the background and installs it the next time it starts (Settings >
Updates turns this off). Running the same command again also updates it. Either
way only the game is replaced; songs, settings and scores stay.

If Ports lists **STEPcraft** (the game's old name), that install keeps working and
updating under the old name. Running the command again swaps the launchers for the
new ones; update the gamelists afterwards. If an old launcher is set to **Launch at
start**, the old ones stay too, until you pick a new one there and run it again.

## Install by hand (no SSH)

1. Download `STEPcraft-batocera-x86_64.zip` (or `-aarch64`) from the
   [latest release](https://github.com/leecyrille/StepStream/releases/latest).
2. Open the Batocera share from a PC: `\\BATOCERA\share` on Windows,
   `smb://batocera.local/share` on macOS / Linux.
3. Unzip the whole zip into `roms\ports` on the share. You get `StepStream.sh`,
   `StepStream (Unlocked).sh`, five more `StepStream (...).sh`, four `.keys` files and a `.data\STEPcraft` folder
   (Windows hides folders starting with a dot; it is there).
4. Optional: make a folder `roms\stepcraft` on the share and unzip
   [`STEPcraft-Starter-Songs.zip`](https://github.com/leecyrille/StepStream/releases/download/v0.1.0/STEPcraft-Starter-Songs.zip) into it.
5. On the TV: **Start > Game settings > Update gamelists**, then open **Ports**.

## First run

1. Start **StepStream (Unlocked)** from Ports. It has Settings: map your pad under
   **Settings > Controls**, check the audio offset, and add song folders under
   **Settings > Songs** if your songs are somewhere else.
2. After that, start plain **StepStream**: the everyday launcher with just the presets
   and play modes, nothing for guests to break.

With one or two pads you can use **StepStream (1 Pad + Profiles)** or
**StepStream (2 Pads + Profiles)** instead: profiles and Settings as in Unlocked, without
what needs more pads.

## Kiosk for a public cabinet

For a cabinet anyone can walk up to, with everyone as Guest:

- **StepStream (Kiosk 1 Pad)** opens right on the songs, for one player.
- **StepStream (Kiosk 2 Pad)** asks first: Solo, Doubles or 2 players.
- **StepStream (Kiosk All Pads)** offers every play mode, up to 4 players.

No button in the game quits it, and it goes back to the start when
nobody has pressed anything for a minute. To start it with the machine, hold the South button
on it in Ports and turn on **Advanced game options > Launch at start** (names as in Batocera
38). To get out, press Alt + F4 on a keyboard, or run `killall stepcraft` over SSH.

## Songs

StepStream comes with seven songs of its own, kept with the game. [Where to find more](SONGS.md).

Put StepMania, ITGmania or OutFox song packs in `/userdata/roms/stepcraft`
(`\\BATOCERA\share\roms\stepcraft`), one folder per pack with one folder per song
inside, exactly as in a StepMania `Songs` folder. If Batocera's own StepMania
songs are in `/userdata/roms/stepmania`, StepStream finds them too. New songs pop
in while you're on the song wheel.

## Quitting

Except in the kiosks, **Back + Start** together quits from anywhere and returns to EmulationStation.
On a controller with a Batocera hotkey, **Hotkey + Start** also quits (that is
what the `.keys` files set up). On a keyboard it is **Esc + Enter**.

## Visualizer

The release includes projectM (`libprojectM-4.so`, LGPL, loaded at run time).
It needs MilkDrop presets in `/userdata/system/configs/stepcraft/Visualizer`;
the installer puts Cream of the Crop there. It also needs both Vulkan and desktop
OpenGL. Without those, or without presets, StepStream uses its built-in visualizer.

## 75, 90 or 120 Hz

StepStream follows the refresh rate Batocera uses, and Batocera usually uses 60 Hz. To play faster:

1. Over SSH, list what your display offers: `batocera-resolution listModes`. Pick a line such as
   `1280x720.120000:1280x720 120 Hz`.
2. Choose that mode as the video mode for Ports in Batocera's menu, or add it to
   `/userdata/system/batocera.conf`: `ports.videomode=1280x720.120000`

The first step was checked on a Raspberry Pi 4. The second follows Batocera's own format
but hasn't been tried with a real 120 Hz display yet.

## Troubleshooting

- **Nothing happens when I pick StepStream**: read
  `/userdata/system/configs/stepcraft/logs/stepcraft.log`, and Batocera's
  `/userdata/system/logs/es_launch_stderr.log`.
- **Run it from SSH to see the log live**: `bash /userdata/roms/ports/StepStream.sh`
  (the launcher sets `DISPLAY` when needed).
- **No sound**: StepStream plays through ALSA, which Batocera routes to the output
  picked in Main menu > System settings > Audio output.
- **Pad not working**: map it in StepStream (Unlocked) > Settings > Controls.
  StepStream reads pads itself; Batocera's controller mapping doesn't apply in Ports.
- **Uninstall**: delete `roms/ports/StepStream*.sh`, `roms/ports/StepStream*.keys`
  (`STEPcraft*` too, from older versions) and `roms/ports/.data/STEPcraft`; also `system/configs/stepcraft` and
  `roms/stepcraft` to remove settings and songs.

## How the packages are built

`.github/workflows/linux.yml` builds on Ubuntu 22.04 for x86_64 and aarch64
(SDL3 and libopus from source, linked statically; projectM 4 built from source as
a separate `.so`) and runs `packaging/linux/package.sh`. A published GitHub
release gets both packages attached automatically; a manual run of the workflow
with a tag attaches them to an existing release. The Batocera launchers and
installer are in `packaging/batocera/`.
