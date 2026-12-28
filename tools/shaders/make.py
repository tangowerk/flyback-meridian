#!/usr/bin/env python3
"""Compiles the effects in crates/gpu/shaders for the Pi's graphics chip: tools/shaders/make.py

Needs a C compiler, libdrm, gbm, EGL and Mesa with its v3d driver (on any computer with a graphics card), but no Pi. Mesa draws one
picture per effect and size of the screen for a chip that shim.c pretends to be; what it submits becomes crates/gpu/jobs/EFFECT-HEIGHT.job
(format: crates/gpu/src/job.rs). The controls are uniforms: they are recorded as numbers that occur nowhere else, to
find where they are. A second recording with other numbers has to be the first one with these numbers put in.
"""
import concurrent.futures
import os
import pathlib
import struct
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
GPU = HERE.parent.parent / "crates/gpu"
EFFECTS = ["tube", "monitor", "scanlines", "soft"]
SOURCES = ["full.vert", "common.glsl", *(f"{e}.frag" for e in EFFECTS)]
SCREENS = [(720, 480), (720, 576), (1280, 720)]
W, H = 768, 576
# Exact as 32 bit floats.
FIRST = [1001.5 + i * 7.25 for i in range(10)]
SECOND = [3003.75 + i * 5.5 for i in range(10)]


def build(tmp):
    flags = subprocess.run(["pkg-config", "--cflags", "--libs", "libdrm", "gbm", "egl", "glesv2"], check=True, capture_output=True, text=True).stdout.split()
    subprocess.run(["cc", "-O1", "-w", "-shared", "-fPIC", HERE / "shim.c", "-o", tmp / "shim.so", *flags, "-ldl"], check=True)
    subprocess.run(["cc", "-O1", HERE / "record.c", "-o", tmp / "record", *flags], check=True)


def record(tmp, effect, screen, values):
    """Registers and buffers {address: (size, content)} of the job."""
    with tempfile.TemporaryDirectory(dir=tmp) as out:
        env = os.environ | {"RECORD": out, "LD_PRELOAD": str(tmp / "shim.so"), "MESA_LOADER_DRIVER_OVERRIDE": "v3d", "MESA_SHADER_CACHE_DISABLE": "true"}
        subprocess.run([tmp / "record", *map(str, screen), tmp / "numbers", GPU / f"shaders/{effect}.frag", "-", *map(str, values)], check=True, env=env)
        jobs = list(pathlib.Path(out).iterdir())
        assert len(jobs) == 1, f"{effect}: {len(jobs)} jobs"
        data = jobs[0].read_bytes()
    registers, count, at, buffers = struct.unpack_from("<10I", data), struct.unpack_from("<I", data, 40)[0], 44, {}
    for _ in range(count):
        address, size, used = struct.unpack_from("<3I", data, at)
        buffers[address] = (size, bytearray(data[at + 12:at + 12 + used]))
        at += 12 + used
    assert at == len(data)
    return registers, buffers


def places(buffers, word):
    """Addresses of a 32 bit value, at any byte."""
    found = []
    for address, (_, content) in buffers.items():
        at = content.find(word)
        while at >= 0:
            found.append(address + at)
            at = content.find(word, at + 1)
    return found


def make(tmp, effect, screen):
    registers, buffers = record(tmp, effect, screen, FIRST)
    texture = max(buffers, key=lambda a: len(buffers[a][1]))
    size, content = buffers.pop(texture)
    texture_size = size
    assert len(content) >= W * H * 4, "the texture is there"
    # The target is the only buffer as large as the screen; the store packet has its address.
    target = [a for a, (size, content) in buffers.items() if size >= screen[0] * screen[1] * 4 and not content]
    assert len(target) == 1, f"{effect}: targets {target}"
    buffers.pop(target[0])
    store = places(buffers, struct.pack("<I", target[0]))
    assert len(store) == 1, f"{effect}: stores {store}"

    patches = [(at, i) for i, v in enumerate(FIRST) for at in places(buffers, struct.pack("<f", v))]
    other_registers, other = record(tmp, effect, screen, SECOND)
    other = {a: b for a, b in other.items() if a in buffers}
    expected = {a: (size, bytearray(content)) for a, (size, content) in buffers.items()}
    for at, i in patches:
        start = max(a for a in expected if a <= at)
        expected[start][1][at - start:at - start + 4] = struct.pack("<f", SECOND[i])
    assert (other_registers, other) == (registers, expected), f"{effect}: not all of the controls were found"

    out = struct.pack("<16I", *screen, *registers, store[0], texture, len(patches), len(buffers))
    out += b"".join(struct.pack("<2I", *p) for p in patches)
    for address, (size, content) in sorted(buffers.items()):
        out += struct.pack("<3I", address, size, len(content)) + content
    (GPU / f"jobs/{effect}-{screen[1]}.job").write_bytes(out)
    return f"{effect}-{screen[1]}: {len(out)} bytes, controls {sorted({i for _, i in patches})}, texture {texture:#x} {texture_size:#x}"


def fnv(values):
    hash_ = 0xCBF29CE484222325
    for v in values:
        hash_ = (hash_ ^ v) * 0x100000001B3 % 2**64
    return hash_


def tiles(tmp):
    """Where each pixel of the texture is, for comparing with src/tiles.rs: prints the hash its test wants."""
    _, buffers = record(tmp, "soft", (720, 480), FIRST)
    words = max((content for _, content in buffers.values()), key=len)
    where = {v: i for i, (v,) in enumerate(struct.iter_unpack("<I", words)) if v}
    return f"tiles: {fnv(where[i + 1] for i in range(W * H)):#x}, first {[where[i + 1] for i in (0, 1, 4, 8, 32, W, W * 4, W * 8, W * 200 + 40)]}"


def main():
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        build(tmp)
        # Every pixel another one.
        (tmp / "numbers").write_bytes(struct.pack(f"<{W * H}I", *range(1, W * H + 1)))
        with concurrent.futures.ThreadPoolExecutor() as pool:
            jobs = [pool.submit(make, tmp, e, s) for e in EFFECTS for s in SCREENS]
            for job in jobs:
                print(job.result())
        print(tiles(tmp))
    # For the test in src/job.rs: whether the jobs are those of the shaders.
    (GPU / "jobs/sources").write_text(f"{fnv(b''.join((GPU / 'shaders' / s).read_bytes() for s in SOURCES)):#x}\n")


if __name__ == "__main__":
    sys.exit(main())
