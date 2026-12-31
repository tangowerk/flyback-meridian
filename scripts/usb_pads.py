"""Made-up game controllers for scripts/usb-qemu-test.py: USB devices that QEMU reaches through a socket (its device usb-redir). The protocol is the
one of usbredirproto.h, as far as it takes a device with interrupt endpoints.
"""
import os
import socket
import struct
import threading

HELLO, CONNECT, RESET, INTERFACES, ENDPOINTS = 0, 1, 3, 4, 5
SET_CONFIGURATION, GET_CONFIGURATION, CONFIGURATION, SET_ALT, GET_ALT, ALT = 6, 7, 8, 9, 10, 11
START_INTERRUPT, STOP_INTERRUPT, INTERRUPT_STATUS = 15, 16, 17
CONTROL, INTERRUPT = 100, 103
STALL = 4
# The device's version, the packets' sizes with the endpoints, and long numbers for all that follows the greeting. QEMU wants them for xHCI.
ABILITIES = 1 << 1 | 1 << 4 | 1 << 5 | 1 << 6

HID, XBOX_360, XBOX_ONE = (3, 0, 0), (0xFF, 0x5D, 1), (0xFF, 0x47, 0xD0)


class Device:
    """`about`: class, subclass and protocol of its interface; `report`: its report descriptor; `size`: what it says that this is long."""

    def __init__(self, folder, name, ids, about=HID, report=b"", size=None, packet=64):
        self.ids, self.about, self.report, self.packet = ids, about, report, packet
        self.size = len(report) if size is None else size
        # What was sent to it.
        self.told, self.new, self.listening = [], threading.Condition(), False
        self.socket = socket.socket(socket.AF_UNIX)
        self.path = f"{folder}/{name}-{id(self)}"
        self.socket.bind(self.path)
        self.socket.listen()
        self.line = None
        threading.Thread(target=self.serve, daemon=True).start()

    def configuration(self):
        hid = b"" if self.about[0] != 3 else struct.pack("<BBHBBBH", 9, 0x21, 0x111, 0, 1, 0x22, self.size)
        ends = b"".join(struct.pack("<BBBBHB", 7, 5, address, 3, self.packet, 4) for address in (0x81, 0x02))
        rest = struct.pack("<BBBBBBBBB", 9, 4, 0, 0, 2, *self.about, 0) + hid + ends
        return struct.pack("<BBHBBBBB", 9, 2, 9 + len(rest), 1, 1, 0, 0x80, 250) + rest

    def descriptor(self, value, interface):
        if interface:
            return self.report if value >> 8 == 0x22 else None
        if value >> 8 == 1:
            return struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, *([0xFF] * 3 if self.about[0] == 0xFF else [0] * 3), 64, *self.ids, 0x100, 0, 0, 0, 1)
        return self.configuration() if value >> 8 == 2 else None

    def send(self, kind, body, number=0):
        self.line.sendall(struct.pack("<III" if kind == HELLO else "<IIQ", kind, len(body), number) + body)

    def tell_endpoints(self):
        first = lambda *values: bytes(values) + bytes(32 - len(values))
        self.send(INTERFACES, struct.pack("<I", 1) + first(0) + b"".join(map(first, self.about)))
        kinds, intervals, sizes = [255] * 32, [0] * 32, [0] * 32
        # Those that send are in the second half.
        for at, kind in ((0, 0), (16, 0), (2, 3), (17, 3)):
            kinds[at], intervals[at], sizes[at] = kind, 4, self.packet if kind else 64
        self.send(ENDPOINTS, bytes(kinds) + bytes(intervals) + bytes(32) + struct.pack("<32H", *sizes))

    def serve(self):
        try:
            self.line = self.socket.accept()[0]
            self.send(HELLO, b"made up".ljust(64, b"\0") + struct.pack("<I", ABILITIES))
            read = self.line.makefile("rb").read
            form = "<III"
            while len(head := read(struct.calcsize(form))) == struct.calcsize(form):
                kind, length, number = struct.unpack(form, head)
                form = "<IIQ"
                self.answer(kind, read(length), number)
        except OSError:
            pass  # pulled out

    def answer(self, kind, body, number):
        if kind == HELLO:
            self.tell_endpoints()
            # At 12 Mbit/s
            self.send(CONNECT, struct.pack("<BBBBHHH", 1, 0, 0, 0, *self.ids, 0x100))
        elif kind == SET_CONFIGURATION:
            self.tell_endpoints()
            self.send(CONFIGURATION, bytes([0, body[0]]), number)
        elif kind == GET_CONFIGURATION:
            self.send(CONFIGURATION, b"\0\1", number)
        elif kind in (SET_ALT, GET_ALT):
            self.send(ALT, bytes([0, body[0], 0]), number)
        elif kind in (START_INTERRUPT, STOP_INTERRUPT):
            self.send(INTERRUPT_STATUS, bytes([0, body[0]]), number)
            with self.new:
                self.listening = kind == START_INTERRUPT
                self.new.notify_all()
        elif kind == CONTROL:
            end, request, direction, _, value, index, length = struct.unpack("<BBBBHHH", body[:10])
            data = self.descriptor(value, direction & 1) if (request, direction & 0x80) == (6, 0x80) else b"" if direction & 0x80 == 0 else None
            data, status = (b"", STALL) if data is None else (data[:length], 0)
            length = len(data) if direction & 0x80 else length
            self.send(CONTROL, struct.pack("<BBBBHHH", end, request, direction, status, value, index, length) + data, number)
        elif kind == INTERRUPT:
            self.send(INTERRUPT, struct.pack("<BBH", body[0], 0, len(body) - 4), number)
            with self.new:
                self.told.append(body[4:])
                self.new.notify_all()
            self.hear(body[4:])

    def hear(self, data):
        """Something was sent to it."""

    def wait(self, what):
        with self.new:
            assert self.new.wait_for(lambda: what(self), 20), f"{self.ids[0]:04x}:{self.ids[1]:04x} was told {[t.hex() for t in self.told]}"

    def say(self, *data):
        """A report."""
        self.wait(lambda d: d.listening)
        self.send(INTERRUPT, struct.pack("<BBH", 0x81, 0, len(data)) + bytes(data))

    def close(self):
        self.socket.close()
        if self.line:
            self.line.close()
        os.unlink(self.path)


