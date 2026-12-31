#!/usr/bin/env python3
"""The kernel's USB driver (crates/kernel/src/xhci.rs, usb.rs) with everything above it up to the files, against the USB controller and the
sticks, hubs and keyboards that QEMU has, and made-up controllers (usb_pads.py). QEMU's Raspberry Pi has no USB, so this is a small kernel of its own (crates/usb-check).

Arguments: names of single tests, -v shows everything that is said. QEMU shows nothing of caches, cables and real speeds.
"""
import concurrent.futures
import json
import os
import pathlib
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time

import usb_pads

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = "aarch64-unknown-none"
VERBOSE = "-v" in sys.argv


def build():
    flags = f"-C target-cpu=cortex-a72 --remap-path-prefix={pathlib.Path.home()}=/home/user"
    subprocess.run(["cargo", "build", "--quiet", "--release", "--locked", "--manifest-path", ROOT / "crates/usb-check/Cargo.toml",
                    "--target-dir", ROOT / "target", "--target", TARGET], check=True,
                   env=os.environ | {"CARGO_TARGET_AARCH64_UNKNOWN_NONE_RUSTFLAGS": flags})
    return ROOT / f"target/{TARGET}/release/luneo-beam-usb-check"


def run(*command):
    done = subprocess.run([str(c) for c in command], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=os.environ | {"MTOOLS_SKIP_CHECK": "1"})
    return done.returncode, done.stdout


def content(seed, size):
    """The same as `byte` in crates/usb-check."""
    return bytes(((i * 167 + seed * 31) ^ (i >> 9)) & 0xFF for i in range(size))


def hashed(data):
    value = 0xCBF29CE484222325
    for b in data:
        value = (value ^ b) * 0x100000001B3 & (1 << 64) - 1
    return f"{value:016x}"


OLD = content(1, 3_000_001)
OLD_SUM = hashed(OLD)


