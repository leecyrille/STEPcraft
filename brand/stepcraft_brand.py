#!/usr/bin/env python3
"""STEPcraft brand generator (MIT licensed).

Renders the STEPcraft icon, the main logo, and front-end (CoinOps etc.)
launcher logos with the launcher's speed mod and difficulty range on the right.

Usage:
  python stepcraft_brand.py                         # icon, logo, sample launcher logos
  python stepcraft_brand.py --mod C450 --range 7-11 # one launcher logo
  python stepcraft_brand.py --script Pacifico-Regular.ttf  # swap the "craft" font

Requires Pillow. Fonts live in ./fonts (SIL Open Font License).
"""
import argparse
import math
import os

from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
FONTS = os.path.join(HERE, "fonts")

WHITE = (255, 255, 255, 255)
PINK = (236, 0, 140, 255)
INK = (10, 10, 14, 255)          # outline / dark panel colour
PANEL = (24, 24, 30, 255)
SS = 4                           # supersampling factor
STEP_FONT = "TitanOne-Regular.ttf"   # also used for the mod/range text
CRAFT_WIDTH = 0.88               # "craft" width as a fraction of STEP's width
CRAFT_DROP = 0.85                # "craft" baseline below STEP's baseline, x STEP height


def font(name, size):
    return ImageFont.truetype(os.path.join(FONTS, name), size)


# ---------------------------------------------------------------- arrows
ARROW = [(0, -1), (1.0, 0.0), (0.5, 0.0), (0.5, 0.95),
         (-0.5, 0.95), (-0.5, 0.0), (-1.0, 0.0)]
ANGLE = {"up": 0, "right": 90, "down": 180, "left": 270}


def arrow_pts(cx, cy, r, direction):
    t = math.radians(ANGLE[direction])
    c, s = math.cos(t), math.sin(t)
    return [(cx + r * (x * c - y * s), cy + r * (x * s + y * c)) for x, y in ARROW]


def draw_arrow(d, cx, cy, r, direction, fill, outline=None, ow=0):
    pts = arrow_pts(cx, cy, r, direction)
    if outline and ow:
        d.polygon(pts, fill=outline)
        d.line(pts + [pts[0]], fill=outline, width=int(ow * 2), joint="curve")
    d.polygon(pts, fill=fill)
    # soften the corners a little
    d.line(pts + [pts[0]], fill=fill, width=max(1, int(r * 0.08)), joint="curve")


def draw_cross(d, x, y, size, outline=True):
    """Four pad arrows in a plus layout inside a size x size box at (x, y)."""
    cell = size / 3
    r = cell * 0.46
    ow = cell * 0.06 if outline else 0
    for direction, (cx, cy), col in [
        ("up", (1.5, 0.5), WHITE), ("down", (1.5, 2.5), WHITE),
        ("left", (0.5, 1.5), PINK), ("right", (2.5, 1.5), PINK)]:
        draw_arrow(d, x + cx * cell, y + cy * cell, r, direction, col, INK, ow)


# ---------------------------------------------------------------- wordmark
def wordmark(script_font, scale=1.0, outline=True):
    """Return an RGBA image of STEP / craft at the given scale (supersampled)."""
    s = SS * scale
    fs = font(STEP_FONT, int(150 * s))
    sw = int(5 * s) if outline else 0
    W, H = int(700 * s), int(560 * s)
    im = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    sx0, sy0, sx1, sy1 = d.textbbox((W / 2, 220 * s), "STEP", font=fs, anchor="ms")
    step_w = sx1 - sx0
    # size "craft" so it spans ~CRAFT_WIDTH of STEP's width, centred under it
    size = int(125 * s)
    fc = font(script_font, size)
    cw = d.textbbox((0, 0), "craft", font=fc)[2] - d.textbbox((0, 0), "craft", font=fc)[0]
    fc = font(script_font, int(size * step_w * CRAFT_WIDTH / cw))
    # baseline of "craft" sits CRAFT_DROP of STEP's height below STEP's baseline,
    # so the x-height overlaps the bottom of STEP and the ascenders cut into it
    step_h = sy1 - sy0
    baseline = 220 * s + step_h * CRAFT_DROP
    d.text((W / 2, 220 * s), "STEP", font=fs, fill=WHITE, anchor="ms",
           stroke_width=sw, stroke_fill=INK)
    d.text((W / 2, baseline), "craft", font=fc, fill=PINK, anchor="ms",
           stroke_width=sw, stroke_fill=INK)
    return im.crop(im.getbbox())


