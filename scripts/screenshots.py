#!/usr/bin/env python3
"""Retakes every picture of the game used in the README (docs/screenshots).

    python3 scripts/screenshots.py --game path/to/stepcraft
    python3 scripts/screenshots.py --only song-wheel,results
    python3 scripts/screenshots.py --list

Each picture is one scripted run of the real game: the same screen, song,
players and file name every time, so a picture's history on GitHub shows how the
game changed. Nothing personal is in them: the players and their scores are made
up here, the songs are the free Starter songs, and your own settings, songs and
scores are never read.

Needs Python 3.9+ with Pillow, and a build of the game with the projectM library
beside it (a release zip, or the package a CI run keeps). On Linux without a
screen it uses xvfb-run. The Starter songs and the MilkDrop presets are
downloaded once to ~/.cache/stepcraft-screenshots.

To add a picture, add a Shot to SHOTS and link the file in the README. More in
docs/screenshots/README.md.
"""

import argparse
import concurrent.futures
import json
import math
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
import zipfile
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
OUT = REPO / "docs" / "screenshots"
CACHE = Path.home() / ".cache" / "stepcraft-screenshots"
SONGS_URL = "https://github.com/leecyrille/StepStream/releases/download/v0.1.0/STEPcraft-Starter-Songs.zip"
PRESETS_URL = "https://github.com/projectM-visualizer/presets-cream-of-the-crop/archive/refs/heads/master.zip"


# ---- the made-up players -----------------------------------------------------
# speed: steps a second they can keep up; spread: how far their hits scatter
# (ms); late: their steady offset (ms); levels: the songs they have played.
@dataclass
class Player:
    name: str
    mod: str
    range: tuple  # min, usual, max level on the wheel
    songs: int
    speed: float
    spread: float
    late: float
    levels: tuple
    totals: tuple  # songs, sessions, steps


# The first one is who the one-player pictures show.
PLAYERS = [
    Player("Alex", "C450", (6, 9, 11), 26, 6.9, 17.5, 3, (5.2, 11.2), (214, 31, 148220)),
    Player("Sam", "C400", (5, 7, 9), 18, 5.9, 20, -4, (3.6, 8.4), (121, 22, 76900)),
    Player("Robin", "C300", (4, 6, 8), 16, 5.0, 24, 5, (2.5, 6.5), (88, 17, 52310)),
    Player("Kids", "C150", (2, 4, 5), 12, 3.3, 31, 8, (1.0, 4.6), (96, 18, 31540)),
]


# ---- the pictures ------------------------------------------------------------
@dataclass
class Shot:
    name: str
    about: str
    args: list
    at: float  # seconds after start
    preset: str = ""  # a MilkDrop preset's file name, without .milk
    song: str = ""  # only this song is there ("" = all)
    slop: str = "15,3"  # autoplay's timing: spread, steady offset (ms)
    kind: str = "jpg"  # or "png", for screens that are mostly text
    film: bool = False  # a `training-film` picture instead of a run


def press(*steps):
    return [a for s in steps for a in ("--inject", s)]


def players(*names):
    return [a for n in names for a in ("--profile", n)]


FROM_SAMPLE = ["--show-all", "--from-sample"]
CHOP = "Rilliam - chop chop"
# MilkDrop presets that stay bright and leave the text readable.
TUNNEL = "xtramartin (936)"
NEON = "Tripgnosis - Firesticks --- Isosceles edit07"
GLOW = "EoS - glowsticks v2 03 music shifter edit b"
SPACE = "suksma - pen space"
LIQUID = "suksma - phat_Phenethylamine + mrt,flx - incompatability by design"
LESSONS = "lessons"  # the ones the game picks for lessons
POOL = "Goody's Molten Wavepool"

ONE = press("3:start")  # one player, on "Who's playing?"


def settings(page):
    """The launcher's Settings, `page` steps down its list."""
    down = [f"{5 + i * 0.25:g}:down" for i in range(page)]
    return press("3:up", "3.5:start", *down)


