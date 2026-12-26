<p align="center">
  <img src="brand/out/StepStream-logo.png" alt="StepStream" width="460">
</p>

<p align="center">
  <b>Free, open-source</b> dance game that <b>rates every chart</b> and <b>learns each player's skill</b>, so the right songs come to you.
</p>

<p align="center">
  <sub>StepStream was called STEPcraft before. Existing installs keep working and updating, with all their scores and settings.</sub>
</p>

<p align="center">
  <a href="https://github.com/leecyrille/StepStream/releases/latest"><img alt="Download for Windows" src="https://img.shields.io/badge/Download-Windows%20x64-ff2d95?style=for-the-badge&logo=windows&logoColor=white"></a>
  &nbsp;
  <a href="docs/BATOCERA.md"><img alt="Batocera and Linux" src="https://img.shields.io/badge/Batocera%20%2F%20Linux-x86__64%20%C2%B7%20arm64-ff2d95?style=for-the-badge&logo=linux&logoColor=white"></a>
  &nbsp;
  <a href="https://github.com/leecyrille/StepStream/releases/download/v0.1.0/STEPcraft-Starter-Songs.zip"><img alt="Free starter songs" src="https://img.shields.io/badge/Starter%20songs-16%20free%20songs-2ed18a?style=for-the-badge"></a>
</p>

<p align="center">
  <a href="LICENSE"><img alt="MIT licence" src="https://img.shields.io/badge/licence-MIT-3aa0ff"></a>
  <a href="https://github.com/leecyrille/StepStream/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/leecyrille/StepStream?display_name=release&color=ff2d95"></a>
  <img alt="Platform" src="https://img.shields.io/badge/platform-Windows%20%C2%B7%20Linux%20%C2%B7%20Batocera-555">
</p>

<p align="center">
  Built from scratch in <b>Rust</b> · <b>MIT licensed</b>
</p>

<p align="center">
  <sub>BROUGHT TO YOU BY</sub><br>
  <a href="https://store.pactotech.com"><img src="brand/out/pactotech-logo.png" alt="PactoTech" width="240"></a><br>
  Check out <a href="https://store.pactotech.com">arcade encoders and LED controllers from PactoTech</a>.
</p>

https://github.com/user-attachments/assets/777e310e-2f03-48c7-8af4-66986d71416b

<p align="center"><sub>The 90-second trailer, with sound: song ratings, your challenge level, the visualizer, up to four players, Nonstop and the results analysis. Also <a href="https://youtu.be/5TUd6mi16Gw">on YouTube</a>.</sub></p>

<p align="center">
  <img src="docs/screenshots/song-wheel.jpg" alt="The song wheel: every song with its rating, how well it fits you, and your scores" width="100%">
</p>

