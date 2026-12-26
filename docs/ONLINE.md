# Online leaderboard

Lee, Dec 26: song rankings, sharing only a username and scores unless a player chooses to
share a detailed profile, usernames that are unique and clean, as little personal data as
possible, and results that follow a player to another PC. Settings follow too, with nothing
to export or import.

**State:** the server is at https://stepstreamgame.com (the game's new name is StepStream; Lee,
Dec 26). Nobody can sign in before the sign-in ways are set up, and the game shows nothing online
until it is built with the server's address.

| where | what |
|---|---|
| `crates/stepcraft-online` | the rankings' rules: the game's own judge, also compiled to WebAssembly for the server |
| `crates/stepcraft/src/online/` | the game's side: connecting, sending, syncing |
| `screens/online.rs`, `screens/gameplay/online.rs` | the screen, and what a finished song sends |

The website and the server aren't in this repository ("The server" below).

## Optional, and a backup
Lee, Dec 26: "make sure it is obvious that online profiles are optional, and full local
functionality is available without." Online adds three things: rankings, the same results and
settings on several PCs, and one way to back them up. The connect screen, Settings > Your data,
the website and the README say so. The words (Lee, Dec 26, who called the first version
confusing): say what the player gets or does, one idea per sentence, everyday words, one word per
thing (leaderboard, sync, sign in), what a switch changes and then when you'd want it.
**Nobody who stays offline is asked about it:** the only sign
is one row in the wheel's menu, and only in a build with a server.

What connecting on a new PC, or after losing this one, brings back:

| back | not online |
|---|---|
| best scores, per timing | songs |
| totals: plays, sessions, steps | the full history of every play (`plays/`), so also replays |
| the plays the skill rating learns from (the last 150 of each side) | how often each song was played (Most Played) |
| training progress and medals | graphics, resolution, sound, offsets, controllers, keys, song folders |
| speed, levels, mods and noteskin of the dance pad and the keyboard side, timing, theme, favorites, collections | names of the PC's profiles: connect each one again |

Results that were removed from the server aren't sent again, so after that they are only on the PCs.

**Without an account:** everything is in the config folder (`%APPDATA%\STEPcraft\config`,
`~/.config/stepcraft`, on Batocera `/userdata/system/configs/stepcraft`). Copying it with the game
closed is a full backup. Settings > Your data shows the folder and opens it. A copy used on a second PC,
or an old copy put back, goes on syncing correctly: each result's id is made from its content
(`results::id`), not from the PC.

## In the game
Wheel, hold Start, "Online leaderboards" (only with a server). Everything works on a dance pad:
Up/Down pick a row, Left/Right change it, Start acts.
- Rankings of the selected song: level, dance pad or keyboard, arrow speed (any, multipliers
  only, 1X only), song speed (100% and faster, or below), pages, report a name. A player
  who is further down sees their own place with the neighbours under the page.
- Player: every profile on this PC, those playing now first, so a parent can set a child's.
  "Sign in" shows a code to scan or type on a phone, where somebody signs in and says which of
  the account's names the profile plays as. Then the profile's switches (next section), what
  others see, "Sync settings", going back to earlier settings, sign out. Names, data
  download and deleting the account are on the website.
- Results: a tag with the place, and for 1 and 2 players what is missing to the next one.
- Guests, quick play and the traditional menu have no account. Nothing is sent before a
  profile is connected.

