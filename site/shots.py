#!/usr/bin/env python3
"""Takes the manual's pictures of the screen in QEMU, with a card of made-up games: site/shots.py DIR [shell] [pages] [programs]. Wants ImageMagick, mtools and

    scripts/apps.sh; scripts/stories.sh; scripts/programs-c.sh; FLYBACK_OUTPUT=crt scripts/build.sh --features test-keys,qemu-card; cp target/kernel8.img target/test-crt.img

They come out as Flyback has them, in the shape of a TV set. Look at each one before it gets into docs/pictures."""
import fcntl
import functools
import json
import os
import pathlib
import socket
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / "scripts"), str(ROOT / "site")]
import keys  # noqa: E402
import ssh_test  # noqa: E402

source = (ROOT / "scripts/qemu-test.py").read_text()
exec(source[source.index("def typed(text):"):source.index("def clicker(")])

ENTER, ESCAPE, RIGHT, DOWN, F2 = "=28", "=29", "=4f", "=51", "=3b"


def make_card(path):
    """64 MB are too few: all apps are on it."""
    with path.open("wb") as f:
        f.truncate(256 << 20)
    subprocess.run(["sfdisk", "--quiet", "--label", "dos", path], input=b"start=2048, type=c, bootable", check=True)
    subprocess.run(["mkfs.fat", "-F", "32", "-s", "1", "-n", "FLYBACK", "--offset", "2048", path, str((256 * 2048 - 2048) // 2)], check=True, stdout=subprocess.DEVNULL)
    at, ours = f"{path}@@1048576", ROOT / "crates/emu-check"
    probe = (ours / "c64/probe.prg").read_bytes()
    files = {"roms/c64/basic.rom": bytes(8192), "roms/c64/kernal.rom": (ours / "c64/kernal.bin").read_bytes(), "roms/c64/chargen.rom": bytes(4096), "roms/c64/dos1541.rom": (ours / "c64/dos.bin").read_bytes(),
             "home/notes.txt": b"Lamp oil\nTwo stamps\nA tube, if they have one\n", "home/diary.txt": b"It rained.\n",
             "home/bin/evening.sh": b"# evening.sh\nvolume=15\nletters=2\nrun ringlet\n",
             "games/nes/Copper Maze.nes": (ours / "nes/probe.nes").read_bytes(), "games/amiga/Paper Garden.adf": bytes(901120), "games/c64/Copper Maze.crt": bytes(65616),
             "music/Digital Rendezvous.xm": (ROOT / "crates/intro/src/digital-rendezvous.xm").read_bytes(),
             "home/dial.txt": b"Harbour BBS: telnet bbs.example\nOld times: telnet -b 300 bbs.example\nPetscii Corner: telnet -t petscii bbs.example 6400\n"}
    files |= {f"games/c64/{n}.prg": probe + bytes(len(n) ** 4 % 38000) for n in ("Amber Harbour", "Hollow Tower", "Lighthouse Keeper", "Lunar Garden", "Tidal Runner", "Violet Lantern")}
    files |= {f"games/c64/Quiet Orbit (Disk {i} of 2).d64": bytes(174848) for i in (1, 2)}
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as tmp:
        tmp = pathlib.Path(tmp)
        for name, data in files.items():
            (tmp / name).parent.mkdir(parents=True, exist_ok=True)
            (tmp / name).write_bytes(data)
        (tmp / "pictures").mkdir()
        import pictures
        from PIL import Image
        Image.fromarray((pictures.scene(640, 480).clip(0, 1) * 255).astype("uint8")).save(tmp / "pictures/Harbour at night.png")
        put = lambda *what: subprocess.run(["mcopy", "-s", "-o", "-D", "s", "-i", at, *map(str, what), "::"], check=True)
        put(ROOT / "boot/config.txt", ROOT / "target/test-crt.img", *(ROOT / "boot/card").iterdir(), ROOT / "target/programs/home")
        put(*tmp.iterdir())
    # Without one of them mcopy would take the folder from the card and put it here.
    stories = list((ROOT / "target/stories/games").glob("*.z3"))
    assert stories, "scripts/stories.sh first"
    subprocess.run(["mcopy", "-i", at, *stories, "::/games/story/"], check=True)
    subprocess.run(["mmd", "-i", at, "::/apps"], check=True)
    subprocess.run(["mcopy", "-i", at, *(a for a in (ROOT / "target/apps").glob("*.app") if a.stem not in ("probe", "meridian")), "::/apps/"], check=True)


class Device:
    def __init__(self, out, card):
        self.out, self.port = out, ssh_test.free_port()
        self.tmp = tempfile.TemporaryDirectory()
        self.qmp = f"{self.tmp.name}/q"
        self.qemu = subprocess.Popen(["qemu-system-aarch64", "-M", "raspi4b", "-kernel", ROOT / "target/test-crt.img", "-display", "none", "-serial", "stdio", "-qmp", f"unix:{self.qmp},server=on,wait=off",
                                      "-drive", f"if=sd,format=raw,file={card}", "-nic", f"user,hostfwd=udp:127.0.0.1:{self.port}-:24198,hostfwd=tcp:127.0.0.1:{self.port}-:24198"],
                                     stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.log = bytearray()
        threading.Thread(target=self.read, daemon=True).start()
        self.press = functools.partial(keys.press, "127.0.0.1", port=self.port)

    def read(self):
        while data := self.qemu.stdout.read1():
            self.log.extend(data)

    def wait(self, text, count=1, timeout=40):
        end = time.monotonic() + timeout
        while self.log.count(text.encode()) < count and time.monotonic() < end:
            time.sleep(0.05)
        return self.log.count(text.encode()) >= count

    def line(self, text, seconds=1.0):
        self.press(*typed(text), ENTER)
        time.sleep(seconds)

    def clear(self):
        self.line("clear", 0.5)

    def look(self, name):
        raw = self.out / f"{name}.ppm"
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(10)
            s.connect(self.qmp)
            f = s.makefile("rw")
            f.readline()
            for command in ({"execute": "qmp_capabilities"}, {"execute": "stop"}, {"execute": "screendump", "arguments": {"filename": str(raw)}}, {"execute": "cont"}):
                f.write(json.dumps(command) + "\n")
                f.flush()
                while "return" not in (answer := json.loads(f.readline())):
                    assert "error" not in answer, answer
        # Each dot four or more, then to the shape of the tube: letters stay sharp.
        subprocess.run(["magick", raw, "-sample", "400%", "-filter", "Box", "-resize", "960x720!", "-dither", "None", "-colors", "64", "-define", "png:compression-level=9", self.out / f"{name}.png"], check=True)
        raw.unlink()
        print(name, flush=True)

    def end(self):
        self.qemu.kill()
        self.qemu.wait()
        (self.out / "log.txt").write_bytes(self.log)


# ---- What is done for the pictures.

def shell(d):
    d.line("volume 65")
    d.clear()
    d.line("cd /games")
    d.line("ls c64")
    d.line("ls -l c64 | sort -k size | tail -n 3")
    d.line("cat /home/notes.txt | grep -i tube")
    d.line("volume")
    d.look("shell")
    d.press(ESCAPE, F2, "@0.8")
    d.look("bar")
    # The one of the README, docs/pictures/shell.png.
    d.press(ESCAPE, ESCAPE, "@0.5", F2, *[RIGHT] * 4, "@0.8")
    d.look("apps")
    d.press(ESCAPE, ESCAPE, "@0.5")
    d.clear()
    d.line("cd", 0.5)
    d.line("edit bin/evening.sh", 1.5)
    d.look("edit")
    d.press(ESCAPE, "@1")
    d.clear()
    d.line("dial", 1.5)
    d.look("dial")
    d.press(ESCAPE, "@0.5")
    d.clear()
    d.line("ssh pair", 2.5)
    d.look("pair")


def pages(d):
    for name in ("mode", "geometry", "system", "letters"):
        d.line(f"menu {name}", 2)
        d.look(name)
        d.press(ESCAPE, ESCAPE, "@0.7")
        d.clear()


def programs(d):
    d.line("run zork i", 4)
    d.press(*typed("open mailbox"), ENTER, "@1.5", *typed("read leaflet"), ENTER, "@2")
    d.look("zork")
    d.press(ESCAPE, "@1.5")
    # A game that stands still doesn't have its menu in QEMU: those pages come from `--example render` of crates/menu.
    d.line("run ringlet", 6)
    d.press(ENTER, "@3", RIGHT, "@0.5", DOWN, "@0.5", "=2c", "@1", "s", "@2")
    d.look("overlay")
    d.press("s", "@0.5", "=29+e3", "@1")
    d.line("stop", 2)
    d.line("run digital", 9)
    d.look("player")
    d.press(ESCAPE, "@2")
    d.line("run harbour", 5)
    d.look("viewer")
    d.press(ESCAPE, "@2")
    d.clear()
    d.line("art -o", 2)
    d.look("art")


def main():
    out = pathlib.Path(sys.argv[1]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    # As scripts/qemu-test.py with a few tests: one checkout at a time.
    turn = open(pathlib.Path("/tmp") / f"luneo-beam-qemu-{os.getuid()}-few.lock", "w")
    fcntl.flock(turn, fcntl.LOCK_EX)
    for scene in (shell, pages, programs):
        if sys.argv[2:] and scene.__name__ not in sys.argv[2:]:
            continue
        card = out / f"{scene.__name__}.img"
        make_card(card)
        d = Device(out, card)
        try:
            assert d.wait("address 10.0.2.15"), d.log.decode(errors="replace")[-1500:]
            time.sleep(1)
            d.press("=2c")
            assert d.wait("post: over")
            time.sleep(2)
            d.line("baud off")
            d.clear()
            scene(d)
        finally:
            d.end()
            card.unlink()


if __name__ == "__main__":
    main()
