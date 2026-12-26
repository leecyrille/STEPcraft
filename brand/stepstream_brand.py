#!/usr/bin/env python3
"""StepStream front-end launcher logos (MIT licensed).

Renders front-end (CoinOps etc.) launcher logos: the StepStream logo
(out/StepStream-logo.png, the DesignCraft export also used by the game) on the
left, the launcher's speed mod and difficulty range on the right.

Usage:
  python stepstream_brand.py                         # sample launcher logos
  python stepstream_brand.py --mod C450 --range 7-11 # one launcher logo

Requires Pillow. Fonts live in ./fonts (SIL Open Font License).
"""
import argparse
import os

from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
FONTS = os.path.join(HERE, "fonts")
LOGO = os.path.join(HERE, "out", "StepStream-logo.png")

WHITE = (255, 255, 255, 255)
PINK = (236, 0, 140, 255)
INK = (10, 10, 14, 255)          # text outline colour
SS = 4                           # supersampling factor
STEP_FONT = "TitanOne-Regular.ttf"   # the mod/range text (the game's number face)


def font(name, size):
    return ImageFont.truetype(os.path.join(FONTS, name), size)


def finish(im):
    w, h = im.size
    return im.resize((w // SS, h // SS), Image.LANCZOS)


def make_launcher(mod, rng, width=1200, height=450):
    """Front-end logo: the StepStream logo on the left, mod/range on the right."""
    logo = Image.open(LOGO).convert("RGBA")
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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--step-font", default=STEP_FONT, help="font file for the mod text")
    ap.add_argument("--mod", help="speed mod text, e.g. C450")
    ap.add_argument("--range", dest="rng", help="difficulty range, e.g. 7-11")
    ap.add_argument("--out", default=os.path.join(HERE, "out"))
    a = ap.parse_args()
    globals()["STEP_FONT"] = a.step_font
    os.makedirs(a.out, exist_ok=True)

    if a.mod:
        im = make_launcher(a.mod, a.rng or "")
        im.save(os.path.join(a.out, f"stepstream-{a.mod}-{a.rng or 'all'}.png"))
        return

    for mod, rng in [("C450", "7-11"), ("1X", "3-5"), ("C150", "1-3")]:
        make_launcher(mod, rng).save(os.path.join(a.out, f"stepstream-{mod}-{rng}.png"))


if __name__ == "__main__":
    main()
