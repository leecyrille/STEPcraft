#!/usr/bin/env python3
"""Which step patterns a player misses: a breakdown of StepStream play logs.

Reads <config>/plays/*.jsonl (docs/SPEC.md "Player totals and the play log")
and classifies every tap from the events alone (no simfile needed): jumps,
jacks, crossovers, streams and where in a stream, local density, and (play
log v3, which has chart rows) the note's quantization. For each class it
prints how often it was missed, how often it was Great or worse, and the
mean timing offset (negative = early).

    python3 tools/analytics/patterns.py PLAYS.jsonl [...] [--profile NAME]

Stdlib only. The heuristics (stream gap 0.2 s, 8+ rows, crossover = left,
middle, right on alternating feet) are first guesses (Claude Opus 5.5, Dec
2026); see AGENTS.md about offering a re-review.
"""

import argparse
import json
from collections import defaultdict

STREAM_GAP = 0.2  # seconds between rows inside a stream
STREAM_MIN = 8  # rows
JACK_GAP = 0.3
QUANT = {0: "4th", 24: "8th", 16: "12th", 32: "12th", 12: "16th", 36: "16th"}


def quant(r):
    if r is None:
        return None
    q = r % 48
    if q in QUANT:
        return QUANT[q]
    if q % 6 == 0:
        return "32nd"
    if q % 8 == 0:
        return "24th"
    return "odd"


def rows_of(events):
    """Tap events grouped into rows (same note time), in time order."""
    taps = [e for e in events if e["k"].startswith("W") or e["k"] == "Miss"]
    taps.sort(key=lambda e: e["t"])
    rows = []
    for e in taps:
        if rows and abs(rows[-1][0]["t"] - e["t"]) < 0.001:
            rows[-1].append(e)
        else:
            rows.append([e])
    return rows


def classify(rows, columns):
    """Yields (row index, set of class labels) per row."""
    n = len(rows)
    t = [r[0]["t"] for r in rows]
    gap_prev = [None] + [t[i] - t[i - 1] for i in range(1, n)]
    # Streams: maximal runs with gaps under STREAM_GAP.
    stream_of = [None] * n
    i = 0
    while i < n:
        j = i
        while j + 1 < n and t[j + 1] - t[j] < STREAM_GAP:
            j += 1
        if j - i + 1 >= STREAM_MIN:
            for k in range(i, j + 1):
                stream_of[k] = (i, j)
        i = j + 1
    out = []
    for i, row in enumerate(rows):
        labels = set()
        cols = sorted(e["c"] for e in row)
        if len(cols) >= 3:
            labels.add("hand")
        elif len(cols) == 2:
            labels.add("jump")
        else:
            labels.add("single")
        g = gap_prev[i]
        if g is not None and len(cols) == 1 and len(rows[i - 1]) == 1:
            if rows[i - 1][0]["c"] == cols[0] and g < JACK_GAP:
                labels.add("jack")
        # Crossover (singles): left, middle, right (or mirrored) on three
        # quick single rows, so alternating feet cross on the third.
        if columns == 4 and i >= 2 and all(len(rows[k]) == 1 for k in (i - 2, i - 1, i)):
            a, b, c = rows[i - 2][0]["c"], rows[i - 1][0]["c"], cols[0]
            quick = t[i] - t[i - 2] < 2 * 0.3
            if quick and b in (1, 2) and {a, c} == {0, 3}:
                labels.add("crossover")
        s = stream_of[i]
        if s:
            length = s[1] - s[0] + 1
            pos = i - s[0]
            labels.add("stream")
            labels.add("stream 8-15" if length < 16 else "stream 16-31" if length < 32 else "stream 32+")
            if pos >= 16:
                labels.add("stream: past note 16")
            if s[1] - i < 4:
                labels.add("stream: last 4")
        elif g is not None and g >= 0.4:
            labels.add("after a break (0.4 s+)")
        # Local density: rows in the 2 s around it.
        dens = sum(1 for k in range(max(0, i - 40), min(n, i + 40)) if abs(t[k] - t[i]) <= 1.0) / 2.0
        labels.add("density <4 rows/s" if dens < 4 else "density 4-6" if dens < 6 else "density 6-8" if dens < 8 else "density 8+ rows/s")
        q = quant(row[0].get("r"))
        if q:
            labels.add("quant " + q)
        out.append(labels)
    return out


class Stat:
    def __init__(self):
        self.n = 0
        self.miss = 0
        self.great_or_worse = 0
        self.offsets = []

    def add(self, e):
        self.n += 1
        if e["k"] == "Miss":
            self.miss += 1
            self.great_or_worse += 1
        elif e["k"] in ("W3", "W4", "W5"):
            self.great_or_worse += 1
        if e.get("o") is not None:
            self.offsets.append(e["o"])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("files", nargs="+")
    ap.add_argument("--profile")
    a = ap.parse_args()
    stats = defaultdict(Stat)
    plays = []
    for path in a.files:
        with open(path, encoding="utf-8") as f:
            for line in f:
                if line.strip():
                    plays.append(json.loads(line))
    if a.profile:
        plays = [p for p in plays if p["profile"] == a.profile]
    for p in plays:
        if p["result"].get("abandoned"):  # play log v4
            continue
        style = p["chart"]["style"]
        columns = 8 if "double" in style else 4
        rows = rows_of(p["events"])
        # Up to the fail point only: after it the player may have given up.
        end = p["result"].get("failed_at") or 1e9
        for row, labels in zip(rows, classify(rows, columns)):
            if row[0]["t"] > end:
                continue
            for e in row:
                stats["all"].add(e)
                for l in labels:
                    stats[l].add(e)
    print(f"{len(plays)} plays\n")
    print(f"{'class':28} {'notes':>6} {'miss%':>6} {'<=Great%':>9} {'mean ms':>8}")
    base = stats["all"]
    order = sorted(stats, key=lambda k: (k != "all", k))
    for k in order:
        s = stats[k]
        if s.n < 20:
            continue
        mean = sum(s.offsets) / len(s.offsets) if s.offsets else 0.0
        print(f"{k:28} {s.n:6} {100 * s.miss / s.n:6.1f} {100 * s.great_or_worse / s.n:9.1f} {mean:8.1f}")
    if base.n:
        print(f"\n(all notes: miss {100 * base.miss / base.n:.1f}%)")


if __name__ == "__main__":
    main()
