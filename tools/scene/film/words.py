#!/usr/bin/env python3
"""Sets the film's lettering: tools/scene/film/words.py TEXT CUES.json FONT DIR     writes words.raw (1024 x 1024, a byte each) and lines.bin (crates/scene/src/film/words.rs)

  from CUE+S until CUE+S at X Y left|middle|right [each S] [shines]     a block: where its first line's edge or middle is, in hundredths of the picture;
      its lines follow. each: every letter by itself, S seconds after the one before. shines: letters of light
  huge|title|small|head|name|line TEXT                      a line, each kind with its own size; `gap` leaves some space
FONT: a variable one with a weight, such as Adwaita Sans (Inter, OFL). # begins a comment.
"""
import json
import pathlib
import struct
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFont

from script import names

SIDE, PAD, WIDE, HIGH = 1024, 12, 768, 576
# Size, weight, space between letters by the size, capitals, height of the line, how bright.
KINDS = {"huge": (88, 230, .34, True, 110, 1.0), "title": (45, 250, .30, True, 66, 1.0), "small": (19, 400, .06, False, 30, .85), "head": (15, 500, .20, True, 25, .66), "name": (25, 380, .03, False, 32, 1.0),
         "line": (21, 380, .03, False, 30, .95)}


def draw(font, kind, text):
    size, weight, space, capitals, _, bright = KINDS[kind]
    f = ImageFont.truetype(font, size * 4)
    axes = [a["name"] for a in f.get_variation_axes()]
    f.set_variation_by_axes([weight if "eight" in str(n) else a["default"] for n, a in zip(axes, f.get_variation_axes())])
    text = text.upper() if capitals else text
    at, places = 0, []
    for i, c in enumerate(text):
        places.append(at)
        at += f.getlength(text[i:i + 2]) - f.getlength(text[i + 1:i + 2]) + space * size * 4
    width = int(at - space * size * 4) // 4 + 1
    big = Image.new("L", ((width + PAD * 2) * 4, (size * 3 // 2 + PAD * 2) * 4))
    pen = ImageDraw.Draw(big)
    for c, x in zip(text, places):
        pen.text((x + PAD * 4, PAD * 4), c, 255, f)
    a = np.asarray(big.resize((big.width // 4, big.height // 4), Image.BOX), float)
    # A field has every other line: thin strokes that lie in one of them only would flicker.
    a = (np.roll(a, 1, 0) + 2 * a + np.roll(a, -1, 0)) / 4 * 1.12 * bright
    gaps = [int((x - space * size * 2) / 4) + PAD for x in places[1:]]
    return a.clip(0, 255).astype(np.uint8), width, gaps


def main():
    text, cues, font, out = sys.argv[1:]
    known, out = names(json.loads(pathlib.Path(cues).read_text())), pathlib.Path(out)

    def when(word):
        name = word.rstrip("0123456789.").rstrip("+-")
        return known[name] + float(word[len(name):] or 0) if name else float(word)

    sheet, x, y, high, lines, block, down = np.zeros((SIDE, SIDE), np.uint8), 0, 0, 0, [], None, 0
    for n, line in enumerate(pathlib.Path(text).read_text().splitlines(), 1):
        words = line.split("#")[0].split()
        if not words:
            continue
        if words[0] == "from":
            assert words[2] == "until" and words[4] == "at", f"line {n}"
            block, down = (when(words[1]), when(words[3]), float(words[5]) / 100 * WIDE, float(words[6]) / 100 * HIGH, words[7], float(words[words.index("each") + 1]) if "each" in words else 0, float("shines" in words)), 0
            continue
        if words[0] == "gap":
            down += 16
            continue
        a, width, gaps = draw(font, words[0], " ".join(words[1:]))
        h, w = a.shape
        assert w <= SIDE, f"line {n} is too long"
        if x + w > SIDE:
            x, y, high = 0, y + high, 0
        assert y + h <= SIDE, "too much for one texture"
        sheet[y:y + h, x:x + w] = a
        start, end, left, top, side, each, shines = block
        left += {"left": 0, "middle": -width / 2, "right": -width}[side] - PAD
        assert left + PAD >= WIDE * .06 and left + PAD + width <= WIDE * .94 and top + down <= HIGH * .93, f"line {n} is too near the edge for a tube"
        # One by one: the picture is cut in the middle of the gaps.
        cuts = [0, *gaps, w] if each else [0, w]
        for i, (l, r) in enumerate(zip(cuts, cuts[1:])):
            lines.append(struct.pack("<12f", start + i * each, end, (left + l) / WIDE, (top + down - PAD) / HIGH, (r - l) / WIDE, h / HIGH, (x + l) / SIDE, y / SIDE, (r - l) / SIDE, h / SIDE, shines, 0))
        x, high, down = x + w, max(high, h), down + KINDS[words[0]][4]
    out.mkdir(parents=True, exist_ok=True)
    (out / "words.raw").write_bytes(sheet.tobytes())
    (out / "lines.bin").write_bytes(struct.pack("<I", len(lines)) + b"".join(lines))
    print(f"{len(lines)} lines, {y + high} of {SIDE} rows used")


if __name__ == "__main__":
    main()