def finish(im, pad=0):
    w, h = im.size
    out = im.resize((w // SS, h // SS), Image.LANCZOS)
    return out


# ---------------------------------------------------------------- outputs
def make_icon(size=1024):
    S = size * SS
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    m = S * 0.03
    d.rounded_rectangle([m, m, S - m, S - m], radius=S * 0.2, fill=PANEL,
                        outline=PINK, width=int(S * 0.025))
    inner = S * 0.78
    draw_cross(d, (S - inner) / 2, (S - inner) / 2, inner, outline=False)
    return finish(im)


def make_logo(script_font, outline=True):
    wm = wordmark(script_font, outline=outline)
    h = wm.size[1]
    gap = int(h * 0.08)
    cross = int(h * 1.0)
    W, H = cross + gap + wm.size[0], h
    im = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    draw_cross(ImageDraw.Draw(im), 0, 0, cross, outline=outline)
    im.alpha_composite(wm, (cross + gap, 0))
    return im


def make_launcher(script_font, mod, rng, width=1200, height=450):
    """Front-end logo: arrows + wordmark on the left, mod/range on the right."""
    logo = make_logo(script_font)
    S_W, S_H = width * SS, height * SS
    im = Image.new("RGBA", (S_W, S_H), (0, 0, 0, 0))
    # logo takes ~64% of the width, vertically centred
    target_w = int(S_W * 0.64)
    scale = min(target_w / logo.size[0], (S_H * 0.9) / logo.size[1])
    lg = logo.resize((int(logo.size[0] * scale), int(logo.size[1] * scale)), Image.LANCZOS)
    ly = (S_H - lg.size[1]) // 2
    im.alpha_composite(lg, (0, ly))

    # right-hand text block
    d = ImageDraw.Draw(im)
    x0 = lg.size[0] + int(S_W * 0.035)
    box_w = S_W - x0
    top_cy = S_H * 0.36
    bot_cy = S_H * 0.70

    def fit(text, max_h):
        size = int(max_h)
        while size > 10:
            f = font(STEP_FONT, size)
            l, t, r, b = d.textbbox((0, 0), text, font=f)
            if r - l <= box_w and b - t <= max_h:
                return f
            size = int(size * 0.95)
        return font(STEP_FONT, size)

    ow = int(S_H * 0.012)
    f1 = fit(mod, S_H * 0.30)
    f2 = fit(rng, S_H * 0.20)
    cx = x0 + box_w / 2
    d.text((cx, top_cy), mod, font=f1, fill=PINK, anchor="mm", stroke_width=ow, stroke_fill=INK)
    if rng:
        l, t, r, b = d.textbbox((0, 0), rng, font=f2, anchor="mm")
        fh = (b - t) * 1.05
        fw = fh * 0.5
        gap = fh * 0.18
        total = (r - l) + gap + fw
        tx = cx - total / 2 + (r - l) / 2
        d.text((tx, bot_cy), rng, font=f2, fill=WHITE, anchor="mm", stroke_width=ow, stroke_fill=INK)
        draw_foot(d, tx + (r - l) / 2 + gap, bot_cy - fh / 2, fh, WHITE, INK, ow)
    return finish(im)


def draw_foot(d, x, y, h, fill, outline=None, ow=0):
    """Small right-foot print: sole + heel + five toes, h tall, top-left at (x, y)."""
    w = h * 0.5
    shapes = [("e", x + w * 0.10, y + h * 0.22, x + w * 0.95, y + h * 0.72),   # ball of foot
              ("e", x + w * 0.20, y + h * 0.55, x + w * 0.85, y + h * 1.00),   # heel/arch
              ("e", x + w * 0.05, y + h * 0.00, x + w * 0.37, y + h * 0.20),   # big toe
              ("e", x + w * 0.38, y + h * 0.02, x + w * 0.58, y + h * 0.17),
              ("e", x + w * 0.58, y + h * 0.06, x + w * 0.75, y + h * 0.20),
              ("e", x + w * 0.74, y + h * 0.12, x + w * 0.89, y + h * 0.25),
              ("e", x + w * 0.86, y + h * 0.20, x + w * 0.99, y + h * 0.31)]
    if outline and ow:
        for _, a, b, c, e in shapes:
            d.ellipse([a - ow, b - ow, c + ow, e + ow], fill=outline)
    for _, a, b, c, e in shapes:
        d.ellipse([a, b, c, e], fill=fill)
    return w


def on_black(im):
    bg = Image.new("RGBA", im.size, (0, 0, 0, 255))
    bg.alpha_composite(im)
    return bg.convert("RGB")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--script", default="Yellowtail-Regular.ttf", help="font file for 'craft'")
    ap.add_argument("--step-font", default=STEP_FONT, help="font file for 'STEP' and the mod text")
    ap.add_argument("--mod", help="speed mod text, e.g. C450")
    ap.add_argument("--range", dest="rng", help="difficulty range, e.g. 7-11")
    ap.add_argument("--out", default=os.path.join(HERE, "out"))
    a = ap.parse_args()
    globals()["STEP_FONT"] = a.step_font
    os.makedirs(a.out, exist_ok=True)

    if a.mod:
        im = make_launcher(a.script, a.mod, a.rng or "")
        im.save(os.path.join(a.out, f"stepcraft-{a.mod}-{a.rng or 'all'}.png"))
        return

    icon = make_icon()
    icon.save(os.path.join(a.out, "stepcraft-icon-1024.png"))
    icon.save(os.path.join(a.out, "stepcraft-icon.ico"),
              sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    logo = finish(make_logo(a.script))
    logo.save(os.path.join(a.out, "stepcraft-logo.png"))
    for mod, rng in [("C450", "7-11"), ("1X", "3-5"), ("C150", "1-3")]:
        make_launcher(a.script, mod, rng).save(os.path.join(a.out, f"stepcraft-{mod}-{rng}.png"))


if __name__ == "__main__":
    main()
