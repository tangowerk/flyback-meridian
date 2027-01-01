#!/usr/bin/env python3
"""Writes the licenses of all that is in the kernel to a file: licenses.py FILE [NOTICE], or of what is in the program for a PC: licenses.py --pc FILE. Fails if a crate has none that fits the GPL, or brings no text.
For scripts/flash.sh: licenses.py --flash SOURCE LIBERATION DEJAVU OUT writes what goes into flash.app, where the texts of crates are added later. From then on FILE has it, too."""
import hashlib
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
# Licenses that may be part of a program under GPL-3.0. CDLA-Permissive-2.0 is for data: whom https believes.
FIT = {"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "0BSD", "ISC", "Zlib", "Unlicense", "CC0-1.0", "Unicode-3.0", "CDLA-Permissive-2.0", "MIT-0", "GPL-3.0-only"}
RULE = "=" * 78
# For what is under it but brings no text of its own.
MIT = """MIT License

Copyright (c) {}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to
deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or
sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE."""


def packages():
    """All crates of the kernel and of its helpers that aren't ours."""
    found = {}
    for name in ("kernel", "https", "commands"):
        run = subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", "aarch64-unknown-none",
                              "--manifest-path", ROOT / f"crates/{name}/Cargo.toml"], check=True, stdout=subprocess.PIPE)
        data = json.loads(run.stdout)
        used = {node["id"] for node in data["resolve"]["nodes"]}
        found |= {(p["name"], p["version"]): p for p in data["packages"] if p["id"] in used and p["license"] != "GPL-3.0-only"}
    return [found[key] for key in sorted(found)]


def packages_pc():
    """All crates in the program for a PC (scripts/pc-tools.sh) that aren't ours: without what only tests and builds need."""
    run = subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", "x86_64-unknown-linux-musl",
                          "--manifest-path", ROOT / "Cargo.toml"], check=True, stdout=subprocess.PIPE)
    data = json.loads(run.stdout)
    by_id = {p["id"]: p for p in data["packages"]}
    nodes = {n["id"]: n["deps"] for n in data["resolve"]["nodes"]}
    left = [i for i, p in by_id.items() if p["name"] == "flyback-tool"]
    used = set()
    while left:
        if (one := left.pop()) not in used:
            used.add(one)
            left += [d["pkg"] for d in nodes[one] if any(k["kind"] is None for k in d["dep_kinds"])]
    return sorted((by_id[i] for i in used if by_id[i]["license"] != "GPL-3.0-only"), key=lambda p: (p["name"], p["version"]))


def texts(package):
    """The license files; of several to choose from only the MIT one."""
    folder = pathlib.Path(package["manifest_path"]).parent
    # ring has parts of others in folders of their own, with their texts.
    inside = folder.rglob("*") if package["name"] == "ring" else folder.iterdir()
    files = sorted(f for f in inside if f.is_file() and re.match(r"(?i)(licen[cs]e|copying|unlicense|notice)", f.name))
    expression = package["license"] or ""
    names = set(re.findall(r"[\w.-]+", expression)) - {"OR", "AND", "WITH"}
    if not names or names - FIT:
        sys.exit(f"{package['name']}: license {expression!r} isn't known to fit")
    if "AND" not in expression and "MIT" in names and (mit := [f for f in files if "MIT" in f.name.upper()]):
        files = mit
    if not files and "MIT" in names and "AND" not in expression:
        # Without names the project itself is named.
        return MIT.format(", ".join(re.sub(r"\s*<.*?>", "", a) for a in package["authors"]) or f"the authors of {package['name']}, {package['repository']}")
    if not files and names <= {"0BSD", "MIT-0", "CC0-1.0", "Unlicense"}:
        return "No text comes with it, and its license asks for none to be passed on."
    if not files:
        sys.exit(f"{package['name']}: no text of its license {expression}")
    return "\n\n".join(f.read_text(encoding="utf-8", errors="replace").strip() for f in files)


