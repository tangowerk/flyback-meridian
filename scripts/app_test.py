#!/usr/bin/env python3
"""The way of somebody who writes an app for Flyback (docs/apps.md), from `flyback app new` to a file, and of somebody who writes a program for the shell (docs/tools.md):
scripts/app_test.py [--keep] [--offline] [--programs]: only those

The app is built for the PC and for the Pi, and what both show has to be the same, dot by dot. Then some that do what an app shouldn't, and what is said to
that. Needs qemu-aarch64 (package qemu-user), zig, and the targets aarch64-unknown-none and aarch64-unknown-linux-musl of Rust.
"""
import contextlib
import fcntl
import os
import pathlib
import pty
import re
import select
import shutil
import struct
import subprocess
import sys
import termios
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
TOOL = (ROOT / "target/release/flyback", "app")
# Made on the first day of contract 3, and never again as long as that is the number: whatever people have made must run in every later Flyback.
FIRST = ROOT / "crates/flyback-app/tests/files/first.app"
WORK = ROOT / "target/app-test"
HOME = str(pathlib.Path.home())


def run(*args, good=True, **more):
    done = subprocess.run([str(a) for a in args], cwd=WORK, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, **more)
    if (done.returncode == 0) != good:
        sys.exit(f"{' '.join(map(str, args))}: ended with {done.returncode}\n{done.stdout}")
    return done.stdout


def said(what, text):
    if what not in text:
        sys.exit(f"not said: {what}\n{text}")
    print(f"ok  {what}")


def edit(name, *changes):
    """The template again, with changes."""
    folder = WORK / name
    for file, old, new in changes:
        text = (folder / file).read_text()
        assert old in text, (file, old)
        (folder / file).write_text(text.replace(old, new, 1))
    return folder


def new(name, *changes):
    run(*TOOL, "new", name, "--local", ROOT / "crates/flyback-app")
    # All of them build into one folder.
    return edit(name, *changes)