## Several people, one PC
Lee, Dec 26: a family shares a PC, and each profile says for itself what goes online ("if you
don't want the kids scores to go online, you can toggle them off").
- **An account holds up to 6 players** (`PLAYERS_MAX`, so names can't be hoarded). A player is a
  name with its scores, results and settings, and belongs to one account. Each profile on a PC
  is connected to one player. Nobody else sees which players share an account.
- **Nothing is sent before a choice.** Right after connecting the game asks: "Join the leaderboards"
  or "Sync only" (results and settings, seen by nobody else). Songs played before that
  are never ranked. Results from before do go to the player's other PCs, if any sync is chosen.
- **Online on this PC** (the profile's switch, on this PC only): off, and nothing of the profile leaves
  this PC. Plays that still wait to be ranked are dropped. When it is turned on again, results
  from in between go to the player's other PCs, never to the rankings.
- **Show on leaderboards** (the player's, the same on every PC and on the website): off, and the
  player is in no ranking for new songs; syncing goes on. What is shared of the skill profile goes.
- **Turning either off** offers to remove what is online: the ranked scores, or with Online
  also the synced results and settings. What is on the PC stays. Without a connection the wish is
  kept and passed on later. Removed results aren't sent again, or other PCs would count them twice.
- **Two profiles under one name** both rank. Only the one connected first syncs results and
  settings, or they would write over each other; the screen says which.
- **Two profiles joined into one** (docs/SPEC.md, pad and keyboard sides): the joined profile keeps the
  connection that was here first, and sends what came with the other. The other player's name and
  scores stay online until somebody removes them on the website.
- **Moving a player** to another account, with everything: the owner makes a code on the website
  (valid for a day, used once), the other account types it. The old account's games are signed
  out of that player. This is also how a child takes their name along later.
- A ban closes the whole account. A name isn't tied to a dance pad or a keyboard: one player
  ranks on both boards.

## Plays
The game sends the presses, never a score: every press and release in units of 10
microseconds of chart time, the steps hash (docs/SPEC.md "What identifies a chart"), pad or
keyboard, arrow speed, song speed, mods and timing. The server judges them itself. It asks
for a chart's text once, the first time anybody plays it, and checks it against the hash.
- **Rules** (`stepcraft_online::rules`): ITG timing windows with the game's own points,
  grades and life bar. A play on ITG timing, the default, has the same percent in both. It is
  not the percent an ITG machine shows. A play on another timing is judged again by ITG's.
- **Boards:** pad and keyboard apart; song speeds below 100% apart. Arrow speed is saved with
  each score, and is a filter, not a board. Each player's best counts.
- **Ranked:** songs played to the end, also when life ran out on the way (shown as failed).
  Mirror, Left and Right are turned back and count.
- **Pad or keyboard** is what the song was played on (`pressed.rs`). Lee, Dec 26: Xbox
  controllers and gamepads like that belong on the keyboard board.
- **The board is the side of the profile the play was filed under.** When Results asks and the player
  says it was a keyboard after all, the ranked play moves to the keyboard board
  (`Online::played_on_keyboard`). It never moves the other way. Nothing is synced while the
  question is open, so other PCs get the play on the right side.
- **Not ranked:** paused songs, songs left early, a level or speed changed on the way, mods
  that change the chart, Guest, practice, training, autoplay.
- Without a connection a play waits in `<config>/online/queue/` and is sent later. The same
  presses never count twice. A song never waits for the network.

## Results on every PC
Once connected, a profile's plays, bests, sessions, skill and training go up after each song
as small additions, and come down to the player's other PCs at start, every 10 minutes and
after connecting (never during a song). Each addition has an id, so it counts once. Songs match by
pack and song folder. How often a song was played (Most Played) stays with each PC.

## Settings on every PC
Saved by themselves a few seconds after a change and when the game closes. The first time on
a PC with other settings saved, it asks once: use the saved ones, or keep this PC's. After that the newest change wins.
The last few versions are kept to go back to.
- **Follow:** arrow speed, level range, mods and noteskin of each side, timing, on-screen info, theme,
  favorites and collections. What follows is `ConfigStore::followed`.
- **Stay:** which side is in use (one PC may have the pad, the other only a keyboard), graphics, resolution, sound device, offsets, controllers, key bindings, song folders.
- With several connected profiles on a PC, the first one connected carries what the PC has
  once (theme, timing, favorites); each carries its own preset.

Synced data is private and has nothing to do with what others see.

## Accounts and privacy
- Google, Microsoft or a code by email; no passwords. Only a keyed hash of the provider's
  account id (or of the address) is kept. No email address, real name or IP address is stored.
- Usernames are unique without regard to case, spaces and lookalike characters. Vulgar,
  political and offensive ones are refused by a filter, and
  players can report what gets through. A name can change every 30 days.
- Others see the name and scores. The skill profile only when the player shares it, and it is
  deleted when they stop.
- The website has a download of everything, and deleting the account deletes all of it at once.
- `<config>/online/` holds the sign-in tokens and is left out of `.stepcraft` bundles.

## The server
The website and the server are in a private repository (Lee, Dec 26). Only the game's side and
the scoring rules (`crates/stepcraft-online`) are public. The server uses that crate compiled to
WebAssembly, built from a commit of this repository:
```
cargo build --release --target wasm32-unknown-unknown -p stepcraft-online --lib
```
After a change to `stepcraft-online`, `-chart` or `-gameplay` that can move a score, raise `RULES`
and tell the maintainer that the server needs a new build. Changes to what the game sends have to
keep working with the server that is live.

The game talks to the server in `STEPCRAFT_ONLINE_SERVER`, read when it is built and again when it
starts. With the server's own test server running on this PC, this connects two copies of the
game's online part and checks results, settings and a ranking:
```
STEPCRAFT_ONLINE_SERVER=http://127.0.0.1:8787 cargo test -p stepcraft --lib two_pcs -- --ignored
```
