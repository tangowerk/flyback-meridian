#!/usr/bin/env python3
"""Makes crates/a500/src/driver.bin: the ROM of our own hard disk controller for the Amiga, as the 68000 sees it at the board's address + $1000.

A small assembler: one line of the program is `label: name operands`. It knows only what is needed here. Run it after a change of the program
and commit the result; `driver.py --list` shows the words.

The controller does the work: the driver hands it the address of an IORequest and waits until it isn't busy any more. The kernel of the Amiga
copies the whole ROM into memory at the start and calls `diag` there; `init` makes the device and says that one can boot from it.
"""

import pathlib
import re
import struct
import sys

PROGRAM = """
; struct DiagArea: words at a time, at the time of the configuration
rom:        dc.w $9000,end,diag,boot,name,0,0

; struct Resident, its addresses are made whole by diag
resident:   dc.w $4AFC
addresses:  dc.l resident,end
            dc.b 1,1,3,20              ; after a cold start, version 1, a device, priority
            dc.l name,about,init

board:      dc.l 0
config:     dc.l 0

; a0 the board, a2 this copy, a3 its ConfigDev. Not zero: all is well.
diag:       lea addresses(pc),a1
            move.l a2,d0
            add.l d0,(a1)+
            add.l d0,(a1)+
            addq.l #4,a1
            add.l d0,(a1)+
            add.l d0,(a1)+
            add.l d0,(a1)+
            move.l a0,(a1)+
            move.l a3,(a1)+
            moveq #1,d0
            rts

; As strap does it for a disk: dos.library takes the first BootNode there is.
boot:       lea dos(pc),a1
            jsr -96(a6)                ; FindResident
            tst.l d0
            beq over
            move.l d0,a0
            move.l 22(a0),a0
            jmp (a0)

init:       movem.l d2/a2-a5,-(sp)
            lea functions(pc),a0
            suba.l a1,a1
            suba.l a2,a2
            moveq #80,d0               ; the unit is behind the library's struct
            moveq #0,d1
            jsr -84(a6)                ; MakeLibrary
            tst.l d0
            beq fail
            move.l d0,a1
            lea name(pc),a3
            move.b #3,8(a1)
            move.l a3,10(a1)
            move.b #6,14(a1)
            move.w #1,20(a1)
            lea about(pc),a0
            move.l a0,24(a1)
            jsr -432(a6)               ; AddDevice
            lea expansion(pc),a1
            moveq #0,d0
            jsr -552(a6)               ; OpenLibrary
            move.l d0,a4
            tst.l d0
            beq fail
            move.l config(pc),a2
            bclr #1,14(a2)             ; it has its driver now
            move.l board(pc),a0
            lea packet(pc),a5
            lea drive(pc),a1
            move.l a1,(a5)
            move.l a3,4(a5)
            move.l $4008(a0),56(a5)    ; the last cylinder
            move.l a5,a0
            exg a4,a6
            jsr -144(a6)               ; MakeDosNode
            exg a4,a6
            tst.l d0
            beq fail
            lea node(pc),a1
            move.l a2,10(a1)
            move.l d0,16(a1)
            lea 74(a4),a0              ; eb_MountList
            jsr -270(a6)               ; Enqueue
fail:       movem.l (sp)+,d2/a2-a5
over:       rts

functions:  dc.w -1,open-functions,close-functions,nothing-functions,nothing-functions,begin-functions,nothing-functions,-1

; d0 unit, a1 IORequest, a6 the device
open:       tst.l d0
            bne none
            addq.w #1,32(a6)
            lea 36(a6),a0
            move.l a0,24(a1)
            clr.b 31(a1)
            rts
none:       move.b #-1,31(a1)
            rts
close:      subq.w #1,32(a6)
nothing:    moveq #0,d0
            rts

begin:      move.l board(pc),a0
            move.l a1,$4000(a0)
wait:       tst.w $4004(a0)
            bmi wait
            btst #0,30(a1)             ; IOF_QUICK: nobody waits for a message
            bne nothing
            move.l a6,-(sp)
            move.l 4,a6
            jsr -378(a6)               ; ReplyMsg
            move.l (sp)+,a6
            bra nothing

; struct BootNode
node:       dc.l 0,0
            dc.b 16,0
            dc.l 0
            dc.w 0
            dc.l 0

; For MakeDosNode: name, device, unit, flags, and the DosEnvec: 1 head, 32 sectors of 512 bytes, 2 blocks for the boot, 30 buffers, any memory
packet:     dc.l 0,0,0,0
            dc.l 16,128,0,1,1,32,2,0,0,0,0,30,0,$7FFFFFFF,$FFFFFFFE,0,$444F5300

name:       dc.s "beamdisk.device"
about:      dc.s "beamdisk 1.0"
drive:      dc.s "DH0"
dos:        dc.s "dos.library"
expansion:  dc.s "expansion.library"
end:
"""

SIZES = {"b": 1, "w": 2, "l": 4}


