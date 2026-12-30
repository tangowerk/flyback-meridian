#!/usr/bin/env python3
"""Asks a receiver whose kernel has the feature film-test to draw scenes (crates/kernel/src/trial.rs):

  tools/scene/pi.py ADDRESS [--name NAME] [--kernel KERNEL --key KEY] [--picture FILE.ppm] QUESTION...

QUESTION: KIND,TRIANGLES,WIDTH,HEIGHT,SMOOTH,TIME,COUNT, for example land,20000,720,576,1,0,20. WIDTH 0: COUNT seconds on the screen. With --kernel it first
starts that kernel from RAM. With --name it goes on only if the receiver says that it is called so. With --picture the last picture is fetched.
"""
import argparse
import pathlib
import re
import socket
import struct
import subprocess
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
TOOL = ROOT / "target/release/beam-update"
PORT = 24198


def log(address):
    text = subprocess.run([TOOL, "log", address], capture_output=True, text=True).stdout
    return text.rsplit("luneo-beam 0.", 1)[-1]


def wait(address, good, what, seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if good(text := log(address)):
            return text
        time.sleep(0.5)
    sys.exit(f"{what}: not seen\n{log(address)[-3000:]}")


def fetch(address, size):
    """The last picture, in pieces; a lost one is asked for again."""
    out = bytearray(size)
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.settimeout(0.3)
        for at in range(0, size, 1024):
            for _ in range(20):
                s.sendto(b"LB-PIC" + struct.pack("<I", at), (address, PORT))
                try:
                    part = s.recv(2048)
                    break
                except TimeoutError:
                    pass
            else:
                sys.exit("no picture")
            out[at:at + len(part)] = part
    return bytes(out)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("address")
    p.add_argument("--name")
    p.add_argument("--kernel")
    p.add_argument("--key")
    p.add_argument("--picture")
    p.add_argument("questions", nargs="*")
    a = p.parse_args()
    if a.name and not re.search(rf"called {re.escape(a.name)}\b", subprocess.run([TOOL, "log", a.address], capture_output=True, text=True).stdout):
        sys.exit(f"this one isn't called {a.name}")
    if a.kernel:
        subprocess.run([TOOL, "run", "--key", a.key, a.address, "--kernel", a.kernel], check=True, stdout=subprocess.DEVNULL)
        time.sleep(3)
        wait(a.address, lambda t: "address " in t and "ready" in t, "start", 60)
        time.sleep(4)
    for n, question in enumerate(a.questions):
        line = "3d|" + question.replace(",", "|")
        # The same question twice must not find the first answer.
        mark = f"SCENE {line} = "
        before = log(a.address).count(mark)
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.sendto(b"LB-ASK " + line.encode(), (a.address, PORT))
        text = wait(a.address, lambda t: t.count(mark) > before, line, 40)
        lines = text.split("\n")
        last = max(i for i, l in enumerate(lines) if mark in l)
        first = next(i for i in range(last, -1, -1) if "meshes made" in lines[i] or i == 0)
        print(question, flush=True)
        for l in lines[max(first, last - 6):last + 1]:
            if "SCENE" in l or "graphics chip" in l:
                print("   ", l.replace("SCENE ", ""), flush=True)
    if a.picture and a.questions:
        width, height = map(int, a.questions[-1].split(",")[2:4])
        data = fetch(a.address, width * height * 4)
        rgb = bytearray(width * height * 3)
        for c in range(3):
            rgb[c::3] = data[2 - c::4]
        pathlib.Path(a.picture).write_bytes(b"P6 %d %d 255\n" % (width, height) + rgb)


if __name__ == "__main__":
    main()
