#!/usr/bin/env python3
"""Compares crates/m68040 with QEMU: the same made-up cases run in both, then registers, flags, memory and stack frames must be the same.

Needs qemu-system-m68k. `m68040-qemu.py [KIND...] [--images N] [--first N]`; without a kind all of them."""

import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FOLDER = ROOT / "target" / "m68040"
RECORDED = ROOT / "crates" / "m68040" / "tests" / "recorded"
KINDS = ["any", "supervisor", "many", "float", "floatrest", "mmu"]
DONE, MAGIC = 0x610, "0x600df00d"
RAM = 0x900000


def qemu(image, dump):
    """Loads the image, lets it run to its end and writes down its memory."""
    with open(image, "rb") as f:
        start = int.from_bytes(f.read(8)[4:], "big")
    machine = subprocess.Popen(
        ["qemu-system-m68k", "-M", "none", "-cpu", "m68040", "-m", "16M", "-display", "none", "-nodefaults", "-monitor", "stdio",
         "-device", f"loader,file={image},addr=0,force-raw=on", "-device", f"loader,addr={start:#x},cpu-num=0"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=0)

    def ask(line):
        machine.stdin.write(line + "\ninfo version\n")
        text = ""
        while "\n" not in text or not text.rstrip().rsplit("\n", 1)[-1][:1].isdigit():
            got = machine.stdout.readline()
            if not got:
                raise SystemExit("QEMU is gone:\n" + text)
            text += got
        return text

    try:
        end = time.time() + 60
        while MAGIC not in ask(f"xp /1wx {DONE:#x}"):
            if time.time() > end:
                raise SystemExit("QEMU doesn't come to an end: " + ask("info registers") + ask("xp /4wx 0x600"))
            time.sleep(0.02)
        ask(f'pmemsave 0 {RAM:#x} "{dump}"')
        machine.stdin.write("quit\n")
        machine.wait(10)
    finally:
        machine.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kinds", nargs="*")
    parser.add_argument("--images", type=int, default=1)
    parser.add_argument("--first", type=int, default=0)
    parser.add_argument("--record", action="store_true", help="write what tests/recorded.rs compares with, instead of what is there")
    args = parser.parse_args()
    FOLDER.mkdir(parents=True, exist_ok=True)
    subprocess.run(["cargo", "build", "-q", "--release", "-p", "luneo-beam-m68040", "--example", "cases"], cwd=ROOT, check=True)
    tool = ROOT / "target" / "release" / "examples" / "cases"
    bad = False
    for kind in args.kinds or KINDS:
        first = args.first
        recorded = RECORDED / f"{kind}.bin"
        if args.record:
            RECORDED.mkdir(exist_ok=True)
            recorded.unlink(missing_ok=True)
        for _ in range(args.images):
            image, dump = FOLDER / f"{kind}-{os.getpid()}.img", FOLDER / f"{kind}-{os.getpid()}.out"
            text = subprocess.run([tool, "make", kind, str(first), image], check=True, capture_output=True, text=True).stdout
            qemu(image, dump)
            result = subprocess.run([tool, "check", kind, str(first), dump] + [recorded] * args.record, capture_output=True, text=True)
            print(kind, first, result.stdout + result.stderr, flush=True)
            bad |= result.returncode != 0 or "\n0 of" not in result.stdout
            first = int(text.split("next ")[1])
            image.unlink()
            dump.unlink()
    sys.exit(bad)


main()
