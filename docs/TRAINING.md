# Training mode

Lee, Dec 25: "the best DDR intro ever made", three options (Intro, Assessment, Lessons), paced
by how the player is doing, "fun, visually stunning, kick ass dynamically progressing music",
"make sure it is not annoying".

TRAINING is the first row under ALL on the wheel's group list. Opening it shows three slabs:
- **INTRO**: brand new players. From standing on the pad to a first whole song.
- **ASSESSMENT**: patterns that get faster until they stop working. Ends with a level, a
  strength and a weakness, and sets where the profile's skill rating starts.
- **LESSONS**: FULL AUTO (the default) picks what helps most next; or choose from a short list.
The slab it opens on: Intro for a new player, Lessons once the player's speed limits are known
well enough, else Assessment. Everything works with the four arrows, Start and Back.

## Principles
- Learn by doing: at most one short sentence before the player's feet move again.
- Aim for about 85% of steps hit. Over 92%: harder. Under 75%: easier. Never a fail screen.
- One new idea at a time, then mix it with what came before.
- Say one thing to fix at a time, and only when the numbers show it clearly.
- The music never stops. Doing well brings layers in; struggling strips them back.
- Any stage can be skipped (pause menu), left (hold Back), and is passed early when it is easy.
- A press is always answered, also while there is nothing to hit: "Presses that don't count" in
  SPEC.md. A run is played with the game's buttons, the hub with the menu's.
- Nobody is stuck on one thing for long: after two poor phrases in a row something else comes,
  over other music, and then it goes back.
- Show it, don't explain it. The feet on the pad act out the technique: move from arrow to
  arrow, wait where you landed and not in the middle (they show that wrong once, marked with a
  cross). The one reason to step off is a bomb, and that lesson only comes to faster players.
- Every step is one a body can do from where the feet are (below).
- No hype. The coach says what helps, then lets the music play.

## Shape of a run
A run is a chain of *phrases* of a few bars (`Phrase`). The planner picks the next one (steps,
tempo, music section, coach moments) while the current one plays, from how it is going, so
nothing waits. Steps are placed at `Segment::time_of(beat)`.

| Kind | |
|---|---|
| Talk | words only, two bars |
| Try | press these arrows in order, no hurry |
| Show | the feet show the first half (WATCH), the second half is the player's (YOUR TURN) |
| Drill | an exercise at one speed |
| Boss | a lesson's last test |
| Song | steps made from the music's own notes |
| End | the run is over: the summary, with the city growing |

A lesson: its intro, a demonstration, a warm-up at 70% of the measured limit, a climb (faster
over 92% hit, slower under 75%), then the last test. Its result is the new speed limit.

**Music.** Each stage of a lesson starts from a fuller band and the key rises in the second half
and again for the last test. Doing well adds layers. See "Training music" in SPEC.md.

**Stuck.** Two phrases under 75% in a row: `Phrase::shake` (a change of exercise and of track). Past
it, or a new record: `Phrase::through` (the breakthrough fanfare).

## Footwork
Lee, Dec 25: crossovers are fine, "but the path to get there needs to be possible", and later
lessons should get this by themselves. So a lesson never decides that alone: every phrase, songs
too, goes through `dance` (`training/footwork.rs`) before it is played. It searches all ways two
feet can do the arrows, from where the phrase before left them, and takes the one with the least
effort (distance, hip turn, one foot twice in a row). A new lesson only has to list its arrows
(`Pattern::of`); feet a lesson does choose are kept where they are possible, and an arrow no foot
can get to is swapped for one in reach. The limits:

- Feet take turns. One foot does two different arrows in a row only with 0.33 s for it
  (`MOVE_TWICE`); repeats of one arrow are fine. No two feet on one arrow; a foot on a hold stays.
- The hips turn at most a quarter turn a step, and never to face away from the screen.
- So a crossover goes left, down, right, *down*, left: in over the front or back arrow and out
  the way it came ("resolved", as step authors say). Left, down, right, *up* is a spin, and never
  comes up. Over the back arrow is taught first; round the front one turns the hips further.
- Jumps land uncrossed.

The feet on screen (`screens/training/feet.rs`) add the way between two steps: the edge of the
arrow nearest to the next one, a swing round the other foot if it is in the way, time in the air
by distance, and hips and both feet turning along. The tests `every_lesson_can_be_danced` and
`feet_move_like_a_body` check all lessons in `Lesson::ALL`, so a new one is covered at once.

