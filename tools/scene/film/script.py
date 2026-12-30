#!/usr/bin/env python3
"""Makes the film's scene file of a text: tools/scene/film/script.py TEXT CUES.json PLACES.json SHIP.json OUT

  shot CUE+SECONDS            a hard cut; everything below belongs to it, until the next one
  eye CUE+SECONDS X Y Z       a key of a track, at a cue of the music and some seconds (+ or -) or at plain seconds
  eye CUE+SECONDS @pad X Y Z  the same, counted from a place of places.json: the land may still move it. `soles` as a number: the ship's axis when it stands
Tracks: eye, to (what it looks at), ship: metres; angle (upper to lower edge), tilt, roll, heading (by the compass, without it the way it flies): degrees; legs: 0 inside, 1 out;
dust: one key, where and when the ship stands on the ground; lamps: how bright all of them are;
night: 0 as the land was painted, 0.5 the sun is gone, 1 there is only the moon; windows, stars: how bright;
planet: the shot is in space, and there is the middle of the world (radius 6000); dawn: how far the sun has come along the ship, -20 nose, 20 tail; fire around the ship and rush, clouds that
pass the eye: 0 to 1; under: light from the ground on the ship's belly; veil: cloud before the eye, how much, how bright, how much evening in it, each 0 to 1;
the others as in `Mood` of crates/scene/src/film/stage.rs. # begins a comment.
"""
import json
import pathlib
import re
import struct
import sys

TRACKS = "eye:3 to:3 angle:1 tilt:1 ship:3 roll:1 engine:1 air:1 cloud:1 exposure:1 contrast:1 saturation:1 bloom:1 tint:3 streaks:1 shown:1 heading:1 legs:1 lamps:1 dust:3 night:1 stars:1 windows:1 planet:3 dawn:1 fire:1 rush:1 under:1 veil:3"


def names(cues):
    """Whatever has a name and a time in the file."""
    found = {}
    for kind in ("cues", "sections"):
        for c in cues[kind]:
            name = c.get("name") or c.get("cue") or c.get("id")
            time = next((c[k] for k in ("time", "start", "t", "seconds") if k in c), None)
            if name is not None and time is not None:
                found.setdefault(name, time)
    return found


def main():
    text, cues, places, ship, out = sys.argv[1:]
    soles = -json.loads(pathlib.Path(ship).read_text())["ground"]
    places = json.loads(pathlib.Path(places).read_text())
    known, tracks = names(json.loads(pathlib.Path(cues).read_text())), dict(t.split(":") for t in TRACKS.split())
    order, shots = list(tracks), []

    def when(word, line):
        m = re.fullmatch(r"([a-z_]\w*)?([+-]?\d+(?:\.\d+)?)?", word)
        if not word or not m or (m[1] and m[1] not in known):
            sys.exit(f"line {line}: no time {word!r}; cues: {', '.join(known)}")
        return (known[m[1]] if m[1] else 0) + float(m[2] or 0)

    for n, line in enumerate(pathlib.Path(text).read_text().splitlines(), 1):
        words = line.split("#")[0].split()
        if not words:
            continue
        if words[0] == "shot":
            shots.append((when(words[1], n), {}))
        elif words[0] in tracks and shots:
            place = [0, 0, 0]
            if words[2].startswith("@"):
                place = places.get(words.pop(2)[1:])
                if not place or words[0] not in ("eye", "to", "ship", "dust"):
                    sys.exit(f"line {n}: no such place, or not a track of places")
            values = [soles if v == "soles" else float(v) for v in words[2:]]
            if any(place):
                values = [v + p for v, p in zip(values, place)]
            if len(values) != int(tracks[words[0]]):
                sys.exit(f"line {n}: {words[0]} has {tracks[words[0]]} values")
            shots[-1][1].setdefault(words[0], []).append((when(words[1], n), *values))
        else:
            sys.exit(f"line {n}: {words[0]}?")
    data = b"LBSCENE1" + struct.pack("<I", len(shots))
    for start, keys in shots:
        data += struct.pack("<fI", start, len(keys))
        for track, list_ in sorted(keys.items(), key=lambda k: order.index(k[0])):
            assert all(a[0] < b[0] for a, b in zip(list_, list_[1:])), f"{track} at {start}: keys have to be in their order"
            data += struct.pack("<3I", order.index(track), int(tracks[track]), len(list_)) + b"".join(struct.pack(f"<{len(k)}f", *k) for k in list_)
    pathlib.Path(out).write_bytes(data)
    print(f"{out}: {len(shots)} shots, {len(data)} bytes, from {shots[0][0]:.2f} s on")


if __name__ == "__main__":
    main()