class Rig:
    all = []

    def __init__(self, kernel, folder, controller, devices):
        self.folder, self.log, self.new = folder, [], threading.Condition()
        path = f"{folder}/qmp"
        Rig.all.append(self)
        self.qemu = subprocess.Popen(
            ["qemu-system-aarch64", "-M", "virt,highmem=off", "-cpu", "cortex-a72", "-m", "512", "-display", "none", "-monitor", "none", "-serial", "stdio",
             "-nic", "none", "-kernel", kernel, "-device", controller, "-qmp", f"unix:{path},server=on,wait=off", *devices, *os.environ.get("QEMU_MORE", "").split()],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        threading.Thread(target=self.read, daemon=True).start()
        self.monitor = socket.socket(socket.AF_UNIX)
        for _ in range(100):
            try:
                self.monitor.connect(path)
                break
            except OSError:
                time.sleep(0.05)
        self.answers = self.monitor.makefile()
        self.answers.readline()
        self.qmp("qmp_capabilities")
        self.expect("ready")

    def read(self):
        for line in self.qemu.stdout:
            line = line.decode(errors="replace").rstrip()
            if VERBOSE:
                print("   ", line)
            with self.new:
                self.log.append(line)
                self.new.notify()

    def qmp(self, command, **arguments):
        self.monitor.sendall(json.dumps({"execute": command, "arguments": arguments}).encode() + b"\n")
        while "return" not in (answer := json.loads(self.answers.readline())):
            assert "error" not in answer, answer
        return answer["return"]

    def expect(self, pattern, seconds=30, since=0):
        end = time.monotonic() + seconds
        with self.new:
            while True:
                for i, line in enumerate(self.log[since:]):
                    if found := re.search(pattern, line):
                        self.at = since + i + 1
                        return found
                left = end - time.monotonic()
                if left <= 0 or not self.new.wait(left) and time.monotonic() >= end:
                    raise AssertionError(f"no {pattern!r} in\n" + "\n".join(self.log[-60:]))

    def say(self, *words):
        since = len(self.log)
        self.qemu.stdin.write(("|".join(map(str, words)) + "\n").encode())
        self.qemu.stdin.flush()
        return lambda seconds=60: self.expect(re.escape("= " + "|".join(map(str, words))) + r" -> (Ok|Err)\(\"(.*)\"\)", seconds, since).groups()

    def ask(self, *words):
        return self.say(*words)()

    def plug(self, name, image, port=None, kind="usb-storage", **more):
        # A drive once added stays when its device goes.
        node = f"{name}-{len(self.log)}"
        self.qmp("blockdev-add", driver="raw", **{"node-name": node}, file={"driver": "file", "filename": str(image)})
        self.qmp("device_add", driver=kind, id=name, drive=node, **({"port": port} if port else {}), **more)
        return node

    def pull(self, name):
        self.qmp("device_del", id=name)

    def forget(self, node):
        """Close an image. QEMU lets go of it a moment after the device has gone."""
        end = time.monotonic() + 10
        while True:
            try:
                return self.qmp("blockdev-del", **{"node-name": node})
            except AssertionError as e:
                if "is in use" not in str(e) or time.monotonic() > end:
                    raise
            time.sleep(0.1)

    def end(self):
        assert self.qemu.poll() is None, "it ended by itself:\n" + "\n".join(self.log[-40:])
        self.qemu.kill()
        self.qemu.wait()
        bad = [line for line in self.log if "panicked" in line or "attempt" in line]
        assert not bad, bad


def stick(folder, name, label, fat=32, megabytes=64):
    path = f"{folder}/{name}.img"
    with open(path, "wb") as f:
        f.truncate(megabytes << 20)
    code, out = run("mkfs.fat", "-F", fat, "-s", 1 if fat == 32 else 4, "-n", label, path)
    assert code == 0, out
    with open(f"{folder}/old", "wb") as f:
        f.write(OLD)
    code, out = run("mcopy", "-i", path, f"{folder}/old", "::/old.bin")
    assert code == 0, out
    return path


def holds(image, name, data):
    code, out = run("mtype", "-i", image, f"::/{name}")
    assert code == 0 and out == data, f"{name}: {code}, {len(out)} bytes"
    code, out = run("fsck.fat", "-n", image)
    assert code == 0, out.decode()


def everything(rig, image, name, speed):
    """Reads, writes, ejects, and looks at the image from outside."""
    assert speed in rig.ask("plugged")[1]
    assert rig.ask("ls", name, "/")[1] == "old.bin"
    ok, said = rig.ask("sum", name, "/old.bin")
    assert ok == "Ok" and said.startswith(OLD_SUM), said
    ok, wrote = rig.ask("write", name, "/new file.bin", 2_000_003, 7)
    assert ok == "Ok", wrote
    assert rig.ask("eject", name) == ("Ok", name)
    holds(image, "new file.bin", content(7, 2_000_003))
    return f"read {said.split(', ')[-1]}, wrote {wrote.split(', ')[-1]}"


def superspeed(kernel, folder):
    rig = Rig(kernel, folder, "qemu-xhci,p2=4,p3=4", [])
    image = stick(folder, "a", "BLUE")
    rig.plug("a", image)
    rig.expect("notice: /usb/BLUE is there")
    said = everything(rig, image, "BLUE", "5 Gbit/s")
    rig.end()
    return said


def high(kernel, folder):
    rig = Rig(kernel, folder, "qemu-xhci,p2=8,p3=1", [])
    image = stick(folder, "a", "BLACK")
    rig.plug("a", image, port="4")
    rig.expect("notice: /usb/BLACK is there")
    said = everything(rig, image, "BLACK", "480 Mbit/s")
    rig.end()
    return said


def hub(kernel, folder):
    """A slow stick and a keyboard behind a hub: the keyboard is heard while the stick is busy."""
    rig = Rig(kernel, folder, "qemu-xhci,p2=4,p3=4", ["-device", "usb-hub,port=1", "-device", "usb-kbd,port=1.1"])
    rig.expect("keys from: Some", 20)
    image = stick(folder, "a", "SLOW", 16, 32)
    rig.plug("a", image, port="1.2")
    rig.expect("notice: /usb/SLOW is there")
    read = rig.say("sum", "SLOW", "/old.bin")
    before = len(rig.log)
    for key in "abc":
        rig.qmp("send-key", keys=[{"type": "qcode", "data": key}])
        rig.expect(rf"key: .*{key.upper()}|key: Char\('{key}'\) true|key: .* true", 5, before)
        before = rig.at
    assert read()[1].startswith(OLD_SUM)
    plugged = rig.ask("plugged")[1]
    assert "keyboard: true" in plugged and "storage: true" in plugged, plugged
    said = everything(rig, image, "SLOW", "12 Mbit/s")
    rig.end()
    return said


def mouse(kernel, folder):
    """A mouse alone, with its buttons and its wheel, beside a keyboard."""
    rig = Rig(kernel, folder, "qemu-xhci,p2=4,p3=4", ["-device", "usb-kbd,port=1", "-device", "usb-mouse,port=2"])
    rig.expect("has a mouse", 20)
    time.sleep(0.5)
    move = lambda axis, value: {"type": "rel", "data": {"axis": axis, "value": value}}
    press = lambda button, down: {"type": "btn", "data": {"button": button, "down": down}}
    before = len(rig.log)
    rig.qmp("input-send-event", events=[move("x", 5), move("y", -3)])
    rig.expect("mouse: 5 -3 0", 5, before)
    for button, name in [("left", 0), ("right", 1), ("middle", 2)]:
        for down in [True, False]:
            before = len(rig.log)
            rig.qmp("input-send-event", events=[press(button, down)])
            rig.expect(rf"key: Button\({name}\) {str(down).lower()}", 5, before)
    before = len(rig.log)
    rig.qmp("input-send-event", events=[press("wheel-up", True)])
    rig.qmp("input-send-event", events=[press("wheel-up", False)])
    rig.expect("mouse: 0 0 1", 5, before)
    assert not [line for line in rig.log if "unknown report" in line], rig.log
    # What the self test after the start tells.
    plugged = rig.ask("plugged")[1]
    assert re.findall(r"keyboard: (\w+), mouse: (\w+)", plugged) == [("true", "false"), ("false", "true")], plugged
    rig.end()


def early(kernel, folder):
    """A key that goes down before anybody listens to its keyboard counts, once, and never stays down."""
    rig = Rig(kernel, folder, "qemu-xhci,p2=4,p3=4", ["-device", "usb-hub,port=1", "-device", "usb-mouse,port=1.1"])
    rig.expect("has a mouse", 20)
    held = lambda down: rig.qmp("input-send-event", events=[{"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": "a"}}}])
    asked = missed = n = 0
    while n < 8:
        since = len(rig.log)
        rig.qmp("device_add", driver="usb-kbd", id=f"k{n}", port="1.2")
        # The reset of its port forgets what was held, so it is pressed again and again until the keyboard is there.
        while not any("keyboard ready" in line for line in rig.log[since:]):
            held(True)
            time.sleep(0.001 * (n + 1))
        time.sleep(0.3)
        held(False)
        time.sleep(0.2)
        # On a busy computer the news of it may take longer.
        if any("key: Keyboard(4) true" in line for line in rig.log[since:]):
            rig.expect(r"key: Keyboard\(4\) false", since=since)
            time.sleep(0.1)
        said = [line.split()[-1] for line in rig.log[since:] if "key: Keyboard(4)" in line]
        rig.pull(f"k{n}")
        rig.expect("usb: slot .* gone", since=since)
        time.sleep(0.5)
        # On a busy or slow computer this may not have pressed it at all between the reset and the keyboard. If keys got lost, it would be so each time.
        if not said and missed < 16:
            missed += 1
            continue
        assert said.count("true") == 1 and said[-1] == "false", rig.log[since:]
        asked += any("was held already" in line for line in rig.log[since:])
        n += 1
    rig.end()
    return f"asked for in {asked} of 8, not pressed in time {missed} times"


