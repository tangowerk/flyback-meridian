#!/usr/bin/env python3
"""Presses keys on a receiver whose kernel has the feature test-keys: scripts/keys.py ADDRESS KEYS...

Letters: u d l r arrows, o OK, b back, m menu, h home, s the overlay about the picture (Super+F1), + - x volume and mute, 0-9, A-Z of a keyboard, < > page up and down, ? logs the colours at the pins, p points of the menu's page; = and a hex number is a key of a keyboard by its usage (=1a is W, =1a+e1 with shift), _52 holds one until _-52; [e2+4e holds keys down until ]4e+e2 lets them go; ~5,-3 moves a mouse, ~0,0,1 holds its left button (2 right, 4 middle) until ~0,0, a fourth number turns its wheel (~0,0,0,-2), and ~0,0,1;0,0;5,0 are three reports at once; ^x+up holds these buttons of a controller until the next one, ^ alone lets go (up down left right a b x y lb rb lt rt select start guide l3 r3 share), ^2:x+up those of the second one, ^x,9000,-32767,0,0,255,0 also has the sticks (x and y of the left one, then of the right one) and the triggers, ^- pulls it out (^2:- the second one), ^? logs what the page of the controllers knows; a number after @ waits that many seconds.
"""
import socket
import struct
import sys
import time

PORT = 24198
# In the order of their bits in crates/usb/src/pad.rs.
PAD = "up down left right a b x y lb rb lt rt select start guide l3 r3 share".split()


def press(address, *keys, port=PORT):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        for word in keys:
            if word.startswith("@"):
                time.sleep(float(word[1:]))
                continue
            if word.startswith("~"):
                reports = ((*map(int, one.split(",")), 0, 0)[:4] for one in word[1:].split(";"))
                s.sendto(b"LB-KEY~" + bytes(b for x, y, buttons, wheel in reports for b in (x & 255, y & 255, buttons, wheel & 255)), (address, port))
                time.sleep(0.08)
                continue
            if word.startswith("^"):
                second = word.startswith("^2:")
                names, *ways = word[3 if second else 1:].split(",")
                if names in ("-", "?"):
                    data = b"?" if names == "?" else bytes((ord("-"), second))
                else:
                    data = sum(1 << PAD.index(name) for name in names.split("+") if name).to_bytes(4, "little") + bytes([second])
                    if ways:
                        data += struct.pack("<4h2B", *map(int, ways))
                s.sendto(b"LB-KEY^" + data, (address, port))
                time.sleep(0.08)
                continue
            if word.startswith("_"):
                s.sendto(b"LB-KEY_" + bytes((int(word.lstrip("_-"), 16), word[1] != "-")), (address, port))
                time.sleep(0.08)
                continue
            if word.startswith("="):
                # With another one held: =64+e1
                s.sendto(b"LB-KEY=" + bytes(int(k, 16) for k in word[1:].split("+")), (address, port))
                time.sleep(0.08)
                continue
            if word[0] in "[]":
                s.sendto(b"LB-KEY" + word[0].encode() + bytes(int(k, 16) for k in word[1:].split("+")), (address, port))
                time.sleep(0.08)
                continue
            for letter in word:
                s.sendto(b"LB-KEY" + letter.encode(), (address, port))
                time.sleep(0.08)


if __name__ == "__main__":
    press(sys.argv[1], *sys.argv[2:])
