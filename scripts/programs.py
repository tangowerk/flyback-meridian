#!/usr/bin/env python3
"""Writes the sums of the apps in some folders into a file, for the kernel that is built next: those are Flyback's own, and all others are by others
(crates/app, trust.rs): scripts/programs.py OUT FOLDER...
A folder that isn't there has none."""
import hashlib
import pathlib
import struct
import sys

HEAD, NAMES = 192, 128


def record(file):
    """Name and SHA-256 of the program: the file without the data of its own that may be behind it (`Head::size` in crates/app)."""
    data = file.read_bytes()
    if len(data) < HEAD or not data.startswith(b"BEAMAPP\n"):
        sys.exit(f"{file}: no app")
    code, constants, words = struct.unpack_from("<3I", data, 16)
    licence, side = struct.unpack_from("<2I", data, 32)
    about, = struct.unpack_from("<I", data, 72)
    size = HEAD + (side & 0xFFFF) * (side >> 16) * 3 + code + constants + words + licence + about
    if size > len(data):
        sys.exit(f"{file}: cut off")
    return data[NAMES:NAMES + 8] + hashlib.sha256(data[:size]).digest()


out, *folders = map(pathlib.Path, sys.argv[1:])
records = sorted(record(f) for folder in folders for f in folder.glob("*.app"))
new = b"".join(records)
# Whoever builds again without a new app builds nothing.
if not out.exists() or out.read_bytes() != new:
    out.write_bytes(new)