def disk_first(kernel, folder):
    """While the start waits for its disk, one at the controller itself comes before the keyboards behind a hub that are not open yet."""
    keyboards = [w for n in range(1, 8) for w in ("-device", f"usb-kbd,port=1.{n}")]
    image = stick(folder, "a", "SYSTEM")
    said = []
    for wanted in (False, True):
        rig = Rig(kernel, folder, "qemu-xhci,p2=4,p3=4", ["-device", "usb-hub,port=1,ports=8", *keyboards])
        if wanted:
            assert rig.ask("want disk") == ("Ok", "yes")
        # It comes when the ports of the hub are looked at, one after the other.
        rig.expect("keyboard ready", 20)
        rig.plug("a", image)
        rig.expect("notice: /usb/SYSTEM is there")
        rig.expect("all known")
        there = next(i for i, line in enumerate(rig.log) if "/usb/SYSTEM is there" in line)
        ready = [i for i, line in enumerate(rig.log) if "keyboard ready" in line]
        assert len(ready) == 7, rig.log
        said.append(sum(i < there for i in ready))
        rig.end()
    assert said[0] == 7 and said[1] < 7, said
    return f"after {said[1]} keyboards instead of {said[0]}"


def several(kernel, folder):
    """Four sticks at once, two with the same name, all busy, and one with another file system."""
    rig = Rig(kernel, folder, "qemu-xhci,p2=8,p3=8", [])
    images = [stick(folder, n, label) for n, label in [("a", "ONE"), ("b", "TWO"), ("c", "ONE")]]
    other = f"{folder}/x.img"
    with open(other, "wb") as f:
        f.truncate(1 << 20)
        f.seek(3)
        f.write(b"NTFS    ")
    for i, image in enumerate([*images, other]):
        rig.plug(f"s{i}", image)
        rig.expect("notice: .*", since=rig.at)
    names = ["ONE", "TWO", "ONE 2"]
    infos = rig.ask("infos")[1].split(";")
    assert [i.split("|")[0] for i in infos] == [*names, ""] and infos[3].endswith("NTFS: can't be read yet"), infos
    jobs = [rig.say("sum", n, "/old.bin") for n in names] + [rig.say("write", n, "/new.bin", 1_000_000 + i, i) for i, n in enumerate(names)]
    for i, job in enumerate(jobs):
        ok, said = job()
        assert ok == "Ok" and (i > 2 or said.startswith(OLD_SUM)), said
    for i, (n, image) in enumerate(zip(names, images)):
        assert rig.ask("eject", n) == ("Ok", n)
        holds(image, "new.bin", content(i, 1_000_000 + i))
    rig.end()


