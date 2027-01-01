#!/usr/bin/env python3
"""How long the parts of a picture take on a Pi: scripts/bench.py ADDRESS [--kernel FILE] [--build] [--hdmi] [PART...]

Starts target/bench.img from RAM (feature `bench`, crates/kernel/src/bench.rs): games of our own on a stick in RAM that is Flyback's home, so nothing is
written to the card or a disk. PARTS: `alone` (each step with made-up pictures), or GAME:MODE[:EFFECT], for example c64:576i50 or amiga:720p60:tube.
Without any: `alone` and all games over SCART in 288p50 and 576i50 and in the mode of their own (`own`), with --hdmi also in 720p60. Each takes about
8 s. All times are microseconds per picture of the game. With --places also the functions in which core 1 spends its time. With --lag how long a button
takes to be seen: PARTS are GAME:MODE[:PICTURES AHEAD] then, a minute each (docs/lag.md). In the end the kernel of the card is started again.
The parts of `a2600`, `a2600-plain`, `snes`, `snes-ground`, `snes-plain`, `snes-second`, `snes-drawn`, `spectrum`, `spectrum-plain`, `megadrive` and `megadrive-pal` have to be named, with --build as well: not everything fits into one kernel.
"""
import argparse
import bisect
import collections
import os
import pathlib
import random
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time

import fake_tls
import keys

ROOT = pathlib.Path(__file__).resolve().parent.parent
IMAGE, STICK = ROOT / "target/bench.img", ROOT / "target/bench-stick.bin"
TOOL = ROOT / "target/release/flyback"
# The apps of all but the PC.
LEFT = ("amiga", "c64", "nes", "player", "ringlet")
# What only fits with fewer of the others: it has to be asked for, when the kernel is built, too.
MORE = ("snes", "a2600", "spectrum", "megadrive")
GAMES = {"megadrive": "/games/megadrive/heavy.md", "megadrive-pal": "/games/megadrive/heavy50.md", "spectrum": "/games/spectrum/heavy.z80", "spectrum-plain": "/games/spectrum/probe.z80", "a2600": "/games/a2600/heavy.a26", "a2600-plain": "/games/a2600/probe.a26", "c64": "/games/c64/heavy.prg", "amiga": "/games/amiga/heavy.adf", "ringlet": "/apps/ringlet", "player": "/music/heavy.xm", "pc": "/games/pc/heavy.img", "pc32": "/games/pc/heavy32.img", "nes": "/games/nes/heavy.nes",
         "snes": "/games/snes/heavy.sfc", "snes-plain": "/games/snes/plain.sfc", "snes-ground": "/games/snes/ground.sfc", "snes-second": "/games/snes/second.sfc",
         "snes-drawn": "/games/snes/drawn.sfc"}
# Red as long as the fire button of the first controller is down, two pictures later for the C64 and the Amiga, one for the NES.
LAGS = {"c64": "/games/c64/lag.prg", "amiga": "/games/amiga/lag.adf", "nes": "/games/nes/lag.nes"}
SECONDS = 5


def make_stick(apps):
    """A FAT32 stick as its blocks that aren't zero, each behind its number."""
    with tempfile.TemporaryDirectory() as tmp:
        tmp, image = pathlib.Path(tmp), pathlib.Path(tmp) / "stick.img"
        files = tmp / "files"
        files.mkdir()
        subprocess.run(["cargo", "run", "--quiet", "--release", "-p", "flyback-emu-check", "--example", "bench", files], cwd=ROOT, check=True)
        (files / "saves").mkdir()
        for name in {*LEFT, *MORE} - {*apps}:
            shutil.rmtree(files / "games" / name, ignore_errors=True)
        subprocess.run([ROOT / "scripts/apps.sh", *apps], check=True, stdout=subprocess.DEVNULL)
        # The helper that believes scripts/fake_tls.py, and the PC, if somebody has built them (scripts/apps.sh).
        (files / "apps").mkdir()
        for app in (*(ROOT / f"target/apps/{name}.app" for name in apps), ROOT / "target/apps-test/https.app", ROOT / "target/apps/pc.app"):
            if app.exists():
                shutil.copy(app, files / "apps")
        (files / "beam-home.txt").write_text(f"id: {1:032x}\ndisk: BENCH\n")
        with image.open("wb") as f:
            f.truncate(64 << 20)
        subprocess.run(["sfdisk", "--quiet", "--label", "dos", image], input=b"start=2048, type=c", check=True)
        subprocess.run(["mkfs.fat", "-F", "32", "-s", "1", "-n", "BENCH", "--offset", "2048", image, str(63 << 10)], check=True, stdout=subprocess.DEVNULL)
        subprocess.run(["mcopy", "-s", "-i", f"{image}@@1048576", *files.iterdir(), "::"], check=True)
        data = image.read_bytes()
        blocks = (data[at:at + 512] for at in range(0, len(data), 512))
        STICK.write_bytes(b"".join(n.to_bytes(4, "little") + b for n, b in enumerate(blocks) if any(b)))


