#!/usr/bin/env python3
"""Other tones for the painted land, as a copy: tools/scene/film/tones.py LAND OUT ASTCENC

Writes baked, fine and fine_night.tex and things.bin into OUT, from those in the folder LAND. Meadows and woods in large patches from olive to straw instead of one green; houses each of a tone of
its own, a little darker and with less colour; and by night the lamps of the pad don't light the ground as far as the edge of the cliff, whose rim of grass knows nothing of them.
"""
import math
import pathlib
import random
import struct
import subprocess
import sys

import numpy as np
from PIL import Image
from scipy import ndimage

Image.MAX_IMAGE_PIXELS = None
WORLD, SIDE = 16384.0, 4096
LAND, OUT, ASTCENC = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), sys.argv[3]
FINE, PAD = (-1024, -1280, 4096), (1925, 1201)
FLAT = 56.5  # metres: higher than that is the plateau with the pad


def smooth(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def read(name):
    """The largest level."""
    data = (LAND / f"{name}.tex").read_bytes()
    side, block, _, _ = struct.unpack_from("<4I", data)
    length = struct.unpack_from("<I", data, 16)[0]
    (OUT / f"{name}.astc").write_bytes(bytes([0x13, 0xAB, 0xA1, 0x5C, block, block, 1]) + side.to_bytes(3, "little") * 2 + b"\1\0\0" + data[20:20 + length])
    subprocess.run([ASTCENC, "-ds", OUT / f"{name}.astc", OUT / f"{name}.png", "-silent"], check=True)
    picture = np.asarray(Image.open(OUT / f"{name}.png").convert("RGB")).astype(np.float32)
    (OUT / f"{name}.astc").unlink(), (OUT / f"{name}.png").unlink()
    return picture


def write(name, picture, block):
    """All levels, as tools/scene/README.md has it."""
    levels, side = [], picture.shape[0]
    while True:
        Image.fromarray(picture.round().clip(0, 255).astype(np.uint8)).save(OUT / f"{name}.l.png", compress_level=1)
        subprocess.run([ASTCENC, "-cs", OUT / f"{name}.l.png", OUT / f"{name}.l.astc", f"{block}x{block}", "-medium", "-silent", "-j", "4"], check=True)
        levels.append((OUT / f"{name}.l.astc").read_bytes()[16:])
        if picture.shape[0] == 1:
            break
        half = picture.shape[0] // 2
        picture = ((picture / 255) ** 2.2).reshape(half, 2, half, 2, -1).mean((1, 3)) ** (1 / 2.2) * 255
    (OUT / f"{name}.l.png").unlink(), (OUT / f"{name}.l.astc").unlink()
    (OUT / f"{name}.tex").write_bytes(struct.pack("<4I", side, block, len(levels), 1) + b"".join(struct.pack("<I", len(l)) + l for l in levels))
    print("wrote", name, flush=True)


def patches(corner_x, corner_z, side, seed, cell):
    """Smooth noise, `cell` metres large, the same for a place in both pictures."""
    n = int(WORLD / cell) + 8
    grid = ndimage.gaussian_filter(np.random.default_rng(seed).standard_normal((n, n)), 1.0)
    grid = (grid - grid.mean()) / grid.std()
    along = (np.arange(SIDE) + 0.5) / SIDE * side
    z, x = np.meshgrid((corner_z + WORLD / 2 + along) / cell + 2, (corner_x + WORLD / 2 + along) / cell + 2, indexing="ij")
    return ndimage.map_coordinates(grid, [z, x], order=3).astype(np.float32)


def greens(picture, corner_x, corner_z, side):
    c = (picture / 255).astype(np.float32) ** 2.2
    light = c @ np.array([0.2126, 0.7152, 0.0722], np.float32)
    green = np.maximum(c[..., 1], 1e-4)
    # Water has much blue as well: it stays.
    how = smooth(0.03, 0.42, (c[..., 1] - np.maximum(c[..., 0], c[..., 2])) / green) * (1 - smooth(0.45, 0.7, c[..., 2] / green))
    n = patches(corner_x, corner_z, side, 1, 420) * 0.6 + patches(corner_x, corner_z, side, 2, 130) * 0.45 + patches(corner_x, corner_z, side, 3, 37) * 0.25
    dry = smooth(-1.1, 1.3, n)[..., None]
    tone = np.array([0.66, 1.12, 0.30], np.float32) * (1 - dry) + np.array([1.22, 1.03, 0.30], np.float32) * dry
    new = light[..., None] * tone * (0.86 + 0.22 * np.clip(n * 0.6, -1, 1))[..., None]
    k = (how * 0.86)[..., None]
    return np.clip(c * (1 - k) + new * k, 0, 1) ** (1 / 2.2) * 255


def rim(picture):
    heights = np.fromfile(LAND / "land.raw", np.float32).reshape(2048, 2048)
    z, x = np.meshgrid(*((np.arange(SIDE) + 0.5 + corner + WORLD / 2) / 8 - 0.5 for corner in (FINE[1], FINE[0])), indexing="ij")
    high = ndimage.map_coordinates(heights, [z, x], order=1)
    px, pz = PAD[0] - FINE[0], PAD[1] - FINE[1]
    near = smooth(330, 200, np.hypot(np.arange(SIDE)[None] - px, np.arange(SIDE)[:, None] - pz))
    light = 1 - (1 - (0.13 + 0.87 * smooth(6, 60, ndimage.distance_transform_edt(high > FLAT)))) * near * (high > 40)
    return ((picture / 255) ** 2.2 * light[..., None]) ** (1 / 2.2) * 255


def houses(data):
    """Models 2 to 10 without 8, the lighthouse: not the towers, not the port."""
    data, r = bytearray(data), random.Random(4)
    groups = struct.unpack_from("<I", data)[0]
    for i in range(groups):
        model, _, _, _, first, count = struct.unpack_from("<HHffII", data, 4 + i * 20)
        if not 2 <= model <= 10 or model == 8:
            continue
        for k in range(count):
            at = 4 + groups * 20 + (first + k) * 16
            x, _, z = (v / 4 for v in struct.unpack_from("<3h", data, at))
            area = math.sin(x * 0.011 + 1) * math.sin(z * 0.013 + 2) + 0.6 * math.sin(x * 0.027 - z * 0.021)
            much = min(1.02, max(0.50, 0.76 + 0.10 * area + r.gauss(0, 0.12)))
            tint = data[at + 12:at + 15]
            grey = sum(tint) / 3
            for c in range(3):
                data[at + 12 + c] = max(1, min(255, round((grey + (tint[c] - grey) * 0.72) * much)))
    return bytes(data)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "things.bin").write_bytes(houses((LAND / "things.bin").read_bytes()))
    write("fine", greens(read("fine"), *FINE), 6)
    write("baked", greens(read("baked"), -WORLD / 2, -WORLD / 2, WORLD), 6)
    write("fine_night", rim(read("fine_night")), 8)


if __name__ == "__main__":
    main()