def exfat(kernel, folder):
    """A stick with exFAT, written here and read by code that has nothing to do with USB; pulled out in the middle, too."""
    subprocess.run(["cargo", "build", "--quiet", "--release", "--locked", "-p", "luneo-beam-files", "--example", "volume"], check=True, cwd=ROOT)
    rig = Rig(kernel, folder, "qemu-xhci,p2=4,p3=4", [])
    image = f"{folder}/a.img"
    with open(image, "wb") as f:
        f.truncate(300 << 20)
    code, out = run("mkfs.exfat", "-L", "LARGE", image)
    assert code == 0, out
    for i in range(3):
        node = rig.plug("a", image)
        rig.expect("notice: /usb/LARGE is there", since=rig.at if i else 0)
        sums = {}
        for n, size in enumerate([30_000_001, 700, 1]):
            ok, wrote = rig.ask("write", "LARGE", f"/{i} {n}.bin", size, n)
            assert ok == "Ok", wrote
            sums[f"/{i} {n}.bin"] = hashed(content(n, size))
        ok, said = rig.ask("sum", "LARGE", f"/{i} 0.bin")
        assert ok == "Ok" and said.startswith(sums[f"/{i} 0.bin"]), said
        if i == 1:
            job = rig.say("write", "LARGE", "/cut.bin", 90_000_000, 5)
            time.sleep(0.2)
            since = len(rig.log)
            rig.pull("a")
            assert job()[0] == "Err"
            rig.expect("usb: slot .* gone", since=since)
            time.sleep(1)
        else:
            assert rig.ask("eject", "LARGE") == ("Ok", "LARGE")
            since = len(rig.log)
            rig.pull("a")
            rig.expect("usb: slot .* gone", since=since)
            code, out = run("fsck.exfat", "-n", image)
            assert code == 0 and b": clean." in out, out.decode()
        code, out = run(ROOT / "target/release/examples/volume", image, "sums")
        found = {line.rsplit(" ", 3)[0]: line.rsplit(" ", 1)[1] for line in out.decode().splitlines()}
        assert code == 0 and all(found[name] == value for name, value in sums.items()), out.decode()
        rig.forget(node)
    rig.end()
    return f"read {said.split(', ')[-1]}"