def vectrex():
    """Whose the free games for the Vectrex are. Each needs its credit with the text of its licence, and a line with its sum in vendor/vectrex."""
    folder = ROOT / "boot/card/games/vectrex/Homebrew"
    credits, sources = (folder / "CREDITS.txt").read_text(), (ROOT / "vendor/vectrex/README.md").read_text()
    said = {part.partition("\n")[0]: part for part in credits.split("\n\n")[1:]}
    games = {str(f.relative_to(folder)): f for f in folder.rglob("*") if f.is_file() and f.suffix != ".txt"}
    if set(said) != set(games):
        sys.exit(f"CREDITS.txt and the games differ: {', '.join(sorted(set(said) ^ set(games)))}")
    for name, file in games.items():
        named = re.findall(r"\(([\w.-]+\.txt)\)", said[name])
        if not (named or "Public domain" in said[name]) or not all((folder / "Licences" / n).is_file() for n in named) or "https://" not in said[name]:
            sys.exit(f"{name}: no licence, its text is missing, or nobody says where it is from")
        if f"| `{name}`<br>`{hashlib.sha256(file.read_bytes()).hexdigest()}` |" not in sources:
            sys.exit(f"{name}: vendor/vectrex/README.md has another file, or none")
    return credits.strip()


def flash(source, liberation, dejavu):
    """What is in the browser flash and isn't its own, as its THIRD-PARTY.md names it: name, and text."""
    table = (source / "THIRD-PARTY.md").read_text().partition("## Part of the program")[2].partition("\n## ")[0]
    rows = re.findall(r"^\| (`.*?) \| (.*?) \| (.*?) \|$", table, re.M)
    # A new part of somebody else there stops this here, until somebody has looked at it.
    known = {"Brotli", "libwebp", "FFmpeg", "libopus", "Public Suffix List", "Unicode Character Database, CLDR"}
    if (named := {r[1] for r in rows} - {r[1] for r in rows if r[1].startswith("IANA Time Zone Database")}) != known:
        sys.exit(f"THIRD-PARTY.md of flash names other parts than scripts/licenses.py knows: {sorted(named ^ known)}")
    read = lambda name: (source / name).read_text().strip()
    header = read("crates/js/src/fdlibm.rs").partition("//! Copyright (C) 1993 by Sun")
    sun = "\n".join(line.removeprefix("//!").strip() for line in (header[1] + header[2]).partition("\n\n")[0].splitlines())
    if "this notice is preserved" not in sun:
        sys.exit("the notice of fdlibm isn't where it was in flash")
    return [
        ("The fonts Liberation 2.1.5 (OFL-1.1) https://github.com/liberationfonts/liberation-fonts, without instructions and names of glyphs,\ntherefore renamed: Flash Sans, Flash Serif, Flash Mono", pathlib.Path(liberation).read_text().strip()),
        ("The font DejaVu Sans 2.37 (the licence of Bitstream Vera) https://dejavu-fonts.github.io, changed in the same way: Flash Signs", pathlib.Path(dejavu).read_text().strip()),
        ("Dictionary and tables of Brotli (MIT) https://github.com/google/brotli", read("crates/codec/src/BROTLI-LICENSE")),
        ("Tables of libwebp (BSD-3-Clause) https://chromium.googlesource.com/webm/libwebp", read("crates/image/WEBP-LICENSE")),
        ("Opus, after libopus (BSD-3-Clause) https://opus-codec.org", read("crates/media/OPUS-LICENSE")),
        ("Tables of FFmpeg's AAC decoder (LGPL-2.1-or-later), here under the GNU General Public License, version 3", read("crates/media/AAC-LICENSE")),
        ("Parts of fdlibm", sun),
        ("The Public Suffix List (MPL-2.0) https://publicsuffix.org/list/", "It is under the Mozilla Public License 2.0, https://mozilla.org/MPL/2.0/. Its source is there, and as it is in flash in crates/net/src/psl of flash's source."),
        ("Unicode Character Database and CLDR (Unicode-3.0) https://www.unicode.org", (ROOT / "tools/flash/unicode-license.txt").read_text().strip()),
    ]


