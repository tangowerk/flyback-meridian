#!/usr/bin/env python3
"""Builds the page of all machines: site/make.py DIR. Wants numpy, Pillow and fontTools with brotli."""
import concurrent.futures
import html
import os
import pathlib
import shutil
import sys
import tomllib

os.environ["OMP_NUM_THREADS"] = os.environ["OPENBLAS_NUM_THREADS"] = "1"  # one process for each picture, or they stand in each other's way
import pictures  # noqa: E402
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
REPO = "https://github.com/tangowerk/flyback-meridian"

KINDS = {"console": "Consoles", "computer": "Computers", "arcade": "Arcade"}
EXACT = {
    "cycle": ("Cycle by cycle", "Processor, picture and sound meet at the moment they did in the real one."),
    "dot": ("Cycles, and the picture by dots", "Processors, bus and sound go by cycles, the picture up to the dot where the beam is."),
    "line": ("Line by line", "Each line is drawn at once when it begins. Less exact."),
    "speed": ("At full, even speed", "Sold in many speeds, so no program expects one."),
}


# ---- The letters: those of Flyback itself.

def letters(name):
    """The dots of each letter, as crates/term/src/font.rs reads them."""
    found = {}
    if name == "wide":
        plain = (ROOT / "crates/intro/src/font8x8.bin").read_bytes()
        for i in range(95):
            found[chr(32 + i)] = [[row >> x & 1 for x in range(8)] for row in plain[8 * i:8 * i + 8]]
    lines = (ROOT / f"crates/term/src/{name}.txt").read_text().split("\n")
    for at in range(0, len(lines) - 8, 9):
        rows = [line.split(" ") for line in lines[at + 1:at + 9]]
        for i, letter in enumerate(lines[at]):
            found[letter] = [[int(dot == "#") for dot in row[i]] for row in rows]
    return found


