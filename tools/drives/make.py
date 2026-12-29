#!/usr/bin/env python3
"""Cuts the recordings of disk drives (crates/emu/src/drives/recorded.bin and recorded.rs) out of their originals:

    tools/drives/make.py DRIVE_SOUND_C FOLDER_WITH_WAV

DRIVE_SOUND_C: vice/src/drive/drive-sound.c of VICE (https://vice-emu.sourceforge.io), a 1541, by Kajtar Zsolt, GPL-2.0-or-later.
FOLDER_WITH_WAV: drive_click.wav, drive_snatch.wav, drive_startup.wav and drive_spin.wav of WinUAE (https://www.winuae.net, also in Amiberry,
https://github.com/BlitterStudio/amiberry), an Amiga's drive, by James Bagg and Toni Wilen, GPL.

Needs numpy and scipy. The same originals give the same files. What is where is said in recorded.rs, the sources again in SOURCES.md.
"""
import re
import sys
import wave
from pathlib import Path

import numpy as np
from scipy import signal

SOURCE, RATE = 44_100, 22_050
OUT = Path(__file__).resolve().parents[2] / "crates/emu/src/drives"

blob, lines = bytearray(), []


def pack(x):
    """8 bits with finer steps for what is soft (mu-law, G.711 without its inverted bits)."""
    v = np.minimum(np.round(np.abs(x) * 8031).astype(int), 8031) + 33
    exponent = np.floor(np.log2(v)).astype(int) - 5
    return ((x < 0) * 128 | exponent << 4 | v >> exponent + 1 & 15).astype(np.uint8).tobytes()


def clip(x):
    """Puts it into the file, as loud as can be, and says where it is and how loud it was."""
    peak = float(np.abs(x).max())
    start = len(blob)
    blob.extend(pack(x / peak))
    return f"Clip {{ from: {start}, len: {len(x)}, peak: {round(peak * 65535)} }}"


def write(name, kind, value, about):
    lines.append(f"/// {about}\npub static {name}: {kind} = {value};\n")


def half(x):
    return signal.resample_poly(x, 1, 2, window=("kaiser", 8.0))


def loop(x):
    """To the lower rate, as a ring: its end goes on with its beginning."""
    return signal.resample(x, round(len(x) / 2))


def fade_out(x, ms):
    n = int(ms * RATE / 1000)
    return np.concatenate([x[:-n], x[-n:] * np.cos(np.linspace(0, np.pi / 2, n)) ** 2])


# --- 1541 ---
text = Path(sys.argv[1]).read_text(errors="replace")
vice = {name: np.array([int(n) for n in re.findall(r"-?\d+", body)]) / 128 for name, body in re.findall(r"signed char (\w+)\[\] = \{([^}]*)\}", text)}
vice = {name: x - x.mean() for name, x in vice.items() if name != "nosound"}
# One turn of the disk. What goes before its beginning is the end of the start, so the ring closes there.
hum, up = vice["hum"].copy(), vice["spinup"]
n, w = 220, np.linspace(0, 1, 220)
hum[-n:] = hum[-n:] * (1 - w) + up[-n:] * w
write("C1541_RUN", "Clip", clip(loop(hum)), "1541: one turn of the running motor, a ring.")
# Before the relay-like tick there is only the noise of the room.
write("C1541_UP", "Clip", clip(half(up[int(0.045 * SOURCE):])), "1541: the motor starts. The ring follows without a seam.")
write("C1541_DOWN", "Clip", clip(fade_out(half(vice["spindown"]), 20)), "1541: it stops.")
# Two steps were recorded, on the outer and, softer, on the inner tracks. What is between them is a mixture, so that a seek changes little by little.
outer, inner = vice["stepping"][:681], vice["stepping2"] * 1.5
steps = [f"    {clip(fade_out(half(outer * (1 - w) + inner * w), 2))},\n" for w in (0, 0.33, 0.67, 1)]
write("C1541_STEPS", f"[Clip; {len(steps)}]", "[\n" + "".join(steps) + "]", "1541: a half step, from the outer to the inner tracks.")
write("C1541_BUMP", "Clip", clip(fade_out(half(vice["bump"]), 6)), "1541: the head against the stop, with all its rebounds.")


# --- Amiga ---
def piece(x):
    """As it is, at its own rate: blocks of 16 samples of 8 bits with a scale of 16 bits, in 128ths."""
    start = len(blob)
    for block in np.pad(x, (0, -len(x) % 16)).reshape(-1, 16):
        # The scale that comes closest, of those that reach the loudest.
        least = max(1, int(np.ceil(np.abs(block).max() * 128 / 127.49)))
        tries = np.unique(np.linspace(least, least * 1.12, 40).astype(int))
        packed = [np.clip(np.round(block * 128 / scale), -127, 127) for scale in tries]
        off = [np.sum((p * scale / 128 - block) ** 2) for p, scale in zip(packed, tries)]
        best = int(np.argmin(off))
        blob.extend(int(tries[best]).to_bytes(2, "little") + packed[best].astype(np.int8).tobytes())
    return f"Piece {{ from: {start}, len: {len(x)} }}"


def original(name):
    with wave.open(str(Path(sys.argv[2]) / f"drive_{name}.wav")) as file:
        assert file.getparams()[:3] == (1, 2, SOURCE), name
        return np.frombuffer(file.readframes(file.getnframes()), "<i2").astype(float)


click = original("click")
# WinUAE plays the first half of it, 0.1 s.
write("AMIGA_CLICK", "Piece", piece(click[:len(click) // 2]), "Amiga: a step.")
write("AMIGA_SNATCH", "Piece", piece(original("snatch")), "Amiga: the motor takes hold of a disk that is new.")
write("AMIGA_START", "Piece", piece(original("startup")), "Amiga: the motor starts.")
# With and without a disk they are the same recording there.
write("AMIGA_SPIN", "Piece", piece(original("spin")), "Amiga: one turn of the running motor, a ring.")

(OUT / "recorded.bin").write_bytes(blob)
head = "//! Where things are in recorded.bin. Made by tools/drives/make.py, not by hand; the sources are in SOURCES.md.\n\nuse super::kinds::{Clip, Piece};\n\n"
(OUT / "recorded.rs").write_text(head + "\n".join(lines))
print(len(blob), "bytes", file=sys.stderr)