def build(*features, parts=()):
    """With only the apps that the parts need, if there are any."""
    make_stick([name for name in (*LEFT, *MORE) if any(re.match(name, part) for part in parts)] or LEFT)
    subprocess.run([ROOT / "scripts/build.sh", "--features", ",".join(["bench", *features])], check=True,
                   env=os.environ | {"FLYBACK_BENCH": str(STICK)})
    (ROOT / "target/kernel8.img").replace(IMAGE)
    shutil.copy(ROOT / "target/aarch64-unknown-none/release/flyback-kernel", IMAGE.with_suffix(".elf"))


class Pi:
    def __init__(self, address):
        self.address = address

    def tool(self, *args):
        return subprocess.run([TOOL, "update", *map(str, args), self.address], capture_output=True, text=True).stdout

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
        # Only what comes now: the log forgets its beginning, and with it answers of before.
        end, again = time.monotonic() + seconds, 0
        while not (last := self.log()[-300:]):  # it didn't answer
            if time.monotonic() > end:
                sys.exit(f"{line}: no log")
            time.sleep(0.4)
        while not (found := re.findall(mark, self.log().rpartition(last)[2], re.M)):
            # A packet may get lost.
            if time.monotonic() > again:
                self.send(f"LB-ASK {line}")
                again = time.monotonic() + 3
            if time.monotonic() > end:
                sys.exit(f"{line}: no answer\n{self.log()[-3000:]}")
            time.sleep(0.4)
        return found[-1]

    def start(self, kernel):
        key = subprocess.run([ROOT / "scripts/update-key.sh"], check=True, stdout=subprocess.PIPE, text=True).stdout.strip()
        subprocess.run([TOOL, "update", "run", "--key", key, "--kernel", kernel, self.address], check=True, stdout=subprocess.DEVNULL)
        self.until(r"^BENCH stick true")
        self.until(r"Flyback's home is /usb/BENCH")
        # The self test ends with a key, and so does the start screen.
        time.sleep(2)
        self.send("LB-KEYo")
        time.sleep(2)

    def back(self):
        """To the kernel of the card, by Ctrl+Alt+Del over the menu bar: with a game in front it would only reset that."""
        self.send("LB-KEY=\x45")
        time.sleep(1)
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


def lag(pi, part, times=40):
    """Presses and lets go at any time of a picture. The kernel writes for each how long it took, and where the time went."""
    game, mode, ahead = (part.split(":") + ["0"])[:3]
    pi.ask(f"bench|mode|{mode}")
    pi.ask(f"start|{LAGS[game]}", 60)
    pi.ask(f"option|run-ahead|{int(ahead) + 1}")
    # Pictures begin later and later at first, until they are just ready in time.
    time.sleep(35)
    line = r"^lag: (\d+) vsyncs, (\d+) pictures, (\d+) us .*?: (\d+) .*?, (\d+) .*?, (\d+) .*?, (\d+) .*?, (\d+) .*?; (\d+)"
    for n in range(times):
        keys.press(pi.address, "^" if n % 2 else "^a")
        time.sleep(0.13 + random.random() * 0.06)
    # The log forgets its beginning, so nothing can be counted from there.
    seen = [list(map(int, found)) for found in re.findall(line, pi.log().rpartition(f"WORLD option|run-ahead|{int(ahead) + 1} = ")[2], re.M)]
    steady = re.findall(r"^game: \d+ pictures.*?(\d+) not at their vsync, begun (\d+) us .*?(\d+) gaps", pi.log(), re.M)[-1]
    pi.ask("end|")
    time.sleep(3)
    vsyncs, _, drawn, *way, left = (sum(column) / len(seen) for column in zip(*seen))
    names = ("until it is read", "game", "computed", "waits", "drawn", "to the vsync")
    return {"vsyncs": f"{vsyncs:.2f}", "ms": f"{(drawn + left) / 1000:.1f}", **{name: f"{us / 1000:.1f}" for name, us in zip(names, (*way, left))}, "times": str(len(seen)),
            "begun": f"{int(steady[1]) / 1000:.1f}", "missed": steady[0], "gaps": steady[2]}


