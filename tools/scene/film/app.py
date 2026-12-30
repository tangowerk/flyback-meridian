#!/usr/bin/env python3
"""Packs the film's data for its app: tools/scene/film/app.py FILM.bin OUT     (FILM.bin: from pack.py)

In pieces of 256 KB, each deflated by itself, in the order in which the film needs them: the app begins when `EARLY` is there and reads the rest while it plays. The file,
little endian: "LBPIECES", size of all when unpacked, how many pieces, how many of them it needs to begin, 0; for each piece 20 bytes: where it goes, its size there, where it
lies behind the table, its size here, its sum (CRC-32 of what comes out); then the pieces. Filled up to a multiple of 512 at the end. Nothing is lost.
"""
import pathlib
import re
import struct
import sys
import zlib

HERE = pathlib.Path(__file__).resolve().parent
PIECE = 256 << 10
MORE = {100: "heights", 101: "ship", 102: "scene", 103: "music", 104: "land", 105: "models", 106: "things", 107: "lamps", 108: "lines"}
# For the title, the ship in space and the world below; music only its first seconds.
EARLY = ["head", "scene", "land", "lines", "words", "heights", "ship", "models", "things", "lamps", "noise", "waves", "around", "table", "towns", "ship_colour", "ship_bump", "ship_stuff", "ship_glow"]
FIRST_MUSIC = 2 * PIECE


def pieces(film):
    names = re.findall(r'\{"(\w+)"', (HERE / "textures.h").read_text())
    count = struct.unpack_from("<I", film, 8)[0]
    parts = {"head": (0, 16 + 48 * count)}
    for i in range(count):
        kind, at, size = struct.unpack_from("<III", film, 16 + 48 * i)
        parts[MORE.get(kind) or names[kind]] = (at, size)
    music, size = parts.pop("music")
    first = min(FIRST_MUSIC, size)
    early = [parts.pop(name) for name in EARLY] + [(music, first)]
    late = [(music + first, size - first), *parts.values()]
    cut = lambda ranges: [(at + n, min(PIECE, size - n)) for at, size in ranges for n in range(0, size, PIECE)]
    return cut(early), cut(late)


def main():
    film, out = pathlib.Path(sys.argv[1]).read_bytes(), pathlib.Path(sys.argv[2])
    early, late = pieces(film)
    table, body, needed = b"", bytearray(), 0
    for n, (at, size) in enumerate(early + late):
        raw = film[at:at + size]
        packer = zlib.compressobj(9, zlib.DEFLATED, -15, 9)
        packed = packer.compress(raw) + packer.flush()
        table += struct.pack("<5I", at, size, len(body), len(packed), zlib.crc32(raw))
        body += packed
        if n + 1 == len(early):
            needed = len(body)
    data = b"LBPIECES" + struct.pack("<4I", len(film), len(early) + len(late), len(early), 0) + table + body
    data += bytes(-len(data) % 512)
    # What comes out again; between the parts there is only filling.
    again = bytearray(len(film))
    begin = 24 + len(table)
    for n in range(len(early) + len(late)):
        at, size, where, packed, _ = struct.unpack_from("<5I", data, 24 + 20 * n)
        again[at:at + size] = zlib.decompress(data[begin + where:begin + where + packed], -15)
    if again != film:
        sys.exit("the film doesn't come out again")
    out.write_bytes(data)
    print(f"{out}: {len(film) / 1e6:.1f} -> {len(data) / 1e6:.1f} MB in {len(early) + len(late)} pieces, {needed / 1e6:.1f} MB before it begins")


if __name__ == "__main__":
    main()
