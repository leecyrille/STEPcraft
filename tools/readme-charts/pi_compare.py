"""Draws the README's Raspberry Pi 4 comparison: docs/charts/pi4-compare-{light,dark}.svg

Run from the repository root: python tools/readme-charts/pi_compare.py
Every bar uses the same scale, so lengths compare across all three panels.
"""
from pathlib import Path

GAMES = ["StepStream", "OutFox", "ITGmania", "StepMania"]
# (title, display rate, [(normal chart, chart full of mines), ...] in the order of GAMES), average fps
PANELS = [
    ("720p, 60 Hz display", 60, [(60.0, 60.0), (60.0, 52.9), (41.4, 45.5), (39.7, 36.6)]),
    ("1080p, 60 Hz display", 60, [(60.0, 60.0), (25.8, 23.3), (25.9, 27.9), (22.6, 21.0)]),
    ("720p, simulated 120 Hz display", 120, [(119.7, 118.8), (61.5, 55.5), (45.6, 50.4), (40.1, 37.3)]),
]
THEMES = {
    "light": dict(bg="#ffffff", edge="#e7e7e7", ink="#191919", soft="#666666", axis="#c2c2c2",
                  hero=("#d6006e", "#f06bab"), other=("#7d7d7d", "#b3b3b3")),
    "dark": dict(bg="#191919", edge="#303030", ink="#efefef", soft="#9c9c9c", axis="#474747",
                 hero=("#ff3d9a", "#a32562"), other=("#a3a3a3", "#626262")),
}
W, H = 960, 640
PX = 4.9  # pixels per fps, everywhere
BAR, GAP, ROW, NAME = 13, 2, 44, 104


def bar(x, y, w, fill):
    r = 4
    return (f'<path d="M{x} {y}h{w - r:.1f}a{r} {r} 0 0 1 {r} {r}v{BAR - 2 * r}a{r} {r} 0 0 1 -{r} {r}'
            f'h-{w - r:.1f}z" fill="{fill}"/>')


def text(x, y, s, fill, size=15, weight=400, anchor="start"):
    return f'<text x="{x:.1f}" y="{y:.1f}" fill="{fill}" font-size="{size}" font-weight="{weight}" text-anchor="{anchor}">{s}</text>'


def panel(x, y, title, rate, rows, t):
    out = [text(x, y, title, t["ink"], 17, 600)]
    x0, top = x + NAME, y + 34
    bottom = top + len(rows) * ROW - (ROW - 2 * BAR - GAP)
    line = x0 + rate * PX
    out.append(text(line, top - 11, f"{rate} fps", t["soft"], 13, 400, "middle"))
    for i, (game, values) in enumerate(zip(GAMES, rows)):
        ry = top + i * ROW
        hero = i == 0
        out.append(text(x0 - 12, ry + BAR + 6, game, t["ink"], 15, 700 if hero else 400, "end"))
        for k, v in enumerate(values):
            by = ry + k * (BAR + GAP)
            out.append(bar(x0, by, v * PX, t["hero" if hero else "other"][k]))
            tip = max(x0 + v * PX, line if v > rate - 9 else 0) + 7
            out.append(text(tip, by + BAR - 2, f"{v:.1f}", t["ink"], 13, 700 if hero else 400))
    out.append(f'<path d="M{x0} {top - 6}V{bottom + 6}" stroke="{t["axis"]}" stroke-width="1"/>')
    out.append(f'<path d="M{line:.1f} {top - 6}V{bottom + 6}" stroke="{t["soft"]}" stroke-width="1.5" stroke-dasharray="6 4"/>')
    return "".join(out)


def draw(name, t):
    label = "; ".join(f"{p[0]}: " + ", ".join(f"{g} {a} and {b}" for g, (a, b) in zip(GAMES, p[2])) for p in PANELS)
    s = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" width="{W}" height="{H}" role="img" '
         f'aria-label="Average frames per second on a Raspberry Pi 4, normal chart and chart full of mines. {label}" '
         'font-family="-apple-system,BlinkMacSystemFont,\'Segoe UI\',\'Noto Sans\',Helvetica,Arial,sans-serif">',
         f'<rect x=".5" y=".5" width="{W - 1}" height="{H - 1}" rx="12" fill="{t["bg"]}" stroke="{t["edge"]}"/>',
         text(32, 48, "Frame rate in a song on a Raspberry Pi 4", t["ink"], 24, 700),
         text(32, 74, "Average frames per second that reached the display. The dashed line is the display's own rate.", t["soft"], 15)]
    x = 32
    for k, what in enumerate(["Normal chart", "Chart full of mines"]):
        s.append(f'<rect x="{x}" y="94" width="14" height="13" rx="3" fill="{t["hero"][k]}"/>'
                 f'<rect x="{x + 16}" y="94" width="14" height="13" rx="3" fill="{t["other"][k]}"/>')
        s.append(text(x + 38, 105.5, what, t["ink"], 14))
        x += 160
    for (px, py), (title, rate, rows) in zip([(32, 152), (496, 152), (32, 412)], PANELS):
        s.append(panel(px, py, title, rate, rows, t))
    s.append("</svg>")
    out = Path(__file__).resolve().parents[2] / "docs" / "charts" / f"pi4-compare-{name}.svg"
    out.write_text("".join(s) + "\n", encoding="utf-8", newline="\n")


for name, theme in THEMES.items():
    draw(name, theme)