# What happens in the network while a game runs: a page without TLS, the same with TLS, and one line after the other, each with a greeting: to a server that is known (again), and to a new one each time.
LOADS = {"": None, "+ http": "load|{plain}||100000000|1", "+ https": "load|{tls}|a.example|100000000|1", "+ 4 https": "load|{tls}|a.example|100000000|4", "+ again": "load|{tls}|a.example|100|4|100000", "+ greetings": "load|{tls}|n#.w.example|100|1|100000",
         "+ 4 greetings": "load|{tls}|n#.w.example|100|4|100000"}


def servers(address):
    """The computer's own address as the Pi sees it, with a page without and one with TLS."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.connect((address, 24198))
        own = s.getsockname()[0]
    return {"plain": f"{own}:{fake_tls.start(own, tls=False).server_address[1]}", "tls": f"{own}:{fake_tls.start(own).server_address[1]}"}


def beside(pi, part, there):
    """How a game gets on beside each of LOADS: rows for the table."""
    game, *more = part.split(":")
    mode, ahead = more + ["own", "0"][len(more):]
    pi.ask(f"bench|mode|{mode}")
    pi.ask(f"start|{GAMES[game]}", 60)
    if ahead != "0":
        pi.ask(f"option|run-ahead|{int(ahead) + 1}")
    # Pictures begin later and later at first, until they are just ready in time.
    time.sleep(35)
    for name, load in LOADS.items():
        pi.ask("turns|")
        pi.ask("bench|clear")
        if load:
            pi.ask(load.format(**there))
        time.sleep(22)
        row = values(pi.ask("bench|parts"))
        turns = pi.ask("turns|")
        row["turn"], row["gaps"] = re.search(r"(\d+) us", turns)[1], re.search(r"gaps (\d+)", turns)[1]
        # The log says it every 10 s, the last time for the time with this load.
        row["longest"], row["late"], row["missed"] = re.findall(r"^game: \d+ pictures.*?longest (\d+) us, (\d+) late, (\d+) not at their vsync", pi.log(), re.M)[-1]
        if load:
            told = pi.ask("loaded|")
            n, over, us = map(int, re.search(r"(\d+) bytes, (\d+) lines over, (\d+) us", told).groups())
            row["MB/s"], row["greetings/s"] = f"{n / us:.1f}", f"{over * 1e6 / us:.0f}"
            print(f"  {part} {name}: {told}", file=sys.stderr, flush=True)
            time.sleep(1)
        yield f"{part} {name}", row
    pi.ask("end|")
    time.sleep(3)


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
    parser.add_argument("--lag", action="store_true", help="how long a button takes to be seen, in ms")
    parser.add_argument("--https", action="store_true", help="how games get on beside lines with TLS, which the Pi opens to this computer; PARTS are GAME:MODE[:PICTURES AHEAD]; wants `scripts/apps.sh https-test` before --build")
    parser.add_argument("parts", nargs="*")
    args = parser.parse_args()
    if args.build:
        build(*args.features, parts=args.parts)
    if not TOOL.exists():
        subprocess.run(["cargo", "build", "--quiet", "--release", "-p", "flyback-tool"], cwd=ROOT, check=True)
    modes = ["own", "288p50", "576i50"]
    parts = args.parts or [f"{game}:own" for game in LAGS] if args.lag else args.parts or ["alone", *(f"{game}:{mode}" for game in GAMES if not game.startswith(MORE) for mode in modes), *(f"{game}:720p60:tube" for game in GAMES if args.hdmi)]
    pi = Pi(args.address)
    # Also when somebody ends this, the Pi goes back to its own kernel.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit("ended from outside"))
    rows = []
    try:
        pi.start(args.kernel)
        print(re.findall(r"cores 2 and 3 help.*", pi.log())[-1], "|", pi.ask("bench|heat"))
        there = servers(args.address) if args.https else {}
        if args.https:
            pi.ask(f"now|{int(time.time())}")
        for part in parts:
            if args.https:
                rows += beside(pi, part, there)
                continue
            if args.lag:
                rows.append((part, lag(pi, part)))
                print(f"  {part}", file=sys.stderr, flush=True)
                continue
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
