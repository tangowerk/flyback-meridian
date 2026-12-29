#!/usr/bin/env python3
"""The kernel's USB driver (crates/kernel/src/xhci.rs, usb.rs) with everything above it up to the files, against the USB controller and the
sticks, hubs and keyboards that QEMU has. QEMU's Raspberry Pi has no USB, so this is a small kernel of its own (crates/usb-check).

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
        said = [line.split()[-1] for line in rig.log[since:] if "key: Keyboard(4)" in line]
        rig.pull(f"k{n}")
        rig.expect("usb: slot .* gone", since=since)
        time.sleep(0.5)
        # On a busy computer this may not have pressed it at all between the reset and the keyboard.
        if not said and missed < 3:
            missed += 1
            continue
        assert said.count("true") == 1 and said[-1] == "false", rig.log[since:]
        asked += any("was held already" in line for line in rig.log[since:])
        n += 1
    rig.end()
    return f"asked for in {asked} of 8"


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


def partition(image, out):
    """The one partition of an image, as a file of its own with the same holes."""
    with open(image, "rb") as f, open(out, "wb") as to:
        first = f.read(512)
        assert first[510:] == b"\x55\xaa" and first[462:510] == bytes(48), "no table with one partition"
        start, size = (int.from_bytes(first[at:at + 4], "little") * 512 for at in (454, 458))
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
    for i, (kind, size) in enumerate([("fat32", 64 << 20), ("exfat", 64 << 20), ("fat32", 31 << 30), ("exfat", 2_000_398_934_016), ("fat32", 2_000_398_934_016), ("exfat", 4 << 40)]):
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
        assert code == 0 and b"label: dos" in table and f"type={'c' if kind == 'fat32' else '7'}".encode() in table, table.decode()
        part = partition(image, f"{folder}/part")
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


TESTS = [superspeed, high, hub, mouse, early, several, exfat, formatted, pulled]


def main():
    names = [a for a in sys.argv[1:] if a != "-v"]
    wanted = [t for t in TESTS if not names or t.__name__ in names]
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