SHOTS = [
    Shot("launcher", "How many players?", press("3:right"), 7, POOL),
    Shot(
        "song-wheel",
        "Every song, one player, on Beatucada",
        ["--show-all", *players("Alex"), *press("3:start")],
        16,
        LIQUID,
    ),
    Shot(
        "modifiers",
        "The Modifiers screen, with live previews of the scroll speeds",
        ["--show-all", *players("Alex"), *press("3:start", "6:start:1:0.05", "6.12:start:1:0.05", "9:down")],
        16,
        TUNNEL,
    ),
    Shot("gameplay", "One player in a song", ["--autoplay", *FROM_SAMPLE, *players("Alex")], 26, NEON, CHOP),
    Shot(
        "gameplay-2p",
        "Two players in a song",
        ["--autoplay", *FROM_SAMPLE, "--mode", "2P", *players("Alex", "Sam")],
        18,
        GLOW,
        "SiLiS - Neutralize (PTB10 Mix)",
    ),
    Shot(
        "gameplay-4p",
        "Four players in a song",
        ["--autoplay", *FROM_SAMPLE, "--mode", "4P", *players("Alex", "Sam", "Robin", "Kids")],
        18,
        SPACE,
        "Akako Hinami - Summer Overload",
    ),
    Shot(
        "pause",
        "The pause card: difficulty, song speed and what failing does",
        ["--autoplay", *FROM_SAMPLE, *players("Alex"), *press("20:start")],
        23,
        NEON,
        CHOP,
    ),
    Shot(
        "results",
        "Results after a whole song",
        ["--autoplay", "--show-all", *players("Alex")],
        104,
        GLOW,
        "Pekoneko - Umi's Secret (Chiptune Mix)",
        "21,-4",
    ),
    Shot("player-profile", "A player's skill, scores and speed limits", press("3:start", "5:down"), 9, POOL),
    # Below, for "More screenshots".
    Shot("launcher-locked", "Who's playing?, one player (Locked)", [*ONE, "--locked"], 8, POOL),
    Shot("launcher-unlocked", "The same, Unlocked", ONE, 8, POOL),
    Shot(
        "launcher-2p",
        "Two players pick at the same time",
        press("3:right", "4:start", "5.5:up:2", "7:start:1"),
        9.5,
        POOL,
    ),
    Shot(
        "launcher-4p",
        "Four players pick at the same time",
        press("3:right", "3.4:right", "3.8:right", "5:start", "7:start:2"),
        9.5,
        POOL,
    ),
    Shot("wheel", "The song wheel's groups", players("Alex"), 10, TUNNEL),
    Shot(
        "wheel-2p",
        "The song wheel for two players",
        ["--show-all", "--mode", "2P", *players("Alex", "Kids"), *press("3:start")],
        12,
        GLOW,
    ),
    Shot(
        "gameplay-3p",
        "Three players in a song",
        ["--autoplay", *FROM_SAMPLE, "--mode", "3P", *players("Alex", "Sam", "Kids")],
        18,
        TUNNEL,
        "Sevish - Some Things Must (OutFox Edit)",
    ),
    Shot(
        "results-2p",
        "Results, two players",
        ["--autoplay", "--show-all", "--mode", "2P", *players("Alex", "Kids")],
        104,
        SPACE,
        "Pekoneko - Umi's Secret (Chiptune Mix)",
        "21,-4",
    ),
    Shot("new-preset", "A new profile", [*ONE, *press("6:right", "7:start")], 9, kind="png"),
    Shot("controls", "Settings: controls", settings(0), 9, kind="png"),
    Shot("settings", "Settings: game and menus", settings(3), 9, kind="png"),
    Shot("settings-display", "Settings: display", settings(2), 9, kind="png"),
    Shot("settings-theme", "Settings: theme and colours", settings(8), 11, kind="png"),
    Shot("settings-lights", "Settings: lights", settings(9), 9, kind="png"),
    Shot("training", "The training city: a tower for each skill", ["--course", "hub"], 6, film=True),
    Shot("training-intro", "The first lesson: which foot goes where", ["--course", "intro", "--visualizer"], 30, LESSONS, film=True),
]


