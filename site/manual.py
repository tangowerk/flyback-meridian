#!/usr/bin/env python3
"""The manual: site/manual.py DIR writes DIR/manual/ from site/manual/*.md, and from the pages of docs/ that contents.toml names. Wants markdown and Pillow.
make.py makes the rest of the site."""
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


def heading(found):
    at = slug(re.sub("<.*?>", "", found[2]))
    return f'<h{found[1]} id="{at}"><a href="#{at}">{found[2]}</a></h{found[1]}>'


def part_of(text, at):
    """A page of docs/ without its title, or what stands below one of its headings."""
    parts = re.split(r"^(#+ .+)$", text, flags=re.M)
    if not at:
        return "".join(parts[2:])
    for n in range(1, len(parts), 2):
        if slug(re.sub(r"[`'’]", "", parts[n])) == at:
            deep = len(parts[n].split()[0])
            end = next((m for m in range(n + 2, len(parts), 2) if len(parts[m].split()[0]) <= deep), len(parts))
            return "".join(parts[n + 1:end])
    raise AssertionError(f"no heading {at}")


def from_docs(place, docs, instead):
    """A chapter out of docs/: its headings one step smaller, its links where the manual has the same, else to GitHub."""
    file, _, at = place.partition("#")
    text = part_of((HERE.parent / "docs" / file).read_text(), at)
    # Code is no place for links and headings.
    pieces = re.split(r"(^```.*?^```$|`[^`\n]+`)", text, flags=re.M | re.S)

    def one(found):
        to = found[1]
        if re.match(r"https?:", to):
            return found[0]
        if to.startswith("#"):
            to = file + to
        if to in instead:
            return f"]({instead[to]})"
        for chapter, source in docs.items():
            if to == source or ("#" not in source and to.partition("#")[0] == source):
                return f"]({slug(chapter)}{'#' + to.partition('#')[2] if to != source and '#' in to else ''})"
        if to.startswith("../"):
            assert (HERE.parent / to[3:].partition("#")[0]).exists(), f"{place}: no {to}"
            return f"]({REPO}/blob/main/{to[3:]})"
        return f"](docs:{to})"
    for n in range(0, len(pieces), 2):
        pieces[n] = re.sub(r"\]\(([^)\s]+)\)", one, re.sub(r"^#(#+ )", r"##\1", pieces[n], flags=re.M))
    return "".join(pieces)


def titled(found):
    """A table of more than three columns: on a narrow screen each row is a block, and its cells say what they are."""
    titles = [html.escape(html.unescape(re.sub("<.*?>", "", t))) for t in re.findall(r"<th.*?>(.*?)</th>", found[0])]
    if len(titles) < 4:
        return found[0]
    cells = iter(range(10 ** 6))
    return re.sub(r"<td", lambda _: f'<td data-title="{titles[next(cells) % len(titles)]}"', found[0]).replace("<table>", '<table class="wide">')


def sample(found):
    """`{code docs:FILE.md#part}`: the first block of code there."""
    return re.search(r"^```.*?^```$", part_of((HERE.parent / "docs" / found[1]).read_text(), found[2]), re.M | re.S)[0]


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
    contents = tomllib.loads((HERE / "manual/contents.toml").read_text())
    parts, docs = contents["part"], contents["docs"]
    sources = {slug(c): place for c, place in docs.items()}
    there = {slug(c): c for p in parts for c in p["chapters"] if c in docs or (HERE / f"manual/{slug(c)}.md").exists()}
    strays = {f.stem for f in (HERE / "manual").glob("*.md")} - set(there) | set(sources) - set(there)
    assert not strays, f"not in contents.toml: {strays}"
    index, order, used = [], list(there), set()
    for n, name in enumerate(order):
        if name in sources:
            text = from_docs(sources[name], docs, contents["instead"])
        else:
            text = re.sub(r"^\{code docs:([a-z.-]+)#([a-z-]+)\}$", sample, (HERE / f"manual/{name}.md").read_text(), flags=re.M)
        # What is only so until the next release: the manual on the device (crates/manual) leaves it out. With a release it goes, and {next} with it.
        text = re.sub(r"^\{/?old\}\n|\{/?old\}", "", text, flags=re.M)
        text = markdown.markdown(text, extensions=["tables", "fenced_code", "admonition"])
        text = re.sub(r"<h([34])>(.*?)</h\1>", heading, text)
        # GitHub wants a stroke in the code of a table behind a backslash, and doesn't show that.
        text = re.sub(r"<td.*?</td>", lambda m: re.sub(r"<code>.*?</code>", lambda c: c[0].replace("\\|", "|"), m[0]), text, flags=re.S)
        text = re.sub(r"<table>.*?</table>", titled, text, flags=re.S)
        text = links(text, name, there)
        text = re.sub(r'<p>\s*<img alt="([^"]*)" src="([^"]+)"(?: title="([^"]*)")? />\s*</p>', lambda m: image(m, name), text)
        assert "<img alt" not in text, f"{name}: a picture wants a paragraph of its own"
        text = text.replace("{next}", '<span class="next">next release</span>')
        used |= set(re.findall(r'src="\.\./pictures/([^"]+)"', text))
        text = keys(text).replace("<thead>\n<tr>\n<th></th>\n<th></th>\n</tr>\n</thead>", "")
        for piece in re.split(r'(?=<h[34] id=)', text):
            head = re.match(r'<h[34] id="([^"]+)">(.*?)</h[34]>', piece)
            plain = html.unescape(re.sub(r"\s+", " ", re.sub("<.*?>", " ", piece))).strip()
            index.append({"url": f"{name}.html" + (f"#{head[1]}" if head else ""), "chapter": there[name], "head": re.sub("<.*?>", "", head[2]) if head else "", "text": plain})
        side = ""
        for p in parts:
            side += f'<h2>{html.escape(p["name"])}</h2><ol>'
            for c in p["chapters"]:
                here = ' aria-current="page"' if slug(c) == name else ""
                side += f'<li><a href="{slug(c)}.html"{here}>{html.escape(c)}</a></li>' if slug(c) in there else f'<li><span class="later">{html.escape(c)}</span></li>'
            side += "</ol>"
        turn = (f'<a href="{order[n - 1]}.html"><span>Previous</span>{there[order[n - 1]]}</a>' if n else "<span></span>") + (f'<a href="{order[n + 1]}.html"><span>Next</span>{there[order[n + 1]]}</a>' if n + 1 < len(order) else "")
        page = (HERE / "manual.html").read_text()
        for k, v in {"TITLE": html.escape(there[name]), "REPO": REPO, "CONTENTS": side, "TURN": turn, "TEXT": text}.items():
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
