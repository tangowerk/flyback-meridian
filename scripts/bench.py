#!/usr/bin/env python3
"""How long the parts of a picture take on a Pi: scripts/bench.py ADDRESS [--kernel FILE] [--build] [--hdmi] [PART...]

Starts target/bench.img from RAM (feature `bench`, crates/kernel/src/bench.rs): games of our own on a stick in RAM that is Beam's home, so nothing is
written to the card or a disk. PARTS: `alone` (each step with made-up pictures), or GAME:MODE[:EFFECT], for example c64:576i50 or amiga:720p60:tube.
Without any: `alone` and all games over SCART in 288p50 and 576i50 and in the mode of their own (`own`), with --hdmi also in 720p60. Each takes about
8 s. All times are microseconds per picture of the game. With --places also the functions in which core 1 spends its time. In the end the kernel of the card is started again.
"""
import argparse
import bisect
import collections
import os
import pathlib
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
IMAGE, STICK = ROOT / "target/bench.img", ROOT / "target/bench-stick.bin"
TOOL = ROOT / "target/release/beam-update"
GAMES = {"c64": "/games/c64/heavy.prg", "amiga": "/games/amiga/heavy.adf", "ringlet": "/apps/ringlet", "player": "/music/heavy.xm", "pc": "/games/pc/heavy.img", "pc32": "/games/pc/heavy32.img", "nes": "/games/nes/heavy.nes"}
SECONDS = 5


def make_stick():
    """A FAT32 stick as its blocks that aren't zero, each behind its number."""
    with tempfile.TemporaryDirectory() as tmp:
        tmp, image = pathlib.Path(tmp), pathlib.Path(tmp) / "stick.img"
        files = tmp / "files"
        files.mkdir()
        subprocess.run(["cargo", "run", "--quiet", "--release", "-p", "luneo-beam-emu-check", "--example", "bench", files], cwd=ROOT, check=True)
        (files / "saves").mkdir()
        (files / "beam-home.txt").write_text(f"id: {1:032x}\ndisk: BENCH\n")
        with image.open("wb") as f:
            f.truncate(64 << 20)
        subprocess.run(["sfdisk", "--quiet", "--label", "dos", image], input=b"start=2048, type=c", check=True)
        subprocess.run(["mkfs.fat", "-F", "32", "-s", "1", "-n", "BENCH", "--offset", "2048", image, str(63 << 10)], check=True, stdout=subprocess.DEVNULL)
        subprocess.run(["mcopy", "-s", "-i", f"{image}@@1048576", *files.iterdir(), "::"], check=True)
        data = image.read_bytes()
        blocks = (data[at:at + 512] for at in range(0, len(data), 512))
        STICK.write_bytes(b"".join(n.to_bytes(4, "little") + b for n, b in enumerate(blocks) if any(b)))


def build(*features):
    make_stick()
    subprocess.run([ROOT / "scripts/build.sh", "--features", ",".join(["bench", *features])], check=True,
                   env=os.environ | {"LUNEO_BEAM_BENCH": str(STICK), "LUNEO_BEAM_SONG": ""})
    (ROOT / "target/kernel8.img").replace(IMAGE)
    shutil.copy(ROOT / "target/aarch64-unknown-none/release/luneo-beam-kernel", IMAGE.with_suffix(".elf"))