def partition(image, out, which=0, count=1):
    """A partition of an image that has so many, as a file of its own with the same holes."""
    with open(image, "rb") as f, open(out, "wb") as to:
        first = f.read(512)
        assert first[510:] == b"\x55\xaa" and first[446 + count * 16:510] == bytes(64 - count * 16), f"no table with {count} of them"
        start, size = (int.from_bytes(first[at:at + 4], "little") * 512 for at in (454 + which * 16, 458 + which * 16))
        to.truncate(size)
        at = start
        while at < start + size:
            try:
                at = os.lseek(f.fileno(), at, os.SEEK_DATA)
            except OSError:
                break
            end = min(os.lseek(f.fileno(), at, os.SEEK_HOLE), start + size)
            f.seek(at)
            to.seek(at - start)
            while at < end:
                piece = f.read(min(1 << 20, end - at))
                to.write(piece)
                at += len(piece)
    return out


def formatted(kernel, folder):
    """Large and small ones are formatted, and used by others."""
    rig = Rig(kernel, folder, "qemu-xhci,p2=4,p3=4", [])
    said = []
    for i, (kind, size) in enumerate([("fat32", 64 << 20), ("exfat", 64 << 20), ("system", 300 << 20), ("system", 2_000_398_934_016), ("fat32", 31 << 30), ("exfat", 2_000_398_934_016), ("fat32", 2_000_398_934_016), ("exfat", 4 << 40)]):
        image = f"{folder}/f{i}.img"
        with open(image, "wb") as f:
            f.truncate(size)
        since = len(rig.log)
        node = rig.plug(f"f{i}", image)
        rig.expect("notice: USB: no file system", since=since)
        number = rig.ask("media")[1].split("|")[0]
        ok, name = rig.say("format", number, kind, f"DISK{i}")(200)
        assert ok == "Ok" and name.startswith(f"DISK{i},"), name
        said.append(name.split(", ")[1])
        ok, wrote = rig.ask("write", f"DISK{i}", "/a new file.bin", 3_000_000, i)
        assert ok == "Ok", wrote
        assert rig.ask("eject", f"DISK{i}")[0] == "Ok"
        rig.pull(f"f{i}")
        rig.expect("usb: slot .* gone", since=since)
        code, table = run("sfdisk", "--dump", image)
        kinds = {"fat32": "c", "exfat": "7", "system": "c7"}[kind]
        found = re.findall(r"start= *(\d+), size= *(\d+), type=(\w)", table.decode())
        assert code == 0 and b"label: dos" in table and "".join(f[2] for f in found) == kinds and all(int(f[0]) % 8192 == 0 for f in found), table.decode()
        if kind == "system":
            code, out = run("fsck.fat", "-n", partition(image, f"{folder}/part", 0, 2))
            assert code == 0 and b"FATs differ" not in out, out.decode()
            os.remove(f"{folder}/part")
        part = partition(image, f"{folder}/part", len(kinds) - 1, len(kinds))
        if kind == "fat32":
            holds(part, "a new file.bin", content(i, 3_000_000))
        else:
            code, out = run("fsck.exfat", "-n", part)
            assert code == 0 and b": clean." in out and b"files 1" in out, out.decode()
        os.remove(part)
        rig.forget(node)
        os.remove(image)
    rig.end()
    return ", ".join(said)


def pulled(kernel, folder):
    """Pulled out while it is read and written, again and again. The other one doesn't notice, and nothing goes to the wrong one."""
    rig = Rig(kernel, folder, "qemu-xhci,p2=8,p3=8", [])
    a, b = stick(folder, "a", "GONE"), stick(folder, "b", "STAYS")
    rig.plug("b", b)
    rig.expect("notice: /usb/STAYS is there")
    for i in range(6):
        node = rig.plug("a", a)
        rig.expect("notice: /usb/GONE is there", since=rig.at)
        jobs = [rig.say("write", "GONE", f"/{i}.bin", 40_000_000, i), rig.say("sum", "STAYS", "/old.bin")]
        time.sleep(0.05 * i)
        since = len(rig.log)
        rig.pull("a")
        ok, said = jobs[0]()
        assert ok == "Err" and ("Gone" in said or "no such volume" in said), said
        assert jobs[1]()[1].startswith(OLD_SUM)
        rig.expect("usb: slot .* gone", since=since)
        for _ in range(50):
            try:
                rig.forget(node)
                break
            except AssertionError:
                time.sleep(0.1)
    # Whatever was lost, the rest is whole.
    code, out = run("mtype", "-i", a, "::/old.bin")
    assert out == OLD
    code, out = run("fsck.fat", "-n", b)
    assert code == 0, out.decode()
    rig.end()


