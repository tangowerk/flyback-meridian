#!/usr/bin/env python3
"""Compiles the shaders of the film (crates/scene/film/shaders) for the Pi's graphics chip: tools/scene/film/make.py [PROGRAM...]

As tools/scene/make.py, which see: Mesa draws a little for a chip that tools/shaders/shim.c pretends to be, and only the programs are kept, here together with how their
textures are read. Writes crates/scene/film/programs/NAME.bin (format: crates/scene/src/film/program.rs) and `sources`, by which a test sees whether they are up to date.
"""
import os
import pathlib
import struct
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import make as old  # noqa: E402

old.LENGTHS |= {34: 14, 36: 10, 38: 14, 43: 9, 106: 9}
FILM = HERE.parents[2] / "crates/scene/film"
MESH, THING = "3n.w/24", "sbu/16"
# Name: shaders (their parts), what comes before them, target, attributes of a corner and of an instance with the bytes from one to the next.
PROGRAMS = {
    "far": ("land.vert", "lit.glsl land.frag", "", "hdr", "s/8", "/0"),
    "far_fine": ("land.vert", "lit.glsl land.frag", "#define FINE\n", "hdr", "s/8", "/0"),
    "far_edge": ("land.vert", "lit.glsl land.frag", "#define EDGE\n", "hdr", "s/8", "/0"),
    "near": ("land.vert", "lit.glsl land.frag", "#define NEAR\n", "hdr", "s/8", "/0"),
    "near_fine": ("land.vert", "lit.glsl land.frag", "#define NEAR\n#define FINE\n", "hdr", "s/8", "/0"),
    "near_edge": ("land.vert", "lit.glsl land.frag", "#define NEAR\n#define EDGE\n", "hdr", "s/8", "/0"),
    "dusk": ("land.vert", "lit.glsl land.frag", "#define NIGHTFALL\n", "hdr", "s/8", "/0"),
    "dusk_fine": ("land.vert", "lit.glsl land.frag", "#define NIGHTFALL\n#define FINE\n", "hdr", "s/8", "/0"),
    "dusk_edge": ("land.vert", "lit.glsl land.frag", "#define NIGHTFALL\n#define EDGE\n", "hdr", "s/8", "/0"),
    "ship": ("ship.vert", "lit.glsl ship.frag", "", "hdr", "3nnw/24", "/0"),
    "building": ("put.glsl thing.vert", "lit.glsl building.frag", "", "hdr", "3n.w/24", THING),
    "plant": ("put.glsl thing.vert", "lit.glsl plant.frag", "", "hdr", "3n.w/24", THING),
    "leaves": ("put.glsl thing.vert", "lit.glsl plant.frag", "#define LEAVES\n", "leaves", "3n.w/24", THING),
    "water": ("water.vert", "lit.glsl water.frag", "", "hdr", "2/8", "/0"),
    "sky": ("full.vert", "sky.frag", "", "hdr", "/0", "/0"),
    "planet": ("full.vert", "planet.frag", "", "hdr", "/0", "/0"),
    "lamp": ("lamp.vert", "lamp.frag", "", "hdr", "2/8", "su/12"),
    "star": ("star.vert", "lamp.frag", "", "hdr", "2/8", "Su/12"),
    "puff": ("puff.vert", "puff.frag", "", "half", "2/8", "4uu/24"),
    "cast": ("cast.vert", "none.frag", "", "map", "3/24", "/0"),
    "still": ("put.glsl still.vert", "none.frag", "", "map", MESH, THING),
    "down": ("full.vert", "down.frag", "", "small", "/0", "/0"),
    "up": ("full.vert", "up.frag", "", "small", "/0", "/0"),
    "streak": ("full.vert", "streak.frag", "", "small", "/0", "/0"),
    "last": ("full.vert", "last.frag", "", "page", "/0", "/0"),
    "veiled": ("full.vert", "last.frag", "#define VEILED\n", "page", "/0", "/0"),
    "letter": ("letter.vert", "letter.frag", "", "page", "2/8", "444/48"),
}
FIRST, SECOND, STEP = 1001.5, 5003.75, 7.25


def text(parts, before):
    common = (FILM / "shaders/common.glsl").read_text().split("\n", 1)
    return common[0] + "\n" + before + common[1] + "".join((FILM / "shaders" / p).read_text() for p in parts.split())


def record(tmp, name, first):
    vert, frag, before, target, vertex, instance = PROGRAMS[name]
    (tmp / "v").write_text(text(vert, before)), (tmp / "f").write_text(text(frag, before))
    with tempfile.TemporaryDirectory(dir=tmp) as out:
        env = os.environ | {"RECORD": out, "FRESH": "1", "LD_PRELOAD": str(tmp / "shim.so"), "MESA_LOADER_DRIVER_OVERRIDE": "v3d", "MESA_SHADER_CACHE_DISABLE": "true"}
        run = subprocess.run([tmp / "draw", tmp / "v", tmp / "f", target, vertex, instance, str(first), str(STEP)], env=env, capture_output=True, text=True)
        if run.returncode:
            sys.exit(f"{name}: {run.stderr}")
        jobs = sorted(pathlib.Path(out).iterdir())
        assert len(jobs) == 1, f"{name}: {len(jobs)} jobs"
        data = jobs[0].read_bytes()
    registers, count, at, buffers = struct.unpack_from("<10I", data), struct.unpack_from("<I", data, 40)[0], 44, {}
    for _ in range(count):
        address, size, used = struct.unpack_from("<3I", data, at)
        buffers[address] = (data[at + 12:at + 12 + used] + bytes(min(size - used, 65536)))
        at += 12 + used
    lines = [line.split() for line in run.stdout.splitlines()]
    return [(l[1], int(l[3])) for l in lines if l[0] == "number"], {int(l[2]): l[1] for l in lines if l[0] == "texture"}, registers, buffers


