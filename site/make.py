#!/usr/bin/env python3
"""Builds the page of all machines: site/make.py DIR [--text]. Wants numpy, Pillow and fontTools with brotli."""
import concurrent.futures
import html
import os
import pathlib
import re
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

KINDS = {"console": "Console", "computer": "Computer", "arcade": "Arcade"}
EXACT = {
    "cycle": ("Cycle", "Processor, picture and sound run cycle by cycle."),
    "dot": ("Cycle / dot", "Processors, bus and sound run cycle by cycle, the picture dot by dot. What the video chip fetches while it draws isn't timed."),
    "line": ("Line", "The picture is drawn line by line."),
    "speed": ("Speed", "Full, even speed. These machines were sold in many speeds, so cycles aren't counted."),
}
STATUS = {"next": "Planned", "wanted": "Candidate", "measure": "To be measured"}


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


def machine(m):
    tall = " tall" if m["draws"].get("portrait") else ""
    file = f'machines/{m["id"]}.webp'
    image = f'<a class="tube{tall}" href="{file}"><img src="{file}" alt="Test picture with the limits of the {esc(m["name"])}" width="800" height="600" loading="lazy"></a>'
    maker = f'<span class="maker">{esc(m["maker"])}</span>' if "maker" in m else ""
    return f'<th scope="row">{image}<span class="name">{esc(m["name"])}{maker}</span></th>'


def cells(m, columns):
    """A cell for each column: what it is called, what stands there, and what it is sorted by."""
    out = machine(m)
    for title, text, *key in columns:
        key = f' data-key="{key[0]}"' if key else ""
        out += f'<td data-title="{title}"{key}>{text if text.startswith("<") else esc(text or "–")}</td>'
    return f'<tr id="{m["id"]}" data-kind="{m["kind"]}">{out}</tr>'


def supported(m):
    note = m.get("note", "") + (f' Not supported: {m["lacks"][0].lower() + m["lacks"][1:] if m["lacks"][1:2].islower() else m["lacks"]}' if "lacks" in m else "")
    status = "Next release" if m.get("fresh") else "Released"
    return cells(m, [("Year", str(m["year"])), ("Type", KINDS[m["kind"]]), ("Status", status), ("Accuracy", EXACT[m["exact"]][0]), ("Processor", m["cpu"]), ("Picture", m["picture"]),
                     ("Refresh", m.get("hz", "")), ("Files", m["files"]), ("ROMs needed", m["rom"]), ("Notes", note)])


def planned(m):
    return cells(m, [("Year", str(m["year"])), ("Type", KINDS[m["kind"]]), ("Status", STATUS[m["status"]], list(STATUS).index(m["status"])), ("Processor", m["cpu"]), ("Picture", m["picture"]),
                     ("Already there", m.get("have", "")), ("Missing", m["new"]), ("Notes", m.get("note", ""))])


def table(name, machines, row):
    """Sorted by year; the heads come from the first row."""
    body = [row(m) for m in sorted(machines, key=lambda m: (m["year"], m["name"]))]
    heads = ["Machine"] + re.findall(r'data-title="([^"]+)"', body[0])
    head = "".join(f'<th scope="col"{" aria-sort=" + chr(34) + "ascending" + chr(34) if h == "Year" else ""}><button type="button">{h}</button></th>' for h in heads)
    return f'<table id="{name}"><thead><tr>{head}</tr></thead><tbody>{"".join(body)}</tbody></table>'


def page(machines):
    plays = [m for m in machines if m["status"] == "plays"]
    others = [m for m in machines if m["status"] in STATUS]
    assert len(plays) + len(others) == len(machines)
    fill = {
        "REPO": REPO,
        "PLAYS": str(len(plays)),
        "OTHERS": str(len(others)),
        "SUPPORTED": table("t-supported", plays, supported),
        "PLANNED": table("t-planned", others, planned),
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
    if "--text" in sys.argv:
        # The pictures are there already.
        shutil.copy(HERE / "style.css", out)
        (out / "index.html").write_text(page(machines))
        return
    # Both large ones before the others begin: they all take theirs from there.
    pictures.shrunk(4, 3)
    pictures.shrunk(3, 4, True)
    with concurrent.futures.ProcessPoolExecutor(8) as pool:
        for job in [pool.submit(draw, m, out / f'machines/{m["id"]}.webp') for m in machines]:
            job.result()
    font("wide", "Flyback Wide", out / "wide.woff2", 8)
    shutil.copy(HERE / "style.css", out)
    (out / "index.html").write_text(page(machines))


if __name__ == "__main__":
    main()