class Words:
    def __init__(self, marks):
        self.marks, self.out, self.at = marks, bytearray(), 0

    def number(self, text):
        text = text.strip()
        if m := re.fullmatch(r"([a-z]\w*)-([a-z]\w*)", text):
            return self.number(m[1]) - self.number(m[2])
        if text.startswith("$"):
            return int(text[1:], 16)
        if re.fullmatch(r"-?\d+", text):
            return int(text)
        return self.marks.get(text, 0)

    def ea(self, text, size=4):
        """Mode and register, and the words behind."""
        if m := re.fullmatch(r"d([0-7])", text):
            return 0, int(m[1]), b""
        text = text.replace("sp", "a7")
        for mode, form in ((1, r"a([0-7])"), (2, r"\(a([0-7])\)"), (3, r"\(a([0-7])\)\+"), (4, r"-\(a([0-7])\)")):
            if m := re.fullmatch(form, text):
                return mode, int(m[1]), b""
        if m := re.fullmatch(r"(.+)\(a([0-7])\)", text):
            return 5, int(m[2]), struct.pack(">h", self.number(m[1]))
        if m := re.fullmatch(r"(.+)\(pc\)", text):
            return 7, 2, struct.pack(">h", self.number(m[1]) - self.at - 2 if self.marks else 0)
        if text.startswith("#"):
            value = self.number(text[1:])
            return 7, 4, struct.pack(">I", value & 0xFFFFFFFF) if size == 4 else struct.pack(">H", value & (0xFF if size == 1 else 0xFFFF))
        return 7, 0, struct.pack(">H", self.number(text))

    def line(self, name, args):
        """The bytes of one instruction."""
        name, _, size = name.partition(".")
        n = SIZES.get(size, 4)
        word = lambda w, *more: struct.pack(">H", w) + b"".join(more)
        if name == "dc":
            if size == "s":
                text = args[0].strip('"').encode() + b"\0"
                return text + b"\0" * (len(text) & 1)
            return b"".join((self.number(a) & (1 << 8 * n) - 1).to_bytes(n, "big") for a in args)
        plain = {"rts": 0x4E75}
        if name in plain:
            return word(plain[name])
        if name in ("bra", "beq", "bne", "bmi"):
            op = {"bra": 0x6000, "bne": 0x6600, "beq": 0x6700, "bmi": 0x6B00}[name]
            return word(op, struct.pack(">h", self.number(args[0]) - self.at - 2 if self.marks else 0))
        if name == "moveq":
            return word(0x7000 | int(args[1][1]) << 9 | self.number(args[0][1:]) & 0xFF)
        if name in ("addq", "subq"):
            mode, reg, more = self.ea(args[1])
            return word(0x5000 | (self.number(args[0][1:]) & 7) << 9 | (name == "subq") << 8 | (n >> 1) << 6 | mode << 3 | reg, more)
        if name in ("btst", "bclr"):
            mode, reg, more = self.ea(args[1])
            return word({"btst": 0x0800, "bclr": 0x0880}[name] | mode << 3 | reg, struct.pack(">H", self.number(args[0][1:])), more)
        if name in ("jsr", "jmp", "tst", "clr"):
            mode, reg, more = self.ea(args[0])
            op = {"jsr": 0x4E80, "jmp": 0x4EC0, "tst": 0x4A00 | (n >> 1) << 6, "clr": 0x4200 | (n >> 1) << 6}[name]
            return word(op | mode << 3 | reg, more)
        if name == "exg":
            return word(0xC148 | int(args[0][1]) << 9 | int(args[1][1]))
        if name == "movem":
            out = args[1] == "-(sp)"
            bits = 0
            for part in args[0 if out else 1].split("/"):
                first, _, last = part.partition("-")
                number = lambda r: "da".index(r[0]) * 8 + int(r[1])
                for r in range(number(first), number(last or first) + 1):
                    bits |= 1 << (15 - r if out else r)
            return word(0x48E7 if out else 0x4CDF, struct.pack(">H", bits))
        if name == "lea":
            # The word of a (pc) operand is relative to itself: it comes right behind the instruction.
            mode, reg, more = self.ea(args[0])
            return word(0x41C0 | int(args[1][1]) << 9 | mode << 3 | reg, more)
        if name == "suba":
            mode, reg, more = self.ea(args[0])
            return word(0x91C0 | int(args[1][1]) << 9 | mode << 3 | reg, more)
        if name == "add":
            mode, reg, more = self.ea(args[1])
            return word(0xD180 | int(args[0][1]) << 9 | mode << 3 | reg, more)
        if name == "move":
            mode, reg, more = self.ea(args[0], n)
            to, place, behind = self.ea(args[1], n)
            return word({1: 0x1000, 2: 0x3000, 4: 0x2000}[n] | place << 9 | to << 6 | mode << 3 | reg, more, behind)
        sys.exit(f"unknown: {name} {args}")


def assemble(show):
    marks = {}
    for last in (False, False, True):
        # The sizes are the same in every turn, only the places of the labels aren't known in the first one.
        w = Words(marks)
        places = {}
        for line in PROGRAM.splitlines():
            code = line.split(";")[0].rstrip()
            label, code = re.match(r"(?:(\w+):)?\s*(.*)", code).groups()
            if label:
                places[label] = len(w.out)
            if not code:
                continue
            name, _, rest = code.partition(" ")
            args = [rest.strip()] if name == "dc.s" else [a.strip() for a in re.split(r",(?![^(]*\))", rest)]
            w.at = len(w.out)
            made = w.line(name, args)
            if show and last:
                print(f"{w.at:04x} {made[:8].hex():16} {line}")
            w.out += made
        marks = places
    return bytes(w.out)


if __name__ == "__main__":
    rom = assemble("--list" in sys.argv)
    out = pathlib.Path(__file__).parents[2] / "crates/a500/src/driver.bin"
    out.write_bytes(rom)
    print(f"{len(rom)} bytes")