# ---- the songs and presets ---------------------------------------------------
def fetch(url, folder):
    """The unpacked zip at `url`, downloaded the first time."""
    done = folder / ".done"
    if done.exists():
        return folder
    print(f"downloading {url}")
    folder.mkdir(parents=True, exist_ok=True)
    archive = folder.with_suffix(".zip")
    with urllib.request.urlopen(url) as r, open(archive, "wb") as f:
        shutil.copyfileobj(r, f)
    root = folder.resolve()
    with zipfile.ZipFile(archive) as z:
        for info in z.infolist():
            # The songs were zipped on Windows, with backslashes.
            to = (root / info.filename.replace("\\", "/")).resolve()
            if info.is_dir() or info.filename.endswith("\\"):
                continue
            if root not in to.parents:
                sys.exit(f"unexpected path in {url}: {info.filename}")
            to.parent.mkdir(parents=True, exist_ok=True)
            with z.open(info) as src, open(to, "wb") as dst:
                shutil.copyfileobj(src, dst)
    archive.unlink()
    done.touch()
    return folder


def song_folders(root):
    """{song folder name: folder} below `root`."""
    return {f.parent.name: f.parent for f in sorted(root.rglob("*.ssc"))}


def lesson_presets():
    """The presets the game shows behind lessons, as paths below the preset folder."""
    lines = (REPO / "assets/visualizer/lessons.txt").read_text(encoding="utf-8").splitlines()
    return [Path(line) for line in lines if line.endswith(".milk")]


# ---- made-up history ---------------------------------------------------------
def tag(text, name):
    m = re.search(rf"#{name}:([^;#]*)", text)  # one chart lacks its semicolon
    return m.group(1) if m else ""


def beat_values(text):
    pairs = (x.split("=")[:2] for x in re.sub(r"\s", "", text).split(",") if "=" in x)
    return [(float(b), float(v)) for b, v in pairs]


def chart_rows(ssc, index):
    """[(row, seconds, columns)] of one single chart."""
    text = re.sub(r"//.*", "", ssc.read_text(encoding="utf-8-sig"))
    head, *charts = text.split("#NOTEDATA:;")
    chart = charts[index]
    bpms = beat_values(tag(chart, "BPMS") or tag(head, "BPMS"))
    stops = beat_values(tag(chart, "STOPS") or tag(head, "STOPS"))
    offset = float(tag(chart, "OFFSET") or tag(head, "OFFSET") or 0)

    def seconds(beat):
        t = 0.0
        for i, (start, bpm) in enumerate(bpms):
            end = bpms[i + 1][0] if i + 1 < len(bpms) else math.inf
            if beat > start:
                t += (min(beat, end) - start) * 60 / bpm
        return t + sum(length for b, length in stops if b < beat) - offset

    rows = []
    for m, measure in enumerate(tag(chart, "NOTES").split(",")):
        lines = measure.split()
        for i, line in enumerate(lines):
            columns = [c for c, ch in enumerate(line[:4]) if ch in "124"]
            if columns:
                beat = m * 4 + 4 * i / len(lines)
                rows.append((round(beat * 48), seconds(beat), columns))
    return rows


