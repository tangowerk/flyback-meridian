#!/usr/bin/env python3
"""The manual: site/manual.py DIR writes DIR/manual/ from site/manual/*.md. Wants markdown and Pillow. make.py makes the rest of the site."""
import html
import json
import pathlib
import re
import shutil
import sys
import tomllib

import markdown
from PIL import Image

HERE = pathlib.Path(__file__).resolve().parent
REPO = "https://github.com/tangowerk/flyback-meridian"


def slug(name):
    return re.sub(r"[^a-z0-9]+", "-", name.lower()).strip("-")


def keys(text):
    """`Super` + `Tab` in the text: keys look like keys, commands like commands."""
    names = r"Super|Ctrl|Alt|Shift|Insert|Backspace|Tab|Escape|Enter|Space|Del|End|Page Up|Page Down|F\d+|[↑↓←→]"
    text = re.sub(rf"<code>({names})</code>", r"<kbd>\1</kbd>", text)
    return re.sub(r"(</kbd> \+ )<code>([^<]{1,2})</code>", r"\1<kbd>\2</kbd>", text)


def drawing(name, alt):
    """A drawing in the page itself, so that it has the page's colours and letters."""
    picture = (HERE / f"manual/drawings/{name}.svg").read_text().strip()
    return f'<figure class="drawing">{picture.replace("<svg ", f'<svg role="img" aria-label="{alt}" ', 1)}</figure>'


def image(found, name):
    """What `![words](file "caption")` has become: a picture of docs/pictures, one of make.py's, or a drawing."""
    alt, file, caption = found[1], found[2], found[3]
    assert alt, f"{name}: {file} has no words for who can't see it"
    if file.startswith("draw:"):
        return drawing(file[5:], alt)
    if file.startswith("../machines/"):
        # The page of all machines has them.
        assert pathlib.Path(file).stem in MACHINES, f"{name}: no machine {file}"
        wide, high = 800, 600
    else:
        with Image.open(HERE.parent / "docs/pictures" / file.removeprefix("../pictures/")) as picture:
            wide, high = picture.size
    small = ' class="machine"' if file.startswith("../machines/") else ""
    caption = f"<figcaption>{caption}</figcaption>" if caption else ""
    return f'<figure{small}><img src="{file}" alt="{alt}" width="{wide}" height="{high}" loading="lazy">{caption}</figure>'


def links(text, name, there):
    """A chapter by its name, a page of docs/ by docs:NAME."""
    def one(found):
        where, at = found[1], found[2] or ""
        if where.startswith("docs:"):
            file = HERE.parent / "docs" / where[5:]
            heads = {slug(re.sub(r"[`'’]", "", h)) for h in re.findall(r"^#+ (.+)$", file.read_text(), re.M)}
            assert not at or at[1:] in heads, f"{name}: no {at} in {where}"
            return f'href="{REPO}/blob/main/docs/{where[5:]}{at}"'
        assert where in there, f"{name}: no chapter {where}"
        WANTED.append((name, where, at[1:]))
        return f'href="{where}.html{at}"'
    return re.sub(r'href="((?:docs:)?[a-z0-9.-]+)(#[^"]*)?"', one, text)


MACHINES = {m["id"] for m in tomllib.loads((HERE / "machines.toml").read_text())["machine"]}
WANTED = []


def main():
    out = pathlib.Path(sys.argv[1]) / "manual"
    out.mkdir(parents=True, exist_ok=True)
    parts = tomllib.loads((HERE / "manual/contents.toml").read_text())["part"]
    there = {slug(c): c for p in parts for c in p["chapters"] if (HERE / f"manual/{slug(c)}.md").exists()}
    strays = {f.stem for f in (HERE / "manual").glob("*.md")} - set(there)
    assert not strays, f"not in contents.toml: {strays}"
    index, order, used = [], list(there), set()
    for n, name in enumerate(order):
        text = markdown.markdown((HERE / f"manual/{name}.md").read_text(), extensions=["tables", "fenced_code", "admonition"])
        text = re.sub(r"<h3>(.*?)</h3>", lambda m: f'<h3 id="{slug(re.sub("<.*?>", "", m[1]))}"><a href="#{slug(re.sub("<.*?>", "", m[1]))}">{m[1]}</a></h3>', text)
        text = links(text, name, there)
        text = re.sub(r'<p>\s*<img alt="([^"]*)" src="([^"]+)"(?: title="([^"]*)")? />\s*</p>', lambda m: image(m, name), text)
        assert "<img alt" not in text, f"{name}: a picture wants a paragraph of its own"
        text = text.replace("{next}", '<span class="next">next release</span>')
        used |= set(re.findall(r'src="\.\./pictures/([^"]+)"', text))
        text = keys(text).replace("<thead>\n<tr>\n<th></th>\n<th></th>\n</tr>\n</thead>", "")
        for piece in re.split(r'(?=<h3 id=)', text):
            head = re.match(r'<h3 id="([^"]+)">(.*?)</h3>', piece)
            plain = html.unescape(re.sub(r"\s+", " ", re.sub("<.*?>", " ", piece))).strip()
            index.append({"url": f"{name}.html" + (f"#{head[1]}" if head else ""), "chapter": there[name], "head": re.sub("<.*?>", "", head[2]) if head else "", "text": plain})
        contents = ""
        for p in parts:
            contents += f'<h2>{html.escape(p["name"])}</h2><ol>'
            for c in p["chapters"]:
                here = ' aria-current="page"' if slug(c) == name else ""
                contents += f'<li><a href="{slug(c)}.html"{here}>{html.escape(c)}</a></li>' if slug(c) in there else f'<li><span class="later">{html.escape(c)}</span></li>'
            contents += "</ol>"
        turn = (f'<a href="{order[n - 1]}.html"><span>Previous</span>{there[order[n - 1]]}</a>' if n else "<span></span>") + (f'<a href="{order[n + 1]}.html"><span>Next</span>{there[order[n + 1]]}</a>' if n + 1 < len(order) else "")
        page = (HERE / "manual.html").read_text()
        for k, v in {"TITLE": html.escape(there[name]), "REPO": REPO, "CONTENTS": contents, "TURN": turn, "TEXT": text}.items():
            page = page.replace("{{" + k + "}}", v)
        (out / f"{name}.html").write_text(page)
    (out / "index.html").write_text('<!DOCTYPE html><meta charset="utf-8"><title>Flyback Manual</title><meta http-equiv="refresh" content="0; url=welcome.html"><a href="welcome.html">Flyback Manual</a>')
    (out / "search.js").write_text("const index = " + json.dumps(index, ensure_ascii=False) + ";\n" + (HERE / "search.js").read_text())
    (out.parent / "pictures").mkdir(exist_ok=True)
    for name, where, at in WANTED:
        assert not at or f'id="{at}"' in (out / f"{where}.html").read_text(), f"{name}: no #{at} in {where}"
    for p in used:
        (out.parent / "pictures" / p).parent.mkdir(exist_ok=True)
        shutil.copy(HERE.parent / "docs/pictures" / p, out.parent / "pictures" / p)
    shutil.copy(HERE / "manual.css", out.parent)


if __name__ == "__main__":
    main()
