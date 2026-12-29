#!/usr/bin/env python3
"""Compiles the shaders in crates/scene/shaders for the Pi's graphics chip: tools/scene/make.py

As tools/shaders/make.py (what it needs is said there): Mesa's v3d driver draws two triangles for a chip that tools/shaders/shim.c
pretends to be. Of the recorded job only the programs are kept, with what Mesa found out about them, as crates/scene/programs/NAME.bin; everything
else is written by crates/scene/src/chip.rs for each picture. Format: crates/scene/src/program.rs.

Uniforms are found by numbers that occur nowhere else; a second recording with other numbers has to be the same but for these.
"""
import os
import pathlib
import struct
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
SCENE = ROOT / "crates/scene"
# Name: shaders, bytes of a corner, its attributes (tools/scene/draw.c).
QUAD = (36, "44u")
PROGRAMS = {"solid": ("solid.vert", "solid.frag", 20, "3nu"), "shade": ("shade.vert", "shade.frag", 20, "3"),
            **{n: ("quad.vert", f"{n}.frag", *QUAD) for n in ("sky", "water", "air", "glow")}}
FIRST, SECOND, STEP = 1001.5, 3003.75, 7.25
# What Mesa puts in for the size of the picture and the range of depths of draw.c: width and height / 2 in 1/256 pixels (upwards in memory
# is downwards on the screen), scale and offset of the depth. They get numbers behind those of the shader itself.
SCREEN = [360 * 256.0, 288 * 256.0, 0.375, 0.625]
SCREEN_NAMES = ["half_width", "half_height", "depth_scale", "depth_offset"]
# Bytes of the packets that Mesa writes before a draw (src/broadcom/cle/v3d_packet.xml in Mesa, version 4.2).
LENGTHS = {4: 1, 6: 1, 19: 1, 32: 10, 44: 9, 64: 5, 71: 2, 74: 2, 83: 2, 84: 5, 86: 9, 87: 5, 88: 1, 89: 5, 91: 5, 92: 5, 96: 4, 97: 1, 98: 5, 99: 1, 100: 5,
           104: 5, 105: 5, 107: 9, 108: 9, 109: 9, 110: 9, 111: 9, 119: 2, 120: 9}


def build(tmp):
    flags = subprocess.run(["pkg-config", "--cflags", "--libs", "libdrm", "gbm", "egl", "glesv2"], check=True, capture_output=True, text=True).stdout.split()
    subprocess.run(["cc", "-O1", "-w", "-shared", "-fPIC", ROOT / "tools/shaders/shim.c", "-o", tmp / "shim.so", *flags, "-ldl"], check=True)
    subprocess.run(["cc", "-O1", HERE / "draw.c", "-o", tmp / "draw", *flags], check=True)


def record(tmp, name, first):
    """The numbers of the uniforms by name, the first job's registers and its buffers {address: content}."""
    vert, frag, stride, formats = PROGRAMS[name]
    with tempfile.TemporaryDirectory(dir=tmp) as out:
        env = os.environ | {"RECORD": out, "LD_PRELOAD": str(tmp / "shim.so"), "MESA_LOADER_DRIVER_OVERRIDE": "v3d", "MESA_SHADER_CACHE_DISABLE": "true"}
        said = subprocess.run([tmp / "draw", SCENE / "shaders" / vert, SCENE / "shaders" / frag, *map(str, (stride, formats, first, STEP, 0))], check=True, env=env, capture_output=True, text=True).stdout
        jobs = sorted(pathlib.Path(out).iterdir())
        assert len(jobs) == 1, f"{name}: {len(jobs)} jobs"
        data = jobs[0].read_bytes()
    registers, count, at, buffers = struct.unpack_from("<10I", data), struct.unpack_from("<I", data, 40)[0], 44, {}
    for _ in range(count):
        address, size, used = struct.unpack_from("<3I", data, at)
        # The target and the depths are large and empty.
        buffers[address] = (data[at + 12:at + 12 + used] + bytes(min(size - used, 65536)))
        at += 12 + used
    return [line.split() for line in said.splitlines()], registers, buffers


def look(buffers, address, size):
    start = max(a for a in buffers if a <= address)
    return buffers[start][address - start:address - start + size]


