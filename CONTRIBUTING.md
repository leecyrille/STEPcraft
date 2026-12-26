# Taking part

## Tell us what you ran into

Every bug is an opportunity to make the game better, and you're the one who can see it. We'd love
to hear about crashes, and just as much about a song that feels off, a screen that confused you, a
pad that did something odd, or a rating that seems wrong. You don't need to know the cause, have a
log or write perfect English.

- **In the game:** Settings > **Report a problem** (open the Unlocked launcher). It puts together your
  version, system and recent log, takes out names and folders, and shows you all of it. Then it
  copies it and opens the form in your browser. Nothing is posted until you submit the form there.
- **On the web:** [report a problem or share an idea](https://github.com/leecyrille/StepStream/issues/new/choose).
- **If the game doesn't start:** run `stepcraft.exe report` (Windows) or `./stepcraft report` (Linux) in
  its folder. It prints the same report and saves it, and sends nothing.

Reports are public, so have a quick look through yours for anything private.

## What happens to a report

This game is built with AI, and proud of it. It's also how reports get worked on:

1. **It gets read and sorted.** The project's AI reads new reports, joins the ones about the same thing
   and works out what matters most. Problems that stop people playing come first.
2. **We try to make it happen here.** If something is missing you'll get a question or two. Replies
   written by the AI say so.
3. **It gets fixed.** A fix comes with a test where one is possible, and is checked on Windows and Linux builds.
4. **The maintainer decides.** A person approves every change before it goes into the game.
5. **You get the credit.** The release notes name the reports behind each fix, and the game updates itself.

Some things take longer, and some ideas won't fit; when that's so, we'll say why. How reports are
ranked and handled is written down in [docs/TRIAGE.md](docs/TRIAGE.md).

## Code, art and testing

Pull requests, note skins, translations and testing on hardware we don't have are all welcome, AI-assisted
or not. Open an issue to talk about bigger changes first. Everything you contribute is under the MIT
licence, and any bundled asset needs a licence that doesn't restrict that (no NC, ND or GPL assets).
See [docs/SPEC.md](docs/SPEC.md) for how everything is meant to work, and
[Build](README.md#build) to get started. AI coding agents (and the people driving them): read
[AGENTS.md](AGENTS.md) first.
