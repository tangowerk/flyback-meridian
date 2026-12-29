#!/usr/bin/env python3
"""Cuts the recordings of disk drives (crates/emu/src/drives/recorded.bin and recorded.rs) out of their originals:

    tools/drives/make.py DRIVE_SOUND_C FOLDER_WITH_OGG

DRIVE_SOUND_C: vice/src/drive/drive-sound.c of VICE (https://vice-emu.sourceforge.io), a 1541, by Kajtar Zsolt, GPL-2.0-or-later.
FOLDER_WITH_OGG: "Amiga 600 floppy drive sounds" by asie, CC0, unpacked (https://opengameart.org/content/amiga-600-floppy-drive-sounds).

Needs numpy, scipy and ffmpeg. The same originals give the same files. What is where is said in recorded.rs, the sources again in SOURCES.md.
"""
import re
import subprocess
import sys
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


def blend(a, b, n):
    """a, then b, over n samples, for sounds that have nothing to do with each other."""
    w = np.linspace(0, np.pi / 2, n)
    return np.concatenate([a[:-n], a[-n:] * np.cos(w) + b[:n] * np.sin(w), b[n:]])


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
steps = [f"    Seek {{ clip: {clip(fade_out(half(outer * (1 - w) + inner * w), 2))}, step: 0, steps: 1, end: Clip::NONE }},\n" for w in (0, 0.33, 0.67, 1)]
write("C1541_STEPS", f"[Seek; {len(steps)}]", "[\n" + "".join(steps) + "]", "1541: a half step, from the outer to the inner tracks.")
write("C1541_BUMP", "Clip", clip(fade_out(half(vice["bump"]), 6)), "1541: the head against the stop, with all its rebounds.")


# --- Amiga ---
def ogg(name):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", str(Path(sys.argv[2]) / f"floppy_{name}.ogg"), "-ac", "1", "-ar", str(SOURCE), "-f", "f32le", "-"], check=True, capture_output=True).stdout
    return signal.sosfiltfilt(signal.butter(2, 60, "high", fs=SOURCE, output="sos"), np.frombuffer(raw, "<f4").astype(float))


def level(x, ms):
    n = int(ms * SOURCE / 1000)
    return np.sqrt(np.maximum(signal.fftconvolve(x * x, np.ones(n) / n, "same"), 0))


def seek(name, begin, end):
    """One seek between two times: where its steps are, 4.2 ms apart as the system makes them, and how it dies away after the last one."""
    x = ogg(name)
    a, b = int(begin * SOURCE), int(end * SOURCE)
    e = level(x, 1)
    loud = np.median(e[a:b][e[a:b] > 0.02])
    first = a + int(np.argmax(e[a:b] > 0.08 * loud))
    last = a + int(np.flatnonzero(e[a:b] > 0.6 * loud)[-1])
    # The time from step to step: the strikes repeat themselves.
    burst = signal.sosfiltfilt(signal.butter(4, 2000, "high", fs=SOURCE, output="sos"), x[first:last])
    strikes = signal.sosfiltfilt(signal.butter(2, 1200, fs=SOURCE, output="sos"), np.abs(burst))
    strikes -= strikes.mean()
    alike = signal.fftconvolve(strikes, strikes[::-1])[len(strikes) - 1:]
    lags = np.linspace(0.0040, 0.0044, 81) * SOURCE
    fits = [sum(np.interp(k * lag, np.arange(len(alike)), alike) for k in range(1, 7)) for lag in lags]
    step = lags[int(np.argmax(fits))]
    # Cut just before the strikes, from the one before the first that is heard to the last loud one, which begins the end.
    turns = np.array([np.mean(np.interp(np.arange(at, len(strikes) - 1, step), np.arange(len(strikes)), strikes)) for at in range(int(step))])
    strike = first + int(np.argmax(turns)) - int(0.0008 * SOURCE)
    begin = strike + int(np.ceil((first - strike) / step)) * step
    begin += step if begin - first < 0.6 * step else 0
    begin = begin - step
    steps = int((last - 0.001 * SOURCE - begin) // step)
    cut = round(begin + steps * step)
    first = round(begin)
    # A little more than the last step has, for whoever comes late, and the end from the same moment on.
    whole = clip(half(x[first:cut + 88]))
    tail = clip(fade_out(half(x[cut:cut + int(0.1 * SOURCE)]), 40))
    print(f"{name}: {steps} steps of {step / SOURCE * 1000:.2f} ms", file=sys.stderr)
    return f"Seek {{ clip: {whole}, step: {round(step / 2 * 256)}, steps: {steps}, end: {tail} }}"


seeks = [seek("access1", 0.06, 0.3), seek("access2", 0.72, 0.95), seek("access3", 0.34, 0.65), seek("access6", 0.075, 0.33)]
write("AMIGA_STEPS", f"[Seek; {len(seeks)}]", "[\n    " + ",\n    ".join(seeks) + ",\n]", "Amiga: whole seeks, one step after the other.")
# Between two accesses only the motor is heard. Two of the longest, one after the other, some two turns of the disk; the hiss of the room above it is
# mostly taken off.
parts = [ogg("access6")[int(0.905 * SOURCE):int(1.15 * SOURCE)], ogg("access2")[int(0.51 * SOURCE):int(0.73 * SOURCE)]]
parts = [p * parts[0].std() / p.std() for p in parts]
n = int(0.03 * SOURCE)
motor = blend(blend(parts[0], parts[1], n), parts[0][:2 * n], n)
# The end is the beginning again, a little later: turned so that the ring closes in the blend.
motor = motor[n:-n]
ring = signal.sosfilt(signal.butter(2, 3500, fs=SOURCE, output="sos"), np.tile(motor, 2))[len(motor):]
write("AMIGA_RUN", "Clip", clip(loop(ring)), "Amiga: the running motor, a ring.")
write("AMIGA_IN", "Clip", clip(fade_out(half(ogg("insert")[int(0.130 * SOURCE):int(0.32 * SOURCE)]), 60)), "Amiga: a disk goes in.")
write("AMIGA_OUT", "Clip", clip(fade_out(half(ogg("eject")[int(0.19 * SOURCE):int(0.36 * SOURCE)]), 50)), "Amiga: a disk comes out.")

(OUT / "recorded.bin").write_bytes(blob)
head = "//! Where things are in recorded.bin. Made by tools/drives/make.py, not by hand; the sources are in SOURCES.md.\n\nuse super::kinds::{Clip, Seek};\n\n"
(OUT / "recorded.rs").write_text(head + "\n".join(lines))
print(len(blob), "bytes", file=sys.stderr)