class Pi:
    def __init__(self, address):
        self.address = address

    def tool(self, *args):
        return subprocess.run([TOOL, *map(str, args), self.address], capture_output=True, text=True).stdout

    def log(self):
        return self.tool("log").replace("\r", "").rsplit("--- this start", 1)[-1]

    def send(self, data):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.sendto(data.encode("latin-1"), (self.address, 24198))

    def until(self, pattern, behind="", seconds=30):
        """What is in the log, behind the last place with these words: the log forgets its beginning."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if found := re.findall(pattern, self.log().rpartition(behind)[2] if behind else self.log(), re.M):
                return found
            time.sleep(0.4)
        sys.exit(f"never seen: {pattern}\n{self.log()[-3000:]}")

    def ask(self, line, seconds=30):
        """An answer of the bench or the world to exactly this question."""
        mark = rf"^(?:WORLD|BENCH) {re.escape(line.removeprefix('bench|'))} = (.*)$"
        before = len(re.findall(mark, self.log(), re.M))
        end, again = time.monotonic() + seconds, 0
        while len(found := re.findall(mark, self.log(), re.M)) <= before:
            # A packet may get lost.
            if time.monotonic() > again:
                self.send(f"LB-ASK {line}")
                again = time.monotonic() + 3
            if time.monotonic() > end:
                sys.exit(f"{line}: no answer\n{self.log()[-3000:]}")
            time.sleep(0.4)
        return found[-1]

    def start(self, kernel):
        key = pathlib.Path.home() / ".config/luneo-beam/update.key"
        subprocess.run([TOOL, "run", "--key", key, "--kernel", kernel, self.address], check=True, stdout=subprocess.DEVNULL)
        self.until(r"^BENCH stick true")
        self.until(r"Beam's home is /usb/BENCH")
        # The self test ends with a key, and so does the start screen.
        time.sleep(2)
        self.send("LB-KEYo")
        time.sleep(2)

    def back(self):
        """To the kernel of the card, by Ctrl+Alt+Del."""
        self.send("LB-KEY=\x4c\xe0\xe2")
        for _ in range(60):
            time.sleep(1)
            if "ram" not in (said := self.tool("status")) and said:
                return print("back:", said.strip())
        print("it isn't back at the card's kernel", file=sys.stderr)


def table(rows):
    names = list(dict.fromkeys(name for _, values in rows for name in values))
    lines = [["", *names]] + [[name, *(values.get(n, "") for n in names)] for name, values in rows]
    widths = [max(len(line[i]) for line in lines) for i in range(len(names) + 1)]
    for line in lines:
        print("  ".join(cell.ljust(widths[0]) if i == 0 else cell.rjust(widths[i]) for i, cell in enumerate(line)))


def places(pi, elf, part):
    """Core 0 asks in each of its turns where core 1 is. Waiting for the next picture is no function of a game."""
    pi.ask("bench|samples|on")
    time.sleep(40)
    print(part, pi.ask("bench|samples|off"))
    found = []
    while words := pi.ask(f"bench|samples|{len(found)}").split():
        found += [(int(at, 16), int(n)) for at, n in (word.split(":") for word in words)]
        if len(found) >= 3000:
            break
    (ROOT / f"target/places-{part.replace(':', '-')}.txt").write_text("".join(f"{at:x} {n}\n" for at, n in found))
    nm = sorted((pathlib.Path.home() / ".rustup/toolchains").glob("*/lib/rustlib/*/bin/llvm-nm"))[0]
    names = [line.split(" ", 2) for line in subprocess.run([nm, "-C", "-n", "--defined-only", elf], capture_output=True, text=True, check=True).stdout.splitlines()]
    starts = [int(at, 16) for at, _, _ in names]
    sums = collections.Counter()
    # Behind the kernel's 8 MB: 4 MB for code that a guest makes, and all the rest (crates/kernel/src/bench.rs).
    kernel, zone = 8 << 20, 4 << 20
    for at, n in found:
        sums[names[bisect.bisect(starts, at) - 1][2] if at < kernel else "code made by the guest" if at < kernel + zone else "elsewhere"] += n
    made = collections.Counter()
    for at, n in found:
        if kernel <= at < kernel + zone:
            made[(at - kernel) // 128 * 128] += n
    with open(ROOT / f"target/made-{part.replace(':', '-')}.txt", "w") as file:
        for at, _ in made.most_common(200):
            print(f"{at:x}", pi.ask(f"bench|made|{at:x}"), file=file)
    for name, n in sums.most_common(25):
        print(f"{100 * n / sums.total():5.1f} %  {name[:150]}")


def values(text):
    return {" ".join(words[:-1]): words[-1] for part in text.split(" | ") if (words := part.split())}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("address")
    parser.add_argument("--kernel", type=pathlib.Path, default=IMAGE)
    parser.add_argument("--build", action="store_true")
    parser.add_argument("--hdmi", action="store_true")
    parser.add_argument("--stay", action="store_true", help="leave the kernel running")
    parser.add_argument("--features", nargs="*", default=[])
    parser.add_argument("--soak", type=int, default=0, metavar="MINUTES", help="only play the first part that long, and say how warm the chip gets")
    parser.add_argument("--places", action="store_true", help="also where core 1 is while it computes: the functions, and target/places-PART.txt for llvm-objdump")
    parser.add_argument("parts", nargs="*")
    args = parser.parse_args()
    if args.build:
        build(*args.features)
    if not TOOL.exists():
        subprocess.run(["cargo", "build", "--quiet", "--release", "-p", "luneo-beam-tool"], cwd=ROOT, check=True)
    modes = ["own", "288p50", "576i50"]
    parts = args.parts or ["alone", *(f"{game}:{mode}" for game in GAMES for mode in modes), *(f"{game}:720p60:tube" for game in GAMES if args.hdmi)]
    pi = Pi(args.address)
    # Also when somebody ends this, the Pi goes back to its own kernel.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit("ended from outside"))
    pi.start(args.kernel)
    print(re.findall(r"cores 2 and 3 help.*", pi.log())[-1], "|", pi.ask("bench|heat"))
    rows = []
    try:
        for part in parts:
            if part == "alone":
                pi.ask("bench|alone", 60)
                for name in ("fit", "plain", "chip", "copy"):
                    print()
                    table([(head, values(rest)) for head, rest in re.findall(rf"^ALONE {name} ([^|\n]*) \| (.*)$", pi.log(), re.M)])
                print(flush=True)
                continue
            game, mode, effect = (part.split(":") + ["off"])[:3]
            pi.ask(f"bench|mode|{mode}")
            pi.ask(f"bench|effect|{effect}")
            pi.send(f"LB-ASK start|{GAMES[game]}")
            shown = pi.until(r"^game in (\S+).* of (\S+),", f"BENCH effect|{effect} = ")[-1]
            for half in range(args.soak * 2):
                print(f"{half / 2:4} min: {pi.ask('bench|heat')}", flush=True)
                time.sleep(30)
            time.sleep(4)
            pi.ask("turns|")
            pi.ask("bench|clear")
            time.sleep(SECONDS)
            row = values(pi.ask("bench|parts"))
            row["gaps"] = re.search(r"gaps (\d+)", pi.ask("turns|"))[1]
            rows.append((f"{part} ({shown[1]} in {shown[0]})", row))
            print(f"  {rows[-1][0]}", file=sys.stderr, flush=True)
            if args.places:
                places(pi, args.kernel.with_suffix(".elf"), part)
            pi.ask("end|")
            time.sleep(3)
        print(pi.ask("bench|heat"))
    finally:
        if rows:
            table(rows)
        if not args.stay:
            pi.back()


if __name__ == "__main__":
    main()