def imagine_play(rng, rows, speed, spread, late):
    """How a player of that speed limit steps the chart: judged events and totals."""
    times = [r[1] for r in rows]
    events, judged, offsets, life_log = [], [0] * 6, [], []
    life, form, next_log, combo, best = 0.5, 0.0, 0.0, 0, 0
    for i, (row, t, columns) in enumerate(rows):
        gap = times[i] - times[i - 1] if i else 9
        first = i
        while first > 0 and t - times[first - 1] < 1.6:
            first -= 1
        effort = 0.72 * (i - first + 1) / 1.6 + 0.28 * min(1 / max(gap, 0.05), 14) + (len(columns) > 1)
        form = 0.96 * form + rng.gauss(0, 0.1)  # slow drift in and out of form
        strain = effort / speed + form * 0.35
        missed = rng.random() < 0.6 / (1 + math.exp(-(strain - 1.28) * 9))
        off = rng.gauss(late, spread * (1 + max(0, strain - 0.55) * 1.7))
        while next_log < t:
            life_log.append(round(life, 2))
            next_log += 0.5
        k = (
            5
            if missed or abs(off) > 179
            else next(q for q, w in enumerate((24, 46.5, 91.5, 136.5, 181.5)) if abs(off) <= w)
        )
        judged[k] += 1
        life = min(1, max(0.03, life + (0.008, 0.008, 0.004, 0, -0.04, -0.08)[k]))
        combo = combo + 1 if k < 3 else 0
        best = max(best, combo)
        for c in columns:
            if k == 5:
                events.append(dict(t=round(t + 0.1815, 3), r=row, c=c, k="Miss"))
            else:
                events.append(dict(t=round(t + off / 1000, 3), r=row, c=c, k=f"W{k + 1}", o=round(off, 1)))
                offsets.append(off)
    events.sort(key=lambda e: e["t"])
    accuracy = sum(max(0, 3 - k) * n for k, n in enumerate(judged)) / (3 * len(rows))
    return events, judged, accuracy, best, offsets, life_log


def grade(accuracy):
    steps = (("AAA", 1), ("AA", 0.93), ("A", 0.8), ("B", 0.65), ("C", 0.45))
    return next((g for g, least in steps if accuracy >= least), "D")