def inside(buffers, address):
    start = max((a for a in buffers if a <= address), default=None)
    return start is not None and address - start < len(buffers[start])


def make(tmp, name):
    numbers, textures, registers, buffers = record(tmp, name, FIRST)
    flat, cache, head, _, parts = old.programs(name, registers, buffers)
    _, _, registers2, buffers2 = record(tmp, name, SECOND)
    flat2, cache2, head2, _, parts2 = old.programs(name, registers2, buffers2)
    assert (flat, cache, head) == (flat2, cache2, head2), name
    # The records of the attributes once more: those of the instance lie in another buffer.
    at, end, state = registers[0], registers[1], 0
    while at < end:
        code = old.look(buffers, at, 1)[0]
        if code == 64:
            state = struct.unpack("<I", old.look(buffers, at + 1, 4))[0]
        at += old.LENGTHS[code]
    corner = sum(c != "." for c in PROGRAMS[name][4].split("/")[0]) if int(PROGRAMS[name][4].split("/")[1]) else 0
    records, bases = b"", [None, None]
    for i in range(state & 31):
        address, how, stride, last = struct.unpack("<4I", old.look(buffers, (state & ~31) + 36 + 16 * i, 16))
        if stride == 0 and not int(PROGRAMS[name][4].split("/")[1]):
            # Mesa gives a program without attributes one of zeros.
            records += struct.pack("<4I", 2 << 28, how, 0, last)
            continue
        part = int(how >> 16 > 0)
        start = max(a for a in buffers if a <= address)
        records += struct.pack("<4I", address - start | part << 28, how, stride, 0xFFFFFF)
    count = sum(n for _, n in numbers)
    units, samplers, patches, words = [], [], [], []
    value = lambda w: struct.unpack("<f", struct.pack("<I", w))[0]
    for shader, ((_, a), (_, b)) in enumerate(zip(parts, parts2)):
        a, b = (list(struct.unpack(f"<{len(x) // 4}I", x)) for x in (a, b))
        if shader == 2:
            while a and a[-1] == 0:
                a.pop(), b.pop()
        for i, (x, y) in enumerate(zip(a, b)):
            n = (value(x) - FIRST) / STEP
            if 0 <= n < count and n == int(n):  # no number at all: neither
                assert value(y) == SECOND + n * STEP, f"{name}: number {i} of shader {shader}"
                patches.append((shader, i, int(n)))
                a[i] = 0
                continue
            assert x == y, f"{name}: uniform {i} of shader {shader} is made of others: {value(x)} {value(y)}"
            if value(x) in old.SCREEN:
                patches.append((shader, i, count + old.SCREEN.index(value(x))))
                a[i] = 0
            elif shader == 0 and textures and inside(buffers, x) and x > 0x2000_0000:
                state_ = old.look(buffers, x & ~15, 24)
                width = int.from_bytes(state_, "little") >> 58 & 0x3FFF
                if any(state_[8:16]) and width % 16 == 0 and width // 16 - 1 in textures:
                    units.append(width // 16 - 1), samplers.append(None)
                    patches.append((shader, i, 1000 + 2 * (len(units) - 1)))
                    a[i] = x & 15
                else:
                    assert units and samplers[-1] is None, f"{name}: {x:#x}"
                    samplers[-1] = old.look(buffers, x & ~7, 8)
                    patches.append((shader, i, 1000 + 2 * (len(units) - 1) + 1))
                    a[i] = x & 7
        words.append(a)
    assert None not in samplers, name
    names = " ".join(f"{n}:{c}" for n, c in numbers).encode()
    names += bytes(-len(names) % 4)
    codes = [code + bytes(-len(code) % 8) for code, _ in parts]
    out = struct.pack("<13I", flat, cache, len(records) // 16, count, len(names), len(units), len(patches), *map(len, codes), *map(len, words))
    out += head + records + names + b"".join(struct.pack("<I", u) + s for u, s in zip(units, samplers)) + b"".join(struct.pack("<3I", *p) for p in patches)
    out += b"".join(codes) + b"".join(struct.pack(f"<{len(w)}I", *w) for w in words)
    (FILM / f"programs/{name}.bin").write_bytes(out)
    return f"{name}: {len(out)} bytes, {[len(c) // 8 for c in codes]} instructions, {count} numbers, reads {[textures[u] for u in units]}, attributes {len(records) // 16}"


def main():
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        flags = subprocess.run(["pkg-config", "--cflags", "--libs", "libdrm", "gbm", "egl", "glesv2"], check=True, capture_output=True, text=True).stdout.split()
        subprocess.run(["cc", "-O1", "-w", "-shared", "-fPIC", HERE.parents[1] / "shaders/shim.c", "-o", tmp / "shim.so", *flags, "-ldl"], check=True)
        subprocess.run(["cc", "-O1", HERE / "draw.c", "-o", tmp / "draw", *flags], check=True)
        for name in sys.argv[1:] or PROGRAMS:
            print(make(tmp, name), flush=True)
    hash_ = 0xCBF29CE484222325
    for f in [*sorted((FILM / "shaders").iterdir()), HERE / "textures.h"]:
        for b in f.read_bytes():
            hash_ = (hash_ ^ b) * 0x100000001B3 % 2**64
    # Only with all of them: their numbers of the textures change together.
    if len(sys.argv) == 1:
        (FILM / "programs/sources").write_text(f"{hash_:#x}\n")


if __name__ == "__main__":
    main()
