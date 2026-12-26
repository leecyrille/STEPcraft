# Pictures of the game

One set, for the project's README and anywhere else that needs a picture of the game (the website,
a store page, a post). Each file always shows the same screen, song and players, so:

- **Borrow by name.** File names don't change. Take the newest from `main`, or link
  `https://raw.githubusercontent.com/leecyrille/StepStream/main/docs/screenshots/song-wheel.jpg`.
- **Old versions stay.** Open a picture on GitHub and choose History to see how that screen changed.

Nothing personal is in them. The players and scores are made up, and the songs are the free
Starter songs. Those songs and their art are CC BY or CC BY-SA: where you use a picture, link the
[credits](../../README.md#credits-and-thanks).

## Take them again

Do this when a screen changes, or before a release:

```
python3 scripts/screenshots.py --game path/to/stepcraft                      # all of them
python3 scripts/screenshots.py --game path/to/stepcraft --only results,pause # some of them
python3 scripts/screenshots.py --list
```

It needs Python with Pillow, and the game with projectM's library beside it, as in a release zip. On
Linux it works without a screen or a graphics card (`xvfb-run` and Mesa's lavapipe). All of them take
about five minutes with `--jobs 4` on four cores. Look at each new picture before you commit it: the
script presses buttons at set times, so a slow computer or a changed menu can end up on another
screen.

`visualizer.jpg` is put together from four of the others.

To add a picture, add a `Shot` to `scripts/screenshots.py`. To replace a scene for good, use a new
file name, so each file's history stays one scene.

## Not from the script

`noteskin.png` is drawn by the `noteskin_sheet` example. In `home/`, the clips (`modifiers.webp`,
`showcase.webp`) were recorded by hand, and `pad-and-controllers.jpg` and `song-speed.png` are
drawings.