def programs(name, registers, buffers):
    """What the shader state of the draw refers to: (flat, cache, record, [(code, uniforms)])."""
    at, end, flat, cache, state = registers[0], registers[1], 0, None, None
    while at < end:
        code = look(buffers, at, 1)[0]
        packet = look(buffers, at, LENGTHS[code])
        if code == 98:
            assert packet[1] == 0x40, "only the first 24 varyings, the others smooth"
            flat = int.from_bytes(packet[2:5], "little")
        if code == 71:
            cache = packet[1]
        if code == 64:
            state = struct.unpack_from("<I", packet, 1)[0]
        at += LENGTHS[code]
    assert at == end and code == 4, "ends with a flush"
    attributes, state = state & 31, state & ~31
    head = bytearray(look(buffers, state, 36))
    parts, where_code = [], []
    for where in (12, 20, 28):  # fragment, vertex, coordinate shader
        code_at, uniforms_at = struct.unpack_from("<2I", head, where)
        where_code.append(code_at & ~7)
        code = look(buffers, code_at & ~7, 65536)
        struct.pack_into("<2I", head, where, code_at & 7, 0)
        parts.append((code, uniforms_at))
    struct.pack_into("<I", head, 8, 0)
    # Their addresses count from the first one's.
    records = bytearray(look(buffers, state + 36, 16 * attributes))
    base = struct.unpack_from("<I", records)[0]
    for i in range(attributes):
        struct.pack_into("<I", records, i * 16, struct.unpack_from("<I", records, i * 16)[0] - base)
    # Uniforms of the three follow each other, and then comes the state, at the next multiple of 32.
    starts = [at for _, at in parts] + [state]
    assert starts == sorted(starts)
    # A program ends where the next one in its buffer begins, or with what is in the buffer.
    def cut(code, at):
        start = max(a for a in buffers if a <= at)
        later = [w - at for w in where_code if at < w < start + len(buffers[start])]
        return code[:min(later)] if later else code.rstrip(b"\0")

    parts = [(cut(code, where), at) for (code, at), where in zip(parts, where_code)]
    found = [(code, look(buffers, a, b - a)) for (code, a), b in zip(parts, starts[1:])]
    return flat, cache, bytes(head), bytes(records), found


def make(tmp, name):
    names, registers, buffers = record(tmp, name, FIRST)
    flat, cache, head, records, parts = programs(name, registers, buffers)
    _, registers2, buffers2 = record(tmp, name, SECOND)
    *same, parts2 = programs(name, registers2, buffers2)
    assert same == [flat, cache, head, records], name
    count = sum(int(n) for _, _, n in names)
    codes = [code + bytes(-len(code) % 8) for code, _ in parts]
    assert all(0 < len(c) < 32768 for c in codes), [len(c) for c in codes]
    patches = []
    words = []
    for shader, ((_, a), (_, b)) in enumerate(zip(parts, parts2)):
        a, b = (list(struct.unpack(f"<{len(x) // 4}I", x)) for x in (a, b))
        if shader == 2:
            # Zeros up to the state.
            while a and a[-1] == 0:
                a.pop()
                b.pop()
        value = lambda w: struct.unpack("<f", struct.pack("<I", w))[0]
        for i, (x, y) in enumerate(zip(a, b)):
            n = (value(x) - FIRST) / STEP
            if n == int(n) and 0 <= n < count:
                assert value(y) == SECOND + n * STEP, f"{name}: number {i} of shader {shader}"
                patches.append((shader, i, int(n)))
            else:
                assert x == y, f"{name}: uniform {i} of shader {shader} is made of others"
                if value(x) in SCREEN:
                    patches.append((shader, i, count + SCREEN.index(value(x))))
        words.append(a)
    text = " ".join([f"{n}:{c}" for n, _, c in names] + SCREEN_NAMES).encode()
    text += bytes(-len(text) % 4)
    out = struct.pack("<12I", flat, cache, len(records) // 16, count + len(SCREEN), len(patches), len(text), *map(len, codes), *map(len, words))
    out += head + records + text + b"".join(struct.pack("<3I", *p) for p in patches) + b"".join(codes) + b"".join(struct.pack(f"<{len(w)}I", *w) for w in words)
    (SCENE / f"programs/{name}.bin").write_bytes(out)
    return f"{name}: {len(out)} bytes, {[len(c) // 8 for c in codes]} instructions, {[len(w) for w in words]} uniforms, varyings {head[3]}, flat {flat:#x}, {text.decode()}"


def main():
    (SCENE / "programs").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        build(tmp)
        for name in PROGRAMS:
            print(make(tmp, name))
    # For the test in src/program.rs: whether the programs are those of the shaders.
    files = sorted({f for p in PROGRAMS.values() for f in p[:2]})
    hash_ = 0xCBF29CE484222325
    for b in b"".join((SCENE / "shaders" / f).read_bytes() for f in files):
        hash_ = (hash_ ^ b) * 0x100000001B3 % 2**64
    (SCENE / "programs/sources").write_text(f"{hash_:#x}\n")


if __name__ == "__main__":
    sys.exit(main())