def write_players(song_cache, songs, out):
    """profile.toml, launchers.toml and a play log for PLAYERS, as if they had
    been playing the Starter songs for a few weeks until an hour ago. An older
    play log format on purpose: the game reads all of them."""
    now = int(time.time()) - 3600
    charts = []
    for entry in song_cache["entries"]:
        meta = entry["meta"]
        ssc = songs[meta["summary"]["id"].split("/", 1)[1]] / Path(entry["file"]).name
        for chart in meta["summary"]["charts"]:
            if chart["style"] == "single" and (rows := chart_rows(ssc, chart["index"])):
                charts.append((meta, chart, rows))
    toml, best, logs = [], {}, {}
    for seed, p in enumerate(PLAYERS, 1):
        rng = random.Random(seed * 101)
        pool = [c for c in charts if p.levels[0] <= c[1]["rating_x10"] / 10 <= p.levels[1]]
        rng.shuffle(pool)
        # The song on the wheel's picture has been played.
        pool.sort(key=lambda c: "Beatucada" not in c[0]["summary"]["title"])
        picked = (pool * (p.songs // len(pool) + 1))[: p.songs]
        rng.shuffle(picked)
        plays, sessions, steps = p.totals
        toml.append(
            f"[players.{p.name}]\nplays_total = {plays}\nsessions_total = {sessions}\n"
            f"steps_total = {steps}\nlast_play = {now}\n"
        )
        for i, (meta, chart, rows) in enumerate(picked):
            ago = p.songs - 1 - i
            session = ago // 5
            at = int(now - session * 2.6 * 86400 - ago % 5 * 260)
            better = 1 - 0.13 * (1 - i / p.songs)  # a little every week
            events, judged, accuracy, combo, offsets, life = imagine_play(
                rng, rows, p.speed * better, p.spread / better**1.3, p.late
            )
            song = meta["summary"]
            level = chart["rating_x10"] / 10
            fitness = round(level - 0.3 + rng.uniform(-0.4, 0.3), 2)
            technical = round(level + rng.uniform(-0.4, 0.3), 2)
            difficulty = chart["difficulty"].capitalize()
            counts = meta["stats"][chart["index"]]
            day = time.strftime("%Y-%m-%d", time.localtime(at - 4 * 3600))
            line = dict(
                v=8,
                time=at,
                day=day,
                profile=p.name,
                session=sessions - session,
                chart=dict(
                    song=song["id"],
                    title=song["title"],
                    artist=song["artist"],
                    pack=song["pack"],
                    hash=meta["hash"],
                    length=meta["length"],
                    style="dance-single",
                    difficulty=difficulty,
                    meter=chart["meter"],
                    chart=chart["index"],
                    counts=counts,
                ),
                setup=dict(
                    mode="SOLO",
                    player=1,
                    players=1,
                    speed_mod=p.mod,
                    mods={},
                    music_rate=1.0,
                    fail="at_end",
                    global_offset_ms=0.0,
                    visual_offset_ms=0.0,
                    play_style="pad",
                    input="pad",
                    song_fix_ms=0.0,
                    audio_device="sample",
                    audio_latency_ms=0.0,
                ),
                result=dict(
                    percent=round(accuracy * 100, 2),
                    grade=grade(accuracy),
                    failed=False,
                    away=0.0,
                    abandoned=False,
                    judgments=judged,
                    holds_ok=counts["holds"],
                    holds_ng=0,
                    max_combo=combo,
                    steps_hit=len(offsets),
                    mean_offset_ms=round(sum(offsets) / len(offsets), 2),
                    median_abs_offset_ms=round(sorted(map(abs, offsets))[len(offsets) // 2], 2),
                    unsaved=False,
                ),
                rating=dict(algorithm=3, overall=level, fitness=fitness, technical=technical, features={}),
                life=life,
                events=events,
            )
            logs.setdefault(day[:7], []).append((at, json.dumps(line, separators=(",", ":"))))
            toml.append(
                f"[[players.{p.name}.skill]]\nat = {at}\nchart = {json.dumps(song['id'] + '|dance-single|' + difficulty)}\n"
                f"overall = {level}\nfitness = {fitness}\ntechnical = {technical}\n"
                f"accuracy = {accuracy:.4f}\nfailed = false\nweight = 1.0\n"
            )
            key = (p.name, song["id"], difficulty)
            if key not in best or accuracy > best[key][0]:
                best[key] = (accuracy, judged, counts["holds"], combo, p.mod, at)
    for (name, song, difficulty), (accuracy, judged, holds, combo, mod, at) in best.items():
        names = ("marvelous", "perfect", "great", "good", "boo", "miss")
        toml.append(
            f'[[scores]]\nprofile = "{name}"\nsong = {json.dumps(song)}\nstyle = "dance-single"\n'
            f'difficulty = "{difficulty}"\n\n[scores.score]\npercent = {accuracy * 100:.6f}\n'
            + "".join(f"{n} = {v}\n" for n, v in zip(names, judged))
            + f'ok = {holds}\nng = 0\nmax_combo = {combo}\nfailed = false\ngrade = "{grade(accuracy)}"\n'
            f'speed_mod = "{mod}"\nachieved = {at}\n'
        )
    (out / "plays").mkdir(parents=True)
    (out / "profile.toml").write_text("\n".join(toml), encoding="utf-8")
    for month, lines in logs.items():
        text = "".join(line + "\n" for _, line in sorted(lines))
        (out / "plays" / f"{month}.jsonl").write_text(text, encoding="utf-8")
    # What training measured: steps a second per lesson, and its last tests' medals.
    eases = dict(
        timing=1.0,
        streams=1.0,
        jumps=0.62,
        holds=0.8,
        offbeat=0.75,
        doubles=0.9,
        triples=0.95,
        repeats=0.7,
        bursts=1.2,
        crossovers=0.66,
        stamina=0.85,
        bombs=0.5,
    )
    training = {
        p.name: {
            "pad": dict(
                limits={k: dict(speed=round(p.speed * v, 2), unsure=0.12, at=now) for k, v in eases.items()},
                medals={k: 1 + i % 3 for i, k in enumerate(eases) if i % 4 != 3},
                best={k: round(p.speed * v * 0.95, 2) for k, v in eases.items()},
                spread_ms=p.spread,
                intro=True,
                assessed=now,
                level=p.speed,
                level_at=now,
                runs=14,
                recent=["jumps", "streams", "crossovers"],
                steps=9200,
                best_combo=214,
                days=3,
                day=time.strftime("%Y-%m-%d", time.localtime(now - 86400)),
            )
        }
        for p in PLAYERS
    }
    (out / "training.json").write_text(json.dumps(dict(profiles=training)), encoding="utf-8")
    (out / "launchers.toml").write_text("\n".join(launcher(p) for p in PLAYERS), encoding="utf-8")


def launcher(p):
    low, usual, high = p.range
    values = dict(
        name=p.name,
        speed_mod=p.mod,
        min=low,
        nominal=usual,
        max=high,
        fail="at_end",
        background_brightness=0.7,
        play_style="pad",
        difficulty="adaptive",
    )
    return "[[launcher]]\n" + "".join(f"{k} = {json.dumps(v)}\n" for k, v in values.items())


# ---- running the game --------------------------------------------------------
SETTINGS = """\
[video]
song_background = "visualizer_only"
visualizer_shuffle = false
visualizer_presets = "all"
visualizer_heavy = "keep"
visualizer_resolution = "720p"
fps_warning = false
target_fps = "60"

[update]
mode = "off"
"""


def run_game(game, args, log, slop="", timeout=300):
    env = dict(os.environ, SDL_AUDIO_DRIVER="dummy", STEPCRAFT_AUTOPLAY_COUNTS="1", STEPCRAFT_NO_UPDATE="1")
    if slop:
        env["STEPCRAFT_AUTOPLAY_SLOP"] = slop
    command = [str(game), *map(str, args)]
    if sys.platform.startswith("linux") and not (env.get("DISPLAY") or env.get("WAYLAND_DISPLAY")):
        command = ["xvfb-run", "-a", "-s", "-screen 0 1920x1080x24", *command]
        # Without a graphics card: Mesa's software Vulkan, where it is the only one there.
        lavapipe = Path("/opt/lavapipe/lvp_icd.json")
        if lavapipe.exists():
            env.setdefault("VK_ICD_FILENAMES", str(lavapipe))
    with open(log, "wb") as f:
        return subprocess.run(command, cwd=game.parent, env=env, stdout=f, stderr=f, timeout=timeout, check=False).returncode


def config_folder(work, base, shot, songs, presets):
    """A config folder of its own for one picture."""
    config = work / shot.name
    shutil.copytree(base, config)
    root = config / "songs" / "Starter Songs"
    root.mkdir(parents=True)
    for name, folder in songs.items():
        if shot.song in ("", name):
            shutil.copytree(folder, root / name)
    settings = SETTINGS + f"\n[machine.{MACHINE}.library]\nsong_roots = [{json.dumps(str(root.parent))}]\n"
    settings += f'\n[machine.{MACHINE}.video]\nresolution = "1920x1080"\nquality = "high"\n'
    (config / "settings.toml").write_text(settings, encoding="utf-8")
    if shot.preset:
        folder = config / "Visualizer"
        if shot.preset == LESSONS:
            for path in lesson_presets():
                (folder / path).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(presets[path.stem], folder / path)
        else:
            folder.mkdir()
            shutil.copy(presets[shot.preset], folder)
    return config


MACHINE = {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")


def take(game, work, base, shot, songs, presets, out):
    from PIL import Image

    config = config_folder(work, base, shot, songs, presets)
    log = work / f"{shot.name}.log"
    args = ["--config-dir", config]
    if shot.film:
        code = run_game(game, [*args, "training-film", "--out", config / "film", "--shots", shot.at, *shot.args], log)
        pictures = sorted((config / "film").glob("*.png"))
    else:
        picture = config / "shot.png"
        args += ["--windowed", *shot.args]
        if "--locked" not in shot.args:
            args.append("--unlocked")
        args += ["--screenshot-after", shot.at, "--screenshot-path", picture, "--quit-after", shot.at + 1.5]
        code = run_game(game, args, log, shot.slop, shot.at + 120)
        pictures = [picture] if picture.exists() else []
    if code or len(pictures) != 1:
        tail = "\n".join(log.read_text(errors="replace").splitlines()[-15:])
        raise RuntimeError(f"{shot.name}: exit code {code}, {len(pictures)} pictures\n{tail}")
    if shot.preset and "projectM unavailable" in log.read_text(errors="replace"):
        raise RuntimeError(
            f"{shot.name}: projectM didn't load, so the background is the wrong one (is its library beside the game?)"
        )
    file = out / f"{shot.name}.{shot.kind}"
    with Image.open(pictures[0]) as im:
        if im.size != (1920, 1080):
            raise RuntimeError(f"{shot.name}: the picture is {im.size}, not 1920x1080")
        im = im.convert("RGB")
        if shot.kind == "png":
            im.quantize(256).save(file, optimize=True)
        else:
            im.save(file, quality=88, optimize=True, progressive=True)
    return file


def visualizer_picture(out):
    """visualizer.jpg: four of the others that show a MilkDrop preset, two by two."""
    from PIL import Image

    parts = [out / f"{n}.jpg" for n in ("song-wheel", "gameplay-2p", "results", "gameplay")]
    if not all(p.exists() for p in parts):
        return
    sheet = Image.new("RGB", (1920, 1080))
    for i, part in enumerate(parts):
        with Image.open(part) as im:
            sheet.paste(im.resize((960, 540), Image.Resampling.LANCZOS), (i % 2 * 960, i // 2 * 540))
    sheet.save(out / "visualizer.jpg", quality=88, optimize=True, progressive=True)


def main():
    a = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    a.add_argument(
        "--game",
        type=Path,
        default=REPO / "target/release" / ("stepcraft.exe" if os.name == "nt" else "stepcraft"),
        help="the game to run (default: target/release)",
    )
    a.add_argument("--only", default="", help="just these pictures, with commas between")
    a.add_argument("--out", type=Path, default=OUT, help="where the pictures go (default: docs/screenshots)")
    a.add_argument("--jobs", type=int, default=1, help="how many to take at once (default 1)")
    a.add_argument("--list", action="store_true", help="list the pictures and stop")
    a.add_argument("--keep", type=Path, help="keep the logs and config folders here")
    args = a.parse_args()
    if args.list:
        for s in SHOTS:
            print(f"{s.name:16} {s.about}")
        return
    wanted = {n for n in args.only.split(",") if n}
    if unknown := wanted - {s.name for s in SHOTS}:
        sys.exit(f"no picture called {', '.join(sorted(unknown))}; see --list")
    game = args.game.resolve()
    if not game.exists():
        sys.exit(f"{game} isn't there: build it, or point --game at a release")
    songs = song_folders(fetch(SONGS_URL, CACHE / "songs"))
    presets = {p.stem: p for p in fetch(PRESETS_URL, CACHE / "presets").rglob("*.milk")}
    if missing := ({s.preset for s in SHOTS} - {"", LESSONS} | {p.stem for p in lesson_presets()}) - presets.keys():
        sys.exit(f"these presets aren't in the pack: {missing}")
    args.out.mkdir(parents=True, exist_ok=True)
    failed = 0
    with tempfile.TemporaryDirectory(prefix="screenshots-") as tmp:
        work = args.keep.resolve() if args.keep else Path(tmp)
        work.mkdir(parents=True, exist_ok=True)
        base = work / "players"
        for old in [base, *(work / s.name for s in SHOTS)]:
            shutil.rmtree(old, ignore_errors=True)
        # One short run reads the songs, so that their ratings are there to
        # make up the players' scores from.
        scan = Shot("scan", "", [], 0)
        shutil.rmtree(work / "scan", ignore_errors=True)
        (work / "empty").mkdir(exist_ok=True)
        config = config_folder(work, work / "empty", scan, songs, presets)
        run_game(game, ["--config-dir", config, "--windowed", "--quit-after", 6], work / "scan.log")
        write_players(json.loads((config / "song-cache.json").read_text(encoding="utf-8")), songs, base)
        with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
            jobs = {
                pool.submit(take, game, work, base, s, songs, presets, args.out): s
                for s in SHOTS
                if not wanted or s.name in wanted
            }
            for job in concurrent.futures.as_completed(jobs):
                try:
                    print(f"saved {job.result()}")
                except (RuntimeError, subprocess.TimeoutExpired) as e:
                    failed += 1
                    print(f"FAILED {e}", file=sys.stderr)
    visualizer_picture(args.out)
    if failed:
        sys.exit(1)


if __name__ == "__main__":
    main()
