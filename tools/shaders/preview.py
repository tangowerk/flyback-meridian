#!/usr/bin/env python3
"""Draws the demo picture with every effect on this computer's graphics: tools/shaders/preview.py DIR [EFFECT [CONTROLS...]]

The controls are percent, in the order of Control::ALL in crates/gpu/src/effect.rs. Writes EFFECT-HEIGHT.ppm.
"""
import pathlib
import subprocess
import sys
import tempfile

import make


def main():
    out = pathlib.Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    chosen, controls = sys.argv[2:3] or make.EFFECTS, sys.argv[3:]
    root = make.GPU.parent.parent
    subprocess.run(["cargo", "build", "-q", "--release", "-p", "luneo-beam-gpu", "--example", "texture"], check=True, cwd=root)
    texture = root / "target/release/examples/texture"
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        make.build(tmp)
        subprocess.run([texture, tmp / "demo"], check=True)
        for effect in chosen:
            for w, h in make.SCREENS:
                values = subprocess.run([texture, "values", effect.capitalize(), str(w), str(h), *controls], check=True, capture_output=True, text=True).stdout.split()
                subprocess.run([tmp / "record", str(w), str(h), tmp / "demo", make.GPU / f"shaders/{effect}.frag", tmp / "out", *values], check=True)
                pixels = (tmp / "out").read_bytes()
                rgb = bytearray(w * h * 3)
                for c in range(3):
                    rgb[c::3] = pixels[c::4]
                (out / f"{effect}-{h}.ppm").write_bytes(b"P6 %d %d 255\n" % (w, h) + rgb)


if __name__ == "__main__":
    main()