# As in crates/usb/src/pad.rs
A, B, X, Y = 1 << 4, 1 << 5, 1 << 6, 1 << 7
GUIDE = 1 << 14
# Three bytes that never change, two axes, ten buttons
LIKE_SNES = bytes.fromhex("0501 0904 a101 a102 14 7508 9503 8101 26ff00 9502 0930 0931 8102 7504 9501 8101 2501 950a 0509 1901 290a 7501 8102 950a 8101 c0c0")
# The same twice, under the ids 1 and 2
TWIN = b"".join(bytes.fromhex(f"0501 0904 a101 85{n} 0930 0931 1500 26ff00 7508 9502 8102 0509 1901 290c 2501 7501 950c 8102 9504 8101 c0") for n in ("01", "02"))
SNES_REST = [1, 128, 128, 127, 127, 0, 0, 0]


class Pads(Rig):
    """Made-up controllers can be plugged in at the ports 1 to 4."""

    def __init__(self, kernel, folder):
        super().__init__(kernel, folder, "qemu-xhci,p2=4,p3=4", [])
        self.count = 0

    def put(self, pad, port, players=(0,)):
        """Plugs it in; who is to be told as whose."""
        self.count += 1
        pad.node, pad.name = f"line{self.count}", f"pad{self.count}"
        since = len(self.log)
        self.qmp("chardev-add", id=pad.node, backend={"type": "socket", "data": {"addr": {"type": "unix", "data": {"path": pad.path}}, "server": False}})
        self.qmp("device_add", driver="usb-redir", id=pad.name, chardev=pad.node, port=str(port))
        for player in players:
            wanted = "None" if player is None else rf"Some\({player}\)"
            self.expect(rf"controller, player {wanted}$", 20, since)
            since = self.at
        return pad

    def take(self, pad):
        since = len(self.log)
        self.qmp("device_del", id=pad.name)
        self.expect("usb: slot .* gone", 20, since)
        pad.close()

    def holds(self, player, buttons, act):
        since = len(self.log)
        act()
        self.expect(rf"player {player} holds {buttons:#x}$", 10, since)

    def never(self, pattern, seconds=0.5, since=0):
        time.sleep(seconds)
        assert not (found := [line for line in self.log[since:] if re.search(pattern, line)]), found


def xbox(low=0, guide=None):
    """What an Xbox One controller sends."""
    return [7, 0x20, 1, 2, guide, 0x5B] if guide is not None else [0x20, 0, 1, 14, low, *[0] * 13]


def two(kernel, folder):
    """Two controllers of different makers, each one's buttons for its player. Who is pulled out and put back has the old place, a third one has to wait."""
    rig = Pads(kernel, folder)
    new_xbox = lambda: usb_pads.Device(folder, "x", (0x045E, 0x0B12), usb_pads.XBOX_ONE)
    new_switch = lambda: usb_pads.Switch(folder, "s")
    first, second = rig.put(new_xbox(), 1), rig.put(new_switch(), 2, [1])
    first.wait(lambda d: len(d.told) >= 3)
    # Greeted step by step, then the light of the second player.
    second.wait(lambda d: d.started and d.told[-1][10:] == b"\x30\x02")

    def both(first, second):
        rig.holds(0, A, lambda: first.say(*xbox(0x10)))
        rig.holds(1, A | X, lambda: second.state(right=5))
        rig.holds(1, GUIDE, lambda: second.state(middle=0x10))
        rig.holds(1, 0, second.state)
        rig.holds(0, A | GUIDE, lambda: first.say(*xbox(guide=1)))
        rig.holds(0, A, lambda: first.say(*xbox(guide=0)))
        rig.holds(0, 0, lambda: first.say(*xbox()))

    both(first, second)
    assert re.findall(r'pad: \\?"([^"\\]*)', rig.ask("plugged")[1]) == ["Xbox One", "Switch"], rig.ask("plugged")[1]
    rig.take(first)
    rig.holds(1, A, lambda: second.state(right=4))
    # Another one takes the place that is free; the first one waits then until that one goes and a button is pressed.
    third = rig.put(usb_pads.Device(folder, "n", (0x0079, 0x0011), report=LIKE_SNES, packet=8), 3)
    first = rig.put(new_xbox(), 1, [None])
    since = len(rig.log)
    first.say(*xbox(0x10))
    rig.never("holds", since=since)
    first.say(*xbox())
    rig.holds(0, B, lambda: third.say(*SNES_REST[:5], 0x20, 0, 0))
    rig.take(third)
    first.say(*xbox())
    rig.holds(0, Y, lambda: first.say(*xbox(0x80)))
    first.say(*xbox())
    second.state()
    # Both out, and back in the other order and in other sockets.
    rig.take(first)
    rig.take(second)
    second = rig.put(new_switch(), 4, [1])
    first = rig.put(new_xbox(), 3)
    second.wait(lambda d: d.started)
    both(first, second)
    rig.end()


