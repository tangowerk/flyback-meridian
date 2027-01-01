#!/usr/bin/env python3
"""What is on the keys of the keyboards that Flyback knows, from the data of every Linux desktop (xkeyboard-config, MIT licence): makes
crates/flyback-app/tests/keys.txt, which the test `every_key` of crates/flyback-app compares with ours. Needs xkbcli and libxkbcommon.
Each line: the keyboard, the key as a USB keyboard numbers it, then what it is alone, with Shift and with AltGr."""
import ctypes, pathlib, re, subprocess

NAMES = {"german": "de", "us": "us", "british": "gb", "french": "fr", "italian": "it", "spanish": "es"}
LETTERS = "AC01 AB05 AB03 AC03 AD03 AC04 AC05 AC06 AD08 AC07 AC08 AC09 AB07 AB06 AD09 AD10 AD01 AD04 AC02 AD05 AD07 AB04 AD02 AB02 AD06 AB01"
KEYS = dict(enumerate(LETTERS.split(), 0x04))
KEYS |= dict(enumerate([f"AE{n:02}" for n in range(1, 11)], 0x1E))
KEYS |= dict(enumerate("AE11 AE12 AD11 AD12 BKSL BKSL AC10 AC11 TLDE AB08 AB09 AB10".split(), 0x2D))
KEYS |= {0x64: "LSGT"}

xkb = ctypes.CDLL("libxkbcommon.so.0")


def letter(name):
    if name.startswith("dead_"):
        return name
    code = xkb.xkb_keysym_to_utf32(xkb.xkb_keysym_from_name(name.encode(), 0))
    return chr(code) if code > 32 else "none"


def main():
    lines = ["# Made by tools/keyboards/table.py from xkeyboard-config: keyboard, key, alone, with Shift, with AltGr."]
    for ours, theirs in NAMES.items():
        words = ["xkbcli", "compile-keymap", "--rules", "evdev", "--model", "pc105", "--layout", theirs]
        text = subprocess.run(words, check=True, capture_output=True, text=True).stdout
        for usage, key in sorted(KEYS.items()):
            # Either `{ [ a, b ] }` or `{ type= "...", symbols[1]= [ a, b ] }`.
            block = re.search(rf"key <{key}>\s*{{(.*?)}};", text, re.S)[1]
            names = re.search(r"(?:^|=)\s*\[([^]]*)\]", block)[1].split(",")
            all = [letter(n.strip()) for n in names[:3]] + ["none"] * (3 - len(names[:3]))
            lines.append(" ".join([ours, f"{usage:02x}", *all]))
    to = pathlib.Path(__file__).resolve().parents[2] / "crates/flyback-app/tests/keys.txt"
    to.write_text("\n".join(lines) + "\n")


main()
