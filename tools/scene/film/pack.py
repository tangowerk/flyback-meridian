#!/usr/bin/env python3
"""Puts the textures of the film into one file, as they have to lie in the Pi's memory: tools/scene/film/pack.py OUT NAME=FILE...

NAME as in textures.h, or `heights` (land.raw) `ship` (corners, indices, corners * 24 bytes, indices * 4), `scene` (of script.py) `music` (MP3, 48000 Hz) or `land` (the folder with near.json,
places.json and light.json: 1 / metres of the four near materials, corner and side of the finer picture, then the six directions and colours of the light, 25 f32). Mesa lays them out, for the chip that tools/shaders/shim.c pretends to be. The file, little endian: "LBFILM01", count, 0; for each texture 48 bytes: its number in
textures.h (heights 100, ship 101, scene 102, music 103, land 104, models 105, things 106, lamps 107, lines of words.py 108), where its bytes begin in the file (a multiple of 4096), how many, how far into them its largest level is, the state for the chip (24 bytes) without its address,
8 of nothing; then the bytes. Heights: i16, 1/8 m. The ship: a count of parts, for each part corners and indices, then for each its corners and its 16 bit indices, both
filled up to a multiple of 64. crates/scene/src/film/data.rs reads it and believes none of it.
"""
import array
import json
import os
import pathlib
import re
import struct
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import make as old  # noqa: E402

PAGE = 4096
NAMES = re.findall(r'\{"(\w+)"', (HERE / "textures.h").read_text())


def pack(tmp, name, file):
    with tempfile.TemporaryDirectory(dir=tmp) as out:
        env = os.environ | {"RECORD": out, "FRESH": "1", "LD_PRELOAD": str(tmp / "shim.so"), "MESA_LOADER_DRIVER_OVERRIDE": "v3d", "MESA_SHADER_CACHE_DISABLE": "true"}
        run = subprocess.run([tmp / "pack", name, file], env=env, capture_output=True, text=True)
        if run.returncode:
            sys.exit(f"{name}: {run.stderr}")
        jobs = [p.read_bytes() for p in sorted(pathlib.Path(out).iterdir())]
    width, height = map(int, run.stdout.split())
    # Smaller levels that Mesa draws are jobs of their own, which nobody has run here.
    if len(jobs) != 1:
        sys.exit(f"{name}: {len(jobs)} jobs: give it all levels")
    data, buffers = jobs[0], {}
    count, at = struct.unpack_from("<I", data, 40)[0], 44
    for _ in range(count):
        address, size, used = struct.unpack_from("<3I", data, at)
        buffers[address] = (data[at + 12:at + 12 + used], size)
        at += 12 + used
    found = set()
    # The state is where a uniform points to: it has the texture's size, and the address of a buffer.
    for content, _ in buffers.values():
        for i in range(0, len(content) - 3, 4):
            where = struct.unpack_from("<I", content, i)[0] & ~15
            start = max((a for a in buffers if a <= where), default=None)
            if start is None or where + 24 > start + len(buffers[start][0]):
                continue
            state = buffers[start][0][where - start:where - start + 24]
            bits = int.from_bytes(state, "little")
            base = bits & 0xFFFFFFC0
            inside = max((a for a in buffers if a <= base), default=None)
            if (bits >> 58 & 0x3FFF, bits >> 72 & 0x3FFF) == (width, height) and inside is not None and base < inside + buffers[inside][1]:
                found.add((state, inside, base))
    assert len(found) == 1, f"{name}: {len(found)} states"
    state, start, base = found.pop()
    content, size = buffers[start]
    state = (int.from_bytes(state, "little") & ~0xFFFFFFC0).to_bytes(24, "little")
    return state, base - start, content + bytes(size - len(content))


def heights(file):
    values = array.array("f", pathlib.Path(file).read_bytes())
    assert len(values) == 2048 * 2048
    return array.array("h", (max(-32768, min(32767, round(v * 8))) for v in values)).tobytes()


KINDS = ["body", "door", "leg", "engine", "far"]


def pieces(file):
    """In parts of at most 65,535 corners, because indices of 16 bits are what the chip reads fastest."""
    data = pathlib.Path(file).read_bytes()
    corners, count = struct.unpack_from("<2I", data)
    indices = struct.unpack_from(f"<{count}I", data, 8 + corners * 24)
    parts, known, own, used = [], {}, [], []
    for i in range(0, count, 3):
        three = indices[i:i + 3]
        if len(known) + 3 > 65535:
            parts.append((own, used))
            known, own, used = {}, [], []
        for c in three:
            if c not in known:
                known[c] = len(own)
                own.append(c)
            used.append(known[c])
    parts.append((own, used))
    return [(b"".join(data[8 + c * 24:32 + c * 24] for c in own), len(own), used) for own, used in parts]


