#!/usr/bin/env python3
"""Sets the film's lettering: tools/scene/film/words.py TEXT CUES.json FONT DIR     writes words.raw (1024 x 1024, a byte each) and lines.bin (crates/scene/src/film/words.rs)

  from CUE+S until CUE+S at X Y left|middle|right [each S] [shines] [shade]     a block: where its first line's edge or middle is, in hundredths of the picture;
      its lines follow. each: every letter by itself, S seconds after the one before. shines: letters of light. shade: a soft dark behind the block
  huge|title|small|head|name TEXT                           a line, each kind with its own size; `gap` leaves some space
FONT: a variable one with a weight, such as Adwaita Sans (Inter, OFL). # begins a comment.
"""
import json
import pathlib
import struct
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFont

from script import names

SIDE, PAD, WIDE, HIGH, SOFT = 1024, 12, 768, 576, 64
# Size, weight, space between letters by the size, capitals, height of the line, how bright.
KINDS = {"huge": (88, 230, .34, True, 110, 1.0), "title": (45, 250, .30, True, 66, 1.0), "small": (24, 520, .05, False, 38, .9), "head": (19, 620, .14, True, 29, .74), "name": (30, 520, .03, False, 44, 1.0)}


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

    sheet, y, lines, block, down, shades, rows = np.zeros((SIDE, SIDE), np.uint8), 0, [], None, 0, [], []
    # The shade: a patch that is full in its middle and nothing at its edge.
    ramp = np.clip(np.minimum(np.arange(SOFT), np.arange(SOFT)[::-1]) / (SOFT * .38), 0, 1)
    ramp = ramp * ramp * (3 - 2 * ramp)
    sheet[-SOFT:, -SOFT:] = np.outer(ramp, ramp) * 255
    source = [line.split("#")[0].split() for line in pathlib.Path(text).read_text().splitlines()]
    # Each different line is drawn once; the highest first, so that rows are well filled.
    drawn = {(w[0], " ".join(w[1:])): None for w in source if w and w[0] in KINDS}
    drawn = {key: draw(font, *key) for key in drawn}
    for key, (a, width, gaps) in sorted(drawn.items(), key=lambda d: (-d[1][0].shape[0], -d[1][0].shape[1])):
        h, w = a.shape
        # The first row with room for it.
        row = next((r for r in rows if r[1] + w <= SIDE and h <= r[2]), None)
        if row is None:
            row = [y, 0, h]
            rows.append(row)
            y += h
        assert w <= SIDE and y <= SIDE - SOFT, f"too much for one texture: {key[1]}"
        sheet[row[0]:row[0] + h, row[1]:row[1] + w] = a
        drawn[key] = (a, width, gaps, row[1], row[0])
        row[1] += w
    for n, words in enumerate(source, 1):
        if not words:
            continue
        if words[0] == "from":
            assert words[2] == "until" and words[4] == "at", f"line {n}"
            block, down = (when(words[1]), when(words[3]), float(words[5]) / 100 * WIDE, float(words[6]) / 100 * HIGH, words[7], float(words[words.index("each") + 1]) if "each" in words else 0, float("shines" in words)), 0
            if "shade" in words:
                shades.append([len(lines), *block[:4], 0, 0])
                lines.append(None)
            continue
        if words[0] == "gap":
            down += 16
            continue
        a, width, gaps, x, y = drawn[words[0], " ".join(words[1:])]
        h, w = a.shape
        start, end, left, top, side, each, shines = block
        left += {"left": 0, "middle": -width / 2, "right": -width}[side] - PAD
        assert left + PAD >= WIDE * .06 and left + PAD + width <= WIDE * .94 and top + down <= HIGH * .93, f"line {n} is too near the edge for a tube"
        # One by one: the picture is cut in the middle of the gaps.
        cuts = [0, *gaps, w] if each else [0, w]
        for i, (l, r) in enumerate(zip(cuts, cuts[1:])):
            lines.append(struct.pack("<12f", start + i * each, end, (left + l) / WIDE, (top + down - PAD) / HIGH, (r - l) / WIDE, h / HIGH, (x + l) / SIDE, y / SIDE, (r - l) / SIDE, h / SIDE, shines, 0))
        if shades and shades[-1][1] == start and shades[-1][3] == block[2]:
            shades[-1][5], shades[-1][6] = max(shades[-1][5], width), down + KINDS[words[0]][4]
        down += KINDS[words[0]][4]
    for i, start, end, left, top, width, height in shades:
        l, t, r, b = left - 90, top - 70, left + width + 90, top + height + 60
        lines[i] = struct.pack("<12f", start, end, l / WIDE, t / HIGH, (r - l) / WIDE, (b - t) / HIGH, (SIDE - SOFT + 1) / SIDE, (SIDE - SOFT + 1) / SIDE, (SOFT - 2) / SIDE, (SOFT - 2) / SIDE, 0, .72)
    out.mkdir(parents=True, exist_ok=True)
    (out / "words.raw").write_bytes(sheet.tobytes())
    (out / "lines.bin").write_bytes(struct.pack("<I", len(lines)) + b"".join(lines))
    print(f"{len(lines)} lines, {max(r[0] + r[2] for r in rows)} of {SIDE} rows used")


if __name__ == "__main__":
    main()