def main():
    subprocess.run(["cargo", "build", "--quiet", "--release", "--locked", "-p", "flyback-tool"], cwd=ROOT, check=True)
    shutil.rmtree(WORK, ignore_errors=True)
    WORK.mkdir(parents=True)
    os.environ["CARGO_TARGET_DIR"] = str(WORK / "target")
    if "--offline" in sys.argv:
        # Only with what cargo has fetched before.
        os.environ["CARGO_NET_OFFLINE"] = "true"
    if "--programs" in sys.argv:
        programs()
        return print("app_test: the programs are good")

    for name in ("Hello", "9lives", "player", "p1ayer", "home", "con", "waytoolong"):
        run(*TOOL, "new", name, good=False)
    assert not list(WORK.iterdir())
    print("ok  names that can't be")

    hello = new("ball")
    run(*TOOL, "new", "ball", good=False)
    numbers = "1,60,200"
    subprocess.run(["cargo", "run", "--quiet", "--release", "--", "--shots", WORK / "pc", numbers, "--wav", WORK / "pc.wav"], cwd=hello, check=True)
    # Space, and a button of a controller that nobody has: both turn the word round.
    for folder, held in (("space", "2c"), ("fire", "fire")):
        subprocess.run(["cargo", "run", "--quiet", "--release", "--", "--shots", WORK / folder, "60", "--press", f"10={held}"], cwd=hello, check=True)
    turned = [(WORK / f"{folder}/60.ppm").read_bytes() for folder in ("pc", "space", "fire")]
    assert turned[0] != turned[1] == turned[2], "--press"
    text = run(*TOOL, "build", "ball")
    said("Hello 0.1.0 (ball)", text)
    said("tried as on a Pi: it starts, and made 50 pictures", text)
    run(*TOOL, "check", "ball/ball.app", "--shots", "arm", numbers)
    for n in numbers.split(","):
        assert (WORK / f"pc/{n}.ppm").read_bytes() == (WORK / f"arm/{n}.ppm").read_bytes(), n
    assert (WORK / "pc.wav").stat().st_size == 44 + 200 * 960 * 4
    print("ok  the same pictures on the PC and on the Pi's processor")
    file = (hello / "ball.app").read_bytes()
    assert HOME.encode() not in file and str(ROOT).encode() not in file
    for words in (b"MIT No Attribution", b"flyback-app 3.", b"talc 5.", b"name: ball\n"):
        assert words in file, words
    print(f"ok  no path of this PC in it, and all licences: {len(file) >> 10} KB")
    (WORK / "cut.app").write_bytes(file[:-1])
    said("damaged", run(*TOOL, "check", "cut.app", good=False))

    said("tried as on a Pi: it starts, and made 50 pictures", run(*TOOL, "check", FIRST))
    print("ok  the first app of this contract still runs")

    main_rs = "src/main.rs"
    begin = "        if input.keys.has(ESCAPE) {"
    for name, changes, words in (
        ("panics", [(main_rs, begin, "        if self.pictures == 7 { panic!(\"oh no\"); }\n" + begin)], "it gave up in picture 8: oh no (main.rs:"),
        ("reads", [(main_rs, begin, "        if self.pictures == 3 { unsafe { core::ptr::read_volatile(0x1000 as *const u8) }; }\n" + begin)], "Flyback would end it in picture 4: a fault"),
        ("eats", [(main_rs, begin, "        if self.pictures == 1 { core::mem::forget(alloc::vec![1u8; 200 << 20]); }\n" + begin)], "it gave up in picture 2: memory allocation of 209715200 bytes failed"),
        ("leaves", [(main_rs, begin, "        if self.pictures == 20 { flyback.leave(); }\n" + begin)], "made 21 pictures, with nobody to answer what it asks for, then it ended itself"),
        ("toolarge", [(main_rs, "const SIZE: Size = Size::PAL;", "const SIZE: Size = Size { width: 800, height: 600, clock: 50, ticks: 1 };")], "a picture of 800x600"),
        ("digs", [(main_rs, "flyback_app::app!(Hello);", DIG), (main_rs, begin, "        dig(self.pictures as u32 * 60);\n" + begin)], "its stack was too small"),
        ("words", [("app.txt", "title: Hello", "tittle: Hello")], 'there is no line "title: ..."'),
        ("slips", [("app.txt", "memory: 32", "memmory: 32")], "nobody knows this line: memmory: 32"),
        ("newer", [("app.txt", "memory: 32", "uses: wings")], 'it wants "wings"'),
    ):
        folder = new(name, *changes)
        if name not in ("words", "slips", "newer"):
            # No picture from this PC: some of them don't live so long.
            shutil.copy(ROOT / "scripts/app_test.png", folder / "picture.png")
        text = subprocess.run([*TOOL, "build", name], cwd=WORK, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True).stdout
        said(words, text)

    # Words, links and a file for Flyback, in the window's way. G makes the file and gives it away.
    reader = new("reader", (main_rs, (WORK / "ball" / main_rs).read_text(), (ROOT / "scripts/links_app.rs").read_text()), ("app.txt", "memory: 32", "uses: give colours\nopens: http https"))
    shots = {}
    for folder, args in (("none", []), ("one", ["https://a.example/"]), ("two", ["https://a.example/", "--tell", "5=https://b.example/"])):
        subprocess.run(["cargo", "run", "--quiet", "--release", "--", *args, "--yes", "--press", "20=0a", "--shots", WORK / f"reader-{folder}", "10,60"], cwd=reader, check=True, stdin=subprocess.DEVNULL)
        shots[folder] = (WORK / f"reader-{folder}/10.ppm").read_bytes()
        given = reader / "target/card/games/c64/Example.d64"
        assert given.stat().st_size == 174848 and not (reader / "target/card/home/apps/reader/load/Example.d64").exists()
        given.unlink()
    assert len(set(shots.values())) == 3
    print("ok  words, words for one that is open, and a file handed over")
    said("made 50 pictures", run(*TOOL, "build", "reader"))

    # A program of 12 MB with 64 MB in use, as a browser has.
    big = new("big", ("app.txt", "memory: 32\n", ""), (main_rs, "        // The first option", "        let all: Vec<Vec<u8>> = (0..64 << 10).map(|i| alloc::vec![i as u8; 1000]).collect();\n        core::mem::forget(all);\n        assert!(core::hint::black_box(DATA)[5 << 20] == 0);\n        // The first option"),
              (main_rs, "flyback_app::app!(Hello);", "static DATA: &[u8] = include_bytes!(\"../data.bin\");\nflyback_app::app!(Hello, stack = 16);"))
    (big / "data.bin").write_bytes(bytes(12 << 20))
    said("made 50 pictures", run(*TOOL, "build", "big"))
    programs()
    if "--keep" not in sys.argv:
        shutil.rmtree(WORK)
    print("app_test: all good")