def write_flash(source, liberation, dejavu, out):
    commit = subprocess.run(["git", "-C", source, "rev-parse", "HEAD"], check=True, stdout=subprocess.PIPE, text=True).stdout.strip()
    parts = flash(pathlib.Path(source), liberation, dejavu)
    others = "\n".join(line for name, text in parts for line in ("", RULE, name, RULE, "", text))
    begin = ["flash is under the GNU General Public License, version 3, and comes without any warranty. Its source:", f"https://github.com/tangowerk/luneo-flash, commit {commit}"]
    # For licenses.txt, where the GPL isn't needed a second time.
    (ROOT / "target/flash/notices.txt").write_text("\n".join([*begin, others]) + "\n")
    pathlib.Path(out).write_text("\n".join([*begin, "Parts of it are by others. That licence and theirs follow.", "", (ROOT / "LICENSE").read_text().strip(), others]) + "\n")


def main():
    if sys.argv[1] == "--flash":
        write_flash(*sys.argv[2:])
        return
    pc = sys.argv[1] == "--pc"
    rust = {"name": "core, alloc, compiler_builtins", "version": "of the Rust compiler", "license": "MIT OR Apache-2.0", "repository": "https://github.com/rust-lang/rust"}
    # The one for a PC has its own library and all that is in it: that text comes with Rust, and pc-tools.sh puts it beside.
    parts = {} if pc else {MIT.format("The Rust Project Contributors"): [rust]}
    for package in packages_pc() if pc else packages():
        parts.setdefault(texts(package), []).append(package)
    out = ["flyback is free software under the GNU General Public License, version 3: gpl-3.0.txt.", "It comes without any warranty.",
           "Its source, for every release: https://github.com/tangowerk/flyback-meridian", ""]
    out += ["This is about flyback, the program for a PC. For Rust's own library see licenses-rust-library.html."] if pc else [(ROOT / "docs/third-party.md").read_text().strip()]
    for text, those in parts.items():
        out += ["", RULE, *(f"{p['name']} {p['version']} ({p['license']}){' ' + p['repository'] if p['repository'] else ''}" for p in those), RULE, "", text]
    # Not crates, but parts of the kernel (docs/third-party.md), and of a static program for Linux.
    out += ["", RULE, "musl (MIT) https://musl.libc.org", RULE, "", (ROOT / "tools/pc/musl-COPYRIGHT.txt").read_text().strip("\n")] if pc else ["", RULE, "SeaBIOS 1.17.0 (LGPL-3.0-only) https://www.seabios.org", RULE, "", (ROOT / "crates/pc/bios/COPYING.LESSER").read_text().strip("\n")]
    # Only files on the card (scripts/stories.sh).
    if not pc:
        out += ["", RULE, "Zork I, II and III (MIT) https://github.com/historicalsource", RULE, "", (ROOT / "boot/card/games/story/Zork LICENSE.txt").read_text().partition("\n\n")[2].strip()]
        out += ["", RULE, "Rogue 5.4.4 (BSD-3-Clause), /home/bin/rogue", RULE, "", (ROOT / "vendor/rogue/LICENSE.TXT").read_text(errors="replace").strip()]
        out += ["", RULE, "TinyCC (LGPL-2.1-or-later) https://repo.or.cz/tinycc.git, /home/bin/tcc", RULE, "", "The text of its license is on the card in /home/tools/tcc/licences and with its source, tinycc-source.tar.gz, beside each release."]
        out += ["", RULE, "musl (MIT) https://musl.libc.org, in /home/bin/tcc, /home/bin/rogue and /home/tools/tcc", RULE, "", (ROOT / "tools/pc/musl-COPYRIGHT.txt").read_text().strip("\n")]
        out += ["", RULE, "Free games for the Vectrex, /games/vectrex/Homebrew", RULE, "", vectrex()]
    # The film's data has a part by somebody else, and that one's text comes with it (scripts/film-data.sh).
    if not pc and len(sys.argv) > 2:
        out += ["", RULE, "In the music of apps/meridian.app", RULE, "", pathlib.Path(sys.argv[2]).read_text().strip()]
    # Not there where only this is tested: scripts/flash.sh.
    if not pc and (notices := ROOT / "target/flash/notices.txt").exists():
        out += ["", RULE, "flash (GPL-3.0-only), /apps/flash.app; the file itself has all of this, too, and the texts of its crates", RULE, "", notices.read_text().strip()]
    pathlib.Path(sys.argv[2 if pc else 1]).write_text("\n".join(out) + "\n")
    print(f"{sum(map(len, parts.values()))} crates, {len(parts)} texts")


main()