class Shy(Device):
    """The receiver of a controller by radio (8BitDo): it is configured only after somebody has asked for its texts."""

    TEXTS = (b"\x09\x04", "Made up".encode("utf-16-le"), "Shy Wireless Controller".encode("utf-16-le"), "0815".encode("utf-16-le"))

    def __init__(self, folder, name):
        super().__init__(folder, name, (0x2DC8, 0x3106), XBOX_360, packet=32)
        self.asked, self.refused = set(), 0

    def descriptor(self, value, interface):
        if value >> 8 == 1 and not interface:
            return super().descriptor(value, interface)[:14] + bytes([1, 2, 3, 1])
        if value >> 8 == 3 and not interface and value & 255 < len(self.TEXTS):
            self.asked.add(value & 255)
            text = self.TEXTS[value & 255]
            return bytes([2 + len(text), 3]) + text
        return super().descriptor(value, interface)

    def answer(self, kind, body, number):
        # Its configuration's beginning may be read before. QEMU itself doesn't ask for anything.
        whole = kind == CONTROL and body[1:3] == bytes([6, 0x80]) and body[4:6] == b"\0\2" and int.from_bytes(body[8:10], "little") > 9
        if whole and len(self.asked) < len(self.TEXTS):
            self.refused += 1
            self.send(CONTROL, body[:3] + bytes([STALL]) + body[4:8] + bytes(2), number)
        else:
            super().answer(kind, body, number)


class Switch(Device):
    """It says nothing of its buttons before it was greeted. `is_deaf`: it never answers."""

    def __init__(self, folder, name, is_deaf=False):
        super().__init__(folder, name, (0x057E, 0x2009), report=bytes([5, 1, 9, 4, 0xA1, 1, 0xC0]))
        self.is_deaf, self.steps, self.started = is_deaf, [], False

    def hear(self, data):
        # What it says before anybody listens is lost. It must not wait here: this is who hears that somebody does.
        if self.is_deaf or not self.listening:
            return
        if data[0] == 0x80:
            # Asked twice, because the answer was late, counts once.
            if self.steps[-1:] != [data[1]]:
                self.steps.append(data[1])
            if data[1] in (2, 3):
                self.say(0x81, data[1], *[0] * 62)
        elif data[0] == 1 and data[10:12] == b"\x03\x30" and self.steps[-4:] == [2, 3, 2, 4]:
            self.started = True
            self.state()

    def state(self, right=0, middle=0, left=0):
        if self.started:
            self.say(0x30, 1, 0x8E, right, middle, left, 0, 8, 0x80, 0, 8, 0x80, *[0] * 52)
