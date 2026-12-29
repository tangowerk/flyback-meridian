#!/usr/bin/env python3
"""Plays the steps of an Amiga's drives as WinUAE would, with its own recordings, and compares crates/emu/src/drives/click.rs with it:

    cargo run --release -p luneo-beam-emu-check --example drives DIR ROMS_AND_DISKS
    tools/drives/reference.py FOLDER_WITH_WAV DIR/NAME.steps OUT.wav DIR/NAME-loud.wav

With RATE=44100 for the example nothing lies between two samples, and what is left is only what packing the recordings has cost.

What it does follows driveclick.cpp of WinUAE by James Bagg and Toni Wilen (GPL) line by line, at 44,100 Hz, where WinUAE plays each sample as it is.
Its volume and the sound of the machine are left out: all the drives have is multiplied with the same number there. Needs numpy and scipy.
"""
import sys
import wave
from pathlib import Path

import numpy as np
from scipy import signal

RATE = 44_100
# disk.cpp: DSKREADY_DOWN_TIME * 312 + (0 to 511) lines, of 313 in a picture.
ROLLS = (24 * 312 + 256) / (313 * 50)


def read(path):
    with wave.open(str(path)) as file:
        x = np.frombuffer(file.readframes(file.getnframes()), "<i2").astype(float)
        return x.reshape(-1, file.getnchannels())


class Drive:
    def __init__(self, sounds):
        self.click, self.snatch, self.start, self.spin = sounds
        self.click_len = len(self.click) // 2
        self.click_pos, self.snatch_pos = self.click_len, len(self.snatch)
        self.start_pos = self.spin_pos = 0
        self.starting = self.spinning = self.spun = False
        self.disk, self.off_at = None, -1e9

    def motor(self, on, now):
        if not on:
            if self.spinning:
                self.off_at = now
            self.starting = self.spinning = False
        elif not self.spinning:
            self.starting = self.spinning = True
            if self.disk >= 0 and not self.spun and self.snatch_pos >= len(self.snatch):
                self.snatch_pos = 0
            if now - self.off_at >= ROLLS * RATE:
                self.start_pos = 0
            self.spin_pos = 0

    def sample(self):
        """getsample() for one drive: what it says, and whether it says anything."""
        value, parts = 0, 0
        if self.spinning or self.starting:
            parts += 1
            if self.starting and self.spun:
                if self.start_pos < len(self.start):
                    value = self.start[self.start_pos]
                    self.start_pos += 1
                else:
                    self.starting = False
            elif self.starting:
                if self.snatch_pos < len(self.snatch):
                    value = self.snatch[self.snatch_pos]
                    self.snatch_pos += 1
                else:
                    self.starting, self.start_pos, self.spun = False, len(self.start), True
            if not self.starting:
                if self.spin_pos >= len(self.spin):
                    self.spin_pos -= len(self.spin)
                value = self.spin[self.spin_pos]
                self.spin_pos += 1
        if self.click_pos < self.click_len:
            value += self.click[self.click_pos]
            self.click_pos += 1
            parts += 1
        return (value / parts, True) if parts else (0, False)


def main():
    ours = read(sys.argv[4])[:, 0]
    with wave.open(sys.argv[4]) as file:
        OUT_RATE = file.getframerate()
    folder = Path(sys.argv[1])
    sounds = [read(folder / f"drive_{name}.wav")[:, 0].tolist() for name in ("click", "snatch", "startup", "spin")]
    pictures = {}
    for line in Path(sys.argv[2]).read_text().splitlines():
        picture, samples, ticks, place, motor, disk, head, *steps = map(int, line.split())
        pictures.setdefault(picture, []).append((samples, ticks, place, motor, disk, head, steps))
    # What happens at which sample.
    drives, events, begin = {}, {}, 0
    for told in (pictures[i] for i in sorted(pictures)):
        for samples, ticks, place, motor, disk, head, steps in told:
            first = place not in drives
            drives.setdefault(place, Drive(sounds))
            at = round(begin * RATE / OUT_RATE)
            events.setdefault(at, []).append((place, "disk", disk))
            events[at].append((place, "motor", motor))
            for step in [] if first else steps:
                out = begin + min(step * samples // ticks, samples - 1)
                events.setdefault(round(out * RATE / OUT_RATE), []).append((place, "step", 0))
        begin += samples
    sound = np.zeros(begin * RATE // OUT_RATE)
    for now in range(len(sound)):
        for place, what, value in events.get(now, ()):
            drive = drives[place]
            if what == "step":
                drive.click_pos = 0
            elif what == "motor":
                drive.motor(value, now)
            elif value != drive.disk:
                # disk.cpp: whatever goes in, the one before is thrown out.
                drive.disk, drive.spun = value, False
        heard = [value for value, is_heard in (drive.sample() for drive in drives.values()) if is_heard]
        sound[now] = sum(heard) / len(heard) if heard else 0
    reference = signal.resample_poly(sound, OUT_RATE, RATE, window=("kaiser", 10.0))
    with wave.open(sys.argv[3], "wb") as file:
        file.setparams((2, 2, OUT_RATE, 0, "NONE", ""))
        file.writeframes(np.repeat(np.clip(np.round(reference), -32768, 32767).astype("<i2"), 2).tobytes())
    n = min(len(ours), len(reference))
    ours, reference = ours[:n], np.clip(reference[:n], -32768, 32767)
    freqs, a = signal.welch(reference, OUT_RATE, nperseg=4096)
    _, b = signal.welch(ours, OUT_RATE, nperseg=4096)
    edges = [20, 60, 125, 250, 500, 1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 9000, 10000, 12000, 14000, 16000, 20000]
    print("Hz, dB louder than the reference:")
    print("  ".join(f"{low}: {10 * np.log10(b[(freqs >= low) & (freqs < high)].sum() / a[(freqs >= low) & (freqs < high)].sum()):+.2f}" for low, high in zip(edges, edges[1:])))
    apart = signal.correlate(ours, reference, "full", "fft")
    print("shifted by", int(np.argmax(apart)) - (n - 1), "samples in all")
    # Each step for itself.
    shifts = []
    for at in (round(t * OUT_RATE / RATE) for t, what in events.items() if any(w[1] == "step" for w in what)):
        part, wide = reference[at:at + 190], ours[max(at - 8, 0):at + 198]
        if at >= 8 and len(wide) == 206:
            shifts.append(int(np.argmax(signal.correlate(wide, part, "valid"))) - 8)
    print(len(shifts), "steps, shifted by samples:", {s: shifts.count(s) for s in sorted(set(shifts))})
    print(f"the difference is {10 * np.log10(np.mean((ours - reference) ** 2) / np.mean(reference ** 2)):.1f} dB of the reference; loudest: {np.abs(ours).max():.0f} and {np.abs(reference).max():.0f}")


main()
