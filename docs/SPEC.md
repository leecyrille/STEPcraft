# StepStream spec (v1)

Source of truth: the "Dance game engine: architecture and spec" doc
(https://claude.ai/artifact/A9ED1UaJRnQ3ATht6fnCcy) and the controls report
(https://claude.ai/artifact/CheZ39QKAdgWiHvTyXtjby). This file is the copy that
lives with the code. MIT licensed. Never copy GPL code (DeadSync is GPL-3).
StepMania 5 is MIT, so borrowing its code is fine with attribution. ITGmania was MIT
too but is GPLv3 (or later) since 2024-09-20: only code from before that date may be
borrowed (with attribution), nothing newer. Bundled art needs an attribution-only
licence (MIT, BSD, CC-BY, CC0); no stated licence means all rights reserved.

## Goals
A clean, arcade-friendly 4-panel dance game that boots straight into a song wheel
with preset speed mods and finds songs at your level fast. It must play on a dance
pad and arcade sticks/gamepads at the same time without fighting over players.
Targets: low-end Windows PC at 1080p 60 fps (first), then Linux / Raspberry Pi 4,
then Android / Fire TV at 720p (static backgrounds only is fine there).

Must have (v1, Windows):
- Boot to the solo song wheel with no title or options screens. Each launcher
  (`stepcraft --profile <name>`) carries its own preset: C450, 1X (nominal 4, range 3-5), C150.
- Difficulty-range wheel with min / nominal / max (below).
- Stable input (below).
- Speed mods: xN (0.25 steps), CN constant speed (ignores BPM changes) and MN max
  speed (an xN picked per song so its fastest BPM scrolls at N).
- StepMania-style judging with Marvelous, life bar, "When you fail" options.
- Play modes: SOLO, DOUBLES, 2P, 3P, 4P, 2P DOUBLE (see "Play modes").
- Pause/exit rules (below). Background brightness setting.
- Modifiers (StepMania 5's set, see "Modifiers"), saved per preset.
- Online leaderboards, and scores and settings on every PC (optional; docs/ONLINE.md).
Not doing: song editor, Roku.

## Stack
Rust workspace. wgpu (DX12/Vulkan/GL ES) rendering, SDL3 window + input
(plus raw HID path for VID/PID locking), cpal audio, symphonia decode, .sm/.ssc
parser, TOML config with JSON schema, MCP server, Tauri launcher GUI (later).
Platform code sits behind small traits (input, audio, window).
Timing: notes are positioned from the audio clock, not frame time; input events
are timestamped at poll time. Global offset and visual offset are separate.
Quality tiers: High (1080p, animated visualizer, projectM where installed, video
backgrounds and effects), Low (720p, still backgrounds; never plays video). New
settings start at Low with a 1280x720 resolution on Android and on a Raspberry Pi 3 or
older (by the board's name in `/proc/device-tree/model`), at High with 1280x720 on a Raspberry
Pi 4, and at High with 1920x1080 elsewhere; saved settings are never changed.

## Crates
| crate | role |
|---|---|
| stepcraft-chart | .sm/.ssc parsing, timing data (BPMs, stops, delays, offset), notes, meters |
| stepcraft-gameplay | judging, scoring, life bar, speed mods → note positions, song wheel range/groups logic |
| stepcraft-config | TOML config model + single config API (get/set by path, schema), launchers/presets, bindings data, `.stepcraft` export/import |
| stepcraft-input | device registry, binding resolution, debounce, menu/game actions, hold detection; SDL3 + raw HID backends |
| stepcraft-audio | cpal output, symphonia decode, audio-device song clock, preview playback |
| stepcraft-music | the training mode's music: note data, synths, and a live player that mixes it in layers |
| stepcraft-render | wgpu renderer: notefield, wheel, text, logo; batched sprites |
| stepcraft-mcp | MCP server (stdio, optional localhost HTTP) over the config API |
| stepcraft-sync | song timing check: finds steps that are early or late against the audio, corrections, results file |
| stepcraft-online | the online rankings' rules: judges a play from its presses, in the game and (as WebAssembly) on the server |
| stepcraft-lights | cabinet / pad lights: one light state, SextetStream (file, pipe, serial), WLED UDP, E1.31 / sACN and Pacto Game Signals outputs |
| stepcraft | the game binary: screens/flow, wiring |

## Input
Every device has a stable key; bindings attach to that key, never a joystick index.
- DirectInput / raw HID (pads, encoders): VID + PID (+ serial or port path when two identical devices).
- DirectInput gamepads (anything SDL recognises as a gamepad that isn't reached
  through Windows' XInput: DInput pads, PlayStation pads, 8BitDo in Switch / DInput
  mode): VID + PID like any DirectInput device, never plug-in order. They report
  standard gamepad buttons; until a binding names their VID/PID they play as the
  gamepad of the player they are assigned (below), and once bound only their own
  bindings apply.
- XInput: bound by slot 0-3, where the slot is the player the controller is assigned
  (slot 0 = P1's gamepad bindings), not the Windows user index.
- Which player a controller plays as (Lee, Dec 20; `DeviceRegistry::assign_players`):
  - Dance pads (the known-pad table, or a device set to "dance pad") claim P1, P2, ...
    in order. HID pads are still placed by their bindings; they are counted here.
  - PactoTech encoders keep their XInput order and share players with pads: a 1000T is
    P1, a 2000T / 2000H is P1-P2, a 4000T / 4000H is P1-P4, whatever pads are in. They
    enumerate as Xbox 360 controllers (045E:028E); the USB product name ("PactoTech-
    2000T ...", read from the HID path on Windows when SDL shows a generic name) tells
    them apart.
  - Other gamepads (XInput and DirectInput) take the first player no pad, encoder or
    pinned device holds, in system order: one pad on P1 puts the first gamepad on P2.
    With every player taken they share in order.
  - Overrides: `settings.input.devices` (Settings > Controllers & mice, MCP
    `settings_set`) matches VID/PID plus, for XInput, part of the name, and sets the
    role (auto / pad / encoder / gamepad) or pins a player (an encoder's first
    controller; the rest follow). A controller that moves releases what it held.
  An XInput controller that also appears as DirectInput is filtered from the DInput list
  (a known dance pad, e.g. the L-TEK, is never filtered this way).
- XInput controllers are matched by slot and ignore DirectInput dance pads and keyboard
  mappings, and the other way round. Plugging in XInput controllers or arcade encoders
  never displaces a dance pad mapped by DirectInput (VID/PID) or keyboard. Don't put
  dance pads in XInput mode. This note is shown in Settings > Controls, in the
  `DeviceKey` schema and on top of `bindings.toml`; `crates/stepcraft-input/tests/
  xinput_isolation.rs` tests it. Devices of this kind are called "XInput" in the UI.
- Keyboard: key code, fixed, saved per player.
Rules: each action (Left, Down, Up, Right, Start, Back) holds an unlimited list of
bindings, stored per mapping slot P1-P4. SOLO: any bound device drives P1. Other
modes: see "Play modes" (doubles uses two mapping slots per player).
Menu and game mappings are separate; an unmapped menu action falls back to the game
mapping; by default both are the same.
Defaults: gamepads D-pad plus X=Left, A=Down, B=Right, Y=Up, Start=Start (Menu),
Back=Back (View). P1 keyboard: arrows and WASD, Enter=Start, Esc=Back.
XInput wheel extras: LB previous group, RB next group, LT / RT range down / up,
R3 = Random, L3 = show all. Keyboard: Tab = show all, F = favorite, `/` = search, PageDown / PageUp = range
down / up. (Menu actions RangeDown / RangeUp; tables saved before they existed move
LT / RT off group change on load.)
Debounce on release only (~20 ms) so presses add zero latency.
Raw HID (Windows, `settings.input.raw_hid`, off by default; Settings > Controls and
MCP `settings_set`; applies at once): a Raw Input reader (`WM_INPUT`,
`RIDEV_INPUTSINK`, HID usage page 1 joystick / gamepad, buttons from `HidP_GetUsages`,
timestamped at receipt) runs inside the SDL backend and shares its device list. It is
for pads SDL doesn't list or can't tell apart. Ownership, so no device is ever
reported twice: SDL keeps XInput controllers (and their `IG_` HID faces, which raw HID
also suppresses) and every gamepad SDL maps (they report standard gamepad buttons);
raw HID takes every other HID joystick / gamepad (known dance pads, unmapped
joysticks and encoders, devices SDL doesn't list). Buttons are numbered by HID usage
either way, so bindings carry over. The two match a device by its normalized
interface path (`HID#VID_03EB&PID_8041#7&2A3B4C5D&0&0000`), or by VID/PID when SDL has
no HID path; the rule is re-checked every frame, so plug order doesn't matter. A raw
HID key's instance is that path: two identical pads keep their bindings by USB port.
(Crate feature `rawhid`, on by default in the game; `stepcraft-input-probe --raw-hid`
shows it.)
L-TEK EX PRO 2 built-in profile: "L-TEK Dance Pad PRO", VID 03EB PID 8041, HID
buttons Left=1 Right=2 Up=3 Down=4 Back=11 Start=12 (Start and Down chatter ~1 ms).

## Play modes
| Mode | Charts | Who plays | Mapping |
|---|---|---|---|
| SOLO | dance-single | 1 player | any bound device of any player drives P1 |
| DOUBLES | dance-double (8 panels) | 1 player | P1 mapping = left pad, P2 mapping = right pad |
| 2P / 3P / 4P | dance-single | 2-4 players | each player's own mapping |
| 2P DOUBLE | dance-double | 2 players | player 1 = P1+P2 mappings, player 2 = P3+P4 mappings |
Presets carry no mode: the launcher asks for the mode first, then for the players' profiles
(see "Launcher screens"), and
`launcher.hidden_modes` hides modes nobody here uses. Old preset files that still
have a `mode`/`play_mode` key load fine; the key is ignored.
In multiplayer the players then pick their profiles at the same time (see "Launcher
screens").

## Song wheel
Difficulty range: each preset sets MIN, NOMINAL and MAX levels (MIN <= NOMINAL <= MAX).
A chart's level here is StepStream's rating, else the pack's meter where it can't be rated
(`ChartSummary::pick_x10`, the one place to change it back; since Dec 24, after Lee made
the calculated rating the main number everywhere). It is in the range when it is to the
nearest whole level, so MAX 5 shows up to 5.4.
NOMINAL need not be centred: e.g. min 5, nominal 9, max 11 means "I like 9s, will
drop to 5 if that's all a song has, and never show me 12+".
Songs with no chart in MIN..MAX are hidden. Chart pick: smallest |level - NOMINAL|,
tie → lower level. RangeUp (PageUp, XInput RT) shifts all three up by 1, RangeDown
(PageDown, XInput LT) shifts them down (clamped at 1). (The old double-tap gesture
is gone now that Up/Down change difficulty. Pads change the range in the Start menu, see
below.)
Re-filters instantly and tries to stay on the same song.
Display: big NOMINAL with small MIN and MAX either side, e.g. `5  9  11`.
Launcher PactoTech note (Lee, Dec 20): the right end of the launcher's footer shows
"Brought to you by" and the PactoTech logo (`brand/out/pactotech-logo.png`, a trademark
used with permission, not MIT). The README carries a line about its hardware under the
tagline.
Defaults: C450 = 7/9/11, 1X = 3/4/5, plus Guest, which comes with the game ("Guest" under
Launchers).
Groups in order: ALL, FAVORITES, MOST PLAYED (top N, default 30), RECENTLY PLAYED
(last N, default 30), user collections, then every song pack (folder) A-Z. The N lists
count only songs inside MIN..MAX.
Pack volumes (Lee, Dec 20: "put all outfox serenity songs together"): packs whose
names differ only by a trailing Volume/Vol./Season/Part/Pt number ("OutFox Serenity
Volume 1", "... Volume 2.5", "Club Fantastic Season 2") share one group named after the
series; plain numbers and years ("Summer Contest 2019") stay separate. Settings > Songs
"Pack volumes" (`library.merge_pack_volumes`, default on) turns it off. A series uses
the first volume's banner, else one in the folder that holds the volumes.
Subgroups (Lee, Dec 20): a folder in a song root whose subfolders are packs
(`<root>/<Group>/<Pack>/<Song>/`, no songs directly inside; one level deep) is a group
with subgroups. Its packs keep their names and song ids (`Pack/Song`), so moving packs
into such a folder keeps scores and favourites. On the group list it is one row (art: a
banner in the folder, else a collage of songs from its first packs) sorted A-Z among
the packs; opening it shows its own list: "ALL <Group>" (every song in it), the
Nonstop modes limited to it, then its packs. A "Name - " prefix every pack in it
shares is dropped from their names ("ZIv - Summer Contest 2019" shows as "Summer
Contest 2019"). Back there goes up to the top level; Back on a song list of a subgroup
or of the group's ALL returns inside the group. LB/RB in a song list step through every
group, folders and their packs included.
Group list (Lee, Dec 20: folder rows): a fresh session opens on a list of group rows
drawn like song rows: ALL, then TRAINING (top level only; see Training mode), then the Nonstop modes CRUISE, REDLINE and INTERVALS
(opening one starts a run, see Nonstop below), then the other groups above that have songs in
range. Left/Right (also Up/Down, LB/RB, mouse scroll) move, Start or a click opens a
group, Back on a song list returns to the groups, Back on the groups goes to the
launcher. After a song the wheel reopens in the same group (ALL if an Up Next pick
isn't in it). LB/RB and the tabs still switch groups inside the song list.
Group art (Lee, Dec 20: "showing logos when they are not there looks lame"): each
group row has art in the banner box, also shown large in the left panel. A pack shows
its own banner, found StepMania style in the pack folder (an image named "banner" or
"bn", else banner-shaped, else any image), or an image beside the folder named after
the pack. A pack with none shows a collage of up to four of its songs' banners (real
banners first, then backgrounds), and a pack with no art at all a drawn card with its
name. ALL, the Nonstop modes, Favorites, Most/Recently Played and collections get drawn
StepStream cards (ALL: the logo; Nonstop: the mode's pattern as bars; others an icon
and name). No folder icons.
Start menu (Lee, Dec 24: "possible to do everything with the dance pad controls (arrows +
back + start, that is it)"): holding Start 0.5 s on a song list or the group list opens a
menu; Up/Down choose, Start does it and closes, Back closes. Rows: Add to / Remove from
favorites, Modifiers, Practice a section (these three only on a song; see "Practice a
section"), Show all songs / only songs in my range,
Difficulty range (Left/Right shift it by one, the list follows), Search, Random song (not
on the group list), Player profiles (see "Player profile screen"), Online leaderboards (only with a server, see
docs/ONLINE.md). Filter and range are left out while searching and in the traditional
menu. Each row names its keyboard and XInput shortcut from the live bindings. A "KEEP
HOLDING FOR THE MENU" bar shows after 0.2 s; a shorter press still plays (Start acts on
release). Player 1 only in multiplayer. Mouse: click the HOLD START hint, then a row.
Code: `screens/wheel/menu.rs`.
Footer hints name only the pad controls (arrows, START, START ×2, HOLD START, BACK) and
follow what is selected or open; shortcuts are listed in the Start menu instead.
Favorites: one meaning per control everywhere. The wheel's Start menu, the `favorite`
action (keyboard F, rebindable) on the wheel and Results, and Results' FAVORITE tile. Tab, L3
and Left+Right only mean "show all" on the wheel, and never favorite anything.
Wheel controls are the same on pads, keyboard and XInput: Left/Right change song
(holding repeats), Up/Down change that player's difficulty (Up = easier, Down =
harder, stepping through the song's charts by meter), Up+Down together jumps to the
next group, Left+Right together toggles "show all" (the first press's step is undone
in both chords). Each group starts with a Random entry. Above it (above the suggested
songs, the very top of the list) sit three Nonstop rows, CRUISE, REDLINE and
INTERVALS, that start a Nonstop run playing only that group's songs (Lee, Dec 20:
"continuous mode within the groups"); not shown while searching.
Song cache built once and saved to disk so the wheel opens instantly.

### Suggested songs
Lee (Dec 20): above RANDOM at the top of every song list sit four suggested songs,
picked like Results' Up Next (`screens/upnext.rs`): Comfy, Solid, Solid and Spicy for
the most advanced player (by learned skill), each player on their own closest chart, never a song played
this session, shuffled per wheel visit. The wheel still opens on the first song, so the
suggestions show just above it; Left (up the list) reaches them. Each row carries a
"SUGGESTED · SOLID" tag in the fit's colour, and Start plays it with every player's
picked chart. They refresh when the group, library, players or range change, are hidden while
searching, never come up for RANDOM, don't count in the song totals, and are left out
of the traditional menu, libraries under 8 songs and groups under 5.

Lee (Dec 26): inside a song pack they come from that pack. The same goes for every group
(Favorites, a collection, a folder of packs); ALL picks from the whole library. A pack with too
few songs near the player's level lists fewer than four, never songs from elsewhere.

### Search
Lee (Dec 20): the wheel can search. Keyboard `/` (the `search` action, rebindable in
Settings > Controls), or a click on the SEARCH button left of the filter pill, opens a
search box in place of the group tabs, from the song list or the group list. Typing
lists every song of the play mode whose title, artist or pack contains all the typed
words (case and common accents ignored), in title order, whatever the group or the
range filter (out-of-range songs show their nearest chart); the filter pill reads
"FOUND n songs". While typing, Left/Right change song and Up/Down the difficulty;
Enter keeps the list and gives the keys back (Start then plays, `/` types again);
Esc, the box's ESC cap, or Back ends the search and the wheel returns to its group.
From the Start menu, Search also opens an on-screen keyboard (A-Z, 0-9, SPACE, DEL, CLEAR,
DONE): arrows move and wrap, Start types, DONE keeps the list, Back ends the search. It
goes away when someone types on a real keyboard.

## Gameplay
Judgments: Marvelous, Perfect, Great, Good, Boo, Miss; OK/NG for holds and rolls.
Step timing (Lee, Dec 26: "let's go with ITG", "add a profile for ITG, DDR, and stepmania
in options"): `settings.gameplay.timing`, Settings > Game & menus > Step timing. In ms either
way:

| Timing | Marvelous | Perfect | Great | Good | Boo | Hold | Roll | Mine |
|---|---|---|---|---|---|---|---|---|
| `itg` (default) | 23 | 44.5 | 103.5 | 136.5 | 181.5 | 321.5 | 351.5 | 71.5 |
| `ddr` | 16.7 | 33.3 | 91.7 | 141.7 | 225 | 251.5 | 501.5 | 91.5 |
| `stepmania` (all there was until then) | 24 | 46.5 | 91.5 | 136.5 | 181.5 | 251.5 | 501.5 | 91.5 |

The ITG and StepMania rows include the 1.5 ms both games add to every window. Konami publishes
no numbers: DDR's are players' (1, 2, 5.5, 8.5 and 13.5 frames), its hold, roll and mine
windows StepMania's for want of any. `gameplay.judge_windows.*_ms` still overrides single
windows. Only the timing changes: names, points, grades and the life bar are the same under all
three. Training always uses ITG's, which its lessons' pass marks go by.
- **Bests per timing**: every play is saved under all three, the other two worked out from its
  steps' offsets (`rescore.rs`; misses, holds, rolls and mines count as they went), so
  switching the timing switches the bests and records everywhere. StepMania's stay in
  `profile.toml`, ITG's and DDR's are in `timing-scores.json`. At the first start that file is
  made from the play log, for charts that have a best; bests the log lacks are estimated.
  `profile.toml` isn't changed by it, and the file can be deleted.
- **Skill doesn't depend on the timing**: it is always measured by StepMania's windows, as
  every play before was (`moments::RULER`), so switching never moves a skill. Expected scores
  are turned into the timing in use when shown (`skill::under`; an estimate, off by 0.3 points
  for ITG and 0.8 for DDR on 39 of Lee's plays).
- On those 39 plays ITG scores are 0.5 points lower on average (from +0.9 to -1.4: the wider
  Great gives less than the slightly tighter Marvelous and Perfect take), DDR ones 8 lower.

Life bar StepMania-style. "When you fail" (`fail` on each preset, also on the Modifiers
screen; Lee, Dec 20):
- **Drop level** (default): the first time life empties, a big FAILED band ("LEVEL 9 → 3 ·
  KEEP GOING") and the player switches mid-song to the next easier chart of the same
  style (same mods), notes from 0.75 s on; life refills to 50% and the score carries on
  (its total becomes what was judged plus the rest of the new chart). Once per song: a
  second empty bar plays on. No drop in the last 20% of the song or when there is no
  easier chart, just a "FAILED · NEAR THE END · KEEP GOING" pill. It still counts as a
  fail on the chart picked: results tag "FAILED LV 9 · FINISHED ON 3", the score and play
  log go to the original chart (play log v2 adds `dropped_to`).
- **Slow down 20%** (Lee, Dec 25: "drop 20% when you are doing bad"): an empty life bar
  refills to 50% and the song slows by 20% of its normal speed, pitch kept, with a
  "SLOWING DOWN" band; again each time life empties (100, 80, 60, 50%). At 50% an empty bar
  is a fail and plays on. Slowing is not a fail; the song is scored at its average speed (see
  "Song speed"). There is one song for everyone, so with 2-4 players it slows
  for all of them.
- **At end of song**: play on at zero life; the result is a fail.
- **Immediately**: the song stops (the arcade rule).
- **Off**: never fail; life can empty but the result is a pass.
Old presets with `fail = true` read as Drop level, `fail = false` as At end of song.

Low-life warning (Lee, Dec 20; Dec 24: "stronger red and bright red", it read as only
brighter): below 30% life the visualizer (and its line stand-in) turns bright red,
smoothly down to 0%, easing back as life recovers. The tone map turns every colour into
a shade of red as bright as its strongest channel, so blue and green presets go as red as
the rest. Red comes in first (about 60% at 20% life, 90% at 15%), the extra exposure
later, and a red wash is added so dark presets show it too.
It follows the lowest player who hasn't already failed and played on.
Combo break drain (Lee, Dec 20, "not red"): when any player loses a combo over 20, the
visualizer drains for 0.5 s: colour drops out (saturation down to 10%), it dims by up
to 45% and the picture punches in and wobbles back (6 Hz), then snaps back. Strength
grows with the lost combo (0.4 at 21, full at 200). No red, so it never reads as the
low-life warning.
Combo milestones (Lee, Dec 20: 50, 100, then every 100; "gold for a moment"; vary 50 vs
100; Dec 23: "more prominent, I could not notice them for 100 combo"): 50 is a 0.8 s gold
shimmer (warm tint plus a gold wash, brighter, no zoom). 100 is a full 1.2 s gold flash
with a zoom-in pulse and a switch to the next visualizer preset. Each hundred after is the
same, a little brighter and longer, topping out at 500 (1.8 s). The visualizer's bursts are
held back while the low-life warning is on.
The player's own field celebrates too, where they are looking (0.9 s at 50, 1.5 s from
100): the combo number jumps to 1.7x in gold, light runs down both sides of the lanes, and
rings and sparks (more from 100) burst out past them. Blind hides it. The lanes themselves
go nearly black (94%) for as long as the gold lasts, for every player, so the flash is
bright everywhere except behind the arrows (Lee, Dec 24: "too intense").
Full combo (Lee, Dec 26: a real on-screen payoff): when a player's last step, hold or mine
is behind them, not failed, with every step Great or better and no hold dropped (the same
rule as the lights' `full_combo` event), FULL COMBO lands where their judgment was, in white with
gold light, over the combo's number in gold. MARVELOUS or PERFECT stands above it when every
step was at least that. Around the field it is the biggest milestone effect (2.2 s, gold on
the visualizer too, lanes 94% black for everyone, as others may still be playing), with no
new visualizer preset. The words stay 2.8 s and Results waits for them, so a song that ends
on its last step ends up to 1 s later. Each player gets it on their own last step. Blind
doesn't hide it: the steps are over. Code: `screens/gameplay/full_combo.rs`.
Combo break on the field (Lee, Dec 23: "a small effect for breaking a combo"): losing a
combo of 10 or more makes its digits turn grey, tumble apart and fall away over 0.7 s, and
the lanes dim for 0.35 s.

| Input | Song wheel | During a song | Paused |
|---|---|---|---|
| Tap Start | Play song | Pause | Unpause (after a 3 s rewind) |
| Hold Start 0.5 s | Open the Start menu | - | - |
| Hold Start 2 s | - | Exit to wheel | Exit to wheel |
| Tap Back (Esc) | Back to the launcher (nothing when started with `--profile`, i.e. no launcher shown) | - | Exit to wheel |
| Hold Back (Esc) 1 s | Quit game (also on the launcher) | - | - |
| Hold Back (Esc) 2 s | - | Exit to wheel | - |
| Back + Start | Quit game | Quit game | Quit game |

#### Pause card
"Tap START to resume" and "Hold START to exit song" with a fill bar, and four choices: the
difficulty (Lee, Dec 24: "Make pause have option to change difficulty mid song"), the song
speed, "When you fail" (Lee, Dec 25) and FAST / SLOW (Lee, Dec 26). Code: `screens/gameplay/pause.rs`.
- Down moves onto the rows and down them, Up back up and off them, Left/Right change the
  row. Down comes first so that stepping off a pad can't change anything. One player has the
  rows stacked; with 2-4 each player has a line (level, fail) and a place on the FAST / SLOW
  line, and all share the speed row, where
  P chips show who is on it (as on the Modifiers screen).
- Level: difficulty, StepStream rating (at the song speed), pack level; any level the song has
  in this style. No row when the song has one level, or for a player whose song is over
  (fail "Immediately").
- Song speed: 5% steps, with the original and new BPM. It stays for the next songs, like the
  Modifiers row (see "Song speed"). While someone is on this row the song's busiest part
  loops beside the card (see "Busiest part preview"). The new version is made once a speed stays put for
  0.35 s; if Start comes before it is ready, the song resumes by itself when it is.
- When you fail and FAST / SLOW: saved to the player's preset, as from the Modifiers screen.
- Nothing changes until Start resumes the song. Then the new chart's arrows (same mods) come
  from the pause on (the rewind gives time to read them); score, combo and life carry on.
- Before a player's first step it is as if the new chart had been picked on the wheel:
  scores, skill, BEST and Try Again all go to it.
- After that the score is a mix of two charts, so it is not saved: no best or record (nor
  what a Nonstop run learns, except how tiring it was). The skill still learns from the
  moments played (Lee, Dec 25; see "Profiles and the learned skill"). The card says so before
  resuming (with 2-4 players naming whose score it is), BEST and the + / − beside the pace go away, the field shows a "LEVEL 9 → 5 · NOT SAVED" pill and Results "NOT SAVED · LV
  9 → 5". Steps today and the play log count as always; the log's `level_changes` has the
  song time, chart index and meter of each change.
- "Drop level" still works afterwards, from the new level, if it hasn't been used.
- Practice this part, the last row: Start on it leaves the song to practice the part it was
  paused in (see "Practice a section"). The song counts as left early. Not in Nonstop.
- Not on the "nobody stepping" card, where any arrow resumes.

#### Coming back from a pause
Lee, Dec 25: "after resuming from a pause, give 3 seconds to get in position before resuming,
rewind and show the previous steps, with some grey and a message". Every resume (Start, the
"nobody stepping" card, a changed speed that had to be made first) does this. Code:
`screens/gameplay/rewind.rs`, `Judge::rewind`.
- The song goes back 3 real seconds (into silence near its start) and plays up to the pause.
  Each field says GET IN POSITION, counts 3 2 1 and says GREY STEPS DON'T COUNT, where the
  judgment and combo go. The background turns grey; its colours are back at the pause.
- Steps judged before the pause go by grey and see-through, hit ones too, and vanish at the
  receptors. They are never judged again: score, combo, life and the play log stay as they were.
- Steps in colour count. Those are the ones after the pause, and any whose timing window was
  still open at the pause: they are judged as always, so an early step on the first arrow
  counts. A mine that had gone by can't go off.
- A hold or roll under way at the pause comes by in colour. It doesn't drain until the song is
  back at the pause; from there it needs a foot on it as always. Where the feet are is followed
  while paused too.
- Pausing during the rewind keeps the first pause as the place to get back to: resuming again
  goes back 3 s from there, never further.
- With a new level the new chart's steps from before the pause are the grey ones. With a new
  speed the rewind plays at the new speed and still takes 3 s. "Drop level" and "Slow down" wait
  until the rewind is over.
- A background video holds its picture until the song has caught up with it.

#### Presses that don't count
Lee, Dec 26: "If you are ignoring inputs, you should still show the arrows pulse when you hit, and
it should show the timing, but just grey out with a message. Same for the pause resume". A press
must never look lost. Code: `screens/uncounted.rs` (shared), `Player::show_uncounted`, and `Run::hit`
for training.
- When: before the first step of a song or practice pass, on the way back to a pause, and in
  training while there is nothing to hit (the lead-in, talk, steps only shown). Pressing one more
  arrow among the steps is not answered this way.
- The arrow flashes and explodes without its colours, and the judgment word shows in grey with
  NOT COUNTED YET over it, FAST / SLOW too if it is on. During the rewind and in practice the word
  stands below the message there; the rewind's own GREY STEPS DON'T COUNT says the rest.
- Timed by the nearest grey (or only shown) step on that arrow; with no steps around, by the
  music's beat. Before the music begins, or too far from either, there is no word, only the flash
  and the message. Hide Blind hides the words, as always.
- While a song loads the arrows glow on a press; there is nothing to time it by yet.
- Only drawn. Score, life, combo, skill, the training log's results and the play log's `events`
  know nothing of it. The replay's raw `presses` have them, as they always had.
- The offset tester lights its frame on every tap and says why one doesn't count.

Nobody stepping (Lee, Dec 24): once steps have gone by missed for 10 s with no arrow
pressed by any player, the song pauses by itself. That card says "Hold BACK to exit song"
and "Press any other button to continue": there Back must be held (2 s, as mid-song), and
any other button resumes on the press. Only time with arrows counts (at most 2 s between
two missed steps), so a break in the chart never triggers it. Never in scripted runs.
Out of focus (Lee, Dec 24): when the game window loses the focus, a playing song pauses
and all sound is muted (a 30 ms fade). The sound comes back with the focus; the song stays
paused until someone taps Start, and can't be resumed from a pad while the window is still
out of focus. A song that starts meanwhile (Nonstop) starts paused. Menus carry on, muted.
A window that never had the focus isn't "out of focus", and scripted runs (autoplay,
recordings, injected input, timed screenshots or quit) ignore it.
Mid-song Back must be held (Lee, Dec 20; 2 s since Dec 24, was 3 s; `gameplay.hold_back_exit_ms`, and
`gameplay.hold_start_exit_ms` for Start) so a stray
press can't end a song; after a moment a "KEEP HOLDING TO EXIT SONG" bar fills.
The wheel shows a footer built from live bindings, e.g.
`Quit: Hold Esc  |  Pad/XInput: Back + Start` (Xbox names View + Menu).
A tap of Esc never quits, so backing out of a menu can't close the game by
accident; on the launcher a tap shows "Hold BACK to quit".

### In-game HUD
- One full-width progress bar flush with the top edge, the time left centred in it
  (`0:52`), whatever the player count.
- Each player's PACE % (the final % they are on course for: dance points so far over
  the points possible so far, so it starts at 100% and drops with each mistake; Lee,
  Dec 24, replacing the ITG-style % that grew from 0) floats big over their field: crisp white digits lit by a smooth neon halo in the
  player colour (a real blur of the letters, `ui::Neon`), no hard outline;
  `video.accuracy_position` = `above` (default) / `below` the arrows / `hidden`.
  - Beside it, smaller, the difference (`+1.25` lit green, `−4.25` lit red; Lee, Dec 24):
    pace minus this preset's BEST on the chart (the same one as YOUR BEST), or with no
    best yet, minus the result expected of the player's skill at the chart's CALCULATED
    level and music rate (as on Results). Shown from the first judged step; nothing when
    neither is known. After a "Drop level" it still compares with the chart picked.
- Judgment, combo and OK / NG: the same neon look (white letters lit in the judgment's
  colour), no plate, mid-field. The letters are blurred once, while the song loads.
- FAST / SLOW (Lee, Dec 26; code in `screens/gameplay/fastslow.rs`), off by default: a word
  halfway between the receptors and the judgment for every step hit, coming and going with
  the judgment. SLOW (late) is lit green and goes left, FAST (early) is lit red and goes
  right, further out the further off the beat: a lane out at the edge of Marvelous, and no
  further past it. Within 8 ms it says ON TIME in the middle (not PERFECT, which is the
  second-best judgment here). A jump goes by its latest step, as its judgment does.
  - Turned on per player: the FAST / SLOW row on the Modifiers screen or the pause card,
    saved to the preset (`fast_slow`), or for everyone in Settings > Display
    (`video.fast_slow`). A preset only keeps a choice that differs from Settings.
  - `video.fast_slow_size` (40-250%), `video.fast_slow_height` (0 = receptors, 50 = halfway,
    100 = judgment, up to 200) and `video.fast_slow_spread` (percent of a lane) size and
    move it, from Settings > Display or MCP, for all players.
  - With every column in reverse it is halfway from the combo down to the receptors. The
    FAILED band and Blind hide it.
- Life bars are vertical: on the outside edge of each field in 2P, on the left of each
  field in 3P / 4P (and 1P).
- 3P / 4P (and 2P doubles): a bottom bar per player: P tag in the player colour, small
  score, "preset · speed", the level block.
- Layouts without a panel (3P, 4P, doubles) have no BPM on screen, so off normal speed the
  progress bar says so once for everyone: "85% SPEED · 150 → 128 BPM".
- Notes about one player (FAILED, "FAILED LV 9 · NOW 5", "NOT SAVED") stay when the song's
  speed changes, which another player's "Slow down 20%" can cause; the "SONG SPEED 80%" pill
  is only for players with no such note.
- 2P: one shared table between the fields on a 62% black shade, P1's values on the left,
  P2's on the right, names in the middle (Lee, Dec 24: design "2P B, shared table"; code
  in `screens/gameplay/versus.rs`). Less than 1P on purpose, and no timing graphs.
  - Top: the song's logo, title (shrinks, then is cut), artist and BPM ("150 → 120" off
    normal speed); each player's P
    tag, preset name and speed.
  - STEPS: the count of each judgment, filled softly in from that player's edge as far as
    its share of their steps.
  - STATS: SKILL and EXPECTED (as in 1P; both rows go when neither player has a learned
    skill, as in traditional mode), BEST, MAX COMBO.
  - Under each player's arrows, one bar: P tag, name and speed, difficulty, CALCULATED,
    OFFICIAL, SCORE.
  - The life bars are 32 px wide, as in 1P.
- 1P: arrows on the left, with a thicker life bar (32 px); everything right of them is a
  panel on a 62% black shade (Lee, Dec 24: design "7B, one connected panel"; code in
  `screens/gameplay/panel.rs`). Calm on purpose: no glow but the timing verdict's.
  - Top: the song's logo, title (shrinks, then is cut), artist and BPM (as in 2P); difficulty name,
    CALCULATED and (dimmer) OFFICIAL. Below: preset name and speed, the timing verdict
    (average of all hits so far: `6 MS LATE`, `14 MS EARLY`, `ON TIME`; nothing before the
    first hit), and the player's SKILL (learned Overall) and EXPECTED (the % expected of it
    on the chart picked, at the music rate; neither in traditional mode).
  - STEPS: a row per judgment with count, name and %, filled softly in the judgment's
    colour as far as its share of the steps.
  - TIMING, LIFE and COMBO: one connected block on the same time scale (start to end of
    the song). Bars and lines sit on whole screen pixels, so they stay crisp at any size.
    - TIMING: a bar per slice of the song (6 px), up as far as its earliest step and down
      as far as its latest, coloured by timing window. The windows get 36 / 34 / 16 / 8 /
      6% of the height, whatever their milliseconds. The line in the player colour is the
      running average of the steps judged Great or better.
    - LIFE: coloured by how the last ~25 steps went (Marvelous 100%, Perfect 67%, Great
      33%, else 0): red to 60%, yellow at 75%, green from 90%.
    - COMBO: a bar per combo, as long as it lasted, brighter the longer, with its count
      inside where it fits.
    - Each missed row is a thin red line through TIMING and LIFE.
  - Bottom: YOUR BEST, STRICT SCORE (EX), MAX COMBO, HOLDS, SCORE.
  - OFFICIAL is the meter the song pack gives the chart. CALCULATED is StepStream's
    Overall rating, one decimal, at the music rate being played (`skill::at_rate`; — for
    a chart too short to rate). After a "Drop level" both are the easier chart's.
  - YOUR BEST: the saved best % for this preset and chart (— when none).
  - EX: ITG-style EX score: Marvelous 3.5, Perfect 2, Great 1, OK hold 1, hit mine
    -1 (stored doubled as 7 / 4 / 2 / 2 / -2), over the whole chart's possible.
  - Score: percent × 1,000,000 in steps of 10.
- `video.song_background`: `videos_or_visualizer` (default), `videos_or_images`
  (the visualizer only when the song has neither), `visualizer_only`. Videos play
  as described in "Backgrounds and visualizer"; "visualizer" is projectM where
  installed, else the built-in lines. On the Low tier there is no video or
  visualizer: `videos_or_visualizer` shows the image too, and `visualizer_only` the
  built-in lines.

## Song wheel look
Clean, sharp, flat layout in the spirit of the logo (hard edges, few or no gradients),
easy to skim. Each song row shows the song's banner/logo, fitted to the row height and
right-aligned; wide logos up to 3:1 fit as-is, wider ones scale down to a max width.
The row's background colour is the average colour of the left part of the logo, and
the title text uses a complementary colour picked for contrast (WCAG AA). Rows with
no logo use a neutral theme colour. Behind the wheel a dark projectM visualizer reacts
to the preview audio as you scroll (static image on Low tier).
Previews play whole songs: after a 0.2 s pause on a song, the first five minutes of
it are decoded on a worker; it starts at the simfile's `#SAMPLESTART`, plays to the end
and then loops the whole song from the top (songs longer than five minutes loop their
first five; a sample start past that decodes five minutes from there). So the music
comes in at once, the worker first decodes a 20 s clip from the start point (about a
tenth of a second) and plays it, then decodes the whole window (about a second, most of
it resampling) and splices it in at the same moment with a 10 ms crossfade, lining the
two up by matching the audio (seeking and decoding from the top can disagree by an
encoder delay, about 25 ms for MP3). Moving off the song stops the second decode.
Results' Up Next previews load the same way (after a 0.3 s rest).
Group list previews (Lee, Dec 24: "when scrolling the groups, play a song from in the group
at random"): each time the highlight lands on a group, a random song out of those it shows
(range and filter apply) previews the same way, and its background shows behind the list.
A Nonstop row plays one from the group its run would use (ALL at the top level). Coming
back to a group picks again, never the song just heard unless it is the only one. A filter
change keeps the song while it still fits.
Jukebox: with no input at all (pad, keyboard, mouse, spinner) for 5 minutes the wheel
jumps to a random song (as R3 Random does) and plays it once from the top, then the
next random song when it ends, each capped at 5 minutes. Any input stops the jukebox.
On the group list it stays on the highlighted group and plays random songs from it.
Neither the jukebox nor the group list picks a song with lyrics: see "Lyrics and menu music".
A "show all songs" toggle turns the range filter off and on (keyboard Tab, XInput L3,
Left+Right together on any device). Songs outside the range are dimmed.

### Fit faces
Every player's level chip on every row starts with a face saying how the chart fits
them: 🥱 Snooze, 😌 Comfy, 😀 Solid, 🥵 Spicy, 💀 Long Shot (Twemoji, CC BY 4.0,
`assets/fit`, built into the binary). The fit is the chart's level minus the player's
learned Overall skill (their nominal until they have played): Snooze below -3.5,
Comfy to -1.5, Solid to +0.5, Spicy to +2.5, Long Shot above. The chart's level is
StepStream's Overall rating (`ChartSummary::rating_x10`; on the ITG scale, fitted to
official ITG and DDR charts, and raised when a long section is much harder than the
rest of the song, see docs/RATING.md), else its pack meter. The chart
list on the left shows StepStream's rating (one decimal, bright), P1's face, then the pack
meter, smaller and dimmer (Lee, Dec 24). The chips on the rows do the same with 1-2
players; with 3-4 there is only room for StepStream's rating. A chart without a rating
shows its pack meter in the bright spot.
Ratings are made when a simfile is read and kept in `song-cache.json` with the rating
algorithm version; a new version re-reads every simfile in the background scan (the
wheel shows the old ratings meanwhile). Labels show whatever the filter; adaptive
profiles' range (round(Overall) - 1 to + 2) is about Solid + Spicy.

Between the header and the banner each player has a slim profile strip (Lee, Dec 20):
the profile name in the player colour (after the icon and the name of the side they play on, for
a profile with two sides and at most two players), SKILL (learned Overall), FITNESS (a dash for
keyboard profiles), TECHNICAL and the songs learned from (LEARNING n/5 while new);
players share the width, with shorter wording (F / T, no song count) as room runs
out. Not in traditional mode.

## Launcher screens
Lee, Dec 24: the play mode comes first, on a screen of its own, then the profiles; players
pick theirs at the same time. Code: `crates/stepcraft/src/screens/menu.rs` and `menu/`.
The look: slabs leaning 10 degrees in the player colours, turning darker near the bottom,
in Barlow Condensed ExtraBold Italic. The visualizer runs behind them and shows through
every slab that isn't chosen; the header and footer are nearly black. The four stock player
colours have hand-picked slab shades: white text on pink, dark text on cyan, lime and amber,
white text on the darker band below. Another colour is darkened until white text reads on it
(light ones get dark text).
Every profile has a colour of its own and keeps it when it is chosen (Lee, Dec 26: they were
all pink then). `Shade::profile` gives them out in list order: the four player colours,
purple, orange and blue, then again from the start, never the same for two neighbours.

**How many players?** One slab per player count (1-4) that has a visible mode; the chosen
one is wide. Left/Right pick it (wrapping). Up/Down pick between its modes: Solo / Doubles
for one player, One pad each / Two pads each (2P DOUBLE) for two. Start continues. It opens
on `launcher.default_mode`, or where the player left it. With one visible mode the screen is
left out.

**Two entries for two sides** (Lee, Dec 26: switching was "very confusing", and picked this): a
profile with a dance pad side and a keyboard side (see "Two sides") is in the player list twice,
side by side, the dance pad first, each with its own speed, levels, skill and colour. Picking one
picks the side. The first time, two players don't start on the two entries of one person. Delete
deletes both entries and says so. `Launcher::entries`.

**What an entry plays on** (Lee, Dec 26): small icons: a dance pad, or a keyboard and a game
controller side by side, since controllers count as keyboard play. Guest shows all three, as anybody
can walk up to it on any of them. With one player they sit on top of a closed slab and move
beside the tags as the slab opens; with two they are beside the tags and in the list's rows
(the P1..P4 mark of a locked-in profile takes their place); with three and four they are
beside the speed, and beside the names above and below of profiles with two entries. With one or
two players the tag of such a profile says Dance pad or Keyboard too. The profile screen's
DANCE PAD / KEYBOARD boxes have the same icons.

**Who's playing?, one player** (SOLO and DOUBLES): a row of slabs, one per profile, easiest
on the left, that Left/Right turn (wrapping; LB / RB jump to the easiest / hardest). The
chosen one is open in the middle: name, tag, speed, levels with the usual one in yellow,
and FITNESS and TECHNICAL as bars of 20 going up. The others show their
name, speed and levels. As the row turns, the profile's name turns with it: from running up
its closed slab to lying across the open one, growing on the way, in one movement of about
a quarter of a second (and back when the choice moves on). The second word of a name on two
lines drops under the first as it goes. It follows the row, so quick presses never wait for
it. Start plays. Down (or a click on the bars) opens the chosen
profile in detail. A mouse click on a slab turns the row to it.

**Who's playing?, 2-4 players**: everybody picks at the same time on their own controls:
Up/Down change your profile (harder is up, wrapping), Start locks it in (READY!, the slab
turns solid), Back undoes your lock-in. 0.6 s after the last one is ready the song wheel
opens; Player 1 picks the song.
- Two players face each other on a split screen with VS in the middle, each with the list
  of profiles (five in view) down their outer edge. Three and four each have a reel: the
  chosen name in a white band, the next harder one above and the next easier one below.
  The columns are in the players' colours; the chosen name is in its profile's colour with a
  white outline (yellow once locked in).
- One keyboard can still seat four: once your own pick is locked in, your buttons pick for
  the first player who isn't ready and hasn't touched any controls of their own. Your Back
  undoes the picks you made that way too.
- Players start on their profiles of the last session, else on different ones. Two players
  may share a profile; one that somebody else has locked in is marked P1..P4 in the
  two-player lists.
- Mouse: a click on a name (or on a reel's names above and below, or the scroll wheel over
  a player's side) picks for that player; a click on the chosen name or the button locks
  in, or undoes it.

Back (or a right click) with nobody ready goes back to the play mode, and there only shows
"Hold BACK to quit". Back from the song wheel, "Switch player" on Results, the profile
editor and Settings return to the same step.

### Player profile screen
Lee, Dec 25: "make a way to view a player's detailed profile too". Any profile, on one
screen: Down on "Who's playing?" with one player, or "Player profiles" in the wheel's
hold-Start menu. Left/Right go through the profiles, Up/Down switch between the keyboard
and the dance pad when a player has played on both, Back returns to where it was opened.
Code: `screens/profile.rs`.
- SKILL: Overall large, Technical, Fitness and the top score. HOW SONGS FIT: the ratings
  each fit face covers for this player and the usual score there. PLAYED: songs, sessions,
  steps, steps today.
- SCORE BY DIFFICULTY: a dot for every 6 seconds played (difficulty across, score up), the
  player's strong moments curve in yellow and the Solid range between green lines. SKILL
  OVER TIME: Overall after each of the last songs.
- SPEED LIMITS: for each ability (see "Profiles and the learned skill") the speed limit as
  a mark on a line with its likely range, the number, and how far the hits spread. Yellow
  when known well, white when rough; "Needs more songs" until then. LAST SONGS: face,
  rating and score or Failed.
- Calm on purpose, like the in-song stats: square corners, thin lines, nothing moves but
  the dimmed visualizer behind.

Music (`settings.audio.launcher_music_volume`, percent, default 40, 0 = off; Settings >
Audio > Player select music): the last song played, from its preview part to its end, then
random songs, only ones marked as having no lyrics ("Lyrics and menu music"). The visualizer
follows it, so with the music off it idles.

## Player colours
P1 pink `#EC008C`, P2 cyan `#3BC6F3`, P3 lime `#A6E64A`, P4 amber `#FFB547`, used
everywhere a player is marked: launcher slabs and pad diagrams, wheel chart tags and
step-count panels, notefield receptors of StepStream's own flat / classic skins
(StepMania skins such as Cyber keep their own untinted receptors) and a colour bar on each multiplayer
field, HUD labels and results. Configurable as `settings.theme.players.p1`..`p4`.
The order is Lee's (Dec 26): the common arcade one, the same as PactoTech's. Settings that still
hold the four stock colours from before (pink, blue, green, amber) get the new ones when they
load (`PlayerColors::update_old_stock`); colours somebody picked stay.

## Theme colours
Every major theme colour lives in `settings.toml` under `[theme.colors]` as a
`"#RRGGBB"` string (`"#RGB"` and no `#` are accepted and stored normalized), with the
stock look as defaults: backgrounds (`background`, `menu_background`), panels and
cards, fields, lines and borders, key caps, chips, text tones (`text`, `text_dim`,
`muted`, `label`, `faint`), `accent` (the logo pink: selection and focus),
`selection` (selected tile fill), `accent2`, `highlight`, the six judgment colours,
hold OK / NG, the life bar (`life_normal`, `life_hot`, `life_danger`, `life_failed`),
grade colours and difficulty-slot colours, plus the mockup surfaces: `row` (list rows
and panels), `tile` / `tile_active` / `border_active` (settings rows, chart rows),
`outline` (quiet row rings), `highlight_mid` / `highlight_end` (the pink to violet to
cyan selection ring) and `backdrop_line` / `backdrop_line2` (the visualizer stand-in
lines). Each is a settings path
(`settings.theme.colors.accent`) validated as a colour, listed by `settings_list`
with a description, and hot-reloaded by a running game. Unlocked Settings has a
"Theme" section: note skin, player colours and every theme colour as a swatch
with hex entry, plus reset to defaults.

## Note skin
`settings.gameplay.noteskin`: a skin name: `"cyber"` (default; an old
`"cel"` setting, the default before Cyber replaced it, loads as Cyber), `"flat"`, `"classic"`, or any StepMania 5 / ITGmania / OutFox dance
skin found in the skin folders (below). `noteskin_p2` .. `noteskin_p4` give players
2-4 their own skin (unset = player 1's). Names are checked when set (case-insensitive,
stored as the folder's spelling). All colour arrows by rhythm quantization.

**Cyber** is LightningXCE's Cyber note skin from ITGmania (commit 9737482f), bundled
unchanged in `assets/noteskins/cyber/` with `CREDITS.md`; see `NOTICE`. ITGmania's
README says "All of our source code is under the MIT license" and credits
"LightningXCE (Cyber NoteSkin)"; ITGmania moved to GPLv3 on 2024-09-20, after this
skin was added, and the skin folder has no licence file of its own. StepStream
renders it with its own sprite renderer: the tap MilkShape model is rasterized the
way StepMania draws a model note (orthographic onto the XY plane, depth buffer and
alpha test, so the tap is a hollow neon outline whose scrolling fill only shows
through the clear centre line) with its `[AnimatedTexture]` scroll (8 quant panels at
`NoteColorTextureCoordSpacingX = 0.125`; 192nds and finer use the 4th panel, as in
the skin's metrics) into 32 scroll phases per beat-based 2-beat loop, plus the
spinning mine, the 4-frame silver receptor (beat flash, never tinted), hold / roll bodies and caps
(active / inactive, roll frames), dim / bright tap explosions (bright from combo 100)
and the hold explosion. Every step flashes its receptor (any skin): an additive copy (or the skin's press
texture) at full glow, swelling 12%, fading in about 0.15 s to a faint 30% glow while the
panel stays down. `crates/stepcraft-render/tests/cyber_reference.rs` checks the
receptors and the 4th / 8th / 12th / 16th taps against a screenshot of the real skin
(`tests/data/cyber-reference.png`). The bake runs on a worker thread at startup; flat is drawn
until it finishes. Not used: the skin's lift notes and the "common" HitMine
explosion (not part of the fetched folder).

**Flat** is StepStream's own flat look drawn procedurally: a bold swept-back arrow
with a thick dark outline, a flat fill and one lighter highlight band, with matching
receptors, hold / roll bodies and caps, and mine (4th red, 8th blue, 12th purple,
16th yellow, 24th pink, 32nd orange, 48th cyan, 64th green, finer grey). **Classic**
is the gradient variant. Assets load from `assets/` next to the executable, its
parent folders, or the repo, like the fonts.

## Other scripts in song titles
Inter covers Latin, Greek and Cyrillic. Characters it lacks (Korean, Japanese,
Chinese, Thai, Indic scripts, Arabic, Hebrew, symbols and emoji) are drawn from
fallback fonts the operating system already has, so nothing extra ships: on Windows
Malgun Gothic, Yu Gothic (then Meiryo), Microsoft YaHei, Leelawadee UI, Nirmala UI,
Segoe UI and Segoe UI Symbol/Emoji; on Linux Noto (Noto Sans CJK etc.) or WenQuanYi.
Each fallback loads on a background thread the first time text needs one of its
characters (a CJK face takes a moment), so startup isn't slowed. Text is not shaped,
so Arabic shows unjoined letters and Indic conjuncts are not formed. Titles show in their
original script.

Banners: the simfile's `#BANNER`, else an image named like a banner ("banner", "bn"),
else one shaped like a banner (2:1 to 4.5:1, not named bg/jacket/cd; ZIv downloads name
the banner after the song). Rows with no banner use the song's background image instead,
centre-cropped to a standard banner's shape (the info panel, Results header and Up Next
tiles too), then a jacket (square art) fitted in a black box; with none of these they get
a black box the size of a standard banner, so the level chips line up with the other
rows.

## Drop-in theme parts
Parts of other games' themes can be used as they are, from folders in the config dir
(never copied into the repo; user-installed assets need no licence check):

| Folder | What | Setting |
|---|---|---|
| `NoteSkins/dance/<name>/` | SM5 / ITGmania / OutFox dance note skins | `gameplay.noteskin`, `noteskin_p2..4` |
| `Judgments/` | judgment sheets, `Name 1x6.png` or `Name 2x6.png` (column 2 = late) | `theme.judgment` |
| `Fonts/` | TTF / OTF files | `theme.fonts.heading` (bold weights), `body` (regular weights), `numbers` (speeds and big numbers, Titan One by default) |
| `Backgrounds/` | images shown when a song has none ("videos or images" mode), picked by song title | - |

`settings.library.noteskin_dirs` (per machine) lists more skin folders, e.g. an
ITGmania install's `NoteSkins` folder; `X`, `X/NoteSkins/dance` and `X/dance` are all
accepted. Settings > Theme cycles through every skin with a live preview (notes, a
hold and a mine scrolling at 120 BPM) and shows load warnings.

**Loading SM skins without Lua.** The loader reads the skin folder directly:
`metrics.ini` (`[Global] FallbackNoteSkin`, `[NoteDisplay]` quant panel spacing,
animation lengths, `HoldLetGoGrayPercent`; `[GhostArrowDim/Bright]` tints), the
textures, MilkShape `.txt` models, `*.ini` animated textures and `.redir` files.
Element names resolve the way SM does: `<Button> <Element>` then `Fallback <Element>`,
through the skin, its `FallbackNoteSkin` chain, `common/common` and `default`, and
finally the bundled Cyber for anything still missing (logged as a warning). Sprite
sheets take their frame grid from the name (`_Tap 4x2 (doubleres).png`; doubleres =
half size); quantization comes from the panels of "parts" textures. Lua is never run:
`NoteSkin.lua`'s `Blank` and `PartsToRotate` tables and actor files that only load
another texture (`Def.Sprite{ Texture=NOTESKIN:GetPath(...) }`, `LoadActor(...)`,
`NOTESKIN:LoadActor(...)`, simple `Frames` / commands) are read with a small parser;
anything with functions, conditions or loops falls back to the default skin's element
with a warning. PNG textures only. Textured skins bake into atlases on worker
threads; flat is drawn until a bake finishes and Cyber replaces a skin that fails.

## Lights
One light state: the cabinet (marquee UL / UR / LL / LR, bass L / R) and four pads'
Left / Down / Up / Right / Start (doubles uses pads 1 and 2; pads follow the play
mode: SOLO pad 1, DOUBLES pads 1-2, 2P-4P one pad each, 2P DOUBLE two each).
- Gameplay: arrows light `lights.ahead_ms` (default 50) before their notes reach the
  receptors and stay lit through held holds; each lit direction also lights a marquee
  lamp (UL Left, LL Down, UR Up, LR Right); the bass lamps pulse on each beat; Start
  blinks while paused.
- Menus: the marquee chases round at 120 BPM, the bass thumps on the beat and the
  Start buttons of the mode's pads blink.
- Presses light their buttons everywhere.

Outputs (`settings.lights.drivers`, per machine; `lights.enabled` turns them on):
- `sextet_file` / `sextet_serial`: StepMania's SextetStream, one 14-byte line per
  change (cabinet byte, two controllers x 6 bytes, LF; six lights per printable byte,
  bit 0 first), the format of SM5's `LightsDriver_SextetStream` and
  `SextetUtils.h` (MIT, Copyright 2014 Peter S. May), to a file / named pipe
  (Windows `\\.\pipe\StepMania-Lights-SextetStream`) or a serial port (LitBoard /
  Arduino sketches). Carries pads 1-2 only, like SM.
- `wled`: WLED's UDP realtime protocol, DRGB (DNRGB above 490 LEDs) or WARLS, with a
  2 s timeout so WLED returns to its own effects when the game stops.
- `e131`: E1.31 / sACN data packets (ANSI E1.31-2018), multicast to 239.255.x.y or
  unicast, spilling into the next universes past 512 channels.
- `pacto`: Pacto Game Signals v1: JSON
  over UDP to the Pacto Tech Utility (default `127.117.73.87:47392`), which owns the
  cabinet's LEDs. Sends what happens, never colours or ports: a `state` datagram (the
  lamps above as bitmasks plus screen, held panels, music bands / level from the
  mixer's 8-band analyser, beat phase and BPM from the chart timing, song progress,
  each player's life, combo, danger / failed and ms to each panel's next note) on
  change (at most 60 a second) and every 400 ms, and `event` datagrams at once
  (beat, judgment, hold, mine, screen, song start / end, full combo, menu move /
  pick, bye on quit). Runs alongside the SextetStream outputs, which stay as they are.
LED outputs map lights to LED ranges (`map = [{ light, start, count, color }]`; no map
= marquee, bass and pads 1-2's arrows split evenly along the strip) coloured with the
player colours (pads), `accent` (marquee) and `accent2` (bass) unless a range sets
its own. Network outputs resend every second; a failed output retries every 2 s.
Settings > Lights: on / off, ahead time, outputs with their status (add by typing
`sextet:COM3`, `sextet-file:PATH`, `wled:HOST/LEDS`, `e131:multicast/UNIVERSE/PIXELS`,
`pacto`),
a test pattern and a live diagram of every light. MCP: `lights_status`, `lights_test`.

## Multiplayer song choice
At the launcher each player picks their own preset. Player 1 drives the wheel and
chooses the song. The wheel filters by the lowest-difficulty player's range, so every
player has something to play. Each player's chart defaults to the one closest to their
own nominal, and each player can change their difficulty before the song starts.

## Audio formats
Decode with symphonia (pure Rust): OGG Vorbis, MP3 (and MP1/MP2), FLAC, WAV/AIFF/CAF
PCM and ADPCM, AAC-LC and ALAC in MP4/M4A, and MKV/WebM containers. Opus (in OGG or
WebM) via libopus (BSD) because symphonia has no Opus decoder. Songs are decoded fully
into RAM before play for sample-accurate sync; that keeps Pi 4 and Fire TV fine (a
3-minute stereo song is about 60 MB as f32, or half that if stored as i16 on Low tier).
Opus is the recommended format for exported bundles and optimized packs.
- libopus comes from the `opus` crate, built from source with cmake (the same tool SDL3
  needs), behind the default-on `opus` feature of stepcraft-audio. Mono and stereo
  Opus only; multichannel Opus is rejected with a clear error.
- Opus pre-skip is dropped from the start (Ogg via the header, WebM/MKV via the
  negative first timestamp). Ogg end trim is honoured at the end of the stream only.
  FFmpeg's Ogg files (the pack optimizer's too) stamp some middle pages a few hundred
  samples short; trimming there (every build before Dec 24) cut about 10 ms each time,
  so the music ran further and further ahead of the steps. The song timing check found
  it: of 1,390 Opus songs, 995 were affected, half of them by 50 ms or more at the end
  and the worst by about half a second.
- Known gap: symphonia ignores the MP4 edit list, so AAC in M4A starts with ~1024
  frames (about 23 ms) of encoder priming. The optimizer's Opus conversion removes it;
  otherwise fix with #OFFSET.

## Training mode
TRAINING on the group list (Lee, Dec 25: "the best DDR intro ever made"). How it teaches, the
coach's moments and the lesson list are in [TRAINING.md](TRAINING.md); in short:

- **Hub**: INTRO, ASSESSMENT and LESSONS under the player's city. Opens on Intro for a new
  player, Lessons once the speed limits are known (from songs or an assessment), else
  Assessment. Left/Right choose, on LESSONS Up/Down choose FULL AUTO (the default) or one of
  up to five suggested lessons, Start goes, Back returns to the wheel. Arrows, Start and Back
  are enough everywhere; the mouse works in the hub and the summary.
- **A run** is a chain of phrases of a few bars. The plan (`stepcraft-gameplay/src/training`)
  chooses the next one about 3.5 s before the current one ends, from how it is going, aiming
  at about 85% of steps hit. Steps are laid on the music's own beats; there is no life bar and no fail.
  Start pauses (Continue, Skip this part, Leave), holding Back leaves, 10 s of missed steps
  pauses by itself. Resuming in the middle of steps goes back 3 s, as in a song ("Coming back
  from a pause"); during a demonstration or words it just carries on.
- **Footwork**: every phrase goes through a planner that knows where both feet are and what a body
  can do (turn-taking, hip turn, holds) and finds the easiest way; nothing impossible can come
  up, in later lessons either (TRAINING.md "Footwork").
- **Stuck?** After two poor phrases in a row the exercise changes: first sparser and slower,
  the next time a skill it is built on, each over another music track; then it goes back. Getting
  past it, or beating the record, sets off the music's breakthrough. At most twice a lesson.
- **The stage** (`stepcraft-render`, `scene.wgsl`) is drawn by one shader: sun, hills, grid
  and lights move with the music's layers. It is behind the hub and the summary, where the city
  stands; a run has the visualizer instead ("Behind the lessons"). In a run, a dance pad with a pair of feet acts out what is
  taught; on a keyboard it shows the arrow keys instead, except in the Intro.
- **Intro on a keyboard or gamepad** (Lee, Dec 26): everyone is taught the pad. Someone who isn't on
  one also sees YOUR KEYS or YOUR BUTTONS, their own bindings laid out like the pad, and hears once
  that the basics are the same.
- **Not learned yet** (Lee, Dec 26: "I pretended to never get the holds, and it just progressed"):
  an Intro part that doesn't work after a few tries is set aside, comes back once in an easier
  form when the others are done (three parts at most), and otherwise stays "Still to learn" on
  the summary and the Intro's slab. Holds are learned at 70% held to the end, not by the steps on them.
- **Mashing** (Lee, Dec 26: "Kids do this lots"): five hurried presses for nothing within 1.5 s, and
  clearly more presses than steps, is hammering. Nothing counts until it stops, the exercise
  repeats, the coach asks for one step at a time. A stray step, a double tap or stamping along isn't.
- **Assessment** (Lee, Dec 26: "more like an eye exam"): bisects each limit, sets of doubles and
  triples by how close their steps are and, apart, by how often the sets come; then plays song-like
  mixes near those limits, and rechecks the streams after a rest. About 3 to 5 minutes. Once
  done, its slab says REDO and the date, for this profile on this kind of controller.
- **The city**: every lesson is a tower on the horizon as tall as the song level that skill is
  good for (`Know::reaches`); no measurement yet is a building site. Windows light up with
  the steps danced in training, one to three beacons on the roof are the medal of its best last
  test (80, 90, 97% of the steps). After a run the towers grow from before to after.
- **Remembered** in `training.json` beside `profile.toml` (whose format is unchanged): speed
  limits, records, medals, steps and days in a row, per profile, dance pad and keyboard apart.
  Autoplay isn't recorded.
- **Coach**: written lines, spoken where there is a recording. Settings > Sound > Coach's voice:
  Full, Less (teaching and results only) or Off (captions only).
- **Pictures** without a window or sound: `stepcraft training-film --out DIR --course intro
  --shots 5,60 [--from 20 --seconds 15] [--limit 4]` (hidden command; a simulated player who can
  do `--limit` steps a second). `--visualizer` puts projectM behind it where it is installed: that
  needs a desktop, and a computer that keeps up, since projectM runs on its own clock.

### Behind the lessons
Lee, Dec 26: "your synthwave background in the lessons get's old. We should use the normal
visualizer", and "switch colors patterns or brightness based on the events, intensity or step
changes". Code: `screens/training/backdrop.rs`.

- **Brightness follows the lesson**: dim while the coach talks or shows something, brighter while
  the player steps and the better it goes, brightest for the last test and the song. It eases over
  about a second. The profile's background brightness scales all of it.
- **Every hit pushes the picture** the way its arrow points: left and right turn the colours,
  up and down zoom a little, with a small pulse of light (16% at most, so fast steps glow and never
  strobe). Streaks and breakthroughs add a short gold light.
- **A new part brings other colours and another pattern**. So do a change of exercise, a
  breakthrough and streaks of 50 and more. A pattern stays 8 s at least; after 40 s the next phrase
  changes it. The lane, the pad and the light bars take the same colours, one of eight sets.
- **Misses do nothing**: no flash, no red. The light settles back.
- **Handpicked presets** (`assets/visualizer/lessons.txt`, names only): `[calm]` ones for talking
  and trying out, `[steady]` for practice, `[big]` for the last test, the song and drops. The Intro
  shows them in the order listed, best first; lessons shuffle. A `lessons.txt` in a preset folder
  replaces the list. Without any of them installed, the presets of the settings play.
- **Without projectM** (not installed, no presets, a lower tier such as on a Pi) the synthwave stage
  and the line backdrop take turns, with the same light, colours and pushes.
- A soft dark patch behind the title and the instruction keeps them readable; the steps have
  their dark lane.

## Training music
The training mode's soundtrack is original music written as note data
(`crates/stepcraft-music`) and played by synths written for it. There are no audio
files, samples or models, so it adds next to nothing to the download, any tempo is
played natively (written for 70 to 190 BPM), and it is all MIT.

- **Tracks** (`Track::by_id`): `power-on` (welcoming, the Intro), `red-line` (driving,
  distorted), `afterglow` (melodic), `overclock` (fast drills). Lee approved the sound
  of all four on 2026-12-25; Red Line is the reference. Change the sound only on request.
- **Sections**: Intro, Verse, Build, Drop, Breakdown, Outro, of 1 to 16 bars in 4/4.
  A phrase is eight bars: two 4-bar sections of one kind in a row are its two halves,
  and the next time round it takes another melody and other fills. A Build stops dead
  on its last beat. Otherwise the kick marks every beat, at any intensity (quietly on
  2 and 4 in a Breakdown), except while an Outro's last chord rings.
- **Layers**: kick, snare, hats, perc, bass, heavy bass, arp, pad, guitar, lead, fx.
  `Session::set_intensity` (0..1) brings them in one by one (`Layer::gain`), on the
  next beat. `hit`, `fill`, `duck_for_voice` and `set_muffle` act live too.
- **Progress**: `Session::set_key` lifts everything by semitones from the next section
  (a level up), `set_track` changes track at the next section, which then opens with an
  impact (a shake-up when someone is stuck), and `breakthrough` is the payoff: an impact
  and a rising fanfare on the next beat, with every layer open for eight beats.
- **Timeline**: `Session::queue(kind, bpm, bars)` puts a section after the last and
  returns a `Segment`, which never moves: its start in song seconds, tempo and notes
  are known at once. `Session::update`, called every frame, carries the music on by two
  bars when under 1.5 s is left (not after an Outro).
- **Step hints** (`Segment::hints`) are the notes being played, merged per moment with a
  strength (filter for density), role, pitch and length, so steps made from them match
  the music.
- **Rendering**: worker threads (one fewer than the cores, at most four) render each layer of a
  section on its own, the pulse first, at the device rate. A layer that isn't ready when
  its section starts fades in when it is. `Session::prepare` renders a likely next
  section early. The audio callback only mixes (kick ducking, glue compression, soft
  clip): it never allocates or locks (tested).
- **Engine**: `AudioEngine::play_stream` plays any `StreamSource` on the transport in
  place of a song; clock, pause, seek, stop and the song volume work as for a song.
- **Listening without a device**: `cargo run --release -p stepcraft-music --example render`
  writes a WAV from a plan of sections. The ignored `balance` test prints every layer's
  level and render time.

## Song timing check
Lee, Dec 24: "find and fix song timing in batch as part of the program". Settings >
**Song timing** (Unlocked), `stepcraft check-timing [--fix | --undo] [--no-check]
[--json]` and the MCP tool `song_timing {action}` listen to every song and compare the
music with the steps. Code: `crates/stepcraft-sync`, wired up in `timing.rs`.

How a song is judged:
1. The audio (decoded by the game's own decoder) becomes an onset envelope at 1 ms: how
   strongly a new sound starts at each moment.
2. The beats and steps of the chart are laid over it and slid from -120 to +120 ms. The
   best fit is the song's **lag**: positive means the music comes after the steps (steps
   early), negative that the steps are late.
3. The same is done for up to 12 parts of the song. A lag that stays put is a wrong
   `#OFFSET`; one that grows steadily is a tempo that is slightly off (**drift**).
- **On time**: within 8 ms everywhere. Left alone.
- **Offset**: a fixed lag of 8 ms or more. Correction: a shift.
- **Tempo**: the lag moves in a straight line by 8 ms or more. Correction: a shift and a
  stretch of every BPM, stop and delay.
- **Varies**: the lag jumps or wanders. No single correction fits, so none is made.
- **Unclear**: a weak beat, parts that disagree, or a second fit almost as good (an
  off-beat). Not corrected.
A correction only counts if measuring again with it lands within 3 ms.

Corrections never touch song files. They are kept in `<config>/song-timing.json` by
simfile hash, with the audio file's size (other audio is another check) and the
version of the check. "Fix" turns them on: the steps, BPMs and stops are moved as the
song loads, new finds included, and "Undo" turns them all off. Charts with split timing
of their own are not checked and keep it. The check uses half the processor's threads
(at most 6), waits while a song is played, saves every 50 songs, and picks up where it
stopped.

The play log gives a second opinion (`hits.rs`): how much later than usual a song is
hit. It never decides, because lateness also comes from the player, the speakers and
the input; keyboard and dance pad are "quite different" (Lee, Dec 24). A play is only
compared with at least two other songs of the same player in the same session on the
same kind of input, and hits made with a correction in use are taken back to the
song's own timing first.

## Song pack optimizer (launcher GUI)
Runs a bundled LGPL FFmpeg build as a separate process (never linked).
- Audio → Opus, with an automatic #OFFSET correction for the encoder delay so sync holds.
- Video: strip it (keep audio only), or re-encode per target: H.264 for Pi 4 and older
  sticks (no AV1 hardware decode), AV1 or HEVC on PC.
- Images → WebP (lossless for banners/logos, lossy for large backgrounds).
- Non-destructive: writes to a copy, shows the size saved, keeps originals until the
  user confirms.

Built as `stepcraft-pack-optimizer` (library + CLI) and used in the game from
Settings > **Optimize packs** (Unlocked only; Locked never shows Settings):
1. Pick a pack (◀ ▶ through the packs in the song folders, laid out
   `Songs/<Pack>/<Song>/` as the song scan sees them). Its size by kind and a rough
   estimate of the size after are read on a worker thread.
2. Videos: keep / strip (a still image instead) / H.264 720p / AV1 1080p; Images:
   WebP or keep; Audio: Opus (sync kept) or keep. These are saved as the defaults
   `settings.optimizer.video` (`keep`, `strip`, `h264` default, `av1`),
   `settings.optimizer.images_webp` and `settings.optimizer.audio_opus` (default true).
   FFmpeg is found next to the game, at `STEPCRAFT_FFMPEG`, or on PATH.
3. Start: the job runs on a worker thread (FFmpeg processes, never the render loop)
   and keeps running if you leave Settings or play. A card shows a progress bar,
   files done, bytes before → after so far and each song folder as it finishes.
   Cancel kills FFmpeg and deletes the half-made copy.
4. When it finishes: the size before → after and saved, any warnings, and two
   buttons: **Use optimized copy** and **Discard**.
   - The copy is written to `<folder holding the pack>/.stepcraft-optimizer/<Pack>`
     (dot folders are skipped by the song scan), with a `<Pack>.running` heartbeat
     while a job writes it.
   - Use optimized copy: the original moves to
     `.stepcraft-originals/<YYYY-MM-DD_HHMMSS>/<Pack>` beside it (UTC date; the
     report JSON goes next to it), then the copy is renamed into place (same drive, so
     instant; on failure the original is put back). The library rescans. The backup
     is never deleted by the game.
   - Discard deletes the copy only.
   A finished copy survives a restart: choosing that pack again offers "Review it".
   An interrupted copy (no report) is replaced by the next run. Quitting the game
   cancels a running job.
- Everything is keyboard, pad and mouse operable like the rest of Settings.
- MCP (stepcraft-mcp, or `stepcraft mcp`): `optimizer_packs {sizes?}`,
  `optimizer_start {path, video?, images_webp?, audio_opus?}` (path: the pack's
  folder or name; must be inside a song folder), `optimizer_status {songs_limit?}`,
  `optimizer_cancel`, `optimizer_apply {path?}` and `optimizer_discard {path?}`
  (`path` picks up a finished copy left by an earlier run). The MCP server runs its
  own job; after `optimizer_apply` it touches `<config>/rescan.request` and a running
  game rescans within a second.

## Images
Banners, backgrounds and jackets load PNG, JPEG, WebP (lossy and lossless), GIF
(first frame) and BMP. Banner autodetection also accepts .webp/.jpg. The pack
optimizer outputs Opus + WebP + H.264/AV1 MP4, all of which the engine plays.

## Several song folders and duplicates
`library.song_roots` is a list: a local folder, a Dropbox or Google Drive folder, a
USB stick... Settings > Songs lists them as cards (path, kind guessed from the path,
songs shown, "Up to date" / "Not found"), with move up / move down, Remove and
"+ Add folder" (MCP: `song_roots_list`, `song_roots_add {path, position?}`,
`song_roots_remove {path | index}`). Missing folders are skipped quietly.
The same song in two folders is shown once, from the folder listed first. Same means:
the same SHA-256 of the .ssc/.sm with CRLF normalized to LF; or, failing that, the
same pack, title and artist (case-insensitive) with the same charts (style,
difficulty, meter). Hashes are kept in the song cache so rescans stay fast. The
Songs header shows "N songs · M duplicates hidden".

## Songs without audio
A song's music is its `#MUSIC` file, found in any letter case; if `#MUSIC` is missing
or names a file that isn't there, the first audio file in the folder (by name; ogg,
oga, opus, mp3, wav, flac, m4a, aac, aif, aiff) is used, as StepMania does. This is
checked on every scan, cached songs included, so adding the file later is noticed.
Songs with no playable audio are logged (one warning per song, with its path),
counted in the Songs header ("N missing audio") and on their folder card, and with
`library.hide_songs_without_audio` (per machine, default true; Settings > Songs
"Songs without audio"; MCP `settings_set`, also reported by `song_roots_list`) left
off the wheel; a copy with audio in a later folder is then shown instead. When a
song's audio fails to load or decode at play time, or the file has gone, gameplay
doesn't start: the wheel shows "Couldn't play this song's audio" with the song and the
reason for a few seconds (autoplay skips that song from then on).

## Scores
Every player's score is saved after a song (not in autoplay) under their preset's
name, which acts as their profile: a best per preset per chart (song, style,
difficulty, and its steps: see "What identifies a chart") and side (`side = "pad"` or `"keyboard"`, see "Two sides"), kept in
`profile.toml` (`[[scores]]` with `profile = "Lee"`). The
machine record for a chart is the best of all presets' bests (earlier wins a tie).
The wheel's stats box shows BEST (this preset's grade, percent and score, Lee, Dec 25) and
RECORD (the machine record's percent and score, and the preset that set it, "(you)" if it
is yours). The score is the in-game one, percent × 1,000,000 in steps of 10 ("835,200"),
worked out from the saved percent, so older bests have it too. In 1P it sits under the
percent; with more players it ends the BEST line, and RECORD shows it only where the name
still fits. With 3-4 players the banner and a full chart list are lower so both rows of
boxes stay above the footer, and a song with more charts than the list holds always shows
every player's pick. A BEST too long for its space is drawn smaller, never cut. MCP `scores_get`
filters by song / style / difficulty / profile and returns `scores` and `records`.

The song rows show the grade too (Lee, Dec 26), quietly: small letters along the foot of
each player's level chip, for the chart the chip shows, once that player has cleared it, with
a gold FC when that best was a full combo. No grade means not cleared yet (a failed best
shows only in the stats box). It is the ANY best at normal song speed. The level doesn't
move for it, so the rows stay lined up, and the title loses no room.

## Results
Built from the final Results board (Lee approved it Dec 20). Code: `screens/results.rs`,
`screens/upnext.rs`.

- **Header** (as wide as the player boards): banner, `RESULTS · STAGE n` (plus
  `SONG SPEED 85%` off normal speed, `SONG SPEED 100% → 80%` when it changed mid-song), then `Artist – Title` at 46 px (smaller, then cut, when long).
- **Boards**, P1 on the left: P tag, profile name, speed mod in the player colour, a
  TOP SCORE pill (best of the players in multiplayer), difficulty and level (four boards are
  narrow: the speed goes before the name does); the grade
  in the pink to cyan gradient, the percent score and tags (FAILED in red, NEW RECORD /
  NEW BEST +x.xx% / speed-tier and "(85% SPEED)" variants, COUNTS AS 6.4 AT 85% SPEED, NOT SAVED · MODS); each judgment
  with count and share, its row filled that far in its colour as in the game (Lee,
  Dec 25; this replaced the judgment mix bar), HOLDS OK, MAX COMBO. After a fail the
  graphs are grey from the fail point with a red line there; a fail that ended the song
  still spans the whole song.
- **Song graphs** (Lee, Dec 24: a graph like the one in the game), drawn by the same code
  as the in-game panel's (`gameplay/panel.rs`, `Graphs`). 1P: a panel between the board
  and the profile with TIMING, LIFE and COMBO, as wide as the room left. 2P: TIMING over
  LIFE at the bottom of each board. 3P / 4P: only LIFE, in the player colour.
- **Profile panel** beside each board with 1-2 players (1P: right of the board; 2P:
  outside each board): VS YOUR EXPECTED (the five verdicts WEAK / SUBPAR / TYPICAL /
  STRONG / PEAK, the reached one lit, and a vertical line
  marks the exact result, stopping at the ends, Lee, Dec 25). Over the expected score
  the percent points decide: PEAK is 10 points over (Lee, Dec 26), or half of what was
  left to 100% where that is less (expected 90%: from 95%), and STRONG starts halfway
  there. Under it, SUBPAR starts half a level down and WEAK a level and a half. PLAYER SKILL has
  OVERALL / TECHNICAL / FITNESS stacked (this song and the profile), the OVERALL SKILL ·
  LAST 15 SONGS graph, then STEPS TODAY and the song's timing. Plays that don't count (autoplay, chart-changing mods) say so instead
  of showing skill. With 3-4 players STEPS TODAY sits beside the LIFE label.
- **Timing · this song**: every hit step's offset in real milliseconds (chart offset /
  music rate; the player's own timing, separate from the song's sync). AVG is the
  signed mean ("6 ms late"); AVG ERROR is the median distance from perfect over all
  hits (Lee, Dec 20), followed by "late" or "early", the side AVG falls on (Lee, Dec 25);
  the histogram has 21 bars of 5 ms from −50 to +50 ms, early on
  the left, with a white line at 0.
- **STEPS TODAY**: arrows hit (each arrow of a jump counts) on the local day, which
  rolls over at 4 AM; "+n" is this song.
- **UP NEXT** (see below), then the footer: START + what it does, ◀ ▶ Song, ▲ ▼
  Difficulty, and BACK Song wheel.

### Favourite from Results
The header has a star pill at the top right ("ADD TO FAVORITES" / filled "FAVORITE")
that adds the song just played to the favourites (the wheel's FAVORITES group, saved in
the profile) or takes it out. Click it, or press F (the `favorite` action); the footer shows
the key. The FAVORITE tile in the Up Next row does the same with START (Lee, Dec 24): an outlined
star and ADD, or a filled one and ADDED. It leaves you on Results.
Favourites are gold stars everywhere (`ui::star`): here, on the Favorites group card, and
right after the title of every favourited song on the wheel.

### Online tag
A connected profile's play shows its place beside the score's tags (`ONLINE #2 OF 41`, with 1
or 2 players also what is missing to the next place), or SENDING, SENT LATER (no connection)
or NOT RANKED. See docs/ONLINE.md.

### Up Next
Tiles left to right: up to four songs (Comfy, Solid, Solid, Spicy), Browse (the song
wheel), Try again (the same song), Favorite (the song just played) and Switch
profile(s) (the launcher; left out without one). The highlighted tile is wider and raised with a pulsing pink
border, and UP NEXT sits beside it with an arrow pointing at it. Each song tile has a
fit strip (face + COMFY / SOLID / SPICY in cyan / green / orange), title over artist,
the banner (the whole logo, never cut off, on black), and one level chip per player
(StepStream's rating, then the pack's meter, dimmer, where it fits; Try again's too).

- Picks aim at the most advanced player. A player's rating `m` is their learned Overall,
  for Fixed profiles too (Lee, Dec 25: Fixed at 11, Solid songs were ones they fail), and
  their preset's nominal for the first 5 songs; the wheel's range shift moves it along. A chart's level is
  StepStream's rating, else the pack's meter, as in the wheel's range. Bands: Comfy
  `[m−3.5, m−1.5)`, Solid `[m−1.5, m+0.5)`, Spicy `[m+0.5, m+2.5)`. Other players get
  their chart in range closest to their nominal, else the closest no harder than
  their max, else the closest. A song that would be a Long Shot (3+ over the rating)
  for any player is never picked; Spicy is fine (Lee, Dec 20). Songs that fit
  everyone come first; equally good songs are shuffled. No song played this session
  (since the players were picked) or just now is suggested. When a band has no song,
  the nearest chart within 1 level outside it is used and the tile shows the fit it
  really has.
- Try again shows each player's difficulty and level, starting on the chart just
  played, and Up/Down change it there as on a song tile (Lee, Dec 24). With 3-4 players
  the chips sit two to a row and show only the level.
- Left/Right (P1) move the highlight; Up/Down change that player's level on the
  highlighted song (Up easier, as on the wheel). The highlighted song's preview plays
  (from its sample start, looping); Browse / Try again / Switch replay the song just
  played (`results_music_*` settings).
- START: in 1P plays the highlighted tile. In multiplayer P1's START on a song
  or Try again picks it and starts a 10 s countdown in which the others pick their level and press
  START to ready up; it plays when all are ready or the countdown ends. The other
  tiles act at once.
- START twice (P1, within `gameplay.double_tap_ms`, as on the wheel) on a song or Try
  again opens Modifiers for it with the levels chosen so far (Lee, Dec 24), in Nonstop
  too; Back there goes to the song wheel on that song. Back between the taps cancels.
- The highlight starts on the profile's last choice (`profile.toml`
  `[players.<name>] up_next`; Favorite isn't remembered), Solid at first. Results
  waits as long as you like (Lee, Dec 24: "you can wait there forever"); only
  autoplay goes to the song wheel by itself, after 6 s. Back (Esc) goes to the song
  wheel, not the launcher (Lee, Dec 24); Switch profile goes there. Mouse: click a tile to highlight it,
  click it again to play; right click = Back.

### Player totals and the play log
`profile.toml` `[players.<name>]` keeps each profile's `plays_total`,
`sessions_total` (a play more than 2 h after the last starts a session),
`steps_total`, `last_play`, `day` + `steps_today` and `up_next`.

Every play by every player (not autoplay) is also appended, in full, to
`<config>/plays/YYYY-MM.jsonl`, one JSON object per line (`playlog.rs`, format `v`
9), as raw material for tuning the chart rating, skill, fatigue and outlier checks
later (Lee, Dec 20): time, local day, profile and session number; the chart (song
id, title, artist, pack, simfile hash, length, style, difficulty, meter, chart
index, step counts); the setup (mode, player, players, speed mod, modifiers, music
rate, fail, global and visual offsets); the result (percent, grade, fail and when,
judgments, holds, max combo, steps hit, mean and median offsets, unsaved); life
every 0.5 s; and every judged event: `{t, r, c, k, o}` = note time, chart row (48 per
beat, so `r % 48` is the quantization: 0 = 4th, 24 = 8th, 12/36 = 16th, 16/32 = 12th),
column, `W1`-`W5` / `Miss` / `OK` / `NG` / `HoldMiss` / `Roll*` / `Mine`, and the real
offset in ms for hits (negative = early). Since v3 (Lee, Dec 20: per-note early/late
to find which patterns people fail) a line also has `rating` (algorithm version,
Overall / Fitness / Technical and the rater's formula inputs by name, 17 in algorithm version 2, 18 since version 3), `skill` (the
profile's skill before the song, expected accuracy, fit label, whether it counted or
was held), `nonstop` (mode, song number, group, fatigue and its load-only part) and
`setup.play_style`. Since v4 the result has `away` (share of steps in long stretches with
no arrow pressed) and `abandoned`. Since v5 the setup has `input` (what the arrows were
really pressed on: `keyboard`, `pad`, `encoder`, `gamepad` or `mixed`), `song_fix_ms` (the
song timing correction in use), `audio_device` and `audio_latency_ms`. Since v6 the result
has `level_changes` when the level was changed on the pause card. Since v7 it has
`rate_changes` (`{t, rate}`, song time) when the song's speed changed after steps were
judged; `setup.music_rate` is the speed it started at. Since v8 songs left before their end are
logged too: `left_early` is the song time (since v9 however little was played; the skill rating
still needs 5 moments, about 30 s). `skill.expected` stays on
StepMania timing. Since v11 `setup.side` is the side of the profile the result was saved to
(`pad` or `keyboard`; a player who moves it on Results doesn't change the line), and `input`
and `devices` count only that player's presses. Lines are only ever appended.

Since v9 (Lee, Dec 26: "make sure your results are logging EVERYTHING") a line has all it
takes to judge the play again later by ITG, DDR or any other rules, and to check who may be
compared with whom. It all stays on the player's PC; nothing is sent anywhere. New are `game`
(the version, so the rules and constants in force), `chart.steps` and `chart.groovestats`
(below), `replay` (below), and in `setup`: `timing` (the step timing it was judged by: `itg`, `ddr` or `stepmania`; lines
without it: `stepmania`), `devices` (kind, name, USB id and presses of
everything used; until v10 by any player), `windows` (the judge's timing windows, seconds),
`debounce_ms`, `noteskin` and `background_brightness`. Since v10 each device has `stamp`, how its
presses were timed (see "How exact press times are").

#### Replays
`replay` is what the player's feet did (`PressLog` and its neighbours in `playlog.rs`, recorded
in `screens/gameplay/replay.rs`):
- `presses`: every press and release of an arrow, also those that hit nothing, in the order the
  judge got them: `[t, column, kind]`, `t` in song time (s, to 10 µs) and `kind` 1 = down,
  0 = up. While paused, 3 = down and 2 = up: the panel moved, but it is no step. They are what
  is left after the release debounce.
- `t` is the device's own time stamp. The judge doesn't go back in time, so a press stamped
  before the last frame counts as made at that frame; then a fourth number says how much later.
  With it added, the presses give exactly the judgments in `events`.
- `charts`: the chart played, and any switched to mid-song ("Drop level", pause card) from song
  time `t` on: its index, hashes, `#OFFSET`, the song timing correction on it (`fix`) and the
  `seed` of the shuffle modifiers.
- `pauses`: the song went back from `t` to `to` before press number `i`, after `seconds`.
- To judge a play again: find the chart by `steps`, apply `fix`, `setup.mods` and the seed, and
  feed the presses to a judge. Speed changes are in `result.rate_changes`.

#### What identifies a chart
`chart.hash` is of the whole simfile, so a new title changes it. For matching scores there are
two more, one per chart (`stepcraft_chart::ChartHashes`, `hash.rs`):
- `steps`: StepStream's own, `s1:` and a SHA-256 of the notes and their timing (BPMs, stops,
  delays, warps, fakes). A renamed song, new artwork, another difficulty or meter, a file saved
  again or as .sm and .ssc, and a new `#OFFSET` (a sync fix) keep it; moving a single arrow
  changes it. **It must never change**, or scores stop matching: tests pin it, and another
  recipe would be an `s2:` beside it.
- `groovestats`: the id GrooveStats knows the chart by. Checked on Dec 26 against 22 charts of
  In The Groove 2 in a public list (all equal). It leaves out stops, so `steps` is the one to
  trust. Written from what the id is known to cover, without Simply Love's (GPL) code.

**Edited steps start fresh** (Lee, Dec 26: "When we edit steps the scores should reset").
Every best is saved with the `steps` hash it was made on (`steps` on the key in `profile.toml`
and `timing-scores.json`) and only counts for a chart with the same one, so editing a level's
steps resets that level's bests, records, grade on the wheel and pace, and no other level's.
- What the `steps` hash leaves out (audio, tags, artwork, title, meter, `#OFFSET`) resets
  nothing.
- Nothing is deleted: the old bests stay in the files and count again if the steps are changed
  back. The play log, play counts and the learned skill are untouched.
- The wheel knows the hashes from `song-cache.json` (`SongMeta::steps`), so an edit made while
  the game runs shows there after the next scan. A play always counts for the steps it was
  played on.
- Bests from before had no hash. After the first scan (`rescore::stamp_steps`) each gets the
  one of its play in the log, else of the next logged play on that level, else the steps the
  level has now; plays on steps edited since then get their best from the log. Until then a
  best without a hash counts for any steps.

#### How exact press times are (Dec 26)
On Windows the keyboard and the controllers are read on threads of their own
(`settings.input.own_thread`, on by default, applies at once; no row in Settings), so a
press is stamped when it happens. The rest of the input path is unchanged: the events wait
in SDL's queue for the next frame.
- Keyboard: SDL's Raw Input reader (`SDL_WINDOWS_RAW_KEYBOARD`), stamped as each key
  arrives. Only while the game has the focus. Turn the setting off if a key remapping
  program stops working in the game.
- Controllers SDL reads (XInput, DirectInput, dance pads without raw HID):
  `backend/poller.rs` makes SDL read them every millisecond while one is connected.
- Pads read by raw HID (`settings.input.raw_hid`) are stamped as each report arrives, as
  before.
- Linux: controllers have the kernel's time; keys are stamped when the frame reads them.

Before (and with the setting off): SDL stamps keys with Windows' message time, which moves
in steps of 15.6 ms, so 0 to 16 ms early; the judge moves a press up to the last frame at
least, so what it judges is at most a frame early. Controllers were read once a frame and
so up to a frame late.

Measured with SDL 3.4.22 and a virtual controller pressed 150 times at known times, on
Windows 11 at 144 frames a second: 3.4 ms late on average before (95% under 6.5), 0.7 ms
after (95% under 1.5). `tests/sdl_own_thread.rs` runs the same test at 60 frames a second in
Linux: about 8.5 ms before, 0.5 ms after. The keyboard on the same PC, with
injected keys: before, 48 presses in 4 short runs were judged between 5 ms early and 7 ms
late, about 0 on average; SDL lines the message time up with its own clock as it goes, and
the longer the game runs, the earlier the stamps get, up to the limits above. After, 12
presses with the focus were 0.5 to 1.1 ms late (0.7 on average), and 150 more read in the
background gave the same average (95% under 1.0).

`setup.devices[].stamp` in the play log says how each device was timed (`arrival`, `polled`,
`system`, `message`, `frame`). Saved plays aren't rewritten, and lines before v10 have no
`stamp`: on Windows their keyboard was `message` and their controllers `frame`. Compare the
offsets of old and new plays with that in mind. The skill rating takes each song's own
steady offset out, so a few ms between old and new plays don't look like a change of skill.

For screenshots and tests, `STEPCRAFT_AUTOPLAY_SLOP=<sigma ms>[,<bias ms>]` makes
autoplay miss its timing on a repeatable bell curve. Showcase recordings in a
throwaway config can set `STEPCRAFT_AUTOPLAY_COUNTS=1`: autoplay plays then count like
a player's (scores, skill, play log, the Results analysis) and the AUTOPLAY tag is
hidden. The hidden `--record PATH` writes the window at 30 fps with the game's own
sound (the mix before the master volume, delayed by the output latency) muxed in.

`scripts/screenshots.py` retakes the pictures in `docs/screenshots` (the README's, and for use elsewhere):
one scripted run of the real game per picture, always the same scene, with made-up players in a
throwaway config and the Starter songs. A change to a screen retakes its pictures; how is in
`docs/screenshots/README.md`.

## Song folder layout
Same as StepMania / ITGmania / OutFox: `Songs/<Pack>/<Song>/` with the .ssc/.sm,
audio, banner, background and video side by side, so packs move between those games
and StepStream unchanged. StepStream never writes into song folders except via the
optimizer (its copy in `.stepcraft-optimizer`, and `.stepcraft-originals` when a copy
replaces a pack); its own data (cache, scores) lives in the config dir.

### StepStream's own song tags
Facts about a song that StepMania has no tag for go in the .ssc or .sm itself, so they travel with the song:
- They are ordinary tags in the song's header, before the first `#NOTEDATA` or `#NOTES`. One tag per fact, and
  every name starts with `STEPSTREAM`.
- StepMania and ITGmania skip .ssc header tags they don't know (checked in their loaders, Dec 2026); OutFox is
  expected to do the same (its source isn't public). Saving a song in their editors drops the tags.
- They never change the steps, so scores and step hashes stay the same.

| Tag | Value | Meaning |
|---|---|---|
| `#STEPSTREAMLYRICS` | `YES` or `NO` | Whether the music has words in it, sung or spoken. Wordless voices don't count. Missing or anything else: unknown. |
| `#STEPSTREAMPRESETS` | `beat=preset` entries with commas between | Visualizer presets to show from those beats on. An empty name goes back to the usual rotation. See "Presets a song asks for". |

### Lyrics and menu music
Lee, Dec 26: "I should never have songs with lyrics in the menus." So when the game picks the music in a menu
itself, it goes by `#STEPSTREAMLYRICS`:
- Player select music only plays songs marked `NO`, the last song played included. With no such song in the
  library it stays quiet.
- Group list previews and the jukebox play songs marked `NO` when the list they pick from has any. When it has
  none (other packs carry no tag) they play unmarked ones, which may turn out to have words. They never play a
  song marked `YES`; with nothing else to pick they stay quiet.
- A song a player highlights still previews, whatever its tag says, as do the songs Up Next offers. The Random row
  and R3 still pick from every song.

### Songs in the download
Lee, Dec 26: "let's include our songs we did in the main download".
- `StepStream-<os>-<arch>.zip` is the game with the StepStream Song Pack in `STEPcraft/Songs/`; it is the file
  people are sent to. `STEPcraft-<os>-<arch>.zip` is the same without the songs, and is what
  the updater fetches (older versions look for that name too), so an update doesn't download 32 MB of songs
  each time. The updater leaves files alone that a new version doesn't have, so the songs stay; deleting the `Songs`
  folder removes them for good. Someone who updates an older install doesn't get the songs by updating.
  The Batocera zips have the songs too.
- The game reads `Songs` beside the program after every other song folder (`assets::included_songs`), so a
  player's own copy of a song wins and the other is hidden as a duplicate. Settings > Songs lists it as "Songs that came with
  StepStream", without buttons. The optimizer only offers the player's own folders.
- The songs come with the release download, not as a separate release (Lee, Dec 26: "include the songs with the
  release download, not separate"). They live in their own public repository, `leecyrille/stepstream-songs`, which
  `release.yml` checks out; it stops if a song is incomplete. The `Songs` workflow checks the same without a release. A
  release takes the newest songs there, so changed steps or a new song only need a push to that repository. Keep the
  song folders' names: scores go by them.
- They have their own repository because the music isn't MIT, and to keep this one small. The README links to it, says
  the songs were made with Suno and that people are welcome to use them (Lee, Dec 26).
- The steps are MIT; the music and pictures aren't, because Suno's terms still apply to them. People may share and
  edit them, use them in videos and their own games, and sell them, all without asking (Lee, Dec 26), with the credit
  "PactoTech. Made with Suno." AI training isn't allowed, because of Suno's terms. Both licences are in `StepStream Song Pack/LICENSE.txt` in the songs' repository.
- Settings > Songs > "Find more songs" opens `docs/SONGS.md`, a list of places with song packs. Links only:
  StepStream doesn't ship those packs or claim any connection. An empty song list says where to add songs.

## Interface resolution
Screens are laid out on a 1920x1080 canvas, but everything on them is drawn at the
display's own resolution (Lee, Dec 2026: "keep everything crisp"):
- Text: letters are rasterized at the size they have on the screen and placed on
  whole screen pixels; only their positions come from the canvas. Text that is
  growing or shrinking scales smoothly instead. Halos blurred over 4 px or more are
  made at canvas size and stretched (no visible difference, 8x less work at 4K).
- Boxes, rounded corners, outlines, triangles and slanted bars are computed per
  screen pixel in the shader with smooth edges, not stretched pictures.
- Note skins are baked for the display (128 px per note at 1080p, 192 at 1440p, 256 at
  4K), and again if the window grows. The letter atlas is 4096 px instead of 2048
  above 1.25x.
- `--screenshot-path` pictures are what is on the screen, pixel for pixel. Recordings
  and clips stay 1920x1080.
- Except on Linux on the Low tier, and on a Raspberry Pi 4 or older on any tier, full screen on a display bigger than
  `settings.video.resolution`: the game draws at that resolution. SDL switches the
  display's mode, or on Wayland has the compositor stretch the picture.
- Song pictures are kept at up to 1920 px and background videos at 720p. The
  visualizer has a resolution of its own (see "Visualizer quality").

## Backgrounds and visualizer
Song background image/video, or a projectM visualizer (MilkDrop-compatible, C++,
LGPL-2.1), dynamically loaded and optional so StepStream stays MIT. PC (High tier)
only; Pi and Fire TV use static images. Default to a curated set of lighter presets.
Video backgrounds (High tier, unless `video.song_background = visualizer_only`):
- The song's video is the first `#BGCHANGES` entry naming a video file in the song
  folder (starting at its beat, played at its rate), else a `#BACKGROUND` that is a
  video, else the first video file in the folder (by name). Other `#BGCHANGES`
  entries (BGAnimations, images, later changes) are not played.
- Decoded by FFmpeg run as a separate process (never linked; found like the pack
  optimizer finds it: `STEPCRAFT_FFMPEG`, next to the executable, `PATH`) into raw
  RGBA at 1280x720 (cropped to cover 16:9) and 30 fps, looping (`-stream_loop`)
  when shorter than the song. A worker thread tone-maps each frame with the
  background brightness (the same curve as images, via look-up tables) and passes
  it through a 3-frame queue; each frame the screen uploads the newest frame due at
  the song clock: late frames are dropped (when far behind, every other frame skips
  the tone map so the decoder catches up), early ones held, so it never drifts.
- A video that starts within 1 s of the music shows its first frame through the
  lead-in; one starting later shows the fallback until it starts.
- Leaving the screen kills and reaps FFmpeg. Missing FFmpeg (logged once per run)
  or a video that won't decode (logged per song) shows the fallback: the
  visualizer, or the image in `videos_or_images`.
- `#BACKGROUND` videos are not used as the wheel's backdrop image.

Darkening is computed, not a flat dim: backgrounds go through a tone-map post pass
(lower exposure/gamma, saturation kept, blacks crushed) so they read dark and rich
instead of faded. The background brightness setting drives that pass.

How it works (`crates/stepcraft/src/visualizer/`):
- projectM 4's C API is opened at run time with `libloading` (never linked, no
  projectm-rs build dependency): `projectM-4.dll` (or `libprojectM-4.dll`) next to
  `stepcraft.exe` on Windows, `libprojectM-4.so` / `.so.4` next to the binary on
  Linux; `STEPCRAFT_PROJECTM=<file>` overrides the path. projectM 4.2 finds
  OpenGL by itself; a 4.1 DLL that a user puts there reaches it through GLEW, and
  then StepStream calls `glewInit` of the `glew32.dll` it loaded on the render thread.
- projectM draws with OpenGL; the renderer is wgpu. A hidden SDL OpenGL 3.3 core
  window and context are made on the main thread and handed to a `projectM` thread
  that renders at the quality plan's size (see "Visualizer quality" below) into the
  window's back buffer, reads it back
  asynchronously (a ring of pixel buffer objects with fences, so no thread waits on
  the GPU) and writes the newest frame straight into a mapped wgpu upload buffer
  (`stepcraft_render::FrameStream`); the main thread only queues the GPU's copy into
  a texture and draws it covering the canvas. Preset
  loads (shader compiles) happen on that thread, so they never hitch a song.
- Audio: the mixer copies each output block (before the master volume) into a
  lock-free ring (`stepcraft-audio` `PcmTap`); the projectM thread feeds what
  arrived since its last frame to `projectm_pcm_add_float`. On the wheel that is the
  song preview, in a song the song (plus menu sounds and assist ticks).
- Fallback to the built-in line stand-in, logged once, never a crash: Low tier,
  `video.visualizer = "built_in"`, no library, no preset folder or no loadable
  preset (folders are looked at again every 10 s), the renderer itself on OpenGL
  (two GL users on one thread), no OpenGL 3.3, a failed `glewInit`, the thread
  failing or panicking, or 15 s of only black frames (a driver that won't draw
  into hidden windows). Nothing shows until the first lit frame arrives.
- Wheel: the visualizer replaces the song's dark background (darker than in a
  song, so the list reads). Song: behind the notefields per `video.song_background`.
  It runs only while a screen shows it (paused elsewhere).
- Neon glow from the visualizer (Lee, Dec 24): on the wheel, the selected row's glow and
  outline (songs and groups) take the visualizer's colours, the lower-left glow from the
  frame's lower-left half and the upper-right glow from the other half. Each is the
  half's strongest hue, not its average, and follows in about 0.35 s without jumping.
  It is always neon: brightest channel at least 85%, saturation at least 60%, perceived
  brightness at least 30% (blue gets some white). Where the picture has no colour to
  take (black, grey, white), and with the line stand-in, it fades to the theme's pink
  and cyan. `visualizer/tint.rs`.
- Logo colours (Lee, Dec 24): on the wheel, the visualizer (or the line stand-in) turns
  to colours picked from the highlighted song's logo (the art its row shows; for a pack
  its banner, or the main colour of each banner in its collage; StepStream's pink, violet
  and cyan where there is no art). Not an average: pixels are grouped by hue into up to
  four colours, each kept as a gradient from its darker to its lighter shades, and small
  accents count for more than their area. Black, grey and white only count when the logo
  has nothing else (then it is silver). Each spot of the picture takes one of the colours,
  by its own hue and its place on the screen, and keeps about its own brightness; the
  colours move slowly round the screen (a turn a minute).
  Moving the highlight jumps to the new logo's colours (0.14 s, so racing through the
  list flows instead of flashing; a logo not loaded yet keeps the last one's). They hold
  12 s at 92%, then drift back to the visualizer's own over 25 s. The neon glow above
  follows. Not in songs or on Results. `logo_colors.rs` (picking and timing),
  `stepcraft-render/src/logo_tint.rs` and `logo_color` in `sprite.wgsl` (drawing).
- Tone map: `stepcraft_render::ToneMap` (exposure b^1.5, gamma 1 + 0.6(1 - b),
  black point 0.03(1 - b), saturation 1 + 0.35(1 - b), in linear light). Still
  images get it once on the CPU at load. The live backdrop is drawn between
  `Frame::begin_tone_layer(tone)` and `end_tone_layer()`: into an offscreen canvas
  (1920x1080, or as big as the visualizer frame in it, up to the screen's size)
  composited through the same curve in a shader (`fs_tone`), so projectM frames
  and the line stand-in are darkened per pixel every frame. Brightness b: the
  preset's background brightness; projectM uses 0.7 b in songs and 0.75 x 0.7 b on
  the wheel (presets are brighter than song art); the stand-in lines are as
  designed at the default 0.5 and above and darker below.

Presets: MilkDrop `.milk` files are user-installed (their licences are unclear,
so none ship but our own, see "Presets a song asks for"): anywhere under `<config>/Visualizer/` or a `Visualizer` folder next
to the executable. Images for presets are found in any folder below those; projectM only
gets the folders that hold images, because it searches them again for every preset that
uses one (0.6 s each with 9,795 presets in the way).
"Curated" (default) uses the names in a `curated.txt` at either folder's root (one
per line: a file name with or without `.milk`, a path below the folder, or
`Folder/` for a whole folder; `#` lines are comments), or without one the lighter
half (smallest files: fewer custom shapes, waves and shaders, so cheaper to
render). The projectM "Cream of the Crop" pack drops straight in. Training runs have a list of
their own ("Behind the lessons"). Settings (Settings
> Display, and MCP via the config API):
- `settings.video.visualizer`: `projectm` (default) or `built_in`.
- `settings.video.visualizer_presets`: `curated` (default) or `all`.
- `settings.video.visualizer_shuffle`: random order without repeats (default) or
  name order.
- `settings.video.visualizer_preset_seconds`: 5-600, default 30 (2.5 s blends).

### Presets a song asks for
Lee, Dec 26: "Can we add info to influence the visualizer, without breaking stepmania compatibility? Is there a
train style preset we can trigger a few times in the song?"

`#STEPSTREAMPRESETS` in the song's header ("StepStream's own song tags") lists `beat=preset` entries with commas
between:

```
#STEPSTREAMPRESETS:128=Train,
160=,
256=Train tunnel,
288=;
```

- From that beat on the visualizer holds that preset, until the next entry. An empty name goes back to the usual
  rotation. Entries can be in any order. A preset name with a comma in it can't be used.
- Names work like a line in `curated.txt` (a file name or a path below the preset folder, with or
  without `.milk`). The player's own presets come first, then the ones that come with the game. A name nobody has changes
  nothing.
- It follows the song's position, so practice loops, rewinds and song speed all land right. Blends take 1 s and
  start 0.5 s early, so the picture is half there on the beat.
- A combo milestone doesn't switch away from it. One too heavy for the computer is drawn lighter, not skipped.
- It shows wherever the visualizer would: not over a song's video, not with `visualizer = "built_in"` and not on
  the Low tier. Without any presets of the player's own, the song's still show, with the line stand-in between.
- Our own presets are in `assets/visualizer/presets` (MIT, drawn for the game), and only show when a song asks:
  **Train** (a steam train from the side; steam and lamps follow the bass) and **Train tunnel** (the view from
  the cab). Useful Engine uses both.
- Code: `preset_cues` in `stepcraft-chart/src/song.rs`, `presets::named` and the cue in `visualizer/worker.rs`.

### Holding the frame rate
Lee, Dec 2026: "we really need a lock on the 60FPS", at the display's own rate up to 120 and beyond.
`crates/stepcraft/src/pace.rs`, `settings.video.auto_detail` (Settings > Display > Hold the frame
rate, on by default). The target is `target_fps`, at most the display's rate with vsync on.
- Keep awake (ARM Linux only): a thread in the kernel's idle class spins while a song plays or someone
  uses the menus (20 s after the last input), so the processor's clock doesn't drop between
  frames. From the start on a Raspberry Pi 4 or older, elsewhere once a song runs slow. Not with
  the `performance` governor. Nothing on the system is changed.
- Step down: 3 seconds under 97% of the target out of 5 take one step, with 2 s to settle after each.
  First keep awake; then the song's video stops; then the visualizer is drawn at half the width and height with
  half its frame budget; then no visualizer or video, as on the Low tier. Notes, judging and timing are
  never touched. Recordings don't step down.
- A step lasts for the song. The second song to need one makes it stay, saved in
  `<config>/performance.json` for that GPU, screen size, frame rate and game version; a new version
  tries everything again. "No videos" is remembered apart from the visualizer's steps.
- The log (debug) says every 5 s how many frames came late and the longest one.

### Visualizer quality
Decided with Lee (Dec 2026); the reasons are kept in
`crates/stepcraft/src/visualizer/quality.rs`.
- Gameplay is never degraded: only the visualizer gives way.
- Frame budget: one projectM frame may take a third of the frame period at the
  target frame rate. `settings.video.target_fps`: `display` (default, the
  display's refresh rate), `60`, `75`, `90`, `120`, `144`.
- Its own render size, apart from the interface's (see "Interface resolution").
  `settings.video.visualizer_resolution`: `auto` (default), `2160p`, `1440p`, `1080p`,
  `720p`, `540p`. Auto picks the largest size, up to the window's, where at most 30%
  of the presets are over budget (more than that means the machine is slow for that
  size). Above 1080p it also needs the benchmark's word that copying a frame of that
  size out of OpenGL fits in the same budget; without a
  benchmark it stays at 1080p or below.
- Heavy presets (`settings.video.visualizer_heavy`): `auto` (default) shows a lite
  version (every other frame, one size smaller) and leaves a preset out only if even
  that misses the budget; `skip` leaves every heavy preset out; `keep` shows all.
  Preset files are never edited.
- Costs: measured live with GPU timer queries per preset and size (kept in
  `<config>/visualizer-costs.json`, per GPU), else the shipped reference table
  `assets/visualizer/preset-costs.csv` (every Cream of the Crop preset at 540p on an
  RTX 2080 Ti) scaled by this machine's factor per size. Costs measured with an older table
  (`COST_TABLE`, bumped when the shipped projectM changes speed) start over; the time to copy a frame out is kept. A preset that runs over
  1.5x the budget while showing is re-planned at once.
- Benchmark: offered on the first run on a GPU ("Tune the visualizer for this
  PC?", Run it now / Later) and again when the largest useful size or the cost table changes; Settings
  > Display "Benchmark visualizer" any time. It runs `stepcraft visualizer-bench
  --calibrate` as a child process (24 presets from cheap to heavy at every size from
  540p to the display's, and the time to copy a frame of each; under a minute) while
  the game's visualizer pauses.
- Measured on the RTX 2080 Ti: median preset 0.36 ms a frame at 540p, 2.2% over a
  60 fps budget, 0.3% over twice that; 540p to 1080p costs the median preset 1.6x
  (projectM 4.2; with 4.1.8 it was 0.49 ms, 9.7% and 1.1%).
- `settings.video.fps_warning` (default on): during songs a small "NN FPS · target
  NN" tag shows top-left after two slow seconds and goes after three good ones.

### Standalone visualizer
`stepcraft visualizer` (started by the small `stepcraft-visualizer` program next to
the game, so the release barely grows) shows projectM full screen listening to the
computer: before it starts it asks for the sound (Everything, what the speakers play
via WASAPI loopback on Windows, microphones and line in, or any mix of devices) with
a Remember box (`visualizer_app.remember` / `visualizer_app.sources` in the machine
settings; `--pick` asks again). Esc closes it. Moving the mouse more than 10% of the
screen width within 5 s shows a bar with the SOUND menu, the VISUAL menu (Random, or
hold any one preset) and a close button; it hides 10 s after the mouse stops. Here
projectM may use 80% of the frame.

Shipping (Windows): `projectM-4.dll` (LGPL-2.1, built with Visual C++ and
its runtime linked statically, so it needs only Windows' own DLLs; a mingw-w64 build
needs about 1.5x the CPU time per frame) goes
next to `stepcraft.exe` as a separate file, with `LICENSE-projectM.txt` (the LGPL-2.1
text) and `README-projectM.txt` (version and source). It is an unmodified development
version of projectM 4.2, pinned to one commit in `packaging/projectm/build.sh`, which
builds it for Windows and Linux; every release carries that commit's source as
`projectm-*-src.tar.gz`. Why not a release (Lee, Dec 2026): 4.2 isn't out yet, but it
needs less than half the GPU time of 4.1.8 and frees the memory 4.1.8 leaks on every
preset. Move to the 4.2.0 tag once it exists. Users may replace the DLL with their own projectM 4 build
(the LGPL's relinking right: StepStream only uses the public C API). The exe never
links it, so StepStream stays MIT; leaving the DLLs out just gives the built-in
visualizer. See `NOTICE`.

## Menu sounds

A family of clean stock sounds (Kenney's Interface Sounds, CC0, in
`assets/sounds`): a light click when moving (cursor, song, difficulty, group,
scroll wheel and spinner, at most one click per 35 ms so ripping through the
wheel doesn't buzz), a thunk on select / Start / a click, and a softer sound
on Back / right click. One sound per frame at most. Every menu plays them,
the launcher included; the move click plays at full gain because it is so
short. They never play in a song,
on the pause screen or in the offset tester. Volume:
`settings.audio.menu_sound_volume` (percent, default 80, 0 = off; Settings >
Audio). Files named `move`, `select` or `back` in `<config>/Sounds` replace
the shipped ones.

Mines: a hit mine plays an explosion (`mine.ogg`, qubodup's Synthesized
Explosion `synthetic_explosion_1` at its full 1.2 s, CC0; at most one per frame, full volume, not tied to the
menu sound volume) and flashes its lane in the Miss colour. A `mine` file in
`<config>/Sounds` replaces it. The mixer's output limiter turns the mix down for a moment
when an effect and a loud song together pass full scale (80 ms release) instead of
clipping it. Mines are parsed, drawn (the skin's mine),
judged (hit when the panel is held as the mine passes) and scored (life -0.16,
dance points -8 ITG / -2 DDR, EX -2), with "mines hit / avoided" counted.

## Names
The game was called STEPcraft before December 2026. People see StepStream everywhere;
these keep the old name, because installs, scores, links or older versions depend on it:
- The data folder: `%APPDATA%\STEPcraft`, `~/.config/stepcraft`, and on Batocera
  `system/configs/stepcraft`, `roms/stepcraft` and `roms/ports/.data/STEPcraft`.
- The release files the updater and the Batocera installer fetch (`STEPcraft-<os>-<arch>.zip`,
  `STEPcraft-batocera-<arch>.zip`) and the `STEPcraft/` folder inside every zip: older versions look for
  exactly these to update.
- `stepcraft.exe` / `stepcraft` and its companion programs: shortcuts and front ends
  start them by name. Also the crates, `STEPCRAFT_*` variables, `.stepcraft` bundles,
  `stepcraft-mcp`, the shortcut file names on Linux and the sACN source name `STEPcraft`.
- The STEPcraft Starter songs download.

The GitHub repository was renamed to `leecyrille/StepStream` in December 2026. Versions released
before that still ask for `leecyrille/STEPcraft`, and GitHub redirects them. Never create a
repository with the old name: that would end the redirect, and their updates with it.

An update adds the `StepStream ...` launchers beside the game and leaves the
STEPcraft ones in place: they still work, and shortcuts may point at them. The same goes
for shortcuts and front-end logos made earlier.

## Branding
Brand art lives in `brand/out` (DesignCraft exports; the sources stay on the
designer's PC):
- `StepStream-logo.png`: the wide logo (arrows, "STEP", the pink script "stream" in the
  rounded pink-bordered dark frame). In the launcher's header (84 px), big on the Style screen; small
  (about 46-56 px tall, full opacity, never tinted) at the right end of the Settings
  title line and the Results header, in the song wheel's bottom-right corner next to
  the in-song hint, and above the title of the pause card. Never on the playfield
  itself (notefields, HUD, song backgrounds).
- `icons/StepStream.ico` (16-256 px) and `icons/StepStream-icon-1024.png`: the app icon
  ("STEP" over the pink "stream" in the same rounded square). `build.rs` embeds the ICO
  in `stepcraft.exe` as icon 1 with version info (product name StepStream, the crate
  version), using `windres` (mingw-w64, also when cross-compiling from Linux) or the
  Windows SDK's `rc.exe` (MSVC). SDL takes the exe's icon for the window on Windows;
  elsewhere (or an exe built without a resource compiler) the window icon is the
  PNG at 256 px.
- `icons/favicon.ico` and `icons/StepStream-favicon-1024.png`: the four arrows alone in
  the same square, for web pages and other tiny uses.
Shortcuts: Windows `.lnk` files take the exe's embedded icon (`stepcraft.exe,0`);
Linux `.desktop` files point `Icon=` at the app icon installed as a 256 px PNG next to
the config (`stepcraft.png`).

## Linux and Batocera packages
Built on Ubuntu 22.04 (glibc 2.35 floor) for x86_64 and aarch64: by
`.github/workflows/linux.yml` on every PR and push to main (workflow artifacts,
plus a smoke test), and by `.github/workflows/release.yml` for releases (see
"Updates"). SDL3 and
libopus are built from source and linked statically; SDL loads X11 / Wayland /
ALSA / PulseAudio / PipeWire / udev at run time, so the only hard runtime
libraries are glibc, libasound and libgcc. projectM 4 (same commit as Windows) is
built from source as one file, `libprojectM-4.so` (no soname links, so zips and
SMB shares can't break it), with libstdc++ linked into it and hidden (Mesa drivers
load the system's libstdc++, and mixing the two crashed projectM at start up to
0.3.0; `linux.yml` draws a preset on software OpenGL to catch that).
Packages:
- `STEPcraft-linux-x64.zip` / `STEPcraft-linux-arm64.zip` (`scripts/package.sh`,
  the zip the in-game updater installs): `STEPcraft/` with `stepcraft`, the
  `StepStream Locked` / `StepStream Unlocked` launchers, `stepcraft-pack-optimizer`,
  `stepcraft-visualizer`, `libprojectM-4.so`, `assets/`, `fonts/`, `images/`,
  licences (`LICENSE`, `NOTICE`, and `THIRD-PARTY-LICENSES.txt` for the libraries compiled
  in, made by `scripts/third-party-licenses.py`). Config in `~/.config/stepcraft`. (v0.1.0 had `.tar.gz` packages
  instead.)
- `STEPcraft-batocera-<arch>.zip` (`packaging/linux/package.sh`): the contents of `/userdata/roms/ports`:
  `StepStream.sh`, `StepStream (Unlocked).sh`, `StepStream (1 Pad + Profiles).sh`,
  `StepStream (2 Pads + Profiles).sh` and three `StepStream (Kiosk ...).sh`, a `.keys`
  file for each but the kiosks (evmapy: Hotkey + Start sends SIGTERM, which SDL turns into a
  normal quit), and the game in `.data/STEPcraft` (hidden from EmulationStation).
  The launcher sets `STEPCRAFT_HOME=/userdata/system/configs/stepcraft`, adds
  `--songs /userdata/roms/stepcraft` (created if missing) and
  `/userdata/roms/stepmania` when present, sets `DISPLAY=:0.0` only when neither
  `DISPLAY` nor `WAYLAND_DISPLAY` is set (LabWC images run Wayland), and restores
  the binaries' execute bits (lost when copied over the share).
- `packaging/batocera/install.sh` (one command over SSH) picks the zip for
  `uname -m`, swaps in the new game folder, keeps songs and settings, and by default adds the
  starter songs (only into an empty songs folder)
  and Cream of the Crop presets into `<config>/Visualizer/cream-of-the-crop`
  (`--no-songs`, `--no-presets`, `--version TAG`). It unzips with Python so
  Windows-made zips (backslash paths) extract correctly.
User steps: docs/BATOCERA.md.

**Tested on a Raspberry Pi 4** (4 GB, Batocera 43.1, Dec 2026; CPU overclocked to 2.1 GHz and
GPU to 750 MHz, so a stock Pi is slower; passively cooled in a FLIRC case). Vulkan (V3DV) through sway.
60 Hz at 1080p also ran on the real output into a NanoKVM; the rows below used a stand-in
display (an EDID given to the kernel for the unused HDMI port), so the frames went through the real
display output. High, built-in visualizer, fps:

| | before | now | now, vsync off |
|---|---|---|---|
| Song, 720p60 / 75 / 90 / 120 | 59 / - / - / 77 | 60 / 75 / 90 / 119 to 120 | 211 |
| Song, 1080p60 | 34 | 60 | 120 |
| Song wheel, 1080p60 | 27 to 39 | 57 (with loading) | 90 |
| Launcher, 1080p60 | 27 to 43 | 58 (with loading) | 85 |
| Song wheel / launcher, 720p120 | 79 / 90 | 108 / 114 (with loading) | - |
| Song with a 720p video, 60 / 120 | - | 60 / 105 to 113, then 120 without it | - |

"Before" mixes builds of the same day. About 230 MB of memory, 50 C at most in runs of up to a
minute, never throttled. projectM doesn't start: the driver
offers OpenGL 3.1 and projectM wants 3.3. Forced with Mesa's version override it draws
properly, at about 15 ms a frame at 540p, which took songs to 28 fps and the wheel to 16
at 720p, so the built-in visualizer stays the right one there. (That driver also
answers GPU timer queries with 0, so the quality plan would think every preset is free.)

What made the difference, for the next slow GPU: the processor's clock dropping between
frames (see "Holding the frame rate"); the tone layer drawn at canvas size on a 720p screen; one
shader for everything, where each branch costs on every pixel (now one for pictures, one for
boxes, one for leaning panels, one for the rest); big rounded cards shading their whole middle as an
edge; leaning panels shading the empty corners beside them.

**Tested in VMs** (Dec 2026, VirtualBox, x86_64, a simulated Xbox 360 pad): Batocera 43.1 and an
Ubuntu 26.04 desktop (GNOME on Wayland). What was covered is listed in the README. A virtual
machine says nothing about frame rates, audio latency, real pads or real graphics drivers.
Tips for doing it again: a VirtualBox sound card on the null driver never moves its clock, which
hangs EmulationStation (load `snd-aloop` in the guest instead); the guest's `vmwgfx` driver
crashed in the kernel once in several runs, freezing the picture; Ubuntu only got past its boot
screen with 3D acceleration off.

## Locked and Unlocked launchers
One launcher UI, two shortcuts with the same icon and logo:
- **StepStream Locked** (everyday play): picking the play mode and profiles only. No new preset,
  no settings, no edit. Runs `stepcraft --locked`.
- **StepStream Unlocked**: the same screens plus a "New profile" slab at the end of the
  one-player row, Edit / Delete buttons there for the mouse (hold Start also edits) and a
  Settings button in the header, reached with Up (controls, audio/video, offset tester, library, pack optimizer, edit/delete
  presets). Runs `stepcraft --unlocked`.
Release folders ship both ready to double-click, with no typed flags:
`StepStream Locked` and `StepStream Unlocked` (`.exe` on Windows, with the app
icon), copies of one tiny launcher (`src/bin/stepcraft-launcher.rs`) that starts
the game beside it with `--unlocked` when its file name says "unlocked", else
`--locked`, passing other arguments on (on Linux it `exec`s the game). Updates
replace them along with the game. `stepcraft shortcuts` still adds Start menu /
applications menu and desktop entries pointing at `stepcraft --locked/--unlocked`.
The in-game Unlocked screens replace the separate Tauri GUI; everything stays reachable
from MCP too.

## Launchers for one and two pads
**StepStream 1 Pad + Profiles** and **StepStream 2 Pads + Profiles** (Lee, Dec 26: "like the
more unlocked versions, but adding profiles", "hiding the 3 and 4 pad things"): Unlocked
(`--unlocked --pads 1` or `2`) for a machine that never has more pads. `--pads` works with
`--locked` and `--kiosk` too. Code: `crates/stepcraft/src/pads.rs`.
- 1 pad: Solo only, so the game opens on the profiles. 2 pads: Solo, Doubles and 2P (2P
  DOUBLE needs four pads). `launcher.hidden_modes` can hide more; if it leaves nothing, all
  of these show.
- Settings show players 1 and 2 only: note skins, player colours, default speeds, the
  controls' mapping slot, what a controller can be set to, the lights' picture. What is saved for players 3 and 4 stays.

## Kiosk
A public cabinet where whoever walks up plays as Guest (Lee, Dec 26: "an executable to jump
into guest mode for kiosk setup cabs", then "3 executables"). Full screen unless
`--windowed`. Code: `crates/stepcraft/src/kiosk.rs`.
- **StepStream Kiosk 1 Pad** (`--kiosk --pads 1`): Solo only, opens right on the song wheel.
- **StepStream Kiosk 2 Pad** (`--kiosk --pads 2`): "How many players?" with Solo, Doubles and 2P.
- **StepStream Kiosk All Pads** (`--kiosk`): "How many players?" with every play mode.
- The launcher decides the play modes; `launcher.hidden_modes` doesn't count. The cursor
  starts on `default_mode` where it is offered. Start goes straight to the song
  wheel with everyone a Guest. "The start" below is the wheel with 1 Pad. No profile pickers, also when Guest is hidden in
  Settings, and always the modern menu.
- Every return to the start screen is a fresh start for the next players: Guests back at
  C150 with normal modifiers, song speed 100%, the wheel from the top, stage 1. (Outside a
  kiosk a Guest's changes last until the game closes.)
- No pad or controller button closes the game. What quits elsewhere (hold Back, Back + Start)
  goes back to the start; on the start screen it does nothing. The owner closes it with
  Alt+F4 on a keyboard, and opens StepStream Unlocked for Settings.
- Nobody there: after `launcher.kiosk_idle_seconds` (default 60, 0 = never; Settings > Game
  menus > "Kiosk starts over after") without a press it goes back to the start. The last 10 s
  count down ("STILL THERE?"); the press that answers does nothing else. With 1 Pad the time runs only
  once somebody has pressed something, so an unused cabinet stays on the wheel (and its
  jukebox) without countdowns. A running song
  doesn't count: it pauses by itself after 10 s of missed steps, and the time runs from
  there. Five minutes without one press ends anything.
- The owner's things stay out of reach: no favoriting (the owner's Favorites still show) and
  no player profiles on the wheel's menu, no visualizer benchmark offer, no update notes.
- The release folders have the three (`.exe` on Windows): the same small launcher under
  names with "kiosk" and "1 pad" or "2 pad" (neither: every play mode; "profiles" or
  "unlocked" without "kiosk": `--unlocked`). Batocera has
  `StepStream (Kiosk 1 Pad).sh` and so on, without `.keys` files so Hotkey + Start isn't set
  up for them. `stepcraft shortcuts` adds shortcuts for every launcher.

## Mouse
The whole interface works with a mouse: click tiles, mode arrows, buttons, wheel rows;
all settings screens are mouse-friendly. The scroll wheel rips through the song wheel
(accelerating with scroll speed). A specific mouse/trackball can be mapped by VID/PID
(raw HID) to song-wheel spin, with an adjustable speed, so a trackball spins the wheel
like an arcade spinner. Other mice keep normal behaviour. In Locked mode the mouse can
still pick presets and songs but can't reach settings. In a song the mouse does nothing,
except in a practice (see "Practice a section").
Click and hold (Lee, Dec 20) repeats like a held key: after 0.4 s every 0.15 s,
speeding up to every 0.03 s. Only things that step take repeats: ◀ ▶ steppers in
Modifiers, the preset editor and Settings (where long holds jump in bigger steps), the
wheel's group arrows, and wheel rows above or below the selection (which keep
scrolling that way). Buttons that open, start or confirm never repeat.
The song wheel's selection grows and shrinks smoothly: the scroll eases with a
critically damped spring, the row size is eased, glow and ring cross-fade, and text
at in-between sizes is drawn scaled from the next whole pixel size instead of stepping
a pixel at a time.

## Launchers
Preset (a profile): name, speed mod (xN/CN/MN), min / nominal / max difficulty, when you
fail, difficulty Fixed / Adaptive, plays with Dance pad / Keyboard, background brightness.
A new profile only needs a name.

### Two sides
Lee, Dec 26: "one profile with both modes", and "xbox controllers and gamepads like that
fall into keyboard results". A profile is a person, with a dance pad side and a keyboard side.
Each side has its own speed, levels, Fixed / Adaptive, note skin, FAST / SLOW and mods, its own
learned skill, bests and training. The name, what happens on a fail, the background and
the play totals are shared. Code: `stepcraft-config/src/sides.rs` (what is saved),
`stepcraft/src/sides.rs` (which one is in use), `stepcraft/src/pressed.rs` (what a song was
played on), `screens/results/side.rs` (the question).
- In `launchers.toml` the preset's own fields are the side in use, `play_style` says which one
  that is, and `[launcher.other_side]` holds the other. A profile starts with one side; the
  other appears, as a copy, with the first song played on it.
- **What counts as what**: devices with the dance pad role are pads. Everything else is the
  keyboard side: keyboards, Xbox controllers, other gamepads, and arcade encoders. Settings >
  Controllers & mice can make any device a dance pad.
- **Which side is in use**: the one picked in the player list, where the profile has an entry for
  each side. The game never switches by itself, whatever is pressed in the menus or in a song
  (until Dec 26 it followed the presses, but a keyboard couldn't switch back while a dance pad was
  connected). `play_style` remembers the side used last, for the entry the list opens on.
- **Where a result goes**: to the side of the device with most of the player's presses in that
  song, whatever side was picked. The song was still played with the speed and mods of the side
  picked. A side the profile doesn't have yet is added, and with it the second entry.
- **The question**: when that isn't the side picked, Results says "Saved to your keyboard side"
  and asks: Switch to keyboard / Stay on dance pad / It was a dance pad (the last one only for
  keyboards and controllers). Back, or no answer, stays; in Nonstop the countdown goes on. After
  "Stay" it isn't asked again until players are picked again. When the side is right but the
  device was said to be a dance pad before, it asks That's right / It was a dance pad. How long
  the arrows are held is never a reason to ask: many people hold the keys down between steps.
  "It was a dance pad" moves the result with its
  bests and what the skill learned from it, and gives the side it leaves its earlier bests
  back. The plays log keeps the side it was first saved to.
- **Homemade pads** (Lee: a gutted gamepad or an Arduino as the encoder, or an encoder in
  keyboard mode "is not too uncommon"): once a device was said to be a dance pad three times
  in a row, its results go to the side picked, without a question on the dance pad side and
  with one on the keyboard side. Only presses that must be fingers move a result from the
  dance pad side to the keyboard side, and Results asks about that. One "it was a keyboard"
  (any other answer than "It was a dance pad") starts the count again. Answers are in `side-answers.json`.
- **Only fingers**: a median press of 110 ms or less on steps with at least 280 ms until the
  next one, holds left out, with at least 40 such steps. Longer presses say nothing, because
  feet and fingers both do that: Lee's first two logged keyboard songs had medians of 225 and
  218 ms. The numbers are an estimate by Claude Opus 5.6 (Dec 26, 2026) without a single
  logged play on a dance pad, and are only used for the devices above. Check them against
  `replay.presses` once there are plays of both kinds. How far
  off the hits were doesn't help: Lee's keyboard and pad plays spread the same.
- **Joining two profiles**: at the start of the game the picker asks "Are Sam-Pad and Sam
  Keyboard the same person?" for two profiles whose names differ only in words like Pad and
  Keyboard, one on each side. Join them / Not now (asked again next start) / Keep them apart
  (never again). The profile editor has "Join with…" for any profile set to the other side, and
  "Split sides", which makes the side not in use a profile again. MCP: `profiles_join`,
  `profile_split`. Nothing is joined without a yes. The old names still find the profile
  (`joined`), for shortcuts and the play log.
- **Backups**: before joining, splitting and the first start that sorts older bests by side,
  the config files are copied to `backups/<time>-<why>/`. Copied back with the game closed
  they undo it.
- Bests from before (no `side`) go to the side of the skill play of the same song, else
  of the one nearest in time within a day, else to the side the profile is set to.
- The traditional menu has no profiles: the bests of "Player 1".."Player 4" are kept by side
  too, and the side is the one of their last song.

### Profiles and the learned skill
A preset is a player's profile (the launcher asks "Who's playing?"). It shows the
name, a tag (FIXED; ADAPTIVE; ADAPTIVE · LEARNING n/5 for its first 5 songs; PARTY for Guest), the speed and the LEARNED SKILL: FITNESS (white on the launcher, pink elsewhere)
and TECHNICAL (yellow on the launcher, cyan elsewhere) on the ITG 1-20 scale ("—" for Fitness when the last song was
played on a keyboard).
- Every song that isn't autoplay and doesn't use chart-changing mods (Remove,
  Insert, holds to rolls, shuffles) stores a skill play in `profile.toml`
  (`[[players.<name>.skill]]`, the last 150 of each side): time, chart key, the chart's Overall /
  Fitness / Technical rating (`stepcraft_chart::rating` of the unmodified chart, the
  pack meter where it can't rate), accuracy (up to the fail point on a fail), failed,
  keyboard, weight and verdict.
- The stored accuracy has the song's steady offset taken out (Lee, Dec 24): the median of
  its hits (at least 20, at most 50 ms) is subtracted from every hit and the points are
  counted again, so a sitting played 30 ms late isn't read as low skill. It is never lower
  than the score, and scores themselves don't change (`steady_accuracy` in
  `crates/stepcraft/src/skill.rs`).
- Keyboard and dance pad are learned apart (Lee, Dec 24: "quite different"). Which one a play
  is, see "Two sides". A profile shows, and picks songs by, the skill of the side in use.
- Abandoned songs don't count (Lee, Dec 24): when steps go by missed for 10 s without the
  player pressing any arrow, that stretch is "away" (at most 2 s counts between two missed
  steps, so a break in the chart isn't), and a play with 25% or more of its steps in away
  stretches is abandoned. It is stored with verdict -1 (discarded), so it changes neither
  the skill nor the 15-song line and a Nonstop run learns nothing from it; Results says
  why, and MCP `skill_verdict` can still keep it. Trying and missing is never "away", and
  a player whose life ran out before (or within 1 s after) they stopped made a real attempt, which counts up to
  the fail. Scores, STEPS TODAY and the play log work as for any play. Code:
  `stepcraft-gameplay/src/away.rs`; the thresholds are estimates from the first 30 plays.
- Learned from strong moments (Lee's idea, Dec 25: "look at their performance in chunks, and
  do average of their good performance from a wide sample of strong moments"). Every play is
  cut into 6 s moments, each with the rating of a chart that is like it throughout (from its
  steps a second) and its accuracy (`stepcraft-gameplay/src/moments.rs`). The curve below is
  laid so that a quarter of the moments *of each difficulty* are above it: easy stretches no
  longer hide a song's hard ones, and a slip or a pattern read wrong hardly matters. What
  is expected of a whole song is the curve over a usual song's moments less what the player
  usually loses to weaker ones.
  - Why: whole-song scores put Lee at 10.8, so Solid went up to 11.3, but 7 of 10 charts from
    10 up were failed. Strong moments give 8.7 (Solid 7.2 to 9.2). Replaying the songs in
    order, no chart it called Solid was failed after the first two songs (0 of 11). It
    does not predict whole-song scores better: off by about 5 points, and 7 from level 9 up.
  - Moments are measured when a song ends and kept in `skill-moments.json` beside
    `profile.toml` (whose format is unchanged, so older versions still read it). Plays without
    them are measured from the play log when the game starts; the file can be deleted at any
    time. A play whose log line is gone counts by its score.
  - Songs left early count from 5 moments on, and songs whose level or speed was changed on
    the way count too, each moment at the speed it was played. A song left early or with a
    change of level saves no score, and doesn't count while tired in Nonstop; one with only a
    change of speed counts like any song (see "Song speed").
- Abilities (Lee, Dec 25: "profile a player in lots of metrics"): every step is put under
  the one thing it asks for: streams (8+ even steps), crossovers in them, bursts (4-7),
  triples, doubles, repeats of an arrow, jumps. An ability's speed limit is the steps a
  second at which 6% of them are lost (Boo or missed), about where the life bar stops
  filling, with a likely range (`stepcraft-gameplay/src/abilities.rs`). Shown on the player
  profile screen only: they don't decide the skill, the labels or the picks.
- The model (`stepcraft-gameplay/src/skill.rs`, designed in the Dec 20 rating review):
  expected accuracy is the player's *top accuracy* times a logistic of (skill - level)
  (88% at your level, 95.5% two below, 72% two above). The top accuracy is what they score
  on charts far below their level, limited by timing and not by the chart (75-100%,
  taken as 100% until their scores say otherwise). Both are fitted to the moments of the
  recent plays by recency-weighted quantile regression (Fitness ~40 songs, Technical ~30), a
  song counting as 2 minutes at most, so an easy song at the
  usual top accuracy says little and doesn't lower the skill (Lee, Dec 24; before, everyone
  was expected to reach 95%+ on easy charts, which pulled Lee from 8.5 to 5.6). Songs far off
  the rest pull less. No single song holds the skill more than
  1 level from where the other songs put it, or moves it further at once (3 levels for a
  profile's first song, 1.5 after 5, 1 from 10 on): one 94% on a 13.6 took a 9.0 test
  profile to 17.4 before. Nor is it learned more than 2.5 levels above the hardest moments
  played. It starts from the preset's
  nominal as a prior that fades over 10 songs (it was 2, and fails counted 0.6: Lee's profile stayed ~2 levels high through two fails, Dec 20). Repeat
  plays of a chart count less, near-perfect plays (98%+) at half weight, fails in full
  (accuracy up to the fail point), slowed songs or plays away
  from the usual scroll speed at half weight, songs played faster in full (Lee, Dec 25; a
  song speed also re-rates the chart by +6·log2(rate)).
  Fitness learns from at most ~3 songs' worth per local day (4 AM roll) and, after 2+
  weeks away, older plays count less and Fitness drifts down (up to 2 levels). Keyboard
  plays teach Technical only. Overall = Technical blended with Fitness, Fitness counting
  fully from about level 8.
- Training mode sets where a new player starts (Lee, Dec 25: "if they go play some songs, it
  has some decent ball park recommendations"; "if someone already has lots of songs, the
  lessons might not need to ... impact their profile as much"). The model's prior is the
  level training measured less 0.5 instead of the nominal: fully up to 5 songs, fading to
  nothing at 20, from where on the skill is exactly what the songs say. A new adaptive
  profile that has trained also gets its range from it at once, without waiting for 5 songs.
  Dance pad and keyboard apart. Nothing in the model itself changed (`trained_start` in
  `crates/stepcraft/src/skill.rs`).
- Someone else? After 20 counted songs a play more than 2.5 robust SD (MAD of recent
  residuals) from the profile's level is held, shown on Results as "LOOKS LIKE SOMEONE
  ELSE? · NOT COUNTED YET"; it counts once 3 of the next 5 plays agree. MCP
  `skill_plays` / `skill_verdict` keep or discard a play by hand.
- Adaptive profiles past LEARNING play the range round(Overall)-1 to +2 with nominal
  round(Overall) (the launcher, wheel and Up Next all use it); Fixed profiles keep
  their range. A preset with `session_only` learns from the plays since the last 2 h gap
  only. Guest has no learned skill at all ("Guest" below).
- Results' profile panel shows the expected % against the actual, the verdict band, and
  OVERALL / TECHNICAL / FITNESS for this song and the profile with ▲ / ▼ changes, plus
  the last 15 Overall values. The profile's numbers are the ones for the input the song
  was played on.
### Guest
Party mode (Lee, Dec 26: "just show all songs, not have a player score or learning, and
only show analysis on a per song basis ... random people jumping on in a jumbled order, at
mixed difficulties. Default to C150 each time the program restarts, but people can change
it"; "a system profile you don't delete. You can hide it in the options").
- Guest comes with the game. It isn't in `launchers.toml` and
  can't be edited, renamed or deleted (the config API and MCP answer that it is
  protected). Settings > Game menus > "Guest profile" (`launcher.show_guest`, default on)
  hides it from the launcher. It doesn't count as one of the player's own presets, of
  which the last can't be deleted.
- An old saved "Guest - Beginner" preset is dropped from `launchers.toml` on the first
  start; that name still finds Guest (`--profile`, `default_launcher`). A player's own
  preset called Guest becomes "Guest 2". Old plays and scores stay in `profile.toml`.
- It starts at C150 with normal modifiers each time the game starts. What a Guest changes
  on the Modifiers screen is kept per player slot until the game closes, never saved.
- With a Guest in play the wheel shows every song, whatever the other players' ranges, and
  the filter and range controls are gone. A Guest starts on the easiest chart; after
  someone picks another level, later songs start near that one for the rest of the session.
- Nothing about a Guest is a skill: no Fitness / Technical, fit faces, expected score,
  best, fatigue, profile screen or steps today. Its scores aren't saved and can't be
  records. Other players' records still show. Song play counts and the play log are
  written as for anyone.
- Results show a Guest's score as usual; the profile panel becomes "THIS SONG": how hard
  the chart was (Overall, Technical, Fitness), accuracy by quarter of the song, steps hit
  and timing. With 3 or 4 players only the parts about the profile are left out.
- Others playing next to a Guest keep their learning, bests, records and suggestions; Up
  Next aims at them. When everyone is a Guest there are no suggested songs, Up Next songs
  or Nonstop runs. In a Nonstop run a Guest never leads the choice of songs.
- Training (Lee, Dec 26: "offer the lessons in the guest mode too, but just without the
  history ... ask them if they are a beginner, intermediate or advanced, and then maybe refine
  after they play within a session"): Start on LESSONS first asks WHAT'S YOUR LEVEL? (Left/Right,
  Start; Back cancels). The answer stands for a streams limit (2, 3.8 or 7 steps a second on a
  pad, more on a keyboard) and decides which lessons are offered and how fast they start.
  Every run then corrects it, as for a profile, and what was measured replaces it. The Intro
  teaches from zero and the Assessment finds out by itself, so they don't ask; after an
  Assessment, or an Intro that showed enough, the lessons don't either. The last lesson row,
  Change level, asks again and starts over, for when someone else steps on.
- A Guest's training is only in memory (`Ctx::guest_training`), never in `training.json`, and is
  forgotten whenever the player picker opens (`Ctx::new_players`). Speed and modifiers stay
  until the game closes.

### Nonstop
Opening CRUISE, REDLINE or INTERVALS on the wheel's group list (or inside a group with
subgroups, or from the Nonstop rows at the top of any song list) starts a run of songs
picked for you. Started inside a group it plays only that group's songs (titles read
"CRUISE IN <GROUP>"); when it has played them all it goes round again (never the song
just played twice in a row, unless the group has one song). Code:
`crates/stepcraft/src/nonstop.rs`, fatigue in `stepcraft-gameplay/src/fatigue.rs`. The lead player is the one with the highest
Overall; each song is the lead's chart closest to the target, picked at random among up
to 8 songs within half a level of the best fit and never one already played this
session; other players get their own closest chart.
- Targets, as offsets from the player's session level (Overall minus 1.5 x fatigue):
  CRUISE stays near Solid (-0.5); INTERVALS cycles Comfy, Solid, Comfy, Spicy
  (-2.5, -0.5, -2.5, +1.5); REDLINE aims half a level above the best of the last 3
  songs' levels (or Overall). A song's level is the one its accuracy speaks for given the
  player's skill and top accuracy; an easy song says little, so it stays near their skill.
- Fatigue (pad profiles only, keyboard has none): three recovery pools (half-lives
  30 s, 15 min, 90 min) filled by each song's minutes, scaled by how its Fitness
  rating compares to the player's (x0.25 to x2.5), plus a bit for falling short of
  the expected accuracy on Solid or harder songs (the first song of a run doesn't
  count). Roughly 28% after one 4-minute song at your level, 60% after four. Below 15%
  is FRESH. Over 60% the next song is an extra Comfy +REST song, never two in a row.
- Songs with a change of level on the way, or left early, teach the skill only if the player
  wasn't tired (15%) when they started.
- Skill: songs count normally while fresh. Once tired (fatigue from minutes and
  intensity alone, not from scores, at 15%+), a song only counts if it clearly beats
  the profile's expectation (played 0.75+ levels above its Overall) or falls short by more than fatigue explains (1.5 levels x that fatigue,
  plus 1). So a small tired dip never lowers the profile, but a run that started too
  high still comes down; Results says so in the profile panel. After each song that
  counts, the run aims its next picks at the updated skill.
- Results in a run shows "CRUISE · SONG n", one Up Next tile (the next song) and
  Browse and Favorite (the countdown waits while either is highlighted). The next song starts by itself after 8 s: NEXT SONG IN and a big neon
  countdown in an emptying ring stand right of the tiles, jumping on each second, harder
  in the last three (Lee, Dec 23: "should be prominent"). Multiplayer's 10 s level pick
  shows the same dial over the picked song's banner. The footer's right end shows each
  player's FRESH / TIRED n% · fresh ~m min, shrunk then cut to stay clear of the hints. BACK
  ("End run") or Browse ends the run and goes to the wheel.
- The constants are first estimates (Claude Opus 5.5, Dec 2026) on the reviewed
  Fable 5.2 design; see AGENTS.md about offering a re-review.
The launcher asks for the play mode first (see "Launcher screens"). Config sets the
default mode (SOLO) and can hide modes; all are shown by default.
Preset order: easiest first (left, or bottom in a multiplayer list), then harder. Sort by nominal, then min, then
max, then speed. For speed, an xN mod counts as N × 150 (so 3X = 450 = C450); on a tie
the xN mod ranks higher. So 3X sits above C450 and 2X below it. Every preset can be edited and deleted in Unlocked
(built-ins C450, 1X and C150 included); only the last one left can't be deleted, and a
launchers file with no presets gets the 1X 3-5 preset back.
Launcher GUI (Tauri, later): presets, controls (press-to-bind), settings, offset tester
(metronome tap-along suggests offset), CoinOps export (logo PNG + 30 s autoplay MP4).

### CoinOps export
`stepcraft coinops --out DIR [--profile NAME ...] [--seconds 30] [--fps 30|60]
[--size 1920x1080|1280x720] [--song ID] [--logos-only] [--songs PATH] [--json]`, the
MCP tool `coinops_export` (runs that command) and Settings > Display "CoinOps logos
and 30 s videos" (every preset into `<config>/CoinOps`, in the background, with
`export.log`). For each preset (all by default):
- `StepStream <preset>.png`: 1200x450, transparent; the StepStream logo on the left,
  the speed mod (pink) and MIN-MAX range with the footprint (white) on the right,
  ink outlines, the layout of `brand/stepstream_brand.py` drawn on the CPU (fontdue,
  Titan One), so it needs no GPU or FFmpeg.
- `StepStream <preset>.mp4`: SOLO autoplay of a song in the preset's range (picked
  by the preset's name, stable between runs; `--song` picks one by id or title),
  starting at the song's `#SAMPLESTART` (moved earlier to fit, never before 0) after
  2 s of unrecorded pre-roll. Rendered with a headless renderer (no window) at a
  fixed time step: the audio engine's song clock is stepped by hand, video
  backgrounds wait for each frame, and each frame is read back and piped as raw RGBA
  to FFmpeg. H.264 (libx264, else NVENC / QSV / AMF / Media Foundation /
  VideoToolbox / OpenH264), yuv420p, 1920x1080 (or scaled to 1280x720), 30 or 60
  fps, `+faststart`, AAC audio cut from the song file at the same song time with a
  0.5 s fade in and 1.5 s fade out. Ends early if the song does.
File names are sanitized for Windows (`<>:"/\|?*` become `_`).

### Clips (for agents)
`stepcraft [--mode 4P] [--profile NAME ...] clip --out FILE.mp4 --song ID [--at SECS]
[--seconds 8] [--fps 30|60] [--size WxH] [--speed MOD ...] [--mods LIST ...] [--chart METER|NAME]
[--background song|none] [--mute] [--json]` and the MCP tool `clip_record`: the
CoinOps recorder for one song from any song time, any play mode, a speed mod per
player (one speed = everyone; a player with a speed and no preset is labelled with
it), one chart for everyone, background off and music off on request. Frames are
exact, so clips of one song and start line up frame for frame (a 4P clip with four
speeds is a side-by-side speed comparison; `--mods` per player does the same for
modifiers). Meant for agents making song previews
for chart authors and promo or training material; not a player feature. The
projectM visualizer isn't in offline clips (the stand-in or `none` is).

## Modifiers
Kept on each preset as `[launcher.mods]` (stepcraft-config `mods.rs` has every name);
`--mods "boost,drunk,reverse,mini=35"` overrides them for one run. Ported from
StepMania 5 (`NoteDataUtil.cpp`, `ArrowEffects.cpp`, the notefield camera in
`Player.cpp`; MIT-style, notices kept in `stepcraft-gameplay/src/mods/`):
- Chart transforms, applied before play in StepMania's order: Remove (Little, No
  Jumps / Hands / Quads / Holds / Rolls / Mines, No Stretch in doubles), Insert (Big,
  Quick, BMRize, Skippy, Mines, Echo, Wide, Stomp, Planted, Floored, Twister), Holds to
  rolls, then Turn (Mirror, Left, Right, Shuffle, Soft Shuffle, Super Shuffle; a fresh
  seed each song, one per player). Soft Shuffle always changes something.
- Arrow effects each frame: Accel (Boost, Brake, Wave, Expand, Boomerang), Effects
  (Drunk, Dizzy, Confusion, Tiny, Flip, Invert, Tornado, Tipsy, Bumpy, Beat), Mini,
  Appearance (Hidden, Sudden, Stealth, Blink, R.Vanish, with StepMania's glow while
  fading), Scroll (Reverse, Split, Alternate, Cross, Centered) and Perspective
  (Hallway, Distant, Incoming, Space: a 45-degree camera tilted 30 degrees).
  Accel works on the distance on screen, so it looks the same at every speed. The
  effects clock is the song time, so recordings match live play. Hold bodies bend
  along the arrows' path.
- Hide: Dark (no receptors), Blind (no judgment, combo or OK/NG), Cover (black
  behind the field). Lane dim 0-95 % (70 % unless set; up from 55 %, Lee, Dec 24:
  "the background is a little distracting"). Song speed is not a preset
  mod: see "Song speed".
- Plain play draws exactly as before (the effects path only runs when a modifier
  moves arrows).

### Modifiers screen
START twice on a song (within `settings.gameplay.double_tap_ms`, 300 ms) opens it;
one START plays the song once that time is up. One player gets COMMON (Song speed,
Speed, When you fail, FAST / SLOW, Remove), an Advanced modifiers row that opens the other 12
(Accel, Effect, Mini, Appearance, Hide, Turn, Insert, Holds, Scroll, Perspective,
Noteskin, Lane dim), then OK. Pick-one rows are buttons, stackable rows checkboxes
tagged STACKS, numbers ◀ value ▶ steppers. The focused row shows a card for every
option with a live, muted preview: a small notefield drawn by the engine with the
real note skin and that option on, autoplaying a built-in loop (`preview.rs`;
Remove gets a busy pattern, Insert a sparse one, Speed a stream at 150, then 300,
then 150 BPM so X, C and M differ). Two to four players get a column each and every
row, without cards. On the two speed rows the song's busiest part plays (see "Busiest part
preview"). Up/Down change row (wrapping), Left/Right change a value or move
along a stackable row, START toggles a stackable option, opens Advanced, readies
on OK and otherwise jumps to OK; the song starts when everyone is ready; BACK
un-readies, else returns to the wheel. Mouse: hover explains, click picks.
Choices are saved to each player's preset on leaving (a preset two players share
keeps P1's); the traditional menu keeps them per player until restart. Song speed
is shared and never saved (see "Song speed").
Speed tiers (Lee, Dec 20: "a 3X best is sometimes much harder than a C best"): every
chart also keeps three bests and records by scroll speed, **1X** (exactly 1X), **X**
(any plain multiplier) and **ANY** (C and M too). A play counts in every tier it
qualifies for (a 1X play can set all three; `SpeedTier::for_speed_mod`). The 1P wheel
shows 1X BEST / X BEST / ANY BEST side by side with the player's own tier outlined;
2-4P show only their own tier's best. RECORD follows the player's tier ("1X RECORD"),
and results name it ("NEW 1X RECORD"; ANY reads as plain "NEW RECORD"). Files from
before tiers get their 1X / X scores copied into those tiers on load. Speed
(X/C/M), Mirror / Left / Right turns and visual mods don't matter. Mods that make
the chart easier or harder (Remove, Insert, holds to rolls, and Shuffle / Soft
Shuffle / Super Shuffle, which rewrite the patterns; Lee, Dec 20:
`Modifiers::changes_difficulty`) save nothing for that player; results tag "NOT SAVED · MODS". When you fail offers Drop level, Slow down
20%, At end of song, Immediately and Off (see Gameplay).

### Song speed
Plays the song itself slower or faster, to train (Lee, Dec 25). The first row of the
Modifiers screen, a row on the pause card, and what "Slow down 20%" turns down. Code:
`speed.rs`, `screens/gameplay/tempo.rs`.
- 50-200% in 5% steps, one speed for all players. It stays from song to song, but is never
  saved: it is 100% again when the game starts or players are picked again.
- Wherever a BPM is shown (wheel, Modifiers, in song, pause card) it reads "150 → 120" when
  the speed is off 100%.
- The song is time-stretched with its pitch kept
  (`crates/stepcraft-audio/src/stretch/`, on the decoder thread; about 1-3 s for a 3-minute
  song): a phase vocoder, in two bands with frames of 93 ms (lows) and 46 ms (highs, over
  2 kHz). It replaced splicing (WSOLA; Lee, Dec 25: "a little rough playing slow"), which
  can't fit every note of a chord at once. Drum hits and other attacks are found first and
  played at normal speed, so they stay sharp and on the arrows.
- Song time stays in the chart's seconds and runs `rate` times as fast as the wall clock
  (`AudioEngine::play_at_rate`); timing windows widen by the rate in song seconds so they
  keep their real-time width; C and M mods keep their real-time scroll speed (C450 at 1.5x
  is C300 in song seconds), X mods follow the music (as in StepMania). The HUD clock shows
  real time left.
- Mid-song changes: the next slower version is made ahead of time while someone plays with
  "Slow down 20%", then the audio crosses over to it in 30 ms at the same place in the song
  (`AudioEngine::switch_rate`). The arrows ease to their new spacing over 0.6 s.
- A whole song at one other speed saves a best and record of its own, apart from the normal
  ones (Lee, Dec 20; `rate_mod = true` on the key, the rate on the score; one slot for every
  speed): the wheel shows "BEST AT 85% SPEED 97.10%" beside BEST (3-4P: "AT 85% 97.10%" after
  RECORD, whose score makes room for it), results tag "NEW BEST
  (85% SPEED)".
- That slot holds the score worth most, not just the highest percent: 30 points per doubling
  of the speed are counted in (`Score::beats`), so 90% at 120% beats 95% at 80%. A pass
  still beats a fail.
- A faster song is a harder one and a slower one an easier one everywhere (Lee, Dec 25:
  "playing a song faster should actually increase the ranking too"): StepStream's rating
  moves by 6·log2(speed) levels, +1.6 at 120%, -1.9 at 80% (`skill::chart_at`). The wheel's
  ratings, fit faces, difficulty range, chart picks and suggested songs, Up Next, Results'
  level chips, Nonstop's picks and the ratings at the top of Modifiers all use it; the pack's
  own numbers stay as they are.
- A song whose speed changed after steps were judged is scored like a whole song at its
  average speed over the steps (Lee, Dec 25: slowed songs count, as the easier song they
  become): it goes to the "other speed" best and record, never the normal ones, and to the
  skill with the chart rated at that speed (its moments each at the speed they were played
  at). The field shows "SONG SPEED 80%"; Results show
  the level it counts as, "COUNTS AS 6.4 AT 83% SPEED" (also for whole songs off normal
  speed). A change on the pause card before the first step is as if it had been picked
  beforehand.

#### Busiest part preview
Lee, Dec 26: "show a dense part of a stream from the song you are lining up to play, at the
speed you have set ... restart each time you change the speed". Code: `busiest.rs`.
- Shown on the Modifiers screen's Song speed and Speed rows (one player: a panel down the
  right side, the rows make room), and beside the pause card on its Song speed row: right of
  the card for one player, half the players on each side for 2-4. The Modifiers screen has no
  room for it with 2-4 players; there the music plays alone, on the Song speed row.
- The part: 1 s, then the 14 s with the most steps (a jump is one step; jumps settle ties,
  then the earliest wins). Counted as the screen needs it, from the steps after Turn, Remove
  and Insert. With several players it is the busiest for all their charts together. These are
  song seconds, so every speed shows the same steps.
- Autoplayed with the player's scroll speed, note skin and modifiers, and as many arrow
  heights in view as in the song, so it reads the same. On the pause card a level picked there
  is the one shown. (Shuffle turns are random each play, so those differ in the song.)
- Its music loops with it at the song speed, as a preview (Preview volume). Decoded once from
  the top of the file, so it is on the steps; only the 15 s are stretched for each speed. The
  steps restart at once on any change, the music joins them where they are 0.15 s after the
  last one, corrected for the output latency and the audio and visual offsets.
- Below it: the song speed (one player) or whose it is, and steps per second at that speed.

### Practice a section
A few measures of a real song's chart on a loop, such as its hard 20 seconds. Opened from the
wheel's Start menu ("Practice a section") or the pause card ("Practice this part"). Any
number of players, each on their own chart, share one section. Code:
`screens/gameplay/practice.rs`; it is the gameplay screen with the chart cut to the section.
- It opens on a screen of its own (`screens/gameplay/practice/setup.rs`; Lee, Dec 26: "Just
  make sure the interface kicks ass. Try to make it workable with pad only, but awesome if you
  have a mouse available").
- Across the whole screen is a time bar of the song: how busy each moment is, the section
  marked on it with its times over it, a grip at each end, and a line where the loop is now.
  The section's steps and music loop on the right at the speed picked.
- Everything is reachable from the pad: Up/Down move between the rows, Left/Right change one
  (held, they repeat, ever faster), Start plays, Back or holding Start leaves to the wheel.
  Rows:
  - Section: moves by one measure (4 beats).
  - Length: 1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48 or 64 measures, or the whole song.
  - Song speed, as on the pause card, but only for this practice: it starts at the session's
    speed and doesn't change it. (A new speed is stretched first, 1-3 s.)
  - Clap on arrows: a hand clap on every step (a jump is one, mines none). Off when the game
    starts, then as last set.
- With a mouse, on the time bar: drag the section to move it, drag an end to stretch it (to
  any whole number of measures), drag over empty song to mark a new section, click there to
  move the section there, scroll to make it longer or shorter. Pointing shows the time.
  The rows' arrows (held, they repeat) and the Play and Leave buttons can be clicked, and
  scrolling over a row changes it. Right click leaves. While a section plays, a click
  brings the setup back. The mouse's tips only show while it is in use.
- The setup shows each player's best pass, as long as the section and speed are the same.
- It starts on the busiest part from the wheel, and on the part leading up to the pause from
  the pause card; the length nearest 15 s.
- A pass is at least 2 s of music with no steps (GET READY), the section, then back. Every
  pass starts with a fresh score, combo and life. The next lead-in says how the last pass went
  and the best one; the pace's + / - and YOUR BEST are against the best pass. A new section or
  speed starts the count over.
- Passes begin and end on a beat, and the jump back keeps the time already gone past the end,
  so the beat carries on through it. The sound fades over in 30 ms.
- Start while playing brings the setup back; the next Start begins a new pass.
- Life can't fail, drop the level or slow the song. Nothing is saved: no scores, skill, steps
  today or play log. SKILL and EXPECTED are hidden, as they are about whole songs, and a clean pass isn't
  celebrated as a full combo. The song's
  background video isn't played (it would restart with every pass).
- Claps are mixed on the exact sample of the music's own beat (`AudioEngine::set_claps`), so
  the audio offset doesn't move them.

## Traditional menu
Settings > Game & menus > Menu style (`settings.launcher.menu_style`) switches between
`modern` (the preset launcher with profiles above, the default) and `traditional`,
which works like other StepMania-style games:
1. Style screen: pick SOLO, DOUBLES, 2P, 3P, 4P or 2P DOUBLE (the visible modes).
2. Song wheel with every song (no difficulty-range filter). Up/Down picks each
   player's difficulty; the range tracks the last chart picked.
3. START plays the song. A second START within `settings.gameplay.double_tap_ms`
   (300 ms) opens the Modifiers screen instead (as in the modern menu).
Modifiers and picked difficulties stay per player until the game restarts. Each
player starts at `settings.launcher.default_speed_p1`..`p4` (xN or CN, default 1X).
Scores are saved under "Player 1".."Player 4".

## MCP / config API
Everything lives in TOML with a JSON schema. One config API used by GUI, game and MCP.
MCP tool groups: settings (get/set by path, list with schema; theme_get / theme_set
for theme and player colours and the note skin; noteskins_list and
theme_parts_list for drop-in skins, judgments, fonts and backgrounds), lights
(lights_status, lights_test), launchers (CRUD,
duplicate, join two, split one; render logo; coinops_export writes logos and attract videos),
input (list devices, live presses, add/remove bindings),
songs (list/search, import, rescan, charts; song_timing finds and fixes songs that
are off the music), calibration, game control (launch
profile, quit, screenshot, read screen state), portability (export/import).
Transport: stdio, optional localhost HTTP (off by default). Tools tagged read-only/write.

## Portable `.stepcraft` bundle
A zip holding all settings, launchers, bindings, offsets, scores and optionally songs.
Manifest lists songs by content hash so re-imports skip existing songs. Bindings are
stored by VID/PID and XInput slot, never OS paths. Unknown devices are kept and
reactivate when seen. Per-machine values (audio offset, resolution, quality tier)
are stored per platform and not overwritten on import unless asked. Song paths are
relative to the library root. Import: GUI, `stepcraft import file.stepcraft`, or MCP.

## Online leaderboard
See [ONLINE.md](ONLINE.md): rankings, accounts, what is sent, results and settings on every
PC, and privacy. The server and the website are in a private repository. It is optional: the whole game works without it, and nobody
who stays offline is asked about it.

### Your data
Settings > Your data (Unlocked) shows the config folder, opens it in the file manager, and says that
copying it is a full backup. What an account brings back is in ONLINE.md "Optional, and a backup".

## Updates
The game keeps itself up to date from the GitHub releases of `leecyrille/StepStream`
on every platform a release zip is built for: Windows x64, Linux x64 and Linux arm64
(Raspberry Pi 4/5 with a 64-bit OS). macOS and Android have no builds yet; the
updater says "No release is built for this system" there. Code: `crates/stepcraft/src/update.rs`.
- `settings.update.mode`: `auto` (default) downloads a newer release in the
  background and installs it at the next start; `notify` only says it is out
  (Settings > Updates "Download" fetches it); `off` never looks. Turning it off
  deletes a downloaded update that hasn't been installed.
- Checks: 5 s after start, then every 12 hours while the game runs, and never more
  often than every 12 hours across restarts (`<config>/updates/state.json` keeps
  the last check). One unauthenticated request to
  `api.github.com/repos/leecyrille/StepStream/releases/latest`; drafts,
  pre-releases and tags that aren't a version are ignored. Scripted runs
  (`--autoplay`, `--inject`, `--pointer`, `--record`, `--screenshot-after`,
  `--quit-after`) and `STEPCRAFT_NO_UPDATE=1` never check or install.
- Downloads use the system's `curl` (Windows 10 1803+ and 11 have it built in; no
  console window), or `wget` where there is no curl (a fresh Ubuntu desktop), HTTPS only. The release must have this platform's zip
  (`STEPcraft-<os>-<arch>.zip`) and `SHA256SUMS.txt`; a zip whose SHA-256 doesn't
  match is thrown away. A good one is unpacked into `<config>/updates/<version>`
  (the zip's top `STEPcraft/` folder dropped, Unix permissions kept). The install
  isn't touched yet; a corner line says "StepStream X downloaded: it installs at
  the next start". Downloads never pause or slow a song.
- Install, at the next start before anything loads (or from Settings > Updates
  "Restart to install X"): every staged file replaces the one in the folder the
  game runs from. A file in the way is first renamed `<name>.old` (Windows allows
  this for the running exe); `projectM-4.dll` is only replaced when still
  there (deleting it picks the built-in visualizer). Files the new
  version doesn't have are left alone, and nothing in the config folder (settings,
  scores, songs) is touched. Any error puts every file back. The new game then
  starts with the same arguments in the old one's place (Unix `exec`; Windows runs
  it and waits, so front ends and EmulationStation keep waiting for the game), deletes the `.old` files, and says "Updated to
  StepStream X (was Y)" in the corner.
- Batocera: the game in `/userdata/roms/ports/.data/STEPcraft` updates itself in
  place from the matching `STEPcraft-linux-*.zip` like any Linux install (the
  Ports `.sh` launchers outside it don't change, so they keep the name they were
  installed with); `install.sh` still works too, and swaps STEPcraft launchers for
  StepStream ones unless `batocera.conf` starts an old one.
- Never installs over a development build (the exe sits in a Cargo `target`
  folder) or into a folder it can't write to (Program Files, a distro package):
  Settings then shows the new version with the reason, and the update is
  installed by hand.
- Settings > Updates (Unlocked): the mode, the version with a button (Check now /
  Download X / Restart to install X) and a status line. Locked kiosks update at
  their next start.

Labels: a release is called `YYYYMMDD_HHMM`, the date and time it was made in
America/Edmonton, in the release title, the game, the READMEs and the notes' file
name. 0.1.0 to 0.3.0 came before this. Two places can't hold the label itself:
- `version` in `Cargo.toml` is `YYYYMMDD.HMM.0` (no leading zeros in the time).
- The git tag is `YYYYMMDD.HHMM`, with a dot. The updaters in 0.2.0 and 0.3.0
  ignore a tag with an underscore, so those installs would never update again.
`stepcraft_config::Version` reads all of them and prints the label.

Releasing: run `scripts/version.sh set`, write `docs/releases/<label>.md`, merge,
push the tag `scripts/version.sh tag` prints. `.github/workflows/release.yml` checks the tag matches the crate
version (else the updated game would think it is still old and update forever),
builds the three updater zips (`scripts/package.sh`; Windows is cross-built with
mingw-w64; projectM comes from `packaging/projectm/build.sh`, for Windows in a job of its
own on a Windows runner) and the two Batocera zips, and the zips with the songs ("Songs in the download"), writes `SHA256SUMS.txt` over all of them and
publishes them, with `docs/releases/<label>.md` as the notes when it exists. Other
assets (starter songs, videos) are added to the release by hand.
`.github/workflows/ci.yml` runs fmt, clippy and the tests on Linux and the Windows
cross-build on every pull request.

## Reporting a problem
Settings > Report a problem (Unlocked; code `crates/stepcraft/src/report.rs`). Lee, Dec 26: bug
reports are very welcome, and the wording says so with a short explanation of what happens to them.
- The tab puts a text together when it opens: version, system, graphics, screen, controllers
  (known names and USB IDs only) and the end of the log: its last 25 warnings and errors and its last 25
  lines. A run before this one that crashed adds its log too. "Recent log" leaves the logs out.
- Folders and names are taken out first (`Scrubber`): the home, settings, game and song folders, anyone's
  account folder, the account and computer name, the names of profiles the player made, mail and IPv4
  addresses, and owners in device names ("Sam's headphones"). Song titles can remain, so
  the whole text is on the same screen, a page at a time, to read first.
- **The game sends nothing.** "Report a problem" saves the text as `<config>/logs/problem-report.txt`,
  copies it and opens GitHub's form in the browser with only the version and system filled in; the player pastes the
  rest and submits. "Share an idea" opens the other form. Without a browser it shows the address.
- `stepcraft report` prints and saves the same text, for a game that doesn't start (`--no-log` leaves the
  log out).
- A crash is written to the log (`crashed: ...`, `console::log_panics`), as release builds on Windows have no console.
- The forms are `.github/ISSUE_TEMPLATE/problem.yml` and `idea.yml`. The links use the field ids `version`
  and `system`: keep them. The repository's address comes from `update::REPO`.
- What happens to a report: [TRIAGE.md](TRIAGE.md). Release notes name the reports behind each fix.

## Milestones
1. Input core + console tool showing which player each press maps to.
2. Playable song: parser, audio clock, notes with xN/CN, judging, life bar. Gate: 60 fps 1080p on low-end PC.
3. Song wheel: cache, range filter, chart pick, range shift, boot to wheel from profile.
4. Flow and polish: pause, exits, results, theme, background brightness.
5. Launcher GUI. 6. Multiplayer. 7. CoinOps export. 8. Ports.
Config API, MCP and export/import are built from milestone 1 on.
