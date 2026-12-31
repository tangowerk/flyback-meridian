#!/usr/bin/env python3
"""Whether a programs.zip may go beside a release: scripts/programs-check.py ZIP

It has what scripts/programs-c.sh puts in and nothing else: Rogue and TinyCC as programs that Beam starts, the licence of each, what the compiler reads,
and the free games for the Vectrex with their licences, just as they are in boot/card. Nothing in it goes elsewhere on a card, and it names no home of whoever has built it."""
import pathlib
import re
import stat
import subprocess
import sys
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
PROGRAMS = ("home/bin/rogue", "home/bin/tcc")
ROGUE = "home/tools/rogue/licence.txt"
TCC = "home/tools/tcc/"
LICENCES = {"licences/tcc.txt": "GNU LESSER GENERAL PUBLIC LICENSE", "licences/musl.txt": "MIT license", "licences/source.txt": "tinycc-source.tar.gz"}
LIBRARIES = {f"lib/{name}" for name in ("crt1.o", "crti.o", "crtn.o", "libc.a", "libcurses.a", "libm.a", "libpthread.a", "librt.a", "libtcc1.a")}
HEADER = re.compile(r"include/([a-z0-9_]+/)?[A-Za-z0-9_.-]+\.h")
CARD = ROOT / "boot/card"
MOST = 32 << 20


def check(path):
    try:
        with zipfile.ZipFile(path) as package:
            infos = package.infolist()
            if sum(i.file_size for i in infos) > MOST:
                return "it is far too large"
            if links := [i.filename for i in infos if stat.S_IFMT(i.external_attr >> 16) not in (0, stat.S_IFREG)]:
                return f"{links[0]} is no file"
            files = {i.filename: package.read(i) for i in infos}
    except (OSError, zipfile.BadZipFile) as e:
        return str(e)
    if len(files) != len(infos):
        return "it has a name twice"
    if missing := [name for name in [*PROGRAMS, ROGUE, *(TCC + n for n in [*LICENCES, *sorted(LIBRARIES), "include/stdio.h"])] if not files.get(name)]:
        return f"it has no {missing[0]}"
    games = {p.relative_to(CARD).as_posix(): p.read_bytes() for p in (CARD / "games/vectrex/Homebrew").rglob("*") if p.is_file()}
    if other := [name for name in games if files.get(name) != games[name]]:
        return f"{other[0]!r} is missing or isn't the one of boot/card"
    known = lambda name: name in games or name in PROGRAMS or name == ROGUE or name.startswith(TCC) and (name[len(TCC):] in LICENCES or name[len(TCC):] in LIBRARIES or HEADER.fullmatch(name[len(TCC):]))
    if strange := [name for name in files if not known(name)]:
        return f"{strange[0]!r} has no business there"
    if files[ROGUE] != (ROOT / "vendor/rogue/LICENSE.TXT").read_bytes():
        return "Rogue's licence isn't the one of vendor/rogue"
    for name, words in LICENCES.items():
        if words.lower() not in " ".join(files[TCC + name].decode(errors="replace").split()).lower():
            return f"{name} isn't what it should be: no {words!r}"
    for name, data in files.items():
        if home := re.search(rb"/(?:home|Users)/(?!tools/|bin/|user/)[A-Za-z0-9_.-]+/", data):
            return f"{name} has a path of a PC: {home[0].decode()}"
    for name in PROGRAMS:
        with tempfile.NamedTemporaryFile() as program:
            program.write(files[name])
            program.flush()
            said = subprocess.run(["cargo", "run", "--quiet", "--release", "--package", "luneo-beam-tool", "--bin", "beam-app", "--", "check", program.name], cwd=ROOT, capture_output=True, text=True)
        if said.returncode:
            return f"{name}: {said.stderr.strip()}"
    print(f"{path}: Rogue, TinyCC and {len(games)} files of the Vectrex, {len(files)} files")
    return None


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    if wrong := check(sys.argv[1]):
        sys.exit(f"{sys.argv[1]}: {wrong}")