def ship(path):
    """A folder with ship.json, or a single .mesh. Each part: corners, indices, kind, pivot, axis, degrees while flying and when landed (11 words)."""
    path = pathlib.Path(path)
    if path.is_dir():
        about = json.loads((path / "ship.json").read_text())
        parts = about["parts"] + [p | {"kind": "far"} for p in about["far"]]
    else:
        about, parts = {}, [{"file": path, "kind": "body"}]
    all_ = [(p, *piece) for p in parts for piece in pieces(path / p["file"] if path.is_dir() else path)]
    fill = lambda b: b + bytes(-len(b) % 64)
    out = struct.pack("<I", len(all_))
    for p, _, corners, used in all_:
        out += struct.pack("<3I8f", corners, len(used), KINDS.index(p["kind"]), *p.get("pivot", [0] * 3), *p.get("axis", [0] * 3), p.get("degrees_in", 0), p.get("degrees_out", 0))
    out = fill(out)
    for _, corners, _, used in all_:
        out += fill(corners) + fill(struct.pack(f"<{len(used)}H", *used))
    return out


def land(folder):
    near, places = (json.loads((pathlib.Path(folder) / f).read_text()) for f in ("near.json", "places.json"))
    fine = places.get("fine", [0, 0, 0])
    assert all(v % 256 == 0 for v in fine), "squares are either in it or not"
    light = json.loads((pathlib.Path(folder) / "light.json").read_text())
    colours = [v for name in ("to_sun", "sun", "sky", "to_moon", "moon", "night_sky") for v in light[name]]
    assert light["baked_scale"] == 4 and light["baked_night_scale"] == 1, "the shaders have these numbers"
    return struct.pack("<25f", *(1 / m for m in near), *fine, *colours)


def models(file):
    """The third number of a model: 0 solid, 1 a building, 2 its alpha in the atlas counts. Older files don't have the 2: there it is what lies in the rows of the atlas with holes."""
    data = bytearray(pathlib.Path(file).read_bytes())
    at, flags = 4, []
    for _ in range(struct.unpack_from("<I", data)[0]):
        corners, triangles, flag = struct.unpack_from("<3I", data, at)
        rows = [struct.unpack_from("<H", data, at + 12 + i * 24 + 22)[0] / 65535 for i in range(corners)]
        flags.append((at + 8, flag, flag == 0 and .5 < min(rows) < .752))
        at += 12 + corners * 24 + triangles * 6
    # Bridge, quay and crane have the sizes of buildings, which some files don't say.
    for place, flag, _ in flags[9:12]:
        if flag == 0:
            struct.pack_into("<I", data, place, 1)
    if all(flag != 2 for _, flag, _ in flags):
        for place, _, holes in flags:
            if holes:
                struct.pack_into("<I", data, place, 2)
    return bytes(data)


def things(file, cell=64):
    """Plants near by are drawn with many triangles: smaller groups, so that fewer of them are taken for near. Neighbours that look the same are one drawing again in things.rs."""
    data = pathlib.Path(file).read_bytes()
    count = struct.unpack_from("<I", data)[0]
    groups, out, heads = [struct.unpack_from("<HHffII", data, 4 + i * 20) for i in range(count)], b"", []
    for near, far, change, end, first, many in groups:
        at = 4 + count * 20 + first * 16
        own = [data[at + i * 16:at + i * 16 + 16] for i in range(many)]
        cells = {}
        for thing in own:
            x, _, z = struct.unpack_from("<3h", thing)
            cells.setdefault((z // (cell * 4), x // (cell * 4)) if change else 0, []).append(thing)
        for _, some in sorted(cells.items()):
            heads.append(struct.pack("<HHffII", near, far, change, end, len(out) // 16, len(some)))
            out += b"".join(some)
    return struct.pack("<I", len(heads)) + b"".join(heads) + out


whole = lambda file: pathlib.Path(file).read_bytes()
OTHERS = {"heights": (100, heights), "ship": (101, ship), "scene": (102, whole), "music": (103, whole), "land": (104, land), "models": (105, models),
          "things": (106, things), "lamps": (107, whole), "lines": (108, whole)}


def main():
    out, *pairs = sys.argv[1:]
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        flags = subprocess.run(["pkg-config", "--cflags", "--libs", "libdrm", "gbm", "egl", "glesv2"], check=True, capture_output=True, text=True).stdout.split()
        subprocess.run(["cc", "-O1", "-w", "-shared", "-fPIC", HERE.parents[1] / "shaders/shim.c", "-o", tmp / "shim.so", *flags, "-ldl"], check=True)
        subprocess.run(["cc", "-O1", HERE / "pack.c", "-o", tmp / "pack", *flags], check=True)
        heads, body = b"", b""
        first = (16 + 48 * len(pairs) + PAGE - 1) // PAGE * PAGE
        for pair in pairs:
            name, file = pair.split("=", 1)
            if name in OTHERS:
                number, make = OTHERS[name]
                state, level, content = bytes(24), 0, make(file)
            else:
                number = NAMES.index(name)
                state, level, content = pack(tmp, name, file)
            heads += struct.pack("<4I", number, first + len(body), len(content), level) + state + bytes(8)
            body += content + bytes(-len(content) % PAGE)
            print(f"{name}: {len(content) >> 10} KB", flush=True)
    head = b"LBFILM01" + struct.pack("<2I", len(pairs), 0) + heads
    pathlib.Path(out).write_bytes(head + bytes(first - len(head)) + body)
    print(f"{out}: {(first + len(body)) / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