def programs():
    """For the shell, as docs/tools.md says."""
    qemu = "qemu-aarch64"
    for kind in ("--c", "--rust"):
        name = "greet" + kind[2:]
        run(*TOOL, "new", kind, name)
        said("a program for Flyback's shell", run(*TOOL, "build", name))
        for words, data, answer in ((["Kim", "Jo"], "", "Hello, Kim!\nHello, Jo!\n"), (["-"], "a\nb\n", "   1  a\n   2  b\n")):
            r = subprocess.run([qemu, WORK / name / name, *words], input=data, capture_output=True, text=True)
            assert (r.stdout, r.returncode) == (answer, 0), r
        run(*TOOL, "new", kind, name, good=False)
    whole = (WORK / "greetc/greetc").read_bytes()
    for name, data, words in (("half.bin", whole[:3000], "the file is damaged"), ("pc.bin", whole[:18] + b"\x3e\0" + whole[20:], "a program for another processor"), ("text.bin", b"#!/bin/sh\n", "not an app")):
        (WORK / name).write_bytes(data)
        said(words, run(*TOOL, "check", name, good=False))
    run(*TOOL, "cc", ROOT / "crates/tool/tests/trial.c", "-lm", "-o", "trial")
    assert subprocess.run([qemu, WORK / "trial", "exit", "7"]).returncode == 7
    # The screen as a terminal has it: pyte isn't there everywhere, so only what came last at each place is looked at.
    run(*TOOL, "cc", ROOT / "crates/tool/tests/screen.c", "-lcurses", "-o", "screen")
    pid, fd = pty.fork()
    if pid == 0:
        os.environ["TERM"] = "xterm-256color"
        fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 25, 80, 0, 0))
        os.execvp(qemu, [qemu, WORK / "screen"])
    cells, at, raw = [[" "] * 80 for _ in range(25)], [0, 0], ""

    def until(row, text):
        nonlocal raw
        end = time.monotonic() + 20
        while text not in "".join(cells[row]):
            assert time.monotonic() < end, (row, text, ["".join(c).rstrip() for c in cells])
            if select.select([fd], [], [], 0.2)[0]:
                raw += os.read(fd, 65536).decode()
            while m := re.match(r"\x1b\[([?>]?[0-9;]*)([A-Za-z])|\x1b[()].|\x1b[=>78]|[^\x1b]", raw):
                raw = raw[m.end():]
                if m[2] == "H":
                    y, x = ([int(n or 1) for n in m[1].split(";")] + [1, 1])[:2]
                    at[:] = y - 1, x - 1
                elif m[2] == "J":
                    for row_ in cells:
                        row_[:] = [" "] * 80
                elif m[2] == "K":
                    cells[at[0]][at[1]:] = [" "] * (80 - at[1])
                elif m[2] is None and m[0] == "\r":
                    at[1] = 0
                elif m[2] is None and m[0] == "\n":
                    at[0] += 1
                elif m[2] is None and m[0] >= " ":
                    cells[at[0]][at[1]] = m[0]
                    at[1] += 1

    until(0, "80x25")
    until(2, "a window")
    assert "under" not in "".join(cells[2]), "a window lies over what is below it"
    os.write(fd, b"\x1b[A")
    until(7, "up")
    until(2, "    under the window")
    until(8, "Name?")
    os.write(fd, b"Kimm\x7f\r")
    until(9, "<Kim> 3")
    until(10, "nothing")
    os.write(fd, b"x")
    left = b""
    with contextlib.suppress(OSError):
        while some := os.read(fd, 4096):
            left += some
    assert b"bye" in left and os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]) == 3, left


DIG = """#[inline(never)]
fn dig(deep: u32) -> u32 {
    let here = core::hint::black_box([deep; 64]);
    if deep == 0 { 0 } else { dig(deep - 1) + here[7] }
}

flyback_app::app!(Hello, stack = 1);"""

if __name__ == "__main__":
    main()