| Pick how many are playing | One player | Up to four |
|:---:|:---:|:---:|
| ![How many players?](docs/screenshots/launcher.jpg) | ![One player in a song, with live stats](docs/screenshots/gameplay.jpg) | ![Four players in a song](docs/screenshots/gameplay-4p.jpg) |
| **Results** | **Your skill, song by song** | **Two players** |
| ![Results after a song](docs/screenshots/results.jpg) | ![A player's skill, scores and speed limits](docs/screenshots/player-profile.jpg) | ![Two players in a song](docs/screenshots/gameplay-2p.jpg) |
| **Training mode** | **Learn from the first step** | **Modifiers with live previews** |
| ![The training city, with a tower for each skill](docs/screenshots/training.jpg) | ![The first lesson, with a pair of feet showing the move](docs/screenshots/training-intro.jpg) | ![The Modifiers screen](docs/screenshots/modifiers.jpg) |

<sub>Songs shown are from the free STEPcraft Starter pack (OutFox Serenity songs, see [Credits](#credits-and-thanks)). Backgrounds are projectM running MilkDrop presets.</sub>

## See it in motion

<p align="center">
  <a href="https://github.com/leecyrille/StepStream/releases/download/v0.1.0/STEPcraft-showcase.mp4"><img src="docs/screenshots/home/showcase.webp" alt="Ten songs from the starter pack, played by 1 to 4 players, each over a different MilkDrop preset" width="100%"></a>
</p>

<sub>Ten songs, 1 to 4 players, each over a different visualizer preset (recorded on autoplay). Click for the full 100-second video (no sound).</sub>

## The visualizer: projectM, the open-source MilkDrop

Remember Winamp and its legendary MilkDrop visualizer? It lives on today as
[projectM](https://github.com/projectM-visualizer/projectm), an open-source reimplementation that
runs MilkDrop presets, and StepStream uses it live behind the song wheel, the songs themselves and
the results. It reacts to the music in real time, is toned down automatically so the arrows always
stay readable, and shuffles through the thousands of free MilkDrop presets the community has
made. Songs with their own video or background art can show those instead (Settings > Display >
Song background), and slower machines get a lighter built-in visualizer.

It never costs you frames: the game measures how heavy each preset is on your graphics card
(a 30-second test it offers on first run) and quietly lightens or skips the few heavy ones,
aiming at your display's refresh rate. And the release includes **StepStream Visualizer**, the
same projectM visualizer on its own, full screen, reacting to whatever your PC is playing or hearing.

<p align="center">
  <img src="docs/screenshots/visualizer.jpg" alt="projectM visualizer on the song wheel, in a 2-player song, on the results screen and in a 1-player song" width="100%">
</p>

## Download and play (Windows)

1. Download **`StepStream-windows-x64.zip`** from the [latest release](https://github.com/leecyrille/StepStream/releases/latest) and unzip it anywhere. It comes with [eight songs](#songs), so you can play right away. (`STEPcraft-windows-x64.zip` is the same game without the songs. Installed games use it to update themselves.)
2. Optional: add more songs. Unzip song packs into `%APPDATA%\STEPcraft\config\Songs`, or point StepStream at your existing StepMania, ITGmania or OutFox `Songs` folder in Settings > Songs. [Where to find song packs](docs/SONGS.md).
3. Double-click **StepStream Unlocked** in the folder the first time to reach Settings (controls, song folders, audio offset). **StepStream Locked** is for everyday play: presets only, nothing to break. **StepStream 1 Pad + Profiles** and **2 Pads + Profiles** are like Unlocked, without what needs more pads. The **StepStream Kiosk** ones are for a public cabinet (see [Kiosk for a cabinet](#kiosk-for-a-cabinet)). Optionally run `stepcraft.exe shortcuts` to put them all in the Start menu and on the desktop. (Releases before 0.2.0 have no launchers: run `stepcraft.exe --unlocked`.)
4. Plug in a dance pad and play. Keyboard: arrows or WASD to step, Enter is Start, Esc is Back.

For the music visualizer, add MilkDrop presets (`.milk` files, for example projectM's
[Cream of the Crop](https://github.com/projectM-visualizer/presets-cream-of-the-crop) pack) to
`%APPDATA%\STEPcraft\config\Visualizer`. The projectM library ships in the zip; the presets don't.
For the song pack optimizer, put FFmpeg (`ffmpeg.exe` and `ffprobe.exe`) next to the game or on `PATH`.

StepStream updates itself: it checks the releases here when it starts and every 12 hours,
downloads a new version in the background, verifies its checksum and installs it the next
time it starts. Your settings, scores and songs are never touched. Settings > Updates can
switch this to "Tell me only" or "Off". Keep the game in a folder you own (not Program Files)
so it can update.

### Songs

The download comes with the **StepStream Song Pack**: eight original songs by PactoTech, made with
Suno. Each has five levels from Beginner to Challenge, and a sixth, Edit, for expert players.

| Song | Style | Length |
|---|---|---|
| A Slow Descent Into Footwork | Cinematic breakbeat | 2:31 |
| Boots of the Damned | Hard techno | 2:11 |
| Fast Dark Socks | Dark synth | 2:32 |
| Objects Underfoot Are Closer | Electronic rock | 2:30 |
| Sinister Steps | Dark synth | 1:45 |
| Soft Shoes, Hard Feelings | Stutter house | 2:10 |
| Trial by Arrow | Drum and bass | 2:05 |
| Useful Engine | Electronic rock, with vocals | 3:46 |

**[Get just the songs](https://github.com/leecyrille/stepstream-songs)**. You're welcome to use them: play them,
share them, edit them, sell them, and use them in your videos and your own games. You don't need to ask, just give
credit: "PactoTech. Made with Suno." Only training AI with the music isn't allowed ([licence](https://github.com/leecyrille/stepstream-songs/blob/main/StepStream%20Song%20Pack/LICENSE.txt)).

They are in a separate repository because the music isn't MIT like the game and the steps:
Suno's terms also apply to it. It also keeps the game's repository small.

StepStream also plays song packs made for StepMania, ITGmania and OutFox:
**[where to find more songs](docs/SONGS.md)**.

### Kiosk for a cabinet

Pick the one that fits the cabinet:

- **StepStream Kiosk 1 Pad** opens right on the songs, for one player.
- **StepStream Kiosk 2 Pad** asks first: Solo, Doubles or 2 players.
- **StepStream Kiosk All Pads** offers every play mode, up to 4 players.

Everyone plays as Guest, no button on the cabinet closes the game, and after a minute without a press it goes back
to the start for the next players (Settings > Game menus changes the time).

1. Set up the pads, songs and sound in **StepStream Unlocked** first.
2. To start it with Windows: press Win + R, type `shell:startup`, and put a shortcut to
   your **StepStream Kiosk** launcher in the folder that opens. On Batocera, see
   [docs/BATOCERA.md](docs/BATOCERA.md#kiosk-for-a-public-cabinet).
3. To get out: Alt + F4 on a keyboard.

## Download and play (Batocera and Linux)

**Batocera:** on the Batocera machine (over SSH: `ssh root@batocera.local`, password `linux`) run
```
curl -fsSL https://raw.githubusercontent.com/leecyrille/StepStream/main/packaging/batocera/install.sh | bash
```
then Start > Game settings > Update gamelists, and StepStream is in **Ports**. It installs the game
with its songs, the starter songs and the visualizer presets; songs go in `/userdata/roms/stepcraft`. No SSH? Unzip
**`STEPcraft-batocera-x86_64.zip`** into `roms\ports` on the `\\BATOCERA\share` network share.
Full steps, Raspberry Pi notes and troubleshooting: [docs/BATOCERA.md](docs/BATOCERA.md).

**Other Linux (x86_64, or arm64 such as a Raspberry Pi 4/5 with a 64-bit OS):** download
**`StepStream-linux-x64.zip`** (or **`StepStream-linux-arm64.zip`**) from the
[latest release](https://github.com/leecyrille/StepStream/releases/latest), unzip it somewhere you own
and open **StepStream Unlocked** (or **StepStream Locked** for everyday play, a **StepStream Kiosk** one for a public cabinet). Settings and songs live in
`~/.config/stepcraft`; `./stepcraft shortcuts` adds menu entries. Linux, Batocera and Windows
builds all update themselves the same way. (The v0.1.0 release has `.tar.gz` Linux packages
without the launchers: run `./stepcraft --unlocked` there.)

### What has been tested on Linux

So far only in virtual machines, on x86_64, with a simulated Xbox controller (December 2026):

| | Batocera 43.1 | Ubuntu 26.04 desktop (GNOME, Wayland) |
|---|---|---|
| Install | the one-line installer, from the release | the release zip, unpacked |
| Start and quit | from the Ports menu, with the pad | yes |
| Play a song; training mode (newer than the release, from the main branch) | yes | yes |
| Updating itself | 0.3.0 to 20261225_1552 | failed: needed `curl`, which Ubuntu doesn't come with. The next release also works with `wget`; until then, `sudo apt install curl` |
| projectM visualizer | no Vulkan in the VM, so the built-in one ran | yes |

On a real **Raspberry Pi 4** (4 GB, Batocera 43.1, overclocked to 2.1 GHz with the GPU at 750 MHz, passively
cooled in a FLIRC case): installing, menus, songs, sound,
a simulated dance pad and updating itself work. Frame rates: [Raspberry Pi 4: 60 and 120 fps](#raspberry-pi-4-60-and-120-fps).

Not tested yet: other real Linux and Batocera machines, real dance pads and arcade encoders on
Linux, audio timing there, and arm64 boards other than the Pi 4.

**If you try it on one of these, please say how it went**, good or bad, in an
[issue](https://github.com/leecyrille/StepStream/issues): which machine and graphics card, which
Linux or Batocera version, which pad, and the log (`~/.config/stepcraft/logs/stepcraft.log`, on
Batocera `/userdata/system/configs/stepcraft/logs/stepcraft.log`).

### Raspberry Pi 4: 60 and 120 fps

A dance game needs a steady frame rate, so StepStream aims for your display's own refresh rate and sets itself up
for it. On a Pi 4 there is nothing to change: it starts at **1280x720**, Quality **High**, with the
built-in visualizer behind the songs.

Measured in December 2026 on a **Pi 4 with 4 GB, overclocked** (processor 2.1 GHz, graphics
750 MHz) in a **passively cooled FLIRC case**, on Batocera 43.1. It stayed at or below 50 °C in these short
tests and never slowed down from heat. A Pi 4 at its stock speed is slower and hasn't been measured.

| Display | Songs, visualizer on | Song wheel and launcher |
|---|---|---|
| 1280x720, 60 Hz | 60 | 60 |
| 1280x720, 75 Hz | 75 | not measured |
| 1280x720, 90 Hz | 90 | not measured |
| 1280x720, 120 Hz | 119 to 120 | 108 to 114, loading included |
| 1920x1080, 60 Hz | 60 | 57 to 58, loading included |

The 75, 90 and 120 Hz rows used a simulated display on the Pi's second HDMI port, not a real monitor.
In a 50 second song at 120 Hz, at most 5 frames in 600 came late. Without the display's limit the same
songs ran at 211 fps at 720p and 120 at 1080p.

**How it holds the rate** (Settings > Display > Hold the frame rate, on by default):

- It keeps the Pi's processor from slowing down between frames, which was what made it drop to 56 to 59.
- If songs still run slow, the background gives way one step at a time: first the song's video, then a softer
  visualizer, then a still picture. Notes, judgments and timing never change. It remembers
  what your machine needs, so a faster board keeps everything on.

**For 120 fps on a Pi 4:** use a display with a 1280x720 120 Hz mode, and choose that mode in Batocera, which
usually picks 60 Hz by itself. The steps are in [docs/BATOCERA.md](docs/BATOCERA.md#75-90-or-120-hz). Songs with a video ran at
about 105 to 113 there until the video was switched off, which happens by itself after a few seconds.
At 60 Hz a 720p video held 60.

#### Next to OutFox, ITGmania and StepMania on the same Pi

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/charts/pi4-compare-dark.svg">
  <img src="docs/charts/pi4-compare-light.svg" alt="Bar chart of average frame rates on a Raspberry Pi 4. The same numbers are in the table below." width="100%">
</picture>

<details>
<summary>The numbers as a table</summary>

Average fps in a song, normal chart / chart full of mines:

| | StepStream | OutFox | ITGmania | StepMania |
|---|---|---|---|---|
| 1280x720, 60 Hz | 60.0 / 60.0 | 60.0 / 52.9 | 41.4 / 45.5 | 39.7 / 36.6 |
| 1920x1080, 60 Hz | 60.0 / 60.0 | 25.8 / 23.3 | 25.9 / 27.9 | 22.6 / 21.0 |
| 1280x720, simulated 120 Hz | 119.7 / 118.8 | 61.5 / 55.5 | 45.6 / 50.4 | 40.1 / 37.3 |

</details>

We measured this ourselves in December 2026 on the overclocked Pi 4 described above, so read it with these in mind:

- **Same for all four:** the songs, charts, arrow speed, a still picture behind the notes, and autoplay. We counted
  the frames that reached the display, over 20 seconds of each song. ITGmania's 20 seconds began about 8 seconds
  earlier in the song, and its arrows were spaced a little wider.
- **Different:** each game drew its own default theme with its default settings, so they don't draw the same
  things, and some may have settings that make them faster. StepStream was tuned on this very Pi.
- **Versions:** StepStream's main branch of December 26, 2026; OutFox alpha 0.5.0 pre-043, its official Pi build; ITGmania
  1.3.0 and StepMania 5.1.0 (source of November 8, 2026), which have no Pi build, so we compiled them from their official source.
- **The processor slowing down between frames** costs the others speed too; StepStream prevents it by itself. With the
  processor kept awake, the mines chart at 720p and 60 Hz rose to 56.7 in ITGmania and 46.1 in StepMania. OutFox
  gained about 1 fps.

**Availability:** the arm64 packages above run on a Pi 4. The steady frame rate and these settings are newer than
version 0.3.0. If you already had StepStream on a Pi, your saved settings stay as they are: set the
resolution to 1280x720 and Quality to High yourself. A Pi 5 and other arm64 boards should run
the same package but are untested; they start at 1080p and step down if they need to.

## What we're aiming for

We want this to be the best dance game there is to come home to, and these are the parts we care
about most. When reports compete for attention, this is the order.

1. **Songs picked for you.** Recommendations that know your level, what you enjoy and how tired you are.
2. **Stats worth chasing.** Progress, records and goals of your own, and online leaderboards.
3. **Training that meets you where you are**, from a first step to the last few percent.
4. **Plug in and dance, and tune everything when you want to.** The basics are a button away. Behind
   them is every setting, and an MCP server so an AI agent can change them for you.
5. **Smooth on modest machines**, with the visualizer or without.

### Where that stands

- **No controller conflicts on arcade cabinets.** Cabinets with XInput encoders such as the PactoTech 4000T no longer fight with your dance pad. A DirectInput pad like an L-TEK keeps a locked mapping by its USB ID, unaffected by the encoders, even while they're in XInput mode. *(Built.)*
- **Song selection that knows each player.** Every player keeps their own speed and difficulty range, and the wheel only shows songs they can play. Learning profiles keep a skill rating per person that updates after every song and keeps the filter matched to how they actually play. *(Built.)*
- **Guest for parties.** Anyone can jump in: Guest shows every song, starts at an easy C150 and keeps no scores or skill, only how each song went. Settings can hide it.
- **One difficulty scale for every song.** Packs rate their charts on different scales, so StepStream computes its own rating for every chart, on the In The Groove scale, and shows it beside the pack's number. *(Built; see [below](#one-difficulty-scale-for-every-pack).)*
- **Learn to play, or get better.** Training mode teaches brand-new players from their first step to a first song, finds out what you can do, and gives lessons on what holds you back, at your pace, over music that builds as you improve. *(Built; see [below](#training-mode).)*
- **Continuous play.** Nonstop runs (Cruise, Redline, Intervals) pick the next song for you from your skill and estimated fatigue, so you can just keep dancing. *(Built.)*

## Training mode

TRAINING is on the song wheel's group list, with three ways in:

- **Intro**, for someone who has never played: from which foot goes where to a first whole song. A pair of feet on the screen shows every move first.
- **Assessment**, for someone who has: it starts easy and gets harder until it knows what you can do, on the pad and on the keyboard separately.
- **Lessons**: twelve of them, from timing and jumps to crossovers and stamina. Full auto picks the one that helps you most and slows down, speeds up or changes the exercise as you go.

The music is generated by the game as you play, so it fills out when you do well and lifts when you break through. Your skills are a neon city: each one is a tower as tall as the song level it's good for. New players also get songs that fit from the first one, because training sets where their skill rating starts.

How it works: [docs/TRAINING.md](docs/TRAINING.md).

## One difficulty scale for every pack

Song packs online are all over the map. Each charter picks their own numbers, and the
games themselves don't agree: an In The Groove 10 is about a 15 in today's DDR, and DDR
changed its own scale in 2008 (DDR X went from 1-10 to 1-20 and re-rated every song),
so an old DDR "9" and a DDR A "9" are very different charts. If you already know every
song in your collection that's fine, but a player who is still progressing can't tell
which song is their next step up.

So StepStream rates every chart itself, blind, from its steps alone, on the In The Groove
1-20 scale. It was trained only on officially rated charts (In The Groove 1 and 2, DDR A
era songs and DDR SuperNOVA), never on community packs. Every row of steps gets a cost
learned from those charts: a plain step costs 1, a jump a bit more and a jump right after
another jump more again, and crossovers, steps while holding, off-beat rhythms and
hands add their own extra. A short formula turns the busiest parts, the average and the
fastest steps into a level. Plain streams stay moderate; dense jumps raise the level a
lot, spaced-out ones barely.

On the official charts it rates, the rounded number is within one level of the official
rating 98.5% of the time for In The Groove singles and 96.6% for DDR A (cross-validated).
A song with a long section much harder than the rest is rated higher on purpose, because
that section is what you have to get through. The wheel shows it next to the
pack's own number, and the fit faces, skill profiles and Nonstop all use it.
How it's built and tested: [docs/RATING.md](docs/RATING.md).

## Four players, one dance pad

<p align="center">
  <img src="docs/screenshots/home/pad-and-controllers.jpg" alt="One dance pad as P1 plus three Xbox controllers as P2 to P4" width="100%">
</p>

Dance pads and Xbox (XInput) controllers work together out of the box, with no setup. With a
single dance pad, three friends can play along on controllers while everyone takes turns on the
pad. StepStream plays up to four players on one screen, singles or doubles, each with their own
speed, difficulty and colour.

## See every modifier before you pick it

<p align="center">
  <img src="docs/screenshots/home/modifiers.webp" alt="The Modifiers screen: live previews of X, C and M speeds on a pattern that speeds up and slows down, then the fail options, music rate, Remove and the advanced rows" width="100%">
</p>

Press Start twice on a song (on the wheel or the results screen) to open Modifiers. Every row explains its options with live previews
drawn by the game itself: the Speed cards play a pattern whose tempo doubles and halves, so you can
see how **X** (multiplies the song's tempo), **C** (constant, the easiest to read) and **M** (a cap on
the fastest part) really differ. Choices are saved to your profile.

## Slow a song down to learn it, and it still sounds right

Song speed plays any song from 50% to 200%, in 5% steps, without changing its pitch. Set it at
the top of the Modifiers screen or on the pause card, or let "Slow down 20%" ease the song off
when you would have failed.

Practice a section loops the few measures you keep missing, at any speed, with a clap on every
arrow if you want one. Hold Start on a song, or pick "Practice this part" when paused. Pick the
section on a time bar as wide as the screen, from the pad or by dragging it with a mouse.

<p align="center">
  <img src="docs/screenshots/home/song-speed.png" alt="Waveforms of the same moment of a song at 120%, 100% and 80% speed. Each drum hit keeps its length; the sound between hits is 0.75 times as long at 120% and 1.37 times as long at 80%. Below, one drum hit at 80% speed: it starts clean and on the beat in StepStream, and starts early and blurred when everything is stretched the same." width="100%">
</p>

StepStream finds the drum hits and other sharp attacks first, and plays the 35 ms on either side of
each one at the original speed (less where hits are very close together). The sound in between
makes up the time, so every hit stays sharp and lands on its arrow. The stretching itself is a
[phase vocoder](https://arxiv.org/abs/2202.07382), which carries each note on smoothly at its own
pitch. Low and high sounds are done separately: long slices keep bass notes clear, and short ones
keep cymbals crisp.

How others do it:

- **StepMania 5** keeps the pitch too. It [cuts the song into 30 ms slices](https://github.com/stepmania/stepmania/blob/master/src/RageSoundReader_SpeedChange.cpp), looks for the spot where the next slice fits best and crossfades. Drums and notes get the same treatment. StepStream's first version also spliced slices, but sustained chords came out a little rough.
- **SoundTouch**, a widely used audio library, [splices in a similar way](https://allstar.jhuapl.edu/repo/p4/i386/soundstretch/doc/README.html).
- **Rubber Band**, another audio library, is the closest to StepStream: [a phase vocoder that starts fresh at each drum hit](https://breakfastquay.com/rubberband/technical.html) and varies the stretch in between.

<sub>The top half of the picture is a real second of "Into My Dream" by Lagoona / Andreas Viklund ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), from the Starter songs, run through StepStream's own code. The close-up is a generated drum hit over a chord. The code is in [`crates/stepcraft-audio/src/stretch/`](crates/stepcraft-audio/src/stretch/).</sub>

## Why StepStream

- **Opens instantly, even with a huge song library.** The wheel opens with the songs from the last run straight away while the song folders are checked in the background. New songs pop in as they're found, a small "Scanning songs" tag shows in the corner until it's done, and the scan pauses while you play so it can't cause a stutter. Measured with 1,000 songs on our test PC (Windows, RTX 2080 Ti): the song list is ready 20 ms after launch and the game is on screen in about 1.3 seconds; reading 1,000 new songs the first time takes 1.5 seconds, and it now happens in the background instead of holding up the start.
- **Clean launch for front ends.** No console window, so it starts cleanly from CoinOps, LaunchBox or a desktop shortcut. The log goes to `%APPDATA%\STEPcraft\config\logs\stepcraft.log`.
- **Boots straight to playing.** Pick how many are playing, then each player's profile (for example C450, 1X or a kids' C150), and you're on the song wheel. The Locked mode hides every setting, so it suits a kids' setup. The Kiosk mode is for a public cabinet: everyone is a Guest.
- **Songs at your level.** Each preset has a min / favourite / max difficulty. The wheel shows the songs in your range and picks your chart for you.
- **Pads that stay put.** Dance pads are tied to their USB VID/PID, Xbox controllers keep their own slots, and the keyboard always works. Unplugging something never shuffles the players.
- **1 to 4 players**, singles and doubles, each with their own speed, difficulty and colour.
- **Reads what you already have:** StepMania 5, ITGmania and OutFox song folders (`.sm` and `.ssc`), note skins, judgment graphics, fonts and backgrounds.
- **Looks good:** a live projectM visualizer (MilkDrop, the classic from Winamp) behind everything, song videos, whole-song previews and an idle jukebox, and a clean neon theme where every colour can be changed.
- **Cabinet lights:** StepMania's SextetStream (file, pipe or serial), WLED and E1.31 / sACN.
- **Scriptable:** a built-in MCP server lets a local AI agent change any setting, and `.stepcraft` files move all settings (and songs) between machines.
- **Light on memory, and it stays that way.** About 215 MB of RAM on the song wheel and in a song, or about 290 MB with the visualizer on ([numbers](#memory-use)). It doesn't creep up while you play.
- **Fast:** written in Rust on wgpu and SDL3, aimed at low-end PCs and a Raspberry Pi 4 later.

### Memory use

RAM as Task Manager shows it, with the free starter songs on our test PC (Windows 11, RTX 2080 Ti):

| | Song wheel | Playing a song | Video memory |
|---|---|---|---|
| 1080p screen, visualizer off | 213 MB | 216 MB | 230 MB |
| 1080p screen, visualizer on | 285 MB | 287 MB | 380 MB |
| 4K screen, visualizer off | 217 MB | 211 MB | 350 to 605 MB |
| 4K screen, visualizer at 1080p | 284 MB | 291 MB | 565 to 825 MB |
| 4K screen, visualizer at 1440p | 306 MB | 305 MB | 860 MB |
| 4K screen, visualizer at 4K | 454 MB | 460 MB | 890 to 970 MB |

The visualizer has its own resolution. On a 4K screen it is 1080p until you run the benchmark, which picks a higher one if your PC can keep up; you can also choose it yourself. Each number is the average over about a minute.

Song titles in Japanese add about 200 MB once the first one is on screen, because the system's Japanese font is loaded then.

We also left it running to look for leaks, watching all the memory the game had reserved:

- **Songs:** 93 plays in a row over 50 minutes, visualizer off, stayed between 395 and 428 MB and ended at 408 MB.
- **Visualizer:** all 9,795 Cream of the Crop presets, one after another, went from 213 to 269 MB. At the normal 30 seconds per preset that is less than 1 MB per hour.

## Brought to you by PactoTech

<a href="https://store.pactotech.com"><img src="brand/out/pactotech-logo.png" alt="PactoTech" width="280"></a>

StepStream is made and supported by the owner of [PactoTech](https://store.pactotech.com),
which builds arcade encoders and LED controllers for home arcade cabinets. Go check them out:

- **Control interfaces (arcade encoders):** the [4000T](https://store.pactotech.com/products/copy-of-pacto-tech-4000t-4-player-control-interface-for-arcade-cabinets-supports-xinput-protocol) (4 players), [2000T](https://store.pactotech.com/products/pacto-tech-2000t-2-player-control-interface-for-arcade-cabinets-supports-xinput-protocol) (2 players) and [1000T](https://store.pactotech.com/products/products-pacto-tech-1000t-1-player-twinstick-control-interface-for-arcade-cabinets-supports-xinput-protocol) (1 player twin-stick), all XInput.
- **Trackball encoders:** [ATLAS1](https://store.pactotech.com/products/pacto-tech-atlas1) (trackball and keyboard) and [ATLAS0](https://store.pactotech.com/products/pacto-tech-atlas0-trackball-encoder) (trackball). StepStream can use a trackball or spinner to fly through the song wheel.
- **[SpecVision](https://store.pactotech.com/products/accessory-pacto-xinput-status-display)** status display and the **[DongleMaster](https://store.pactotech.com/products/donglemaster-xbox-wireless-adapter-controller)** Xbox wireless adapter module.
- **Wiring kits** for HAPP and Sanwa controls, mode switches and accessories.
- **LED controllers (in development):** an LED board with deep StepStream integration (pads, judgments, beats and music on your cabinet's lights).

StepStream stays highly compatible with everyone else's hardware too: any dance pad, any
gamepad or encoder, keyboards, WLED strips, E1.31 controllers and the SextetStream boards
that StepMania supports (LitBoard, Arduino sketches).

## Found a bug? We'd love to hear about it

Every bug is an opportunity to make the game better, and so is anything that felt confusing, slow
or missing. Open Settings > **Report a problem** in the game: it gathers your version, system and
recent log, shows you exactly what it says, and opens a short form in your browser. Or
[start here](https://github.com/leecyrille/StepStream/issues/new/choose). One sentence is plenty.

What happens next: the project's AI reads and sorts new reports, puts the same problem together, tries
to make it happen, and prepares a fix. The maintainer approves every change, and the release notes
name the reports that led to each fix. More in [CONTRIBUTING.md](CONTRIBUTING.md), which is also the
place to start for pull requests, note skins, translations and testing on hardware we don't have.
AI coding agents (and the people driving them): read [AGENTS.md](AGENTS.md) first.

## Credits and thanks

StepStream is written from scratch, but it stands on a lot of other people's work. Its author,
Lee, is a long-time fan of StepMania and OutFox and has been playing StepMania since around
2006. StepStream wouldn't exist without them.

**StepMania 5** (MIT, [stepmania/stepmania](https://github.com/stepmania/stepmania)), by the StepMania team:
- The simfile format and its parsing rules (`.sm` / `.ssc`, the MSD tokenizer), timing data (BPM changes, stops, delays, warps, fakes), judging, hold and roll rules, the StepMania step timing, mines and the "Normal" life bar all follow StepMania 5's behaviour.
- The SextetStream lights encoding is ported from StepMania 5 (code by Peter S. May; licence in [NOTICE](NOTICE)).
- The modifiers (Turn, Remove, Insert, Accel, Drunk, Tornado, Hidden, Reverse, Hallway and the rest) are ported from StepMania 5's NoteDataUtil and ArrowEffects (Chris Danford, Glenn Maynard; licence in [NOTICE](NOTICE)).
- Note skin, song folder and theme-part layouts, quantization colours, the global offset convention and banner fallbacks match StepMania so existing content just works.

**In The Groove, ITGmania and Simply Love:** the EX score and its weights, the pad-first
arcade feel and a lot of the presentation are inspired by ITG and its community.
The default **Cyber** note skin is by **LightningXCE**, bundled from ITGmania while it was
MIT licensed ([commit 9737482f](https://github.com/itgmania/itgmania/tree/9737482f7c50dccd52ea36aecad7127fbbf942f4/NoteSkins/dance/cyber); details in [its credits](assets/noteskins/cyber/CREDITS.md)).

**Project OutFox:** inspiration for a modern, multi-player engine, and the
[OutFox Serenity](https://github.com/TeamRizu/OutFox-Serenity) packs, which StepStream was tested
with. The free **STEPcraft Starter** songs download is 16 Serenity songs whose music, art and
charts are under free licences (CC BY / CC BY-SA). Their artists and chart authors are credited
in the `CREDITS.md` inside that zip.

**Also bundled or used:**
- [projectM](https://github.com/projectM-visualizer/projectm) (LGPL 2.1, shipped as a separate library with its source), and the MilkDrop preset format by Ryan Geiss.
- Menu sounds from [Kenney](https://kenney.nl)'s Interface Sounds (CC0); the mine explosion is qubodup's [Synthesized Explosion](https://opengameart.org/content/synthesized-explosion) (CC0).
- The training music is original, written for StepStream as note data and played by its own synths ([crates/stepcraft-music](crates/stepcraft-music)). No samples; MIT like the rest.
- The Training mode coach is an original voice, not a real person, made with [Qwen3-TTS](https://github.com/QwenLM/Qwen3-TTS) by the Qwen team at Alibaba Cloud (Apache 2.0). Only the finished recordings are in the game ([credits](assets/coach/CREDITS.md)).
- The fit faces (Snooze, Comfy, Solid, Spicy, Long Shot) are [Twemoji](https://github.com/jdecked/twemoji) graphics by Twitter, Inc and other contributors (CC BY 4.0; [credits](assets/fit/CREDITS.md)).
- Fonts: [Inter](https://rsms.me/inter/) (OFL), [Titan One](https://fonts.google.com/specimen/Titan+One) (OFL), [Barlow Condensed](https://fonts.google.com/specimen/Barlow+Condensed) (OFL) and [Yellowtail](https://fonts.google.com/specimen/Yellowtail) (Apache 2.0).
- Song speed: the pitch-keeping stretch follows ["Phase Vocoder Done Right"](https://arxiv.org/abs/2202.07382) by Zdeněk Průša and Nicki Holighaus, and runs on [RustFFT](https://github.com/ejmahler/RustFFT) by Allen Welkie and Elliott Mahler (MIT or Apache 2.0).
- Sound: [Symphonia](https://github.com/pdeljanov/Symphonia) by Philip Deljanov (MPL 2.0) and [libopus](https://opus-codec.org) (BSD) decode the songs, and [cpal](https://github.com/RustAudio/cpal) (Apache 2.0) plays them.
- Graphics: [wgpu](https://wgpu.rs) and [glow](https://github.com/grovesNL/glow) draw on the graphics card, [tiny-skia](https://github.com/linebender/tiny-skia) (BSD) and [fontdue](https://github.com/mooman219/fontdue) draw shapes and text, and [image](https://github.com/image-rs/image) loads the art.
- Pads, controllers and lights: [SDL 3](https://libsdl.org) (zlib) through [sdl3-rs](https://github.com/vhspace/sdl3-rs) (MIT), and [serialport](https://github.com/serialport/serialport-rs) (MPL 2.0).
- [FFmpeg](https://ffmpeg.org) for song videos, recording and the pack optimizer. It is a separate program you add yourself, not part of the download.
- Every other library built into the game is listed with its licence in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), which also comes with the downloads.

Full licence texts and notices: [NOTICE](NOTICE) and [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt). The PactoTech name and logo
(`brand/out/pactotech-logo.png`) are PactoTech's trademarks, included with permission; they
are not covered by the MIT licence. Neither are the music and pictures in the [StepStream Song Pack](https://github.com/leecyrille/stepstream-songs/blob/main/StepStream%20Song%20Pack/LICENSE.txt).

## More screenshots

<details>
<summary>Launchers, settings, every player count, results and note skins (captured on the free Starter songs)</summary>

| Pick a profile, 1 player (Locked) | The same, Unlocked | New profile |
|---|---|---|
| ![launcher-locked](docs/screenshots/launcher-locked.jpg) | ![launcher-unlocked](docs/screenshots/launcher-unlocked.jpg) | ![new-preset](docs/screenshots/new-preset.png) |

| 2 players pick at the same time | 4 players pick at the same time | Song wheel: groups |
|---|---|---|
| ![launcher-2p](docs/screenshots/launcher-2p.jpg) | ![launcher-4p](docs/screenshots/launcher-4p.jpg) | ![wheel](docs/screenshots/wheel.jpg) |

| Song wheel, 2 players | Gameplay, 3 players | Paused |
|---|---|---|
| ![wheel-2p](docs/screenshots/wheel-2p.jpg) | ![gameplay-3p](docs/screenshots/gameplay-3p.jpg) | ![pause](docs/screenshots/pause.jpg) |

| Settings: controls | Settings: display | Settings: game and menus |
|---|---|---|
| ![controls](docs/screenshots/controls.png) | ![settings-display](docs/screenshots/settings-display.png) | ![settings](docs/screenshots/settings.png) |

| Settings: theme and colours | Settings: lights | Note skins (cyber, flat, classic; every quantization) |
|---|---|---|
| ![settings-theme](docs/screenshots/settings-theme.png) | ![settings-lights](docs/screenshots/settings-lights.png) | ![noteskin](docs/screenshots/noteskin.png) |

| Results, 2 players | | |
|---|---|---|
| ![results-2p](docs/screenshots/results-2p.jpg) | | |

These are free to reuse. How they are taken, and how to see older versions:
[docs/screenshots](docs/screenshots/README.md).

</details>

## Build
```
cargo build --release
cargo run --release -p stepcraft -- --profile C450 --songs path/to/Songs
```

The game uses SDL3 for its window and input. By default (`bundled` feature) SDL3 is
compiled from source and linked statically, so a plain `cargo build` works on
Windows and Linux as long as **CMake** and a **C compiler** are installed
(Visual Studio Build Tools or MinGW on Windows; `build-essential` plus the X11 /
Wayland dev headers on Linux). To link a system SDL3 instead:
`cargo build -p stepcraft --no-default-features --features opus`.

## Run
```
stepcraft                          # launcher, Locked (the default): presets + play mode only
stepcraft --unlocked               # launcher with + New preset, edit / delete and Settings
stepcraft --unlocked --pads 2      # only what two pads can play (1, 2 or all); works with every launcher
stepcraft --kiosk --pads 1         # public cabinet: everyone plays as Guest, no button quits
stepcraft --profile C450           # straight to the song wheel with the C450 preset
stepcraft --profile 1X --songs D:\Songs --windowed
stepcraft --mode 2p --profile C450 --profile 1X   # 2 players, one preset each
stepcraft shortcuts                # all the launchers as shortcuts
stepcraft shortcuts --dir DIR      # ... written into DIR only (--no-desktop, --no-menu)
stepcraft gen-test-song DIR        # a few test songs (banners in several shapes)
stepcraft --autoplay --profile C450 --screenshot-after 10 --screenshot-path shot.png --quit-after 12
stepcraft export backup.stepcraft [--songs]
stepcraft import backup.stepcraft [--override-machine]
stepcraft mcp                      # MCP server on stdio (config tools)
stepcraft --console                # Windows: show the log in a console window
stepcraft coinops --out DIR [--profile C450 ...] [--seconds 30] [--fps 30|60]
                  [--size 1920x1080|1280x720] [--song "Pack/Song"] [--logos-only]
```
`stepcraft coinops` writes, for every launcher preset (or those given with
`--profile`), a front-end logo `StepStream <preset>.png` (1200x450, transparent: the
logo with the speed mod and MIN-MAX range, the layout of `brand/stepstream_brand.py`)
and `StepStream <preset>.mp4`: 30 s of the preset playing a song on autoplay from its
preview point, H.264 / yuv420p with the song's audio. The video is rendered offscreen
(no window; needs a GPU or a software Vulkan / GL driver) at a fixed frame rate, so it
is smooth whatever the machine's speed, and encoded by FFmpeg (next to `stepcraft`, on
`PATH` or `STEPCRAFT_FFMPEG`; run as a separate program, never linked) with the
first H.264 encoder it has: libx264, NVENC, Quick Sync, AMF, Media Foundation,
VideoToolbox or OpenH264. Each preset plays a song from its range picked by its name
(the same one every time) unless `--song` names one. Also in Settings > Display
("CoinOps logos and 30 s videos", into `<config>/CoinOps`) and as the MCP tool
`coinops_export`.

`stepcraft check-timing` listens to every song and lists the ones whose steps are early,
late or slightly off tempo; `--fix` lines them up when they are played (song files are
never changed) and `--undo` goes back. Also in Settings > Song timing and as the MCP tool
`song_timing`.

On Windows the release `stepcraft.exe` opens no console window. The log is always
written to `<config>/logs/stepcraft.log` (the run before is kept as
`stepcraft.prev.log`); started from a terminal it prints there too, and `--console`
opens a console window for it.

`stepcraft shortcuts` makes the launchers with the StepStream icon that run the game
with `--locked`, `--unlocked` or `--kiosk`, some with `--pads` (plus `--config-dir` if you gave one): `.lnk` files on
the desktop and in the Start menu on Windows (via PowerShell), `.desktop` files in
the applications menu and on the desktop elsewhere.

Song folders come from `settings.machine.<platform>.library.song_roots` plus any
`--songs`; add several (a Dropbox or Google Drive folder works like any other) in
Settings > Songs or with the MCP tools `song_roots_list` / `song_roots_add` /
`song_roots_remove`. A song that is in two folders (same simfile, or same pack, title,
artist and charts) is shown once, from the folder listed first. A song's audio is its
`#MUSIC` file (any letter case), else the first audio file in its folder, as in
StepMania; songs with no audio at all (e.g. a clone of a pack without its `.opus`
files) are left off the wheel and counted in the Settings > Songs header ("N missing
audio"), with a warning per song in the log. Turn that off with
`settings.library.hide_songs_without_audio = false` (Settings > Songs, "Songs without
audio"). A song whose audio can't be decoded is never played silently: the game says
"Couldn't play this song's audio" and goes back to the wheel. Song folders are scanned in the
background: each start shows the songs from `song-cache.json` (in the config folder) at once,
then new or changed songs pop in as the scan reads them (a "Scanning songs" tag shows in the
corner of the menus meanwhile; the scan pauses during a song). A song deleted since the last
scan drops off the wheel with a "Song removed" note when you reach it. Config changes (from the MCP server, the
Settings screen or by hand) are picked up within a second. F11 toggles fullscreen.

### Controls
Defaults: arrows / WASD, Enter = Start, Esc = Back (pads and gamepads per the
bindings). Back + Start quits from anywhere.

- **Launcher:** first how many are playing: Left/Right picks 1 to 4 players, Up/Down
  Solo or Doubles (for two players, one pad or two each), Start continues. Then who:
  with one player Left/Right picks the profile and Start plays. With 2-4 players
  everybody picks at the same time on their own controls: Up/Down picks, Start locks
  in, Back undoes it, and the song wheel opens when all are ready. (With a single
  controller, keep going after your own pick to pick for the others.) Back goes back
  to the play mode. Everything works with the mouse too. Unlocked only: hold Start on
  a profile to edit it, "New profile" at the end of the row, Up for Settings, and
  Edit / Delete buttons for the mouse (a delete is confirmed with Left, Up, Down within
  10 s; the last profile can't be deleted).
- **Song wheel** (pad, keyboard and XInput alike): Left/Right change song (hold to
  repeat), Up/Down change your difficulty (Up easier, Down harder), Up+Down
  together jumps to the next group, Left+Right together (or Tab / L3) shows all
  songs (out-of-range ones dimmed), Start plays, Start twice opens Modifiers and Back
  goes back to the groups, then to the launcher.
  **Hold Start** for a menu with the rest, so four arrows, Start and Back are all you
  need: add to favorites, Modifiers, show all songs, move the difficulty range, search
  (with an on-screen keyboard) and random song. Shortcuts for the same things: F
  favorites, PageUp/PageDown or RT/LT move the range, `/` searches, R3 is random and
  LB/RB change group. Favorites have a gold star and their own FAVORITES group.
  In multiplayer Player 1 drives the wheel and each player's Up/Down changes
  their own difficulty.
- **In a song:** tap Start to pause, hold Start 2 s or hold Back 2 s to leave. Switching
  to another window pauses the song and mutes the game; tap Start to go on. If nobody
  steps for 10 seconds while arrows go by, the song pauses until a button is pressed.
  After a pause the song goes back 3 seconds: the steps you already did go by in grey while
  you get in position, and the score goes on from where you paused. The
  top bar shows the time left. Each player's pace % (the score they are on course
  for) floats over their arrows, with how far that is above or below their best, or
  the result expected of them if they have no best yet (Settings > Display can move
  it below the arrows or hide it). In 1 player the
  right panel shows the chart's CALCULATED (StepStream) and OFFICIAL (pack) ratings,
  score, PACE (the % you are on course for), BEST (your best for
  this preset) and EX (ITG-style score), judgment counts, combo, holds and life.
- **Results:** Left / Right picks what's next (a suggested song, Browse, Try again,
  Favorite or Switch profile), Up / Down changes the difficulty of a song or of
  Try again, and Start does it (F also favorites the song); Back goes to the song wheel.
  Each player's score is saved as the best
  for their preset (shown as BEST on the wheel); beating every preset's best is a
  NEW RECORD. `scores_get` over MCP reads both.
- **Settings (Unlocked):** Up/Down picks a section, Right / Start opens it;
  inside, Up/Down picks a row, Left/Right changes it, Start presses buttons,
  removes a binding or starts "+ Add" (press the new button or key within 6 s).
  Sections: controls (P1-P4, Game / Menu layer), timing offset, display
  (fullscreen, vsync, resolution, quality, song background, pace % position), audio (device, buffer, global and
  visual offset), songs (folders: add by typing a path, move up / down, remove,
  rescan), theme (note skin, player colours and every theme colour as hex), mouse
  & spinner. Timing offset opens the offset tester
  (tap along to a metronome; the average error suggests a global offset, hold
  Start or click Apply to save it).

### Mouse, trackball and spinner
Everything works with a mouse: click profiles, play modes, buttons, settings rows
and wheel rows (click selects, click the selected row or double-click to play);
right click is Back. The scroll wheel moves the song wheel one song per notch,
accelerating on fast flicks; horizontal scroll changes group. The cursor hides
after 2 s without moving and during songs.

A trackball or spinner can drive the wheel like an arcade spinner: in Settings >
Mice & spinner mark it (it is matched by USB VID/PID), then set speed, axis and
direction. Its motion then spins the song wheel and launcher with momentum and
never moves the pointer; other mice behave normally. The same list lives in the
config as `input.spin_devices` (also reachable from MCP):
```toml
[[input.spin_devices]]
vid = "046D"
pid = "C408"
speed = 1.0      # rows per 100 counts
axis = "y"       # or "x"
invert = false
```
On Windows the mice are read with Raw Input; on Linux from `/dev/input/event*`
(your user needs to be in the `input` group).

Raw HID pads (Windows): `input.raw_hid = true` (Settings > Controls "Read pads with
raw HID", or MCP `settings_set`; off by default, applies at once) reads dance pads
and other HID joysticks through Raw Input instead of SDL: pads SDL doesn't list are
found, two identical pads are told apart by USB port, and presses are timestamped
when Windows delivers them. XInput controllers and gamepads SDL maps (PlayStation,
8BitDo...) stay with SDL, and no device is ever read by both. Button numbers are
the same either way, so bindings carry over. `stepcraft-input-probe --raw-hid`
lists what each side reads.

### Theme, player colours and note skins
All colours are config (hot-reloaded, also from MCP with `settings_set` or the
`theme_get` / `theme_set` shortcuts):
```toml
[gameplay]
noteskin = "cyber"        # or "flat", "classic" or a skin folder name (an old "cel" loads as cyber)
noteskin_p2 = "Metal"     # optional per player (p2..p4); unset = player 1's

[theme]
judgment = "Love"         # a sheet from <config>/Judgments (unset = built-in text)

[theme.fonts]
heading = "Righteous-Regular.ttf"   # from <config>/Fonts: bold titles and labels
body = "Lato-Regular.ttf"           # regular text
numbers = "Bebas-Regular.ttf"       # speeds and big numbers (Titan One by default)

[video]
song_background = "videos_or_visualizer"  # or "videos_or_images", "visualizer_only"
accuracy_position = "above"               # or "below", "hidden"
fast_slow = false                         # FAST / SLOW on each step (a profile can have its own)
fast_slow_size = 100                      # percent
fast_slow_height = 50                     # 0 = at the receptors, 100 = at the judgment
fast_slow_spread = 100                    # left / right of the middle, percent of a lane

[theme.players]
p1 = "#EC008C"            # pink
p2 = "#3BC6F3"            # cyan
p3 = "#A6E64A"            # lime
p4 = "#FFB547"            # amber

[theme.colors]
background = "#07070B"
accent = "#EC008C"        # selection / focus (the logo pink)
text = "#FFFFFF"
judgment_miss = "#EF4B3A"
life_normal = "#4AD8FF"
# ... `stepcraft mcp` -> settings_list prefix "settings.theme" lists all of them
```
The default "cyber" skin is LightningXCE's Cyber note skin from ITGmania, bundled
unchanged in `assets/noteskins/cyber/` (credits and licence notes in its
`CREDITS.md` and in [NOTICE](NOTICE)); StepStream renders its MilkShape models and
animated textures itself the way StepMania does (depth buffer and alpha test: hollow
neon outlines, untinted silver receptors), baking them into sprite atlases at
startup, and a test compares the result with a screenshot of the real skin. "flat" is StepStream's own procedural, flat design (thick dark outline,
flat quantization colour, one highlight band) and "classic" its gradient variant.
`cargo run -p stepcraft-render --example noteskin_sheet -- out.png` renders all
three. The `assets/` folder is found next to the executable (or in the repo when
run with cargo), like the fonts.

### Drop-in theme parts (skins, judgments, fonts, backgrounds)
Put parts of other themes in the config dir (`--config-dir`, `$STEPCRAFT_HOME`, or
the OS config dir: `%APPDATA%\STEPcraft\config` on Windows, `~/.config/stepcraft`
on Linux; Settings > Theme shows the exact path); Settings > Theme and MCP
(`noteskins_list`, `theme_parts_list`) list them:
```text
<config dir>/
  NoteSkins/dance/<name>/   StepMania 5 / ITGmania / OutFox dance note skins
                            (metrics.ini, NoteSkin.lua, textures, .txt models)
  Judgments/                judgment sheets: "Love 1x6.png", "ITG 2x6 (doubleres).png"
                            (6 rows Marvelous..Miss; 2 columns = early / late)
  Fonts/                    .ttf / .otf files for theme.fonts.heading / body / numbers
  Backgrounds/              .png / .jpg / .webp shown when a song has no background
                            ("Videos or images" mode; picked by song title)
```
To use the skins of an existing install without copying, add its folder to
`settings.library.noteskin_dirs` (per machine), e.g.
`["C:/Games/ITGmania/NoteSkins"]`. Skins are read directly, without running Lua:
metrics, element redirects and the simple `Def.Sprite` / `LoadActor` Lua files are
understood; anything the loader can't follow (Lua logic, missing parts) comes from
the skin's fallback skin, then StepMania's `common` / `default` if present, then
the bundled Cyber, and is listed as a warning under the preview. These files stay
yours: they are never bundled or exported with the game.

### Lights
Cabinet lights (marquee, bass) and pad lights (arrows, Start) follow the notes in
songs (lit `ahead_ms` before each note), the beat, menus (a marquee chase) and
presses. Configure outputs per machine in Settings > Lights (with a test pattern) or
in `settings.toml`:
```toml
[machine.windows.lights]
enabled = true
ahead_ms = 50

[[machine.windows.lights.drivers]]
kind = "sextet_serial"          # StepMania SextetStream to a LitBoard / Arduino
port = "COM3"
baud = 115200

[[machine.windows.lights.drivers]]
kind = "sextet_file"            # or a file / named pipe, like StepMania's
path = '\\.\pipe\StepMania-Lights-SextetStream'

[[machine.windows.lights.drivers]]
kind = "wled"                   # WLED UDP realtime (drgb or warls)
host = "192.168.1.50"
leds = 60
map = [ { light = "p1_left", start = 0, count = 15 },
        { light = "marquee_ul", start = 15, count = 15, color = "#FF0000" } ]

[[machine.windows.lights.drivers]]
kind = "e131"                   # E1.31 / sACN; no host = multicast
universe = 1
leds = 170
```
Light names: `marquee_ul/ur/ll/lr`, `bass_l/r`, `p1_left/down/up/right/start` .. `p4_*`.
Without a `map`, the marquee, bass and pads 1-2's arrows share the strip evenly. LED
colours are the player colours (pads), the theme accent (marquee) and accent 2 (bass).
MCP: `lights_status`, `lights_test`.

Song background: "Videos or visualizer" (default) plays the song's video, else the
visualizer; "Videos or images" plays the video, else shows the background
image (the visualizer when it has neither); "Visualizer only" never plays video. The
video is the first `#BGCHANGES` entry naming a video file in the song folder (from its
beat, at its rate), else a `#BACKGROUND` video, else the first video file in the
folder (mp4, avi, mpg, mkv, webm, mov, wmv, flv, ogv...). It is decoded by FFmpeg
(found like the pack optimizer finds it) to 1280x720 at 30 fps, darkened like the
images, kept in sync with the music (late frames are dropped, early ones held) and
looped if shorter than the song. Low quality tier never plays video; without FFmpeg,
or for a video that won't decode, the fallback is shown (logged once).

Visualizer: on the High tier StepStream uses projectM (MilkDrop presets) when it is
installed, else its built-in lines. projectM is optional and LGPL, so it is a
separate download: put `projectM-4.dll` next to `stepcraft.exe`
(Linux: `libprojectM-4.so` next to the binary, or set `STEPCRAFT_PROJECTM`), and
`.milk` presets (e.g. projectM's "Cream of the Crop" pack) in
`<config>/Visualizer/`. A `curated.txt` there picks which presets play; without
one the lighter half is used. Lessons have their own handpicked list; a `lessons.txt`
there replaces it. Settings > Display: Visualizer, Visualizer presets
(curated / all), Shuffle presets, Preset length. Both the visualizer and song
backgrounds are darkened by a tone map driven by the preset's background
brightness. Details: docs/SPEC.md "Backgrounds and visualizer".

Song art: banners, backgrounds and jackets load PNG, JPEG, WebP (lossy and
lossless), GIF (first frame) and BMP; `*banner*` / `*bn*` images are picked up when
a simfile names none. In songs the background is darkened by a tone map driven by
the preset's background brightness (new presets default to 50%).

Audio: OGG Vorbis/Opus, MP3, MP1/MP2, FLAC, WAV, AIFF, CAF, M4A (AAC/ALAC) and
WebM/MKV. Opus uses libopus, built from source (needs CMake, like SDL3); it is the default
`opus` feature, so `--no-default-features --features bundled` builds without it.

## Layout
- `crates/` Rust workspace (chart, gameplay, config, input, audio, render, mcp, lights, game)
- `brand/` the StepStream logo: `StepStream-logo.designcraft` (DesignCraft source) and
  its export `out/StepStream-logo.png`, which the game loads at runtime (found like the
  fonts: next to the executable in `images/` or `brand/out/`, else the repo) for the
  launcher header and the small logo on the wheel, Settings, Results and pause
  screens, drawn from Lanczos mip levels so it stays crisp at any size. The app icon
  and favicon are in `out/icons/` (see "Branding" in docs/SPEC.md): `build.rs` embeds
  `StepStream.ico` in `stepcraft.exe` (needs `windres` from mingw-w64, or `rc.exe`
  from the Windows SDK for MSVC; without one the exe just has no icon), and the
  window and Linux shortcut icons use `StepStream-icon-1024.png`. A packaged build
  ships `brand/out` as `images/` (with `images/icons/`) next to the executable. `stepstream_brand.py` makes front-end
  (CoinOps) launcher logos from it (`stepcraft coinops` draws the same layout). Bauhaus 93 and Freestyle Script are Microsoft
  fonts and are never committed.
  The UI font is Inter (`brand/fonts/Inter-*.otf`, Regular to Black, Latin / Greek /
  Cyrillic subsets, SIL OFL 1.1, `OFL-Inter.txt`); speeds and big numbers use Titan
  One (OFL), standing in for Bauhaus 93. The player and profile pickers use Barlow Condensed
  ExtraBold Italic (`BarlowCondensed-*.ttf`, Latin subsets, SIL OFL 1.1, `OFL-Barlow.txt`).