Sources: the crossover chapter of a community step authoring guide
(https://docs.google.com/document/d/1sFWIYyPK1UaaJSzQVV3JQLohetHIkuxgNMW8HMtj4IM) and StepLab's
description of its footwork settings (https://github.com/Alexc99xd/DanceDanceRevolutionStepLab).
Ideas only, no code. The limits' numbers are estimates.

## The city
Each lesson is a tower, as tall as the song level the skill is good for: the speed limit over
that lesson's usual share of the streams limit, as a level (`Know::reaches`). Timing goes by the
spread of the steps. Beacons are the best last test: 80, 90 and 97% of its steps.

## Skill
See "Profiles and the learned skill" in SPEC.md: training is where a new profile's rating starts,
and has no say from 20 songs on. After the Intro alone, the fastest exercise that went well
(85%), times 1.2, is a first rough guess of the streams limit. These are estimates by design; with
real beginners' data they should be looked at again.

## Coach (thread "Create training mode voice and coaching")
`assets/coach/lines.toml` + `assets/coach/voice/<line id>.ogg` (mono 48 kHz).
`[[moment]]`: id, priority, cooldown_s, chance. `[[line]]`: id, moment, text (caption), secs,
optional `device = "pad" | "keys"` (no `device` = both; a line about feet or the pad is "pad").
A missing ogg means caption only. The voice setting is Full / Less / Off. Lines are cut off only by leaving.
Teaching lines should be under 5 s, everything else under 2.5 s: music and steps keep going.

### Lesson ids
`timing`, `streams`, `bursts`, `triples`, `doubles`, `crossovers`, `repeats` (same arrow again),
`jumps`, `holds`, `offbeat`, `stamina`, `bombs`. In captions call them what players call them.

### Moments
Hub: `hub.new` (first time ever), `hub.back`, `hub.suggest` (points at Lessons).

Intro. Teaching, always spoken; `.help` = the same idea in other words, after it went badly:
| moment | what the player is about to do |
|---|---|
| `intro.welcome` | nothing yet |
| `intro.stand` | stand in the middle, a foot either side (keys: fingers on the arrow keys) |
| `intro.try.left` `.down` `.up` `.right` | step on that arrow, no timing |
| `intro.try.done` | pad learned |
| `intro.read` `.help` | arrows rise; step when one fills its outline |
| `intro.beat` `.help` | step on the beat, one arrow |
| `intro.sides` `.help` | left and right, one foot each |
| `intro.four` `.help` | front and back join in |
| `intro.stay` `.help` | leave the foot where it landed, don't go back to the middle |
| `intro.alternate` `.help` | one foot, then the other; light, on the balls of the feet |
| `intro.jump` `.help` | two arrows at once |
| `intro.hold` `.help` | long arrows: stay on until the tail ends |
| `intro.double_time` `.help` | two steps in the time of one |
| `intro.song` | first whole song, everything together |
| `intro.done.great` `.good` `.ok` | after the song |
| `intro.next` | what to play now |

Assessment: `assess.welcome`; `assess.next.<lesson id>` (names what is coming, two or three
words); `assess.harder`; `assess.limit` (found the edge, that's the point); `assess.done`;
`assess.strength.<lesson id>`; `assess.weakness.<lesson id>`; `assess.range` (offer to set the
difficulty range).

Lessons, for each lesson id: `lesson.<id>.intro` (what and why), `lesson.<id>.tip` (3-5 lines, one
technique each, played one at a time), `lesson.<id>.done`. For any lesson: `drill.watch`,
`drill.start`, `drill.slow_down`, `drill.speed_up`, `drill.limit`, `drill.boss` (last test),
`drill.boss.won`, `drill.boss.lost`, `drill.rest`, `lesson.next`, `lesson.summary.up`,
`lesson.summary.same`.

What the numbers show (at most one per phrase, only when clear): `diag.early`, `diag.late`,
`diag.rushing` (drifts early through a run), `diag.dragging`, `diag.arrow.left` `.down` `.up`
`.right` (most misses on it), `diag.hold_dropped`, `diag.jump_split` (feet land apart),
`diag.tired`.

Reactions: `praise.small`, `praise.good`, `praise.great`, `praise.perfect`, `streak.25`, `.50`,
`.100`, `record` (past what was hard, or faster than ever), `shake` (something else for a moment), `recover` (back after a bad patch), `struggle`, `idle` (nobody stepping), `quit`.