def page(kernel, folder):
    """What the page that shows the controllers has to say: every press, how far a stick and a trigger are, and that one was gone."""
    rig = Pads(kernel, folder)
    new = lambda: usb_pads.Device(folder, "x", (0x045E, 0x0B12), usb_pads.XBOX_ONE)
    pad = rig.put(new(), 1)
    pad.wait(lambda d: len(d.told) >= 3)

    def says(pattern, act):
        since = len(rig.log)
        act()
        rig.expect(rf"page 0: {pattern}", 10, since)

    def state(low=0, high=0, left=0, x=0, y=0):
        return [0x20, 0, 1, 14, low, high, *left.to_bytes(2, "little"), 0, 0, *x.to_bytes(2, "little", signed=True), *y.to_bytes(2, "little", signed=True), 0, 0, 0, 0]

    presses = lambda a, lt=0: rf"presses \[0, 0, 0, 0, {a}, 0, 0, 0, 0, 0, {lt}, .*\]"
    says(presses(1), lambda: pad.say(*state(0x10)))
    pad.say(*state())
    says(presses(2), lambda: pad.say(*state(0x10)))
    pad.say(*state())
    # A stick half way is a direction, a trigger with more than a quarter of its way is a button.
    says(presses(2, 1) + r", sticks 16384 -1 0 -1, counts as 0x8, triggers \[128, 0\], gone false, came back 0", lambda: pad.say(*state(left=512, x=16384)))
    says(presses(2, 1) + ", .*gone true", lambda: rig.take(pad))
    pad = rig.put(new(), 1)
    pad.wait(lambda d: len(d.told) >= 3)
    says(presses(3, 1) + ", .*gone false, came back 1", lambda: pad.say(*state(0x10)))
    rig.end()


def alike(kernel, folder):
    """Two of a kind are told apart by their sockets; and two in one plug."""
    rig = Pads(kernel, folder)
    new = lambda: usb_pads.Device(folder, "n", (0x081F, 0xE401), report=LIKE_SNES, packet=8)
    pads = [rig.put(new(), 1), rig.put(new(), 2, [1])]
    [rig.take(pad) for pad in pads]
    second, first = rig.put(new(), 2, [1]), rig.put(new(), 1)
    rig.holds(0, A, lambda: first.say(*SNES_REST[:5], 0x40, 0, 0))
    rig.holds(1, X, lambda: second.say(*SNES_REST[:5], 0x80, 0, 0))
    rig.take(first)
    rig.take(second)
    # The second of these counts when it is used: nobody can tell whether there is one.
    twin = rig.put(usb_pads.Device(folder, "t", (0x0810, 0x0001), report=TWIN, packet=8), 1, [0, None])
    twin.say(2, 127, 127, 0, 0)
    twin.say(1, 127, 127, 0, 0)
    rig.never("controller, player 1$")
    rig.holds(1, A, lambda: twin.say(2, 127, 127, 4, 0))
    rig.holds(0, B, lambda: twin.say(1, 127, 127, 2, 0))
    rig.end()