def font(name, title, path, cell):
    dot = 128
    glyphs, widths, names = {".notdef": TTGlyphPen(None).glyph()}, {".notdef": (cell * dot, 0)}, {}
    for letter, rows in letters(name).items():
        pen = TTGlyphPen(None)
        # On the device every letter has the same room. In a headline that tears words with an i or an l apart.
        used = [x for row in rows for x, on in enumerate(row) if on]
        first, wide = (min(used), max(used) + 1 - min(used) + cell // 4) if used else (0, cell // 2)
        rows = [row[first:] for row in rows]
        for y, row in enumerate(rows):
            x = 0
            while x < len(row):
                end = x
                while end < len(row) and row[end]:
                    end += 1
                if end > x:
                    left, right, low = x * dot, end * dot, (6 - y) * dot
                    pen.moveTo((left, low))
                    pen.lineTo((left, low + dot))
                    pen.lineTo((right, low + dot))
                    pen.lineTo((right, low))
                    pen.closePath()
                x = end + 1
        key = f"u{ord(letter):04X}"
        glyphs[key], widths[key], names[ord(letter)] = pen.glyph(), (wide * dot, 0), key
    made = FontBuilder(8 * dot, isTTF=True)
    made.setupGlyphOrder(list(glyphs))
    made.setupCharacterMap(names)
    made.setupGlyf(glyphs)
    made.setupHorizontalMetrics(widths)
    made.setupHorizontalHeader(ascent=7 * dot, descent=-dot)
    made.setupNameTable({"familyName": title, "styleName": "Regular"})
    made.setupOS2(sTypoAscender=7 * dot, sTypoDescender=-dot, usWinAscent=7 * dot, usWinDescent=dot)
    made.setupPost()
    made.font.flavor = "woff2"
    made.save(path)


# ---- The page.

def esc(text):
    return html.escape(text, quote=True)


def picture(m, lazy=True):
    tall = " tall" if m["draws"].get("portrait") else ""
    lazy = ' loading="lazy"' if lazy else ""
    return f'<div class="tube{tall}"><img src="machines/{m["id"]}.webp" alt="The scene as the {esc(m["name"])} could have drawn it" width="800" height="600"{lazy}></div>'


def rows(pairs):
    return "<dl>" + "".join(f"<div><dt>{k}</dt><dd>{esc(v)}</dd></div>" for k, v in pairs if v) + "</dl>"


def large(m):
    fresh = '<span class="fresh">in the next release</span>' if m.get("fresh") else ""
    facts = rows([("Processor", m["cpu"]), ("Picture", m["picture"]), ("Signal", m.get("hz")), ("Made", EXACT[m["exact"]][0]), ("Files", m["files"]), ("You bring", m["rom"]), ("Not yet", m.get("lacks"))])
    return f'<article class="large" id="{m["id"]}">{picture(m)}<div class="text"><p class="when">{m["year"]} {esc(m["maker"])}</p><h3>{esc(m["name"])}</h3>{fresh}<p>{esc(m["line"])}</p>{facts}</div></article>'


def small(m):
    facts = rows([("Processor", m["cpu"]), ("Picture", m["picture"]), ("Here already", m.get("have")), ("To be made", m["new"])])
    decided = ' <span class="fresh">decided</span>' if m["status"] == "next" else ""
    return f'<article class="small" id="{m["id"]}" data-kind="{m["kind"]}">{picture(m)}<p class="when">{m["year"]}{decided}</p><h3>{esc(m["name"])}</h3><p>{esc(m["line"])}</p>{facts}</article>'


def page(machines):
    of = {s: sorted((m for m in machines if m["status"] == s), key=lambda m: (m["year"], m["name"])) for s in ("plays", "next", "wanted", "measure")}
    waiting = of["next"] + of["wanted"] + of["measure"]
    assert sum(map(len, of.values())) == len(machines)
    shown = [m for i in ("amiga", "c64", "spectrum", "vectrex", "nes", "cga", "megadrive", "macplus", "atari2600", "atarivector") for m in machines if m["id"] == i]
    fill = {
        "REPO": REPO,
        "PLAYS": str(len(of["plays"])),
        "WAITS": str(len(waiting)),
        "FIRST": shown[0]["id"],
        "FIRST_NAME": esc(shown[0]["name"]),
        "SHOWN": esc("|".join(f'{m["id"]}:{m["name"]}' for m in shown)),
        "PLAYING": "".join(map(large, of["plays"])),
        "WANTED": "".join(map(small, of["next"] + of["wanted"])),
        "MEASURE": "".join(map(small, of["measure"])),
        "KINDS": '<button type="button" aria-pressed="true" data-kind="">All</button>' + "".join(f'<button type="button" aria-pressed="false" data-kind="{k}">{v}</button>' for k, v in KINDS.items()),
        "EXACT": "".join(f"<div><dt>{a}</dt><dd>{b}</dd></div>" for a, b in EXACT.values()),
    }
    text = (HERE / "page.html").read_text()
    for name, value in fill.items():
        text = text.replace("{{" + name + "}}", value)
    assert "{{" not in text
    return text


def draw(m, path):
    pictures.save(pictures.draw(m["draws"]), path)


def main():
    out = pathlib.Path(sys.argv[1])
    (out / "machines").mkdir(parents=True, exist_ok=True)
    machines = tomllib.loads((HERE / "machines.toml").read_text())["machine"]
    # Both large ones before the others begin: they all take theirs from there.
    pictures.shrunk(4, 3)
    pictures.shrunk(3, 4, True)
    with concurrent.futures.ProcessPoolExecutor(8) as pool:
        for job in [pool.submit(draw, m, out / f'machines/{m["id"]}.webp') for m in machines]:
            job.result()
    font("wide", "Flyback Wide", out / "wide.woff2", 8)
    font("narrow", "Flyback Narrow", out / "narrow.woff2", 6)
    shutil.copy(HERE / "style.css", out)
    (out / "index.html").write_text(page(machines))


if __name__ == "__main__":
    main()
