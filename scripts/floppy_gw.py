#!/usr/bin/env python3
"""Compares crates/floppy with `gw`, the program of the Greaseweazle's makers, which has to be installed (not in CI): `scripts/floppy_gw.py [--all]`

1. Files: what one writes the other reads, for disks of PCs, the Amiga and the Commodore 64, with made-up contents.
2. The made-up device (crates/floppy/examples/greaseweazle.rs): `gw` itself reads a disk from it, and writes one and verifies it, over a terminal that stands for the USB line.
"""
import array
import fcntl
import os
import pathlib
import pty
import random
import select
import socket
import subprocess
import sys
import tempfile
import threading
import tty

ROOT = pathlib.Path(__file__).resolve().parent.parent
EXAMPLES = ROOT / "target/release/examples"
TCGETS2 = 0x802C542A
# A line that is opened anew is what this speed is for the real device.
CLEAR = 10_000
DISKS = [("img", 368_640, "ibm.360", "5.25dd"), ("img", 737_280, "ibm.720", "3.5hd"), ("img", 1_228_800, "ibm.1200", "5.25hd"), ("img", 1_474_560, "ibm.1440", "3.5hd"), ("adf", 901_120, "amiga.amigados", "3.5hd"), ("d64", 174_848, "commodore.1541", "5.25dd")]


def run(*command):
    done = subprocess.run([str(c) for c in command], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    assert done.returncode == 0, f"{' '.join(map(str, command))}\n{done.stdout[-3000:]}"
    return done.stdout


def same(a, b, what):
    a, b = pathlib.Path(a).read_bytes(), pathlib.Path(b).read_bytes()
    # It reads 40 tracks of a 1541's disk if there are so many.
    b = b[:len(a)] if what.startswith("commodore") else b
    assert a == b, f"{what}: {len(a)} and {len(b)} bytes, {sum(x != y for x, y in zip(a, b))} differ"
    print(f"ok  {what}", flush=True)


def speed(fd):
    now = array.array("I", [0] * 11)
    fcntl.ioctl(fd, TCGETS2, now)
    return now[9]


def bridge(port, ready, stop):
    """A terminal for `gw`, and the line to the made-up device behind it."""
    master, slave = pty.openpty()
    tty.setraw(slave)
    ready.append(os.ttyname(slave))
    line, last = socket.create_connection(("127.0.0.1", port)), 0
    while not stop.is_set():
        if (now := speed(slave)) != last:
            last = now
            if now == CLEAR:
                line.close()
                line = socket.create_connection(("127.0.0.1", port))
        for some in select.select([master, line], [], [], 0.001)[0]:
            if some is line:
                if data := line.recv(65536):
                    while data:
                        data = data[os.write(master, data):]
            else:
                line.sendall(os.read(master, 65536))


def main():
    subprocess.run(["cargo", "build", "--quiet", "--release", "-p", "flyback-floppy", "--examples", "--target-dir", "target"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as folder:
        folder = pathlib.Path(folder)
        for ending, size, name, kind in DISKS:
            first = folder / f"first.{ending}"
            first.write_bytes(random.Random(size).randbytes(size))
            ours, theirs, back = folder / "ours.scp", folder / "theirs.scp", folder / f"back.{ending}"
            run(EXAMPLES / "image", first, ours)
            run("gw", "convert", "--format", name, ours, back)
            same(first, back, f"{name}: gw reads our .scp")
            run("gw", "convert", "--format", name, first, theirs)
            run(EXAMPLES / "image", theirs, back)
            same(first, back, f"{name}: we read its .scp")
        for ending, size, name, kind in [d for d in DISKS if d[3] == "3.5hd" or "--all" in sys.argv]:
            first, second, back = (folder / f"{n}.{ending}" for n in ("first", "second", "back"))
            first.write_bytes(random.Random(size).randbytes(size))
            second.write_bytes(random.Random(size + 1).randbytes(size))
            with subprocess.Popen([EXAMPLES / "greaseweazle", kind, first], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as device:
                ready, stop = [], threading.Event()
                thread = threading.Thread(target=bridge, args=(int(device.stdout.readline()), ready, stop), daemon=True)
                thread.start()
                while not ready:
                    pass
                at = ("--device", ready[0])
                run("gw", "read", *at, "--format", name, back)
                same(first, back, f"{name}: gw reads the made-up device")
                run("gw", "write", *at, "--format", name, second)
                run("gw", "read", *at, "--format", name, back)
                same(second, back, f"{name}: gw writes to it, and verifies")
                stop.set()
                thread.join()
                device.stdin.close()
    print("OK")


main()