def broken(kernel, folder):
    """Controllers that say nonsense, or nothing. One beside them plays on."""
    rig = Pads(kernel, folder)
    good = rig.put(usb_pads.Device(folder, "g", (0x045E, 0x028E), usb_pads.XBOX_360, packet=32), 1)
    good.wait(lambda d: d.told[-1:] == [bytes([1, 3, 6])])
    plays = lambda: [rig.holds(0, held, lambda held=held: good.say(0, 20, 0, 0x10 if held else 0, *[0] * 16)) for held in (A, 0)]
    plays()
    # It is spoken to again and again, and that costs nobody anything.
    deaf = rig.put(usb_pads.Switch(folder, "d", is_deaf=True), 2, [1])
    deaf.wait(lambda d: len(d.told) >= 12)
    plays()
    # Reports of all lengths, also longer than the packets that it announced
    for length in [0, 1, 2, 5, 11, 12, 13, 63, 64]:
        deaf.say(*([0x30] + [0xFF] * 63)[:length])
    plays()
    rig.take(deaf)
    # Cut in the middle of an item, longer than it is, endless numbers, and none at all
    huge = bytes.fromhex("0501 0905 a101 0509 1901 2aff7f 27ffffff7f 77ffffffff 97ffffffff 8102 c0")
    for i, (report, size) in enumerate([(LIKE_SNES[:25], None), (LIKE_SNES, 900), (LIKE_SNES[:40], 71), (huge, None), (b"", None), (b"\xff" * 64, None)]):
        since = len(rig.log)
        bad = rig.put(usb_pads.Device(folder, f"b{i}", (0x0079, 0x0011), report=report, size=size, packet=8), 3, [])
        rig.expect("usb: slot .*interface 0", 20, since)
        time.sleep(0.7)
        if bad.listening:
            for length in [0, 1, 3, 7, 8]:
                bad.say(*[0xFF] * length)
        plays()
        rig.take(bad)
    rig.end()


def shy(kernel, folder):
    """The receiver of a controller by radio wants to be asked for its texts first, or it is never one."""
    rig = Pads(kernel, folder)
    pad = rig.put(usb_pads.Shy(folder, "y"), 1)
    assert not pad.refused, pad.refused
    rig.holds(0, A, lambda: pad.say(0, 20, 0, 0x10, *[0] * 16))
    assert any('calls itself "Made up Shy Wireless Controller"' in line for line in rig.log), rig.log[-20:]
    rig.end()


# These need a QEMU that was built with usbredir.
PADS = [two, page, alike, shy, broken]
TESTS = [superspeed, high, hub, mouse, early, disk_first, several, exfat, formatted, pulled, *PADS]


def main():
    names = [a for a in sys.argv[1:] if a != "-v"]
    if unknown := set(names) - {t.__name__ for t in TESTS}:
        sys.exit(f"no test {', '.join(sorted(unknown))}; there are {', '.join(t.__name__ for t in TESTS)}")
    wanted = [t for t in TESTS if not names or t.__name__ in names]
    if any(t in PADS for t in wanted) and run("qemu-system-aarch64", "-device", "usb-redir,help")[0]:
        print("NOT TESTED: " + ", ".join(t.__name__ for t in PADS) + " (this QEMU has no usb-redir)", flush=True)
        wanted = [t for t in wanted if t not in PADS]
    kernel = build()

    def one(test):
        with tempfile.TemporaryDirectory(prefix="usb-", dir=os.environ.get("TMPDIR")) as folder:
            start = time.monotonic()
            try:
                said = test(kernel, folder)
                print(f"ok     {test.__name__} ({time.monotonic() - start:.0f} s){', ' + said if said else ''}", flush=True)
                return True
            except Exception as e:  # noqa: BLE001
                print(f"FAILED {test.__name__}: {type(e).__name__} {e}", flush=True)
                return False
            finally:
                for rig in Rig.all:
                    if rig.folder == folder:
                        rig.qemu.kill()

    with concurrent.futures.ThreadPoolExecutor(1 if VERBOSE else 3) as pool:
        results = list(pool.map(one, wanted))
    sys.exit(0 if all(results) else 1)


if __name__ == "__main__":
    main()
