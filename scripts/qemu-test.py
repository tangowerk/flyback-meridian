#!/usr/bin/env python3
"""Boots the kernel in QEMU's Raspberry Pi 4, checks the UART log and the test pattern, then sends pictures to it.

Arguments: names of single tests, e.g. pictures modes; one that there isn't is an error, with the names of all. The picture is kept in target/qemu.ppm. QEMU has no HDMI or DPI timing: this proves nothing about the signal.
"""
import collections
import contextlib
import concurrent.futures
import fcntl
import functools
import gzip
import getpass
import hashlib
import http.server
import itertools
import json
import os
import pathlib
import random
import re
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import traceback
import tty
import types
import zipfile
import zlib

import fake_tls
import fake_classics
import fake_model
import fake_web
import keys
import smb_test
import ssh_test

ROOT = pathlib.Path(__file__).resolve().parent.parent
TIMEOUT = 6
# On a computer that is short of memory it takes long until QEMU says its first word. That isn't the kernel's time.
FIRST_WORD = 30


def build(name, features=""):
    """Every variant is a file of its own, so that the tests can run at the same time."""
    subprocess.run([ROOT / "scripts/build.sh", *(["--features", features] if features else [])], check=True,
                   stdout=subprocess.DEVNULL)
    shutil.copy(ROOT / "target/kernel8.img", ROOT / f"target/test-{name}.img")


# Where the shell of a receiver answers, by its port for pictures.
ssh_ports = {}
record_ports = {}


class QemuCrashed(Exception):
    """QEMU itself, with a segmentation fault. No fault of the kernel."""


# Those that run, with their folders.
running = {}


def end_all(*_):
    """Somebody ends this from outside: QEMU would go on for ever, and take processors and memory from whoever tests next."""
    for qemu, folder in list(running.items()):
        qemu.kill()
        shutil.rmtree(folder, ignore_errors=True)
    os._exit(1)


signal.signal(signal.SIGTERM, end_all)
signal.signal(signal.SIGHUP, end_all)


def run(name, kernel, until, after=None, extra=(), network=True):
    """Boots target/test-KERNEL.img, waits until the log has `until`, calls after(qmp, wait, port), returns the log."""
    port = ssh_test.free_port()
    ssh_ports[port], record_ports[port] = ssh_test.free_port(), ssh_test.free_port()
    with tempfile.TemporaryDirectory() as tmp:
        qmp_path = f"{tmp}/qmp"
        qemu = subprocess.Popen(
            ["qemu-system-aarch64", "-M", "raspi4b", "-kernel", ROOT / f"target/test-{kernel}.img", "-display", "none",
             "-serial", "stdio", "-qmp", f"unix:{qmp_path},server=on,wait=off", *extra, "-nic",
             f"user,hostfwd=udp:127.0.0.1:{port}-:24198,hostfwd=tcp:127.0.0.1:{port}-:24198,hostfwd=tcp:127.0.0.1:{ssh_ports[port]}-:22,hostfwd=tcp:127.0.0.1:{record_ports[port]}-:24199" if network else "none"],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        running[qemu] = tmp
        log = bytearray()

        def read():
            while chunk := qemu.stdout.read1():
                log.extend(chunk)

        reader = threading.Thread(target=read, daemon=True)
        reader.start()
        try:
            def wait(text, count=1, timeout=TIMEOUT):
                end = time.monotonic() + timeout
                while log.count(text.encode()) < count and qemu.poll() is None and time.monotonic() < end:
                    time.sleep(0.02)
                if qemu.poll() is not None:
                    # Its last words may still be on their way.
                    reader.join(5)
                return log.count(text.encode()) >= count

            wait.log = lambda: log.decode(errors="replace")
            begin = time.monotonic()
            while not log and qemu.poll() is None and time.monotonic() < begin + FIRST_WORD:
                time.sleep(0.02)
            silent = time.monotonic() - begin
            if wait(until) and after:
                after(qmp_path, wait, port)
        except (ConnectionError, json.JSONDecodeError):
            # It may be about to end by itself; a memory dump takes a while.
            with contextlib.suppress(subprocess.TimeoutExpired):
                qemu.wait(20)
            raise
        finally:
            ended = qemu.poll()
            qemu.kill()
            qemu.wait()
            del running[qemu]
            reader.join()
            text = log.decode(errors="replace").replace("\r", "")
            print(f"--- {name}\n{text.strip()}")
            if ended == -signal.SIGSEGV:
                raise QemuCrashed(name)
    if until not in text:
        raise AssertionError(f"FAILED {name}: no {until!r} within {TIMEOUT} s, the first word after {silent:.1f} s")
    return text


def screenshot(qmp_path, name="qemu"):
    path = ROOT / f"target/{name}.ppm"
    path.unlink(missing_ok=True)
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(TIMEOUT)
        s.connect(qmp_path)
        f = s.makefile("rw")
        f.readline()
        # While the kernel runs, it may change the mode under the screenshot: QEMU then ends with a segmentation fault or never answers again.
        for command in ({"execute": "qmp_capabilities"}, {"execute": "stop"},
                        {"execute": "screendump", "arguments": {"filename": str(path)}}, {"execute": "cont"}):
            f.write(json.dumps(command) + "\n")
            f.flush()
            while "return" not in (answer := json.loads(f.readline())):
                if "error" in answer:
                    raise AssertionError(f"FAILED {command['execute']}: {answer['error']}")


def dot(data, n, size=3):
    """The n-th pixel of a picture. Never data[n * 3:][:3]: that copies all that follows, and looking at a whole picture took a minute."""
    return data[n * 3:n * 3 + size]


def shows(qmp_path, name, sent):
    """Whether exactly this picture appears; on a busy computer QEMU needs a while for the last packets."""
    end = time.monotonic() + 3
    while time.monotonic() < end:
        time.sleep(0.1)
        screenshot(qmp_path, name)
        if (ROOT / f"target/{name}.ppm").read_bytes() == sent.read_bytes():
            return True
    return False


FONT = (ROOT / "crates/intro/src/font8x8.bin").read_bytes()


def shows_intro(qmp_path, name, size):
    """Waits for the start screen: only that has a bright pink horizon from edge to edge."""
    end = time.monotonic() + 12
    while time.monotonic() < end:
        time.sleep(0.2)
        screenshot(qmp_path, name)
        _, got, _, data = (ROOT / f"target/{name}.ppm").read_bytes().split(b"\n", 3)
        width = int(got.split()[0])
        for start in range(0, len(data), width * 3):
            row = data[start:start + width * 3]
            if got == size and min(row[0::3]) > 240 and 80 < min(row[1::3]) and max(row[1::3]) < 112 and min(row[2::3]) > 176:
                return
    raise AssertionError(f"no start screen in {size}")


def check_pattern(name):
    magic, size, depth, data = (ROOT / f"target/{name}.ppm").read_bytes().split(b"\n", 3)
    assert (magic, size, depth) == (b"P6", b"720 480", b"255"), (magic, size, depth)
    white, black = (255, 255, 255), (0, 0, 0)
    expected = {(0, 0): white, (719, 479): white, (0, 200): white, (719, 200): white,
                (135, 100): (255, 255, 0), (225, 100): (0, 255, 255), (315, 100): (0, 255, 0),
                (405, 100): (255, 0, 255), (495, 100): (255, 0, 0), (585, 100): (0, 0, 255), (675, 100): black,
                (360, 350): (128, 128, 128), (100, 450): black, (101, 450): white,
                (500, 450): black, (500, 451): white}
    for (x, y), want in expected.items():
        at = (y * 720 + x) * 3
        got = tuple(data[at:at + 3])
        assert got == want, f"pixel {x},{y} is {got}, not {want}"


def send(port, *args):
    time.sleep(1.2)  # until then the display belongs to the sender before
    # Paced: QEMU's user network drops the bursts of whole frames.
    subprocess.run([ROOT / "target/release/examples/send", f"127.0.0.1:{port}", "--fps", "8", "--seconds", "1", "--mbit", "100", *args],
                   check=True)


def pictures(qmp_path, wait, port):
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    shows_intro(qmp_path, "qemu", b"720 480")
    # Noise can't be compressed, the gradient can: both encodings get used.
    noise = random.Random(1).randbytes(720 * 200 * 3)
    data = noise + bytes(c for y in range(280) for x in range(720) for c in (x * 255 // 719, y * 255 // 279, 128))
    sent = ROOT / "target/sent.ppm"
    sent.write_bytes(b"P6\n720 480\n255\n" + data)
    send(port, "--ppm", sent)
    assert shows(qmp_path, "qemu", sent), "received picture differs"
    send(port, "--ppm", sent, "--rgb565", "--raw")
    time.sleep(0.3)
    screenshot(qmp_path)
    got = (ROOT / "target/qemu.ppm").read_bytes()[15:]
    assert got != data, "still the picture before"
    assert all(abs(a - b) < 8 for a, b in zip(got, data, strict=True)), "received RGB565 picture differs"
    # Packets that make no sense must not hurt.
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        for i in range(200):
            junk = random.Random(i).randbytes(i * 7)
            s.sendto(junk if i % 2 else b"LB\1\1" + junk, ("127.0.0.1", port))
    time.sleep(1.2)  # until then the display belongs to the sender before
    out = subprocess.run([ROOT / "target/release/examples/send", f"127.0.0.1:{port}", "--lock", "--seconds", "1", "--tone"],
                         check=True, stdout=subprocess.PIPE, text=True).stdout
    print(out)
    assert "timeouts 0" in out, "no vsync reports"
    assert re.search(r"audio: at sample \d{4,}, \d+ missing", out), "no sound"
    time.sleep(1.2)
    screenshot(qmp_path)


def versions(qmp_path, wait, port):
    """A sender of another version gets an answer with ours, and the shell can say who needs an update."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.settimeout(1)
        s.connect(("127.0.0.1", port))
        for theirs in (0, 2):
            answers = 0
            for _ in range(15):
                s.send(bytes([76, 66, theirs, 3]) + b"\x07\0\0\0" + bytes(20))
                time.sleep(0.1)
            s.settimeout(0.3)
            try:
                while True:
                    assert s.recv(100) == b"LB\1\0\x07\0\0\0"
                    answers += 1
            except TimeoutError:
                pass
            assert 2 <= answers <= 5, f"{answers} answers in 1.5 s"
            assert wait(f"speaks version {theirs} of the protocol, this receiver 1"), "not in the log"
            assert wait("receive: " + ("The PC that sends needs an update" if theirs == 0 else "This device needs an update"), timeout=3), "not said"
            # The answers to these are not for the next round.
            time.sleep(0.6)
            try:
                while s.recv(100):
                    pass
            except TimeoutError:
                pass
    # One of our version is served all the same.
    sent = ROOT / "target/sent-versions.ppm"
    sent.write_bytes(b"P6\n720 480\n255\n" + bytes((30, 60, 90)) * (720 * 480))
    send(port, "--ppm", sent)
    assert shows(qmp_path, "qemu-versions", sent), "received picture differs"


def test_versions():
    log = run("versions", "normal", "ready", versions)
    assert "PANIC" not in log and "EXCEPTION" not in log
    assert log.count("speaks version") == 2, "said more than once"


KEY_CARD = ROOT / "target/test-key-card.img"


def test_card_key():
    """A key on the card counts instead of the built-in one, and a file without a key refuses everything."""
    def update_with(allowed, refused, why):
        def go(_, wait, port):
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            for key in refused:
                assert why in update(port, "run", ROOT / f"target/{key}.key", "card"), f"{key} not refused"
            if allowed:
                # Packed and sent apart from each other, as a release is.
                file = ROOT / "target/test-key.update"
                tool = (ROOT / "target/release/flyback", "update")
                subprocess.run([*tool, "pack", "--key", ROOT / f"target/{allowed}.key", file, "--kernel", ROOT / "target/test-card.img"], check=True)
                out = subprocess.run([*tool, "send", file, f"127.0.0.1:{port}", "--no-wait", "--no-apps"], check=True, stdout=subprocess.PIPE, text=True).stdout
                assert "OK installed" in out, out
        return go

    def boot(name, content, *args):
        make_card(KEY_CARD)
        source = ROOT / "target/test-key-file"
        source.write_bytes(content)
        subprocess.run(["mcopy", "-i", f"{KEY_CARD}@@1048576", source, "::update.pub"], check=True)
        log = run(name, "card", "ready", update_with(*args), ("-drive", f"if=sd,format=raw,file={KEY_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log

    boot("key on the card", (ROOT / "target/other.pub").read_bytes(), "other", ["test"], "wrong signature")
    boot("no key on the card", b"", None, ["test", "other"], "is no key")


def dithered(pixels, width, interlaced):
    """What the receiver makes of a picture for the 6 bits of SCART, before the lower 2 are cut off."""
    out = bytearray(pixels)
    for i, value in enumerate(pixels):
        x, y = i // 3 % width, i // 3 // width
        threshold = ((0, 2), (3, 1))[(y // 2 if interlaced else y) % 2][x % 2]
        out[i] = min(255, value + (threshold if i % 3 == 1 else 3 - threshold))
    return bytes(out)


def shows_shell(qmp_path, name):
    """Waits for a dark screen with a few amber letters: more red than green, and hardly any blue. The bar and the status line have a ground that is less dark."""
    end = time.monotonic() + 15
    while time.monotonic() < end:
        time.sleep(0.2)
        screenshot(qmp_path, name)
        data = (ROOT / f"target/{name}.ppm").read_bytes().split(b"\n", 3)[3]
        pixels = [data[i:i + 3] for i in range(0, len(data), 3)]
        amber = sum(p[0] > 90 and p[0] > p[1] > p[2] + 20 for p in pixels)
        if 50 < amber < len(pixels) // 10 and sum(max(p) < 24 for p in pixels) > len(pixels) * 0.7:
            return
    raise AssertionError("no shell")


def switch_modes(qmp_path, wait, port):
    """Every mode, the first one again at the end: the picture has the new size and arrives whole."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    # What tells a new mode would lie over the picture. Without a card it can't be saved, which takes a moment.
    asker(wait, port)[1]("set|show-mode|0", 'Ok("done")')
    assert wait("settings not saved") or wait("saved in"), "the setting is still on its way"
    # Super+F10: pictures from the network, please. It ends the start screen, too.
    time.sleep(1)
    keys.press("127.0.0.1", "=43+e3", port=port)
    time.sleep(1)
    for mode, width, height in (("576p50", 720, 576), ("720p50", 1280, 720), ("720p60", 1280, 720), ("240p60", 720, 240),
                                ("576i50", 720, 576), ("240p60-256", 256, 240), ("480p60", 720, 480)):
        sent = ROOT / f"target/sent-{mode}.ppm"
        pixels = bytes(c for y in range(height) for x in range(width) for c in (x * 255 // width, y * 255 // height, x & 255))
        sent.write_bytes(b"P6\n%d %d\n255\n" % (width, height) + pixels)
        if mode in ("240p60", "576i50", "240p60-256"):
            pixels = dithered(pixels, width, interlaced=mode == "576i50")
        want = ROOT / f"target/want-{mode}.ppm"
        want.write_bytes(b"P6\n%d %d\n255\n" % (width, height) + pixels)
        send(port, "--mode", mode, "--ppm", sent, "--seconds", "0.25")
        assert shows(qmp_path, "qemu-modes", want), f"received picture differs in {mode}"
        if mode == "240p60-256":
            # The sender is gone: after its last picture has stayed for a while the shell is there, in the smallest mode too.
            shows_shell(qmp_path, "qemu-modes")


def reload_after_fault():
    """The crashed kernel takes the normal one over the UART, and that one gets an address."""
    qemu = subprocess.Popen(["qemu-system-aarch64", "-M", "raspi4b", "-kernel", ROOT / "target/test-fault.img",
                             "-display", "none", "-serial", "pty", "-nic", "user"],
                            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    try:
        device = re.search(r"/dev/pts/\d+", qemu.stdout.readline())[0]
        time.sleep(1)
        # One that breaks off: it is given up after a while.
        with open(device, "r+b", buffering=0) as line:
            tty.setraw(line)
            line.write(b"LB-LOAD\n" + (1 << 20).to_bytes(4, "little") + bytes(100))
            said, end = b"", time.monotonic() + 30
            while b"LOAD FAILED" not in said:
                assert time.monotonic() < end, f"a load that broke off doesn't end: {said!r}"
                if select.select([line], [], [], 1)[0]:
                    said += line.read(4096)
        # And one whose sender has to wait for a processor in the middle.
        sender = subprocess.Popen([ROOT / "scripts/load.py", "--device", device, "--seconds", "3", ROOT / "target/test-normal.img"], stdout=subprocess.PIPE, text=True)
        time.sleep(3)
        sender.send_signal(signal.SIGSTOP)
        time.sleep(1.2)
        sender.send_signal(signal.SIGCONT)
        log = sender.communicate(timeout=900)[0]
    finally:
        qemu.kill()
        qemu.wait()
    print(f"--- reload\n{log.strip()}")
    assert "address 10.0.2.15/24" in log and "core 1 works" in log and "EXCEPTION" not in log, "reload failed"


def update(port, action, key, kernel, *args):
    r = subprocess.run([ROOT / "target/release/flyback", "update", action, "--key", key, "--kernel", ROOT / f"target/test-{kernel}.img",
                        "--no-wait", *([] if "--apps" in args else ["--no-apps"]), *args, f"127.0.0.1:{port}"],
                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=180)
    print("update:", r.stdout.strip())
    return r.stdout


def updates(_, wait, port):
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    assert "wrong signature" in update(port, "run", ROOT / "target/other.key", "normal")
    # It has one connection at a time, and refuses the next one until the last is closed.
    for left in range(5, -1, -1):
        try:
            with socket.create_connection(("127.0.0.1", port)) as s:
                s.sendall(b"\xfe" * 5000)
                answer = b"".join(iter(lambda: s.recv(100), b""))
        except ConnectionError:
            answer = b""
        # Refused is also a connection that ends without a word: QEMU's network has taken it before the device was asked.
        if answer:
            break
        assert left, "refuses every connection"
        time.sleep(0.3)
    assert b"too large" in answer, answer
    with socket.create_connection(("127.0.0.1", port)) as s:
        s.sendall(b"\x00\x10\x00\x00" + b"x" * 100)  # cut off
    time.sleep(0.2)
    assert update(port, "run", ROOT / "target/test.key", "normal").startswith("OK")
    assert wait("starting the update"), "update not started"
    # The log of both starts, whole although it is longer than the TCP buffer. Until the new kernel is there nobody answers.
    end = time.monotonic() + 30
    while True:
        time.sleep(1.5)
        r = subprocess.run([ROOT / "target/release/flyback", "update", "log", f"127.0.0.1:{port}"], stdout=subprocess.PIPE, text=True, timeout=10)
        if r.returncode == 0:
            break
        assert time.monotonic() < end, "the new kernel never answers"
    log = r.stdout
    before, now = log.split("--- this start\n")
    assert before.startswith("--- the start before\n\nflyback ") and "update refused: wrong signature" in before, log
    assert before.rstrip().endswith("starting the update") and "started from Ram" in now, log


def for_qemu(_, wait, port):
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    assert "built for QEMU" in update(port, "run", ROOT / "target/test.key", "card"), "taken on what looks like a Pi"
    r = subprocess.run([ROOT / "target/release/flyback", "update", "run", "--key", ROOT / "target/test.key", "--kernel", ROOT / "target/test-card.img", "192.0.2.1"],
                       capture_output=True, text=True, timeout=10)
    assert "built for QEMU" in r.stderr, "sent to a Pi"


CARD = ROOT / "target/test-sdcard.img"
CARD_FILES = f"{CARD}@@1048576"
SD = ("-drive", f"if=sd,format=raw,file={CARD}")


# What older kernels had in themselves (`System::has_left`), so every card has them: the last three up to 0.3.0, the others up to 0.2.0.
LEFT = ("amiga", "c64", "nes", "player", "ringlet", "viewer")


def make_card(card=CARD, mb=64, apps=LEFT):
    card.unlink(missing_ok=True)
    with card.open("wb") as f:
        f.truncate(mb << 20)
    subprocess.run(["sfdisk", "--quiet", "--label", "dos", card], input=b"start=2048, type=c, bootable", check=True)
    subprocess.run(["mkfs.fat", "-F", "32", "-s", "1", "--offset", "2048", card, str((mb * 2048 - 2048) // 2)], check=True,
                   stdout=subprocess.DEVNULL)
    subprocess.run(["mcopy", "-i", f"{card}@@1048576", ROOT / "boot/config.txt", ROOT / "target/kernel8.img", "::"], check=True)
    if apps:
        bring_app(card, *apps)


def free_bytes(card):
    """Counted in the table. The card's own note of it may be older if QEMU was ended before it was written, and mtools believes it: so it is made anew."""
    with card.open("r+b") as f:
        f.seek((1 << 20) + 512)
        info = f.read(512)
        assert info[:4] == b"RRaA" and info[484:488] == b"rrAa"
        f.seek((1 << 20) + 512 + 488)
        f.write(b"\xff" * 4)
    said = subprocess.run(["mdir", "-i", f"{card}@@1048576", "::"], check=True, stdout=subprocess.PIPE, text=True).stdout
    free = int(re.sub(r"\D", "", re.search(r"([\d ]+) bytes free", said)[1]))
    # And the right number into the note, in clusters of one block.
    with card.open("r+b") as f:
        f.seek((1 << 20) + 512 + 488)
        f.write((free >> 9).to_bytes(4, "little"))
    print(f"{free >> 10} KB free on the card, its note says {int.from_bytes(info[488:492], 'little') >> 1}")
    return free


def add_commands(card):
    """The shell's commands that aren't in the kernel."""
    bring_app(card, "commands")


def card_file(name):
    return subprocess.run(["mtype", "-i", CARD_FILES, f"::{name}"], check=True, stdout=subprocess.PIPE).stdout


def check_card(card=CARD, cut=False, behind=False):
    """`cut`: the power went while something was written. Then clusters may be left that nobody has. `behind`: and the second table may be older."""
    with tempfile.NamedTemporaryFile() as f:
        f.write(card.read_bytes()[1 << 20:])
        f.flush()
        check_files(f.name, cut, behind)


def check_files(path, cut=False, behind=False):
    r = subprocess.run(["fsck.fat", "-n", path], stdout=subprocess.PIPE, text=True)
    out = r.stdout
    if cut:
        # What a file gets is in the table before its entry says so. One file was being written; one that is too short is never right.
        out = re.sub(r"^/.*\n  File size is (\d+) bytes, cluster chain length is > \1 bytes\.\n  Truncating file to \1 bytes\.\n", "", out, count=1, flags=re.M)
    # embedded-sdmmc 0.10 counts one freed cluster too few when it empties a file: only a hint, nothing is lost.
    hint = ("Free cluster summary wrong", "  Auto-correcting.", "Leaving filesystem unchanged.") + (("FATs differ but appear to be intact.", "  Using first FAT.") if behind else ())
    rest = [line for line in out.splitlines()[1:-1] if line and not line.startswith(hint) and not (cut and re.fullmatch(r"Reclaimed \d+ unused clusters? \(\d+ bytes\)\.", line))]
    assert not rest, r.stdout


def device_tree(trial, built, partition=1, mode=1):
    """What the firmware tells the kernel about the boot, as far as the kernel looks."""
    path = ROOT / f"target/test-{trial}-{built}-{partition}-{mode}.dtb"
    tree = f"""/dts-v1/; / {{ #address-cells = <2>; #size-cells = <1>; compatible = "raspberrypi,4-model-b";
        chosen {{ bootloader {{ partition = <{partition}>; build-timestamp = <{built}>; tryboot = <{trial}>; boot-mode = <{mode}>; }}; }}; }};"""
    # Tests that run at once want the same one: it is there whole or not at all.
    with tempfile.TemporaryDirectory(dir=path.parent) as tmp:
        subprocess.run(["dtc", "-q", "-O", "dtb", "-o", pathlib.Path(tmp, "dtb")], input=tree.encode(), check=True)
        os.replace(pathlib.Path(tmp, "dtb"), path)
    return ("-dtb", path)


def install(_, wait, port):
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    update(port, "install", ROOT / "target/test.key", "card")
    assert wait("written to the card"), "not installed"


def installs():
    """Update on the card, trial that passes, second update back into the first place, trial that fails."""
    make_card()
    before = card_file("config.txt")
    kernel = (ROOT / "target/test-card.img").read_bytes()
    run("install", "card", "ready", install, SD)
    check_card()
    assert card_file("config.txt") == before, "permanent without a trial"
    assert card_file("kernelb.img") == kernel and b"kernel=kernelb.img" in card_file("tryboot.txt")
    trial = (*SD, *device_tree(1, 1700000000))
    def too_old(_, wait, port):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        # Also after a start from RAM, which has to hand on what the firmware said.
        for _ in range(2):
            assert "too old" in update(port, "install", ROOT / "target/test.key", "card")
            assert update(port, "run", ROOT / "target/test.key", "card").startswith("OK")
            time.sleep(1.5)

    content = lambda: [card_file(n) for n in ("kernel8.img", "kernelb.img", "config.txt", "tryboot.txt")]
    was = content()
    log = run("old bootloader", "card", "started from Card", too_old, (*SD, *device_tree(0, 1599135103)))
    assert "started from Ram, bootloader 1599135103" in log
    assert content() == was, "written to the card although it can't be tried"
    log = run("trial", "card", "started from Trial", lambda _, wait, port: wait("is permanent"), trial)
    assert "trial passed" in log
    check_card()
    assert b"kernel=kernelb.img" in card_file("config.txt"), "trial not made permanent"
    assert len(card_file("config.txt")) <= 512
    run("install again", "card", "ready", install, SD)
    check_card()
    assert b"kernel=kernel8.img" in card_file("tryboot.txt") and b"kernel=kernelb.img" in card_file("config.txt")
    # With a card QEMU sometimes sleeps after the reset until something else happens, up to 13 s.
    log = run("trial without network", "short-trial", "started from Trial",
              lambda _, wait, port: wait("going back") and wait("flyback 0", 2, timeout=20), trial, network=False)
    assert "going back" in log and log.count("flyback 0") >= 2, "no restart after a failed trial"
    assert b"kernel=kernelb.img" in card_file("config.txt"), "failed trial became permanent"
    start_modes()


def start_mode(_, wait, port):
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    update(port, "install", ROOT / "target/test.key", "card", "--start", "576i50")
    assert wait("written to the card"), "not installed"


def start_modes():
    """The start mode changes with an install: on trial first, then for good, and a kernel without one stays at 480p60."""
    trial = (*SD, *device_tree(1, 1700000000))
    log = run("set start mode", "card", "ready", start_mode, SD)
    assert "start mode" not in log
    assert b"# start 576i50" in card_file("tryboot.txt") and b"# start" not in card_file("config.txt")
    log = run("start mode on trial", "card", "started from Trial", lambda _, wait, port: wait("is permanent"), trial)
    assert "start mode 576i50 after" in log and b"# start 576i50" in card_file("config.txt")
    check_card()

    def picture(qmp_path, wait, port):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        # Not the test card before it: the start screen takes its place at once.
        shows_intro(qmp_path, "qemu-start", b"720 576")

    log = run("start mode from the card", "card", "ready", picture, SD)
    assert "start mode 576i50 after" in log and "PANIC" not in log and "EXCEPTION" not in log


BRING_CARD = ROOT / "target/test-bring-card.img"


def changed_app(name, contract=None, build=None):
    """One of target/apps with another contract or build."""
    app = bytearray((ROOT / f"target/apps/{name}.app").read_bytes())
    if contract is not None:
        app[8:12] = struct.pack("<I", contract)
    if build is not None:
        app[56:64] = struct.pack("<Q", build)
    app[48:56] = struct.pack("<Q", app_sum(app))
    return bytes(app)


def with_data(app, data):
    """An app with data of its own behind its program, as in crates/app."""
    app = bytearray(app)
    app[44:48], app[64:72] = struct.pack("<I", struct.unpack_from("<I", app, 44)[0] | 1), struct.pack("<Q", len(data))
    app[48:56] = struct.pack("<Q", app_sum(app))
    return bytes(app).ljust(-(-len(app) // 512) * 512, b"\0") + data


def program_sum(file):
    """SHA-256 of the program, by which an app is known (crates/app, trust.rs): from the start of the file to where its own data begins."""
    code, constants, words = struct.unpack_from("<3I", file, 16)
    licence, side = struct.unpack_from("<2I", file, 32)
    about, = struct.unpack_from("<I", file, 72)
    return hashlib.sha256(file[:192 + (side & 0xFFFF) * (side >> 16) * 3 + code + constants + words + licence + about]).hexdigest()


def test_bring():
    """An update brings apps: beside the kernel, for the kernel that comes after it, and none if there is no room."""
    card, key = f"{BRING_CARD}@@1048576", ROOT / "target/test.key"
    extra = ("-drive", f"if=sd,format=raw,file={BRING_CARD}")
    trial = (*extra, *device_tree(1, 1700000000))
    make_card(BRING_CARD, apps=())
    names = lambda: {pathlib.PurePath(line).name for line in subprocess.run(["mdir", "-b", "-i", card, "::apps"], check=True, stdout=subprocess.PIPE, text=True).stdout.split()}
    content = lambda name: subprocess.run(["mtype", "-i", card, f"::{name}"], check=True, stdout=subprocess.PIPE).stdout
    app = lambda name: (ROOT / f"target/apps/{name}.app").read_bytes()
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)

        def put(name, data):
            (tmp / "file").write_bytes(data)
            subprocess.run(["mcopy", "-D", "o", "-i", card, tmp / "file", f"::{name}"], check=True)

        # All that come with a kernel. One of them is there, an older one.
        all_of_it = {f"{name}.app" for name in ("a2600", "commands", "https", "mac", "md", "neogeo", "pc", "radio", "snes", "spectrum", "vectrex", "weather", "badapple", *LEFT)}
        subprocess.run(["mmd", "-i", card, "::apps"], check=True)
        put("apps/ringlet.app", changed_app("ringlet", build=100))
        shutil.copytree(ROOT / "target/apps", tmp / "apps", ignore=shutil.ignore_patterns("flash.app"))
        # One that is larger than a kernel may be, as the browser is, which nobody builds for this.
        (tmp / "apps/badapple.app").write_bytes(large := with_data(app("badapple"), random.Random(5).randbytes(9 << 20)))
        # This kernel doesn't know it: it was built later.
        (tmp / "apps/weather.app").write_bytes(later := changed_app("weather", build=8000000000))

        def with_kernel(_, wait, port):
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            said = update(port, "install", key, "keys", "--apps", tmp / "apps")
            assert "with the apps ringlet" in said and "neogeo.app is on the card" in said and "ringlet.app is on the card" in said and "badapple.app is on the card" in said and "too large" not in said and "OK installed" in said, said
            assert "meridian" not in said and "left out" not in said, said
            assert wait("written to the card"), "no kernel"

        log = run("apps with an update", "keys", "ready", with_kernel, extra)
        assert "PANIC" not in log and "EXCEPTION" not in log
        check_card(BRING_CARD)
        assert names() == all_of_it and all(content(f"apps/{name}") == (tmp / "apps" / name).read_bytes() for name in all_of_it), names()
        # But they came with an update that is signed: from now on they are Flyback's own.
        assert set(content("system/programs").decode().splitlines()) == {f"BADAPPLE {program_sum(large)}", f"WEATHER {program_sum(later)}"}, content("system/programs")

        # One for another Flyback waits beside the one that this one has, and goes when its kernel doesn't come.
        (tmp / "other.app").write_bytes(other := changed_app("neogeo", contract=1000, build=9000000000))
        subprocess.run([ROOT / "target/release/examples/sign_app", key, tmp / "other.app", "neogeo", "9000000000", tmp / "other.update"], check=True)

        def for_another(_, wait, port):
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            _, ask = asker(wait, port)
            said = subprocess.run([ROOT / "target/release/flyback", "update", "send", tmp / "other.update", f"127.0.0.1:{port}"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=120).stdout
            assert "neogeo.app is on the card, for the kernel that comes next" in said, said
            ask("remarks|/apps", 'Ok("")')
            ask("list|/apps", 'Ok("')
            assert "neogeo.next" not in wait.log()[wait.log().rindex("WORLD list|/apps"):], "it is in the list"

        log = run("an app for another Flyback", "keys", "ready", for_another, extra)
        assert "PANIC" not in log and "apps: Remove" not in log
        assert names() == all_of_it | {"neogeo.next"} and content("apps/neogeo.next") == other and content("apps/neogeo.app") == app("neogeo"), names()
        # Only one from the card tidies up: that one stays.
        log = run("its kernel never came", "keys", "started from Card", lambda _, wait, port: wait('apps: Remove("neogeo.next")') and time.sleep(1), (*extra, *device_tree(0, 1700000000)))
        assert names() == all_of_it, names()
        check_card(BRING_CARD, cut=True)

        # The other way round: this is the kernel that it was for, on trial.
        put("apps/neogeo.app", other)
        put("apps/neogeo.next", app("neogeo"))

        def on_trial(_, wait, port):
            _, ask = asker(wait, port)
            assert wait("is permanent"), "not permanent"
            assert wait('apps: Replace("neogeo.next", "neogeo.app")'), "it stays beside its place"
            ask("remarks|/apps", 'Ok("")')
            time.sleep(1)

        log = run("the kernel that it was for", "keys", "started from Trial", on_trial, trial)
        assert log.index("is permanent") < log.index("apps: Replace") and "PANIC" not in log, "too early"
        assert names() == all_of_it | {"neogeo.last"} and content("apps/neogeo.app") == app("neogeo") and content("apps/neogeo.last") == other, names()
        check_card(BRING_CARD, cut=True)

        # Without room the kernel comes alone, and the receiver says what is missing, also after the next start.
        put("apps/neogeo.app", changed_app("neogeo", contract=0))
        subprocess.run(["mdel", "-i", card, "::apps/neogeo.last"], check=True)
        free = free_bytes(BRING_CARD)
        put("large.bin", bytes(free - (3 << 20)))

        def full(_, wait, port):
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            said = update(port, "install", key, "keys", "--apps", tmp / "apps")
            assert "neogeo is left out: receiver: ERROR no room for neogeo.app" in said and "OK installed" in said, said
            assert wait("written to the card"), "no kernel"

        run("no room for an app", "keys", "ready", full, extra)
        assert b"neogeo " in content("apps/left-out.txt")
        check_card(BRING_CARD)

        def says(_, wait, port):
            _, ask = asker(wait, port)
            assert wait("neogeo: the card had no room for the one of the last update"), "nobody says so after the start"
            ask("remarks|/apps", 'Ok("neogeo: the card had no room for the one of the last update. Make some, then update again')

        run("an app was left out", "keys", "ready", says, extra)


LEFT_CARD = ROOT / "target/test-left-card.img"


def test_left():
    """What older kernels had in themselves: one that comes without these apps doesn't become permanent, unless this card has had them."""
    card = f"{LEFT_CARD}@@1048576"
    extra = ("-drive", f"if=sd,format=raw,file={LEFT_CARD}")
    trial, usual = ((*extra, *device_tree(n, 1700000000)) for n in (1, 0))
    make_card(LEFT_CARD, apps=())
    image = lambda command, *args: subprocess.run([command, "-i", card, *args], check=True, stdout=subprocess.PIPE).stdout
    is_noted = lambda: "apart.txt" in image("mdir", "-b", "::system").decode()
    config = image("mtype", "::config.txt")
    with tempfile.TemporaryDirectory() as tmp:
        (new := pathlib.Path(tmp, "tryboot.txt")).write_bytes(config.replace(b"kernel8.img", b"kernelb.img"))
        image("mcopy", new, "::")
        (cut := pathlib.Path(tmp, "cut.app")).write_bytes((ROOT / f"target/apps/{LEFT[0]}.app").read_bytes()[:-1])
        (note := pathlib.Path(tmp, "apart.txt")).write_bytes(b"The C64, the Amiga and the NES are files in /apps, no longer in the kernel. This card has had them.\n")
        said_of = lambda names: ", ".join(f"{name}.app" for name in sorted(names)) + " are missing: update Flyback again, or copy them into /apps"
        files, are = [f"{name}.app" for name in LEFT], said_of(LEFT)

        def stays(_, wait, port):
            """And has written down what it writes then: a file that is just being replaced has two names, as it should, but fsck.fat doesn't know that."""
            assert wait("is permanent"), "it doesn't stay"
            time.sleep(2)
            end = time.monotonic() + 20
            while "moved.txt.new" in image("mdir", "-b", "::system").decode().lower():
                assert time.monotonic() < end, "it is still being written"
                time.sleep(0.2)

        def fails(why, _, wait, port):
            assert wait(f"trial: {why}"), "it doesn't say why"
            assert wait("going back", timeout=30) and wait("flyback 0", 2, timeout=20), "it stays"

        def tells(why, _, wait, port):
            answered, ask = asker(wait, port)
            assert wait(why), "nobody is told"
            ask("remarks|/apps", f'Ok("{why}')

        assert b"kernelb.img" in image("mtype", "::tryboot.txt") and b"kernelb.img" not in config, config
        run("a trial without the apps", "keys", "started from Trial", functools.partial(fails, are), trial)
        bring_app(LEFT_CARD, *LEFT)
        image("mcopy", "-D", "o", cut, f"::apps/{LEFT[0]}.app")
        run("a trial with one that is damaged", "keys", "started from Trial", functools.partial(fails, f"{LEFT[0]}.app is damaged: copy it again"), trial)
        assert image("mtype", "::config.txt") == config, "it became permanent"
        # By hand onto the card nothing is on trial.
        run("damaged without a trial", "keys", "started from Card", functools.partial(tells, f"{LEFT[0]}.app is damaged: copy it again"), usual)
        assert not is_noted(), "noted without them"
        bring_app(LEFT_CARD, *LEFT)
        run("a trial with the apps", "keys", "started from Trial", stays, trial)
        assert b"kernelb.img" in image("mtype", "::config.txt") and is_noted()
        # Whoever removes them now wanted that, and gets the next update.
        image("mdel", *(f"::apps/{name}" for name in files))
        new.write_bytes(config)
        image("mcopy", "-D", "o", new, "::")
        run("they were removed", "keys", "started from Trial", stays, trial)
        assert b"kernelb.img" not in image("mtype", "::config.txt")
        # A card that came through 0.3.0 has noted three of them. Whoever has removed one of those doesn't need it, but the others are missing.
        image("mcopy", "-D", "o", note, "::system/apart.txt")
        new.write_bytes(config.replace(b"kernel8.img", b"kernelb.img"))
        image("mcopy", "-D", "o", new, "::")
        run("a trial after 0.3.0", "keys", "started from Trial", functools.partial(fails, said_of(("player", "ringlet", "viewer"))), trial)
        assert image("mtype", "::system/apart.txt") == note.read_bytes(), "noted without them"
        bring_app(LEFT_CARD, "player", "ringlet", "viewer")
        run("a trial after 0.3.0 with the apps", "keys", "started from Trial", stays, trial)
        said = image("mtype", "::system/apart.txt").decode()
        assert all(name in said for name in LEFT) and b"kernelb.img" in image("mtype", "::config.txt"), said
        # Now these may go, too.
        image("mdel", *(f"::apps/{name}.app" for name in ("player", "ringlet", "viewer")))
        new.write_bytes(config)
        image("mcopy", "-D", "o", new, "::")
        run("all were removed", "keys", "started from Trial", stays, trial)
        assert b"kernelb.img" not in image("mtype", "::config.txt")
        # A receiver that took no apps: they come while the kernel is on trial.
        image("mdel", "::system/apart.txt")
        new.write_bytes(config.replace(b"kernel8.img", b"kernelb.img"))
        image("mcopy", "-D", "o", new, "::")
        packed = [pathlib.Path(tmp, f"{name}.update") for name in LEFT]
        for name, to in zip(LEFT, packed):
            subprocess.run([ROOT / "target/release/flyback", "update", "pack", "--key", ROOT / "target/test.key", to, "--app", ROOT / f"target/apps/{name}.app"], check=True)

        def late(_, wait, port):
            assert wait(f"trial: {are}"), "it doesn't wait for them"
            said = subprocess.run([ROOT / "target/release/flyback", "update", "send", *packed, f"127.0.0.1:{port}"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=120).stdout
            assert said.count("is on the card") == len(LEFT), said
            stays(_, wait, port)

        run("they come during the trial", "keys", "started from Trial", late, trial)
        assert b"kernelb.img" in image("mtype", "::config.txt") and is_noted()
    check_card(LEFT_CARD, cut=True)


MENU_CARD = ROOT / "target/test-menu-card.img"
STALL_CARD = ROOT / "target/test-stall-card.img"


def menu(qmp_path, wait, port):
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def picture():
        time.sleep(0.4)
        screenshot(qmp_path, "qemu-menu")
        _, size, _, data = (ROOT / "target/qemu-menu.ppm").read_bytes().split(b"\n", 3)
        width, height = map(int, size.split())
        return width, height, lambda x, y: dot(data, y * width + x)

    def seen(is_right):
        """The picture once it is right, or the last one: a computer with few processors draws one a second."""
        end = time.monotonic() + 10
        while True:
            size = picture()
            if is_right(size[2]) or time.monotonic() > end:
                return size[2]

    marked = b"\xff\xa8\x20"
    # The first menu of the shell hangs from the bar: 48 lines, then 20 for each entry.
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    press("m")
    at = seen(lambda at: at(40, 58) == marked)
    assert at(40, 58) == marked, at(40, 58)
    press("d")
    at = seen(lambda at: at(40, 78) == marked)
    assert at(40, 58) != marked and at(40, 78) == marked
    # A click on Bluetooth, and the right button back: then the mark is there.
    clicker(wait, port)(100, 148)
    press("~0,0,2", "~0,0")
    at = seen(lambda at: at(40, 148) == marked)
    assert at(40, 78) != marked and at(40, 148) == marked, "the menu doesn't hear the mouse"
    # Effects need the graphics chip, which QEMU doesn't have: the demo picture without one.
    press("b", "m9", "r")
    demo = lambda at: [at(*p) for p in [(700, 240), (610, 470), (540, 396)]]
    right = [b"\0\0\0", b"\x70\x6d\xeb", b"\xff\xff\xff"]
    at = seen(lambda at: demo(at) == right)
    assert demo(at) == right, demo(at)
    press("l", "b")
    # A trial goes back by itself, one with OK stays.
    press("bm1", "1")
    assert wait("mode 240p60 after"), "no trial"
    began = time.monotonic()
    while True:
        width, height, at = picture()
        if (width, height) == (720, 240) and at(0, 0) == b"\xff\xff\xff":
            break
        assert time.monotonic() < began + 4, "no test card"
    print(f"test card seen {time.monotonic() - began:.1f} s after the mode")
    press("b")
    assert wait("mode 480p60 after"), "no way back"
    press("3o", "bb")
    assert wait("mode 480i60 after")
    # The first picture of the new mode is drawn after that line, and the test card's edge is white.
    began = time.monotonic()
    while True:
        width, height, at = picture()
        if (width, height) == (720, 480) and at(0, 0) != b"\xff\xff\xff":
            break
        assert time.monotonic() < began + 4, "the test card stays"
    # Position and volume get on the card once the page is left.
    press("m2", "rrd", "b", "b", "---")
    assert wait("settings 1 saved", timeout=8), "not saved"
    # A size on trial goes back with Back, one with OK gets on the card.
    press("m2", "o", "l", "@0.3")
    assert wait("mode 480i60 after", 2), "no new signal for another width"
    press("b", "@0.3")
    assert wait("mode 480i60 after", 3), "the old width doesn't come back"
    press("m", "m2", "o", "l", "@0.3", "d", "@0.3", "o", "bb")
    assert wait("settings 2 saved", timeout=8), "size not saved"
    # The same from the shell: a place at once, a size on trial, which goes back with Back.
    signals = wait.log().count("mode 480i60 after")
    press(*typed("geometry x 3 y -1"), ENTER)
    assert wait("settings 3 saved", timeout=8), "a place that was typed isn't saved"
    press(*typed("geometry width 0"), ENTER)
    assert wait("mode 480i60 after", signals + 1), "no new signal for a width that was typed"
    press("@0.3", "b")
    assert wait("mode 480i60 after", signals + 2), "the old width doesn't come back"
    press("@0.3", *typed("geometry x 2 y 1"), ENTER)
    assert wait("settings 4 saved", timeout=8), "the shell doesn't go on after a trial"
    # A sender gets its own mode, but not while the menu holds another; then its picture comes back whole.
    press("=43+e3")
    assert wait("receive: Waiting for a picture"), "Super+F10 doesn't switch it on"
    sent = ROOT / "target/sent-menu.ppm"
    sent.write_bytes(b"P6\n720 480\n255\n" + bytes(720 * 480 * 3))
    sender = subprocess.Popen([ROOT / "target/release/examples/send", f"127.0.0.1:{port}", "--fps", "8", "--mbit", "100", "--seconds", "6",
                               "--mode", "480p60", "--ppm", sent])
    assert wait("mode 480p60 after", 2, timeout=3), "the sender's mode doesn't come"
    press("m1", "2", "@0.3", "o")
    assert wait("mode 288p50 after"), "no trial with a sender"
    time.sleep(1.5)
    width, height, _ = picture()
    assert (width, height) == (720, 288), "the sender took the mode away"
    press("m")
    assert wait("mode 480p60 after", 3), "the sender's mode doesn't come back"
    assert sender.wait() == 0
    # Where the sender's picture ends just now, the page takes a moment: the digits wait for it.
    press("m8", "2", "2")
    assert wait("flyback 0", 2, timeout=20), "no restart"


def remote(_, wait, port):
    """What a sender hears of the remote: its shape is taken over once, a scene is called once."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    header = lambda kind: b"LB" + bytes([1, kind]) + b"\x07\0\0\0"
    # 480i60, as mode.rs has it.
    mode = bytes([4, 4, 1, 0]) + struct.pack("<8H", 720, 739, 801, 858, 240, 244, 247, 262)
    names = [b"Games", b"", b"Music"] + [b""] * 6

    def desk(locked, shape):
        flags = (1 if shape else 0) | (2 if locked else 0)
        body = b"".join(bytes([len(n)]) + n for n in names)
        return header(5) + bytes([flags, 0, 0, 0]) + struct.pack("<4B4b", *(shape or [0] * 8)) + body

    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.settimeout(1)
        s.connect(("127.0.0.1", port))

        def report(locked=False, shape=(58, 0, 16, 20, 0, 0, 0, -3), seconds=0.5):
            """The last report after sending for a while: shape, scene, calls."""
            end, last = time.monotonic() + seconds, None
            while time.monotonic() < end or last is None:
                s.send(header(3) + mode)
                s.send(desk(locked, shape))
                for _ in range(5):
                    try:
                        p = s.recv(2000)
                    except TimeoutError:
                        break
                    if len(p) == 76 and p[44:64] == mode:
                        last = (struct.unpack("<4B4b", p[68:]) if p[64] & 1 else None, p[65], p[66])
            return last

        press("=43+e3")
        assert wait("receive: Waiting for a picture"), "Super+F10 doesn't switch it on"
        assert report(shape=None) == (None, 0, 0)
        assert report() == ((58, 0, 16, 20, 0, 0, 0, -3), 0, 0), "shape not taken over"
        assert report(shape=(9, 9, 9, 9, 0, 0, 0, 0))[0][0] == 58, "taken over twice"
        press("3")
        assert report()[1:] == (3, 1), "scene not called"
        press("2")
        assert report()[1:] == (3, 1), "a scene without a name was called"
        report(locked=True)
        press("3")
        assert report(locked=True)[1:] == (3, 1), "a scene was called while locked"
        def saved(what):
            for _ in range(16):
                report()  # stays the sender
                if wait(f"{what} saved", timeout=0.1):
                    return
            raise AssertionError(f"{what} not saved")

        saved("settings 1")
        # On the page with the image nothing changes at the sender until it is left.
        press("m3", "rr")
        assert report()[0][0] == 58
        press("bb")
        # On a busy computer the keys take a while.
        assert any(report()[0][0] == 60 for _ in range(16)), "not taken over when the page is left"
        saved("settings 2")


def test_remote():
    card = ROOT / "target/remote-card.img"
    make_card(card)
    log = run("remote", "keys", "ready", remote, ("-drive", f"if=sd,format=raw,file={card}"))
    assert "PANIC" not in log and "EXCEPTION" not in log
    text = subprocess.run(["mtype", "-i", f"{card}@@1048576", "::system/BEAM-A.CFG"], check=True, stdout=subprocess.PIPE, text=True).stdout
    assert "\nshape 480i60 60 0 16 20 0 0 0 -3\n" in text, text


GAMES_CARD = ROOT / "target/test-games-card.img"
# Made up, so that no name is one of a real game.
WORDS = ["Amber", "Copper", "Distant", "Frozen", "Gravel", "Hollow", "Lunar", "Orbit", "Paper", "Silver"]
GAMES = 2400


def fill_games(card):
    """Thousands of small files, a game on two disks with umlauts in its name, a large cartridge and ROMs that aren't."""
    make_card(card)
    noise = random.Random(5)
    big = {"games/c64/Müde Bären (Disk 1 of 2).d64": noise.randbytes(174848), "games/c64/Müde Bären (Disk 2 of 2).d64": noise.randbytes(174848),
           "games/c64/Carts/Zebra_Crossing.crt": noise.randbytes(1 << 20), "roms/c64/kernal.rom": noise.randbytes(8192),
           "roms/c64/basic.rom": noise.randbytes(8192), "roms/c64/chargen.rom": noise.randbytes(4096), "roms/c64/dos1541.rom": noise.randbytes(16384)}
    with tempfile.TemporaryDirectory() as tmp:
        for i in range(GAMES):
            path = pathlib.Path(tmp, f"games/c64/{WORDS[i % 10]}_{WORDS[i // 10 % 10]}_{i:04}.prg")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(noise.randbytes(100))
        for name, data in big.items():
            path = pathlib.Path(tmp, name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        # mtools takes the names in the letters of the locale.
        subprocess.run(["mcopy", "-s", "-i", f"{card}@@1048576", f"{tmp}/games", f"{tmp}/roms", "::"], check=True, env={**os.environ, "LC_ALL": "C.UTF-8"})
    return big


def page_text(name):
    """What the page with a list has: what is below its title (of whom, and the place in the list), the rows, the lines beside them, and what the
    buttons do (with a ? for each button's sign). Letters are in any of four colours."""
    _, size, _, data = (ROOT / f"target/{name}.ppm").read_bytes().split(b"\n", 3)
    assert size == b"720 480", size
    colours = {b"\xff\xff\xff", b"\xc4\xcc\xe6", b"\x74\x84\xb4", b"\xff\xa8\x20"}
    glyphs = {FONT[i * 8:i * 8 + 8]: chr(32 + i) for i in range(95)}
    lit = lambda x, y: dot(data, y * 2 * 720 + x * 2) in colours

    def read(x, y, letters):
        cells = (bytes(sum(lit(x + at * 8 + i, y + row) << i for i in range(8)) for row in range(8)) for at in range(letters))
        return "".join(glyphs.get(c, "?") for c in cells)

    def line(y):
        """What begins at the left, and what ends at the right, two dots beside the other's columns."""
        return " ".join(part for part in (read(60, y, 20).split("?")[0].strip(), read(62, y, 20).rsplit("?")[-1].strip()) if part)

    # As in column.rs, on a screen of 360 by 240.
    beside = [text for y in range(50, 200) if (text := read(240, y, 12).strip()) and "?" not in text]
    return line(33), [line(52 + i * 15) for i in range(10)], beside, read(60, 206, 20).strip()


def games(big, qmp_path, wait, port):
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def page(want):
        """Waits until the page's title ends with this place in the list. With all tests at once QEMU has a few pictures a second, many half drawn."""
        end = time.monotonic() + 15
        while True:
            screenshot(qmp_path, "qemu-games")
            title, rows, beside, foot = page_text("qemu-games")
            if title.endswith(want) and foot and "Reading" not in foot:
                print("--- games\n" + "\n".join([title, *rows, *beside, foot]))
                return title, rows, beside
            if time.monotonic() > end:
                # Seen once, not understood: does the kernel have the right page, and only the screen an old one? Its points get into the log.
                press("p", "@1")
                raise AssertionError(f"no {want}: {title!r} {rows} {beside} {foot}")
            time.sleep(0.1)

    count = GAMES + 2
    press("m0")
    assert wait(f"{count} games and 4 ROMs read in", timeout=20), "list not read"
    title, rows, beside = page(f"1/{count}")
    assert title.startswith("C64 ") and rows[0] == "Amber Amber 0000" and beside == ["Amber Amber", "0000", "PRG", "C64"], (title, rows, beside)
    press("dd>")
    _, rows, beside = page(f"13/{count}")
    assert beside[0].startswith("Amber ") and any(r.startswith(beside[0]) for r in rows), (rows, beside)
    press("M")
    # After seven of the ten words
    _, rows, beside = page(f"{GAMES // 10 * 7 + 1}/{count}")
    assert beside[:2] == ["Muede Baeren", "2 disks"] and "Muede Baeren 2 disks" in rows, (rows, beside)
    press("o")
    names = list(big)
    assert wait('play "Muede Baeren" (C64, 2 files, 349696 bytes)'), "not played"
    assert wait(f"174848 bytes from the card, sum {zlib.adler32(big[names[0]]):08x}", timeout=15), "the disk arrived wrong"
    assert wait("game in 384x272", timeout=30), "no game"
    # Its ROMs are noise. From the first game up to the last one, which is in a folder.
    # One that still loads has no state to keep.
    assert wait("it has begun", timeout=150), "it never began"
    press("m6")
    assert wait("mode 480p60", timeout=20), "the mode before isn't back"
    assert wait("KB written", timeout=20), "no state is kept"
    press("@0.5", "m0", "A", "u", "@0.5")
    _, rows, beside = page(f"{count}/{count}")
    assert beside == ["Zebra", "Crossing", "CRT", "C64", "Carts"] and rows[-1] == "Zebra Crossing", (rows, beside)
    _, ask = asker(wait, port)

    def commands():
        """For reading, that the card got since the start."""
        ask("counts|", 'Ok("[')
        return int(re.findall(r"WORLD counts\| = Ok\(\"\[(\d+)", wait.log())[-1])

    before = commands()
    press("o")
    assert wait(f"sum {zlib.adler32(big[names[2]]):08x}", timeout=15), "the cartridge arrived wrong"
    # 2048 blocks and their part of the table: many at once, whatever was read before.
    assert (n := commands() - before) < 400, f"{n} commands for reading the cartridge"
    assert wait("game not started"), "noise is no cartridge"
    # The list can be read again, and Back leaves no page behind.
    press("m0", "@0.2", "0")
    assert wait(f"{count} games and 4 ROMs read in", 2, timeout=20), "not read again"
    page(f"1/{count}")
    press("bb")
    for _ in range(10):
        time.sleep(0.5)
        screenshot(qmp_path, "qemu-games")
        if not page_text("qemu-games")[0].startswith("C64 "):
            break
    else:
        raise AssertionError("still open")


def test_games():
    big = fill_games(GAMES_CARD)
    before = GAMES_CARD.read_bytes()
    log = run("games", "keys", "ready", functools.partial(games, big), ("-drive", f"if=sd,format=raw,file={GAMES_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log
    # Only the rooms for the states of two games are new: tables, folders, and the states.
    check_card(GAMES_CARD)
    after = GAMES_CARD.read_bytes()
    changed = sum(before[i:i + 512] != after[i:i + 512] for i in range(0, len(before), 512))
    for name, data in big.items():
        kept = subprocess.run(["mtype", "-i", f"{GAMES_CARD}@@1048576", f"::{name}"], check=True, stdout=subprocess.PIPE, env={**os.environ, "LC_ALL": "C.UTF-8"}).stdout
        assert kept == data, f"{name} isn't as it was"
    assert 0 < changed < 250, f"{changed} blocks written to the card"


PLAY_CARD = ROOT / "target/test-play-card.img"


def play(qmp_path, wait, port):
    """A program that shows what it gets, with ROMs of our own: from the card to the screen and back."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def until(what, good):
        end = time.monotonic() + 20
        while True:
            screenshot(qmp_path, "qemu-play")
            _, size, _, data = (ROOT / "target/qemu-play.ppm").read_bytes().split(b"\n", 3)
            if good(size, data):
                return
            assert time.monotonic() < end, f"not on the screen: {what}, {size}"
            time.sleep(0.2)

    border = lambda size, data: dot(data, 10 * 384 + 10) if size == b"384 272" else None
    press("m0")
    assert wait("3 games and 4 ROMs read in"), "list not read"
    press("Po")
    assert wait("game in 384x272", timeout=30), "no game"
    # The border is white, with the fire button black: right control on the keyboard.
    until("the game", lambda size, data: border(size, data) not in (None, b"\0\0\0") and len({data[i:i + 3] for i in range(0, len(data), 3)}) > 2)
    before = (ROOT / "target/qemu-play.ppm").read_bytes()
    # The sprite moves with the arrows.
    press(*["=4f"] * 8)
    until("another place", lambda size, data: (ROOT / "target/qemu-play.ppm").read_bytes() != before)
    # Nothing but the menu's keys works outside of it.
    press("o5")
    press("m6")
    assert wait("mode 480p60"), "the mode before isn't back"
    # A disk needs one more ROM.
    press("@0.5", "m0", "@0.2", "D", "o")
    assert wait("the 1541 DOS isn't included with Flyback: copy it to /roms/c64/dos1541.rom (16384 bytes)"), "nothing said"
    # The Amiga's is there, but another one.
    press("@0.5", "m0", "@0.2", "Z", "o")
    assert wait("wrong ROM: roms/amiga/old.rom is Kickstart 1.2, 33.180. Needed: Kickstart 1.3, 262144 bytes, for example as kick13.rom"), "not looked at"
    time.sleep(1)
    screenshot(qmp_path, "qemu-play")


OFF_CARD = ROOT / "target/test-off-card.img"


def off(how, qmp_path, wait, port):
    """Switches the device off with a game in front. QEMU ends when the firmware is told to halt."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    _, ask = asker(wait, port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    assert wait("game in 384x272", timeout=40), "no game"
    assert how != "menu" or wait(", goes on"), "its state isn't there"
    time.sleep(1)
    if how == "menu":
        # The last entry of the first menu, and not before a second look.
        press("m", "@0.3", ">", "@0.3", "u", "@0.3", "o", "@0.5", "o", "@1")
        assert "switching off" not in wait.log(), "it doesn't ask"
        # That leads back to where it was in the menu.
        press("o", "@0.5", "d", "o")
    else:
        ask("freeze|", 'Ok("done")')
        press("@1", *typed("poweroff"), ENTER)
    assert wait("off: the plug may be pulled", timeout=60), "it isn't switched off"
    time.sleep(2)
    screenshot(qmp_path, f"qemu-off-{how}")
    began = time.monotonic()
    assert not wait("never said", timeout=20) and time.monotonic() - began < 15, "it doesn't halt"


def test_off():
    fill_states(OFF_CARD)
    for how in ("shell", "menu"):
        log = run(f"off by the {how}", "keys", "ready", functools.partial(off, how), ("-drive", f"if=sd,format=raw,file={OFF_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
        assert "usb: everything stored" in log and "off: everything stored" in log and "card: all written" in log
        assert log.count("flyback 0") == 1, "it starts again"
        check_card(OFF_CARD)
        size, data = [(ROOT / f"target/qemu-off-{how}.ppm").read_bytes().split(b"\n", 3)[i] for i in (1, 3)]
        lit = sum(1 for i in range(0, len(data), 3) if max(data[i:i + 3]) > 60) * 3 / len(data)
        assert 0.002 < lit < 0.1, f"no words on black: {lit} of {size}"


def test_play():
    make_card(PLAY_CARD)
    ours = ROOT / "crates/emu-check/c64"
    with tempfile.TemporaryDirectory() as tmp:
        for name, data in {"games/c64/Probe.prg": (ours / "probe.prg").read_bytes(), "games/c64/Disk.d64": bytes(174848), "roms/c64/basic.rom": bytes(8192),
                           "roms/c64/kernal.rom": (ours / "kernal.bin").read_bytes(), "roms/c64/chargen.rom": bytes(4096), "games/amiga/Zoo.adf": bytes(901120),
                           "roms/amiga/old.rom": bytes.fromhex("11114ef900fc00d20000ffff002100b4") + bytes((256 << 10) - 16)}.items():
            path = pathlib.Path(tmp, name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        subprocess.run(["mcopy", "-s", "-i", f"{PLAY_CARD}@@1048576", f"{tmp}/games", f"{tmp}/roms", "::"], check=True)
    log = run("play", "keys", "ready", play, ("-drive", f"if=sd,format=raw,file={PLAY_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log


STATES_CARD = ROOT / "target/test-states-card.img"


def sprite(qmp_path, name="qemu-states"):
    """Where PROBE's sprite is: left and top, None without a game."""
    screenshot(qmp_path, name)
    _, size, _, data = (ROOT / f"target/{name}.ppm").read_bytes().split(b"\n", 3)
    if size != b"384 272":
        return None
    pixel = lambda x, y: dot(data, y * 384 + x)
    # Black, but for the dither; the letters of this character set are empty.
    seen = [(x, y) for y in range(40, 232) for x in range(36, 348) if max(pixel(x, y)) < 8]
    return (min(x for x, _ in seen), min(y for _, y in seen)) if seen else None


def states(again, qmp_path, wait, port):
    """Save, move on, go back, undo, reset, end; `again`: after a power cut the game goes on."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def until(what, good):
        end = time.monotonic() + 15
        while not good(at := sprite(qmp_path)):
            assert time.monotonic() < end, f"{what}: the sprite is at {at}"
            time.sleep(0.2)
        return at

    def move():
        before = sprite(qmp_path)
        press(*["=4f"] * 10)
        time.sleep(0.5)
        at = until("moved", lambda at: at and at != before)
        # On a busy computer some of the keys come later.
        while (now := (time.sleep(1), sprite(qmp_path))[1]) != at:
            at = now
        return at

    press("m0")
    assert wait("2 games and 4 ROMs read in"), "list not read"
    press("P", "o")
    assert wait("game in 384x272", timeout=30), "no game"
    if again:
        assert wait("goes on"), "didn't go on"
        until("after the power cut", lambda at: at == again[0])
        # The state on the card is a thing of the past, too.
        press("m3", "@0.3", "o")
        until("from the card", lambda at: at == again[1])
        return
    # Not the black screen before it.
    start = until("the game", lambda at: at == (168, 145))
    first = move()
    press("m2", "@0.3", "o")
    assert wait("S1: ") and wait("KB written"), "not saved"
    second = move()
    press("m3", "@0.3", "o")
    until("loaded", lambda at: at == first)
    # Back to where it was before: the last row.
    press("m3", "@0.3", "9")
    until("undone", lambda at: at == second)
    # Nothing in the fourth.
    press("m3", "@0.3", "4", "@0.2", "bb")
    until("as it was", lambda at: at == second)
    press("m5", "2")
    assert wait("game in 384x272", 2, timeout=30), "no reset"
    until("reset", lambda at: at == start)
    press("m3", "@0.3", "9")
    until("reset undone", lambda at: at == second)
    third = move()
    press("m6")
    assert wait("mode 480p60"), "not ended"
    press("@0.5", "m0", "@0.2", "P", "o")
    assert wait("game in 384x272", 3, timeout=30) and wait("goes on"), "didn't go on"
    until("goes on", lambda at: at == third)
    # The menu's opening makes a state; when it is on the card the power goes.
    fourth = move()
    before = wait.log().count("KB written")
    press("m")
    assert wait("KB written", before + 1), "the state isn't on the card"
    return fourth, first


def disk_states(qmp_path, wait, port):
    """What a game writes to its disk stays over a reset, unless somebody wants a new one."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    press("m0")
    assert wait("2 games and 4 ROMs read in"), "list not read"
    press("D", "o")
    assert wait("game in 384x272", timeout=30), "no game"
    # Minutes of the machine's time on one of the slow computers of GitHub.
    end = time.monotonic() + 150
    while sprite(qmp_path) != (168, 145):
        assert time.monotonic() < end, "the disk doesn't start"
        time.sleep(0.3)
    press(*["=1a"] * 10)  # W: writes to the disk
    time.sleep(2)
    press("m5", "2")
    assert wait("with changes on its disk", timeout=10), "changes lost"
    press("@1", "m5", "3")
    assert wait("game in 384x272", 3, timeout=10), "no reset"


def place_states(qmp_path, wait, port):
    """The commands `save` and `load`, typed in the shell: the game in front, and one behind another."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def until(what, good):
        end = time.monotonic() + 60
        while not good(at := sprite(qmp_path)):
            assert time.monotonic() < end, f"{what}: the sprite is at {at}"
            time.sleep(0.3)
        return at

    def still():
        """Where the sprite is, once it stays there."""
        at = until("the game", bool)
        while (now := (time.sleep(1), sprite(qmp_path))[1]) != at:
            at = now
        return at

    def freeze():
        begun = wait.log().count("mode 480p60 after")
        ask("freeze|", 'Ok("done")')
        assert wait("mode 480p60 after", begun + 1, timeout=30), "the screen is still the game's"
        time.sleep(0.5)

    def line(text):
        press(*typed(text), "=28")

    def saves(text, file):
        written = lambda: len(re.findall(rf"\.{file}: \d+ KB written", wait.log()))
        begun, end = written(), time.monotonic() + 60
        line(text)
        while written() == begun:
            assert time.monotonic() < end, f"{text}: nothing written"
            time.sleep(0.1)

    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    first = still()
    freeze()
    ask("entry|/c64/states/4", "Err(NotFound)")
    saves("save 4", "S4")
    ask("guest|", 'Ok("Some(Guest { title: \\"Probe\\", folder: \\"/c64\\", frozen: true')
    ask("entry|/c64/states/4", 'Ok("Entry { name: \\"4, ')
    line("go")
    still()
    press(*["=4f"] * 10)
    until("moved", lambda at: at and at != first)
    second = still()
    freeze()
    line("load 4")
    until("load 4", lambda at: at == first)
    # As after the menu's: its Undo takes it back.
    press("m3", "@0.3", "9")
    until("undone", lambda at: at == second)

    # Behind another one, which stays in front.
    freeze()
    ask("start|/games/c64/Disk.d64", 'Ok("done")')
    freeze()
    saves("save 5 probe", "S5")
    ask("guest|", 'Ok("Some(Guest { title: \\"Disk\\"')
    line("load 4 probe")
    until("load 4 probe", lambda at: at == first)
    freeze()
    line("load 5")
    until("load 5", lambda at: at == second)
    freeze()
    number = re.search(r"(\d+) /open/Probe", (ask("opened|", "Ok("), wait.log())[1].rsplit("WORLD opened|", 1)[1])[1]
    ask(f"save|{number}|9", "Err(NotFound)")
    ask("save|99|1", "Err(NoGuest)")
    ask(f"save|{number}|4", 'Ok("done")')
    quiet(answered)


def fill_states(card, mb=64):
    make_card(card, mb)
    ours = ROOT / "crates/emu-check/c64"
    image = card.with_suffix(".d64")
    subprocess.run([ROOT / "target/release/examples/image", image], check=True)
    with tempfile.TemporaryDirectory() as tmp:
        for name, data in {"games/c64/Probe.prg": (ours / "probe.prg").read_bytes(), "games/c64/Disk.d64": image.read_bytes(), "roms/c64/basic.rom": bytes(8192),
                           "roms/c64/kernal.rom": (ours / "kernal.bin").read_bytes(), "roms/c64/dos1541.rom": (ours / "dos.bin").read_bytes(), "roms/c64/chargen.rom": bytes(4096)}.items():
            path = pathlib.Path(tmp, name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        subprocess.run(["mcopy", "-s", "-i", f"{card}@@1048576", f"{tmp}/games", f"{tmp}/roms", "::"], check=True)


def test_states():
    fill_states(STATES_CARD)
    result = []
    extra = ("-drive", f"if=sd,format=raw,file={STATES_CARD}")
    for name, after in (("states", lambda *a: result.append(states(None, *a))), ("states again", lambda *a: states(result[0], *a)), ("states of a disk", disk_states), ("states by command", place_states)):
        log = run(name, "keys", "ready", after, extra)
        assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log, name
        check_card(STATES_CARD)


def through_time(what, qmp_path, wait, port):
    """Back in a game as long as keys are held, and from the menu; or forward, faster than time."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def until(what, good):
        end = time.monotonic() + 60
        while not good(at := sprite(qmp_path, f"qemu-{name}")):
            assert time.monotonic() < end, f"{what}: the sprite is at {at}"
            time.sleep(0.1)
        return at

    def still():
        # A slow computer shows few pictures: one second without a new one says nothing yet.
        at, same = until("the game", bool), 0
        while same < (3 if what == "forward" else 1):
            time.sleep(1)
            now = sprite(qmp_path, f"qemu-{name}")
            at, same = now, same + 1 if now == at else 0
        return at

    def moved(*how):
        before = still()
        press(*how)
        until("moved", lambda at: at and at != before)
        return still()

    def counted(pattern, n):
        """The numbers of the n-th line like this."""
        end = time.monotonic() + 30
        while len(found := re.findall(pattern, wait.log())) < n:
            assert time.monotonic() < end, f"not {n} times: {pattern}"
            time.sleep(0.1)
        return [int(v) for v in found[n - 1]]

    name = what
    right = ["=4f"] * 10
    press("m0")
    assert wait("2 games and 4 ROMs read in"), "list not read"
    press("P", "o")
    assert wait("game in 384x272", timeout=30), "no game"
    start = until("the game", lambda at: at == (168, 145))
    if what == "forward":
        line = r"forward: (\d+) pictures in (\d+) ms, (\d+) of them shown"
        # With the arrow held it goes as far in less time; how fast is a matter of the computer.
        press("[e3+4e", "@2", "]4e+e3")
        pictures, _, shown = counted(line, 1)
        assert pictures > shown > 0, (pictures, shown)
        # It only goes on without the keys if it is switched on, by keys or in the menu.
        for i, switch in enumerate((["=4d+e3"], ["m", "@0.3", "F", "o"])):
            press(*switch, "@1")
            assert len(re.findall(line, wait.log())) == i + 1, "it ended by itself"
            # Faster than time a press lasts for many pictures, more of them on a slow computer: one there and one back, or it leaves the screen.
            at = moved(["=4f", "=50"][i])
            press(*switch)
            pictures, _, shown = counted(line, i + 2)
            assert pictures > shown > 0, (pictures, shown)
            assert still() == at, "it went on moving"
        # The keys are nobody's while there is no Super.
        press("[4e", "]4e", "@1")
        assert len(re.findall(line, wait.log())) == 3
        # Nor does it stay on for the next game.
        press("=4d+e3", "@1", "m6")
        counted(line, 4)
        asker(wait, port)[1]("start|/games/c64/Probe.prg", 'Ok("done")')
        assert wait("game in 384x272", 2, timeout=30) and wait("it has begun ", 2, timeout=30), "no second game"
        time.sleep(2)
        # So this switches it on. Were it on, it would end it.
        press("=4d+e3", "@1")
        assert len(re.findall(line, wait.log())) == 4, "the next game went fast, too"
        press("=4d+e3")
        counted(line, 5)
        return
    line = r"back: (\d+) pictures in \d+ ms, (\d+) more in (\d+) marks"
    time.sleep(3)
    first = moved(*right)
    second = moved(*right)
    # Held until it is where it was, and then on from there.
    press("[e3+4b")
    until("back", lambda at: at == first)
    press("]4b+e3")
    gone, left, _ = counted(line, 1)
    assert gone > 20 and left > 20, (gone, left)
    assert moved(*["=50"] * 5) not in (first, second)
    # As far as it goes, where it stays.
    press("[e3+4b")
    until("the beginning", lambda at: at == start)
    end = time.monotonic() + 60
    while time.monotonic() < end:
        time.sleep(3)
        press("]4b+e3")
        if counted(line, len(re.findall(line, wait.log())))[1] == 0:
            break
        press("[e3+4b")
    else:
        raise AssertionError("no end")
    assert still() == start
    # It is the machine of then that is saved, and whoever loads a state can go back to before that.
    third = moved(*right)
    press("m2", "@0.3", "o")
    assert wait("S1: ") and wait("KB written"), "not saved"
    fourth = moved(*right)
    time.sleep(2)
    press("m3", "@0.3", "o")
    until("loaded", lambda at: at == third)
    time.sleep(1)
    press("[e3+4b")
    until("before it was loaded", lambda at: at == fourth)
    press("]4b+e3")
    # Undo is still about what was loaded.
    press("m3", "@0.3", "9")
    until("undone", lambda at: at == fourth)
    # From the menu: some seconds at once.
    fifth = moved(*right)
    count = len(re.findall(line, wait.log()))
    press("m", "@0.3", "B", "o")
    gone, left, _ = counted(line, count + 1)
    assert gone >= 490 or left == 0, (gone, left)
    until("ten seconds back", lambda at: at != fifth)
    # Another machine has nothing to go back to: at most the last moments.
    press("m5", "2")
    assert wait("game in 384x272", 2, timeout=30), "no reset"
    until("reset", lambda at: at == start)
    press("[e3+4b", "@2", "]4b+e3")
    assert still() == start
    quiet(asker(wait, port)[0])


def in_time(what):
    fill_states(card := ROOT / f"target/test-{what}-card.img")
    log = run(what, "keys", "ready", functools.partial(through_time, what), ("-drive", f"if=sd,format=raw,file={card}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crash" not in log, what
    check_card(card)


def test_rewind():
    in_time("rewind")


def test_forward():
    in_time("forward")


def ahead(_qmp_path, wait, port):
    """A game that answers after two pictures does so after one, or at once, for this game or for all of its system."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)
    line = r"lag: (\d+) vsyncs, (\d+) pictures"

    def lag():
        """Of most of some presses and releases, in pictures. Where QEMU is nearly as fast as a Pi, now and then a picture comes too late to be drawn, or
        the next one while it is drawn: then it is one more or less."""
        time.sleep(1)
        before = len(re.findall(line, wait.log()))
        for i in range(8):
            press("^" if i % 2 else "^a")
            assert wait("lag: ", before + i + 1), "the border stays as it is"
            time.sleep(0.1 + 0.013 * i)
        found = re.findall(line, wait.log())[before:]
        times = [int(n) for said in re.findall(r"^(lag: .*)", wait.log(), re.M) for n in re.findall(r"\d+", said)]
        assert max(times) < 10_000_000, "a time before the beginning"
        print("lag: vsyncs", [int(v) for v, _ in found], "pictures", [int(p) for _, p in found])
        most, count = collections.Counter(int(p) for _, p in found).most_common(1)[0]
        assert count >= 6, "it differs from press to press"
        return most

    ask("start|/games/c64/Lag.prg", 'Ok("done")')
    assert wait("game in 384x272", timeout=30) and wait("it has begun ", timeout=30), "no game"
    ask("options|", 'Ok("drive-sound as set (loud) | run-ahead as set (off) | modem off")')
    assert lag() == 2 and "run-ahead:" not in wait.log(), "it isn't off by default"
    for value, pictures in ((2, 1), (3, 0)):
        ask(f"option|run-ahead|{value}", 'Ok("done")')
        assert wait(f"run-ahead: {value - 1} pictures"), "it doesn't hold at once"
        assert lag() == pictures, f"{value - 1} ahead"
    # A state is of the machine that isn't ahead, and so is what goes on from it.
    press("m2", "@0.3", "o")
    assert wait("S1: ") and wait("KB written"), "not saved"
    press("m3", "@0.3", "o")
    assert lag() == 0, "after a state"
    # Nothing is ahead while it goes fast or back, and it goes on after that.
    press("[e3+4e", "@1", "]4e+e3", "[e3+4b", "@1", "]4b+e3")
    assert wait("forward: ") and wait("back: "), "it doesn't go fast, or not back"
    assert lag() == 0, "after going back"
    # For all games in the menu, where this one goes with them again: the row behind those of the game.
    ask("option|run-ahead|0", 'Ok("done")')
    assert wait("run-ahead: 0 pictures"), "it is still on"
    press("m", "@0.3", "SS", "o", "@0.3", "dddo", "@0.3", "m")
    ask("options|", 'Ok("drive-sound as set (loud) | run-ahead as set (1) | modem off")')
    assert lag() == 1, "in all games"
    quiet(answered)
    ask("read|/saves/C64/C64.CFG|0", r'Ok("12 \"run-ahead 1')
    press("m6")
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    assert wait("game in 384x272", 2, timeout=30), "no other game"
    end = time.monotonic() + 30
    while "run-ahead: 1 pictures" not in wait.log().rsplit("game in 384x272", 1)[1]:
        assert time.monotonic() < end, "not in another game"
        time.sleep(0.2)
    quiet(answered)


def test_ahead():
    fill_states(card := ROOT / "target/test-ahead-card.img")
    subprocess.run(["mcopy", "-i", f"{card}@@1048576", ROOT / "crates/emu-check/c64/lag.prg", "::games/c64/Lag.prg"], check=True)
    log = run("ahead", "keys", "ready", ahead, ("-drive", f"if=sd,format=raw,file={card}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crash" not in log
    check_card(card)


def is_whole_state(data):
    """What crates/saves/src/file.rs asks of one."""
    if data[:8] not in (b"LBSAVE1\n", b"LBSAVE2\n"):
        return False
    size = int.from_bytes(data[28:32], "little")
    state, most = data[len(data) - (size + 511) // 512 * 512:][:size], (1 << 64) - 1
    total = size
    for i in range(0, size, 8):
        for value in [int.from_bytes(state[i:i + 8], "little")] if size - i >= 8 else state[i:]:
            total = (total ^ value) * 0x9e3779b97f4a7c15 & most
            total = (total << 29 | total >> 35) & most
    return size > 0 and total == int.from_bytes(data[40:48], "little")


CUT_CARD = ROOT / "target/test-cut-card.img"


def writes_to(log):
    """What QEMU's driver blklogwrites has written down, in its order: where in the image, and the bytes. (As Linux's dm-log-writes: a block for
    all of it, then a block for each write with its place, length and kind, and the data behind it.)"""
    data, sector = log.read_bytes(), 512
    # The first block would say how many there are, but it is only written when the card is told to store, and QEMU is killed before: up to the last whole one.
    at, writes = sector, []
    while at + sector <= len(data):
        place, count, flags, _ = struct.unpack_from("<4Q", data, at)
        assert not flags & ~3, f"neither a write nor a flush: {flags:#x}"
        if at + (1 + count) * sector > len(data):
            break
        if count:
            writes.append((place * sector, data[at + sector:at + (1 + count) * sector]))
        at += (1 + count) * sector
    return writes


def test_saved_cut():
    """The power goes while a state is written over an older one: one of them is whole, whenever that is.

    Nothing of it depends on the clock: every write of one save is recorded, and the card is looked at as it was after each of them. Some cuts of a
    real machine at random times are beside it."""
    fill_states(CUT_CARD)
    drive = f"if=sd,format=raw,file={CUT_CARD}"

    def saves(again, wait_for, writes, qmp_path, wait, port):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        press = functools.partial(keys.press, "127.0.0.1", port=port)
        press("m0")
        assert wait("2 games and 4 ROMs read in"), "list not read"
        press("P", "o")
        assert wait("goes on" if again else "game in 384x272", timeout=30), "no game"
        press("@1", *["=4f"] * 5, "@0.5", "m2")
        # The menu's opening makes a state, too.
        quiet(asker(wait, port)[0])
        if wait_for is not None:
            # So slow that the power goes in the middle of it.
            command(qmp_path, "block_set_io_throttle", device="sd0", bps=0, bps_rd=0, bps_wr=0, iops=0, iops_rd=0, iops_wr=writes)
        press("1")
        if wait_for is None:
            assert wait(".S1: ") and wait("KB written"), "not saved"
            quiet(asker(wait, port)[0])
        else:
            time.sleep(wait_for)

    def state(card=CUT_CARD):
        """What the state's name has, or nothing, and whether the new one's name is still there."""
        listed = subprocess.run(["mdir", "-b", "-/", "-i", f"{card}@@1M", "::/saves"], stdout=subprocess.PIPE, check=True, text=True).stdout.split("\n")
        names = {n.lower().rsplit("/", 1)[-1].partition(".")[2]: n for n in listed}
        if "s1" not in names:
            return b"", "s1.new" in names
        # One that can't be read to its end isn't whole: whoever asks finds that out.
        return subprocess.run(["mtype", "-i", f"{card}@@1M", names["s1"]], stdout=subprocess.PIPE).stdout, "s1.new" in names

    def saved(name, again, drive):
        log = run(name, "keys", "ready", functools.partial(saves, again, None, 0), ("-drive", drive))
        assert "not written" not in log

    def after_each_write(name, card):
        """Saves over the state on this card. What it was like after each write, in short; and the card as it was between the two names."""
        replay, middle, log = (card.with_name(f"{card.name}.{what}") for what in ("replay", "middle", "writes"))
        shutil.copy(card, replay)
        log.write_bytes(b"")
        old, seen = state(card)[0], []
        saved(name, True, f"if=sd,driver=blklogwrites,file.driver=raw,file.file.filename={card},log.driver=file,log.filename={log}")
        new, both = state(card)
        assert is_whole_state(new) and new != old and not both
        with replay.open("r+b", buffering=0) as f:
            for n, (place, data) in enumerate(writes_to(log)):
                f.seek(place)
                f.write(data)
                now, both = state(replay)
                assert now in (old, new), f"{name}, after write {n}: neither the old nor the new one, {len(now)} bytes"
                was = ("old" if now == old else "new") + (", both names" if both else "")
                if [was] != seen[-1:]:
                    print(f"saved_cut: {name}, after write {n}: {was}")
                    seen.append(was)
                    if was == "new, both names":
                        shutil.copy(replay, middle)
        assert replay.read_bytes() == card.read_bytes(), "not all writes are in the log"
        check_card(card, cut=True, behind=True)
        replay.unlink()
        log.unlink()
        return seen, middle

    saved("saved", False, drive)
    old = state()[0]
    assert is_whole_state(old) and not is_whole_state(old[:-600] + bytes(600))
    seen, middle = after_each_write("saved over it", CUT_CARD)
    # The menu's opening writes a state of its own before, which has another name.
    assert seen == ["old", "old, both names", "new, both names", "new"], seen
    # A cut in the middle leaves two names for the same contents. The next save brings that in order, and the power may go then, too: what it writes
    # must not lie where the only good state is.
    seen, again = after_each_write("saved after a cut between the names", middle)
    assert seen[0] == "old, both names" and seen[-2:] == ["new, both names", "new"], seen
    middle.unlink()
    again.unlink()

    for cut in range(3):
        after = random.uniform(0.1, 2.5)
        print(f"saved_cut: after {after:.2f} s")
        run("saved, power cut", "keys", "ready", functools.partial(saves, True, after, 60), ("-drive", drive))
        now = state()[0]
        assert is_whole_state(now), f"cut after {after:.2f} s: neither the old nor the new one"
    saved("saved after the cuts", True, drive)
    assert is_whole_state(state()[0]) and not state()[1]
    check_card(CUT_CARD, cut=True, behind=True)


GROW_CARD = ROOT / "target/test-grow-card.img"
GROWN = 131072 * 512
FRESH = b"luneo-beam: fresh card, may grow"


def grow_card(card, fresh):
    """A card of 4 GB with what is in the image, and some files more."""
    make_card(card)
    subprocess.run(["mlabel", "-i", f"{card}@@1M", "::FLYBACK" if fresh else "::LUNEO-BEAM"], check=True)
    with tempfile.TemporaryDirectory() as tmp:
        for i in range(40):
            path = pathlib.Path(tmp, "games", "c64" if i % 2 else "A long name of a folder", f"Game number {i}.prg")
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(random.Random(i).randbytes(i * 1777))
        pathlib.Path(tmp, "many.bin").write_bytes(random.Random(99).randbytes(3_000_000))
        subprocess.run(["mcopy", "-s", "-i", f"{card}@@1M", f"{tmp}/games", f"{tmp}/many.bin", "::"], check=True)
    with card.open("r+b") as f:
        f.truncate(4 << 30)
        if fresh:
            f.seek(256)
            f.write(FRESH)


def grow_tree(card, at):
    """All files of the partition that begins there, read by mtools."""
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(["mcopy", "-s", "-Q", "-i", f"{card}@@{at}", "::*", tmp], check=True)
        return {str(p.relative_to(tmp)): p.read_bytes() if p.is_file() else None for p in pathlib.Path(tmp).rglob("*")}


def grow_table(card):
    """Start and length of the partitions, and whether the marks are there."""
    with card.open("rb") as f:
        block = f.read(512)
    entries = [struct.unpack("<II", block[454 + 16 * i:462 + 16 * i]) for i in range(4)]
    return [e for e in entries if e != (0, 0)], FRESH in block, b"tries partition two" in block


def check_grown(card):
    with tempfile.NamedTemporaryFile(dir=ROOT / "target") as f:
        subprocess.run(["dd", f"if={card}", f"of={f.name}", "bs=4M", "skip=16", "conv=sparse", "status=none"], check=True)
        check_files(f.name)


def grow_boot(name, card, partition, after, until="flyback 0", kernel="keys", trial=0):
    """What the firmware does: starts from this partition. QEMU ends where the Raspberry Pi would start anew."""
    tree = device_tree(trial, 1700000001, partition)[1]  # not the file of another test
    log = run(name, kernel, until, after, ("-drive", f"if=sd,format=raw,file={card}", "-dtb", tree, "-no-reboot"))
    assert "PANIC" not in log and "EXCEPTION" not in log, name
    return log


def test_grow():
    """A fresh image on a larger card: it grows, starts from the new partition, and everything is there. Then a card in use."""
    card = GROW_CARD
    try:
        grow_card(card, True)
        files = grow_tree(card, "1M")
        old, new = (2048, 129024), (131072, (4 << 21) - 131072)

        # The power goes while it copies.
        grow_boot("grow, power cut", card, 1, lambda _, wait, port: wait("grow: begins", timeout=20))
        assert grow_table(card) == ([old], True, False) and grow_tree(card, "1M") == files

        again = lambda _, wait, port: wait("restart from partition 2", timeout=180) and time.sleep(1)
        assert "copied and compared" in grow_boot("grow", card, 1, again), "didn't grow"
        assert grow_table(card) == ([old, new], True, True) and grow_tree(card, "1M") == files and grow_tree(card, GROWN) == files

        # Something else than what the firmware was asked for has started: back, and once more from the beginning.
        log = grow_boot("grow, not from there", card, 1, again)
        assert grow_table(card) == ([old, new], True, True) and "copied and compared" in log

        def use(first, qmp_path, wait, port):
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            answered, ask = asker(wait, port)
            ask("list|/games/A long name of a folder", 'Ok("Game number 0.prg')
            if first:
                ask("room|/", 'Ok("Room { free: 42')
                assert wait("KB free of", timeout=180), "never counted"
                has_folders(answered)
                ask("write|/home/here.txt|0|Hallo |2000", 'Ok("done")')
                ask("set|volume|40", 'Ok("done")')
                ask("write|/home/more.txt|0|Hallo |2000", 'Ok("done")')
                quiet(answered)
                time.sleep(2)
            else:
                ask("setting|volume", 'Ok("Some(Setting { value: 40')
                ask("read|/home/here.txt|11994", 'Ok("6 \\"Hallo')

        log = grow_boot("grown", card, 2, functools.partial(use, True))
        assert "it is the only one now" in log
        assert grow_table(card) == ([new], False, False)
        check_grown(card)
        now = grow_tree(card, GROWN)
        assert {name: data for name, data in now.items() if name in files} == files and "home/here.txt" in now
        # The usual start: the first and only partition.
        log = grow_boot("grown, again", card, 1, functools.partial(use, False))
        assert "partition 1, looked at" in log and "grow:" not in log
        check_grown(card)

        # Updates find their places there.
        log = grow_boot("grown, install", card, 1, install, kernel="card")
        assert b"kernel=kernelb.img" in grow_tree(card, GROWN)["TRYBOOT.TXT"]
        log = grow_boot("grown, trial", card, 1, lambda _, wait, port: wait("is permanent", timeout=20), kernel="card", trial=1)
        now = grow_tree(card, GROWN)
        now = {name.lower(): data for name, data in now.items()}
        assert b"kernel=kernelb.img" in now["config.txt"] and now["kernelb.img"] == (ROOT / "target/test-card.img").read_bytes()
        check_grown(card)

        # A card in use stays as it is until somebody wants it.
        grow_card(card, False)

        def wanted(qmp_path, wait, port):
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            press = functools.partial(keys.press, "127.0.0.1", port=port)
            time.sleep(1)
            press(ENTER, "@0.5", ENTER)
            assert wait("post: over", timeout=30), "the start was never told to its end"
            time.sleep(0.5)
            press(*typed("grow"), ENTER)
            question(asker(wait, port)[1], wait)
            screenshot(qmp_path, "qemu-grow-question")
            press("=4f", "@0.3", ENTER)
            assert wait("grow: asked for", timeout=20), "not asked for"
            assert wait("card: all written", timeout=20), "no restart"
            time.sleep(1)

        log = grow_boot("grow, wanted", card, 1, wanted)
        assert "grow: begins" not in log and grow_table(card) == ([old], False, False)
        files = grow_tree(card, "1M")

        def page(qmp_path, wait, port):
            if wait("grow: begins", timeout=20):
                time.sleep(0.5)
                screenshot(qmp_path, "qemu-grow-page")
                again(qmp_path, wait, port)

        grow_boot("grow, asked for", card, 1, page)
        assert grow_table(card) == ([old, new], False, True)
        # The bootloader can't do it, or somebody has switched it off and on: it isn't tried for ever.
        subprocess.run(["cp", "--sparse=always", card, card.with_suffix(".trial")], check=True)
        log = grow_boot("grow, no start", card, 1, lambda _, wait, port: wait("ready", timeout=20))
        assert "didn't start from the new partition" in log and grow_table(card) == ([old], False, False) and grow_tree(card, "1M") == files
        card.with_suffix(".trial").replace(card)
        log = grow_boot("grown card in use", card, 2, lambda _, wait, port: wait("ready", timeout=30))
        assert grow_table(card) == ([new], False, False) and grow_tree(card, GROWN) == files
        check_grown(card)
    finally:
        card.unlink(missing_ok=True)
        card.with_suffix(".trial").unlink(missing_ok=True)


WORLD_CARD = ROOT / "target/test-world-card.img"
FAULTS_CARD = ROOT / "target/test-faults-card.img"


def question(ask, wait, words="<", timeout=60):
    """Until the shell is in front and shows a question with these words, or any with buttons. Whoever answers earlier says something else."""
    end = time.monotonic() + timeout
    while True:
        ask("question|", 'Ok("')
        if words in (shown := wait.log().rpartition("WORLD question| = ")[2].splitlines()[0]):
            return
        assert time.monotonic() < end, f"{words}: never asked, but {shown}"
        time.sleep(0.2)


def asker(wait, port):
    """Two functions that ask the kernel's world something: whether the answer begins like this, and that it does."""
    def answered(line, want, timeout=20):
        """Whether the answer begins like this. Those to the same question from before don't count, whatever was wanted of them."""
        answer = f"WORLD {line} = {want}"
        before = wait.log().count(answer)
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.sendto(b"LB-ASK " + line.encode(), ("127.0.0.1", port))
        if not wait(answer, before + 1, timeout):
            return False
        # The rest of the line may still be on its way, and whoever asked reads it in the log.
        end = time.monotonic() + 10
        while "\n" not in wait.log().rsplit(answer, 1)[1]:
            assert time.monotonic() < end, f"half an answer: {answer}"
            time.sleep(0.02)
        return True

    def ask(line, want):
        # On a busy computer the card alone may take ten times as long as usual.
        begin = len(wait.log())
        if not answered(line, want, 60):
            others = [l.partition(" = ")[2].strip() for l in wait.log()[begin:].splitlines() if l.startswith(f"WORLD {line} = ")]
            raise AssertionError(f"{line}: not {want}, but {others or 'no answer'}")

    return answered, ask


def has_folders(answered):
    """A start from the card makes the folders for people itself, a moment after everything else."""
    end = time.monotonic() + 60
    while not answered("entry|/home/bin", 'Ok("Entry', 1):
        assert time.monotonic() < end, "the start makes no /home/bin"
        time.sleep(0.1)


def poured(kb, mb):
    """The sum of what `pour` writes, as `drink` tells it (measure.rs)."""
    most, total = (1 << 64) - 1, 0
    piece = bytes((i * 2_654_435_761 & 0xFFFFFFFF) >> 24 for i in range(kb << 10))
    words = struct.unpack(f"<{len(piece) // 8}Q", piece)
    for block in range(mb << 11):
        at = block % (kb * 2) * 64
        for word in (block, *words[at + 1:at + 64]):
            total = (total ^ word) * 0x9E3779B97F4A7C15 & most
            total = (total << 29 | total >> 35) & most
    return f"{total:016x}"


def quiet(answered):
    """Until everything is on the card, so that QEMU isn't stopped in the middle of it. A state that is being made comes a little later."""
    for _ in range(3):
        time.sleep(0.5)
        assert answered("quiet|", 'Ok("yes")', 60), "something is written for ever"


def world(again, qmp_path, wait, port):
    """Files, the game as a folder, its states: what the shell will ask for. `again`: after a power cut."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)

    def until(what, good):
        end = time.monotonic() + 15
        while not good(at := sprite(qmp_path, "qemu-world")):
            assert time.monotonic() < end, f"{what}: the sprite is at {at}"
            time.sleep(0.2)

    if again:
        ask("last|", 'Ok("(\\"Probe\\", \\"/games/c64/Probe.prg\\")")')
        ask("list|/", 'Ok("apps:Folder:0 | c64:Folder:0 | ')
        ask("list|/c64", 'Ok("states:Folder:0")')
        ask("read|/c64/cpu/a", "Err(NoGuest)")
        ask("list|/c64/states", 'Ok("last, ')
        ask("start|/c64/states/last", 'Ok("done")')
        assert wait("goes on"), "didn't go on"
        ask("read|/c64/video/background", 'Ok("1 \\"5')
        ask("end|", 'Ok("done")')
        return
    ask("list|/", 'Ok("apps:Folder:0 | games:Folder:0 | roms:Folder:0 | ')
    ask("list|/games/c64", 'Ok("Disk.d64:Game:174848 | Probe.prg:Game:')
    ask("guest|", 'Ok("None None")')
    ask("folder|/home", 'Ok("done")')
    ask("write|/home/Grüße an alle.txt|0|Hallo |2000", 'Ok("done")')
    ask("write|/home/Grüße an alle.txt|12000|Welt", 'Ok("done")')
    ask("read|/HOME/grüße an ALLE.txt|11994", 'Ok("10 \\"Hallo Welt')
    ask("rename|/home/Grüße an alle.txt|/home/grüße.txt", 'Ok("done")')
    ask("list|/home", 'Ok("grüße.txt:File:12004")')
    ask("remove|/home", "Err(NotEmpty)")
    ask("remove|/config.txt", "Err(ReadOnly)")
    ask("rename|/games/c64/Probe.prg|/c64/disk/a.prg", "Err(NotFound)")
    ask("start|/home/grüße.txt", "Err(NoGuest)")
    ask("start|/games/c64/nothing.prg", "Err(NotFound)")
    ask("setting|volume", 'Ok("Some(Setting { value: 100')
    ask("set|volume|40", 'Ok("done")')
    ask("set|volume|101", "Err(Other")

    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    until("the game", lambda at: at == (168, 145))
    ask("guest|", 'Ok("Some(Guest { title: \\"Probe\\", folder: \\"/c64\\", frozen: false')
    ask("freeze|", 'Ok("done")')
    assert wait("mode 480p60"), "the screen is still the game's"
    ask("list|/c64", 'Ok("cpu:Folder:0 | sound:Folder:0 | states:Folder:0 | video:Folder:0 | memory:File:65536")')
    ask("read|/c64/cpu/pc", 'Ok("5 \\"$')
    ask("write|/c64/video/background|0|5", 'Ok("done")')
    ask("write|/c64/memory|1024|HI", 'Ok("done")')
    ask("read|/c64/memory|1024", 'Ok("64 \\"HI')
    ask("rename|/home/grüße.txt|/c64/a", "Err(Other")
    ask("list|/c64/states", 'Ok("last, saved:State:')
    ask("go on|", 'Ok("done")')
    until("goes on", lambda at: at == (168, 145))
    ask("freeze|", 'Ok("done")')
    assert wait("mode 480p60", 2), "the screen is still the game's"
    # The state from before the change is the last one until this one is there.
    assert wait("KB written", 2), "no second state"
    ask("list|/c64/states", 'Ok("last, saved:State:')
    ask("read|/c64/states/last", 'Ok("64 \\"LBSAVE1')
    ask("start|/c64/states/last", 'Ok("done")')
    until("goes on from its state", lambda at: at == (168, 145))
    ask("start|/games/c64/Disk.d64", 'Ok("done")')
    # Until the disk has loaded and its drive stands still.
    # A computer with few processors takes ten times as long for a picture.
    end = time.monotonic() + 180
    while sprite(qmp_path, "qemu-world") != (168, 145):
        assert time.monotonic() < end, "the disk doesn't start"
        time.sleep(0.3)
    ask("freeze|", 'Ok("done")')
    ask("list|/c64/disk", 'Ok("probe.prg:File:')
    while not answered("write|/c64/disk/new.seq|0|text", 'Ok("done")', timeout=2):
        assert time.monotonic() < end, "the drive never stands still"
        ask("go on|", 'Ok("done")')
        time.sleep(3)
        ask("freeze|", 'Ok("done")')
    ask("read|/c64/disk/new.seq", 'Ok("4 \\"text')
    ask("room|/c64/disk", 'Ok("Room { free: ')
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    assert wait("goes on"), "didn't go on"
    ask("start|/games/c64/Disk.d64", 'Ok("done")')
    ask("read|/c64/disk/new.seq", 'Ok("4 \\"text')
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    ask("remove|/home/grüße.txt", 'Ok("done")')
    if not again:
        # The volume that was set above.
        assert wait("autoexec: the settings are in it"), "a setting isn't in autoexec.sh"
        ask("remove|/home/autoexec.sh", 'Ok("done")')
    ask("remove|/home", 'Ok("done")')
    ask("list|/", 'Ok("apps:Folder:0 | c64:Folder:0 | games:Folder:0 | open:Folder:0 | roms:Folder:0 | saves:Folder:0 | ')
    ask("room|/", 'Ok("Room { free: ')
    # What follows from the changes, and the note which game was the last.
    quiet(answered)


def test_world():
    fill_states(WORLD_CARD)
    extra = ("-drive", f"if=sd,format=raw,file={WORLD_CARD}")
    for again in (False, True):
        log = run("world again" if again else "world", "keys", "ready", functools.partial(world, again), extra)
        # Settings that are saved meanwhile interrupt a state: it has to be there a moment later.
        for name in re.findall(r"(\S+) not written yet: Card\(Interrupted\)", log):
            assert re.search(rf"{re.escape(name)} not written yet.*{re.escape(name)}: \d+ KB written", log, re.S), f"{name} never came"
        rest = log.replace("not written yet: Card(Interrupted)", "")
        assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in rest and "not noted" not in log
        check_card(WORLD_CARD)


def faults(qmp_path, wait, port):
    """Faults of the card's line, while it writes and while it reads: the first one makes it slower, and all of it is as it should be."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    ask("folder|/home", 'Ok("done")')
    ask("pour|/home/a.bin|64|2", 'Ok("2048 KB')
    ask("drink|/home/a.bin|64|2", 'Ok("2048 KB')
    for steps in (3, 40, 90):
        ask(f"stumble|{steps}", 'Ok("done")')
        ask("pour|/home/b.bin|64|2", 'Ok("2048 KB')
        ask(f"stumble|{steps + 1}", 'Ok("done")')
        ask("drink|/home/b.bin|64|2", 'Ok("2048 KB')
    assert "at 50 MHz, from now on 25 MHz" in wait.log(), "the card was never fast, or no fault was seen"
    sums = re.findall(r"WORLD drink\|/home/.* sum (\w+)", wait.log())
    assert sums == [poured(64, 2)] * 4, f"not what was written: {sums}, not {poured(64, 2)}"
    ask("remove|/home/a.bin", 'Ok("done")')
    ask("remove|/home/b.bin", 'Ok("done")')
    quiet(answered)


def test_faults():
    fill_states(FAULTS_CARD)
    log = run("faults", "keys", "ready", faults, ("-drive", f"if=sd,format=raw,file={FAULTS_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log
    # What a fault interrupts is written anew: the rest is as after a power cut.
    check_card(FAULTS_CARD, cut=True, behind=True)


def command(qmp_path, name, **arguments):
    """One command for QEMU itself."""
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(60)
        s.connect(qmp_path)
        f = s.makefile("rw")
        f.readline()
        for line in ({"execute": "qmp_capabilities"}, {"execute": name, "arguments": arguments}):
            f.write(json.dumps(line) + "\n")
            f.flush()
            while "return" not in (answer := json.loads(f.readline())):
                assert "error" not in answer, f"{name}: {answer}"
    return answer["return"]


def status(qmp_path):
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(60)
        s.connect(qmp_path)
        f = s.makefile("rw")
        f.readline()
        for name in ("qmp_capabilities", "query-status"):
            f.write(json.dumps({"execute": name}) + "\n")
            f.flush()
            while '"return"' not in (answer := f.readline()):
                pass
        return answer


STICK_MB = 64
# Of a disk with holes: see usb_sim.rs.
PIECE = 256 << 10


class Sticks:
    """Images of sticks: QEMU has them in RAM, where the kernel with usb-sim plugs them in (crates/kernel/src/usb_sim.rs)."""

    def __init__(self, folder):
        self.folder, self.files, self.at, self.large = folder, {}, {}, {}

    def make(self, n, label, fat=32, table=True, cluster=None):
        file = self.files[n] = self.folder / f"stick{n}.img"
        with file.open("wb") as f:
            f.truncate(STICK_MB << 20)
        self.at[n] = 1 << 20 if table else 0
        if table:
            subprocess.run(["sfdisk", "--quiet", "--label", "dos", file], input=b"start=2048, type=c", check=True)
        # Clusters like those of a stick that is much larger, as far as it goes.
        subprocess.run(["mkfs.fat", "-F", str(fat), "-s", str(cluster or (1 if fat == 32 else 4)), "-n", label, *(["--offset", "2048"] if table else []), file, str((STICK_MB << 10) - (self.at[n] >> 10))],
                       check=True, stdout=subprocess.DEVNULL)

    def make_exfat(self, n, label):
        file = self.files[n] = self.folder / f"stick{n}.img"
        self.at[n] = 1 << 20
        part = self.folder / "part.img"
        for f, size in ((file, STICK_MB << 20), (part, (STICK_MB - 1) << 20)):
            with f.open("wb") as f:
                f.truncate(size)
        subprocess.run(["sfdisk", "--quiet", "--label", "dos", file], input=b"start=2048, type=7", check=True)
        subprocess.run(["mkfs.exfat", "-L", label, part], check=True, stdout=subprocess.DEVNULL)
        with file.open("r+b") as f:
            f.seek(1 << 20)
            f.write(part.read_bytes())

    def put(self, n, *files, to="::"):
        subprocess.run(["mcopy", "-s", "-i", f"{self.files[n]}@@{self.at[n]}", *files, to], check=True)

    def get(self, n, name):
        return subprocess.run(["mtype", "-i", f"{self.large.get(n, self.files[n])}@@{self.at[n]}", f"::{name}"], check=True, stdout=subprocess.PIPE).stdout

    def extra(self):
        return [word for n, file in self.files.items() for word in ("-device", f"loader,file={file},addr={0x4000_0000 + n * 0x0800_0000:#x},force-raw=on")]

    def there(self, *some):
        """These are plugged in from the start."""
        return [word for n in some for word in ("-device", f"loader,addr={0x5fff_f000 + n * 4:#x},data={STICK_MB << 10},data-len=4")]

    def make_large(self, n, label, clusters, size=2_000_398_934_016):
        """A disk with FAT32 that is much larger than this RAM: QEMU gets only the pieces that aren't empty (`Holes` in usb_sim.rs)."""
        file = self.folder / f"disk{n}.img"
        file.unlink(missing_ok=True)
        with file.open("wb") as f:
            f.truncate(size)
        self.at[n] = 4 << 20
        blocks = (size - self.at[n]) // 512 // 8192 * 8192
        subprocess.run(["sfdisk", "--quiet", "--label", "dos", file], input=f"start=8192, size={blocks}, type=c".encode(), check=True)
        subprocess.run(["mkfs.fat", "-F", "32", "-s", str(clusters), "-n", label, "--offset", "8192", file, str(blocks // 2)], check=True, stdout=subprocess.DEVNULL)
        self.large[n], self.files[n] = file, self.folder / f"stick{n}.img"
        self.pack(n)

    def make_empty(self, n, size=2_000_398_934_016):
        """Such a disk as it comes: nothing is on it."""
        file = self.folder / f"disk{n}.img"
        file.unlink(missing_ok=True)
        with file.open("wb") as f:
            f.truncate(size)
        self.at[n], self.large[n], self.files[n] = 4 << 20, file, self.folder / f"stick{n}.img"
        self.pack(n)

    def part(self, n, which):
        """A partition of a large disk as a file of its own, with the same holes."""
        out = self.folder / f"part{which}.img"
        out.unlink(missing_ok=True)
        with self.large[n].open("rb") as f, out.open("wb") as to:
            table = f.read(512)
            assert table[510:] == b"\x55\xaa" and not any(table[478:510]), "no table with two partitions"
            kind = table[450 + which * 16]
            assert kind == (0x0C, 0x07)[which], f"partition {which} has the type {kind}"
            at = begin = int.from_bytes(table[454 + which * 16:][:4], "little") * 512
            end = begin + int.from_bytes(table[458 + which * 16:][:4], "little") * 512
            to.truncate(end - begin)
            while True:
                try:
                    at = f.seek(at, os.SEEK_DATA)
                except OSError:
                    break
                if at >= end:
                    break
                f.seek(at)
                data = f.read(min(1 << 20, end - at, f.seek(at, os.SEEK_HOLE) - f.seek(at)))
                to.seek(at - begin)
                to.write(data)
                at += len(data)
        return out

    def check_two(self, n, cut=False):
        """The small partition for the system and the large one, by those who know nothing of Flyback."""
        check_files(self.part(n, 0), cut)
        r = subprocess.run(["fsck.exfat", "-n", self.part(n, 1)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if cut:
            # What crates/files may leave behind, see its tests.
            fine = ("unknown entry type 0xc", "more clusters are allocated", "follows unused entry", "filename is duplicated")
            assert not [line for line in r.stdout.splitlines() if "ERROR" in line and not any(f in line for f in fine)], r.stdout
        else:
            assert r.returncode == 0 and ": clean." in r.stdout, r.stdout

    def get_large(self, n, name):
        """A file of the large one of two partitions."""
        return subprocess.run([ROOT / "target/release/examples/volume", self.part(n, 1), "get", f"/{name}"], check=True, stdout=subprocess.PIPE).stdout

    def pack(self, n):
        file, pieces, at = self.large[n], {}, 0
        with file.open("rb") as f:
            size = f.seek(0, os.SEEK_END)
            while True:
                try:
                    at = f.seek(at, os.SEEK_DATA) // PIECE
                except OSError:
                    break
                f.seek(at * PIECE)
                if any(data := f.read(PIECE)):
                    pieces[at] = data.ljust(PIECE, b"\0")
                at = (at + 1) * PIECE
        head = struct.pack("<8sQI", b"HOLES", size // 512, len(pieces)) + b"".join(struct.pack("<I", i) for i in pieces)
        assert PIECE * (len(pieces) + 1) < (128 << 20) - 4096, "too much on it"
        self.files[n].write_bytes(head.ljust(PIECE, b"\0") + b"".join(pieces.values()))

    def unpack(self, n, window, file):
        """The disk as it is in RAM, as a file with holes."""
        with window.open("rb") as f, file.open("r+b" if file.exists() else "w+b") as to:
            magic, blocks, count = struct.unpack("<8sQI", f.read(20))
            assert magic.rstrip(b"\0") == b"HOLES"
            places = struct.unpack(f"<{count}I", f.read(4 * count))
            to.truncate(0)
            to.truncate(blocks * 512)
            for i, piece in enumerate(places):
                f.seek((i + 1) * PIECE)
                to.seek(piece * PIECE)
                to.write(f.read(PIECE))

    def check_large(self, n, cut=False):
        """fsck wants a partition that begins at the start of a file: the pieces once more, 4 MB further to the front."""
        part = self.folder / "check.img"
        part.unlink(missing_ok=True)
        with self.large[n].open("rb") as f, part.open("wb") as to:
            size, at = f.seek(0, os.SEEK_END), self.at[n]
            to.truncate(size - at)
            while True:
                try:
                    at = f.seek(at, os.SEEK_DATA)
                except OSError:
                    break
                end = f.seek(at, os.SEEK_HOLE)
                while at < end:
                    f.seek(at)
                    to.seek(at - self.at[n])
                    data = f.read(min(1 << 20, end - at))
                    to.write(data)
                    at += len(data)
        check_files(part, cut)
        part.unlink()

    def fetch(self, qmp_path, n, file=None):
        """What is on the stick now."""
        if n in self.large:
            window = self.folder / "window.img"
            command(qmp_path, "pmemsave", val=0x4000_0000 + n * 0x0800_0000, size=(128 << 20) - 4096, filename=str(window))
            return self.unpack(n, window, file or self.large[n])
        file = file or self.files[n]
        command(qmp_path, "pmemsave", val=0x4000_0000 + n * 0x0800_0000, size=STICK_MB << 20, filename=str(file))

    def check_exfat(self, n, files=None):
        part = self.folder / "check.img"
        with self.files[n].open("rb") as f:
            start, size = (int.from_bytes(f.read(512)[at:at + 4], "little") * 512 for at in (454, 458) if not f.seek(0))
            f.seek(start)
            part.write_bytes(f.read(size))
        out = subprocess.run(["fsck.exfat", "-n", part], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        assert out.returncode == 0 and ": clean." in out.stdout and (files is None or f"files {files}" in out.stdout), out.stdout

    def check(self, n, cut=False):
        """`cut`: it was pulled out while something was written. That may have been between the two tables."""
        whole = self.folder / "check.img"
        whole.write_bytes((b"" if self.at[n] else bytes(1 << 20)) + self.files[n].read_bytes())
        check_card(whole, cut, behind=cut)


def sticks(all, big, qmp_path, wait, port):
    """Two sticks with the same name and one that can't be read: files, games, copies, pulled out in the middle."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    kb = STICK_MB << 10

    def plug(n, name):
        there = wait.log().count(f"/usb/{name}: FAT")
        ask(f"plug|{n}|{kb}", 'Ok("done")')
        assert wait(f"/usb/{name}: FAT", there + 1), f"no /usb/{name}"

    def line(text):
        keys.press("127.0.0.1", *typed(text), "=28", port=port)

    def until(line, want, seconds=30):
        end = time.monotonic() + seconds
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"
            time.sleep(0.2)

    ask("list|/usb", 'Ok("")')
    plug(0, "HOLIDAY")
    plug(1, "HOLIDAY 2")
    ask(f"plug|2|{kb}", 'Ok("done")')
    assert wait("NTFS: can't be read yet"), "the third isn't named"
    ask("list|/usb", 'Ok("HOLIDAY:Folder:0 | HOLIDAY 2:Folder:0")')
    ask("list|/", 'Ok("apps:Folder:0 | games:Folder:0 | roms:Folder:0 | system:Folder:0 | usb:Folder:0 | ')
    ask("list|/usb/holiday", 'Ok("games:Folder:0 | ')
    ask("remove|/usb/HOLIDAY", "Err(ReadOnly)")
    ask("folder|/usb/new", "Err(")
    ask("room|/usb/holiday", 'Ok("Room { free: ')
    # Nothing was written by all this.
    time.sleep(4)
    for n in (0, 1, 2):
        before = all.files[n].read_bytes()
        all.fetch(qmp_path, n)
        assert all.files[n].read_bytes() == before, f"stick {n} was changed"
    # Its games are in the list, with where they are.
    until("games|", 'Ok("Disk in  | Probe in  | Stick Disk in HOLIDAY/sub | Stick Game in HOLIDAY")')
    # The first key only ends the start screen.
    keys.press("127.0.0.1", "=2c", port=port)
    assert wait("post: over"), "the start was never told to its end"
    time.sleep(0.5)
    # The third one is made new: the shell asks twice. It leaves by the menu.
    line("format -t exfat -n Fresh 3")
    # Each question comes when the stick was looked at, and a turn may take a second where many tests run.
    question(ask, wait, "ALL OF IT WILL BE ERASED")
    keys.press("127.0.0.1", "=4f", "=28", port=port)
    time.sleep(4)
    line("made up stick of nothing")
    until("entry|/usb/Fresh", 'Ok("Entry')
    line("cp /usb/holiday/big.bin /usb/fresh")
    until("entry|/usb/Fresh/big.bin", f'Ok("Entry {{ name: \\"big.bin\\", kind: File, size: {len(big)}')
    keys.press("127.0.0.1", "m", "@0.3", "U", "o", "@0.3", "ddo", "@0.3", "o", port=port)
    until("list|/usb", 'Ok("HOLIDAY:Folder:0 | HOLIDAY 2:Folder:0")')
    until("pull|2", 'Ok("0 blocks in its cache")')
    all.fetch(qmp_path, 2)
    all.check_exfat(2, 1)
    # From one stick to the other, and to the card.
    line("cp /usb/holiday/big.bin \"/usb/holiday 2\"")
    until("entry|/usb/HOLIDAY 2/big.bin", f'Ok("Entry {{ name: \\"big.bin\\", kind: File, size: {len(big)}')
    line("mkdir '/usb/holiday 2/deep'; cp -r /usb/holiday/games '/usb/holiday 2/deep'; mv /usb/holiday/small.txt /home.txt")
    until("read|/home.txt", 'Ok("5 \\"small')
    until("entry|/usb/holiday/small.txt", "Err(NotFound)")
    ask("rename|/home.txt|/usb/holiday/small.txt", "Err(Other")
    ask("eject|holiday 2", 'Ok("HOLIDAY 2")')
    ask("list|/usb", 'Ok("HOLIDAY:Folder:0")')
    # Everything it was told to keep, it has: nothing is left in its cache.
    ask("pull|1", 'Ok("0 blocks in its cache")')
    all.fetch(qmp_path, 1)
    all.check(1)
    assert all.get(1, "big.bin") == big and all.get(1, "deep/games/c64/Stick Game.prg"), "the copy differs"
    # Pulled out while something is written: the copy says so, the other one and the card go on.
    plug(1, "HOLIDAY 2")
    ask("remove|/usb/HOLIDAY 2/big.bin", 'Ok("done")')
    line("cp /usb/holiday/big.bin '/usb/holiday 2/again.bin'")
    until("entry|/usb/holiday 2/again.bin", 'Ok("Entry')
    time.sleep(0.05)
    ask("pull|1", "Ok(")
    ask("list|/usb/holiday 2", "Err(Other(\"this stick isn't there any more\"))")
    all.fetch(qmp_path, 1)
    all.check(1, cut=True)
    ask("read|/home.txt", 'Ok("5 \\"small')
    ask("list|/usb/holiday", 'Ok("games:Folder:0 | ')
    # It comes back under its name, and nothing old is known of it.
    plug(1, "HOLIDAY 2")
    ask("read|/usb/holiday 2/deep/games/c64/Stick Game.prg", "Ok(")

    # A game from a stick that is pulled out goes on, and its state is on the card.
    ask("start|/usb/HOLIDAY/games/c64/sub/Stick Disk.d64", 'Ok("done")')
    end = time.monotonic() + 180
    while sprite(qmp_path, "qemu-sticks") != (168, 145):
        assert time.monotonic() < end, "the disk doesn't start"
        time.sleep(0.3)
    ask("may format|1", 'Err(Other("a game or an app from it is open')
    ask("pull|0", "Ok(")
    time.sleep(1)
    assert sprite(qmp_path, "qemu-sticks") == (168, 145), "the game has ended"
    ask("end|", 'Ok("done")')
    assert wait("KB written", timeout=20), "no state"
    quiet(answered)
    ask("start|/usb/HOLIDAY/games/c64/sub/Stick Disk.d64", "Err(")
    plug(0, "HOLIDAY")
    ask("start|/usb/HOLIDAY/games/c64/sub/Stick Disk.d64", 'Ok("done")')
    assert wait("goes on", timeout=20), "it begins anew"
    ask("end|", 'Ok("done")')
    quiet(answered)
    # One in a .zip, wherever it lies.
    ask("list|/usb/HOLIDAY/Extra.zip", 'Ok("Probe.prg:Game:')
    ask("start|/usb/HOLIDAY/Extra.zip", 'Ok("done")')
    ask("end|", 'Ok("done")')
    quiet(answered)
    # Written, and at once a restart: it waits for the stick.
    # QEMU stands still then: starting again it would load the images anew.
    command(qmp_path, "set-action", reboot="shutdown", shutdown="pause")
    ask("write|/usb/HOLIDAY/late.txt|0|late|100000", 'Ok("done")')
    keys.press("127.0.0.1", "=4c+e0+e2", port=port)
    assert wait("usb: everything stored", timeout=20), "no restart, or not all stored"
    assert wait("card: all written"), "no restart"
    time.sleep(0.5)
    all.fetch(qmp_path, 0)
    all.check(0)
    assert all.get(0, "late.txt") == b"late" * 100000


def described(file, name):
    """The description of a device's reports, from a test in crates/usb."""
    source = (ROOT / "crates/usb" / file).read_text().split(f"{name}: &[u8] = &[")[1].split("];")[0]
    return bytes(int(n, 0) for n in re.findall(r"0x[0-9A-F]+|\d+", re.sub("//.*", "", source)))


STICKS_CARD = ROOT / "target/test-sticks-card.img"
POST_CARD = ROOT / "target/test-post-card.img"


def told(log, name):
    """What the self test said under a name, each a list of its parts."""
    return [line.strip().split(" | ") for line in re.findall(rf"^post: {name}: (.*)$", log, re.M)]


def start_told(qmp_path, wait, port):
    """The self test: all devices, the one that comes too late at the end, and no longer than its lines need."""
    _, ask = asker(wait, port)
    kb = STICK_MB << 10
    assert wait("/usb/HOLIDAY: FAT"), "the first stick isn't there"
    ask(f"plug|2|{kb}", 'Ok("done")')
    assert wait("NTFS: can't be read yet"), "the third isn't named"
    keys.press("127.0.0.1", "^", port=port)
    keys.press("127.0.0.1", "=2c", port=port)
    # Without a clock in the network its line waits 1.5 s, which is enough for one more.
    assert wait("post: Network"), "no network"
    ask(f"plug|1|{kb}", 'Ok("done")')
    assert wait("post: over"), "the start was never told to its end"
    time.sleep(0.5)
    screenshot(qmp_path, "qemu-post")


def with_radio(qmp_path, wait, port):
    _, ask = asker(wait, port)
    # Before that there is no network, and nobody hears the question.
    assert wait("bluetooth: 0 paired"), "the pairings weren't looked for"
    ask("set|bluetooth|1", 'Ok("done")')
    assert wait(" saved in "), "the setting isn't on the card"


def pair_on_card(card):
    """A keyboard, a mouse, and a controller and a keyboard with Low Energy, and a line that nobody knows."""
    key, low = "11" * 16, f"{'22' * 10} {'33' * 16}"
    listed, both = described("src/keys.rs", "WITH_A_LIST").hex(), described("src/keys.rs", "WITH_BITS").hex()
    lines = (f"ka10203040506 {key} 004c03210d {listed} Somebody's Keyboard", f"ca20203040506 {key} 00010002 {both} Somebody's Mouse",
             f"pa30203040506 {key} {low} Xbox Wireless Controller", f"Ra40203040506 {key} {low} Somebody's other one", f"za50203040506 {key} {low} Somebody's future")
    subprocess.run(["mmd", "-D", "s", "-i", f"{card}@@1048576", "::ssh"], check=False, stdin=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(["mcopy", "-o", "-i", f"{card}@@1048576", "-", "::ssh/bluetooth"], check=True, input="".join(line + "\n" for line in lines).encode())


def radio_told(qmp_path, wait, port):
    """The self test with devices by radio: only the mouse is here, and the keyboard comes while the rest is told."""
    def opened(number, ids, how, name, description):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.sendto(b"LB-AIRo" + struct.pack("<B2HBB", number, *ids, how, len(name)) + name + description, ("127.0.0.1", port))

    assert wait("bluetooth: 5 paired"), "the pairings weren't read"
    opened(2, (1, 2), 0, b"Somebody's Mouse", described("src/keys.rs", "WITH_BITS"))
    assert wait("bluetooth: mouse 0001:0002")
    keys.press("127.0.0.1", "^", port=port)
    keys.press("127.0.0.1", "=2c", port=port)
    assert wait("post: HID: "), "no line for hands"
    opened(1, (0x4C, 0x321), 2, b"Somebody's Keyboard", described("src/keys.rs", "WITH_A_LIST"))
    assert wait("post: over"), "the start was never told to its end"
    time.sleep(0.5)
    screenshot(qmp_path, "qemu-post-radio")


def test_post():
    fill_states(POST_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        all = Sticks(pathlib.Path(tmp))
        all.make(0, "HOLIDAY")
        all.make(1, "LATE", fat=16, table=False)
        all.make(2, "NONE", table=False)
        with all.files[2].open("r+b") as f:
            f.write(b"\xeb\x52\x90NTFS    " + bytes(53))
        log = run("post", "sticks", "ready", start_told, ("-drive", f"if=sd,format=raw,file={POST_CARD}", *all.extra(), *all.there(0)))
    assert "PANIC" not in log and "EXCEPTION" not in log
    names = re.findall(r"^post: (\w+)", log, re.M)
    assert names == ["CPU", "GPU", "Memory", "Display", "Storage", "Storage", "Storage", "HID", "HID", "Network", "Clock", "Storage", "over"], names
    assert re.fullmatch(r"4x Cortex-A72, \d+ MHz, \d+ °C", told(log, "CPU")[0][0]), told(log, "CPU")
    # QEMU has no such chip, which isn't the Pi's fault.
    assert told(log, "GPU") == [["no answer"]], told(log, "GPU")
    assert re.fullmatch(r"2048 MB, \d+ MB free, (test OK|\d+ MB tested OK|not tested)", told(log, "Memory")[0][0]), told(log, "Memory")
    # How much is free is only told if it was counted in time, which a busy computer may be too slow for.
    card, first, bad, late = ([part for part in device if not re.fullmatch(r"\d+ MB free", part)] for device in told(log, "Storage"))
    assert re.search(r"^post: Storage: USB 3 .* \d+ MB free", log, re.M), "nothing is free anywhere"
    assert card[:2] == ["SD", "QEMU!"] and card[3:] == ["FAT32", "boot", "home"], card
    assert first == ["USB 3", "Made up Stick of nothing", "67 MB", "FAT32"], first
    assert bad == ["USB 3", "Made up Stick of nothing", "67 MB", "NTFS", "can't be read yet (!)"], bad
    assert late == ["USB 3", "Made up Stick of nothing", "67 MB", "FAT16"], late
    assert told(log, "HID")[0] == ["no keyboard (!)"] and told(log, "HID")[1][-1] == "gamepad, player 1", told(log, "HID")
    fill_states(POST_CARD)
    card = ("-drive", f"if=sd,format=raw,file={POST_CARD}")
    run("radio on", "sticks", "ready", with_radio, card)
    pair_on_card(POST_CARD)
    # Whoever has no network has a keyboard by radio all the same.
    log = run("radio without a network", "sticks", "bluetooth: 5 paired", None, card, network=False)
    assert "bluetooth: 5 paired" in log and "PANIC" not in log and "EXCEPTION" not in log, "without a network nobody is known"
    log = run("post by radio", "sticks", "ready", radio_told, card)
    assert "PANIC" not in log and "EXCEPTION" not in log
    rows = [row for row in told(log, "HID") if row[0] == "Bluetooth" or "no keyboard" in row[0]]
    away = "paired, not connected"
    assert rows == [["Bluetooth", "Keyboard 004c:0321", away], ["Bluetooth", "Mouse 0001:0002", "mouse"], ["Bluetooth", "Keyboard", away],
                    ["Bluetooth", "Xbox Wireless Controller", away], ["Bluetooth", "Keyboard 004c:0321", "keyboard (German)"]], rows
    assert "Somebody" not in log and "asks which keyboard" not in log, "a name, or a question"


def test_sticks():
    fill_states(STICKS_CARD)
    big = random.Random(3).randbytes(12 << 20)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        (tmp / "games/c64/sub").mkdir(parents=True)
        shutil.copy(ROOT / "crates/emu-check/c64/probe.prg", tmp / "games/c64/Stick Game.prg")
        shutil.copy(STICKS_CARD.with_suffix(".d64"), tmp / "games/c64/sub/Stick Disk.d64")
        (tmp / "big.bin").write_bytes(big)
        (tmp / "small.txt").write_text("small")
        with zipfile.ZipFile(tmp / "Extra.zip", "w", zipfile.ZIP_DEFLATED) as z:
            z.write(ROOT / "crates/emu-check/c64/probe.prg", "Probe.prg")
        all = Sticks(tmp)
        all.make(0, "HOLIDAY")
        all.put(0, tmp / "games", tmp / "big.bin", tmp / "small.txt", tmp / "Extra.zip")
        all.make(1, "HOLIDAY", fat=16, table=False)
        all.make(2, "NONE", table=False)
        with all.files[2].open("r+b") as f:
            f.write(b"\xeb\x52\x90NTFS    " + bytes(53))
        log = run("sticks", "sticks", "ready", functools.partial(sticks, all, big), ("-drive", f"if=sd,format=raw,file={STICKS_CARD}", *all.extra()))
    assert "PANIC" not in log and "EXCEPTION" not in log and "NOT everything" not in log
    check_card(STICKS_CARD)


SEAT_CARD = ROOT / "target/test-seat-card.img"


def test_seat():
    """Started from a USB disk: it has the place of the card, and the card that is there isn't touched. Settings, files, an update with its
    trial, one that fails, the power gone in the middle, the disk gone and back."""
    make_card(SEAT_CARD)
    card = SEAT_CARD.read_bytes()
    kernel = ROOT / "target/test-sticks.img"
    # A restart ends here: with what is on the disks then.
    pauses = ("-action", "reboot=shutdown,shutdown=pause", "-drive", f"if=sd,format=raw,file={SEAT_CARD}")

    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        shutil.copy(kernel, tmp / "kernel8.img")
        (tmp / "games/c64").mkdir(parents=True)
        shutil.copy(ROOT / "crates/emu-check/c64/probe.prg", tmp / "games/c64/Probe.prg")
        all = Sticks(tmp)
        # One that is no start disk comes first.
        all.make(0, "HOLIDAY")
        all.make(1, "SYSTEM")
        (tmp / "apps").mkdir()
        for name in LEFT:
            shutil.copy(ROOT / f"target/apps/{name}.app", tmp / "apps")
        all.put(1, ROOT / "boot/config.txt", tmp / "kernel8.img", tmp / "games", tmp / "apps")

        def boot(name, after, kernel="sticks", trial=0, some=(0, 1), until="started from", **more):
            log = run(f"seat, {name}", kernel, until, after, (*pauses, *all.extra(), *all.there(*some), *device_tree(trial, 1700000001, mode=4)), **more)
            assert "PANIC" not in log and "EXCEPTION" not in log, name
            assert SEAT_CARD.read_bytes() == card, "the card was written to"
            return log

        def keep(qmp_path):
            command(qmp_path, "stop")
            all.fetch(qmp_path, 1)

        def paused(qmp_path):
            """Until it restarts."""
            end = time.monotonic() + 90
            while '"shutdown"' not in status(qmp_path):
                assert time.monotonic() < end, "no restart"
                time.sleep(0.2)
            all.fetch(qmp_path, 1)

        def is_there(wait):
            assert wait("start disk: SYSTEM, FAT32", timeout=30), "not found"
            assert wait("address 10.0.2.15/24", timeout=30), "no address from DHCP"

        def use(qmp_path, wait, port):
            is_there(wait)
            answered, ask = asker(wait, port)
            ask("volumes|", 'Ok("HOLIDAY FAT32')
            ask("read|/games/c64/Probe.prg|0", "Ok(")
            has_folders(answered)
            ask("write|/home/here.txt|0|Hallo |2000", 'Ok("done")')
            ask("set|volume|40", 'Ok("done")')
            ask("settle|/home/here.txt", 'Ok("done")')
            quiet(answered)
            time.sleep(3)
            keep(qmp_path)

        boot("used", use)
        all.check(1)
        assert all.get(1, "home/here.txt") == b"Hallo " * 2000

        def installs(qmp_path, wait, port):
            is_there(wait)
            asker(wait, port)[1]("setting|volume", 'Ok("Some(Setting { value: 40')
            # The power goes in the middle of it, at any time: the kernel that starts and its config.txt stay.
            cuts = [tmp / f"cut{i}.img" for i in range(4)]
            thread = threading.Thread(target=update, args=(port, "install", ROOT / "target/test.key", "sticks"))
            thread.start()
            # In short pieces: a computer with much to do would look too late, when all is written.
            end = time.monotonic() + 60
            while True:
                command(qmp_path, "stop")
                if "update: build" in wait.log():
                    break
                assert time.monotonic() < end, "nothing came"
                command(qmp_path, "cont")
                time.sleep(0.03)
            command(qmp_path, "cont")
            for cut in cuts:
                time.sleep(0.12)
                if '"shutdown"' in status(qmp_path):
                    # It has done it already.
                    break
                command(qmp_path, "stop")
                all.fetch(qmp_path, 1, cut)
                if '"shutdown"' in status(qmp_path):
                    # It was done just before the stop: there is nothing to go on with, and this one is whole.
                    if cut == cuts[0]:
                        cut.unlink()
                    break
                command(qmp_path, "cont")
            assert wait("written to the card", timeout=60), "not installed"
            thread.join()
            paused(qmp_path)

        config = all.get(1, "config.txt")
        before = all.files[1].read_bytes()
        # At least one cut was in the middle, or this test says nothing. A computer with much to do may look too late for that.
        for _ in range(4):
            all.files[1].write_bytes(before)
            boot("install", installs)
            if (tmp / "cut0.img").exists():
                break
        else:
            raise AssertionError("never cut")
        for i in range(4):
            if not (tmp / f"cut{i}.img").exists():
                break
            whole = Sticks(tmp)
            whole.files[0], whole.at[0] = tmp / f"cut{i}.img", 1 << 20
            assert whole.get(0, "config.txt") == config and whole.get(0, "kernel8.img") == kernel.read_bytes(), f"cut {i}"
            whole.files[0].unlink()
        assert all.get(1, "config.txt") == config, "permanent without a trial"
        assert b"kernel=kernelb.img" in all.get(1, "tryboot.txt") and all.get(1, "kernelb.img") == kernel.read_bytes()
        all.check(1)

        def passes(qmp_path, wait, port):
            is_there(wait)
            assert wait("is permanent", timeout=30), "trial not passed"
            time.sleep(1)
            keep(qmp_path)

        assert "started from Trial" in boot("trial", passes, trial=1)
        assert b"kernel=kernelb.img" in all.get(1, "config.txt")
        all.check(1)

        # The next one goes into the first place, and never gets an address: back to the one before.
        def install_again(qmp_path, wait, port):
            is_there(wait)
            assert "OK installed" in update(port, "install", ROOT / "target/test.key", "sticks-trial")
            paused(qmp_path)

        boot("install again", install_again)
        assert b"kernel=kernel8.img" in all.get(1, "tryboot.txt")

        def fails(qmp_path, wait, port):
            assert wait("going back", timeout=40), "stays"
            paused(qmp_path)

        assert "start disk: SYSTEM" in boot("trial that fails", fails, kernel="sticks-trial", trial=1, network=False)
        assert b"kernel=kernelb.img" in all.get(1, "config.txt"), "failed trial became permanent"

        def comes_later(qmp_path, wait, port):
            assert wait("start disk: not found", timeout=60)
            assert wait("address 10.0.2.15/24", timeout=20), "no address from DHCP"
            answered, ask = asker(wait, port)
            ask("list|/games", "Err")
            ask(f"plug|1|{STICK_MB << 10}", 'Ok("done")')
            assert wait("start disk: SYSTEM", timeout=20), "not taken"
            ask("list|/games/c64", 'Ok("Probe.prg')
            # Out in the middle, and in again.
            ask("write|/home/half.txt|0|Hallo |20000", 'Ok("done")')
            ask("pull|1", "Ok")
            ask("write|/home/none.txt|0|Hallo |2", "Err")
            ask(f"plug|1|{STICK_MB << 10}", 'Ok("done")')
            assert wait("start disk: SYSTEM", 2, timeout=20), "not taken again"
            ask("read|/home/here.txt|11994", 'Ok("6 \\"Hallo')

        boot("without the disk", comes_later, some=(0,))


def test_bootdisk():
    """The home moves to a disk with exFAT, a stick gets the system, and Flyback starts from that without a card and finds its home."""
    card = ROOT / "target/test-boot-card.img"
    make_card(card)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        shutil.copy(ROOT / "target/test-sticks.img", tmp / "kernel8.img")
        # The test tells only that they are copied: QEMU starts without them.
        firmware = {name: random.Random(name).randbytes(size) for name, size in (("start4.elf", 2 << 20), ("fixup4.dat", 5000), ("bcm2711-rpi-4-b.dtb", 50000), ("update.pub", 32))}
        for name, data in firmware.items():
            (tmp / name).write_bytes(data)
        (tmp / "games/c64").mkdir(parents=True)
        shutil.copy(ROOT / "crates/emu-check/c64/probe.prg", tmp / "games/c64/Probe.prg")
        subprocess.run(["mcopy", "-s", "-o", "-i", f"{card}@@1048576", *(tmp / n for n in ("kernel8.img", "games", *firmware)), "::"], check=True)
        # Nothing here has a radio: for the shell the lines are what is paired.
        paired = b"p010203040506 00 11 22 Some Pad\nr060504030201 00 11 22 Another\n"
        subprocess.run(["mmd", "-i", f"{card}@@1048576", "::ssh"], check=True)
        subprocess.run(["mcopy", "-o", "-i", f"{card}@@1048576", "-", "::ssh/bluetooth"], check=True, input=paired)
        all = Sticks(tmp)
        all.make_exfat(0, "T7")
        all.make(1, "SYS")

        def by(answered, line, want, seconds=60):
            end = time.monotonic() + seconds
            while not answered(line, want, timeout=1):
                assert time.monotonic() < end, f"{line}: never {want}"
                time.sleep(0.1)

        def line(port, text):
            time.sleep(0.5)
            keys.press("127.0.0.1", *typed(text), "=28", port=port)
            time.sleep(4)
            keys.press("127.0.0.1", "=4f", "@0.2", "=28", port=port)

        def up(wait, port):
            assert wait("address 10.0.2.15/24", timeout=30) and wait("start screen", timeout=30), "not up"
            keys.press("127.0.0.1", "=2c", port=port)
            assert wait("post: over", timeout=30), "the start was never told to its end"

        def moves(qmp_path, wait, port):
            up(wait, port)
            by(asker(wait, port)[0], "list|/usb", 'Ok("SYS:Folder:0 | T7:Folder:0")')
            line(port, "home set T7")
            assert wait("card: all written", timeout=90), "no restart"
            time.sleep(1)
            all.fetch(qmp_path, 0)

        def copies(qmp_path, wait, port):
            up(wait, port)
            assert wait("Flyback's home is /usb/T7", timeout=30), "no home"
            answered, _ = asker(wait, port)
            line(port, "bootdisk SYS")
            # The pairings come along: the second question.
            time.sleep(3)
            keys.press("127.0.0.1", "=4f", "@0.2", "=28", port=port)
            by(answered, "entry|/usb/SYS/start4.elf", "Ok(")
            by(answered, "settle|/usb/SYS/start4.elf", "Ok(")
            quiet(answered)
            time.sleep(1)
            for n in (0, 1):
                all.fetch(qmp_path, n)

        def starts(_, wait, port):
            assert wait("start disk: SYS, FAT32", timeout=30) and wait("Flyback's home is /usb/T7", timeout=30), "no home"
            _, ask = asker(wait, port)
            ask("home|", 'Ok("Disk(\\"T7\\")")')
            ask("list|/games/c64", 'Ok("Probe.prg')
            ask("write|/home/note.txt|0|text", 'Ok("done")')
            ask("read|/usb/T7/home/note.txt|0", 'Ok("4 ')

        for name, go, mode in (("home", moves, 1), ("bootdisk", copies, 1), ("start from it", starts, 4)):
            drive = ("-drive", f"if=sd,format=raw,file={card}") if mode == 1 else ()
            log = run(f"bootdisk, {name}", "sticks", "started from", go, (*drive, "-action", "reboot=shutdown,shutdown=pause", *all.extra(), *all.there(0, 1), *device_tree(0, 1700000001, mode=mode)))
            assert "PANIC" not in log and "EXCEPTION" not in log and "not all written" not in log, name
            all.check_exfat(0)
            all.check(1)
        for name, data in firmware.items():
            assert all.get(1, name) == data, name
        assert all.get(1, "system/bluetooth") == paired
        assert all.get(1, "config.txt") == (ROOT / "boot/config.txt").read_bytes() and all.get(1, "kernel8.img") == (tmp / "kernel8.img").read_bytes()


def turned(wait, answered, what):
    """The longest turn of the main loop since this was asked last, for whoever reads this."""
    assert answered("turns|", "Ok(")
    print(f"    {what}: {re.findall(r'WORLD turns. = Ok.\"(.*?)\"', wait.log())[-1]}", flush=True)


def test_one_disk():
    one_disk(False)


def test_two_parts():
    one_disk(True)


def one_disk(two):
    """One disk of 2 TB with FAT32 for everything: it becomes the home, gets the system, and Flyback starts from it without a card. What was saved
    while it was only the home is there, also the states of hard disks, and the other way round. Then a PC copies all of it to a new disk.
    `two`: Flyback formats the empty disk, with a small partition for the system and the rest with exFAT for the home."""
    card = ROOT / f"target/test-{'two' if two else 'one'}-card.img"
    fill_states(card, 128)
    subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-emu-check", "--example", "harddisk"], cwd=ROOT, check=True)
    subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-files", "--example", "volume"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        subprocess.run([ROOT / "target/release/examples/harddisk", tmp], check=True, stdout=subprocess.DEVNULL)
        shutil.copy(ROOT / "target/test-sticks.img", tmp / "kernel8.img")
        # The test tells only that they are copied: QEMU starts without them.
        firmware = {name: random.Random(name).randbytes(size) for name, size in (("start4.elf", 2 << 20), ("fixup4.dat", 5000), ("bcm2711-rpi-4-b.dtb", 50000))}
        firmware["update.pub"] = (ROOT / "target/test.pub").read_bytes()
        for name, data in firmware.items():
            (tmp / name).write_bytes(data)
        me = ssh_test.Pc(tmp, "me", 0)
        (tmp / "ssh").mkdir()
        shutil.copy(f"{me.key}.pub", tmp / "ssh/authorized_keys")
        image = lambda *words: subprocess.run([words[0], "-i", f"{card}@@1048576", *words[1:]], check=True)
        image("mmd", "::roms/amiga", "::games/amiga", "::games/amiga/hard")
        image("mcopy", tmp / "free.rom", "::roms/amiga/")
        image("mcopy", tmp / "user.adf", "::games/amiga/hard/User.adf")
        image("mcopy", tmp / "work.hdf", "::games/amiga/hard/Work.hdf")
        image("mcopy", "-s", "-o", *(tmp / n for n in ("kernel8.img", "ssh", *firmware)), "::")
        game = "start|/games/amiga/hard/Work.hdf"
        all = Sticks(tmp)
        new = (lambda: all.make_empty(0)) if two else lambda: all.make_large(0, "T7", 64)
        look = all.check_two if two else all.check_large
        # What Flyback is started from, all the volumes, and files of the home.
        system, volumes = ("FLYBACK-SYS", "FLYBACK-SYS:Folder:0 | T7:Folder:0") if two else ("T7", "T7:Folder:0")
        mine = lambda name: all.get_large(0, name) if two else all.get(0, name)
        new()
        # Copies and what is told of them take a while on a computer with much to do.
        patience = 90

        def by(answered, line, want):
            end = time.monotonic() + patience
            while not answered(line, want, timeout=1):
                assert time.monotonic() < end, f"{line}: never {want}"
                time.sleep(0.1)

        def line(wait, port, text, yes=True):
            time.sleep(0.5)
            keys.press("127.0.0.1", *typed(text), "=28", port=port)
            if yes:
                # Until it has looked at all files and asks.
                question(asker(wait, port)[1], wait, timeout=patience)
                keys.press("127.0.0.1", "=4f", "@0.2", "=28", port=port)

        def up(wait, port):
            assert wait("address 10.0.2.15/24", timeout=patience) and wait("start screen", timeout=patience), "not up"
            keys.press("127.0.0.1", "=2c", port=port)
            assert wait("post: over", timeout=patience), "the start was never told to its end"

        def keep(qmp_path):
            command(qmp_path, "stop")
            all.fetch(qmp_path, 0)

        def restarts(qmp_path, wait):
            if not wait("card: all written", timeout=patience):
                screenshot(qmp_path, f"qemu-{system}")
                raise AssertionError(f"no restart, see target/qemu-{system}.ppm")
            time.sleep(1)
            all.fetch(qmp_path, 0)

        def plays(wait, port, least, to):
            """The hard disk and its state are the ones from before."""
            answered, ask = asker(wait, port)
            value, until = rounds(wait, port)
            begun = time.monotonic()
            ask(game, 'Ok("done")')
            assert wait("game in ", timeout=patience), "no game"
            print(f"    game after {time.monotonic() - begun:.1f} s", flush=True)
            if least:
                assert wait(", goes on", timeout=patience), "its state isn't there"
                assert value("d5") >= least, "that is an old state"
            until(to)
            assert value("d3") == 0
            left = wait.log().count("mode 480p60 after")
            ask("end|", 'Ok("done")')
            assert wait("mode 480p60 after", left + 1, timeout=patience), "it doesn't end"
            quiet(answered)
            turned(wait, answered, "longest turn with a game")

        def formats(answered, wait, port):
            """Asked for twice, the second time by the name of the device."""
            begun = time.monotonic()
            line(wait, port, "format -t system -n T7 1")
            keys.press("127.0.0.1", "@1", *typed("made up stick of nothing"), "=28", port=port)
            by(answered, "list|/usb", f'Ok("{volumes}")')
            print(f"    formatted in {time.monotonic() - begun:.1f} s", flush=True)

        def moves(qmp_path, wait, port):
            up(wait, port)
            if two:
                formats(asker(wait, port)[0], wait, port)
            by(asker(wait, port)[0], "list|/usb", f'Ok("{volumes}")')
            plays(wait, port, 0, 15)
            line(wait, port, "home set T7")
            restarts(qmp_path, wait)

        def copies(qmp_path, wait, port):
            up(wait, port)
            assert wait("Flyback's home is /usb/T7", timeout=patience), "no home"
            answered, ask = asker(wait, port)
            turned(wait, answered, "longest turn until the home is there")
            plays(wait, port, 15, 25)
            line(wait, port, f"bootdisk {system}")
            # A busy computer may stop QEMU for a moment, and a turn takes longer than anybody waits for whoever is late: from where the files get
            # their names on each one does, and somebody else always wants something of the same disk.
            assert wait("STOP: done", timeout=patience), "it never reads again what it has written"
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
                s.sendto(f"LB-ASK late|/usb/{system}/none|250".encode(), ("127.0.0.1", port))
            end = time.monotonic() + patience
            while not (over := re.search(r"^shell: no: .*|^sound: done", wait.log()[wait.log().rindex("STOP: done"):], re.M)):
                assert time.monotonic() < end, "bootdisk doesn't end"
                time.sleep(0.2)
            assert over[0].startswith("sound"), over[0]
            by(answered, f"entry|/usb/{system}/start4.elf", "Ok(")
            by(answered, f"settle|/usb/{system}/start4.elf", "Ok(")
            quiet(answered)
            time.sleep(1)
            keep(qmp_path)

        def without(qmp_path, wait, port):
            up(wait, port)
            assert wait(f"start disk: {system}, FAT32") and wait("Flyback's home is /usb/T7" if two else "home: the disk that Flyback was started from", timeout=patience), "not from the disk"
            answered, ask = asker(wait, port)
            assert not two or " | exFAT +1 | 2 TB free | boot | home" in wait.log(), "the start doesn't show the large one"
            turned(wait, answered, "longest turn of the start")
            ask("home|", 'Ok("Disk(\\"T7\\")")' if two else 'Ok("Card")')
            assert "isn't there. This time" not in wait.log()
            plays(wait, port, 25, 35)
            # The first writing on a disk of which nobody knows how much is free, and counting that.
            begun = time.monotonic()
            ask("write|/home/first.txt|0|text", 'Ok("done")')
            ask("settle|/home/first.txt", 'Ok("done")')
            print(f"    first writing {time.monotonic() - begun:.1f} s", flush=True)
            begun = time.monotonic()
            by(answered, "room|/home", 'Ok("Room {')
            print(f"    room {time.monotonic() - begun:.1f} s", flush=True)
            assert wait("KB free of", timeout=patience), "never counted"
            print(f"    counted {time.monotonic() - begun:.1f} s", flush=True)
            turned(wait, answered, "longest turn while it counts")
            # Two times the power goes while something is written.
            for i in range(2):
                ask(f"write|/home/cut{i}.txt|0|Hallo |100000", 'Ok("done")')
                time.sleep(0.05 + i * 0.3)
                command(qmp_path, "stop")
                all.fetch(qmp_path, 0)
                look(0, cut=True)
                assert mine("home/first.txt") == b"text" and all.get(0, "config.txt") == config
                command(qmp_path, "cont")
                ask(f"settle|/home/cut{i}.txt", 'Ok("done")')
            # Out in the middle, and in again.
            quiet(answered)
            ask("pull|0", "Ok(")
            ask("write|/home/none.txt|0|text", "Err(")
            ask("plug|0|1", 'Ok("done")')
            assert wait(f"start disk: {system}", 2, timeout=patience), "not taken again"
            by(answered, "read|/home/first.txt|0", 'Ok("4 ')
            update(port, "install", ROOT / "target/test.key", "sticks")
            assert wait("written to the card", timeout=patience), "not installed"
            end = time.monotonic() + patience
            while '"shutdown"' not in status(qmp_path):
                assert time.monotonic() < end, "no restart"
                time.sleep(0.2)
            all.fetch(qmp_path, 0)

        def trial(qmp_path, wait, port):
            assert wait(f"start disk: {system}, FAT32", timeout=patience) and wait("is permanent", timeout=patience), "trial not passed"
            time.sleep(1)
            keep(qmp_path)

        def fetched(qmp_path, wait, port):
            up(wait, port)
            assert wait("Flyback's home is /usb/T7", timeout=patience), "no home"
            assert not two or " | exFAT +1 | 2 TB free | home" in wait.log(), "the start doesn't show the large one"
            plays(wait, port, 35, 45)
            me.call(ssh_ports[port])
            copy_disk("fetch", tmp / "copy")
            copy_disk("check", tmp / "copy")
            (tmp / "copy/files/home/first.txt").write_text("TEXT")
            copy_disk("check", tmp / "copy", good=False)
            (tmp / "copy/files/home/first.txt").write_text("text")
            line(wait, port, "home set card")
            restarts(qmp_path, wait)

        def copy_disk(what, folder, good=True):
            r = subprocess.run([ROOT / "scripts/disk-copy.py", "-F", "none", "-i", me.key, *(w for o in me.options[5::2] for w in ("-o", o)), what, me.host, "/usb/T7", folder], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            print(re.sub("^", "    ", r.stdout.strip(), flags=re.M), flush=True)
            assert (r.returncode == 0) == good, r.stdout

        def back(qmp_path, wait, port):
            up(wait, port)
            if two:
                formats(asker(wait, port)[0], wait, port)
            by(asker(wait, port)[0], "list|/usb", f'Ok("{volumes}")')
            me.call(ssh_ports[port])
            copy_disk("back", tmp / "copy")
            line(wait, port, "home set T7")
            restarts(qmp_path, wait)

        def again(qmp_path, wait, port):
            up(wait, port)
            assert wait("Flyback's home is /usb/T7", timeout=patience), "no home"
            plays(wait, port, 45, 50)
            keep(qmp_path)

        config = (ROOT / "boot/config.txt").read_bytes()
        for name, go, mode, on_trial in (("home", moves, 1, 0), ("bootdisk", copies, 1, 0), ("without a card", without, 4, 0), ("trial", trial, 4, 1), ("with the card", fetched, 1, 0), ("a new disk", back, 1, 0), ("the copy", again, 1, 0)):
            if go is back:
                old = mine("home/first.txt")
                new()
            else:
                all.pack(0)
            before = card.read_bytes()
            log = run(f"{'two parts' if two else 'one disk'}, {name}", "sticks", "started from", go, ("-drive", f"if=sd,format=raw,file={card}", "-action", "reboot=shutdown,shutdown=pause", *all.extra(), *all.there(0), *device_tree(on_trial, 1700000001, mode=mode)))
            assert "PANIC" not in log and "EXCEPTION" not in log and "not all written" not in log, name
            assert mode == 1 or card.read_bytes() == before, "the card was written to"
            look(0, cut=True)
            if go is copies:
                for file, data in firmware.items():
                    assert all.get(0, file) == data, file
                assert all.get(0, "config.txt") == config and all.get(0, "kernel8.img") == (tmp / "kernel8.img").read_bytes()
            elif go is without:
                assert all.get(0, "config.txt") == config and b"kernel=kernelb.img" in all.get(0, "tryboot.txt")
            elif go is trial:
                assert "started from Trial" in log and b"kernel=kernelb.img" in all.get(0, "config.txt")
        assert mine("home/first.txt") == old and mine("saves/moved.txt")


def sayer(port):
    """A function that types a line, and gives what it says."""
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def says(line, patience=20):
        with socket.create_server(("127.0.0.1", 0)) as server:
            server.settimeout(patience)
            press(*typed(f"{line} | nc 10.0.2.2 {server.getsockname()[1]}"), ENTER)
            there, _ = server.accept()
            with there:
                there.settimeout(patience)
                said = b""
                while some := there.recv(4096):
                    said += some
                return said.decode()

    return says


def net(qmp_path, wait, port):
    """Lines of the shell to others: this computer is 10.0.2.2 in there."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    _, ask = asker(wait, port)
    ask("link|", 'Ok("Some(Link { address: 10.0.2.15, prefix: 24, router: Some(10.0.2.2), names: [10.0.2.3]')
    with socket.create_server(("127.0.0.1", 0)) as server, socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as other:
        server.settimeout(5)
        ask(f"tcp|10.0.2.2:{server.getsockname()[1]}", 'Ok("1")')
        there, _ = server.accept()
        with there:
            there.settimeout(5)
            ask("stage|1", 'Ok("Open(Some(10.0.2.2:')
            ask("say|1|hello", 'Ok("5")')
            assert there.recv(100) == b"hello"
            there.sendall(b"BBS")
            ask("news|1", 'Ok("BBS")')
            there.shutdown(socket.SHUT_WR)
            time.sleep(0.5)
            ask("stage|1", 'Ok("Ended(None)")')
            ask("close|1", "Ok")
            assert there.recv(100) == b"", "it isn't closed"
        # Nobody listens at a port that was just free.
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            free = s.getsockname()[1]
        ask(f"tcp|10.0.2.2:{free}", 'Ok("2")')
        ask("stage|2", 'Ok("Failed(Other(')
        other.bind(("127.0.0.1", 0))
        other.settimeout(5)
        ask("udp|", 'Ok("3")')
        ask(f"say to|3|10.0.2.2:{other.getsockname()[1]}|who is it", 'Ok("done")')
        data, back = other.recvfrom(100)
        assert data == b"who is it", data
        other.sendto(b"me", back)
        ask("news|3", 'Ok("10.0.2.2:')
        ask("icmp|", 'Ok("4")')
        ask("ping|4|10.0.2.2", 'Ok("at ')
        ask("news|4", 'Ok("Echo { from: 10.0.2.2, number: 7, bytes: 56, ttl: ')
    ask("listen|22", 'Err(Other("the port is taken"))')
    # The commands of the shell; what they say comes here through `nc`.
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    time.sleep(0.5)

    says = sayer(port)
    said = says("ping -c 2 -i 0.2 10.0.2.2")
    assert "2: 56 bytes from 10.0.2.2, ttl " in said and "2 sent, 2 came back, 0 % lost" in said, said
    said = says("seq 9000")
    assert said == "".join(f"{i}\n" for i in range(1, 9001)), (len(said), said[-40:])
    # A function that calls itself in a pipe, where the kernel's stack would be over long before the hundredth time.
    for stage in ("xargs echo", "while read x; do echo $x; done"):
        said = says("sh -c 'f() { f" + f" | {stage}" * 12 + "; }; f' 2>&1", 60)
        assert "too many things inside each other" in said, said
    said = says("echo still here")
    assert said == "still here\n", said


NET_CARD = ROOT / "target/test-net-card.img"


@contextlib.contextmanager
def sshd(folder):
    """The real one, for whoever runs this test and a key in `folder`/known; its port."""
    subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", f"{folder}/host"], check=True)
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    pathlib.Path(folder, "config").write_text(f"ListenAddress 127.0.0.1:{port}\nHostKey {folder}/host\nAuthorizedKeysFile {folder}/known\nStrictModes no\nUsePAM no\nPidFile none\nSubsystem sftp internal-sftp\n")
    server = subprocess.Popen([shutil.which("sshd", path="/usr/sbin:/usr/bin"), "-D", "-e", "-f", f"{folder}/config"], stderr=open(f"{folder}/log", "w"))
    try:
        end = time.monotonic() + 5
        while "listening" not in pathlib.Path(folder, "log").read_text():
            assert time.monotonic() < end and server.poll() is None, pathlib.Path(folder, "log").read_text()
            time.sleep(0.05)
        yield port
    finally:
        server.terminate()
        server.wait()


# Root only in there: accounts of its own over those of this computer, and what else sshd wants to be root's.
OWN_ACCOUNTS = """for n in passwd shadow group; do mount --bind "$0/$n" /etc/$n || exit; done
for d in /usr/share/empty.sshd /run/sshd; do [ ! -d $d ] || mount -t tmpfs -o mode=755 none $d || exit; done
mount -t devpts -o newinstance,ptmxmode=666 none /dev/pts && mount --bind /dev/pts/ptmx /dev/ptmx || exit
exec "$@\""""


@contextlib.contextmanager
def password_sshd():
    """Another one, that lets `guest` in with a password: its port and the password. None if a namespace of one's own isn't allowed here. Nothing on this computer changes."""
    alone = ["unshare", "--user", "--map-root-user", "--map-auto", "--mount", "sh", "-c", OWN_ACCOUNTS]
    program, password = shutil.which("sshd", path="/usr/sbin:/usr/bin"), random.SystemRandom().randbytes(6).hex()
    with tempfile.TemporaryDirectory() as folder:
        at = lambda name: pathlib.Path(folder, name)
        at("passwd").write_text("root:x:0:0::/:/bin/sh\nsshd:x:22:22::/:/bin/false\nguest:x:0:0::/tmp:/bin/sh\n")
        at("group").write_text("root:x:0:\nsshd:x:22:\ntty:x:5:\n")
        at("shadow").write_text("")
        if not program or not shutil.which("unshare") or subprocess.run([*alone, folder, "true"], stderr=subprocess.DEVNULL).returncode:
            print("no sshd with accounts of its own here: passwords aren't tested")
            yield None
            return
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", at("host")], check=True)
        secret = subprocess.run(["openssl", "passwd", "-6", "-stdin"], input=password, check=True, stdout=subprocess.PIPE, text=True).stdout.strip()
        at("shadow").write_text(f"guest:{secret}:20000::::::\n")
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        at("config").write_text(f"ListenAddress 127.0.0.1:{port}\nHostKey {folder}/host\nStrictModes no\nUsePAM no\nPidFile none\nPermitRootLogin yes\nPasswordAuthentication yes\nKbdInteractiveAuthentication no\n")
        server = subprocess.Popen([*alone, folder, program, "-D", "-e", "-f", at("config")], stderr=open(at("log"), "w"))
        try:
            end = time.monotonic() + 5
            while "listening" not in at("log").read_text():
                assert time.monotonic() < end and server.poll() is None, at("log").read_text()
                time.sleep(0.05)
            yield port, password
        finally:
            server.terminate()
            server.wait()


def net_ssh(again, folder, server, qmp_path, wait, port):
    """From the device to this computer. `again`: after a restart it knows the host and has its key."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    call = f"ssh|10.0.2.2:{server}|{getpass.getuser()}|"
    if again:
        ask("login|", 'Ok("ssh-ed25519 ')
        ask(call + "echo again", 'Ok("1")')
        ask("stage|1", 'Ok("Open(')
        ask("news|1", 'Ok("again')
        return
    ask(call + "echo no", 'Ok("1")')
    print_of = subprocess.run(["ssh-keygen", "-l", "-f", f"{folder}/host.pub"], check=True, stdout=subprocess.PIPE, text=True).stdout.split()[1]
    ask("stage|1", f'Ok("Asks(Host {{ fingerprint: \\"{print_of}\\", changed: false }})")')
    ask("answer|1|no", "Ok")
    ask("stage|1", 'Ok("Failed(Other(')
    ask("login|", 'Ok("ssh-ed25519 ')
    pathlib.Path(folder, "known").write_text(wait.log().split('WORLD login| = Ok("')[1].split('"')[0] + "\n")
    ask(call + "tr a-z A-Z; echo oh >&2; exit 5", 'Ok("2")')
    ask("stage|2", 'Ok("Asks(Host')
    ask("answer|2|yes", "Ok")
    ask("stage|2", 'Ok("Open(Some(10.0.2.2:')
    ask("say|2|hello", 'Ok("5")')
    ask("finish|2", "Ok")
    ask("news|2", 'Ok("HELLO")')
    ask("news|2", 'Ok("oh')
    ask("stage|2", 'Ok("Ended(Some(5))")')
    # A shell in a terminal, and a lot of text.
    ask(call, 'Ok("3")')
    ask("stage|3", 'Ok("Open(')
    ask("say|3|exec sh -c 'stty size; sleep 0.5; seq 1 20000; echo EN''D'\r", "Ok")
    end = time.monotonic() + 20
    while "END" not in wait.log():
        assert time.monotonic() < end, "the text doesn't end"
        answered("news|3", "Ok", 1)
    assert "25 80" in wait.log(), "another size"
    assert wait("ssh: who others are is on the card"), "not kept"
    ask("read|/system/ssh/login|0", 'Err(Other("nobody gets to read this key"))')
    ask("read|/system/ssh/known_hosts|0", 'Ok("')
    time.sleep(1)


def test_net():
    log = run("net", "keys", "ready", net)
    assert "PANIC" not in log and "EXCEPTION" not in log
    if not shutil.which("sshd", path="/usr/sbin:/usr/bin"):
        return print("no sshd here: SSH to others isn't tested")
    make_card(NET_CARD)
    with tempfile.TemporaryDirectory() as folder, sshd(folder) as server:
        # Without PAM it refuses accounts that have no password, like some on CI.
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", f"{folder}/mine"], check=True)
        shutil.copy(f"{folder}/mine.pub", f"{folder}/known")
        own = ["ssh", "-F", "none", "-i", f"{folder}/mine", "-p", str(server), "-o", "BatchMode=yes", "-o", "IdentitiesOnly=yes", "-o", "StrictHostKeyChecking=no", "-o", "UserKnownHostsFile=/dev/null", "127.0.0.1", "true"]
        if subprocess.run(own, stdin=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=20).returncode:
            return print("sshd here lets nobody in: SSH to others isn't tested")
        for again in (False, True):
            log = run("net ssh again" if again else "net ssh", "keys", "ready", functools.partial(net_ssh, again, folder, server), ("-drive", f"if=sd,format=raw,file={NET_CARD}"))
            assert "PANIC" not in log and "EXCEPTION" not in log


ADDRESS_CARD = ROOT / "target/test-address-card.img"


def address(again, qmp_path, wait, port):
    """Another address, that nobody keeps and then somebody does. QEMU only brings keys to 10.0.2.15: what is typed goes on alone until that is back."""
    if again:
        # Not from the network: it is there before anybody could have answered.
        assert wait("address 10.0.2.15/16"), "the kept address isn't there after the start"
        assert "called kitchen" in wait.log(), "the kept name isn't there after the start"
    else:
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    time.sleep(0.5)
    says = sayer(port)
    if again:
        said = says("ip")
        assert re.search(r"address +10.0.2.15/16\nmask +255.255.0.0\ngateway +10.0.2.2\nnames +10.0.2.3\nfrom +fixed\n", said) and "kitchen" in said, said
        press(*typed("(ip dhcp -k; ip renew; ip get from; hostname -r) >/home/said 2>&1"), ENTER)
        assert wait("net: 10.0.2.15/24 from the network"), "it isn't asked again"
        time.sleep(3)
        said = says("cat /home/said")
        assert "10.0.2.15/24\ndhcp 10.0.2.2\n" in said, said
        return
    said = says("ip")
    assert "10.0.2.15/24" in said and "DHCP of 10.0.2.2" in said, said
    _, ask = asker(wait, port)
    ask("folder|/home", 'Ok("done")')
    # The line to `nc` would end with the address: what is said goes to a file until the old one is back.
    commands = "ip set 10.0.2.77 10.0.2.2 10.0.2.3; sleep 2; ip get address; ip get left; ping -c 1 10.0.2.2; ip back; sleep 1; ip get address; ping -c 1 10.0.2.2"
    press(*typed(f"({commands}) >/home/said 2>&1"), ENTER)
    assert wait("address 10.0.2.77/24"), "no other address"
    assert wait("address 10.0.2.15/24", 2), "the old one doesn't come back"
    time.sleep(3)
    said = says("cat /home/said")
    assert re.search(r"^On trial for 120 s: 10.0.2.77/24\n.*\n10.0.2.77/24\n11\d\n", said) and "\nBack to " in said and "\n10.0.2.15/24\n" in said, said
    assert said.count("1 sent, 1 came back") == 2, said
    press(*typed("rm /home/said"), ENTER)
    # The same one in a larger network: the line goes on.
    said = says("(ip set 10.0.2.15/16 10.0.2.2 10.0.2.3; ip keep; hostname kitchen; sync)", 40)
    assert "Kept: 10.0.2.15/16" in said, said
    assert wait("net: address and name are on the card"), "not kept"


def test_address():
    make_card(ADDRESS_CARD)
    for again in (False, True):
        log = run("address again" if again else "address", "keys", "ready", functools.partial(address, again), ("-drive", f"if=sd,format=raw,file={ADDRESS_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log
    check_card(ADDRESS_CARD)


CLASSICS_CARD = ROOT / "target/test-classics-card.img"


def classics(qmp_path, wait, port):
    """The old services through the kernel's own network: files both ways, packets that get lost, and the programs that have the whole screen."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    ask("folder|/home", 'Ok("done")')
    time.sleep(0.5)
    press(*typed("cd /home"), ENTER)
    time.sleep(0.5)
    irc = fake_classics.Irc()
    ports = fake_classics.start(irc=irc)
    says = sayer(port)
    said = says(f"finger kim@10.0.2.2:{ports['finger']}")
    assert "Login: kim" in said and "\x1b" not in said, said
    big = fake_classics.BIG
    says(f"ftp ftp://10.0.2.2:{ports['ftp']}/pub/big.bin", 120)
    assert says("sha256sum big.bin", 60).split()[0] == hashlib.sha256(big).hexdigest(), "ftp: another file"
    # These two go the same way, into the pipe and into a file, and have codes of their own.
    assert says(f"curl -s ftp://10.0.2.2:{ports['ftp']}/pub/big.bin | sha256sum", 120).split()[0] == hashlib.sha256(big).hexdigest(), "curl: another file"
    assert "hello" in says(f"wget -q ftp://10.0.2.2:{ports['ftp']}/readme.txt -O hello.txt; cat hello.txt", 60)
    assert says(f"curl -s ftp://10.0.2.2:{ports['ftp']}/none; echo code $?", 60).split()[-2:] == ["code", "78"]
    says(f"tftp get 10.0.2.2:{ports['tftp']} lossy/even.bin", 120)
    assert says("sha256sum even.bin").split()[0] == hashlib.sha256(big[:4096]).hexdigest(), "tftp: another file"
    said = says(f"gopher -p gopher://10.0.2.2:{ports['gopher']}/")
    assert "Weather and tides" in said, said
    said = says(f"news -s 10.0.2.2:{ports['nntp']} -p comp.sys.tv 101")
    assert "Grüße" in said, said

    def until(what, good):
        end = time.monotonic() + 40
        while not good():
            assert time.monotonic() < end, f"{what}: {irc.said}"
            time.sleep(0.1)

    press(*typed("ringlet"), ENTER)
    assert wait("it has begun", timeout=60), "no game"
    time.sleep(2)
    press(TO_SHELL, "@1")
    # With the whole screen: a line typed there, one from the server that is answered, and the way out.
    press(*typed(f"irc -n beamtest 10.0.2.2:{ports['irc']} tv"), ENTER)
    until("the channel", lambda: "JOIN #tv" in irc.said and any(s.startswith("PONG") for s in irc.said))
    press(*typed("hello"), ENTER)
    until("a word", lambda: "PRIVMSG #tv :hello" in irc.said)
    time.sleep(1)
    screenshot(qmp_path, "qemu-irc")
    # A game is in front meanwhile: the server hears that somebody is there, or it would hang up.
    press(*typed("later"), ENTER, "@0.5", TO_SHELL)
    front = lambda: answered("opened|", 'Ok("1 /open/Ringlet front picture', 1)
    until("the game", front)
    until("an answer from behind the game", lambda: "PONG :behind" in irc.said)
    assert front(), "the game isn't in front any more"
    press(TO_SHELL, "@1")
    press(*typed("/quit"), ENTER)
    until("the end", lambda: "QUIT" in irc.said)
    time.sleep(1.5)
    press(*typed("end"), ENTER, "@1")
    press(*typed(f"gopher 10.0.2.2:{ports['gopher']}"), ENTER)
    time.sleep(3)
    screenshot(qmp_path, "qemu-gopher")
    press(*typed("q"))
    time.sleep(0.5)
    # The shell is there again.
    assert says("echo back") == "back\n"
    # Programs from a list of one's own: as text, into their folder, and with the whole screen.
    web = fake_web.start()
    says(f"echo 'club http://10.0.2.2:{web.server_port}/programs.txt' >sources.txt; echo")
    # The list may have been written by somebody else: that it leads into the network at home a person has to agree to, once.
    says("get -l -s club small")
    assert wait("The notes of get lead into the network at home"), "it goes there without a question"
    press(*typed("get -s club small"), ENTER, "@2", "=51", ENTER, "@3")
    screenshot(qmp_path, "qemu-at-home")
    press(*typed("q"), "@0.5")
    assert f"get 10.0.2.2:{web.server_port}\n" in (said := says("cat /system/visits")), said
    said = says("get -l -s club small")
    assert said.startswith("  1  http://10.0.2.2") and "Small, Pat, 1991, 4, CC BY 4.0" in said, said
    said = says("get -n 1 -s club two", 90)
    assert "/games/c64/two" in said, said
    for n in (1, 2):
        want = hashlib.sha256(random.Random(n).randbytes(174_848)).hexdigest()
        assert says(f"sha256sum '/games/c64/two/disk {n}.d64'", 60).split()[0] == want, "get: another file"
    ask("entry|/tmp/get.zip", "Err(")
    press(*typed("get -s club small"), ENTER)
    time.sleep(3)
    screenshot(qmp_path, "qemu-get")
    press(*typed("l"))
    time.sleep(3)
    screenshot(qmp_path, "qemu-get-start")
    press(*typed("n"), "@1", *typed("q"), "@0.5")
    ask("entry|/games/c64/small.prg", 'Ok("Entry')
    assert says("echo back") == "back\n"
    assert all(host.startswith("10.0.2.2") for host, _ in web.web.asked), web.web.asked
    web.shutdown()
    quiet(answered)


def test_classics():
    make_card(CLASSICS_CARD)
    add_commands(CLASSICS_CARD)
    log = run("classics", "keys", "ready", classics, ("-drive", f"if=sd,format=raw,file={CLASSICS_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
    check_card(CLASSICS_CARD)


FLOPPY_CARD = ROOT / "target/test-floppy-card.img"


def floppy(qmp_path, wait, port):
    """Real disks, as far as that goes without any: a program here answers as a Greaseweazle does, and holds the disk. The line to it isn't USB but TCP."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    ask("folder|/home", 'Ok("done")')
    time.sleep(0.5)
    press(*typed("cd /home"), ENTER)
    says = sayer(port)
    press(*typed("floppy"), ENTER)
    time.sleep(1)
    assert says("echo back") == "back\n"
    image = random.Random(5).randbytes(901_120)
    with tempfile.NamedTemporaryFile(suffix=".adf") as disk:
        disk.write(image)
        disk.flush()
        with subprocess.Popen([ROOT / "target/release/examples/greaseweazle", "3.5hd", disk.name], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as device:
            there = f"10.0.2.2:{int(device.stdout.readline())}"
            ask(f"greaseweazle|{there}", f"Ok(\"Some({there})")
            press(*typed("floppy set a 3.5hd"), ENTER, "@1")
            said = says("floppy", 60)
            assert "Greaseweazle" in said and "300.0 turns in a minute" in said and "on it: Amiga 880 KB" in said, said
            said = says("floppy read a.adf", 400)
            assert said.count("11 of 11 sectors") == 160 and "a.adf is written." in said, said
            assert says("sha256sum a.adf", 60).split()[0] == hashlib.sha256(image).hexdigest(), "another disk"
            said = says("floppy read -c 0-9 a.scp; floppy convert a.scp b.scp", 200)
            assert said.count("good sectors") == 20, said
            # Now it is written, after a question, and read again.
            press(*typed("mkdisk -n Flyback c.adf"), ENTER, "@2", *typed("floppy write c.adf"), ENTER)
            question(ask, wait, "ALL OF IT WILL BE LOST", 60)
            screenshot(qmp_path, "qemu-floppy")
            press("=4f", ENTER)
            assert "c.adf is written" not in (said := says("floppy read d.adf", 900)) and "d.adf is written." in said, said
            assert says("cmp c.adf d.adf && echo same", 60) == "same\n"
            screenshot(qmp_path, "qemu-floppy-written")
            device.stdin.close()
    said = says("floppy", 60)
    assert said == "", said
    quiet(answered)


def test_floppy():
    make_card(FLOPPY_CARD)
    add_commands(FLOPPY_CARD)
    log = run("floppy", "keys", "ready", floppy, ("-drive", f"if=sd,format=raw,file={FLOPPY_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
    check_card(FLOPPY_CARD)


NAS_CARD = ROOT / "target/test-nas-card.img"


def nas(again, server, big, qmp_path, wait, port):
    """Storage of this computer in /net: files, games, a server that goes away in the middle. `again`: what was kept is back after a start."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    there = server.folder / "files"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    if again:
        # Nobody has pressed a key.
        assert wait("/net/Work: SMB 3.1.1, signed", 1, 40), "it doesn't come back"
        ask("read|/net/work/small.txt|0", 'Ok("5 \\"small\\""')
        assert wait("/net/Work: 1 files of games found", 1, 40), "its games aren't in the list"
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    time.sleep(0.5)
    says = sayer(port)

    def until(line, want):
        end = time.monotonic() + 60
        while not answered(line, want, 1):
            assert time.monotonic() < end, f"{line}: never {want}"

    if again:
        said = says("mount")
        assert f"//10.0.2.2:{server.port}/FILES as {server.user}, kept: SMB 3.1.1, signed" in said, said
        assert says("umount work") == "Work is gone\n"
        assert wait("ssh: who has storage for us is on the card"), "not forgotten"
        ask("list|/net", 'Ok("")')
        return
    ask("read|/system/mounts|0", 'Err(Other("nobody gets to read this key"))')
    ask("read|/system/wifi|0", 'Err(Other("nobody gets to read this key"))')
    assert says(f"mount //10.0.2.2:{server.port}/OPEN Public") == "/net/Public is there\n"
    # What went wrong is told on the screen, and nothing would go into the pipe.
    said = says("mount //10.0.2.2:1/x; echo $?")
    assert said == "1\n", said
    press(*typed(f"mount //10.0.2.2:{server.port}/FILES Work -k -u {server.user}"), ENTER, "@1", *typed("geheim7"), ENTER)
    until("entry|/net/work/big.bin", f'Ok("Entry {{ name: \\"big.bin\\", kind: File, size: {len(big)}')
    assert "geheim7" not in wait.log()
    assert wait("ssh: who has storage for us is on the card"), "not kept"
    ask("read|/system/mounts|0", 'Err(Other("nobody gets to read this key"))')
    ask("list|/net", 'Ok("Public:Folder:0 | Work:Folder:0")')
    ask("remove|/net/Work", "Err(ReadOnly)")
    ask("room|/net/work", 'Ok("Room { free: ')
    said = says("df")
    assert "  /net/Public" in said and "  /net/Work" in said, said
    # To the card, within the network, and back; also into folders. QEMU's card takes 0.2 to 0.5 MB in a second.
    assert says("cp /net/work/big.bin /big.bin", 90) == "1 file\n"
    assert says("cp /big.bin /net/public/back.bin", 90) == "1 file\n"
    assert (server.folder / "open/back.bin").read_bytes() == big
    # Within the network it takes longest until all of it is stored, and its folder is looked through meanwhile.
    assert says("cp /net/work/big.bin /net/public/back.bin -f", 90) == "1 file\n"
    assert (server.folder / "open/back.bin").read_bytes() == big
    assert says("mkdir -p /net/public/a/b; cp -r /net/work/games /net/public/a/b; find /net/public/a -type f").endswith("Net Game.prg\n")
    assert says("mv /net/public/back.bin /net/public/a/other.bin; ls /net/public/a") != ""
    assert not (server.folder / "open/back.bin").exists() and (server.folder / "open/a/other.bin").read_bytes() == big
    says("echo hello > /net/work/new.txt; echo you >> /net/work/new.txt; rm -rf /net/public/a")
    assert (there / "new.txt").read_text() == "hello\nyou\n" and list((server.folder / "open").iterdir()) == []
    # Games: from its path, and from the list.
    assert wait("/net/Work: 1 files of games found", 1, 40), "its games aren't in the list"
    ask("start|/net/WORK/games/c64/Net Game.prg", 'Ok("done")')
    assert wait("play /net/WORK/games/c64/Net Game.prg")
    ask("list|/net/WORK/Extra.zip", 'Ok("Probe.prg:Game:')
    ask("start|/net/WORK/Extra.zip", 'Ok("done")')
    press("=29+e3", "@1", *typed("stop"), ENTER, "@1")
    # The server goes in the middle of a copy.
    press(*typed("cp /big.bin /net/work/half.bin; cp /big.bin /net/work/half.bin; echo so weit > /home/after.txt"), ENTER)
    end = time.monotonic() + 30
    while not list(there.glob("half.bin*")):
        assert time.monotonic() < end, "nothing comes"
        time.sleep(0.002)
    server.stop()
    whole = [p for p in there.glob("half.bin") if p.read_bytes() != big]
    assert not whole, "half a file looks whole"
    until("entry|/home/after.txt", 'Ok("Entry')
    assert wait("/net/Work: the connection is gone"), "nobody noticed"
    server.start()
    time.sleep(4)
    until("read|/net/work/small.txt|0", 'Ok("5 \\"small\\""')
    assert says("umount public") == "Public is gone\n"
    quiet(answered)


def test_nas():
    if not smb_test.there_is_samba():
        return print("no smbd here: storage in the network isn't tested")
    make_card(NAS_CARD)
    big = random.Random(5).randbytes(6 << 20)
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as folder, smb_test.Samba(folder, password="geheim7") as server:
        there = server.folder / "files"
        (there / "games/c64").mkdir(parents=True)
        ours = ROOT / "crates/emu-check/c64"
        shutil.copy(ours / "probe.prg", there / "games/c64/Net Game.prg")
        roms = pathlib.Path(folder) / "roms/c64"
        roms.mkdir(parents=True)
        for name, data in {"basic.rom": bytes(8192), "kernal.rom": (ours / "kernal.bin").read_bytes(), "chargen.rom": bytes(4096)}.items():
            (roms / name).write_bytes(data)
        subprocess.run(["mcopy", "-s", "-i", f"{NAS_CARD}@@1048576", roms.parent, "::"], check=True)
        (there / "big.bin").write_bytes(big)
        (there / "small.txt").write_text("small")
        with zipfile.ZipFile(there / "Extra.zip", "w", zipfile.ZIP_DEFLATED) as z:
            z.write(ours / "probe.prg", "Probe.prg")
        for again in (False, True):
            log = run("nas again" if again else "nas", "keys", "ready", functools.partial(nas, again, server, big), ("-drive", f"if=sd,format=raw,file={NAS_CARD}"))
            assert "PANIC" not in log and "EXCEPTION" not in log
    check_card(NAS_CARD)


SYSTEMS_CARD = ROOT / "target/test-systems-card.img"


def systems(again, qmp_path, wait, port):
    """The C64 and the made-up system (crates/emu/src/probe.rs) on one card. `again`: after a power cut."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)

    def until(what, good):
        end = time.monotonic() + 15
        while True:
            screenshot(qmp_path, "qemu-systems")
            _, size, _, data = (ROOT / "target/qemu-systems.ppm").read_bytes().split(b"\n", 3)
            width, height = map(int, size.split())
            # The dither changes the lowest bits.
            pixel = lambda x, y: tuple(b & 0xF0 for b in dot(data, y * width + x))
            if good(width, height, pixel):
                return
            assert time.monotonic() < end, f"{what}: {width}x{height}, {pixel(0, 0)}"
            time.sleep(0.2)

    def sprite_at(left, top):
        """Of the made-up system: 16x16, white, on the first game's colour."""
        def good(width, height, pixel):
            return (width, height) == (256, 240) and all(
                min(pixel(x, y)) >= 0xE0 if inside else abs(pixel(x, y)[2] - 0xC0) <= 0x10 and pixel(x, y)[0] < 0x60
                for x, y, inside in ((left + 1, top + 1, True), (left + 14, top + 14, True), (left - 2, top + 8, False), (left + 18, top + 8, False), (left + 8, top - 2, False), (left + 8, top + 18, False)))
        return good

    def until_said(line, want):
        end = time.monotonic() + 20
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    c64 = lambda what: until(what, lambda width, height, _: (width, height) == (384, 272) and sprite(qmp_path, "qemu-systems") == (168, 145))
    if again:
        ask("last|", 'Ok("(\\"One\\", \\"/games/probe/One.prb\\")")')
        # The home came with the first setting.
        ask("list|/", 'Ok("apps:Folder:0 | games:Folder:0 | home:Folder:0 | probe:Folder:0 | ')
        ask("list|/c64", "Err(NotFound)")
        ask("start|/probe/states/last", 'Ok("done")')
        assert wait("goes on"), "didn't go on"
        ask("freeze|", 'Ok("done")')
        ask("read|/probe/video/red", 'Ok("2 \\"99')
        ask("options|", 'Ok("tone high | drive-sound loud | run-ahead as set (off)")')
        ask("setting|drive-sound", 'Ok("Some(Setting { value: 0')
        return
    # From the list, where both are.
    press("m0")
    assert wait("4 games and 4 ROMs read in"), "list not read"
    press("O", "o")
    assert wait("(PROBE, 1 files, 8 bytes)") and wait("of 256x240"), "the made-up system doesn't start"
    until("its picture", sprite_at(120, 100))
    ask("guest|", 'Ok("Some(Guest { title: \\"One\\", folder: \\"/probe\\", frozen: false')
    ask("freeze|", 'Ok("done")')
    ask("list|/", 'Ok("apps:Folder:0 | games:Folder:0 | open:Folder:0 | probe:Folder:0 | ')
    ask("list|/c64", "Err(NotFound)")
    ask("list|/probe", 'Ok("card:Folder:0 | states:Folder:0 | video:Folder:0 | memory:File:2048")')
    ask("read|/probe/disk", "Err(NotFound)")
    ask("write|/probe/video/x|0|40", 'Ok("done")')
    ask("go on|", 'Ok("done")')
    until("moved by a value", sprite_at(40, 100))
    # Keys as a pad: up.
    press(*["=52"] * 5)
    until("moved by keys", lambda *a: not sprite_at(40, 100)(*a))
    # A mouse, its left button, and what is left of a move once it is let go.
    ask("write|/probe/video/x|0|40", 'Ok("done")')
    press("~50,0", "~30,0")
    until("moved by the mouse", lambda width, height, pixel: min(pixel(122, 60)) >= 0xE0 or any(min(pixel(122, y)) >= 0xE0 for y in range(8, 220, 8)))
    ask("read|/probe/video/x", 'Ok("3 \\"120')
    press("~0,0,1")
    ask("read|/probe/video/mouse", 'Ok("1 \\"1')
    press("~0,0")
    ask("read|/probe/video/mouse", 'Ok("1 \\"0')
    ask("disks|", 'Ok("Some(Disks { count: 1, drives: [Some(0), None] })")')
    # What it wants of the card: the names in its folder, and the last one of them.
    ask("write|/probe/card/files|0|1", 'Ok("done")')
    until_said("read|/probe/card/bytes", 'Ok("1 \\"8')
    ask("read|/probe/card/files", 'Ok("1 \\"3')
    # A mode of its choice, and back.
    ask("write|/probe/video/wide|0|1", 'Ok("done")')
    assert wait("One wants 240p60-384"), "it can't choose a mode"
    until("in its own mode", lambda width, height, _: (width, height) == (384, 240))
    ask("write|/probe/video/wide|0|0", 'Ok("done")')
    until("in the usual one", lambda width, height, _: (width, height) == (256, 240))
    # Its settings: from a reset on, and for this game alone.
    ask("options|", 'Ok("tone low | drive-sound as set (loud) | run-ahead as set (off)")')
    ask("option|tone|1", 'Ok("done")')
    ask("option|tone|2", "Err(NotFound)")
    ask("write|/probe/video/red|0|5", 'Ok("done")')
    ask("reset|", 'Ok("done")')
    until_said("read|/probe/video/red", 'Ok("2 \\"64')
    # How loud its drives are: as for all games, at once, until it has a word of its own, which stays when that for all changes.
    ask("options|", 'Ok("tone high | drive-sound as set (loud) | run-ahead as set (off)")')
    assert wait("drives: loud"), "not as loud as usual"
    ask("setting|drive-sound", 'Ok("Some(Setting { value: 3, min: 0, max: 3')
    ask("set|drive-sound|0", 'Ok("done")')
    assert wait("drives: off"), "still heard"
    ask("options|", 'Ok("tone high | drive-sound as set (off) | run-ahead as set (off)")')
    loud = wait.log().count("drives: loud")
    ask("option|drive-sound|4", 'Ok("done")')
    assert wait("drives: loud", loud + 1), "its own word isn't heard"
    ask("set|drive-sound|1", 'Ok("done")')
    ask("set|drive-sound|4", "Err(Other")
    # Where all of it goes; here there is no HDMI, nor a jack.
    for value in (2, 0):
        ask(f"set|sound-out|{value}", 'Ok("done")')
        ask("setting|sound-out", f'Ok("Some(Setting {{ value: {value}, min: 0, max: 2')
    ask("set|sound-out|3", "Err(Other")
    ask("options|", 'Ok("tone high | drive-sound loud | run-ahead as set (off)")')
    ask("set|drive-sound|0", 'Ok("done")')
    assert "drives: soft" not in wait.log(), "its own word doesn't hold"
    ask("write|/probe/video/red|0|99", 'Ok("done")')
    # Another size in the middle of the game: 224 whole lines in the middle of the screen.
    ask("write|/probe/video/small|0|1", 'Ok("done")')
    ask("read|/probe/video/lines", 'Ok("3 \\"224')
    ask("guest|", 'Ok("Some(Guest { title: \\"One\\"')
    until("fewer lines", lambda width, height, pixel: (width, height) == (256, 240) and abs(pixel(128, 231)[2] - 0xC0) <= 0x10 and max(pixel(128, 233)) == 0)
    ask("write|/probe/video/small|0|0", 'Ok("done")')

    # The other system in its place, and back: everybody has folders and states of their own.
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    c64("the C64")
    ask("freeze|", 'Ok("done")')
    # Its folder comes with its first state.
    quiet(answered)
    ask("list|/saves", 'Ok("c64:Folder:0 | probe:Folder:0 | last.txt:File:')
    # The one before stays open.
    ask("list|/probe", 'Ok("card:Folder:0 | states:Folder:0 | video:Folder:0 | memory:File:2048")')
    ask("list|/open", 'Ok("One:Folder:0 | Probe:Folder:0")')
    ask("list|/c64", 'Ok("cpu:Folder:0 | sound:Folder:0 | states:Folder:0 | video:Folder:0 | memory:File:65536")')
    ask("go on|", 'Ok("done")')
    ask("start|/games/probe/One.prb", 'Ok("done")')
    assert wait("goes on"), "the made-up system didn't go on"
    ask("read|/probe/video/red", 'Ok("2 \\"99')
    # Its states with the menu, too.
    press("m2", "@0.3", "o")
    assert wait("S1: ") and wait("KB written"), "not saved"
    ask("write|/probe/video/red|0|7", 'Ok("done")')
    ask("start|/probe/states/1", 'Ok("done")')
    time.sleep(0.5)
    ask("read|/probe/video/red", 'Ok("2 \\"99')
    # A game with two disks: changed while it runs, in the menu, and while it is frozen; a state remembers which one is in the drive.
    ask("start|/games/probe/Two (Disk 1 of 2).prb", 'Ok("done")')
    ask("disks|", 'Ok("Some(Disks { count: 2, drives: [Some(0), None] })")')
    ask("read|/probe/video/red", 'Ok("2 \\"16')
    press("m", "@0.3", "D", "o", "@0.3", "o")
    assert wait("disk 2 of 2 is in drive 1"), "not changed in the menu"
    ask("read|/probe/video/red", 'Ok("2 \\"80')
    press("m2", "@0.3", "1")
    assert wait("S1: ", 2), "not saved"
    ask("freeze|", 'Ok("done")')
    ask("insert|0", 'Ok("done")')
    # As soon as core 1 has nothing else to do: a state may just be made there.
    until_said("read|/probe/video/red", 'Ok("2 \\"16')
    ask("insert|2", "Err(NotFound)")
    # The other drive, and none in the first one.
    ask("insert|1|1", 'Ok("done")')
    ask("insert|none", 'Ok("done")')
    ask("disks|", 'Ok("Some(Disks { count: 2, drives: [None, Some(1)] })")')
    ask("read|/probe/video/red", 'Ok("1 \\"0')
    ask("insert|0", 'Ok("done")')
    ask("start|/probe/states/1", 'Ok("done")')
    # Before it is loaded the one of now is kept.
    end = time.monotonic() + 20
    while not answered("disks|", 'Ok("Some(Disks { count: 2, drives: [Some(1), None] })")', timeout=1):
        assert time.monotonic() < end, "the state doesn't bring its disk back"
    ask("read|/probe/video/red", 'Ok("2 \\"80')
    # A file outside the folders of games is known by its ending.
    ask("start|/Loose.prb", 'Ok("done")')
    ask("read|/probe/video/red", 'Ok("2 \\"32')
    # Two disks that have just been copied: the list of games doesn't have them yet.
    ask("write|/games/probe/New (Disk 2 of 2).prb|0|PRB1PPPP", 'Ok("done")')
    ask("write|/games/probe/New (Disk 1 of 2).prb|0|PRB1@@@@", 'Ok("done")')
    ask("start|/games/probe/New (Disk 2 of 2).prb", 'Ok("done")')
    ask("disks|", 'Ok("Some(Disks { count: 2, drives: [Some(1), None] })")')
    ask("read|/probe/video/red", 'Ok("2 \\"80')
    ask("start|/games/probe/One.prb", 'Ok("done")')
    ask("freeze|", 'Ok("done")')
    quiet(answered)


def test_systems():
    fill_states(SYSTEMS_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (one := pathlib.Path(tmp, "games/probe/One.prb")).parent.mkdir(parents=True)
        one.write_bytes(b"PRB1\x40\x80\xc0\0")
        for n, red in ((1, 0x10), (2, 0x50)):
            pathlib.Path(one.parent, f"Two (Disk {n} of 2).prb").write_bytes(b"PRB1" + bytes([red, 0x20, 0xc0, 0]))
        (loose := pathlib.Path(tmp, "Loose.prb")).write_bytes(b"PRB1\x20\x10\x80\0")
        # The folder games is there already.
        subprocess.run(["mcopy", "-s", "-i", f"{SYSTEMS_CARD}@@1048576", one.parent, "::games/"], check=True)
        subprocess.run(["mcopy", "-i", f"{SYSTEMS_CARD}@@1048576", loose, "::"], check=True)
    extra = ("-drive", f"if=sd,format=raw,file={SYSTEMS_CARD}")
    for again in (False, True):
        log = run("systems again" if again else "systems", "systems", "ready", functools.partial(systems, again), extra)
        assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log and "not noted" not in log
        check_card(SYSTEMS_CARD)
    for again in (False, True):
        log = run("states beside pictures" + " again" * again, "systems", "ready", functools.partial(beside_pictures, again), extra)
        assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
        check_card(SYSTEMS_CARD)


TOLD_CARD = ROOT / "target/test-told-card.img"
OVERLAY_CARD = ROOT / "target/test-overlay-card.img"


def tells_mode(again, qmp_path, wait, port):
    """A new mode is told over the running game for three seconds, once for one that changes fast, and not at all if somebody has switched that off."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)
    lines = lambda: re.findall(r"^told: (.*?)\s*$", wait.log(), re.M)
    wide, usual = "384 x 240 progressive, 60.1 Hz  15.7 kHz  NTSC", "256 x 240 progressive, 60"

    def there():
        """Whether the two lines are on the screen, by the ground they stand on; elsewhere is only the game's colour."""
        screenshot(qmp_path, "qemu-told")
        _, size, _, data = (ROOT / "target/qemu-told.ppm").read_bytes().split(b"\n", 3)
        width, height = map(int, size.split())
        # Its last column of blanks, a line below its upper edge.
        x, y = width - width // 12 - 4, height // 9 + 2
        ground, beside = dot(data, y * width + x), dot(data, (y + 60) * width + x)
        assert beside[2] > 0x90, (size, beside)
        return ground[2] < 0x50

    def until(is_there, seconds):
        end = time.monotonic() + seconds
        while there() != is_there:
            assert time.monotonic() < end, f"on the screen: {not is_there}"
            time.sleep(0.1)
        return time.monotonic()

    def change(on):
        ask(f"write|/probe/video/wide|0|{on}", 'Ok("done")')

    if again:
        ask("setting|show-mode", 'Ok("Some(Setting { value: 0')
        ask("start|/games/probe/One.prb", 'Ok("done")')
        time.sleep(6)
        assert lines() == [], lines()
        return
    time.sleep(5)
    assert lines() == [], "the mode of the start is told"
    ask("start|/games/probe/One.prb", 'Ok("done")')
    assert wait(f"told: {usual}", timeout=20), "nothing is told of the game's mode"
    since = until(True, 2)
    gone = until(False, 6)
    assert 2 < gone - since < 4.5, gone - since
    # It asks for another mode, and goes on under it.
    change(1)
    assert wait(f"told: {wide}", timeout=20), "nothing is told of the mode it wants"
    until(True, 2)
    ask("write|/probe/video/red|0|77", 'Ok("done")')
    ask("read|/probe/video/red", 'Ok("2 \\"77')
    until(False, 6)
    assert len(lines()) == 2, lines()
    # The menu goes first, and what it has covered doesn't come back.
    time.sleep(4)
    change(0)
    assert wait(f"told: {usual}", 2, 20)
    press("m", "@0.3", "m")
    time.sleep(0.5)
    assert not there(), "it comes back behind the menu"
    # As fast as it may.
    time.sleep(12)
    before, modes = len(lines()), wait.log().count("One wants ")
    for on in (1, 0, 1):
        change(on)
        time.sleep(0.6)
    time.sleep(8)
    now = lines()[before:]
    assert wait.log().count("One wants ") == modes + 3, "it didn't change three times"
    assert now in ([wide], [wide] * 2), now
    # Not by keys in the menu View: nobody sees here where its mark is, and two entries below is Restart.
    ask("set|show-mode|0", 'Ok("done")')
    ask("setting|show-mode", 'Ok("Some(Setting { value: 0')
    before = len(lines())
    change(0)
    time.sleep(6)
    assert len(lines()) == before, "it is told although that is off"
    assert wait("settings 1 saved", timeout=20), "not saved"
    quiet(answered)


def test_told():
    fill_states(TOLD_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (one := pathlib.Path(tmp, "games/probe/One.prb")).parent.mkdir(parents=True)
        one.write_bytes(b"PRB1\x40\x80\xc0\0")
        subprocess.run(["mcopy", "-s", "-i", f"{TOLD_CARD}@@1048576", one.parent, "::games/"], check=True)
    for again in (False, True):
        log = run("told again" if again else "told", "systems", "ready", functools.partial(tells_mode, again), ("-drive", f"if=sd,format=raw,file={TOLD_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log
        check_card(TOLD_CARD)


def overlays(qmp_path, wait, port):
    """Super+F1 shows what there is to know about the picture, over a game that goes on and keeps its keys, and over the shell."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)
    toggle = "=3a+e3"

    def there(is_there, ground):
        """Whether the box is on the screen, by its lower left corner; `ground`: what is there without it."""
        end = time.monotonic() + 30
        while True:
            screenshot(qmp_path, "qemu-overlay")
            _, size, _, data = (ROOT / "target/qemu-overlay.ppm").read_bytes().split(b"\n", 3)
            width, height = map(int, size.split())
            scale = 2 if width > 512 else 1
            x, y = width - scale * (width // scale // 13 + 188 - 2), scale * (height // scale // 9 + 30)
            if (dot(data, y * width + x)[2] < 0x50 and dot(data, (y - scale * 40) * width + x)[2] >= ground) == is_there:
                return
            assert time.monotonic() < end, f"on the screen: {not is_there}"
            time.sleep(0.2)

    def number(line, pattern):
        before = len(wait.log())
        ask(line, "Ok(")
        return int(re.search(pattern, wait.log()[before:])[1])

    def goes_on():
        before = number("guest|", r"frozen: false.* frame: (\d+)")
        end = time.monotonic() + 30
        while number("guest|", r"frozen: false.* frame: (\d+)") < before + 5:
            assert time.monotonic() < end, "the game stands still"
            time.sleep(0.2)

    ask("start|/games/probe/One.prb", 'Ok("done")')
    goes_on()
    there(False, 0x90)
    ask("overlay|", 'Ok("off, vsyncs -, made -, fresh -, load None, trouble (0, 0), look 0')
    press(toggle)
    there(True, 0x90)
    goes_on()
    # It counts: how fast depends on the computer, but the picture that stands still is always the same one.
    until = time.monotonic() + 60
    while not answered("overlay|", "Ok(\"on, vsyncs 6", timeout=2):
        assert time.monotonic() < until, "no rate of the vsyncs"
    assert number("overlay|", r"made (\d+)") > 0
    until = time.monotonic() + 60
    while number("overlay|", r"fresh (\d+)"):
        assert time.monotonic() < until, "a picture that stands still changes"
        time.sleep(0.5)
    # The keys are still the game's.
    x = number("read|/probe/video/x", r'\\"(\d+)')
    press("_4f", "@0.5", "_-4f")
    until = time.monotonic() + 30
    while number("read|/probe/video/x", r'\\"(\d+)') == x:
        assert time.monotonic() < until, "the game doesn't get its keys"
    there(True, 0x90)
    # A page has the screen for itself, and a game that is left takes nothing with it.
    press("m", "@1", "m", "@0.5")
    there(True, 0x90)
    press(TO_SHELL, "@1")
    ask("guest|", 'Ok("Some(Guest { title: \\"One\\", folder: \\"/probe\\", frozen: true')
    ask("overlay|", 'Ok("on, vsyncs')
    press(*typed("overlay off"), ENTER, "@0.5")
    ask("overlay|", 'Ok("off')
    press(*typed("overlay"), ENTER, "@0.5")
    ask("overlay|", 'Ok("on')
    press(TO_SHELL)
    there(True, 0x90)
    press(toggle)
    there(False, 0x90)
    goes_on()
    ask("overlay|", 'Ok("off')
    ask("freeze|", 'Ok("done")')
    quiet(answered)


def test_overlay():
    fill_states(OVERLAY_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (one := pathlib.Path(tmp, "games/probe/One.prb")).parent.mkdir(parents=True)
        one.write_bytes(b"PRB1\x40\x80\xc0\0")
        subprocess.run(["mcopy", "-s", "-i", f"{OVERLAY_CARD}@@1048576", one.parent, "::games/"], check=True)
    log = run("overlay", "systems", "ready", overlays, ("-drive", f"if=sd,format=raw,file={OVERLAY_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log
    check_card(OVERLAY_CARD)


def beside_pictures(again, _, wait, port):
    """A state that isn't a file yet, while a person saves, changes the disk, resets, loads or ends the game, and while the power goes."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    two = "start|/games/probe/Two (Disk 1 of 2).prb"

    def until_said(line, want):
        end = time.monotonic() + 30
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    def red(value):
        until_said("read|/probe/video/red", f'Ok("2 \\"{value}')

    def begin(value):
        """A state with this in it that stays a copy. What comes behind isn't in it."""
        ask(f"write|/probe/video/red|0|{value}", 'Ok("done")')
        ask("keep|slow", "Ok(")
        until_said("keep|?", 'Ok("true')
        ask(f"write|/probe/video/red|0|{value + 1}", 'Ok("done")')
        red(value + 1)

    files = lambda: wait.log().count("state Auto: ")
    ask(two, 'Ok("done")')
    assert wait("it has begun", timeout=30), "no game"
    if not again:
        # Others have left it a state.
        ask("reset|", 'Ok("done")')
        red(16)
        before = files()
        begin(32)
        # One by hand has what is there now, and the other one still waits.
        ask("opened|", "Ok(")
        number = re.search(r"(\d+) /open/Two", wait.log().rsplit("WORLD opened|", 1)[1])[1]
        ask(f"save|{number}|5", 'Ok("done")')
        # Nor does another disk change it.
        ask("insert|1", 'Ok("done")')
        red(80)
        ask("keep|?", 'Ok("true')
        assert files() == before, "it became a file"
        ask("keep|on", "Ok(")
        assert wait("state Auto: ", before + 1), "it never becomes a file"
        quiet(answered)
        # The power goes before the next one is a file: the one before is whole.
        begin(40)
        assert files() == before + 1, "another file"
        return
    red(32)
    ask("disks|", 'Ok("Some(Disks { count: 2, drives: [Some(0), None] })")')
    # Whoever loads another one goes on from there.
    begin(42)
    ask("start|/probe/states/5", 'Ok("done")')
    red(33)
    # After a reset it is gone with its machine.
    begin(44)
    ask("reset|", 'Ok("done")')
    red(16)
    until_said("keep|?", 'Ok("false')
    # The end makes one of what is there then.
    begin(46)
    ask("end|", 'Ok("done")')
    quiet(answered)
    ask(two, 'Ok("done")')
    red(47)
    ask("freeze|", 'Ok("done")')
    quiet(answered)


VIEWER_CARD = ROOT / "target/test-viewer-card.img"


def bitmap(width, height, colour):
    """A BMP of one colour with a white frame."""
    line = lambda y: b"".join(b"\xFF" * 3 if min(x, y, width - 1 - x, height - 1 - y) < 7 else bytes(colour[::-1]) for x in range(width)) + bytes(-width * 3 % 4)
    return b"BM" + struct.pack("<13I", 0, 0, 54, 40, width, height, 24 << 16 | 1, *[0] * 6) + b"".join(map(line, range(height)))


def viewer(qmp_path, wait, port):
    """Pictures of a folder that isn't one of games: the next one, modes, a slide show, and the end."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)

    def until(what, want, colour):
        end = time.monotonic() + 30
        while True:
            screenshot(qmp_path, "qemu-viewer")
            _, size, _, data = (ROOT / "target/qemu-viewer.ppm").read_bytes().split(b"\n", 3)
            width, height = map(int, size.split())
            middle = dot(data, height // 2 * width + width // 2)
            if (width, height) == want and all(abs(a - b) <= 16 for a, b in zip(middle, colour)):
                return
            assert time.monotonic() < end, f"{what}: {width}x{height}, {middle.hex()}"
            time.sleep(0.2)

    # Three megabytes: on a busy computer that takes its time.
    assert answered("start|/pictures/a.bmp", 'Ok("done")', 90), "the viewer doesn't start"
    until("a large one", (720, 576), (0xC0, 0, 0))
    ask("read|/viewer/width", 'Ok("4 \\"1200')
    press("=4f")
    until("a small one", (320, 240), (0, 0xC0, 0))
    press("=4f")
    until("the third", (720, 576), (0, 0, 0xC0))
    # The slide show keeps the mode.
    ask("write|/viewer/slideshow|0|2", 'Ok("done")')
    until("on its own", (720, 576), (0xC0, 0, 0))
    until("and on", (720, 576), (0, 0xC0, 0))
    ask("write|/viewer/slideshow|0|0", 'Ok("done")')
    ask("guest|", 'Ok("Some(Guest { title: \\"a\\"')
    press("=29")
    end = time.monotonic() + 10
    while not answered("guest|", 'Ok("None', timeout=1):
        assert time.monotonic() < end, "Escape doesn't end it"
    quiet(answered)


def rounds(wait, port):
    """Two functions for the Amiga that works with its hard disk: a register, and to wait until it has done so many rounds."""
    def value(name):
        line = f"read|/amiga/cpu/{name}"
        # Only whole lines: half a number is one, too.
        told = lambda: re.findall(rf"^WORLD {re.escape(line)} = (.*)\n", wait.log().replace("\r", ""), re.M)
        before, end = len(told()), time.monotonic() + 20
        while time.monotonic() < end:
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
                s.sendto(b"LB-ASK " + line.encode(), ("127.0.0.1", port))
            for _ in range(100):
                if len(told()) > before:
                    break
                time.sleep(0.02)
            if (now := told()[before:]) and (found := re.search(r"\$([0-9a-f]+)", now[-1])):
                return int(found[1], 16)
            before = len(told())
        raise AssertionError(f"no {name}")

    def until(round):
        end = time.monotonic() + 240
        while (now := value("d5")) < round:
            assert value("d3") == 0, "the hard disk has failed"
            assert time.monotonic() < end, f"round {now}, not {round}"
            time.sleep(0.1)
        return now

    return value, until


def harddisk(folder, step, qmp_path, wait, port):
    """An Amiga with a free ROM, whose program writes and reads its hard disk all the time and adds up what it finds. `step`: 0, and after a restart 1 and 2."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    value, until = rounds(wait, port)

    def right_at_the_end():
        """The sum of all it has read is only right if it has met the disk of its time every time."""
        until(folder.rounds)
        assert (value("d3"), value("d4")) == (0, folder.sum)

    def leave():
        ends = wait.log().count("mode 480p60 after")
        ask("end|", 'Ok("done")')
        # Up to eight seconds for the disk, and the state after it.
        assert wait("mode 480p60 after", ends + 1, timeout=30), "it doesn't end"

    ask("start|/games/amiga/hard/Work.hdf", 'Ok("done")')
    assert wait("game in ", timeout=20), "no game"
    ask("disks|", 'Ok("Some(Disks { count: 1, ')
    if step == 0:
        until(20)
        press("m2", "@0.3", "o")
        assert wait("S1: ") and wait("KB written"), "not saved"
        press("b", "b")
        now = until(45)
        # Nothing goes on, and nothing gets lost.
        ask("freeze|", 'Ok("done")')
        held = value("d5")
        time.sleep(1)
        assert value("d5") == held >= now
        ask("go on|", 'Ok("done")')
        # Back to the state: the disk is that of round 20 again, or the sum will be wrong.
        press("m3", "@0.3", "o")
        end = time.monotonic() + 60
        while value("d5") >= held:
            assert time.monotonic() < end, "not loaded"
        until(60)
        # In the middle of its work: Ctrl+Alt+Del, which is Flyback's own over the bar.
        press("=2c+e3", "@0.5", "=4c+e0+e2")
        assert wait("restart by Ctrl+Alt+Del"), "no restart"
        assert wait("flyback 0.", 2, timeout=30), "it doesn't restart"
    elif step == 1:
        assert wait("goes on"), "it begins anew"
        assert value("d5") >= 55
        # The end comes while a state is being made, as every pause wants one: what is still to be written is written nevertheless.
        for n in range(6):
            until(value("d5") + 1)
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
                s.sendto(b"LB-ASK freeze|", ("127.0.0.1", port))
            time.sleep(0.004 * (n + 1))
            ask("end|", 'Ok("done")')
            ask("start|/games/amiga/hard/Work.hdf", 'Ok("done")')
            assert wait("game in ", n + 2, timeout=20) and wait("goes on", n + 2), "it begins anew"
        right_at_the_end()
        leave()
        # The first state again, long after.
        ask("start|/games/amiga/hard/Work.hdf", 'Ok("done")')
        assert wait("game in ", 8, timeout=20), "no game"
        assert value("d5") == folder.rounds
        press("m3", "@0.3", "o")
        end = time.monotonic() + 60
        while value("d5") == folder.rounds:
            assert time.monotonic() < end, "not loaded"
        until(40)
        # The power goes.
    elif step == 2:
        right_at_the_end()
        leave()
        # Another image with the same name has a journal and states of its own.
        ask("start|/games/amiga/soft/Work.hdf", 'Ok("done")')
        until(20)
        leave()
        ask("start|/games/amiga/hard/Work.hdf", 'Ok("done")')
        assert wait("game in ", 3, timeout=20), "no game"
        assert value("d5") == folder.rounds, "its state is gone"
        assert (value("d3"), value("d4")) == (0, folder.sum)
        leave()
    else:
        # Open behind another one, and in front again.
        ask("reset|", 'Ok("done")')
        assert wait("game in ", 2, timeout=20), "no reset"
        # What it left on the disk makes another sum: only that nothing goes wrong.
        until(10)
        # The keys of an Amiga that restart it, and nothing else: it stands at its beginning until one of them goes up. The menu key is the right Amiga key, too.
        for held in (("[e0+e3+e7", "]e7+e3+e0"), ("[e0+e3", "[65", "]65+e3+e0")):
            before = until(value("d5") + 5)
            press(*held[:-1])
            end = time.monotonic() + 20
            while value("pc") != 0xFC0008:
                assert time.monotonic() < end, "the keys don't restart it"
            time.sleep(0.5)
            assert value("pc") == 0xFC0008, "it doesn't wait for the keys"
            press(held[-1])
            end = time.monotonic() + 60
            while value("d5") >= before:
                assert time.monotonic() < end, "it doesn't start again"
            until(3)
        assert wait.log().count("game in ") == 2 and "restart by" not in wait.log(), "more than the Amiga has started again"
        ask("start|/games/c64/Probe.prg", 'Ok("done")')
        assert wait("game in 384x272", timeout=20), "no other game"
        time.sleep(1)
        ask("start|/games/amiga/hard/Work.hdf", 'Ok("done")')
        until(20)
        # Another image takes its place while it is behind another one: its machine must not write into that.
        ask("start|/games/c64/Probe.prg", 'Ok("done")')
        assert wait("Probe goes on", timeout=20), "no other game"
        ask("replace|/games/amiga/soft/Work.hdf|/games/amiga/hard/Work.hdf", 'Ok("done")')
        quiet(answered)
        ask("opened|", "Ok(")
        opened = re.findall(r'^WORLD opened\| = Ok\("(.*)"\)', wait.log().replace("\r", ""), re.M)[-1]
        ask(f"bring|{next(o.split()[0] for o in opened.split(' | ') if 'Work' in o)}", "Ok(")
        assert wait("begins anew: another file has taken the place"), "it goes on"
        assert wait("game in ", 4, timeout=20), "no new game"
        until(30)
        leave()
        # The journal of the one that was there before has made room for the new one. That of the one that was moved stays, and what only has such a name.
        gone = re.search(r"room for (\w+\.LOG)", wait.log())[1]
        assert wait(f"{gone}: its hard disk is gone, removed"), "its journal is still there"
        ask(f"entry|/saves/amiga/{gone}", "Err(NotFound)")
        ask("entry|/saves/amiga/fake.log", "Ok(")
        assert wait.log().count("its hard disk is gone") == 1
        # A disk as a drive hears it, larger than other files may be. The program on it writes to it.
        begun = wait.log().count("game in ")
        ask("start|/games/amiga/Heard.scp", 'Ok("done")')
        assert wait("14680064 bytes from the card", timeout=30) and wait("game in ", begun + 1, timeout=20), "no disk of flux"
        time.sleep(10)
        leave()
        on = wait.log().count(", goes on")
        ask("start|/games/amiga/Heard.scp", 'Ok("done")')
        changed = wait.log().count("with changes on its disk")
        assert wait("14680064 bytes from the card", 2, timeout=30) and wait(", goes on", on + 1, timeout=20), "it doesn't go on"
        ask("reset|", 'Ok("done")')
        assert wait("with changes on its disk", changed + 1, timeout=30), "what it wrote is lost"
        # Another whole machine by the menu, and anew as that after the question.
        ask("options|", 'Ok("chips ocs | chip-memory 512k | slow-memory 512k | ')
        press("m", "@0.5", "SS", "@0.3", "o", "@0.5", "r", "@0.3")
        ask("options|", 'Ok("chips ocs | chip-memory 512k | slow-memory none | ')
        press("r", "@0.3")
        ask("options|", 'Ok("chips ecs | chip-memory 1m | slow-memory 512k | ')
        press("u", "@0.3", "o", "@0.3", "2")
        assert wait("with changes on its disk", changed + 2, timeout=30), "the other machine doesn't start"
        leave()
        # Empty ones, by the shell.
        press(*typed("mkdisk -n Games /new.adf; mkdisk -s 1M /new.hdf"), "=28")
        end = time.monotonic() + 60
        while not (answered("entry|/new.adf", "Ok", timeout=1) and answered("room|/", "Ok", timeout=1) and answered("entry|/new.hdf", 'Ok("Entry { name: \\"new.hdf\\", kind: Game, size: 1048576', timeout=1)):
            assert time.monotonic() < end, "no empty disks"
        quiet(answered)
        # With a file system, and with partitions: what the shell has only as an app.
        press(*typed("mkdisk -s 2M -n Work /made.hdf; mkdisk -s 8M /parts.hdf; part add -n One -s 3M /parts.hdf; mkdisk -s 20M -n GAMES /dos.img; > /all.txt"), "=28")
        end = time.monotonic() + 120
        while not answered("entry|/all.txt", "Ok", timeout=1):
            assert time.monotonic() < end, "no formatted disks"
        quiet(answered)
        # An image that a game has open stays as it is, in front and behind, and nobody else may change one.
        ask("patch|/games/amiga/hard/Work.hdf|0|", 'Ok("done")')
        ask("start|/games/amiga/hard/Work.hdf", 'Ok("done")')
        # It is another disk now than the one of the state.
        until(3)
        assert value("d5") < 50, "the state of the disk as it was before"
        for path in ("/games/amiga/hard/Work.hdf", "/games/amiga/HARD/work.HDF"):
            ask(f"patch|{path}|0|", 'Err(Other("a game has it open: end that first"))')
            quiet(answered)
        ask("start|/games/c64/Probe.prg", 'Ok("done")')
        assert wait("Probe goes on", 2, timeout=20), "no other game"
        ask("patch|/games/amiga/hard/Work.hdf|512|x", 'Err(Other("a game has it open: end that first"))')
        leave()
        # A disk is read while others write, which throws away what is known of its place: far into it all of the way is gone again.
        begun, played = wait.log().count("game in "), wait.log().count("play /games/amiga/Heard.scp")
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            # The next question takes the place of this one, which has to have begun by then. A busy computer may need more than a moment, or lose it.
            for _ in range(5):
                s.sendto(b"LB-ASK start|/games/amiga/Heard.scp", ("127.0.0.1", port))
                if wait("play /games/amiga/Heard.scp", played + 1, timeout=5):
                    break
            else:
                raise AssertionError("the disk isn't started")
        # 4 s on a quick computer. The folder grows with every file, so a slow one needs longer and longer for each.
        end, n = time.monotonic() + 180, 0
        while not wait("game in ", begun + 1, timeout=0.01):
            assert "can't be read" not in wait.log() and time.monotonic() < end, "a disk isn't loaded beside others"
            ask(f"write|/small{n}.txt|0|x", 'Ok("done")')
            n += 1
        assert n > 1, "nobody has written"
        leave()
        # Something changes before every single piece, as when somebody uploads a thousand small files. Nobody has fetched the answer to the start
        # above: with the same letters this one would get it, and nothing begin.
        def blocks():
            ask("counts|", 'Ok("[')
            return int(re.findall(r"WORLD counts\| = Ok\(\"\[\d+, (\d+)", wait.log())[-1])

        ask("restless|on", 'Ok("0")')
        begun, before, now = wait.log().count("game in "), blocks(), time.monotonic()
        ask("start|/games/amiga/HEARD.scp", 'Ok("done")')
        assert wait("game in ", begun + 1, timeout=60), "a disk isn't loaded beside changes without a pause"
        read, now = blocks() - before, time.monotonic() - now
        ask("restless|off", 'Ok("')
        changes = int(re.findall(r'WORLD restless\|off = Ok\("(\d+)', wait.log())[-1])
        print(f"harddisk: {changes} changes while a disk of 28672 blocks was loaded, {read} blocks read, {now:.1f} s")
        # However many there were: every block once, its part of the table, and what was read ahead for nothing.
        assert changes > 100 and 28672 <= read < 3 * 28672, f"{changes} changes, {read} blocks"
        leave()
        quiet(answered)
    if step > 1:
        # Only step 1 ends with a power cut: here nothing may be lost.
        press("=4c+e0+e2")
        assert wait("card: all written"), "not all written"


def stick_disk(folder, all, qmp_path, wait, port):
    """The same with a hard disk on a stick, which is pulled out while the program works with it."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    value, until = rounds(wait, port)
    game = "start|/usb/WORK/games/amiga/hard/Work.hdf"

    def plug(times):
        ask(f"plug|0|{STICK_MB << 10}", 'Ok("done")')
        assert wait("/usb/WORK: FAT32", times), "no /usb/WORK"

    plug(1)
    ask(game, 'Ok("done")')
    assert wait("game in ", timeout=20), "no game"
    until(20)
    # Its state is on the card.
    ask("freeze|", 'Ok("done")')
    quiet(answered)
    ask("go on|", 'Ok("done")')
    until(35)
    ask("pull|0", "Ok(")
    end = time.monotonic() + 40
    while value("d3") == 0:
        assert time.monotonic() < end, "the program never hears that its disk is gone"
    ask("end|", 'Ok("done")')
    quiet(answered)
    ask(game, "Err(")
    # Another one with the same name isn't it: the first one has the name for itself.
    ask(f"plug|1|{STICK_MB << 10}", 'Ok("done")')
    assert wait("/usb/WORK 2: FAT32"), "no /usb/WORK 2"
    plug(2)
    begun = wait.log().count("game in ")
    ask(game, 'Ok("done")')
    assert wait("game in ", begun + 1, timeout=30), "no game"
    ask("reset|", 'Ok("done")')
    assert wait("game in ", begun + 2, timeout=30), "no reset"
    until(10)
    assert value("d3") == 0
    ask("end|", 'Ok("done")')
    quiet(answered)
    for n, name in ((0, "WORK"), (1, "WORK 2")):
        ask(f"eject|{name}", f'Ok("{name}")')
        before = all.files[n].read_bytes()
        all.fetch(qmp_path, n)
        all.check(n)
        assert (before == all.files[n].read_bytes()) == (n == 1), "the wrong stick was changed"


STICK_DISK_CARD = ROOT / "target/test-stick-disk-card.img"


def test_stick_disk():
    fill_states(STICK_DISK_CARD, 128)
    subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-emu-check", "--example", "harddisk"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        made = subprocess.run([ROOT / "target/release/examples/harddisk", tmp], check=True, stdout=subprocess.PIPE, text=True).stdout.split()
        folder = types.SimpleNamespace(sum=int(made[0], 16), rounds=int(made[1], 16))
        image = lambda *words: subprocess.run([words[0], "-i", f"{STICK_DISK_CARD}@@1048576", *words[1:]], check=True)
        image("mmd", "::roms/amiga")
        image("mcopy", tmp / "free.rom", "::roms/amiga/")
        (hard := tmp / "games/amiga/hard").mkdir(parents=True)
        shutil.copy(tmp / "user.adf", hard / "User.adf")
        shutil.copy(tmp / "work.hdf", hard / "Work.hdf")
        all = Sticks(tmp)
        for n in (0, 1):
            all.make(n, "WORK")
            all.put(n, tmp / "games")
        log = run("stick disk", "sticks", "ready", functools.partial(stick_disk, folder, all), ("-drive", f"if=sd,format=raw,file={STICK_DISK_CARD}", *all.extra()))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crashed" not in log
    check_card(STICK_DISK_CARD)


def two_places(ask, wait):
    """Apps on the card and in the home are one folder, and the newer one of two counts. On the card is one of build 100, and /late.app is one of 120, /early.app of 50."""
    def copy(path, to):
        ask(f"copy|{path}|{to}", 'Ok("done")')

    def runs(path):
        ask("start|/apps/ringlet.app", 'Ok("done")')
        assert re.findall(r"^(\S+ringlet.app) read", wait.log(), re.M)[-1] == path, f"not {path}"
        ask("end|", 'Ok("done")')

    at_home, on_card = "/usb/T7/apps/ringlet.app", "/apps/ringlet.app"
    ask("list|/card", 'Ok("apps:Folder:0 | games')
    runs(on_card)
    ask("folder|/usb/T7/apps", 'Ok("done")')
    copy("/early.app", at_home)
    runs(on_card)
    copy("/late.app", at_home)
    runs(at_home)
    # One name in the list, and the file that counts behind it.
    ask("list|/apps", 'Ok("')
    assert wait.log().rsplit("WORLD list|/apps", 1)[1].split("\n", 1)[0].count("ringlet.app") == 1, "not one name for both"
    ask("read|/apps/ringlet.app|56", 'Ok("64 \\"x')
    ask("read|/card/apps/ringlet.app|56", 'Ok("64 \\"d')
    # New ones go to the card, whatever is in the home.
    copy("/early.app", on_card)
    ask("read|/card/apps/ringlet.app|56", 'Ok("64 \\"2')
    runs(at_home)
    ask("remove|/apps/ringlet.app", 'Ok("done")')
    ask("entry|/usb/T7/apps/ringlet.app", "Err(NotFound)")
    runs(on_card)
    ask("remove|/apps/ringlet.app", 'Ok("done")')
    ask("entry|/apps/ringlet.app", "Err(NotFound)")


def housed(folder, all, step, qmp_path, wait, port):
    """Flyback's home on a USB disk: copied, broken off and copied again; then it is there, pulled out and back; then it isn't there at the start."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    value, until = rounds(wait, port)
    game = "start|/games/amiga/hard/Work.hdf"

    def by(line, want, seconds=60):
        end = time.monotonic() + seconds
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"
            time.sleep(0.1)

    def line(text):
        time.sleep(0.5)
        keys.press("127.0.0.1", *typed(text), "=28", port=port)

    def yes():
        question(ask, wait)
        keys.press("127.0.0.1", "=4f", "@0.2", "=28", port=port)

    def leave():
        begun = wait.log().count("mode 480p60 after")
        ask("end|", 'Ok("done")')
        assert wait("mode 480p60 after", begun + 1, timeout=30), "it doesn't end"
        quiet(answered)

    def restarts():
        assert wait("usb: everything stored", timeout=60) and wait("card: all written"), "no restart"
        # QEMU stops there, and the sticks are as they were left.
        time.sleep(1)
        all.fetch(qmp_path, 0)

    plug = f"plug|0|{STICK_MB << 10}"
    if step == 0:
        by("home|", 'Ok("Card")')
        ask(plug, 'Ok("done")')
        by("list|/usb", 'Ok("T7:Folder:0")')
        ask(game, 'Ok("done")')
        assert wait("game in ", timeout=20), "no game"
        until(20)
        leave()
        # Pulled out while it copies: the card stays the home, and the next time it goes on.
        line("home set T7")
        yes()
        ask("pull|0", "Ok(")
        time.sleep(2)
        by("home|", 'Ok("Card")')
        ask(plug, 'Ok("done")')
        by("list|/usb", 'Ok("T7:Folder:0")')
        line("home set T7")
        yes()
        assert wait("home: /usb/T7, with the next start", timeout=90), "not copied"
        restarts()
    elif step == 1:
        # One with another number isn't it.
        ask(f"plug|1|{STICK_MB << 10}", 'Ok("done")')
        assert answered("list|/games", "Ok", timeout=2) is False, "it doesn't wait for its home"
        ask(plug, 'Ok("done")')
        assert wait("Flyback's home is /usb/T7"), "no home"
        ask("home|", 'Ok("Disk(\\"T7\\")")')
        by("list|/", 'Ok("amiga:Folder:0 | apps:Folder:0 | card:Folder:0 | games:Folder:0 | home:Folder:0 | roms:Folder:0 | saves:Folder:0 | system:Folder:0 | usb:Folder:0 | ')
        by("list|/card", 'Ok("apps:Folder:0 | games:Folder:0 | home:Folder:0 | roms:Folder:0 | saves:Folder:0")')
        by("games|", 'Ok("Disk in  | Probe in  | User in hard | Work in hard")')
        # The state and the journal of the original are those of the copy.
        ask(game, 'Ok("done")')
        assert wait(", goes on", timeout=30), "its state isn't there"
        assert value("d5") >= 20
        until(35)
        leave()
        assert wait("at home"), "its state isn't written there"
        ask("write|/home/note.txt|0|text", 'Ok("done")')
        two_places(ask, wait)
        ask("eject|T7x", "Err(")
        begun = wait.log().count("game in ")
        ask(game, 'Ok("done")')
        assert wait("game in ", begun + 1, timeout=30)
        until(45)
        # A place of its own, on the disk, too: the hard disk is as it was then.
        ask("opened|", "Ok(")
        number = re.search(r"(\d+) /open/", wait.log().rsplit("WORLD opened|", 1)[1])[1]
        ask(f"save|{number}|3", 'Ok("done")')
        assert re.search(r"\.S3: \d+ KB written in \d+ ms, at home", wait.log()), "the state isn't on the disk"
        kept = value("d5")
        until(kept + 15)
        begun = wait.log().count("state Undo")
        ask("start|/amiga/states/3", 'Ok("done")')
        # What it was is kept first, and one step later the state is in it.
        assert wait("state Undo", begun + 1, timeout=30), "what it was isn't kept"
        by("freeze|", 'Ok("done")')
        end = time.monotonic() + 10
        while (at := value("d5")) >= kept + 15 and time.monotonic() < end:
            time.sleep(0.2)
        assert 45 <= at < kept + 15, "it doesn't go on from there"
        ask("go on|", 'Ok("done")')
        until(kept + 5)
        assert value("d3") == 0
        ask("eject|T7", 'Err(Other("Flyback\'s home is there')
        # Out in the middle of it.
        ask("pull|0", "Ok(")
        assert wait("Flyback's home T7 is gone"), "nobody says so"
        ask("home|", 'Ok("Gone')
        ask("write|/saves/x.txt|0|text", 'Err(Other("Flyback\'s home, the disk T7')
        ask("list|/card/saves", 'Ok("AMIGA')
        assert answered(f"save|{number}|4", "Err(", 60), "saved without its disk"
        # Switched off now, what it has reached would be lost: that is asked before anything ends.
        ask("off|", 'Err(Other("T7 isn\'t plugged in: ')
        ask("opened|", f'Ok("{number} ')
        ask("end|", 'Ok("done")')
        time.sleep(3)
        ask(plug, 'Ok("done")')
        assert wait("Flyback's home is /usb/T7", 2), "it isn't the home again"
        by("read|/home/note.txt|0", 'Ok("4 ')
        begun = wait.log().count("game in ")
        ask(game, 'Ok("done")')
        assert wait("game in ", begun + 1, timeout=30), "no game after that"
        assert value("d5") >= 35 and value("d3") == 0
        until(value("d5") + 5)
        assert value("d3") == 0
        leave()
        ask("eject|T7", 'Ok("T7")')
        all.fetch(qmp_path, 0)
    else:
        assert wait("isn't there. This time it is the card", timeout=60), "nobody says that it is the card"
        ask("home|", 'Ok("Missed(\\"T7\\", false)')
        by("games|", 'Ok("Disk in  | Probe in  | ')
        ask(game, 'Ok("done")')
        assert wait(", goes on", timeout=30), "the card's own state isn't there"
        assert 20 <= value("d5") < 35, "that is the state of the disk"
        until(40)
        leave()
        assert "at home" not in wait.log()
        ask(plug, 'Ok("done")')
        assert wait("It counts from the next start on"), "nobody says that it came late"
        ask("home|", 'Ok("Missed(\\"T7\\", true)')
        ask("may format|1", 'Err(Other("it is Flyback\'s home')
        line("home set card")
        yes()
        assert wait("home: the card, with the next start"), "it doesn't go back"
        restarts()


def test_housed():
    subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-emu-check", "--example", "harddisk"], cwd=ROOT, check=True)
    # Large clusters as on a large disk: more than 8 KB don't go with one of this size.
    for kind in ("exfat", "fat", "large"):
        card = ROOT / f"target/test-housed-{kind}.img"
        fill_states(card, 128)
        with tempfile.TemporaryDirectory() as tmp:
            tmp = pathlib.Path(tmp)
            made = subprocess.run([ROOT / "target/release/examples/harddisk", tmp], check=True, stdout=subprocess.PIPE, text=True).stdout.split()
            folder = types.SimpleNamespace(sum=int(made[0], 16), rounds=int(made[1], 16))
            image = lambda *words, **more: subprocess.run([words[0], "-i", f"{card}@@1048576", *words[1:]], check=True, **more)
            image("mmd", "::roms/amiga", "::games/amiga", "::games/amiga/hard")
            image("mcopy", tmp / "free.rom", "::roms/amiga/")
            image("mcopy", tmp / "user.adf", "::games/amiga/hard/User.adf")
            image("mcopy", tmp / "work.hdf", "::games/amiga/hard/Work.hdf")
            (tmp / "apps").mkdir()
            for name, build in (("apps/ringlet", 100), ("late", 120), ("early", 50)):
                app = bytearray((ROOT / "target/apps/ringlet.app").read_bytes())
                app[56:64] = struct.pack("<Q", build)
                app[48:56] = struct.pack("<Q", app_sum(app))
                (tmp / f"{name}.app").write_bytes(app)
            image("mcopy", "-D", "o", "-s", tmp / "apps", tmp / "late.app", tmp / "early.app", "::")
            all = Sticks(tmp)
            all.make_exfat(0, "T7") if kind == "exfat" else all.make(0, "T7", *((16, True, 16) if kind == "large" else ()))
            all.make(1, "OTHER")
            (tmp / "beam-home.txt").write_text(f"id: {7:032x}\ndisk: T7\n")
            all.put(1, tmp / "beam-home.txt")

            def tree(name):
                shutil.rmtree(tmp / name, ignore_errors=True)
                (tmp / name).mkdir()
                image("mcopy", "-s", "-n", "-Q", "::SAVES", "::games", tmp / name)
                return {str(f.relative_to(tmp / name)): f.read_bytes() for f in (tmp / name).rglob("*") if f.is_file()}

            for step in range(3):
                extra = ("-drive", f"if=sd,format=raw,file={card}", "-action", "reboot=shutdown,shutdown=pause", *all.extra())
                before = tree("before") if step == 1 else None
                log = run(f"housed {kind} {step}", "sticks", "ready", functools.partial(housed, folder, all, step), extra)
                for bad in ("PANIC", "EXCEPTION", "crashed", "NOT everything", "not all written"):
                    assert bad not in log, bad
                check_card(card)
                all.check_exfat(0) if kind == "exfat" else all.check(0, cut=True)
                assert before is None or before == tree("after"), "the card was changed although the home is the disk"
            assert subprocess.run(["mtype", "-i", f"{card}@@1048576", "::system/home.txt"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode, "the card still knows the disk"


HARD_CARD = ROOT / "target/test-hard-card.img"


def test_harddisk():
    fill_states(HARD_CARD, 128)
    add_commands(HARD_CARD)
    subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-emu-check", "--example", "harddisk"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        made = subprocess.run([ROOT / "target/release/examples/harddisk", tmp], check=True, stdout=subprocess.PIPE, text=True).stdout.split()
        folder = types.SimpleNamespace(sum=int(made[0], 16), rounds=int(made[1], 16))
        image = lambda *words: subprocess.run([words[0], "-i", f"{HARD_CARD}@@1048576", *words[1:]], check=True)
        # As on a card that was used for long: clusters of one block, and what is free lies in pieces.
        crowd = [tmp / f"{i:03}.tmp" for i in range(600)]
        for file in crowd:
            file.write_bytes(bytes(8192))
        image("mmd", "::crowd")
        image("mcopy", *crowd, "::crowd")
        image("mdel", *(f"::crowd/{file.name}" for file in crowd[::2]))
        image("mmd", "::games/amiga", "::games/amiga/hard", "::games/amiga/soft", "::roms/amiga")
        image("mcopy", tmp / "free.rom", "::roms/amiga/")
        image("mcopy", tmp / "user.adf", "::games/amiga/hard/User.adf")
        image("mcopy", tmp / "work.hdf", "::games/amiga/hard/Work.hdf")
        image("mcopy", tmp / "heard.scp", "::games/amiga/Heard.scp")
        image("mcopy", tmp / "user.adf", "::games/amiga/soft/User.adf")
        image("mcopy", tmp / "work.hdf", "::games/amiga/soft/Work.hdf")
        (tmp / "fake.log").write_bytes(b"LBHDLOG2" + bytes(504))
        image("mmd", "::SAVES", "::SAVES/AMIGA")
        image("mcopy", tmp / "fake.log", "::SAVES/AMIGA/FAKE.LOG")
        with HARD_CARD.open("r+b") as f:
            # Where to look for free ones first: from the beginning.
            f.seek((2048 + 1) * 512 + 492)
            f.write((2).to_bytes(4, "little"))
        extra = ("-drive", f"if=sd,format=raw,file={HARD_CARD}")
        for step in range(4):
            log = run(f"harddisk {step}", "systems", "ready", functools.partial(harddisk, folder, step), extra)
            for bad in ("PANIC", "EXCEPTION", "crashed", "not written", "not loaded", "never came back", "took too long", "Failed", "can't be used", "as the game left it"):
                assert bad not in log, bad
            check_card(HARD_CARD, cut=step == 1)
            pieces = [int(n) for n in re.findall(r"room for \w+\.LOG: 16385 blocks in (\d+) pieces", log)]
            assert step or pieces[0] > 100, f"the journal is in {pieces} pieces"
            if step == 2:
                image("mcopy", "-n", "-o", "::games/amiga/hard/Work.hdf", tmp / "now.hdf")
                assert (tmp / "now.hdf").read_bytes() == (tmp / "after.hdf").read_bytes(), "something else is on the hard disk"
        image("mcopy", "-n", "-o", "::new.adf", "::new.hdf", tmp)
        assert (tmp / "new.adf").read_bytes().startswith(b"DOS\0") and b"\5Games" in (tmp / "new.adf").read_bytes() and (tmp / "new.hdf").read_bytes() == bytes(1 << 20)
        image("mcopy", "-n", "-o", "::made.hdf", "::parts.hdf", "::dos.img", tmp)
        made, parts, dos = ((tmp / name).read_bytes() for name in ("made.hdf", "parts.hdf", "dos.img"))
        assert made[:4] == b"DOS\0" and made[1 << 20:][:4] == bytes((0, 0, 0, 2)) and b"\4Work" in made[1 << 20:][:512]
        assert parts[:4] == b"RDSK" and parts[512:516] == b"PART" and parts[128 * 512:][:4] == b"DOS\0" and len(parts) == 8 << 20
        assert dos[510:512] == b"\x55\xaa" and "GAMES" in subprocess.run(["mdir", "-i", f"{tmp / 'dos.img'}@@32256", "::"], check=True, stdout=subprocess.PIPE, text=True).stdout


def bring_app(card, *names):
    """Puts apps on the card."""
    subprocess.run(["mmd", "-D", "s", "-i", f"{card}@@1048576", "::apps"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(["mcopy", "-D", "o", "-i", f"{card}@@1048576", *(ROOT / f"target/apps/{name}.app" for name in names), "::apps/"], check=True)


def test_viewer():
    make_card(VIEWER_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (folder := pathlib.Path(tmp, "pictures")).mkdir()
        for name, picture in {"c.bmp": (1000, 700, (0, 0, 0xC0)), "B.bmp": (320, 200, (0, 0xC0, 0)), "a.bmp": (1200, 900, (0xC0, 0, 0))}.items():
            (folder / name).write_bytes(bitmap(*picture))
        (folder / "notes.txt").write_text("no picture")
        subprocess.run(["mcopy", "-s", "-i", f"{VIEWER_CARD}@@1048576", folder, "::"], check=True)
    log = run("viewer", "systems", "ready", viewer, ("-drive", f"if=sd,format=raw,file={VIEWER_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log
    check_card(VIEWER_CARD)


NES_CARD = ROOT / "target/test-nes-card.img"


def nes(again, qmp_path, wait, port):
    """A game for the NES: its picture in a mode of its own, a key, its settings, its folder, and the memory with the battery. `again`: after the power was gone."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)

    def until_said(line, want):
        end = time.monotonic() + 30
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    def shows(what, size):
        end = time.monotonic() + 30
        while True:
            screenshot(qmp_path, "qemu-nes")
            _, now, _, data = (ROOT / "target/qemu-nes.ppm").read_bytes().split(b"\n", 3)
            if now == size and len(set(data[i:i + 3] for i in range(0, len(data), 3))) > 8:
                return
            assert time.monotonic() < end, f"{what}: {now}"
            time.sleep(0.2)

    ask("start|/games/nes/Probe.nes", 'Ok("done")')
    # It counts its starts where the battery is.
    starts, place = "read|/nes/memory|24576", "read|/nes/memory|19"
    until_said(starts, 'Ok("64 \\"\\\\u{1}')
    if again:
        # It went on where it was, and the button on the console leaves what is with the battery.
        assert not answered(place, 'Ok("64 \\"<', timeout=1), "it began anew"
        ask("reset|", 'Ok("done")')
        until_said(starts, 'Ok("64 \\"\\\\u{2}')
        until_said(place, 'Ok("64 \\"<')
        ask("start|/games/nes/Probe (Europe).nes", 'Ok("done")')
        assert wait("NES-PAL"), "no PAL mode"
        quiet(answered)
        return
    shows("the game", b"256 240")
    ask("list|/nes", 'Ok("cpu:Folder:0 | states:Folder:0 | video:Folder:0 | memory:File:65536")')
    until_said(place, 'Ok("64 \\"<')
    keys.press("127.0.0.1", "=4f", port=port)
    end = time.monotonic() + 10
    while answered(place, 'Ok("64 \\"<', timeout=1):
        assert time.monotonic() < end, "the key does nothing"
    ask("options|", 'Ok("region auto | palette neutral | overscan show | sprite-limit on | sound nes')
    ask("option|palette|1", 'Ok("done")')
    ask("start|/games/nes/Unknown.nes", 'Err(Other("a cartridge of a kind that isn\'t known here: mapper 200"))')
    quiet(answered)


def test_nes():
    make_card(NES_CARD)
    probe = (ROOT / "crates/emu-check/nes/probe.nes").read_bytes()
    with tempfile.TemporaryDirectory() as tmp:
        (folder := pathlib.Path(tmp, "games/nes")).mkdir(parents=True)
        (folder / "Probe.nes").write_bytes(probe)
        # Another game: a byte that nobody uses.
        (folder / "Probe (Europe).nes").write_bytes(probe[:0x3F10] + b"\0" + probe[0x3F11:])
        (folder / "Unknown.nes").write_bytes(probe[:6] + b"\x82\xC0" + probe[8:])
        subprocess.run(["mcopy", "-s", "-i", f"{NES_CARD}@@1048576", folder.parent, "::"], check=True)
    for again in (False, True):
        log = run("nes again" if again else "nes", "systems", "ready", functools.partial(nes, again), ("-drive", f"if=sd,format=raw,file={NES_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log
        check_card(NES_CARD)


NEOGEO_CARD = ROOT / "target/test-neogeo-card.img"


def neogeo(turn, qmp_path, wait, port):
    """A machine that only comes as a file, reads its game in pieces and needs the board's chips; the second time it goes on where it was."""
    wait("address 10.0.2.15/24")
    answered, ask = asker(wait, port)

    def until_said(line, want):
        end = time.monotonic() + 30
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    def shows(what, share):
        """Red behind all, and so much of the picture is something else."""
        end = time.monotonic() + 30
        while True:
            screenshot(qmp_path, "qemu-neogeo")
            _, size, _, data = (ROOT / "target/qemu-neogeo.ppm").read_bytes().split(b"\n", 3)
            red = sum(data[i] == 255 and max(data[i + 1:i + 3]) < 8 for i in range(0, len(data), 3)) * 3 / len(data)
            if size == b"320 224" and share[0] < 1 - red < share[1]:
                return
            assert time.monotonic() < end, f"{what}: {size}, {red}"
            time.sleep(0.2)

    game, counter = "/games/neogeo/game.zip", "read|/neogeo/memory|1048576"
    if turn == 0:
        ask(f"start|{game}", 'Err(Other("neogeo.app is missing: update Flyback again, or copy it into /apps"))')
        return
    ask(f"start|{game}", 'Ok("done")')
    if turn == 1:
        assert wait("The board's own chips are missing"), "nothing said"
        return
    until_said("read|/neogeo/memory|13631504", 'Ok("64 \\"\\\\u{12}4')
    shows("the game", (0.003, 0.02))
    assert not answered(counter, 'Ok("64 \\"\\0\\0', timeout=1), "it stands still"
    if turn == 2:
        press = functools.partial(keys.press, "127.0.0.1", port=port)
        # Forward and back, and a picture of later.
        time.sleep(3)
        press("[e3+4e", "@2", "]4e+e3")
        assert wait("forward: "), "it doesn't go forward"
        # Not longer: two seconds took nearly all that there was, on some computers all.
        press("[e3+4b", "@1", "]4b+e3")
        assert wait("back: "), "it doesn't go back"
        gone, left = map(int, re.findall(r"back: (\d+) pictures in \d+ ms, (\d+) more in", wait.log())[-1])
        assert gone > 0 and left > 0, (gone, left)
        shows("the game after going back", (0.003, 0.02))
        ask("options|", 'Ok("board europe | run-ahead as set (off)")')
        ask("option|run-ahead|2", 'Ok("done")')
        assert wait("run-ahead: 1 pictures") and wait("us for the mark and", timeout=90) and "run-ahead: off" not in wait.log(), "no picture of later"
        shows("the game of later", (0.003, 0.02))
        ask("start|/games/neogeo/locked.zip", 'Ok("done")')
        assert wait("are encrypted"), "nothing said"
        ask(f"start|{game}", 'Ok("done")')
        shows("the game once more", (0.003, 0.02))
        # Four rooms of that size in 2 GB, one has the locked one: the game used longest ago makes room, and goes on from its state later.
        for n in range(1, 5):
            ask(f"start|/games/neogeo/g{n}.zip", 'Ok("done")')
            until_said("read|/neogeo/memory|13631504", 'Ok("64 \\"\\\\u{12}4')
        assert wait("game makes room"), "no room was made"
        ask(f"start|{game}", 'Ok("done")')
        until_said("read|/neogeo/memory|13631504", 'Ok("64 \\"\\\\u{12}4')
        assert wait("g1 makes room"), "no room was made"
        shows("the game from its state", (0.003, 0.02))
    quiet(answered)


def test_neogeo():
    make_card(NEOGEO_CARD)
    log = ""
    with tempfile.TemporaryDirectory() as tmp:
        (made := pathlib.Path(tmp, "made")).mkdir()
        subprocess.run([ROOT / "target/release/examples/neogeo", "make", made], check=True)
        (games := pathlib.Path(tmp, "games/neogeo")).mkdir(parents=True)
        (roms := pathlib.Path(tmp, "roms/neogeo")).mkdir(parents=True)
        for name in ("game.zip", "locked.zip"):
            shutil.copy(made / name, games)
        for n in range(1, 5):
            shutil.copy(made / "game.zip", games / f"g{n}.zip")
        shutil.copy(made / "board.zip", roms / "neogeo.zip")
        for turn in range(4):
            bring = [[games.parent], None, [roms.parent], []][turn]
            if bring is None:
                bring_app(NEOGEO_CARD, "neogeo")
            elif bring:
                subprocess.run(["mcopy", "-s", "-i", f"{NEOGEO_CARD}@@1048576", *bring, "::"], check=True)
            log = run(f"neogeo {turn}", "systems", "ready", functools.partial(neogeo, turn), ("-drive", f"if=sd,format=raw,file={NEOGEO_CARD}"))
            assert "PANIC" not in log and "EXCEPTION" not in log
            assert (", goes on\n" in log) == (turn >= 2), "it began anew"
            check_card(NEOGEO_CARD)


VECTREX_CARD = ROOT / "target/test-vectrex-card.img"
HOMEBREW = "/games/vectrex/Homebrew"


def vectrex(turn, qmp_path, wait, port):
    """A machine that comes as a file and has a game in its ROM: that starts without a file. A stick counts as far as it is pushed. The second time all goes on."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    _, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def sees(what, line, good, timeout=30):
        end = time.monotonic() + timeout
        while True:
            before = wait.log().count(f"WORLD {line} = ")
            ask(line, "")
            answers = re.findall(re.escape(f"WORLD {line} = ") + r'Ok\("(.*?)\\?"\)', wait.log())
            if len(answers) > before and good(answers[-1]):
                return answers[-1]
            assert time.monotonic() < end, f"{what}: {answers[-1:]}"
            time.sleep(0.3)

    def shows(what):
        """Lines on black, in a picture of the TV set."""
        end = time.monotonic() + 30
        while True:
            screenshot(qmp_path, "qemu-vectrex")
            _, size, _, data = (ROOT / "target/qemu-vectrex.ppm").read_bytes().split(b"\n", 3)
            lit = sum(p[1] > 0x80 for p in (dot(data, i) for i in range(len(data) // 3))) * 3 / len(data)
            dark = sum(max(dot(data, i)) < 0x18 for i in range(len(data) // 3)) * 3 / len(data)
            if size == b"720 576" and 0.0005 < lit < 0.05 and dark > 0.9:
                return
            assert time.monotonic() < end, f"{what}: {size}, {lit}, {dark}"
            time.sleep(0.2)

    probe, seen = "/games/vectrex/Probe.vec", "peek|/vectrex/memory|51329"
    if turn == 0:
        for path in (probe, "/games/vectrex/Plain.bin"):
            ask(f"start|{path}", 'Err(Other("vectrex.app is missing: update Flyback again, or copy it into /apps"))')
        # Anything has this ending: only in its folder it is a game.
        ask("list|/games/vectrex", "")
        listed = wait.log().rsplit("WORLD list|/games/vectrex = ", 1)[1].split("\n")[0]
        assert "Plain.bin:Game:" in listed and "Probe.vec:Game:" in listed, listed
        ask("entry|/games/Plain.bin", 'Ok("Entry { name: \\"Plain.bin\\", kind: File')
        return
    if turn == 1:
        # Who has only what is on the card image: the console itself, and a game that came with Flyback.
        for path in ("/apps/vectrex", f"{HOMEBREW}/Quartz's Quest.bin", f"{HOMEBREW}/Demos/Springs.bin"):
            ask(f"start|{path}", 'Err(Other("the Vectrex ROM isn\'t included with Flyback: copy it to /roms/vectrex/vectrex.rom (8192 bytes)"))')
        return
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    ask("start|/apps/vectrex", 'Ok("done")')
    counter = lambda: int(sees("the game in the ROM", "peek|/vectrex/memory|51328", lambda text: True)[:2], 16)
    first = counter()
    sees("the game in the ROM", "peek|/vectrex/memory|51328", lambda text: int(text[:2], 16) != first)
    shows("the game in the ROM")
    if turn == 2:
        # A film that is larger than any cartridge: further than what is read at once.
        ask("start|/games/vectrex/Film.vec", 'Ok("done")')
        sees("the film", "peek|/vectrex/memory|16385", lambda text: 200 < int.from_bytes(bytes.fromhex(text[:4]), "little") < 600, 90)
        shows("the film")
    ask(f"start|{probe}", 'Ok("done")')
    # Buttons, whose lines are low, and the way of the stick: to the right, up.
    sees("nothing held", seen, lambda text: text[:6] == "ff0000", 60)
    shows("a cartridge")
    press("^x")
    sees("the first button", seen, lambda text: text[:6] == "fe0000")
    press("^", "^2:b")
    sees("the last one of the second player", seen, lambda text: text[:6] == "7f0000")
    press("^2:", "^right")
    sees("the cross", seen, lambda text: text[:6] == "ff0100")
    press("^up+left")
    sees("the cross", seen, lambda text: text[:6] == "ffff01")
    press("^,20000,-30000,0,0,0,0")
    sees("the stick", seen, lambda text: text[:6] == "ff0101")
    # A little: no direction for others.
    press("^,0,9000,0,0,0,0")
    sees("the stick, pushed a little", seen, lambda text: text[:6] == "ff0000")
    press("^", "_07")
    sees("a key", seen, lambda text: text[:6] == "fb0000")
    press("_-07")
    if turn == 2:
        # Going back. A picture of later needs more time than there is here: it is only asked for.
        time.sleep(3)
        press("[e3+4b", "@1", "]4b+e3")
        assert wait("back: "), "it doesn't go back"

        def option(name, place, value):
            """By its place in the list; whether that is the value meant is asked for."""
            ask(f"option|{name}|{place}", 'Ok("done")')
            sees(name, "options|", lambda text: f"{name} {value}" in text.split(" | "))

        option("run-ahead", 2, "1")
        option("run-ahead", 1, "off")
        for name, place, value, size in (("mode", 2, "288p50", b"720 288"), ("mode", 0, "576i50", b"720 576"), ("top", 1, "left", b"720 576"), ("foil", 2, "green", b"720 576")):
            option(name, place, value)
            begun = wait.log().count("it has begun ")
            ask("reset|", 'Ok("done")')
            assert wait("it has begun ", begun + 1, 60), f"no start with {name} {value}"
            end = time.monotonic() + 30
            while True:
                screenshot(qmp_path, "qemu-vectrex")
                _, is_size, _, data = (ROOT / "target/qemu-vectrex.ppm").read_bytes().split(b"\n", 3)
                red, green = (max(data[i::3]) for i in (0, 1))
                # The picture from before the reset is white.
                if is_size == size and green > 0xC0 and (name != "foil" or 2 * red < green):
                    break
                assert time.monotonic() < end, f"{name} {value}: {is_size}, red {red}, green {green}"
                time.sleep(0.2)


def test_vectrex():
    make_card(VECTREX_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (games := pathlib.Path(tmp, "games/vectrex")).mkdir(parents=True)
        (roms := pathlib.Path(tmp, "roms/vectrex")).mkdir(parents=True)
        shutil.copy(ROOT / "crates/vectrex/programs/probe.bin", games / "Probe.vec")
        shutil.copy(ROOT / "crates/vectrex/programs/probe.bin", games / "Plain.bin")
        shutil.copy(ROOT / "crates/vectrex/programs/probe.bin", games.parent / "Plain.bin")
        shutil.copytree(ROOT / f"boot/card{HOMEBREW}", games / "Homebrew")
        shutil.copy(ROOT / "crates/vectrex/programs/film.bin", games / "Film.vec")
        # Each piece: one line, its number, where that begins and where it goes.
        pieces = (bytes([1, i & 255, i >> 8, i % 100, 0xE0, 0, 0x40]).ljust(1536, b"\0") for i in range(600))
        (games / "vec.bin").write_bytes(b"".join(pieces))
        shutil.copy(ROOT / "crates/vectrex/programs/rom.bin", roms / "vectrex.rom")
        for turn in range(4):
            bring = [[games.parent], None, [roms.parent], []][turn]
            if bring is None:
                bring_app(VECTREX_CARD, "vectrex")
            elif bring:
                subprocess.run(["mcopy", "-s", "-i", f"{VECTREX_CARD}@@1048576", *bring, "::"], check=True)
            log = run(f"vectrex {turn}", "systems", "ready", functools.partial(vectrex, turn), ("-drive", f"if=sd,format=raw,file={VECTREX_CARD}"))
            assert "PANIC" not in log and "EXCEPTION" not in log
            assert (", goes on\n" in log) == (turn == 3), "it began anew"
            check_card(VECTREX_CARD)


A2600_CARD = ROOT / "target/test-a2600-card.img"


def a2600(turn, qmp_path, wait, port):
    """A console without a ROM of its own: cartridges, joystick, switches and paddles, a signal with its own lines, and a state from which it goes on."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    _, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    probe, paddles = "/games/a2600/Probe.a26", "/games/a2600/Paddles (Europe).bin"
    # The console's memory: what the program has read from the joysticks, the switches and the button, or how far both paddles are.
    shown, turned = "peek|/a2600/memory|132", "peek|/a2600/memory|128"

    def sees(what, line, good, timeout=60):
        end = time.monotonic() + timeout
        # While it starts anew there is none to ask: such an answer is none.
        told = lambda: re.findall(re.escape(f"WORLD {line} = ") + r'Ok\("(.*?)\\?"\)', wait.log())
        while True:
            before = len(told())
            ask(line, "")
            answers = told()
            if len(answers) > before and good(answers[-1]):
                return answers[-1]
            assert time.monotonic() < end, f"{what}: {answers[-1:]}"
            time.sleep(0.3)

    bits = lambda text: [int(text[i:i + 2], 16) for i in (0, 2, 4)]
    if turn == 0:
        ask(f"start|{probe}", 'Err(Other("a2600.app is missing: update Flyback again, or copy it into /apps"))')
        ask("list|/games/a2600", "")
        listed = wait.log().rsplit("WORLD list|/games/a2600 = ", 1)[1].split("\n")[0]
        assert "Paddles (Europe).bin:Game:" in listed and "Probe.a26:Game:" in listed, listed
        # Anything has this ending: only in its folder it is a game.
        ask("entry|/games/Plain.bin", 'Ok("Entry { name: \\"Plain.bin\\", kind: File')
        return
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    if turn == 1:
        ask("start|/games/a2600/Nothing.a26", 'Err(Other("this is no cartridge of an Atari 2600: it is too small"))')
        ask("start|/games/a2600/Cassette.bin", 'Err(Other("games from cassette (Supercharger) aren\'t supported"))')
        ask(f"start|{paddles}", 'Ok("done")')
        assert wait("mode 320x288p at 49."), "not its own signal with 288 lines"
        first = int(sees("the paddles", turned, lambda text: 20 < int(text[:2], 16) < 220)[:2], 16)
        press("~60,0,0")
        sees("the first paddle, turned to the right", turned, lambda text: int(text[:2], 16) < first - 10)
        sees("the second one", turned, lambda text: abs(int(text[2:4], 16) - first) < 5)
    ask(f"start|{probe}", 'Ok("done")')
    assert wait("mode 320x240p at 59."), "not its own signal with 240 lines"
    sees("nothing held", shown, lambda text: bits(text)[0] == 0xFF and bits(text)[1] & 0xCB == 0x0B and bits(text)[2] & 0x80)
    end = time.monotonic() + 30
    while True:
        screenshot(qmp_path, "qemu-a2600")
        _, size, _, data = (ROOT / "target/qemu-a2600.ppm").read_bytes().split(b"\n", 3)
        blue = sum(p[2] > 0x80 and p[2] > p[0] + 0x20 for p in (dot(data, i) for i in range(0, len(data) // 3, 7))) * 21 / len(data)
        if blue > 0.4:
            break
        assert time.monotonic() < end, f"{size}, {blue} of it blue"
        time.sleep(0.2)
    press("^right")
    sees("the joystick", shown, lambda text: bits(text)[0] == 0x7F)
    press("^a")
    sees("its button", shown, lambda text: bits(text)[0] == 0xFF and not bits(text)[2] & 0x80)
    press("^", "^2:up")
    sees("the second one", shown, lambda text: bits(text)[0] == 0xFE)
    press("^2:", "_3b")
    sees("Reset", shown, lambda text: bits(text)[1] & 0xCB == 0x0A)
    press("_-3b", "_2b")
    sees("Select", shown, lambda text: bits(text)[1] & 0xCB == 0x09)
    press("_-2b")
    # A switch stays where it was put, and is a setting. From the other side as well.
    press("_3d", "@0.5", "_-3d")
    sees("black and white", shown, lambda text: bits(text)[1] & 0x08 == 0)
    sees("its setting", "options|", lambda text: "picture black and white" in text.split(" | "))
    # By hand as with every system: from the next reset on.
    ask("option|picture|0", 'Ok("done")')
    ask("option|left-player|1", 'Ok("done")')
    ask("reset|", 'Ok("done")')
    sees("colour", shown, lambda text: bits(text)[1] & 0x08)
    sees("the left player's difficulty", shown, lambda text: bits(text)[1] & 0xC0 == 0x40)
    ask("option|left-player|0", 'Ok("done")')
    quiet(asker(wait, port)[0])


def test_a2600():
    make_card(A2600_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (games := pathlib.Path(tmp, "games/a2600")).mkdir(parents=True)
        programs = ROOT / "crates/a2600/programs"
        shutil.copy(programs / "probe.bin", games / "Probe.a26")
        shutil.copy(programs / "paddles.bin", games / "Paddles (Europe).bin")
        shutil.copy(programs / "probe.bin", games.parent / "Plain.bin")
        (games / "Nothing.a26").write_bytes(b"nothing")
        (games / "Cassette.bin").write_bytes(bytes(8448))
        for turn in range(3):
            if turn == 0:
                subprocess.run(["mcopy", "-s", "-i", f"{A2600_CARD}@@1048576", games.parent, "::"], check=True)
            elif turn == 1:
                bring_app(A2600_CARD, "a2600")
            log = run(f"a2600 {turn}", "systems", "ready", functools.partial(a2600, turn), ("-drive", f"if=sd,format=raw,file={A2600_CARD}"))
            assert "PANIC" not in log and "EXCEPTION" not in log
            assert (", goes on\n" in log) == (turn == 2), "it began anew"
            check_card(A2600_CARD)


SPECTRUM_CARD = ROOT / "target/test-spectrum-card.img"


def spectrum(turn, qmp_path, wait, port):
    """A machine that loads from tapes: by itself, at once and as slowly as it was, its two models, its keys and joysticks, and a state from which it goes on."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    _, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    tape, fast, snapshot = "/games/spectrum/Probe.tap", "/games/spectrum/Fast (128K).tzx", "/games/spectrum/Probe.sna"
    # What the program has read: eight half rows of keys and the joystick.
    shown = f"peek|/spectrum/memory|{0x9000}"

    def sees(what, line, good, timeout=60):
        end = time.monotonic() + timeout
        # While it starts anew there is none to ask: such an answer is none.
        told = lambda: re.findall(re.escape(f"WORLD {line} = ") + r'Ok\("(.*?)\\?"\)', wait.log())
        while True:
            before = len(told())
            ask(line, "")
            answers = told()
            if len(answers) > before and good(answers[-1]):
                return answers[-1]
            assert time.monotonic() < end, f"{what}: {answers[-1:]}"
            time.sleep(0.3)

    # `stick` None: no Kempston is there, and the port says whatever is on the bus.
    has = lambda stick=0, **rows: lambda text: text[:16] == "".join(f"{rows.get(f'r{i}', 0x1F):02x}" for i in range(8)) and stick in (None, int(text[16:18], 16))
    if turn == 0:
        ask(f"start|{tape}", 'Err(Other("spectrum.app is missing: update Flyback again, or copy it into /apps"))')
        return
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    if turn == 1:
        ask(f"start|{tape}", 'Err(Other("the 48K ROM isn\'t included with Flyback: copy it to /roms/spectrum/48.rom (16384 bytes)"))')
        return
    if turn == 2:
        ask("start|/games/spectrum/Nothing.tap", 'Err(Other("this is no tape of a ZX Spectrum"))')
        ask(f"start|{fast}", 'Err(Other("this needs a 128K, and the 128K ROM isn\'t included with Flyback: copy it to /roms/spectrum/128.rom (32768 bytes)"))')
        ask(f"start|{snapshot}", 'Ok("done")')
        sees("a snapshot", shown, has())
        # Without a file: BASIC, or what is in place of it here. Nothing is typed there.
        ask("start|/apps/spectrum", 'Ok("done")')
        sees("the ROM alone", f"peek|/spectrum/memory|{0x9000}", lambda text: text[:16] != "1f" * 8)
        ask(f"start|{tape}", 'Ok("done")')
        sees("the program from the tape", shown, has())
        # Once more, in its own time, with the stripes.
        ask("option|loading|1", 'Ok("done")')
        begun = wait.log().count("it has begun ")
        ask("reset|", 'Ok("done")')
        assert wait("it has begun ", begun + 1, 60), "no start with the slow way"
        end, stripes = time.monotonic() + 120, set()
        while len(stripes) < 2:
            screenshot(qmp_path, "qemu-spectrum")
            _, size, _, data = (ROOT / "target/qemu-spectrum.ppm").read_bytes().split(b"\n", 3)
            width = int(size.split()[0])
            stripes |= {c for c in (tuple(data[3 * (y * width + 20):][:3]) for y in range(60, 280, 3)) if c[2] > 0xA0 and c[0] < 0x40 or c[0] > 0xA0 and c[2] < 0x40}
            assert time.monotonic() < end, f"no stripes: {stripes}"
        sees("the program after the slow way", shown, has(), 240)
        ask("option|loading|0", 'Ok("done")')
    else:
        ask(f"start|{fast}", 'Ok("done")')
        sees("the program behind a loader of its own", shown, has())
    press("_04")
    sees("a key", shown, has(r1=0x1E))
    # Quotes, on a German keyboard: Symbol Shift and P.
    press("_-04", "_e1", "_1f")
    sees("a sign", shown, has(r5=0x1E, r7=0x1D))
    press("_-1f", "_-e1", "^right")
    sees("the joystick", shown, has(stick=1))
    press("^a")
    sees("its button", shown, has(stick=16))
    press("^", "^2:up")
    sees("the second one", shown, has(r4=0x1D))
    press("^2:")
    ask("option|joystick|3", 'Ok("done")')
    ask("reset|", 'Ok("done")')
    sees("after a reset", shown, has(None))
    press("^left")
    sees("the keys of the cursor", shown, has(None, r3=0x0F))
    press("^")
    ask("option|joystick|0", 'Ok("done")')
    ask("reset|", 'Ok("done")')
    sees("as it was", shown, has())
    quiet(asker(wait, port)[0])


def test_spectrum():
    """With a ROM of our own: the real one isn't here."""
    programs = ROOT / "crates/spectrum/programs"
    probe, rom = (programs / "probe.bin").read_bytes(), (programs / "rom.bin").read_bytes().ljust(0x4000, b"\xff")
    block = lambda data: data + bytes([functools.reduce(lambda a, b: a ^ b, data)])
    header = lambda fast: block(b"\0\x03PROGRAM   " + struct.pack("<HHH", len(probe), 0x8000, fast))
    sized = lambda data: struct.pack("<H", len(data)) + data
    program = block(b"\xff" + probe)
    ram = bytearray(0xC000)
    ram[0x4000:0x4000 + len(probe)], ram[0x4FF0:0x4FF2] = probe, b"\0\x80"
    make_card(SPECTRUM_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (games := pathlib.Path(tmp, "games/spectrum")).mkdir(parents=True)
        (games / "Probe.tap").write_bytes(sized(header(0)) + sized(program))
        turbo = b"\x11" + struct.pack("<6HBH", 1500, 300, 300, 500, 1000, 2000, 8, 1000) + len(program).to_bytes(3, "little") + program
        (games / "Fast (128K).tzx").write_bytes(b"ZXTape!\x1a\x01\x14\x10" + struct.pack("<H", 1000) + sized(header(30)) + turbo)
        (games / "Probe.sna").write_bytes(bytes(23) + b"\xf0\x8f\x01\x02" + ram)
        (games / "Nothing.tap").write_bytes(b"nothing")
        for turn in range(4):
            if turn == 0:
                subprocess.run(["mcopy", "-s", "-i", f"{SPECTRUM_CARD}@@1048576", games.parent, "::"], check=True)
            elif turn == 1:
                bring_app(SPECTRUM_CARD, "spectrum")
            else:
                shutil.rmtree(pathlib.Path(tmp, "roms"), ignore_errors=True)
                (roms := pathlib.Path(tmp, "roms/spectrum")).mkdir(parents=True)
                (roms / ("48.rom" if turn == 2 else "128.rom")).write_bytes(rom * (turn - 1))
                subprocess.run(["mcopy", "-D", "o", "-s", "-i", f"{SPECTRUM_CARD}@@1048576", roms.parent, "::"], check=True)
            log = run(f"spectrum {turn}", "systems", "ready", functools.partial(spectrum, turn), ("-drive", f"if=sd,format=raw,file={SPECTRUM_CARD}"))
            assert "PANIC" not in log and "EXCEPTION" not in log
            check_card(SPECTRUM_CARD)


MD_CARD = ROOT / "target/test-md-card.img"


def md(turn, qmp_path, wait, port):
    """A console with a battery in its cartridge, two controllers, keys, both regions, and a picture of two fields."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    _, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    probe, laced = "/games/md/Probe.md", "/games/md/Laced.bin"
    # What the program has read, from ff0004h on: both controllers, and how often it was started, which its battery keeps.
    shown = f"peek|/md/memory|{0xFF0004}"

    def sees(what, good, timeout=60):
        end = time.monotonic() + timeout
        told = lambda: re.findall(re.escape(f"WORLD {shown} = ") + r'Ok\("(.*?)\\?"\)', wait.log())
        while True:
            before = len(told())
            ask(shown, "")
            answers = told()
            if len(answers) > before and good(answers[-1]):
                return answers[-1]
            assert time.monotonic() < end, f"{what}: {answers[-1:]}"
            time.sleep(0.3)

    has = lambda first=0, second=0, start=0: lambda text: text[:8] == f"{first:04x}{second:04x}" and text[10:12] == f"{start:02x}"
    if turn == 0:
        ask(f"start|{probe}", 'Err(Other("md.app is missing: update Flyback again, or copy it into /apps"))')
        return
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    if turn == 2:
        ask(f"start|{probe}", 'Ok("done")')
        sees("the battery after a day", has(start=1))
        ask("reset|", 'Ok("done")')
        sees("and once more", has(start=2))
        quiet(asker(wait, port)[0])
        return
    ask("start|/games/md/Nothing.gen", 'Err(Other("too short for a cartridge"))')
    ask(f"start|{probe}", 'Ok("done")')
    sees("the probe", has())
    # The memory looks like this before the program has begun, too: only its picture tells.
    end = time.monotonic() + 60
    while True:
        screenshot(qmp_path, "qemu-md")
        _, size, _, data = (ROOT / "target/qemu-md.ppm").read_bytes().split(b"\n", 3)
        colours = {bytes(data[i:i + 3]) for i in range(0, len(data) - 2, 3)}
        # Dither makes up to three steps of difference.
        if {(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255)} <= {tuple(0 if v < 4 else 255 if v > 251 else v for v in c) for c in colours}:
            break
        assert time.monotonic() < end, f"{size}: {len(colours)} colours"
        time.sleep(0.3)
    press("^a")
    sees("the lowest button is B", has(0x10))
    press("^right")
    sees("the cross", has(8))
    press("^", "^2:up")
    sees("the second one", has(0, 1))
    press("^2:", "_1d")
    sees("a key", has(0x40))
    press("_-1d")
    sees("nothing held", has())
    ask("reset|", 'Ok("done")')
    sees("the battery after a reset", has(start=1))
    ask(f"start|{laced}", 'Ok("done")')
    sees("two fields", has())
    ask(f"start|{probe}", 'Ok("done")')
    sees("back in the first one", has(start=1))
    quiet(asker(wait, port)[0])


def test_md():
    """With cartridges of our own, which crates/emu-check writes."""
    make_card(MD_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (games := pathlib.Path(tmp, "games/md")).mkdir(parents=True)
        subprocess.run([ROOT / "target/release/examples/programs", games], check=True)
        (games / "probe.md").rename(games / "Probe.md")
        (games / "laced.md").rename(games / "Laced.bin")
        (games / "Nothing.gen").write_bytes(b"nothing")
        for turn in range(3):
            if turn == 0:
                subprocess.run(["mcopy", "-s", "-i", f"{MD_CARD}@@1048576", games.parent, "::"], check=True)
            elif turn == 1:
                bring_app(MD_CARD, "md")
            log = run(f"md {turn}", "systems", "ready", functools.partial(md, turn), ("-drive", f"if=sd,format=raw,file={MD_CARD}"))
            assert "PANIC" not in log and "EXCEPTION" not in log
            check_card(MD_CARD)


ZIPS_CARD = ROOT / "target/test-zips-card.img"
HARD_ZIPPED = 3 << 20


def zips(again, qmp_path, wait, port):
    """Games in .zips: by themselves, by a name in them, from the list, their disks, and what is said of those that don't work. Their states are those of
    the file itself, and `again`, after the power was gone, the other way round."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)

    def until_said(line, want):
        end = time.monotonic() + 30
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    def in_front(title):
        """The number counts starts and resets, so only the name says who it is."""
        end = time.monotonic() + 30
        while True:
            ask("opened|", "Ok(")
            now = wait.log().rsplit("WORLD opened| = ", 1)[1].split("\n")[0]
            if re.match(rf'Ok\("\d+ /open/{title} front', now):
                return
            assert time.monotonic() < end, f"{title} isn't in front: {now}"
            time.sleep(0.2)

    starts = "read|/nes/memory|24576"
    if again:
        ask("last|", 'Ok("(\\"Strange\\", \\"/games/c64/Strange.zip/NES/Probe (Europe).nes\\")")')
        ask("start|/games/nes/Plain.nes", 'Ok("done")')
        # Its state and what it had with its battery come from the same game in the .zip.
        ask("list|/nes/states", 'Ok("last, ')
        until_said(starts, 'Ok("64 \\"\\\\u{2}')
        ask("last|", 'Ok("(\\"Plain\\", \\"/games/nes/Plain.nes\\")")')
        ask("end|", 'Ok("done")')
        quiet(answered)
        # A hard disk has to come out of it. Behind a game the first key leads to the shell at once, without the self test.
        keys.press("127.0.0.1", "=2c", port=port)
        time.sleep(1)
        keys.press("127.0.0.1", *typed("unzip /games/c64/Hard.zip -d /new/pc"), "=28", port=port)
        until_said("entry|/new/pc/work.hdf", f'Ok("Entry {{ name: \\"work.hdf\\", kind: Game, size: {HARD_ZIPPED}')
        quiet(answered)
        return
    ask("list|/games/nes", 'Ok("Mine.zip:Game:')
    # Other things on the card change while it is read.
    ask("restless|on", "Ok(")
    ask("start|/games/nes/Mine.zip", 'Ok("done")')
    ask("restless|", "Ok(")
    until_said(starts, 'Ok("64 \\"\\\\u{1}')
    ask("reset|", 'Ok("done")')
    until_said(starts, 'Ok("64 \\"\\\\u{2}')
    ask("last|", 'Ok("(\\"Mine\\", \\"/games/nes/Mine.zip/Probe.nes\\")")')
    # The same one again, by its name.
    ask("start|/games/nes/Mine.zip/probe.nes", 'Ok("done")')
    in_front("Mine")
    assert "Mine goes on" in wait.log(), "the same game was started a second time"

    # Several in one.
    ask("list|/games/c64/Two.zip", 'Ok("dir:Folder:0 | Probe.prg:Game:')
    ask("list|/games/c64/two.zip/DIR", 'Ok("Disk.d64:Game:174848")')
    ask("entry|/games/c64/Two.zip/dir/disk.D64", 'Ok("Entry { name: \\"Disk.d64\\", kind: Game, size: 174848')
    ask("entry|/games/c64/Two.zip/nothing.prg", "Err(NotFound)")
    ask("start|/games/c64/Two.zip/nothing.prg", "Err(NotFound)")
    ask("start|/games/c64/Two.zip", 'Err(Other("several games are in it: Probe.prg and dir/Disk.d64. Take one: run Two.zip/NAME"))')
    ask("start|/games/c64/Two.zip/dir/Disk.d64", 'Ok("done")')
    ask("start|/games/c64/Two.zip/Probe.prg", 'Ok("done")')
    in_front("Probe")
    # A folder may have such a name, too.
    ask("start|/games/c64/folder.zip/Probe.prg", 'Ok("done")')
    ask("last|", 'Ok("(\\"Probe\\", \\"/games/c64/folder.zip/Probe.prg\\")")')

    # Disks of one game, in one and each in its own.
    for name, first in (("Disks.zip", 0), ("Disks.zip/D (Disk 2).d64", 1), ("Set (Disk 2).zip", 1)):
        ask(f"start|/games/c64/{name}", 'Ok("done")')
        until_said("disks|", f'Ok("Some(Disks {{ count: 2, drives: [Some({first})')

    for name, why in (("Locked.zip", "it is locked with a password"), ("Text.zip", "it isn't a .zip, or the end of it is missing"), ("Broken.zip", "the .zip is damaged: the sum of the file in it is wrong"),
                      ("Hard.zip", "work.hdf is a hard disk, which is written while it is used. First: unzip \\\"Hard.zip\\\""), ("Bomb.zip", "a.d64 would have 20480 KB, more than any game for the Commodore 64"),
                      ("Out.zip", "a file in the .zip has a name that leads out of its folder, or none that a file can have")):
        ask(f"start|/games/c64/{name}", f'Err(Other("{why}"))')

    # From the list, where it is a game for the C64 until somebody looks into it.
    keys.press("127.0.0.1", "@0.5", "m0", "@0.5", "S", "S", "o", port=port)
    in_front("Strange")
    until_said(starts, 'Ok("64 \\"\\\\u{1}')
    until_said("last|", 'Ok("(\\"Strange\\"')
    quiet(answered)


def test_zips():
    fill_states(ZIPS_CARD)
    ours = ROOT / "crates/emu-check"
    probe, prg = (ours / "nes/probe.nes").read_bytes(), (ours / "c64/probe.prg").read_bytes()
    disks = [bytes([n]) * 174848 for n in range(2)]
    hard = random.Random(4).randbytes(HARD_ZIPPED // 2) + bytes(HARD_ZIPPED // 2)
    europe = probe[:0x3F10] + b"\0" + probe[0x3F11:]
    all = {
        "nes/Mine.zip": {"Read me.txt": b"hello", "Probe.nes": probe}, "c64/Two.zip": {"Probe.prg": prg, "dir/Disk.d64": disks[0]}, "c64/Strange.zip": {"NES/Probe (Europe).nes": europe},
        "c64/Disks.zip": {"D (Disk 2).d64": disks[1], "D (Disk 1).d64": disks[0]}, "c64/Set (Disk 1).zip": {"a.d64": disks[0]}, "c64/Set (Disk 2).zip": {"b.d64": disks[1]},
        "c64/Locked.zip": {"a.prg": prg}, "c64/Broken.zip": {"a.prg": prg}, "c64/Hard.zip": {"work.hdf": hard}, "c64/Bomb.zip": {"a.d64": bytes(20 << 20)}, "c64/Out.zip": {"../a.prg": prg},
    }
    with tempfile.TemporaryDirectory() as tmp:
        games = pathlib.Path(tmp, "games")
        for name, files in all.items():
            (path := games / name).parent.mkdir(parents=True, exist_ok=True)
            with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
                for inside, data in files.items():
                    z.writestr(inside, data)
        for name, sign, at, value in (("Locked", b"PK\1\2", 8, 1), ("Broken", b"PK\1\2", 16, 0)):
            data = bytearray((path := games / f"c64/{name}.zip").read_bytes())
            data[data.index(sign) + at] ^= value or 0xFF
            path.write_bytes(data)
        (games / "c64/Text.zip").write_bytes(b"This is only a text.")
        (games / "nes/Plain.nes").write_bytes(probe)
        (games / "c64/folder.zip").mkdir()
        (games / "c64/folder.zip/Probe.prg").write_bytes(prg + b"\0")
        subprocess.run(["mcopy", "-D", "o", "-s", "-i", f"{ZIPS_CARD}@@1048576", games, "::"], check=True)
    for again in (False, True):
        log = run("zips again" if again else "zips", "systems", "ready", functools.partial(zips, again), ("-drive", f"if=sd,format=raw,file={ZIPS_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log
        check_card(ZIPS_CARD)
    out = subprocess.run(["mtype", "-i", f"{ZIPS_CARD}@@1048576", "::new/pc/work.hdf"], check=True, stdout=subprocess.PIPE).stdout
    assert out == hard, "what came out of the .zip isn't what was packed"


RINGLET_CARD = ROOT / "target/test-ringlet-card.img"


def ringlet(again, qmp_path, wait, port):
    """An app that loads no file: starts by its name, plays, is left by Escape, and its table outlives a reset and the power. `again`: after that."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)

    def until_said(line, want):
        end = time.monotonic() + 30
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    ask("start|/apps/ringlet", 'Ok("done")')
    until_said("read|/ringlet/memory|0", 'Ok("64 ')
    if again:
        until_said("read|/ringlet/memory|0", 'Ok("64 \\"\\\\u{7}')
        return
    # Enter starts a game: the border begins to burn.
    press("=28")
    until_said("read|/ringlet/game/level", 'Ok("1 \\"1')
    ask("write|/ringlet/game/pilot|0|1", 'Ok("done")')
    quiet(answered)
    screenshot(qmp_path, "qemu-ringlet")
    # The first number of the table, as somebody would earn it.
    ask("freeze|", 'Ok("done")')
    ask("write|/ringlet/memory|0|\u0007", 'Ok("done")')
    ask("go on|", 'Ok("done")')
    # Out of the game, and out of the title.
    press("=29", "@0.5", "=29")
    until_said("guest|", 'Ok("None')
    quiet(answered)
    # It is no imitated machine: Ctrl+Alt+Del is Flyback's own there.
    ask("start|/apps/ringlet", 'Ok("done")')
    until_said("read|/ringlet/memory|0", 'Ok("64 ')
    press("=4c+e0+e2")
    assert wait("restart by Ctrl+Alt+Del") and wait("card: all written") and wait("flyback 0", 2, timeout=20), "no restart"


def test_ringlet():
    fill_states(RINGLET_CARD)
    extra = ("-drive", f"if=sd,format=raw,file={RINGLET_CARD}")
    for again in (False, True):
        log = run("ringlet again" if again else "ringlet", "systems", "ready", functools.partial(ringlet, again), extra)
        assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
        check_card(RINGLET_CARD)


BUTTONS_CARD = ROOT / "target/test-buttons-card.img"
JOYSTICKS_CARD = ROOT / "target/test-joysticks-card.img"
# What somebody has written there before, some of it by a Flyback that knew more.
OLD_SETTINGS = "tone high\nfuture-thing 7\nbutton-b dance\n"


def buttons(again, qmp_path, wait, port):
    """What the buttons of a controller do is chosen with the controller, with a keyboard for any key, for one game and for all of a system. Without
    the display's hardware the pages over a game aren't to be seen: what the game gets says that they work."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"

    def reads(name, value):
        """What the game sees at some time: with autofire it isn't there in each picture."""
        end = time.monotonic() + 30
        while not answered(f"read|/probe/video/{name}", f'Ok("{len(str(value))} \\"{value}\\"', timeout=1):
            assert time.monotonic() < end, f"{name} isn't {value}"

    def holds(what, **seen):
        press(f"^{what}", "@0.3")
        for name, value in seen.items():
            reads(name, value)
        press("^", "@0.2")

    def page():
        """From the game to the page for the controller, whose mark is on A."""
        press("m", "@0.4", "C", "@0.2", "o", "@0.6")

    ask("start|/games/probe/One.prb", 'Ok("done")')
    assert wait("game in ", timeout=30)
    time.sleep(1)
    if again:
        # The game's own, that of the system, and with its autofire.
        holds("x", key=0x2C)
        holds("y", key=0x0A)
        holds("rb", mouse=1)
        holds("a", pad=16)
        reads("pad", 0)
        ask("start|/games/probe/Two.prb", 'Ok("done")')
        time.sleep(1)
        holds("rb", mouse=1)
        holds("x", key=0)
        return
    holds("a", pad=16)
    holds("x", pad=0, key=0)
    # By pressing it: X, whose mark is on nothing; the space bar is at the bottom of the column beside it. OK and Back are the controller's.
    page()
    press("^x", "^", "@0.3", "^left", "^", *["^down", "^"] * 6, "@0.2")
    press("^a", "^", "@0.4", "m", "@0.5")
    holds("x", key=0x2C)
    # Any key: the one after nothing, and G of the keyboard, which the menu doesn't get.
    page()
    press("^y", "^", "@0.3", "d", "@0.2", "o", "@0.5", "=0a", "@0.4")
    press("m", "@0.5")
    holds("y", key=0x0A)
    # For all games: four down is the line for that, and the button by pressing it. Nothing is at the top of the column after the mouse.
    page()
    press("dddd", "@0.2", "r", "@0.3", "^rb", "^", "@0.3", "u", "@0.2", "o", "@0.4", "m", "@0.5")
    holds("rb", mouse=1)
    # Autofire while one plays, and what of it the game sees: Select is a button of its own.
    press("^select", "@0.1", "^select+a", "@0.1", "^select+a", "^", "@0.3")
    press("^a", "@0.3")
    for value in (16, 0, 16, 0):
        reads("pad", value)
    press("^", "@0.3")
    holds("select", pad=2048)
    ask("options|", 'Ok("tone high')
    ask("start|/games/probe/Two.prb", 'Ok("done")')
    time.sleep(1)
    holds("rb", mouse=1)
    holds("y", key=0)
    ask("quiet|", 'Ok("yes")')
    time.sleep(3)
    ask("quiet|", 'Ok("yes")')


def joysticks(qmp_path, wait, port):
    """The arrows, the keypad and right Ctrl of a keyboard are a joystick for the C64 and the Amiga, and keys for the PC, which has none."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    _, ask = asker(wait, port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"

    def sees(what, line, good, timeout=30):
        """The newest answer to this question."""
        end = time.monotonic() + timeout
        while True:
            before = wait.log().count(f"WORLD {line} = ")
            ask(line, "")
            answers = re.findall(re.escape(f"WORLD {line} = ") + r'Ok\("(.*?)\\?"\)', wait.log())
            if len(answers) > before and good(answers[-1]):
                return
            assert time.monotonic() < end, f"{what}: {answers[-1:]}"
            time.sleep(0.3)

    ways = {"up": ("52", "60"), "down": ("51", "5a"), "left": ("50", "5c"), "right": ("4f", "5e"), "fire": ("e4", "62")}

    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    # It shows port 2, whose lines are low, and the columns of its keyboard.
    port_2 = lambda n: (lambda text: int(text[:2], 16) & 31 == 31 ^ n and set(text[32:48]) == {"f"})
    sees("C64 at rest", "peek|/c64/memory|1536", port_2(0), 60)
    for bit, (way, usages) in enumerate(ways.items()):
        for usage in usages:
            press(f"_{usage}")
            sees(f"C64 {way} {usage}", "peek|/c64/memory|1536", port_2(1 << bit))
            press(f"_-{usage}")
    sees("C64 let go", "peek|/c64/memory|1536", port_2(0))
    # Two controllers: the first one in port 2, where most games want it, until the ports are swapped.
    both = lambda one, two: lambda text: (int(text[2:4], 16) & 31, int(text[:2], 16) & 31) == (31 ^ one, 31 ^ two)
    # What is held over the menu or a reset counts once it was let go.
    hold = lambda: press("^", "^2:", "@0.3", "^up", "^2:left+a")
    hold()
    sees("two controllers", "peek|/c64/memory|1536", both(4 | 16, 1))
    swap = lambda: press("m", "@0.4", "J", "@0.2", "o", "@0.3", "m", "@0.5")
    swap()
    hold()
    sees("the ports swapped", "peek|/c64/memory|1536", both(1, 4 | 16))
    # It stays so in this game, whatever happens to it.
    begun = wait.log().count("it has begun ")
    press("m5", "@0.3", "2")
    assert wait("it has begun ", begun + 1, timeout=30), "no reset"
    hold()
    sees("swapped after a reset", "peek|/c64/memory|1536", both(1, 4 | 16))
    # By Ctrl+Alt+Del, too: once, however long it is held and Del is pressed, and only this machine. It can be undone.
    ask("write|/c64/memory|49152|here", 'Ok("done")')
    begun = wait.log().count("it has begun ")
    press("[e0+e2+4c", "@0.3", "]4c", "[4c", "@1", "]4c", "[4c")
    assert wait(": reset by Ctrl+Alt+Del") and wait("it has begun ", begun + 1, timeout=30), "no reset by Ctrl+Alt+Del"
    sees("another memory", "peek|/c64/memory|49152", lambda text: text[:8] != b"here".hex(), 60)
    press("]4c+e2+e0", "@1")
    assert wait.log().count("it has begun ") == begun + 1 and "restart by" not in wait.log(), "more than one reset"
    press("m3", "@0.3", "9")
    sees("the reset undone", "peek|/c64/memory|49152", lambda text: text[:8] == b"here".hex(), 60)
    press("m2", "@0.3", "o")
    assert wait("S1: ") and wait("KB written"), "not saved"
    press("m3", "@0.3", "o", "@1")
    hold()
    sees("swapped after a state", "peek|/c64/memory|1536", both(1, 4 | 16))
    swap()
    hold()
    sees("and back", "peek|/c64/memory|1536", both(4 | 16, 1))
    swap()
    hold()
    sees("swapped again", "peek|/c64/memory|1536", both(1, 4 | 16))
    # The same one started anew is a new game, and so is any other.
    ask("end|", 'Ok("done")')
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    sees("begun", "peek|/c64/memory|1536", both(0, 0), 60)
    hold()
    sees("as usual", "peek|/c64/memory|1536", both(4 | 16, 1), 60)
    swap()
    hold()
    sees("swapped before the next one", "peek|/c64/memory|1536", both(1, 4 | 16))
    press("^", "^2:", "@0.3")
    sees("both let go", "peek|/c64/memory|1536", both(0, 0))

    ask("start|/games/amiga/plain.adf", 'Ok("done")')
    # Its program writes what it sees of the mouse and the joystick into its picture.
    def port_1(x, y, at=4):
        def good(text):
            value = int(text[at:at + 4], 16)
            return (value >> 1 & 1, value >> 9 & 1, (value ^ value >> 1) & 1, (value >> 8 ^ value >> 9) & 1) == (x > 0, x < 0, y > 0, y < 0) and (value or not (x or y))
        return good
    line = f"peek|/amiga/memory|{0x30000 + 40 * 100}"
    sees("Amiga at rest", line, lambda text: int(text[16:20], 16) and port_1(0, 0)(text), 90)
    for way, at in (("up", (0, -1)), ("down", (0, 1)), ("left", (-1, 0)), ("right", (1, 0))):
        for usage in ways[way]:
            press(f"_{usage}")
            sees(f"Amiga {way} {usage}", line, port_1(*at))
            press(f"_-{usage}")
    for usage in ways["fire"]:
        press(f"_{usage}")
        sees(f"Amiga fire {usage}", line, lambda text: not int(text[8:12], 16) & 0x80)
        press(f"_-{usage}")
        sees("Amiga let go", line, lambda text: int(text[8:12], 16) & 0x80)
    # The second controller has the mouse's port from its first button on, until the mouse moves: then the numbers are the mouse's way.
    for way, at in (("up", (0, -1)), ("right", (1, 0))):
        press(f"^2:{way}")
        sees(f"the second controller {way}", line, lambda text: port_1(*at, 0)(text) and port_1(0, 0)(text))
    press("^2:", "@0.3", "~40,0")
    sees("the mouse again", line, lambda text: int(text[2:4], 16) >= 20)

    ask("start|/games/pc/Keys.img", 'Ok("done")')
    sees("PC started", f"peek|/pc/memory|{0x7C00}", lambda text: text.startswith("fbf4ebfd"), 90)
    codes = "4850 4b4d 4850 4b4d".replace(" ", "")
    for column in 0, 1:
        for way in "up", "down", "left", "right":
            press("_" + ways[way][column], "@0.2", "_-" + ways[way][column], "@0.2")
    # What its BIOS has got from the keyboard: letter and place of each.
    sees("the PC's keys", f"peek|/pc/memory|{0x41E}", lambda text: "".join(text[i:i + 2] for i in range(2, 32, 4)) == codes)
    press("_e4")
    sees("right Ctrl", f"peek|/pc/memory|{0x496}", lambda text: int(text[:2], 16) & 4)
    press("_-e4")
    sees("right Ctrl let go", f"peek|/pc/memory|{0x496}", lambda text: not int(text[:2], 16) & 4)
    # A controller plays with keys there: A is left Ctrl.
    press("^a")
    sees("A of a controller", f"peek|/pc/memory|{0x417}", lambda text: int(text[:2], 16) & 4)
    press("^", "^up", "@0.2", "^")
    sees("up of a controller", f"peek|/pc/memory|{0x41E}", lambda text: text[34:36] == "48")
    # Ctrl+Alt+Del is for its BIOS, which reads the first sector again.
    begun = wait.log().count("it has begun ")
    ask(f"write|/pc/memory|{0x7D00}|here", 'Ok("done")')
    press("[4c+e0+e2", "@1.5", "]4c+e2+e0")
    sees("started again by its BIOS", f"peek|/pc/memory|{0x7D00}", lambda text: text[:8] == "0" * 8, 60)
    sees("the program again", f"peek|/pc/memory|{0x7C00}", lambda text: text.startswith("fbf4ebfd"), 60)
    assert wait.log().count("it has begun ") == begun and "restart by" not in wait.log(), "not by its BIOS"
    # One that hangs with its interrupts off is reset from outside.
    ask("start|/games/pc/Hung.img", 'Ok("done")')
    sees("the hung one", f"peek|/pc/memory|{0x7C00}", lambda text: text.startswith("faebfe"), 90)
    begun = wait.log().count("it has begun ")
    ask(f"write|/pc/memory|{0x7D00}|here", 'Ok("done")')
    press("[4c+e0+e2", "@1", "]4c+e2+e0")
    assert wait("reset, as Ctrl+Alt+Del didn't start it again", timeout=60) and wait("it has begun ", begun + 1, timeout=30), "it stays hung"
    sees("the hung one anew", f"peek|/pc/memory|{0x7D00}", lambda text: text[:8] == "0" * 8, 60)
    assert "restart by" not in wait.log(), "all of Flyback"


def pads(qmp_path, wait, port):
    """The page with what the controllers send, from the shell, from the bar and over a game that stands still: nothing pressed on it is for the menu, and it can be left with
    the controller alone."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    _, ask = asker(wait, port)

    def says(what, pattern, timeout=10):
        """What the page knows, once it is that."""
        end = time.monotonic() + timeout
        while True:
            before = wait.log().count("pads: 0 ")
            press("^?")
            assert wait("pads: 0 ", before + 1), "no answer"
            time.sleep(0.1)
            line = [line for line in wait.log().splitlines() if "pads: 0 " in line][-1]
            if re.search(pattern, line):
                return
            assert time.monotonic() < end, f"{what}: {line}"

    def shows(name):
        """The width and height of what is orange as the buttons that are held, in parts of the screen."""
        screenshot(qmp_path, name)
        _, size, _, data = (ROOT / f"target/{name}.ppm").read_bytes().split(b"\n", 3)
        return sum(p[0] > 0xD0 and 0xA0 < p[1] < 0xB0 and p[2] < 0x30 for p in (dot(data, i) for i in range(len(data) // 3))) / (len(data) // 3)

    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    press("^")
    says("nobody looks", "not watched")
    press(*typed("pads"), "=28")
    says("the page", ", watched")
    # A and the menu's button would close every other page.
    press("^a", "^", "^a", "^", "^start", "^")
    says("presses", r"\[0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, .*holds 0x0, .*, watched")
    time.sleep(0.5)
    calm = shows("qemu-pads")
    press("^x+y+lb,16000,-3000,0,20000,200,0")
    says("a stick and a trigger", r"holds 0x5c0, counts as 0x8, ")
    time.sleep(0.5)
    assert shows("qemu-pads") > calm + 0.01, "nothing is lit"
    # Gone and back: what was counted stays.
    press("^-")
    says("pulled out", "gone, presses")
    press("^a", "^")
    says("back", r"there, presses \[0, 0, 0, 0, 3, .*came back 1, watched")
    # A short B is only a press, a long one ends it, and then A is for the shell again.
    press("^b", "@0.3", "^")
    says("a short B", r"\[0, 0, 0, 0, 3, 1, .*, watched")
    press("^b")
    says("a long B", "not watched")
    press("^")
    # From the bar, where it comes back to; at once with the keyboard.
    press("m", "@0.4", "C", "@0.2", "o")
    says("from the bar", ", watched")
    press("=29")
    says("Escape", "not watched")
    press("b", "@0.3")
    # A controller has the same menu at the left edge, also in the shell, and Guide closes it, too.
    def edge(name):
        """How many of the dots at the left edge, where the column has the signs of its menus, are of its ground."""
        screenshot(qmp_path, name)
        _, size, _, data = (ROOT / f"target/{name}.ppm").read_bytes().split(b"\n", 3)
        w, h = map(int, size.split())
        dots = [dot(data, y * w + x) for y in range(0, h, 8) for x in range(0, w // 9, 8)]
        return sum(max(p[0], p[1]) < 0x18 and 0x18 < p[2] < 0x30 for p in dots) / len(dots)

    assert edge("qemu-guide") < 0.1, "a column before anybody called it"
    press("^guide", "^", "@0.5")
    assert (seen := edge("qemu-guide")) > 0.6, f"no column: {seen}"
    press("C", "@0.2", "^a", "^")
    says("from the column", ", watched")
    press("=29", "@0.3", "^guide", "^", "@0.5")
    assert (seen := edge("qemu-guide")) < 0.1, f"the column is still there: {seen}"
    # Over a game: it stands, and goes on from there.
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    assert wait("it has begun ", timeout=30), "no game"
    press("m", "@0.4", ">", "@0.3", "C", "@0.2", "o")
    says("over a game", ", watched")
    press("^a", "^", "^guide")
    says("Guide held", "not watched")
    press("^", "b", "@0.3")
    ask("end", 'Ok("done")')
    # One by radio, with the description and the reports of a real one.
    press("^-", "=29", "@0.3")
    press(*typed("pads"), "=28", "@0.5")

    def air(kind, data=b""):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.sendto(b"LB-AIR" + kind + data, ("127.0.0.1", port))
        time.sleep(0.05)

    def opened(number, how, ids, name, description):
        air(b"o", struct.pack("<B2HBB", number, *ids, how, len(name)) + name + description)

    description = described("tests/makers.rs", "XBOX_BY_RADIO")
    report = lambda low=0, x=0x8000, y=0x8000: air(b"r", b"\0\1" + struct.pack("<4H2H4B", x, y, 0x8000, 0x8000, 0, 0, 0, low, 0, 0))
    name = b"Xbox Wireless Controller"
    connect = lambda: opened(0, 0, (0x45E, 0xB13), name, description)
    connect()
    report(1)
    report(0, 0xC000)
    says("by radio", r'"Xbox Wireless Controller" Bluetooth, there, presses \[0, 0, 0, 0, 1, .*counts as 0x8, .*, watched')
    air(b"c", b"\0")
    says("radio gone", '"Xbox Wireless Controller" Bluetooth, gone, ')
    connect()
    report(1)
    says("radio back", r"Bluetooth, there, presses \[0, 0, 0, 0, 2, .*came back 1, watched")
    report(3)
    says("B by radio", "not watched")
    # A keyboard beside it, with a list behind an id. Another one has a bit for each key, a mouse, and wasn't paired with a code.
    listed, bits = described("src/keys.rs", "WITH_A_LIST"), described("src/keys.rs", "WITH_BITS")
    air(b"b", f"c{'02' * 6} {'00' * 16} 004c0321 {listed.hex()} Keyboard".encode())
    opened(1, 2, (0x4C, 0x321), b"Keyboard", listed)
    opened(2, 0, (1, 2), b"Both", bits)
    assert wait("bluetooth: keyboard 004c:0321") and wait("bluetooth: mouse 0001:0002"), "the kind wasn't seen"

    def by_radio(number, words):
        for word in words:
            usage = int(word[1:3], 16)
            down = bytes([1, 0, 0, usage, 0, 0, 0, 0, 0]) if number == 1 else bytes([1, 0]) + (1 << usage).to_bytes(13, "little")
            air(b"r", bytes([number, 0]) + down)
            air(b"r", bytes([number, 0, 1]) + bytes(len(down) - 1))

    by_radio(2, [*typed("pads"), "=28"])
    time.sleep(1)
    says("typed without a code", "not watched")
    by_radio(1, [*typed("pads"), "=28"])
    says("typed", ", watched")
    # All at the same time. A was still held.
    report(0)
    report(1)
    air(b"r", b"\2\0\3" + struct.pack("<B2h", 0, 5, 5))
    says("the controller goes on", r"Bluetooth, there, presses \[0, 0, 0, 0, 1, ")
    by_radio(1, ["=29"])
    says("Escape by radio", "not watched")
    # An Apple keyboard, German: its key left of 1 calls itself the other one, and means <.
    press(*typed("echo a>b"), "=28", "@0.3")
    by_radio(1, [*typed("pads"), "=35", "=05", "=28"])
    says("the key left of 1", ", watched")
    by_radio(1, ["=29"])
    says("and back", "not watched")
    # How full it is stands in the list, once it has said so. Which reports nobody knows is for the log, once each, and what is in them isn't.
    here = lambda text: press(*typed(f'bluetooth | grep "Keyboard, here{text}" && pads'), "=28")
    here(", battery")
    time.sleep(1)
    says("it hasn't said anything", "not watched")
    air(b"r", b"\1\0\x90\0\x50")
    here(", battery 80 %")
    says("its battery", ", watched")
    press("=29")
    says("and back again", "not watched")
    for _ in range(3):
        air(b"r", b"\1\0\x90\0\x50")
        air(b"r", b"\1\0\x77\xAB\xCD")
    assert wait("bluetooth: 004c:0321: report 77 with 3 bytes isn't known"), "an unknown report isn't in the log"
    lines = [line for line in wait.log().splitlines() if "004c:0321: " in line and ("battery" in line or "known" in line)]
    assert len(lines) == 2 and not re.search("ab, ?cd|abcd", wait.log()), lines
    # It goes away with a key held, and that ends: else the next letters would have shift.
    air(b"r", b"\1\0\1\2" + bytes(7))
    air(b"c", b"\1")
    press(*typed("pads"), "=28")
    says("nothing is held", ", watched")
    press("=29")
    # What is typed, the names and codes are nobody's business.
    air(b"k", struct.pack("<I", 123456))
    air(b"k")
    assert "123456" not in wait.log() and "Both" not in wait.log() and "it sends [01, 00, 00" not in wait.log()
    air(b"c", b"\0")
    air(b"c", b"\2")


PADS_CARD = ROOT / "target/test-pads-card.img"


def test_pads():
    fill_states(PADS_CARD)
    log = run("pads", "systems", "ready", pads, ("-drive", f"if=sd,format=raw,file={PADS_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crashed" not in log


def test_joysticks():
    fill_states(JOYSTICKS_CARD, 128)
    subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-emu-check", "--example", "harddisk"], cwd=ROOT, check=True)
    card = f"{JOYSTICKS_CARD}@@1048576"
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run([ROOT / "target/release/examples/harddisk", tmp], check=True, stdout=subprocess.DEVNULL)
        # Disks to start from which only wait, with interrupts: sti; hlt; jmp back, and without: cli; jmp there.
        for name, program in (("Keys.img", b"\xfb\xf4\xeb\xfd"), ("Hung.img", b"\xfa\xeb\xfe")):
            pathlib.Path(tmp, name).write_bytes((program.ljust(510, b"\0") + b"\x55\xaa").ljust(4 << 20, b"\0"))
        subprocess.run(["mmd", "-i", card, "::games/amiga", "::games/pc", "::roms/amiga"], check=True)
        for name, folder in (("free.rom", "roms/amiga"), ("plain.adf", "games/amiga"), ("Keys.img", "games/pc"), ("Hung.img", "games/pc")):
            subprocess.run(["mcopy", "-i", card, f"{tmp}/{name}", f"::{folder}/"], check=True)
    bring_app(JOYSTICKS_CARD, "pc")
    log = run("joysticks", "systems", "ready", joysticks, ("-drive", f"if=sd,format=raw,file={JOYSTICKS_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crashed" not in log


def test_buttons():
    fill_states(BUTTONS_CARD)
    card = f"{BUTTONS_CARD}@@1048576"
    data = {name: b"PRB1" + bytes([red, 0x80, 0xc0, 0]) for name, red in (("One", 0x40), ("Two", 0x20))}
    # As the kernel names them.
    def settings(game):
        """By `sum` in crates/emu, for a file of one word."""
        h = (len(game) ^ int.from_bytes(game, "little")) * 0x9e3779b97f4a7c15 & (1 << 64) - 1
        h = (h << 29 | h >> 35) & (1 << 64) - 1
        return f"{(h ^ h >> 32) & 0xFFFFFFFF:08X}.CFG"

    names = {name: settings(d) for name, d in data.items()}
    with tempfile.TemporaryDirectory() as tmp:
        (games := pathlib.Path(tmp, "games/probe")).mkdir(parents=True)
        (saves := pathlib.Path(tmp, "saves/PROBE")).mkdir(parents=True)
        for name, d in data.items():
            (games / f"{name}.prb").write_bytes(d)
        (saves / names["One"]).write_text(OLD_SETTINGS)
        subprocess.run(["mcopy", "-s", "-i", card, games, "::games/"], check=True)
        subprocess.run(["mcopy", "-s", "-i", card, saves.parent, "::"], check=True)
    extra = ("-drive", f"if=sd,format=raw,file={BUTTONS_CARD}")
    for again in (False, True):
        log = run("buttons again" if again else "buttons", "systems", "ready", functools.partial(buttons, again), extra)
        assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
        check_card(BUTTONS_CARD)
        text = lambda name: subprocess.run(["mtype", "-i", card, f"::saves/PROBE/{name}"], check=True, stdout=subprocess.PIPE, text=True).stdout
        assert text(names["One"]) == "tone high\ndrive-sound as set\nrun-ahead as set\nbutton-a fire auto-3\nbutton-x space\nbutton-y key-0a\nfuture-thing 7\nbutton-b dance\n", text(names["One"])
        assert text("PROBE.CFG") == "button-rb mouse-left\n", text("PROBE.CFG")


HELD_CARD = ROOT / "target/test-held-card.img"


def held(qmp_path, wait, port):
    """What is held already when a game starts, is reset or has the screen again isn't meant for it: a key, a button of a controller or of the mouse counts once it was let
    go. What is pressed afresh does at once, and what is held in a game stays."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"

    def answer(line):
        before = wait.log().count(f"WORLD {line} = ")
        ask(line, "Ok(")
        return re.findall(re.escape(f"WORLD {line} = ") + r'Ok\((?:"\d+ )?\\?"(.*?)\\?"', wait.log())[before]

    def sees(what, **wanted):
        """What the game sees, and still does a little later."""
        now = lambda: {name: int(answer(f"read|/probe/video/{name}")) for name in ("key", "pad", "mouse")}
        wanted = {"key": 0, "pad": 0, "mouse": 0} | wanted
        end = time.monotonic() + 20
        while (seen := now()) != wanted:
            assert time.monotonic() < end, f"{what}: {seen}, not {wanted}"
        time.sleep(0.3)
        assert (seen := now()) == wanted, f"{what}, later: {seen}, not {wanted}"

    def begins(what, how):
        """Nothing gets to the game from its first picture on: it writes down key and pad of each of them."""
        begun = wait.log().count("it has begun ")
        how()
        assert wait("it has begun ", begun + 1, timeout=60), f"{what}: it doesn't begin"
        time.sleep(2)
        first = "".join(answer(f"peek|/probe/memory|{at}") for at in (0, 32))
        assert len(first) == 128 and not int(first, 16), f"{what}: {first}"
        sees(what)

    # The middle button of the mouse: the left one is the joystick's, too, and the right one has a meaning in the shell.
    ENTER_, A, LEFT_, BUTTON = 0x28, 1 << 4, 1 << 2, 4
    let_go = ("_-28", "^", "^2:", "~0,0", "@0.3")
    hold = ("_28", "^a", "~0,0,4", "@0.3")
    all_ = {"key": ENTER_, "pad": A, "mouse": BUTTON}

    # Enter comes last, or a game that is quick to start would get it afresh. A is Enter, too, where a line is typed; the trigger is nothing there.
    begins("from the shell", lambda: press("^", "~0,0", "^lt", "~0,0,4", *typed("/games/probe/One.prb"), "_28"))
    press(*let_go)
    sees("let go")
    press(*hold)
    sees("pressed afresh", **all_)
    shell = wait.log().count("mode 480p60")
    press(*let_go, "m6")
    assert wait("mode 480p60", shell + 1), "the shell isn't back"
    time.sleep(1)
    begins("from the shell with A", lambda: press(*typed("/games/probe/Two.prb"), "^a"))
    press("_28", "@0.3")
    sees("Enter while A is held", key=ENTER_)
    press(*let_go, *hold)
    sees("all afresh", **all_)
    # One goes, another one comes, and the box about the picture: the others are still held.
    press("^a+left", "@0.3", "^left", "@0.2", "=3a+e3", "@0.5")
    sees("still held", **all_ | {"pad": LEFT_})
    press(*let_go)
    # The page asks for more than Enter: one down is Reset.
    begins("reset with Enter", lambda: press("m5", "@0.5", "=51", "@0.2", "_28"))
    press("^a", "@0.3")
    sees("a button while Enter is held", pad=A)
    press(*let_go)
    begins("reset with A", lambda: press("m5", "@0.5", "=51", "@0.2", "^a"))
    press(*let_go)
    begins("reset from the bar", lambda: press("[e3", "=2c", "]e3", "@0.5", "=15", "@0.2", "=28", "@0.5", "=51", "@0.2", "_28"))
    press(*let_go)
    # Held in the game, over a page, and when it is gone again. The second one lets go meanwhile and presses again.
    press(*hold, "^2:left", "m5", "@0.5", "bb", "@0.3")
    sees("back from a page")
    press("^2:", "^2:b", "^a+left", "@0.3")
    sees("pressed beside it", pad=LEFT_)
    press("^", "^a", "_-28", "_28", "~0,0", "~0,0,4", "@0.3")
    sees("let go once", **all_)
    # Behind the shell, and in front of it again.
    press("[e3", "=29", "]e3", "@0.7", "[e3", "=29", "]e3", "@0.7")
    sees("back from the shell")
    press(*let_go, *hold)
    sees("pressed after the shell", **all_)
    press(*let_go)
    # A state, chosen with the key that is held.
    press("m2", "@0.3", "o")
    assert wait("S1: ") and wait("KB written"), "not saved"
    press("m3", "@0.3", "^lt", "_28", "@1.5")
    sees("a state")
    press(*let_go, *hold)
    sees("pressed after the state", **all_)
    # A stick at its end is a direction, and forward faster than time stops with a page.
    press(*let_go, "^,-32000,0,0,0,0,0", "@0.3")
    sees("a stick", pad=LEFT_)
    press("m5", "@0.5", "bb", "@0.3")
    sees("a stick from before")
    press("^", "@0.2", "^,-32000,0,0,0,0,0", "@0.3")
    sees("the stick again", pad=LEFT_)
    press("^", "[e3+4e", "@1", "m5", "@0.5", "bb", "@0.5")
    forward = wait.log().count("forward: ")
    time.sleep(1)
    assert forward and wait.log().count("forward: ") == forward, "it is still fast"
    press("]4e+e3")
    sees("the end")
    # No question of the shell is answered by what was held before it came: each answer is pressed afresh. Enter doesn't repeat, but letters do.
    press("^", "~0,0", "m6")
    time.sleep(1)
    there = lambda: "".join(n for n in "123" if answered(f"read|/home/{n}", "Ok(", 3))
    press(*typed("cd /home; for n in 1 2 3; do echo $n > $n; done"), "=28")
    time.sleep(3)
    assert there() == "123", there()
    press(*typed("rm -i 1 2 3"), "_28", "@3")
    assert there() == "123", f"Enter was held, and only these are left: {there()}"
    press("_-28", "@0.2", "_28", "@3")
    assert there() == "23", f"Enter was held again, and only these are left: {there()}"
    press("_-28", "_15", "@3")
    assert there() == "3", f"R was held, and only these are left: {there()}"
    press("_-15", "=28", "@1")
    assert there() == "", there()


def test_held():
    make_card(HELD_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (games := pathlib.Path(tmp, "games/probe")).mkdir(parents=True)
        (games / "One.prb").write_bytes(b"PRB1" + bytes([0x40, 0x80, 0xc0, 0]))
        (games / "Two.prb").write_bytes(b"PRB1" + bytes([0xc0, 0x80, 0x40, 0]))
        subprocess.run(["mcopy", "-s", "-i", f"{HELD_CARD}@@1048576", games.parent, "::"], check=True)
    log = run("held", "systems", "ready", held, ("-drive", f"if=sd,format=raw,file={HELD_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crashed" not in log


PULL_CARD = ROOT / "target/test-pull-card.img"


def pull(qmp_path, wait, port):
    """Pictures are pulled down at the bar: the game with the mouse, then the shell, then with keys. What is behind them comes by letting go at the
    bottom, and by a click on it."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    # Over HDMI nothing is pulled.
    press("m1", "3o", "bb")
    assert wait("mode 480i60 after")
    amber = lambda p: p[0] > 0xF8 and 0xA0 < p[1] < 0xB0 and 0x18 < p[2] < 0x28

    def rules():
        """Lines of the screen that are as amber as the last ones of a bar from one side to the other, the first of each; and the height."""
        screenshot(qmp_path, "qemu-pull")
        _, size, _, data = (ROOT / "target/qemu-pull.ppm").read_bytes().split(b"\n", 3)
        width, height = map(int, size.split())
        full = [all(amber(dot(data, y * width + x)) for x in range(1, width, width // 9)) for y in range(height)]
        return [y for y in range(height) if full[y] and not (y and full[y - 1])], height

    def seen(is_right, what):
        end = time.monotonic() + 15
        while not is_right(*(now := rules())):
            assert time.monotonic() < end, f"{what}: {now}"
            time.sleep(0.2)
        return now[0]

    frames = lambda: int(re.findall(r"WORLD guest\| = Ok\(\"Some\(Guest .*?frame: (\d+)", wait.log())[-1])
    # Far beyond the edge: in a mode of 720x288 a step is only half a line, and over a game the bar wants to be called.
    def corner():
        press("~" + ";".join(["120,-120"] * 16))
        # What comes in one turn is one way: with the next steps in it, all of them would go into what is beyond the edge. The answer comes after it.
        ask("guest|", 'Ok("')
        time.sleep(0.3)

    def move(down, buttons):
        """So many lines in steps of a mouse."""
        steps = [min(100, down - i) if down > 0 else max(-100, down + i) for i in range(0, abs(down), 100)]
        press("~" + ";".join(f"0,{step},{buttons}" for step in steps), "@0.3")

    def grip():
        press("~0,6", "@0.1", "~0,0,1", "@0.1")

    # The status line has such a line above it, too: one near the bottom, and it goes with the setting.
    seen(lambda at, height: len(at) == 2 and at[1] > height * 0.85, "no bar and status line in the shell")
    press(*typed("status off"), ENTER)
    # Behind the shell is nothing.
    seen(lambda at, _: len(at) == 1, "no bar in the shell")
    corner()
    grip()
    move(200, 1)
    press("~0,0")
    seen(lambda at, _: len(at) == 1 and at[0] < 60, "the shell was pulled")
    ask("start|/apps/ringlet", 'Ok("done")')
    assert wait("game in ", timeout=30)
    time.sleep(1)
    seen(lambda at, _: not at, "a bar over the game")
    corner()
    grip()
    move(100, 1)
    bar, pulled = seen(lambda at, _: len(at) == 2, "nothing was pulled")
    assert 90 <= pulled - bar <= 100, (bar, pulled)
    press("~0,0", "@0.5")
    shutil.copy(ROOT / "target/qemu-pull.ppm", ROOT / "target/qemu-pull-game.ppm")
    # Let go it stays there, and the game goes on: it gets the keys.
    ask("guest|", 'Ok("Some')
    before = frames()
    press("=28")
    end = time.monotonic() + 20
    while not answered("read|/ringlet/game/level", 'Ok("1 \\"1', timeout=1):
        assert time.monotonic() < end, "the game has no keys"
    ask("guest|", 'Ok("Some')
    assert frames() > before and "frozen: false" in wait.log().rsplit("WORLD guest|", 1)[1], "the game stands still"
    assert seen(lambda at, _: len(at) == 2, "it doesn't stay") == [bar, pulled]
    # A menu is there for a while. Into the game that stands still meanwhile QEMU mixes nothing.
    press("m", "@0.5", "m", "@0.5")
    seen(lambda at, _: at == [bar, pulled], "the picture doesn't come back")
    # Right to the bottom: the shell is there.
    corner()
    move(100, 0)
    grip()
    move(300, 1)
    press("~0,0", "@0.3")
    assert wait("mode 480i60 after", 2), "the shell doesn't come"
    ask("guest|", 'Ok("Some')
    assert "frozen: true" in wait.log().rsplit("WORLD guest|", 1)[1], "the game wasn't frozen"
    at = seen(lambda at, _: len(at) == 1 and at[0] < 60, "no shell")
    # A drag that begins in the text marks, also where it comes over the bar; one that begins at the bar pulls.
    press(*typed("mkdir /home; clear"), ENTER, "@1", *typed("echo eins zwei"), ENTER, "@1")

    def to(x, y, *then):
        press("~" + ";".join(["-120,-120"] * 16))
        ask("guest|", 'Ok("Some')
        press("~" + ";".join([f"{min(100, max(0, x - i))},{min(100, max(0, y - i))}" for i in range(0, max(x, y), 100)] + list(then)), "@0.3")

    to(81, 80, "0,0,1")
    press("~0,-74,1", "@0.3")
    seen(lambda now, _: now == at, "the shell was pulled by its text")
    press("~40,74,1", "~0,0", "@0.3", *typed("clip > /home/oben.txt"), ENTER, "@1")
    # Behind the shell is the game, and a click on it brings it back.
    corner()
    grip()
    move(300, 1)
    press("~0,0", "@0.3")
    seen(lambda now, _: len(now) == 1 and 290 <= now[0] - at[0] <= 300, "the shell isn't pulled")
    shutil.copy(ROOT / "target/qemu-pull.ppm", ROOT / "target/qemu-pull-shell.ppm")
    # A menu at the bar gets the room that it needs, and then the picture is where it was. What is being marked in it meanwhile stays marked.
    to(41, 80 + 295, "0,0,1", "32,0,1")
    press("m")
    seen(lambda now, _: now and now[0] - at[0] < 285, "no room for the menu")
    shutil.copy(ROOT / "target/qemu-pull.ppm", ROOT / "target/qemu-pull-menu.ppm")
    press("m")
    seen(lambda now, _: len(now) == 1 and 290 <= now[0] - at[0] <= 300, "the picture doesn't come back")
    shutil.copy(ROOT / "target/qemu-pull.ppm", ROOT / "target/qemu-pull-marked.ppm")
    press("~0,0", "@0.3", *typed("clip > /home/unten.txt"), ENTER, "@1")
    corner()
    move(200, 0)
    press("~0,0,1", "~0,0", "@0.5")
    seen(lambda at, _: not at, "the game doesn't come")
    ask("guest|", 'Ok("Some')
    assert "frozen: false" in wait.log().rsplit("WORLD guest|", 1)[1], "the game is frozen"
    # With keys: above Reset and End in the game's menu, some steps down, and one up. Less than half of the bar would be the top again.
    press("m", "@0.3", "uuu", "o", "@0.5", "d" * 7, "u", "@0.2", "o", "@0.3")
    steps = seen(lambda at, _: len(at) == 2, "no arrow pulls")
    assert 25 <= steps[1] - steps[0] <= 60, steps
    # Back leaves it where it was, and the shell comes by its key whatever is pulled.
    press("m", "@0.3", "uuu", "o", "@0.5", "d", "d", "b", "@0.3")
    assert seen(lambda at, _: len(at) == 2, "it is gone") == steps
    press("=29+e3")
    assert wait("mode 480i60 after", 3), "the shell's key does nothing"
    seen(lambda now, _: now == at, "the shell is pulled")
    # The mode changes while the shell is pulled half down: it stays there, with a new still behind it, also in the middle of another change.
    corner()
    grip()
    move(240, 1)
    press("~0,0", "@0.3")
    seen(lambda now, _: len(now) == 1 and now[0] > 200, "the shell isn't pulled")

    def change(*names):
        ends = wait.log().count(f"\nmode {names[-1]} after")
        for name in names:
            ask(f"mode|{name}", 'Ok("asked")')
        assert wait(f"\nmode {names[-1]} after", ends + 1), f"no {names[-1]}"

    # By the height of each: half of it, as before.
    half = lambda now, height: len(now) == 1 and 0.4 < now[0] / height < 0.7
    presses = lambda: re.findall(r"\npress: down true, .*?pointer Some\(\(\d+, (\d+)\)\) on (.*?), picture at (\d+), settles (true|false)", wait.log())
    for names in (("288p50",), ("576i50",), ("240p60",), ("576i50", "288p50", "240p60", "576i50", "480i60")):
        change(*names)
        # Drawn after the last change, in many turns.
        end = time.monotonic() + 15
        while "pull: Program(1) is behind" not in wait.log().rsplit(f"\nmode {names[-1]} after", 1)[1]:
            assert time.monotonic() < end, f"{names}: the old still"
            time.sleep(0.1)
        # Before it goes there: for a moment the page of the mode before may be seen, and the picture right at the top.
        seen(half, f"{names}: it isn't where it was")
    # The pointer goes along: on the bar before is on the bar after a change, and whoever presses there at any time isn't in the game.
    for name in ("288p50", "576i50", "240p60", "480i60"):
        whole = seen(half, "no bar")
        corner()
        # In a mode of 720x288 or 720x240 a step is half a line.
        height = rules()[1]
        move((whole[0] - 8 * height // 480 - 3) * (2 if height < 300 else 1), 0)
        ends = wait.log().count(f"\nmode {name} after")
        ask(f"mode|{name}", 'Ok("asked")')
        press(*["~0,0,1", "~0,0"] * 8)
        assert wait(f"\nmode {name} after", ends + 1), f"no {name}"
        time.sleep(0.5)
        seen(half, f"pressed while it changes to {name}, and it isn't there")
        # Sideways: it hides after a while.
        press("~-1,0")
        press("~0,0,1", "@0.2")
        y, spot, at_line, settles = presses()[-1]
        assert spot == "Some(Some(Ground))" and settles == "false", f"{name}: the pointer isn't on the bar: {presses()[-1]}"
        press("~0,0", "@0.2")
        seen(half, f"{name}: it was let go, and isn't there")
        ask("guest|", 'Ok("Some')
        assert "frozen: true" in wait.log().rsplit("WORLD guest|", 1)[1], "the game has come"
    # While it is dragged: the mouse lets go of it. The button is still down then, and that is no click on what is behind, nor does it pull any more.
    whole = seen(half, "no bar")
    corner()
    move(whole[0] - 12, 0)
    press("~0,0,1", "@0.1")
    move(-40, 1)
    held = seen(lambda now, _: len(now) == 1 and 30 <= whole[0] - now[0] <= 50, "it isn't dragged")
    change("576i50", "480i60")
    seen(lambda now, height: len(now) == 1 and height == 480 and abs(now[0] - held[0]) < 8, "it isn't where it was")
    move(-80, 1)
    press("~0,0", "@0.5")
    seen(lambda now, height: len(now) == 1 and height == 480 and abs(now[0] - held[0]) < 8, "the button that was held did something")
    # Over HDMI there is nothing to be pulled, and nothing of it is left afterwards.
    change("480p60")
    seen(lambda now, height: len(now) == 1 and now[0] < 60 and height == 480, "pulled over HDMI")
    change("480i60")
    seen(lambda now, _: now == at, "the shell isn't at the top")
    # From one to the other while it is pulled.
    corner()
    grip()
    move(240, 1)
    press("~0,0", "@0.3", *["=2b+e3"] * 5, "@1")
    ask("guest|", 'Ok("Some')
    press("=29+e3")
    seen(lambda now, _: now == at, "the shell doesn't come back")
    # Two programs: behind the second one is the first, and behind that then the shell, as the second one was pulled away.
    ask("start|/apps/weather", 'Ok("done")')
    assert wait("game in ", 2, timeout=30)
    time.sleep(1)
    drawn = lambda who: wait.log().count(f"pull: {who} is behind")
    first, shell = drawn("Program(1)"), drawn("Shell")
    for title in ("Ringlet", None):
        corner()
        grip()
        move(700, 1)
        press("~0,0", "@1.5")
        if title:
            ask("guest|", f'Ok("Some(Guest {{ title: \\"{title}')
            assert (drawn("Program(1)"), drawn("Shell")) == (first + 1, shell), "the wrong one is behind"
            assert "frozen: false" in wait.log().rsplit("WORLD guest|", 1)[1], "it doesn't go on"
    assert drawn("Shell") == shell + 1, "the shell isn't behind"
    seen(lambda now, _: now == at, "the shell doesn't come")
    quiet(answered)


def test_pull():
    fill_states(PULL_CARD)
    bring_app(PULL_CARD, "weather")
    log = run("pull", "systems", "ready", pull, ("-drive", f"if=sd,format=raw,file={PULL_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
    check_card(PULL_CARD)
    for name, said in (("oben.txt", "zwei"), ("unten.txt", "eins")):
        text = subprocess.run(["mtype", "-i", f"{PULL_CARD}@@1048576", f"::home/{name}"], check=True, stdout=subprocess.PIPE, text=True).stdout
        assert text.strip() == said, f"{name}: {text}"


WEATHER_CARD = ROOT / "target/test-weather-card.img"


def weather(again, server, qmp_path, wait, port):
    """An app that uses the network: a person is asked, the place is searched, and what was answered outlives the power."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)

    def until_said(line, want):
        end = time.monotonic() + 40
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    web = server.web
    web.asked.clear()
    ask(f"detour|10.0.2.2:{server.server_port}", "Ok")
    ask("start|/apps/weather", 'Ok("done")')
    if again:
        # The last answer, from before, and the person isn't asked again.
        until_said("read|/weather/weather/sky", 'Ok("4 \\"Rain')
        ask("passes|", 'Ok("weather yes, ? ")')
        return
    until_said("guest|", 'Ok("Some')
    time.sleep(1)
    # "berlin", then Enter.
    press(*"=05 @0.1 =08 @0.1 =15 @0.1 =0f @0.1 =0c @0.1 =11 @0.1 =28".split())
    until_said("passes|", 'Ok("? weather internet")')
    time.sleep(1)
    screenshot(qmp_path, "qemu-weather-asks")
    assert not web.asked, "it went into the network without asking"
    # Yes, always.
    press("=51", "@0.3", "=28")
    until_said("passes|", 'Ok("weather yes, ? ")')
    end = time.monotonic() + 30
    while not web.asked:
        assert time.monotonic() < end, "the place was never asked for"
        time.sleep(0.2)
    time.sleep(1.5)
    screenshot(qmp_path, "qemu-weather-places")
    press("=28")
    until_said("read|/weather/weather/sky", 'Ok("4 \\"Rain')
    time.sleep(1)
    screenshot(qmp_path, "qemu-weather")
    assert [host for host, _ in web.asked] == ["geocoding-api.open-meteo.com", "api.open-meteo.com"], web.asked
    # Until the notes are written.
    time.sleep(4)
    quiet(answered)


def test_weather():
    fill_states(WEATHER_CARD)
    bring_app(WEATHER_CARD, "weather")
    server = fake_web.start()
    for again in (False, True):
        log = run("weather again" if again else "weather", "systems", "ready", functools.partial(weather, again, server), ("-drive", f"if=sd,format=raw,file={WEATHER_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
        check_card(WEATHER_CARD)
    server.shutdown()


RADIO_CARD = ROOT / "target/test-radio-card.img"


def radio(server, qmp_path, wait, port):
    """An address by hand, a person who says yes, sound without a gap, a station that stalls, and an app that ends its line when it is closed."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)

    def until_said(line, want, seconds=40):
        end = time.monotonic() + seconds
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    web = server.web
    ask(f"detour|10.0.2.2:{server.server_port}", "Ok")
    ask("start|/apps/radio", 'Ok("done")')
    until_said("guest|", 'Ok("Some')
    time.sleep(1)
    # The last line of the list, "a.example/good", Enter.
    press(*"=52 @0.2 =28 @0.3 =04 @0.1 =37 @0.1 =08 @0.1 =1b @0.1 =04 @0.1 =24+e1 @0.1 =0a @0.1 =12 @0.1 =12 @0.1 =07 @0.2 =28".split())
    until_said("passes|", 'Ok("? radio internet")')
    time.sleep(1)
    press("=51", "@0.3", "=28")
    until_said("read|/radio/radio/says", 'Ok("18 \\"Playing, 64 kbit/s')
    time.sleep(12)
    screenshot(qmp_path, "qemu-radio")
    ask("read|/radio/radio/gaps", 'Ok("1 \\"0')
    ask("read|/radio/radio/station", 'Ok("9 \\"Test good')
    assert web.lines == 1, web.lines
    # Behind the shell it goes on without a gap. Paused there, it ends the line.
    press(TO_SHELL)
    # By the name of what it plays just now.
    until_said("playing|", 'Ok("Some(Playing { title: \\"Tester - Tone')
    time.sleep(6)
    ask("read|/radio/radio/gaps", 'Ok("1 \\"0')
    assert web.lines == 1, web.lines
    screenshot(qmp_path, "qemu-radio-shell")
    ask("pause|", 'Ok("done")')
    end = time.monotonic() + 20
    while web.lines:
        assert time.monotonic() < end, "paused behind the shell it still listens"
        time.sleep(0.2)
    ask("pause|", 'Ok("done")')
    until_said("read|/radio/radio/says", 'Ok("18 \\"Playing, 64 kbit/s')
    press(TO_SHELL)
    until_said("playing|", 'Ok("None')
    # Off, and the line is gone.
    ask("write|/radio/radio/on|0|0", 'Ok("done")')
    end = time.monotonic() + 20
    while web.lines:
        assert time.monotonic() < end, "the line is still open"
        time.sleep(0.2)
    ask("write|/radio/radio/on|0|1", 'Ok("done")')
    until_said("read|/radio/radio/says", 'Ok("18 \\"Playing, 64 kbit/s')
    # Two words, a genre and a place: one station has both. It is in no name, and the best one that stalls isn't from there.
    press(*"=51 @0.3 =28 @0.3 =28 @0.3 =0d @0.1 =04 @0.1 =1c @0.1 =1c @0.1 =2c @0.1 =05 @0.1 =08 @0.1 =15 @0.1 =0f @0.1 =0c @0.1 =11 @0.2 =28".split())
    end = time.monotonic() + 30
    while len(asked := [path.split("?")[1].split("&codec")[0] for host, path in web.asked if host == "all.api.radio-browser.info"]) < 5:
        assert time.monotonic() < end, asked
        time.sleep(0.2)
    assert asked == ["name=jazz%20berlin", "tagList=berlin,jazz", "name=berlin", "tag=berlin", "state=berlin"], asked
    time.sleep(3)
    screenshot(qmp_path, "qemu-radio-found")
    press("=28")
    until_said("read|/radio/radio/says", 'Ok("18 \\"Playing, 64 kbit/s')
    ask("read|/radio/radio/station", 'Ok("9 \\"Test good')
    assert ("radio.example", "/good") in web.asked, web.asked
    press("=29")
    until_said("guest|", 'Ok("None')
    end = time.monotonic() + 20
    while web.lines:
        assert time.monotonic() < end, "a closed app still listens"
        time.sleep(0.2)
    quiet(answered)


def test_radio():
    fill_states(RADIO_CARD)
    bring_app(RADIO_CARD, "radio")
    server = fake_web.start()
    log = run("radio", "systems", "ready", functools.partial(radio, server), ("-drive", f"if=sd,format=raw,file={RADIO_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
    check_card(RADIO_CARD)
    server.shutdown()


PLAYER_CARD = ROOT / "target/test-player-card.img"


def player(again, qmp_path, wait, port):
    """Songs of a folder, the tunes of a SID file, and its state after a restart (`again`)."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)

    def until_said(line, want):
        end = time.monotonic() + 30
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    if again:
        ask("start|/player/states/last", 'Ok("done")')
        until_said("read|/player/song/title", 'Ok("12 \\"Three Voices')
        until_said("read|/player/song/tune", 'Ok("1 \\"3')
        # What was set within it holds for the next file, too, also what is set only now.
        until_said("read|/player/video/view", 'Ok("1 \\"1')
        ask("write|/player/sound/volume|0|40", 'Ok("done")')
        time.sleep(0.5)
        ask("start|/games/player/itself.sid", 'Ok("done")')
        until_said("read|/player/song/title", 'Ok("9 \\"By Itself')
        for path, value in (("video/view", "1"), ("sound/chip", "1"), ("sound/volume", "40")):
            ask(f"read|/player/{path}", f'Ok("{len(value)} \\"{value}')
        # Not in the middle of what it writes.
        ask("end|", 'Ok("done")')
        quiet(answered)
        return
    ask("start|/games/player/probe.xm", 'Ok("done")')
    until_said("read|/player/song/songs", 'Ok("1 \\"3')
    # The file before it is a SID file. It has three tunes: then right is the next one of these, not the next file.
    press("=50")
    until_said("read|/player/song/title", 'Ok("12 \\"Three Voices')
    until_said("read|/player/song/author", 'Ok("7 \\"flyback')
    press("=4f")
    until_said("read|/player/song/tune", 'Ok("1 \\"2')
    ask("write|/player/song/tune|0|3", 'Ok("done")')
    until_said("read|/player/song/tune", 'Ok("1 \\"3')
    # And three seconds in which it gets softer.
    until_said("read|/player/song/seconds-all", 'Ok("2 \\"33')
    press("=06")
    until_said("read|/player/sound/chip", 'Ok("1 \\"1')
    press("=2b")
    until_said("read|/player/video/view", 'Ok("1 \\"1')
    time.sleep(1)
    screenshot(qmp_path, "qemu-player")
    # Behind the shell it goes on, until somebody wants it quiet.
    def now(paused):
        """Where it is, in seconds."""
        want = f'Ok("Some(Playing {{ title: \\"Three Voices\\", paused: {str(paused).lower()}, at: '
        until_said("playing|", want)
        return int(wait.log().rsplit(want, 1)[1].split(",")[0])

    press("=29+e3")
    before = now(False)
    time.sleep(4)
    assert now(False) > before, "it stands still behind the shell"
    screenshot(qmp_path, "qemu-player-shell")
    ask("pause|", 'Ok("done")')
    now(True)
    # It is asked where it is once in a second: the first answer may still be the one from before the pause.
    time.sleep(1.5)
    before = now(True)
    time.sleep(3)
    assert now(True) == before, "it isn't paused"
    ask("pause|", 'Ok("done")')
    now(False)
    # Typed, that is another way, and the app doesn't know of it.
    press(*typed("freeze"), ENTER)
    now(True)
    until_said("read|/player/song/paused", 'Ok("1 \\"0')
    press(*typed("go"), ENTER)
    until_said("playing|", 'Ok("None')
    # Another program in front of the shell takes its place: behind the shell again, that one isn't a song.
    press("=29+e3")
    now(False)
    ask("start|/games/nes/Probe.nes", 'Ok("done")')
    until_said("guest|", 'Ok("Some(Guest { title: \\"Probe')
    press("=29+e3")
    time.sleep(3)
    ask("playing|", 'Ok("None')
    ask("kill||2", 'Ok("done")')
    ask("bring|1", 'Ok("done")')
    until_said("guest|", 'Ok("Some(Guest { title: \\"probe')
    press("=29")
    until_said("guest|", 'Ok("None')
    # Its state is still on its way to the card.
    quiet(answered)


def test_player():
    make_card(PLAYER_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (made := pathlib.Path(tmp, "made")).mkdir()
        (songs := pathlib.Path(tmp, "games/player")).mkdir(parents=True)
        subprocess.run([ROOT / "target/release/examples/player", "make", made], check=True)
        for name in ("itself.sid", "probe.sid", "probe.xm"):
            shutil.copy(made / name, songs)
        (game := songs.parent / "nes/Probe.nes").parent.mkdir()
        shutil.copy(ROOT / "crates/emu-check/nes/probe.nes", game)
        # As long as the real list, and the file in its middle.
        (music := pathlib.Path(tmp, "music")).mkdir()
        others = b"; /MUSICIANS/A/Abc.sid\r\n0123456789abcdef0123456789abcdef=1:02 0:03.456\r\n" * 33000
        ours = hashlib.md5((songs / "probe.sid").read_bytes()).hexdigest().encode() + b"=0:50 0:40 0:30\r\n"
        (music / "Songlengths.md5").write_bytes(others + ours + others)
        subprocess.run(["mcopy", "-s", "-i", f"{PLAYER_CARD}@@1048576", songs.parent, music, "::"], check=True)
    extra = ("-drive", f"if=sd,format=raw,file={PLAYER_CARD}")
    for again in (False, True):
        log = run("player again" if again else "player", "systems", "ready", functools.partial(player, again), extra)
        assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
        check_card(PLAYER_CARD)
    text = subprocess.run(["mtype", "-i", f"{PLAYER_CARD}@@1048576", "::saves/PLAYER/PLAYER.CFG"], check=True, stdout=subprocess.PIPE, text=True).stdout
    assert text == "sid-chip 6581\nsid-minutes 3\nview notes\nvolume 40\nagain off\n", text


APPS_CARD = ROOT / "target/test-apps-card.img"


def silent_song(name):
    """A MOD with one empty pattern and no samples."""
    return name.encode().ljust(20, b"\0") + bytes(31 * 30) + bytes([1, 127]) + bytes(128) + b"M.K." + bytes(1024)


def plain_picture(red, green, blue):
    """A BMP of 64 by 48."""
    data = bytes([blue, green, red]) * (64 * 48)
    return b"BM" + struct.pack("<IIIIiiHHIIIIII", 54 + len(data), 0, 54, 40, 64, 48, 1, 24, 0, len(data), 0, 0, 0, 0) + data


def apps(qmp_path, wait, port):
    """Everything with the arrows, OK, Back and the menu key: an app that loads no file, songs and pictures folder by folder, all while others are open."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)

    def comes(title):
        end = time.monotonic() + 20
        while not answered("guest|", f'Ok("Some(Guest {{ title: \\"{title}\\", folder: ', 1):
            assert time.monotonic() < end, f"never {title}"

    def page(want):
        end = time.monotonic() + 15
        while True:
            screenshot(qmp_path, "qemu-apps")
            title, rows, beside, foot = page_text("qemu-apps")
            # The last line is drawn last.
            if title.endswith(want) and foot:
                return rows, beside
            assert time.monotonic() < end, f"no {want}: {title!r} {rows} {beside} {foot}"
            time.sleep(0.1)

    # The last menu of the bar has the apps, once they are read.
    assert wait(".app are missing"), "the apps aren't read"
    press("m", "@0.3", "l", "@0.3", "M", "o")
    assert wait("folder /music: 4 for "), "the songs aren't read"
    rows, _ = page("1/4")
    assert [r.split()[0] for r in rows[:4]] == ["Old", "Amber", "Birch", "Cedar"], rows
    # Up to the first folder, where the mark is on the one that was left, and what is the device's own isn't shown.
    press("b")
    assert wait("folder /: "), "not one up"
    rows, beside = page("2/3")
    assert beside[0] == "music" and [r.split()[0] for r in rows[:3]] == ["apps", "music", "pictures"], (rows, beside)
    press("o", "@0.5", "o")
    assert wait("folder /music/Old: 1 for "), "not into the folder"
    press("@0.3", "o")
    comes("Deep")
    # While it is frozen under the menu: another one, and that takes its place.
    press("m", "@0.4", "O", "o")
    assert wait("folder /music/Old: 1 for ", 2), "not where the song is"
    press("@0.3", "b")
    assert wait("folder /music: 4 for ", 3), "not one up"
    press("@0.3", "d", "o")
    comes("Amber")
    assert wait("Deep makes way"), "two players"
    # An app without a file beside it: its menu is the one after theirs.
    press("m", "@0.4", "<", "@0.3", "R", "o")
    comes("Ringlet")
    # Its first picture comes a moment later.
    end = time.monotonic() + 20
    while not answered("opened|", 'Ok("3 /open/Ringlet front picture | 2 /open/Amber picture")', 1):
        assert time.monotonic() < end, "not both are open"
    # The song that is on goes on, at its place; the page of the player knows where it is.
    press("m", "@0.4", "<", "@0.3", "M", "o")
    assert wait("folder /music: 4 for ", 4), "not where the song is"
    press("@0.3", "o")
    comes("Amber")
    assert wait("Amber goes on"), "from the beginning"
    # Pictures.
    press("m", "@0.4", "<", "@0.3", "P", "o")
    assert wait("folder /pictures: 2 for "), "the pictures aren't read"
    press("@0.3", "d", "o")
    comes("sea")
    # Its first picture comes a moment later.
    end = time.monotonic() + 20
    while not answered("opened|", 'Ok("4 /open/sea front picture | 2 /open/Amber picture | 3 /open/Ringlet picture")', 1):
        assert time.monotonic() < end, "not all three are open"
    ask("end|", 'Ok("done")')
    # Not in the middle of what it writes.
    quiet(answered)


def test_apps():
    make_card(APPS_CARD, apps=("player", "ringlet", "viewer"))
    with tempfile.TemporaryDirectory() as tmp:
        for name, data in {"music/Amber.mod": silent_song("a"), "music/Birch.mod": silent_song("b"), "music/Cedar.mod": silent_song("c"), "music/notes.txt": b"no song", "music/Old/Deep.mod": silent_song("d"),
                           "music/.hidden/x.mod": silent_song("x"), "pictures/lake.bmp": plain_picture(32, 64, 160), "pictures/sea.bmp": plain_picture(32, 128, 160), "pictures/song.mod": silent_song("e")}.items():
            path = pathlib.Path(tmp, name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        subprocess.run(["mcopy", "-s", "-i", f"{APPS_CARD}@@1048576", f"{tmp}/music", f"{tmp}/pictures", "::"], check=True)
    log = run("apps", "systems", "ready", apps, ("-drive", f"if=sd,format=raw,file={APPS_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crashed" not in log and "never came back" not in log
    check_card(APPS_CARD)


MCP_CARD = ROOT / "target/test-mcp-card.img"


def mcp(me, other, qmp_path, wait, port):
    """An AI on a PC sees the screen and has the keys, as soon as that PC may come in, and a person at the TV set goes first."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    program = (ROOT / "target/release/flyback", "mcp")
    for pc in (me, other):
        pc.call(ssh_ports[port])
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    stranger = ssh_test.Mcp(other, program)
    # Nobody is known: it isn't even at the door.
    said = stranger.call("screenshot", fails=True)
    assert "`ssh pair` there" in said, said
    press(*typed("ssh pair"), ENTER)
    time.sleep(1)
    with concurrent.futures.ThreadPoolExecutor() as pool:
        first = pool.submit(me.run, "echo in")
        assert wait("asks to be let in"), "nobody asks"
        time.sleep(0.7)
        press(ENTER)
        assert first.result().returncode == 0
    assert "isn't paired" in stranger.call("status", fails=True)
    stranger.close()

    ai = ssh_test.Mcp(me, program)
    signs = lambda: (screenshot(qmp_path, "qemu-mcp"), (ROOT / "target/qemu-mcp.ppm").read_bytes().split(b"\n", 3)[3].count(b"\xe0\x20\x20"))[1]
    assert not signs(), "a sign before anybody is there"
    # A person has just used the keys.
    assert "A person at the TV set" in ai.call("status")
    assert "Somebody at the TV set" in ai.call("type", fails=True, text="x")
    time.sleep(5)
    said = ai.call("status")
    assert "On the screen: the shell" in said and "A person" not in said, said
    ai.call("screenshot")
    before = ai.picture
    assert before[:2] == (720, 480), before[:2]
    ai.call("type", text="mkdir /afar; echo \"{done}\" | cat\n", look=True)
    assert ai.picture != before, "nothing on the screen"
    assert "afar" in ai.call("run", command="ls /")
    end = time.monotonic() + 5
    while not signs():
        assert time.monotonic() < end, "no sign on the TV set"
    shutil.copy(ROOT / "target/qemu-mcp.ppm", ROOT / "target/qemu-mcp-sign.ppm")

    # A game: what it shows is what comes, and its pads and its mouse are ours.
    ai.call("run", command="run one")
    assert wait("game in 240p60-256 of 256x240", timeout=30), "no game"
    value = lambda name: int(ai.call("run", command=f"cat /probe/video/{name}"))
    start = value("x")
    ai.call("pad", buttons=["right"], ms=300)
    assert value("x") > start, "the pad does nothing"
    ai.call("mouse", from_corner=True, dx=40, dy=30)
    assert value("x") == 40, "the mouse went somewhere else"
    ai.call("mouse", action="down", button="right", look=True)
    assert value("mouse") == 2
    width, height, data = ai.picture
    assert (width, height) == (512, 480)
    at = lambda x, y: dot(data, y * 2 * width + x * 2)
    assert at(0, 0) == b"\x40\x80\xc0" and at(39, 35) == at(0, 0) != at(40, 35) == at(55, 45), "not the picture of the game"
    assert len({data[i:i + 3] for i in range(0, len(data), 3)}) == 2, "the sign is in the picture"
    assert "It changed" not in ai.call("wait", timeout_ms=300, **{"for": "change"})
    # Whoever lets go what they held aren't a person at the TV set: a button that was down, and keys so long that they come in two questions.
    ai.call("mouse", action="up", button="right")
    ai.call("press", keys=["super+pagedown"], hold_ms=20_000)
    ai.call("press", keys=["super+pagedown"], hold_ms=500)
    ai.call("mouse", action="down", button="right")
    assert value("mouse") == 2
    # Somebody takes the keys: the button isn't held any more, and nothing else gets in.
    press("=04")
    assert value("mouse") == 0, "still held"
    x = value("x")
    said = ai.call("pad", fails=True, buttons=["right"])
    assert "Somebody at the TV set" in said and value("x") == x, said
    time.sleep(5.2)
    ai.call("press", keys=["super+escape"])
    assert wait("mode 480p60"), "not to the shell"
    ai.call("wait", **{"for": "still"}, still_ms=500)
    assert "the shell" in ai.call("status")
    # No menu that hangs from the bar is covered by the sign, which is beside it. (Over a game that stands still QEMU shows neither.)
    ai.call("press", keys=["super+space"])
    # Those of Flyback and that of the game which is open, from whichever it begins with.
    for title in range(6):
        ai.call("wait", **{"for": "still"}, still_ms=300)
        assert signs(), f"no sign beside menu {title}"
        shutil.copy(ROOT / "target/qemu-mcp.ppm", ROOT / f"target/qemu-mcp-menu{title}.ppm")
        _, size, _, shown = (ROOT / "target/qemu-mcp.ppm").read_bytes().split(b"\n", 3)
        size = int(size.split()[0])
        menu, reds = ([i // 3 for i in range(0, len(shown), 3) if shown[i:i + 3] == colour] for colour in (b"\x1a\x12\x06", b"\xe0\x20\x20"))
        assert menu, f"no menu {title}"
        (left, right), (top, bottom) = ((min(all), max(all)) for all in ([i % size for i in menu], [i // size for i in menu]))
        assert not any(left <= i % size <= right and top <= i // size <= bottom for i in reds), f"the sign covers menu {title}"
        ai.call("press", keys=["right"])
    ai.call("press", keys=["escape", "escape"])
    ai.call("open", name="ONE")
    assert "a game" in ai.call("status")
    # The game alone starts from the beginning.
    ai.call("mouse", from_corner=True, dx=90, dy=30)
    assert value("x") == 90
    begun = wait.log().count("game in 240p60-256")
    ai.call("press", keys=["ctrl+alt+delete"], hold_ms=1000)
    assert wait("One: reset by Ctrl+Alt+Del") and wait("game in 240p60-256", begun + 1, timeout=30), "no reset"
    assert value("x") == start and "restart by" not in wait.log(), "not from the beginning"
    ai.call("open", name="shell")
    said = ai.call("run", command="run '/games/probe/Two (Disk 1 of 2).prb'")
    assert "Disk 1 of 2" in ai.call("status"), said
    ai.call("insert_disk", disk=2)
    ai.call("wait", **{"for": "still"}, still_ms=300)
    assert value("red") == 0x50
    assert "not found" in ai.call("insert_disk", fails=True, disk=3)
    assert "nothing that is open" in ai.call("open", fails=True, name="three")
    # The shell at the TV set has a line of a game that somebody else sent to the back: no picture, and it is still open.
    ai.call("open", name="shell")
    ai.call("type", text="clear; run one\n")
    assert wait("One goes on"), "not started at the TV set"
    ai.call("run", command="run '/games/probe/Two (Disk 1 of 2).prb'")
    ai.call("open", name="shell")
    ai.call("wait", **{"for": "still"}, still_ms=500)
    ai.call("screenshot")
    shown = ai.picture[2]
    assert not any(shown[i:i + 3] == b"\x40\x80\xc0" for i in range(0, len(shown), 3)), "a picture of the game"
    before = wait.log().count("One goes on")
    # Below it is the line of the one that came after it.
    ai.call("press", keys=["shift+up", "up", "Return"])
    assert wait("One goes on", before + 1), "its line doesn't lead to it"
    # Pictures without an end, for the longest turn in the log.
    count, begin = 0, time.monotonic()
    while time.monotonic() < begin + 5:
        ai.call("screenshot")
        count += 1
    print(f"mcp: {count / 5} pictures of a game a second")
    # Whether another PC may come in is for people only.
    ai.call("open", name="shell")
    ai.call("type", text="ssh pair\n")
    with concurrent.futures.ThreadPoolExecutor() as pool:
        first = pool.submit(other.run, "echo in")
        assert wait("asks to be let in", 2), "nobody asks"
        time.sleep(0.5)
        assert "only a person" in ai.call("press", fails=True, keys=["Return"])
        press("=4f", ENTER)
        assert first.result().returncode == 1
    ai.close()
    assert wait("control: over"), "it is never over"
    end = time.monotonic() + 5
    while signs():
        assert time.monotonic() < end, "the sign stays"


def test_mcp():
    fill_states(MCP_CARD)
    with tempfile.TemporaryDirectory() as folder:
        for name, colour in (("One", 0x40), ("Two (Disk 1 of 2)", 0x10), ("Two (Disk 2 of 2)", 0x50)):
            (game := pathlib.Path(folder, f"games/probe/{name}.prb")).parent.mkdir(parents=True, exist_ok=True)
            game.write_bytes(b"PRB1" + bytes([colour, 0x80, 0xc0, 0]))
        subprocess.run(["mcopy", "-s", "-i", f"{MCP_CARD}@@1048576", game.parent, "::games/"], check=True)
        me, other = ssh_test.Pc(folder, "me", 0), ssh_test.Pc(folder, "other", 0)
        log = run("mcp", "systems", "ready", functools.partial(mcp, me, other), ("-drive", f"if=sd,format=raw,file={MCP_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crashed" not in log
    check_card(MCP_CARD)


RECORD_CARD = ROOT / "target/test-record-card.img"
# What the device does by itself while it is recorded: start screen, shell, a game, another mode, and an interlaced one.
RECORD_SCRIPT = '''
until start
sleep 4
wake
until shell within 60
until still within 60
enter echo hello
until text hello within 20
until still
sleep 2
enter run one
until game one
sleep 3
pad right down 1.5
sleep 1
press super+escape
until shell
sleep 9
'''


def record(folder, me, qmp_path, wait, port):
    """Whole pictures and all of the sound, from the first picture after a restart on, and nobody else gets them."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    me.call(ssh_ports[port])
    press("=2c")
    assert wait("post: over", timeout=30), "the start was never told to its end"
    press(*typed("ssh pair"), ENTER)
    time.sleep(1)
    with concurrent.futures.ThreadPoolExecutor() as pool:
        first = pool.submit(me.run, "echo in")
        assert wait("asks to be let in", timeout=20), "nobody asks"
        time.sleep(0.7)
        press(ENTER)
        assert first.result().returncode == 0
    time.sleep(5)  # so long the keys are a person's
    # A recording starts for this PC only, and without the key of the stream there is nothing to be had.
    ask = lambda *question: subprocess.run(["ssh", *me.options, "-s", me.host, "record"], input=bytes(question), capture_output=True, timeout=20).stdout
    assert b"different versions" in ask(99, 1) and b"no sense" in ask(1, 9)
    ready = ask(1, 1)
    assert ready[:3] == b"\1" + (24199).to_bytes(2, "little") and len(ready) == 67, ready
    assert b"runs already" in ask(1, 1)
    with socket.create_connection(("127.0.0.1", record_ports[port]), timeout=10) as s:
        challenge = s.recv(100)
        s.sendall(bytes(16))
        try:
            more = s.recv(100)
        except ConnectionResetError:
            more = b""
        assert len(challenge) == 12 and not more, (challenge, more)
    assert wait("record: somebody without the key was here"), "anybody may listen"
    assert "recorded" in me.says("ssh"), "nobody says that somebody records"
    press(*typed("ssh off"), ENTER)
    assert wait("record: over: that PC isn't let in any more"), "it goes on for a PC that may not come in"
    press(*typed("ssh on"), ENTER)
    time.sleep(6)
    program = [ROOT / "target/release/flyback", "record", *me.options, "--port", str(record_ports[port]), me.host]
    script = pathlib.Path(folder, "script")
    script.write_text(RECORD_SCRIPT)
    recorder = subprocess.Popen([*program, f"{folder}/rec.mkv", "--restart", "--raw", "--keep", "--script", script], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        assert wait("flyback 0", 2, timeout=30), "no restart"
        assert wait("record: for the PC that asked before the start"), "the note is lost"
        assert wait(" is here, ", timeout=60), "the PC never came"
        shots, is_interlaced = [], False
        end = time.monotonic() + 240
        while recorder.poll() is None and not wait("record: ends", timeout=0.4):
            assert time.monotonic() < end, "it never ends"
            if not is_interlaced and wait("mode 480p60 after", timeout=0):
                # By a person, while the script sleeps: the fields of an interlaced one take turns. The menu key opens the menu of the game that
                # has just been left; the one beside it has the digits of the pages.
                is_interlaced = True
                time.sleep(2)
                press("mr1", "@0.3", "3o", "bb")
            screenshot(qmp_path, "qemu-record")
            head, data = (shot := (ROOT / "target/qemu-record.ppm").read_bytes()).split(b"\n255\n", 1)
            shots.append((head.split(b"\n")[1].decode().replace(" ", "x"), hashlib.sha256(data).digest()))
        said = recorder.communicate(timeout=240)[0]
    finally:
        recorder.kill()
    print(said)
    assert recorder.returncode == 0 and "exactly those of the device" in said and "script ended early" not in said, "not whole"
    # QEMU's clock and its sound are the same one: whatever is between them was lost on the way.
    assert abs(int(re.search(r"device's clock went (-?\d+) us", said)[1])) < 1000, "picture and sound drift apart"
    # Each picture of each mode, as ffmpeg has kept it.
    seen = collections.defaultdict(set)
    for file, size in re.findall(r"^(\S+\.mkv): (\d+x\d+)", said, re.M):
        width, height = map(int, size.split("x"))
        with subprocess.Popen(["ffmpeg", "-loglevel", "error", "-i", file, "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE) as ffmpeg:
            while len(picture := ffmpeg.stdout.read(width * height * 3)) == width * height * 3:
                seen[size].add(hashlib.sha256(picture).digest())
    results = [(size, digest in seen[size]) for size, digest in shots]
    # What the device had to drop can't be there; with a calm computer that is nearly nothing. It drops them in runs, and the more of them, the slower the
    # computer is when somebody looks: so the worst stretch counts. The last one may be over before its first picture.
    stretches = [int(lost) / int(all) for all, lost in re.findall(r"record: (\d+) pictures, \d+ packed in .*?, (\d+) dropped", wait.log()) if int(all)]
    missing = sum(not good for _, good in results)
    assert missing / len(results) <= max(stretches) + 0.1, f"{missing} of {len(results)} pictures differ from the screen, but at most {max(stretches):.0%} of a stretch were dropped"
    print("record:", {size: len(all) for size, all in seen.items()}, "pictures,", [f"{size}{'' if good else ' MISSING'}" for size, good in results])
    assert "720x480 interlaced" in said and "mode 480i60 after" in wait.log(), "no interlaced mode"
    # The same as a video: as long as the sound, and all modes in one.
    subprocess.run([ROOT / "target/release/flyback", "record", "--from", f"{folder}/rec.flyback", f"{folder}/all.mp4"], check=True, stdin=subprocess.DEVNULL, timeout=600)
    probe = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "stream=codec_name,pix_fmt,width,height,r_frame_rate,duration", "-of", "json", f"{folder}/all.mp4"], check=True, stdout=subprocess.PIPE).stdout
    video, sound = json.loads(probe)["streams"]
    assert (video["codec_name"], video["pix_fmt"], video["width"], video["height"], video["r_frame_rate"], sound["codec_name"]) == ("h264", "yuv420p", 1440, 1080, "60/1", "aac"), probe
    assert abs(float(video["duration"]) - float(sound["duration"])) < 0.05, probe
    shutil.copy(f"{folder}/all.mp4", ROOT / "target/test-record.mp4")
    return results


def test_record():
    fill_states(RECORD_CARD)
    with tempfile.TemporaryDirectory() as folder:
        (game := pathlib.Path(folder, "games/probe/One.prb")).parent.mkdir(parents=True)
        game.write_bytes(b"PRB1" + bytes([0x40, 0x80, 0xc0, 0]))
        # It would run ahead, but a recording gets the pictures that belong to the sound.
        (settings := pathlib.Path(folder, "saves/PROBE/PROBE.CFG")).parent.mkdir(parents=True)
        settings.write_text("run-ahead 2\n")
        subprocess.run(["mcopy", "-s", "-i", f"{RECORD_CARD}@@1048576", game.parent, "::games/"], check=True)
        subprocess.run(["mcopy", "-s", "-i", f"{RECORD_CARD}@@1048576", settings.parent.parent, "::"], check=True)
        results = []
        me = ssh_test.Pc(folder, "me", 0)
        log = run("record", "systems", "ready", lambda *a: results.extend(record(folder, me, *a)), ("-drive", f"if=sd,format=raw,file={RECORD_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crashed" not in log
    assert "run-ahead: 0 pictures, as somebody records" in log and not re.search(r"run-ahead: [12] pictures", log), "a recording of pictures that aren't there yet"
    check_card(RECORD_CARD)
    for size in ("720x480", "256x240"):
        assert any(good for s, good in results if s == size), f"no picture of {size} is as on the screen"


MODES_CARD = ROOT / "target/test-modes-card.img"


def game_modes(again, qmp_path, wait, port):
    """The mode made for a system is in the list of modes and has a geometry of its own, which stays when the power goes."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    _, ask = asker(wait, port)

    def until(what, good):
        end = time.monotonic() + 20
        while True:
            screenshot(qmp_path, "qemu-game-modes")
            _, size, _, data = (ROOT / "target/qemu-game-modes.ppm").read_bytes().split(b"\n", 3)
            width, height = map(int, size.split())
            if good(width, height, lambda x, y: tuple(b & 0xF0 for b in dot(data, y * width + x))):
                return
            assert time.monotonic() < end, f"{what}: {width}x{height}"
            time.sleep(0.2)

    # The sprite of the C64's game is black at 168, 145 of 384x272: in 320x288 32 pixels less at each side, 8 black lines more above.
    def cut(width, height, pixel):
        return (width, height) == (320, 288) and max(pixel(140, 157)) == 0 and max(pixel(5, 4)) == 0 and max(pixel(5, 10)) > 0 and max(pixel(5, 282)) == 0

    if again:
        assert wait("settings 1"), "the settings are gone"
        ask("start|/games/c64/Probe.prg", 'Ok("done")')
        assert wait("place C64 +2 +1"), "not where somebody has put it"
        return
    # Without a game, from the list: the one after the last preset.
    press("m1", "@0.3", "9", "@0.3", "b", "@0.3", "d", "@0.2", "o")
    until("on trial", lambda *a: a[:2] == (384, 272))
    press("b", "@0.3", "m")
    until("back", lambda *a: a[:2] == (720, 480))
    # In the game: its picture moves, that of the others doesn't.
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    until("the game's own mode", lambda *a: a[:2] == (384, 272))
    press("m", "@0.3", "<<", "@0.3", "G", "o", "@0.3", "rr", "d", "@0.3", "b", "@0.3", "m")
    assert wait("settings 1 saved", timeout=20), "not saved while a game runs"
    # Any other mode for a moment, with whole lines.
    press("m", "@0.3", "<<", "@0.3", "M", "o", "@0.3", "8", "@0.5", "o", "@0.3", "m")
    until("cut at the border", cut)
    quiet(asker(wait, port)[0])


def test_game_modes():
    fill_states(MODES_CARD)
    extra = ("-drive", f"if=sd,format=raw,file={MODES_CARD}")
    for again in (False, True):
        log = run("game modes again" if again else "game modes", "systems", "ready", functools.partial(game_modes, again), extra)
        assert "PANIC" not in log and "EXCEPTION" not in log
        check_card(MODES_CARD)


FIELDS_CARD = ROOT / "target/test-fields-card.img"


def interlace(qmp_path, wait, port):
    """A machine that makes two fields of a picture has a signal of two fields, as long as it does that, and each field of the signal shows the lines of its own one: its program marks them."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)
    counts = lambda: [wait.log().count(f"Laced makes {what} now") for what in ("two fields of a picture", "whole pictures")]

    def by(line, want):
        end = time.monotonic() + 60
        while not answered(line, want, timeout=2):
            assert time.monotonic() < end, f"{line}: never {want}"
            time.sleep(0.2)

    def seen(least):
        """What came to the screen in so many fields from now on."""
        line = "WORLD fields| = "
        ask("fields|", "Ok(")
        fields, end = [0] * 6, time.monotonic() + 120
        while fields[0] < least:
            assert time.monotonic() < end, f"only {fields[0]} fields"
            time.sleep(1)
            ask("fields|", "Ok(")
            last = wait.log().rsplit(line, 1)[1].split("\n", 1)[0]
            fields = [a + int(b) for a, b in zip(fields, re.findall(r"\d+", last))]
        return dict(zip(("fields", "wrong", "twice", "again", "left_out", "no_mark"), fields))

    def right(least=150):
        # The first ones may still be of what was before: a picture that a busy computer has nothing newer for stays for some fields.
        end = time.monotonic() + 20
        while True:
            time.sleep(1)
            ask("fields|", "Ok(")
            said = wait.log().rsplit("WORLD fields| = ", 1)[1].split("\n", 1)[0]
            if " 0 twice" in said or time.monotonic() > end:
                break
        now = seen(least)
        assert now["wrong"] == now["twice"] == now["no_mark"] == 0, now
        # A busy computer is late now and then.
        assert now["again"] < now["fields"] / 2, now

    def colours(size, places):
        """Whether the picture has this size, and at these places red or green."""
        screenshot(qmp_path, "qemu-interlace")
        _, now, _, data = (ROOT / "target/qemu-interlace.ppm").read_bytes().split(b"\n", 3)
        width, height = map(int, now.split())
        pixel = lambda x, y: dot(data, y * width + x, 2)
        return (width, height) == size and all((pixel(72, y)[0] > 200, pixel(72, y)[1] > 200) == (what == "red", what == "green") for y, what in places)

    def until(what, size, places=()):
        end = time.monotonic() + 60
        while not colours(size, places):
            assert time.monotonic() < end, what
            time.sleep(0.2)

    both = [(line, ("red", "green")[line % 2]) for line in range(80, 100)]
    ask("start|/games/amiga/Laced.adf", 'Ok("done")')
    assert wait("Laced makes two fields of a picture now", timeout=60), "the signal stays as it is"
    assert wait("mode 720x570i at 5"), "no signal with two fields"
    until("both fields", (720, 570), both)
    right(300)
    # A still has all lines, for whoever wants one.
    by("guest|", 'Ok("Some(Guest { title: \\"Laced\\", folder: \\"/amiga\\", frozen: false')
    assert "Some((720, 570))" in wait.log().rsplit("WORLD guest| = ", 1)[1].split("\n", 1)[0]
    # The menu, a state, and back in time.
    press("m", "@1.5", "m")
    right()
    ask("save|1|1", 'Ok("done")')
    right()
    press("[e3+4b", "@2", "]4b+e3")
    assert wait("back: "), "it doesn't go back"
    right()
    press("[e3+4e", "@2", "]4e+e3")
    assert wait("forward: "), "it doesn't go forward"
    right()
    press("m3", "@0.3", "1")
    right()
    assert counts() == [1, 0], "the signal has changed for that"
    # It is in the list of modes as the machine's own one, which it stays.
    press("m1", "@0.5")
    screenshot(qmp_path, "qemu-interlace-menu")
    press("b", "@0.3", "b", "@0.3")
    right()
    # The picture of later instead: its lines are in its own field, and the machine's are never seen between them.
    for value in (2, 3):
        ask(f"option|run-ahead|{value}", 'Ok("done")')
        assert wait(f"run-ahead: {value - 1} pictures"), "nothing is ahead"
        right()
    press("[e3+4b", "@2", "]4b+e3")
    assert wait("back: ", 2), "it doesn't go back from there"
    right()
    press("m", "@1.5", "m")
    right()
    ask("option|run-ahead|0", 'Ok("done")')
    assert wait("run-ahead: 0 pictures"), "still ahead"
    right()
    assert counts() == [1, 0], "the signal has changed for that"
    # Four pictures so and four so: no signal follows that.
    press("^right", "@6")
    assert counts() == [1, 0], "a storm"
    press("^", "@1")
    right()
    # Fire is held: whole pictures, and after it two fields again, but not as quickly.
    press("^a")
    assert wait("Laced makes whole pictures now", timeout=60), "it stays with two fields"
    until("whole pictures", (720, 285))
    press("^")
    assert wait("Laced makes two fields of a picture now", 2, timeout=90), "no second time"
    until("both fields again", (720, 570), both)
    right()
    # Nobody wants it: at once.
    ask("option|interlace|2", 'Ok("done")')
    assert wait("Laced makes whole pictures now", 2, timeout=30), "the option does nothing"
    until("one after the other", (720, 285))
    ask("options|", 'Ok("chips ocs | chip-memory 512k | slow-memory 512k | floppy normal | drives 1 | drive-sound as set (loud) | run-ahead as set (off) | interlace off | modem off")')
    ask("option|interlace|0", 'Ok("done")')
    assert wait("Laced makes two fields of a picture now", 3, timeout=30), "not back"
    until("both fields a third time", (720, 570), both)
    # The same for all games in the menu: the last row before "Reset to apply".
    for n, (word, said) in enumerate((("off", "Laced makes whole pictures now"), ("auto", "Laced makes two fields of a picture now"))):
        press("m", "@0.3", "SS", "o", "@0.3", "uuo", "@0.3")
        screenshot(qmp_path, "qemu-interlace-all")
        press("m")
        assert wait(said, 3 + n, timeout=30), f"{word} for all games does nothing"
        ask("options|", f'Ok("chips ocs | chip-memory 512k | slow-memory 512k | floppy normal | drives 1 | drive-sound as set (loud) | run-ahead as set (off) | interlace as set ({word}) | modem off")')
        until(word, *((720, 570), both) if n else ((720, 285),))
    # A mode that somebody has chosen stays: one with fields shows them, any other one only the upper ones while it stands.
    ask("mode|576i50", 'Ok("asked")')
    until("the standard's", (720, 576), [(line + 2, what) for line, what in both])
    right()
    press("m", "@0.5")
    ask("mode|288p50", 'Ok("asked")')
    until("without fields", (720, 288))
    press("m", "@2")
    assert sum(counts()) == 7, "somebody's mode was changed"
    # A screen without fields and without an effect has both at once.
    ask("mode|720p50", 'Ok("asked")')
    end = time.monotonic() + 60
    while True:
        screenshot(qmp_path, "qemu-interlace")
        _, now, _, data = (ROOT / "target/qemu-interlace.ppm").read_bytes().split(b"\n", 3)
        seen_there = [{dot(data, y * 1280 + x, 2) for x in range(1280)} for y in range(720)] if now == b"1280 720" else []
        kinds = "".join("r" if any(p[0] > 200 and p[1] < 60 for p in line) else "g" if any(p[0] < 60 and p[1] > 200 for p in line) else "-" for line in seen_there)
        if re.search("(rr?gg?){15}", kinds):
            break
        assert time.monotonic() < end, f"not both fields on a wide screen: {kinds}"
        time.sleep(0.2)
    # In the shell and back: at once with two fields.
    ask("mode|576i50", 'Ok("asked")')
    ask("freeze|", 'Ok("done")')
    until("the shell", (720, 480))
    ask("go on|", 'Ok("done")')
    until("on with two fields", (720, 570), both)
    assert sum(counts()) == 7, "it began with whole pictures"
    right()
    ask("end|", 'Ok("done")')
    until("the end", (720, 480))
    quiet(answered)


def test_interlace():
    fill_states(FIELDS_CARD)
    subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-emu-check", "--example", "laced", "--example", "harddisk"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as tmp:
        for name in ("laced", "harddisk"):
            subprocess.run([ROOT / f"target/release/examples/{name}", tmp], check=True, stdout=subprocess.DEVNULL)
        image = lambda *words: subprocess.run([words[0], "-i", f"{FIELDS_CARD}@@1048576", *words[1:]], check=True)
        image("mmd", "::roms/amiga", "::games/amiga")
        image("mcopy", pathlib.Path(tmp, "free.rom"), "::roms/amiga/")
        image("mcopy", pathlib.Path(tmp, "laced.adf"), "::games/amiga/Laced.adf")
    log = run("interlace", "systems", "ready", interlace, ("-drive", f"if=sd,format=raw,file={FIELDS_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crashed" not in log
    check_card(FIELDS_CARD)


CRASH_CARD = ROOT / "target/test-crash-card.img"
# How the made-up system crashes (crates/emu/src/probe.rs, `trouble`), and what is said about it.
CRASHES = {1: "made to (", 2: "it doesn't answer any more", 3: "made to (", 4: "it doesn't answer any more", 5: "out of stack, exception sync", 6: "memory allocation of ", 7: "made to (", 8: "made to (", 9: "made to (", 10: "out of stack, exception sync"}
# What only wrong machine code does: the guest can't, and everybody hears what it was.
CRASHES |= {
    11: "wrote to 0x21000100 (the kernel's memory), which isn't its own", 12: "read from 0x21000100 (the kernel's memory), which isn't its own",
    13: "wrote to 0x", 14: "read from 0x", 15: "jumped to 0x", 16: "jumped to 0x1234567890 (nowhere), which isn't code", 17: "jumped to 0x80002 (the program), which isn't code",
    18: "wrote to 0x", 19: "wrote to 0x14000000 (what it was told)", 20: "wrote to 0xfe200000 (a device)", 21: "used an instruction that is only for the kernel",
    22: "asked the kernel for something that there isn't", 23: "", 24: "wrote to 0x21000100 (the kernel's memory), which isn't its own",
    # Answers that can't be: a fault and a file of no kind, one that ends too early, any bytes.
    **dict.fromkeys((25, 26, 27, 30), "its answer makes no sense"),
}
# Those that need a second disk.
DISKS = (9, 27)


def crashes(qmp_path, wait, port):
    """Whatever a game does, the system goes on: files, the next game, and its own memory is whole."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    assert wait("a core that hangs can be stopped"), "cores can't be stopped"
    _, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    for kind, why in CRASHES.items():
        path = f"/games/probe/crash{kind} (Disk 1 of 2).prb" if kind in DISKS else f"/crash{kind}.prb"
        ask(f"start|{path}", "Err(Other(\"crashed: made to (" if kind == 8 else 'Ok("done")')
        if kind == 7:
            ask("read|/probe/memory", "Err(NoGuest)")
        elif kind == 25:
            ask("entry|/probe/boom", "Err(NoGuest)")
        elif kind == 26:
            ask("list|/probe/card", "Err(NoGuest)")
        elif kind in DISKS:
            ask("insert|1", 'Ok("done")')
        elif kind != 8:
            ask("read|/probe/video/red", 'Ok("2 \\"64')
            press("=40", "@0.1", "=40")
        # Two cores fight for the lock of the memory in the last one: 1 to 4 seconds in QEMU, now and then more than a game gets.
        slow = kind == 10 and wait("crash10 crashed: ", 1, 20) and wait("crash10 crashed: it doesn't answer any more", 1, 0.5)
        assert slow or wait(f"crash{kind} crashed: {why}", 1, 20), f"crash {kind} not seen"
        ask("guest|", 'Ok("None ')
        # Its last picture stays in the shell, up to a limit. Without it nothing may be left, see `kept`. The first key only ends the start screen.
        press("=2c", "@0.2", ENTER, *typed("clear"), ENTER, "@0.3")
        # Everybody else is still there.
        ask("list|/", 'Ok("')
        ask("start|/good.prb", 'Ok("done")')
        ask("read|/probe/video/red", 'Ok("2 \\"32')
    ask("freeze|", 'Ok("done")')
    ask("end|", 'Ok("done")')
    ask("guest|", 'Ok("None ')
    quiet(asker(wait, port)[0])


# Far too much sound, and a wrong byte in every answer: nobody can say what comes of that, but the kernel goes on.
ODD = (28, 29, 53, 68, 69)


def odd(_, wait, port):
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    ask("start|/crash28.prb", 'Ok("done")')
    press("=40", "@0.5", "=40")
    # Only left out: the game goes on.
    ask("read|/probe/video/red", 'Ok("2 \\"64')
    ask("end|", 'Ok("done")')
    # What one has left far down on its stack the next one doesn't find.
    for kind in (68, 69):
        ask(f"start|/crash{kind}.prb", 'Ok("done")')
        press("=40", "@0.5", "=40")
        ask("read|/probe/video/red", 'Ok("2 \\"64')
        ask("end|", 'Ok("done")')
    # It runs what it has written into its memory for code, and goes on.
    ask("start|/crash53.prb", 'Ok("done")')
    press("=40", "@0.5", "=40")
    ask("read|/probe/video/red", 'Ok("2 \\"64')
    ask("end|", 'Ok("done")')
    for _ in range(12):
        ask("start|/crash29.prb", "")
        press("=40", "@0.1", "=40")
        for line in ("list|/probe/card", "entry|/probe/boom", "read|/probe/video/red", "room|/probe", "list|/open", "read|/probe/memory"):
            ask(line, "")
        ask("freeze|", "")
        ask("end|", "")
        # The last pictures go, as in `crashes`.
        press("=2c", "@0.2", ENTER, *typed("clear"), ENTER, "@0.3")
        ask("start|/good.prb", 'Ok("done")')
        ask("read|/probe/video/red", 'Ok("2 \\"32')
        ask("list|/", 'Ok("')
    quiet(answered)


def leaves(_, wait, port):
    """Another kernel comes while a game hangs on all cores, in the middle of its room: they have to find the way out of there."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    _, ask = asker(wait, port)
    ask("start|/crash4.prb", 'Ok("done")')
    keys.press("127.0.0.1", "=40", "@0.1", "=40", port=port)
    assert update(port, "run", ROOT / "target/test.key", "systems").startswith("OK")
    assert wait("address 10.0.2.15/24", 2, 20), "the next kernel doesn't start"


def killed(qmp_path, wait, port):
    """Games are ended from outside: one that hangs, one behind the others, and one in front. None of them leaves a state."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def tasks():
        """The words of `ps` about each game, by its number."""
        ask("tasks|", "Ok(")
        line = wait.log().rsplit("WORLD tasks|", 1)[1].split("\n", 1)[0].replace('\\"', '"')
        games = {name: (int(n), state, int(memory or 0), int(spent or 0), int(share)) for n, name, state, memory, spent, share in re.findall(
            r'id: Some\((\d+)\), name: "([^"]*)", state: "(\w+)", memory: (?:Some\((\d+)\)|None), spent: (?:Some\((\d+)\)|None), share: (\d+)', line)}
        parts = {name: (state, int(spent), int(share)) for name, state, spent, share in re.findall(r'id: None, name: "(\w+)", state: "(\w+)", memory: [^,]*, spent: Some\((\d+)\), share: (\d+)', line)}
        return games, parts

    ask("start|/good.prb", 'Ok("done")')
    ask("write|/probe/video/red|0|50", 'Ok("done")')
    ask("end|", 'Ok("done")')
    quiet(answered)
    ask("start|/good.prb", 'Ok("done")')
    ask("read|/probe/video/red", 'Ok("2 \\"50')
    ask("write|/probe/video/red|0|99", 'Ok("done")')
    time.sleep(2.5)
    games, parts = tasks()
    number, state, memory, spent, share = games["good"]
    assert state == "running" and memory > 1000 and spent > 1000 and share > 0, games
    assert set(parts) == {"shell", "drawing", "sound", "network", "ssh", "usb", "bluetooth", "kernel"} and parts["drawing"][1] > 0, parts
    assert all(p[2] <= 1000 for p in parts.values()) and sum(p[2] for p in parts.values()) <= 1010, parts
    # The one in front: what it did since its state is lost, and the state stays.
    ask(f"kill||{number}", 'Ok("done")')
    ask("guest|", 'Ok("None ')
    ask("start|/good.prb", 'Ok("done")')
    ask("read|/probe/video/red", 'Ok("2 \\"50')
    # One that hangs: core 1 has to be stopped. Nobody hears of a crash.
    ask("start|/crash2.prb", 'Ok("done")')
    press("=40", "@0.1", "=40")
    assert wait("crash2 doesn't answer", 1, 20), "it doesn't hang"
    games, _ = tasks()
    assert games["crash2"][1] == "hangs" and games["good"][1] == "frozen", games
    ask(f"kill||{games['crash2'][0]}", 'Ok("done")')
    ask("crash|", 'Ok("None")')
    ask("guest|", 'Ok("None ')
    # One behind the others, by its name.
    ask("start|/crash3.prb", 'Ok("done")')
    ask("freeze|", 'Ok("done")')
    press("=2c", "@0.5", *typed("kill good"), ENTER)
    assert wait("good was killed behind the others"), "it is still there"
    games, _ = tasks()
    assert set(games) == {"crash3"} and games["crash3"][1] == "frozen", games
    ask("kill||4711", "Err(NoGuest)")
    ask("go on|", 'Ok("done")')
    ask("read|/probe/video/red", 'Ok("2 \\"64')
    # What is shown in the shell while a game is frozen there.
    ask("freeze|", 'Ok("done")')
    press("@0.5", *typed("clear; ps"), ENTER, "@1.5")
    screenshot(qmp_path, "qemu-ps")
    press(*typed("top"), ENTER, "@3")
    screenshot(qmp_path, "qemu-top")
    press("@0.2", *typed("q"), "@0.5", *typed("kill 9999"), ENTER)
    ask("end|", 'Ok("done")')
    quiet(answered)


def test_crashes():
    make_card(CRASH_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        for kind in (*CRASHES, *ODD, 0):
            path = pathlib.Path(tmp, f"crash{kind}.prb" if kind else "good.prb")
            path.write_bytes(b"PRB1" + bytes([0x40 if kind else 0x20, 0x80, 0xc0, kind]))
            subprocess.run(["mcopy", "-i", f"{CRASH_CARD}@@1048576", path, "::"], check=True)
        (disks := pathlib.Path(tmp, "games/probe")).mkdir(parents=True)
        for kind, n in itertools.product(DISKS, (1, 2)):
            pathlib.Path(disks, f"crash{kind} (Disk {n} of 2).prb").write_bytes(b"PRB1" + bytes([0x40, 0x80, 0xc0, kind]))
        subprocess.run(["mcopy", "-s", "-i", f"{CRASH_CARD}@@1048576", disks.parent, "::"], check=True)
    log = run("crashes", "systems", "ready", crashes, ("-drive", f"if=sd,format=raw,file={CRASH_CARD}"))
    assert "guests are kept in their rooms" in log, "guests have the kernel's rights"
    assert log.count("(a guest's room), which isn't its own") == 2 and "(a guest's room), which isn't code" in log and "(the program), which isn't its own" in log, "not for the right reason"
    assert "PANIC" not in log and "EXCEPTION" not in log and log.count("flyback 0") == 1 and "never came back" not in log, "not only the game"
    assert log.count(" of memory wiped") == len(CRASHES), log.count(" of memory wiped")
    # From the second one on the good game is open besides them.
    kept = [int(k) for k in re.findall(r"wiped, (\d+) KB are the kernel's", log)][1:]
    assert kept[-1] - kept[0] < 100, f"the kernel's memory grows with every crash: {kept} KB"
    check_card(CRASH_CARD)
    log = run("odd", "systems", "ready", odd, ("-drive", f"if=sd,format=raw,file={CRASH_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and log.count("flyback 0") == 1 and "crash28 crashed" not in log and "crash53 crashed" not in log, "not only the game"
    kept = [int(k) for k in re.findall(r"crash29 crashed.* wiped, (\d+) KB are the kernel's", log)][1:]
    assert len(kept) > 2, "nothing was damaged"
    # What was fetched before the damage was found is given back.
    assert kept[-1] - kept[0] < 100, f"the kernel's memory grows with every answer that is refused: {kept} KB"
    check_card(CRASH_CARD)
    log = run("killed", "systems", "ready", killed, ("-drive", f"if=sd,format=raw,file={CRASH_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and log.count("flyback 0") == 1, "not only the games"
    # The good one may be in the middle of a picture: then it is stopped there like the one that hangs.
    stopped = re.findall(r"game: (\w+) was stopped to end it: it doesn't answer any more", log)
    assert log.count(" was killed") == 3 and stopped.count("crash2") == 1 and set(stopped) <= {"crash2", "good"}, f"not killed as it should be: {stopped}"
    check_card(CRASH_CARD)
    log = run("leaves", "systems", "ready", leaves, ("-drive", f"if=sd,format=raw,file={CRASH_CARD}"))
    # Only then it was still hanging.
    assert "crash4 crashed" not in log and "PANIC" not in log and "EXCEPTION" not in log
    assert log.count("cores 2 and 3 help") == 2 and log.count("guests are kept in their rooms") == 2, "the next kernel doesn't get all cores"
    check_card(CRASH_CARD)


FILES_CARD = ROOT / "target/test-app-files-card.img"
# What an app from a file can't do either, with its own addresses.
APP_CRASHES = {kind: CRASHES[kind] for kind in (1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 16, 17, 19, 20, 21, 22, 24, 25, 26, 27, 30)} | {
    13: "wrote to 0x208002000 (nowhere), which isn't its own", 14: "read from 0x208002000 (nowhere), which isn't its own", 15: "jumped to 0x2004", 18: "wrote to 0x2000", 23: "",
    49: "wrote to 0x2002", 50: "jumped to 0x2002", 51: "read from 0x80000 (the program), which isn't its own", 52: "read from 0x60000000 (the kernel's), which isn't its own",
    # It has no memory for code.
    53: "jumped to 0x207ffffc0 (its data), which isn't code",
}


def app_sum(data):
    """As in crates/app."""
    all_ones = (1 << 64) - 1

    def step(h, v):
        h = (h ^ v) * 0x9e3779b97f4a7c15 & all_ones
        return (h << 29 | h >> 35) & all_ones

    def part(h, data):
        h = step(h, len(data))
        words = len(data) // 8
        for word in struct.unpack(f"<{words}Q", data[:words * 8]):
            h = step(h, word)
        for byte in data[words * 8:]:
            h = step(h, byte)
        return h

    return part(part(0, data[:48]), data[56:])


def bad_apps(good):
    """Files under the names of other apps, what starts them, and what a person is told."""
    whole = bytearray(good)
    whole[128:136] = b"VIEWER\0\0"
    whole[1000] ^= 1
    # One whose maker knows how to calculate the sum: a program of any bytes.
    noise = bytearray(good)
    noise[128:136] = b"PLAYER\0\0"
    code = struct.unpack_from("<I", noise, 16)[0]
    at = len(noise) - sum(struct.unpack_from("<3I", noise, 16))
    noise[at:at + code] = random.Random(7).randbytes(code)
    noise[48:56] = struct.pack("<Q", app_sum(noise))
    return {
        "weather": (good, "/apps/weather", "weather.app has another app in it"), "radio": (good[:-100], "/apps/radio", "radio.app is damaged: copy it again"),
        "viewer": (bytes(whole), "/a.png", "the app's file is damaged"), "player": (bytes(noise), "/a.mod", "crashed: "),
    }


def crash_apps(wait, ask, press):
    """Each ends the app, and nothing else."""
    for kind, why in APP_CRASHES.items():
        ask(f"start|{'/games/probe/' if kind in DISKS else '/'}crash{kind}{' (Disk 1 of 2)' if kind in DISKS else ''}.prb", "Err(Other(\"crashed: made to (" if kind == 8 else 'Ok("done")')
        if kind == 7:
            ask("read|/probe/memory", "Err(NoGuest)")
        elif kind == 25:
            ask("entry|/probe/boom", "Err(NoGuest)")
        elif kind == 26:
            ask("list|/probe/card", "Err(NoGuest)")
        elif kind in DISKS:
            ask("insert|1", 'Ok("done")')
        elif kind != 8:
            ask("read|/probe/video/red", 'Ok("2 \\"64')
            press("=40", "@0.1", "=40")
        assert wait(f"crash{kind} crashed: {why}", 1, 20), f"crash {kind} not seen"
        ask("guest|", 'Ok("None ')
        press("=2c", "@0.2", ENTER, *typed("clear"), ENTER, "@0.3")
        ask("list|/", 'Ok("')
        ask("read|/open/Probe/memory|0", 'Ok("64 ')


def app_files(_, wait, port):
    """Apps do what they should, and can hurt nobody, also those that are damaged."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    assert wait("a core that hangs can be stopped"), "cores can't be stopped"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def until_said(line, want):
        end = time.monotonic() + 30
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    ask("start|/apps/ringlet", 'Ok("done")')
    assert wait("Ringlet comes from a file, version 1.0"), "not the file"
    press("=28")
    until_said("read|/ringlet/game/level", 'Ok("1 \\"1')
    ask("write|/ringlet/game/pilot|0|1", 'Ok("done")')
    ask("freeze|", 'Ok("done")')
    ask("write|/ringlet/memory|0|\u0007", 'Ok("done")')
    # Damaged ones, and one of nothing but noise: a clear word, and the one that is open goes on.
    for _, path, why in bad_apps((ROOT / "target/apps/ringlet.app").read_bytes()).values():
        ask(f"start|{path}", f'Err(Other("{why}' if why else 'Ok("done")')
        ask("list|/", 'Ok("')
    ask("remarks|/apps", 'Ok("radio.app is damaged: copy it again | weather.app has another app in it | a2600.app, commands.app, https.app, mac.app, md.app, snes.app, spectrum.app, vectrex.app are missing: ')
    ask("remarks|/", 'Ok("")')
    # Four large rooms in 2 GB: the fifth one takes that of the one that was used longest ago. Ringlet has a small one and keeps it.
    for n in range(1, 6):
        ask(f"start|/p{n}.prb", 'Ok("done")')
        ask("read|/probe/video/red", f'Ok("2 \\"{20 + n}')
    assert wait("p1 makes room"), "no room was made"
    assert "Ringlet makes room" not in wait.log(), "it has a large room"
    ask("read|/open/p2/video/red", 'Ok("2 \\"22')
    # Cores 2 and 3 are there for a file as for others.
    ask("read|/open/p4/video/hands", 'Ok("1 \\"3')
    # And it goes back like others.
    ask("write|/probe/video/x|0|40", 'Ok("done")')
    time.sleep(2)
    ask("write|/probe/video/x|0|120", 'Ok("done")')
    time.sleep(1)
    press("[e3+4b")
    until_said("read|/probe/video/x", 'Ok("2 \\"40')
    press("]4b+e3")
    ask("start|/apps/ringlet", 'Ok("done")')
    ask("read|/ringlet/memory|0", 'Ok("64 \\"\\\\u{7}')
    # It goes on from its state.
    ask("start|/p1.prb", 'Ok("done")')
    ask("read|/probe/video/red", 'Ok("2 \\"21')
    assert wait("p2 makes room"), "no room was made"
    # Those that are content with a small room have their own.
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    ask("read|/open/p3/video/red", 'Ok("2 \\"23')
    crash_apps(wait, ask, press)
    ask("start|/p4.prb", 'Ok("done")')
    ask("read|/probe/video/red", 'Ok("2 \\"24')
    # One that makes code of its own runs it, in the memory that it has for that, and goes on.
    ask("start|/made.prb", 'Ok("done")')
    press("=40", "@0.5", "=40")
    ask("read|/probe/video/red", 'Ok("2 \\"64')
    # One with data of its own reads all of it: 5 MB, and no more than there is.
    ask("start|/own.prb", 'Ok("done")')
    press("=40", "@0.1", "=40")
    until_said("read|/probe/card/bytes", 'Ok("4 \\"5120')
    # Random numbers, twice: others the second time.
    ask("start|/noise.prb", 'Ok("done")')
    press("=40", "@0.1", "=40")
    until_said("read|/probe/card/files", 'Ok("1 \\"2')
    ask("read|/probe/card/bytes", 'Ok("2 ')
    assert int(re.findall(r"WORLD read\|/probe/card/bytes = Ok\(\"2 \\\"(\d+)", wait.log())[-1]) >= 28, "the same random numbers"
    # So does the PC, which translates its programs. It has 16 MB here, and a state brings all of it back.
    ask("start|/games/pc/Heavy.img", 'Ok("done")')
    assert wait("IBM PC 486 comes from a file"), "not the file"

    def said(line):
        ask(line, 'Ok("')
        return wait.log().rsplit(f"WORLD {line} = Ok(", 1)[1].split("\n", 1)[0]
    assert f"size: {16 << 20}" in said("entry|/pc/memory"), said("entry|/pc/memory")

    def screen():
        return [said(f"peek|/pc/memory|{0x20000 + 320 * y + 100}") for y in range(40, 160, 20)]
    before, end = screen(), time.monotonic() + 90
    while screen() == before:
        assert time.monotonic() < end, "the PC stands still"
    while "it has begun" not in wait.log().rsplit("play /games/pc/Heavy.img", 1)[1]:
        assert time.monotonic() < end + 90, "the PC never begins"
        time.sleep(0.2)
    ask(f"write|/pc/memory|{10 << 20}|still there", 'Ok("done")')
    # Standing still it is saved.
    ask("freeze|", 'Ok("done")')
    quiet(answered)
    ask("end|", 'Ok("done")')
    ask("start|/games/pc/Heavy.img", 'Ok("done")')
    ask(f"read|/pc/memory|{10 << 20}", 'Ok("64 \\"still there')
    # While it goes on it only waits for a copy, which becomes a file beside many pictures.
    for mb in 11, 12, 13:
        ask(f"write|/pc/memory|{mb << 20}|{mb} MB and more. |{1 << 16}", 'Ok("done")')
    states = wait.log().count("state Auto: ")
    ask("keep|", 'Ok("false')
    assert wait("state Auto: ", states + 1, 60), "never a file"
    quiet(answered)
    ask(f"write|/pc/memory|{10 << 20}|too late..", 'Ok("done")')
    ask("end|", 'Ok("done")')
    ask("start|/games/pc/Heavy.img", 'Ok("done")')
    # The end has made one more.
    ask(f"read|/pc/memory|{10 << 20}", 'Ok("64 \\"too late..')
    for mb in 11, 12, 13:
        ask(f"read|/pc/memory|{(mb << 20) + 0xFFFF0}", f'Ok("64 \\"{mb} MB and more. ')
    quiet(answered)


def one_gigabyte(_, wait, port):
    """Without large rooms: apps that say so run in those that the others have, and nobody else's file does."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    assert wait("a core that hangs can be stopped"), "cores can't be stopped"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    ask("one gigabyte|", 'Ok("done")')

    def until_said(line, want):
        end = time.monotonic() + 30
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"
    until_said("remarks|/apps", 'Ok("neogeo.app needs a Pi with 2 GB or more | radio.app')
    ask("start|/games/neogeo/none.zip", 'Err(Other("neogeo.app needs a Pi with 2 GB or more")')
    ask("start|/apps/ringlet", 'Ok("done")')
    assert wait("Ringlet comes from a file, version 1.0"), "not the file"
    ask("read|/ringlet/memory|0", 'Ok("64 \\"\\\\u{7}')
    # a.mod is the first song of that folder. Until the player has read the folder it says 1.
    for file, what, want in (("probe.xm", "player/song/number", "2"), ("large.bmp", "viewer/width", "1200")):
        ask(f"start|/{file}", 'Ok("done")')
        until_said(f"read|/{what}", f'Ok("{len(want)} \\"{want}')
        ask("end|", 'Ok("done")')
    # Beside another one, in the same rooms.
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    for n in range(1, 5):
        ask(f"start|/p{n}.prb", 'Ok("done")')
        ask("read|/probe/video/red", f'Ok("2 \\"{20 + n}')
        ask("read|/probe/video/hands", 'Ok("1 \\"3')
    ask("start|/apps/ringlet", 'Ok("done")')
    ask("read|/ringlet/memory|0", 'Ok("64 \\"\\\\u{7}')
    ask("read|/open/p4/video/red", 'Ok("2 \\"24')
    crash_apps(wait, ask, press)
    ask("start|/made.prb", 'Ok("done")')
    press("=40", "@0.5", "=40")
    ask("read|/probe/video/red", 'Ok("2 \\"64')
    ask("start|/own.prb", 'Ok("done")')
    press("=40", "@0.1", "=40")
    until_said("read|/probe/card/bytes", 'Ok("4 \\"5120')
    # The PC has less memory here, and starts anew: its state is of a machine with more.
    ask("start|/games/pc/Heavy.img", 'Ok("done")')
    assert wait("IBM PC 486 comes from a file"), "not the file"
    ask("entry|/pc/memory", f'Ok("Entry {{ name: \\"memory\\", kind: File, size: {8 << 20}')
    end = time.monotonic() + 180
    while "it has begun" not in wait.log().rsplit("play /games/pc/Heavy.img", 1)[1]:
        assert time.monotonic() < end, "the PC never begins"
        time.sleep(0.2)
    # With all of its memory in use its state still finds room.
    for mb in range(2, 8):
        ask(f"write|/pc/memory|{mb << 20}|{mb:02} MB and more. |{1 << 16}", 'Ok("done")')
    ask(f"write|/pc/memory|{7 << 20}|small room", 'Ok("done")')
    states = wait.log().count("state Auto: ")
    ask("keep|", 'Ok("false')
    assert wait("state Auto: ", states + 1, 60), "never a file"
    ask("freeze|", 'Ok("done")')
    quiet(answered)
    ask("end|", 'Ok("done")')
    ask("start|/games/pc/Heavy.img", 'Ok("done")')
    ask(f"read|/pc/memory|{7 << 20}", 'Ok("64 \\"small room')
    ask("read|/pc/memory|" + str((8 << 20) - 16), 'Ok("16 \\"07 MB and more. ')
    ask("end|", 'Ok("done")')
    # Another one where the PC has been before.
    ask("start|/games/c64/Disk.d64", 'Ok("done")')
    quiet(answered)


def other_flybacks(_, wait, port):
    """Apps that were made for another Flyback say so."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    assert wait("ringlet.app is for a newer Flyback: update Flyback"), "nobody says so after the start"
    ask("remarks|/apps", 'Ok("radio.app is no app | ringlet.app is for a newer Flyback: update Flyback | strange.app has another app in it | viewer.app is no app'
        ' | weather.app is for an older Flyback: copy the one of this Flyback into /apps | a2600.app, amiga.app, c64.app, commands.app, https.app, mac.app, md.app, neogeo.app, nes.app, pc.app, player.app, snes.app, spectrum.app, vectrex.app are missing: update Flyback again, or copy them into /apps")')
    # Each says why it doesn't run.
    for path in ("/apps/ringlet", "/apps/ringlet.app"):
        ask(f"start|{path}", 'Err(Other("ringlet.app is for a newer Flyback: update Flyback')
    ask("start|/apps/weather", 'Err(Other("weather.app is for an older Flyback: copy the one of this Flyback into /apps')
    ask("start|/apps/radio", 'Err(Other("radio.app is no app')
    ask("start|/a.png", 'Err(Other("viewer.app is no app')
    ask("start|/a.mod", 'Err(Other("player.app is missing: update Flyback again, or copy it into /apps')
    # Those that nobody knows.
    ask("start|/apps/strange.app", "Err(Other(\"this Flyback doesn't know the app strange.app")
    ask("start|/strange.app", "Err(Other(\"the file of an app has to be in /apps")
    for path in ("/apps/strange.app", "/apps/weather.app"):
        ask(f"remove|{path}", 'Ok("')
    ask("remarks|/apps", 'Ok("radio.app is no app | ringlet.app')
    # What an update has left out, until it is there.
    ask("write|/apps/left-out.txt|0|neogeo 9000000000", 'Ok("done")')
    ask("remarks|/apps", 'Ok("neogeo: the card had no room for the one of the last update. Make some, then update again | radio')
    ask("list|/apps", 'Ok("')
    assert "left-out" not in wait.log().rsplit("WORLD list|/apps", 1)[1]
    quiet(answered)


def without_files(_, wait, port):
    """The same card without the files: whatever somebody starts says what is missing."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    assert wait("apps: a2600.app, amiga.app, c64.app, commands.app, https.app, mac.app, md.app, neogeo.app, nes.app, pc.app, player.app, radio.app, ringlet.app, snes.app, spectrum.app, vectrex.app, viewer.app, weather.app are missing: update Flyback again, or copy them into /apps"), "nobody says so after the start"
    ask("remarks|/apps", 'Ok("a2600.app, amiga.app, c64.app, commands.app, https.app, mac.app, md.app, neogeo.app, nes.app, pc.app, player.app, radio.app, ringlet.app, snes.app, spectrum.app, vectrex.app, viewer.app, weather.app are missing: ')
    for path, name in (("/games/c64/Probe.prg", "c64"), ("/games/pc/Heavy.img", "pc"), ("/apps/radio", "radio"), ("/apps/weather", "weather"), ("/apps/ringlet", "ringlet"), ("/a.png", "viewer"), ("/a.mod", "player"), ("/games/neogeo/none.zip", "neogeo"), ("/games/mac/none.iso", "mac")):
        ask(f"start|{path}", f'Err(Other("{name}.app is missing: update Flyback again, or copy it into /apps')
    quiet(answered)


HTTPS_CARD = ROOT / "target/test-https-card.img"


# What the helper of the tests does when it is asked for these names (crates/https), and a word of the log.
HTTPS_CRASHES = {"crash": "it was told to crash", "wild": "0x21000000", "read": "0x14000000", "deep": "stack", "full": "memory", "hang": ""}


def https(server, qmp_path, wait, port):
    """Lines with TLS by the helper, what it refuses, and that it may crash as it likes."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    to = f"10.0.2.2:{server.server_address[1]}"
    # Without the time no certificate can be judged.
    ask(f"fetch|{to}|a.example|10", 'Ok("no https: nobody has told Flyback the time yet 0')
    ask(f"now|{int(time.time())}", "Ok")
    for n in (0, 10, 300_000):
        ask(f"fetch|{to}|a.example|{n}", f'Ok("ended {fake_tls.told(n)};')
    four = ", ".join(4 * [f"ended {fake_tls.told(70_000)}"])
    ask(f"fetch|{to}|a.example|70000|4", f'Ok("{four};')
    for name in ("expired.w.example", "stranger.w.example", "b.example"):
        ask(f"fetch|{to}|{name}|10", 'Ok("')
        said = wait.log().rsplit(f"WORLD fetch|{to}|{name}|10 = ", 1)[1].split("\n")[0]
        assert "ended" not in said and " 0 00000000;" in said and "helper" not in said, said
    # Each time it is loaded anew, and a game beside it notices nothing.
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    for n, (name, word) in enumerate(HTTPS_CRASHES.items(), 1):
        ask(f"fetch|{to}|{name}.example|10", 'Ok("the helper for https has crashed 0')
        assert wait("https: the helper is gone", n), name
        assert word in wait.log().rsplit("https: the helper is gone", 1)[1].split("\n")[0], f"{name}: not for the right reason"
        ask(f"fetch|{to}|a.example|5000", f'Ok("ended {fake_tls.told(5000)};')
        ask("guest|", 'Ok("Some')
    ask("turns|", "Ok")
    ask("end|", 'Ok("done")')
    # An app over the helper: a person, two servers one after the other, and what they say.
    web = fake_web.start()
    web.socket = fake_tls.context().wrap_socket(web.socket, server_side=True)
    ask(f"detour|10.0.2.2:{web.server_port}|a.example", "Ok")
    ask("start|/apps/weather", 'Ok("done")')

    def until_said(line, want):
        end = time.monotonic() + 40
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    until_said("guest|", 'Ok("Some')
    time.sleep(1)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    press(*"=05 @0.1 =08 @0.1 =15 @0.1 =0f @0.1 =0c @0.1 =11 @0.1 =28".split())
    until_said("passes|", 'Ok("? weather internet")')
    time.sleep(1)
    press("=51", "@0.3", "=28")
    end = time.monotonic() + 30
    while not web.web.asked:
        assert time.monotonic() < end, "the place was never asked for"
        time.sleep(0.2)
    time.sleep(1.5)
    press("=28")
    until_said("read|/weather/weather/sky", 'Ok("4 \\"Rain')
    assert [host for host, _ in web.web.asked] == ["geocoding-api.open-meteo.com", "api.open-meteo.com"], web.web.asked
    ask("end|", 'Ok("done")')
    web.shutdown()
    # A person in the shell: a file from a server that shows the right name, none from one whose certificate has expired.
    with tempfile.TemporaryDirectory() as folder:
        pathlib.Path(folder, "page").write_bytes(fake_tls.page(300_000))
        servers = []
        for name in ("good", "expired"):
            servers.append(http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(http.server.SimpleHTTPRequestHandler, directory=folder)))
            servers[-1].socket = fake_tls.context(name).wrap_socket(servers[-1].socket, server_side=True)
            threading.Thread(target=servers[-1].serve_forever, daemon=True).start()
        good, expired = (f"https://10.0.2.2:{s.server_port}/page" for s in servers)
        # Behind a game the first key only leads to the shell.
        press("=2c")
        time.sleep(1)
        press(*typed(f"mkdir -p /home; cd /home; curl -so page {good}; echo $? >codes; curl -s {expired}; echo $? >>codes; wget -qO none {expired}; echo $? >>codes"), "=28")
        until_said("read|/home/codes", 'Ok("7 ')
        for s in servers:
            s.shutdown()
    # Gemini: any certificate the first time, but nothing is sent to a server that shows another one later.
    capsule = fake_classics.Gemini(fake_tls.context("stranger"))
    at, says = f"10.0.2.2:{fake_classics.serve(capsule)}", sayer(port)
    for _ in range(2):
        assert "=> about.gmi About this place" in (said := says(f"gemini -p {at}")), said
    capsule.tls = fake_tls.context("expired")
    says(f"gemini -o none {at} || echo no")
    ask("read|/home/none", "Err(")
    assert len(capsule.said) == 2, capsule.said
    says("rm -f .gemini; echo")
    assert "About this place" in says(f"gemini -p {at}") and len(capsule.said) == 3, capsule.said
    time.sleep(4)
    quiet(answered)


def https_without(why, server, qmp_path, wait, port):
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    ask(f"now|{int(time.time())}", "Ok")
    ask(f"fetch|10.0.2.2:{server.server_address[1]}|a.example|10", f'Ok("no https: {why}')
    quiet(answered)


def test_https():
    fill_states(HTTPS_CARD)
    bring_app(HTTPS_CARD, "weather")
    # For gemini.
    add_commands(HTTPS_CARD)
    card, extra = f"{HTTPS_CARD}@@1048576", ("-drive", f"if=sd,format=raw,file={HTTPS_CARD}")
    helper = (ROOT / "target/apps-test/https.app").read_bytes()
    with tempfile.TemporaryDirectory() as tmp:
        server = fake_tls.start()
        (apps := pathlib.Path(tmp, "apps")).mkdir()
        damaged = bytearray(helper)
        damaged[len(damaged) // 2] ^= 1
        # Another number of the build is another program, and nobody knows whose.
        stranger = bytearray(helper)
        stranger[56] ^= 1
        stranger[48:56] = struct.pack("<Q", app_sum(stranger))
        for name, data, why in (("no helper", None, "https.app is missing: update Flyback again"), ("a damaged helper", damaged, "https.app: "), ("a helper cut off", helper[:300_000], ""),
                                ("a helper of others", stranger, "https.app came neither with this Flyback nor with an update"), ("https", helper, None)):
            if data:
                (apps / "https.app").write_bytes(data)
                subprocess.run(["mcopy", "-o", "-s", "-i", card, apps, "::"], check=True)
            log = run(name, "systems", "ready", functools.partial(https, server) if why is None else functools.partial(https_without, why, server), extra)
            assert "PANIC" not in log and "EXCEPTION" not in log and log.count("flyback 0") == 1, name
            check_card(HTTPS_CARD)
        server.shutdown()
        page, codes = (subprocess.run(["mtype", "-i", card, f"::home/{name}"], check=True, stdout=subprocess.PIPE).stdout for name in ("page", "codes"))
        assert page == fake_tls.page(300_000) and codes == b"0\n60\n5\n", f"{len(page)} bytes, {codes}"


def test_app_files():
    fill_states(FILES_CARD)
    card = f"{FILES_CARD}@@1048576"
    with tempfile.TemporaryDirectory() as tmp:
        (apps := pathlib.Path(tmp, "apps")).mkdir()
        for name in ("ringlet", "probe", "pc", "neogeo"):
            shutil.copy(ROOT / f"target/apps/{name}.app", apps)
        # Each four bytes are their number.
        own = b"".join(struct.pack("<I", n) for n in range((5 << 20) // 4 + 25))
        (apps / "probe.app").write_bytes(with_data((apps / "probe.app").read_bytes(), own))
        for name, (data, _, _) in bad_apps((apps / "ringlet.app").read_bytes()).items():
            (apps / f"{name}.app").write_bytes(data)
        subprocess.run(["mcopy", "-D", "o", "-s", "-i", card, apps, "::"], check=True)
        for name in ("a.png", "a.mod", "strange.app"):
            (path := pathlib.Path(tmp, name)).write_bytes(bytes(2000))
            subprocess.run(["mcopy", "-i", card, path, "::"], check=True)
        games = {f"p{n}": (20 + n, 0) for n in range(1, 6)} | {f"crash{kind}": (64, kind) for kind in APP_CRASHES} | {"made": (64, 56), "own": (64, 57), "noise": (64, 67)}
        for name, (red, kind) in games.items():
            (path := pathlib.Path(tmp, f"{name}.prb")).write_bytes(b"PRB1" + bytes([red, 0x80, 0xc0, kind]))
            subprocess.run(["mcopy", "-i", card, path, "::"], check=True)
        (pc := pathlib.Path(tmp, "pc")).mkdir()
        (pc / "Heavy.img").write_bytes((ROOT / "crates/pc/tests/heavy.bin").read_bytes().ljust(1 << 20, b"\0"))
        subprocess.run(["mcopy", "-s", "-i", card, pc, "::games/"], check=True)
        (neogeo := pathlib.Path(tmp, "neogeo")).mkdir()
        with zipfile.ZipFile(neogeo / "none.zip", "w") as file:
            file.writestr("none", b"nothing")
        subprocess.run(["mcopy", "-s", "-i", card, neogeo, "::games/"], check=True)
        (mac := pathlib.Path(tmp, "mac")).mkdir()
        (mac / "none.iso").write_bytes(bytes(2048))
        subprocess.run(["mcopy", "-s", "-i", card, mac, "::games/"], check=True)
        (disks := pathlib.Path(tmp, "probe")).mkdir()
        for kind, n in itertools.product(DISKS, (1, 2)):
            (disks / f"crash{kind} (Disk {n} of 2).prb").write_bytes(b"PRB1" + bytes([0x40, 0x80, 0xc0, kind]))
        subprocess.run(["mcopy", "-s", "-i", card, disks, "::games/"], check=True)
    extra = ("-drive", f"if=sd,format=raw,file={FILES_CARD}")
    log = run("app files", "systems", "ready", app_files, extra)
    assert "PANIC" not in log and "EXCEPTION" not in log and log.count("flyback 0") == 1 and "never came back" not in log, "not only the app"
    assert log.count(" of memory wiped") == len(APP_CRASHES) + 1, log.count(" of memory wiped")
    assert log.count("(its program or constants)") == 2 and log.count("(its data), which isn't code") == 3, "not for the right reason"
    check_card(FILES_CARD)
    bring_app(FILES_CARD, "player", "viewer")
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run([ROOT / "target/release/examples/player", "make", tmp], check=True)
        (picture := pathlib.Path(tmp, "large.bmp")).write_bytes(bitmap(1200, 900, (0xC0, 0, 0)))
        subprocess.run(["mcopy", "-i", card, pathlib.Path(tmp, "probe.xm"), picture, "::"], check=True)
    log = run("app files with 1 GB", "systems", "ready", one_gigabyte, extra)
    assert "PANIC" not in log and "EXCEPTION" not in log and log.count("flyback 0") == 1 and "never came back" not in log, "not only the app"
    assert log.count(" of memory wiped") == len(APP_CRASHES) and "makes room" in log, log.count(" of memory wiped")
    check_card(FILES_CARD)
    subprocess.run(["mdeltree", "-i", card, "::apps"], check=True)
    with tempfile.TemporaryDirectory() as tmp:
        (apps := pathlib.Path(tmp, "apps")).mkdir()
        good = (ROOT / "target/apps/ringlet.app").read_bytes()
        files = {"ringlet": good[:8] + struct.pack("<I", 1000) + good[12:], "weather": good[:8] + bytes(4) + good[12:], "radio": b"", "viewer": bytes((32 << 20) + 1), "strange": good}
        for name, data in files.items():
            (apps / f"{name}.app").write_bytes(data)
        subprocess.run(["mcopy", "-s", "-i", card, apps, "::"], check=True)
    log = run("apps for other Flybacks", "systems", "ready", other_flybacks, extra)
    assert "comes from a file" not in log, "one of them was taken"
    assert "PANIC" not in log and "EXCEPTION" not in log
    check_card(FILES_CARD)
    subprocess.run(["mdeltree", "-i", card, "::apps"], check=True)
    log = run("without app files", "systems", "ready", without_files, extra)
    assert "comes from a file" not in log and "PANIC" not in log and "EXCEPTION" not in log
    check_card(FILES_CARD)


OTHERS_CARD = ROOT / "target/test-others-card.img"
OTHERS = ROOT / "target/others"
# The app of docs/apps.md, and one that calls somebody again and again, on 6 lines if `lines` says so.
CALLER = """
    fn told(&mut self, wish: Wish, told: Told, flyback: &mut Flyback) {
        match (wish, told) {
            (Wish::Notes, Told::Notes(text)) => self.most = self.most.max(text.trim().parse().unwrap_or(0)),
            (Wish::Call { .. }, Told::Call(call)) => flyback.ask(Wish::Say { call, data: b"GET /v1/search?name=berlin HTTP/1.1\\r\\nHost: a.example\\r\\n\\r\\n".into() }),
            (Wish::Call { .. }, Told::Failed(why)) => self.says = why,
            // Not before it is open, and that takes as long as a person thinks.
            (Wish::Say { call, data }, Told::Said(0)) if self.pictures < 100_000 => flyback.ask(Wish::Say { call, data }),
            (Wish::Say { call, .. }, _) => flyback.ask(Wish::Take { call, len: flyback_app::PIECE }),
            (Wish::Take { call, .. }, Told::Taken(data, how)) => {
                if data.starts_with(b"HTTP/1.1 200") {
                    self.says = "heard".into();
                } else if let flyback_app::Calling::Failed(why) = how {
                    self.says = why;
                } else {
                    self.says = format!("{how:?}");
                    flyback.ask(Wish::Take { call, len: flyback_app::PIECE });
                }
            }
            (Wish::List(_), told) => self.says = format!("{told:?}"),
            _ => {}
        }
    }
"""


def app_of_others(name, *changes, text=()):
    """`flyback app new`, some changes, `flyback app build`: the file."""
    folder = OTHERS / name
    shutil.rmtree(folder, ignore_errors=True)
    tool = (ROOT / "target/release/flyback", "app")
    env = os.environ | {"CARGO_TARGET_DIR": str(OTHERS / "target"), "CARGO_NET_OFFLINE": "true"}
    subprocess.run([*tool, "new", name, "--local", ROOT / "crates/flyback-app"], cwd=OTHERS, check=True, stdout=subprocess.DEVNULL)
    for file, all_changes in (("src/main.rs", changes), ("app.txt", text)):
        words = (folder / file).read_text()
        for old, new in all_changes:
            assert old in words, old
            words = words.replace(old, new, 1)
        (folder / file).write_text(words)
    shutil.copy(ROOT / "scripts/app_test.png", folder / "picture.png")
    # The versions that are here: one that was published since can't be fetched, and shall not decide about our tests.
    shutil.copy(ROOT / "Cargo.lock", folder)
    subprocess.run([*tool, "build", name], cwd=OTHERS, env=env, check=True, stdout=subprocess.DEVNULL)
    return folder / f"{name}.app"


# An app that does with files what is written to its value `do`, and says in `says` what came of it.
KEEPER = """
    fn told(&mut self, wish: Wish, told: Told, _: &mut Flyback) {
        self.says = match (wish, told) {
            (Wish::Notes | Wish::Note(_), _) => return,
            (_, Told::Read(data)) if data.len() > 99 => format!("{} bytes, the last one {}", data.len(), data[data.len() - 1]),
            (_, Told::Read(data)) => String::from_utf8_lossy(&data).into(),
            (_, Told::Names(names)) => names.iter().map(|(n, size)| format!("{n}={size}")).collect::<Vec<_>>().join(" "),
            (_, Told::Failed(why)) => why,
            (_, told) => format!("{told:?}"),
        };
    }
"""
KEEPER_DO = """fn set_value(&mut self, _: &str, text: &str) -> bool {
        let words: Vec<&str> = text.trim().splitn(3, ' ').collect();
        let file = String::from(*words.get(1).unwrap_or(&""));
        let data = words.get(2).map_or(Vec::new(), |w| w.parse().map_or(w.as_bytes().to_vec(), |n| (0..n).map(|i: usize| (i / 7) as u8).collect()));
        self.says.clear();
        self.wants = Some(match words[0] {
            "names" => Wish::Names,
            "layout" => Wish::Layout,
            "list" => Wish::List(file),
            "read" => Wish::Read { file, from: 0, len: flyback_app::MOST },
            "save" => Wish::Save { file, data },
            "append" => Wish::Append { file, data },
            "remove" => Wish::Remove(file),
            _ => return false,
        });
        if true { return true; }
"""


def keeper():
    main = (ROOT / "examples/hello-app/src/main.rs").read_text()
    told = main[main.index("    fn told("):main.index("    /// Flyback keeps an app")]
    return app_of_others("keeper", (told, KEEPER.lstrip("\n") + "\n"), ("    held: bool,\n}", "    held: bool,\n    says: String,\n    wants: Option<Wish>,\n    wheel: i32,\n}"), ("held: false })", "held: false, says: String::new(), wants: None, wheel: 0 })"),
                         ("fn values(&mut self) -> Vec<(&'static str, String)> {\n", "fn values(&mut self) -> Vec<(&'static str, String)> {\n        if true { return [(\"do\", String::new()), (\"says\", self.says.clone()), (\"wheel\", format!(\"{}\", self.wheel))].into(); }\n"),
                         ("fn set_value(&mut self, name: &str, text: &str) -> bool {\n", KEEPER_DO), ('        name == "bounces" && text.parse().map(|n| self.bounces = n).is_ok()\n', "        false\n"),
                         ("        if input.keys.has(ESCAPE) {", "        self.wheel += input.mouse.wheel as i32;\n        self.wants.take().into_iter().for_each(|w| flyback.ask(w));\n        if input.keys.has(ESCAPE) {"),
                         text=(("title: Hello", "title: Keeper"), ("author: Somebody", "author: Somebody else\nuses: files\nendings: txt")))


def callers(version):
    main = (ROOT / "examples/hello-app/src/main.rs").read_text()
    told = main[main.index("    fn told("):main.index("    /// Flyback keeps an app")]
    return app_of_others("caller", (told, CALLER.lstrip("\n") + "\n"), ("    held: bool,\n}", "    held: bool,\n    says: String,\n}"), ("held: false })", "held: false, says: String::new() })"),
                         ("fn values(&mut self) -> Vec<(&'static str, String)> {\n", "fn values(&mut self) -> Vec<(&'static str, String)> {\n        if true { return [(\"says\", self.says.clone()), (\"call\", String::new()), (\"list\", String::new())].into(); }\n"),
                         ("fn set_value(&mut self, name: &str, text: &str) -> bool {\n", "fn set_value(&mut self, name: &str, text: &str) -> bool {\n        self.wants = match name { \"call\" => Some(Wish::Call { host: text.into(), port: 80 }), \"list\" => Some(Wish::List(text.into())), _ => None };\n        if true { return self.wants.is_some(); }\n"),
                         ("    held: bool,\n    says", "    held: bool,\n    wants: Option<Wish>,\n    says"), ("held: false, says", "held: false, wants: None, says"),
                         ("        if input.keys.has(ESCAPE) {", "        self.wants.take().into_iter().for_each(|w| flyback.ask(w));\n        if input.keys.has(ESCAPE) {"),
                         text=(("title: Hello", "title: Caller"), ("version: 0.1.0", f"version: {version}"), ("author: Somebody", "author: Nobody in particular\nuses: internet")))


def others(server, qmp_path, wait, port):
    """Apps from repositories of others: known by what they say of themselves, and asked for whatever they want."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)

    until_said = until_of(answered)

    def shell(*lines):
        for line in lines:
            press(*typed(line), ENTER)
            time.sleep(1.2)
    web = server.web
    web.asked.clear()
    ask(f"detour|10.0.2.2:{server.server_port}", "Ok")
    until_said("remarks|/apps", 'Ok("')
    ask("remarks|/apps", 'Ok("' + " | ".join(OTHERS_SAID) + ' | a2600.app, commands.app, https.app, ')
    ask("start|/apps/hello", 'Ok("done")')
    assert wait("/apps/hello.app: by others (\"Somebody\")"), "not by others"
    until_said("read|/hello/most", 'Ok("')
    time.sleep(2)
    screenshot(qmp_path, "qemu-others-hello")
    # It has only what it was given and what is its own, and that comes with the next step.
    ask("start|/apps/caller", 'Ok("done")')
    until_said("read|/caller/says", 'Ok("')
    ask("write|/caller/list|0|/music", 'Ok("done")')
    until_said("read|/caller/says", 'Ok("')
    until_said("read|/caller/says", 'Ok("45 \\"Failed')
    ask("write|/caller/call|0|a.example", 'Ok("done")')
    until_said("passes|", 'Ok("? caller internet")')
    time.sleep(3)
    # The question isn't in this picture: without the display's hardware what lies over a game that stands still isn't drawn.
    screenshot(qmp_path, "qemu-others-asks")
    assert not web.asked, "it went into the network without asking"
    press("=51", "@0.3", "=28")
    until_said("passes|", 'Ok("caller internet yes ')
    until_said("read|/caller/says", 'Ok("5 \\"heard')
    # This Ringlet came with an update, as the card says: it is Flyback's own, and nobody is asked who made it.
    ask("start|/apps/ringlet", 'Ok("done")')
    assert wait("Ringlet comes from a file"), "it doesn't start"
    assert "/apps/ringlet.app: by others" not in wait.log(), "taken for one by others"
    # One of Flyback's that came neither with this kernel nor with an update: it is asked, too, and doesn't get what the real one has noted.
    ask("start|/apps/weather", 'Ok("done")')
    assert wait("/apps/weather.app: by others (\"unknown\")"), "taken for Flyback's own"
    assert wait("weather.app came neither with this Flyback nor with an update"), "nobody says so"
    time.sleep(1)
    screenshot(qmp_path, "qemu-others-weather")
    press(*"=05 @0.1 =08 @0.1 =15 @0.1 =0f @0.1 =0c @0.1 =11 @0.1 =28".split())
    until_said("passes|", 'Ok("caller internet yes ')
    end = time.monotonic() + 20
    while "? weather internet" not in wait.log():
        assert time.monotonic() < end, "it isn't asked"
        answered("passes|", 'Ok("', timeout=1)
        time.sleep(0.3)
    press("=52", "@0.2", "=52", "@0.2", "=29")
    time.sleep(1)
    # In the shell.
    press("=2b+e3")
    time.sleep(1)
    shell("clear", "allow")
    time.sleep(1)
    screenshot(qmp_path, "qemu-others-allow")
    shell("clear", "ls /apps")
    time.sleep(1)
    screenshot(qmp_path, "qemu-others-apps")
    time.sleep(4)
    quiet(answered)


def doer(ask, until, app):
    """Has an app like `keeper` do something, and waits until it says this."""
    def do(what, want):
        ask(f"write|/{app}/do|0|{what}", 'Ok("done")')
        until(f"read|/{app}/says", f'Ok("{len(want)} \\"{want}\\"')
    return do


def others_files(qmp_path, wait, port):
    """What an app of others gets of the files: the one that it was given, its own folder, and the rest if a person says so."""
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)
    until = until_of(answered)

    do = doer(ask, until, "keeper")
    until("remarks|/apps", 'Ok("')
    # A file from the first day of this contract. It is never made anew: what people have made must run in every later Flyback.
    ask("start|/apps/first", 'Ok("done")')
    until("read|/first/says", 'Ok("')
    first = doer(ask, until, "first")
    first("layout", "Layout(German)")
    press("~0,0,0,-2", "~0,0,0,-1", "@0.3")
    until("read|/first/wheel", 'Ok("2 \\"-3')
    first("save ./a a text", "Written")
    first("append ./a , and more", "Written")
    first("read ./a", "a text, and more")
    first("list .", "a=16")
    first("remove ./a", "Written")
    first("read ./a", "not found")
    ask("start|/texts/a.txt", 'Ok("done")')
    until("read|/keeper/says", 'Ok("')
    do("read a.txt", "the first text")
    do("names", "a.txt=14")
    do("read b.txt", "no such file")
    do("layout", "Layout(German)")
    # Its own folder, which is there with the first file.
    do("list .", "")
    do("read ./x/one", "not found")
    do("save ./x/one one", "Written")
    do("append ./x/one +two", "Written")
    do("append ./x/new three", "Written")
    do("read ./x/one", "one+two")
    do("list .", "x/=0")
    do("list ./x", "new=5 one=7")
    do("save ./large 200000", "Written")
    do("append ./large 100001", "Written")
    do("read ./large", f"{256 << 10} bytes, the last one {((256 << 10) - 1 - 200000) // 7 & 0xFF}")
    do("save ./large 5000", "Written")
    do("read ./large", f"5000 bytes, the last one {4999 // 7 & 0xFF}")
    do("remove ./x", "not empty")
    do("remove ./x/new", "Written")
    do("read ./../caller/x", "no such file")
    # The rest a person has to allow.
    ask("write|/keeper/do|0|read /texts/b.txt", 'Ok("done")')
    end = time.monotonic() + 40
    while "? keeper files" not in wait.log():
        assert time.monotonic() < end, "it isn't asked"
        answered("passes|", 'Ok("', timeout=1)
        time.sleep(0.3)
    time.sleep(3)
    screenshot(qmp_path, "qemu-others-files")
    ask("read|/keeper/says", 'Ok("0 ')
    press("=51", "@0.3", "=28")
    until("read|/keeper/says", 'Ok("15 \\"the second text')
    do("names", "a.txt=14 b.txt=15")
    do("list /texts", "a.txt=14 b.txt=15 c.key=3")
    for closed in ("read /system/programs", "read /SYSTEM/programs", "read /home/apps/caller/x", "list /home/apps", "list /saves", "read /card/system/programs"):
        do(closed, "nobody gets to see this" if "card" not in closed else "not found")
    for closed in ("save /config.txt x", "save /new.txt x", "remove /apps/hello.app", "save /home/apps/caller/x x"):
        do(closed, "can't be changed")
    do("save /texts/more/d.txt four", "Written")
    do("read /texts/more/d.txt", "four")
    do("save a.txt changed", "Written")
    ask("write|/keeper/do|0|list /", 'Ok("done")')
    until("read|/keeper/says", 'Ok("')
    time.sleep(1)
    # Only the beginning of an answer is to be seen.
    ask("read|/keeper/says|40", 'Ok("')
    root = wait.log().rpartition("WORLD read|/keeper/says|40 = ")[2].splitlines()[0]
    assert "roms/=0 texts/=0" in root, root
    # What lies beside its file is as closed as elsewhere, but for the file itself. A short name may stand for something else.
    do("save /texts/NOTEST~1.TXT x", "can't be changed")
    ask("start|/notes.txt", 'Ok("done")')
    until("read|/keeper/says", 'Ok("')
    do("read notes.txt", "mine")
    do("save other.txt x", "can't be changed")
    do("save notes.txt yours", "Written")
    # It bounces on and on, and notes how often: QEMU would be stopped in the middle of that.
    ask("end|", 'Ok("done")')
    time.sleep(4)
    quiet(answered)


def until_of(answered):
    def until(line, want):
        end = time.monotonic() + 40
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"
    return until


def others_anew(server, qmp_path, wait, port):
    """A new version asks again; the old answer is worth nothing."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)
    server.web.asked.clear()
    ask(f"detour|10.0.2.2:{server.server_port}", "Ok")
    until_of(answered)("remarks|/apps", 'Ok("')
    ask("start|/apps/caller", 'Ok("done")')
    ask("write|/caller/call|0|a.example", 'Ok("done")')
    end = time.monotonic() + 40
    while not answered("passes|", 'Ok("caller internet yes ', timeout=1) or "? caller internet anew" not in wait.log():
        assert time.monotonic() < end, "it doesn't ask anew"
    time.sleep(1)
    screenshot(qmp_path, "qemu-others-anew")
    assert not server.web.asked, "it went into the network without asking"
    # Never.
    press("=51", "@0.3", "=51", "@0.3", "=28")
    end = time.monotonic() + 20
    # In whatever order they are kept.
    while not (answered("passes|", 'Ok("', timeout=1) and "caller internet no " in wait.log().rpartition("WORLD passes| = ")[2].splitlines()[0]):
        assert time.monotonic() < end, "the answer isn't kept"
    ask("end|", 'Ok("done")')
    time.sleep(4)
    quiet(answered)
    assert not server.web.asked, "it went into the network although it may not"


# Those on the card that can't be, by name.
OTHERS_SAID = ["ghost.app has another app in it", "radio.app is by others and has a name of Flyback's: it needs another one"]


def test_others():
    fill_states(OTHERS_CARD)
    card = f"{OTHERS_CARD}@@1048576"
    OTHERS.mkdir(exist_ok=True)
    hello, caller = app_of_others("hello"), callers("0.1.0").read_bytes()
    with tempfile.TemporaryDirectory() as tmp:
        (apps := pathlib.Path(tmp, "apps")).mkdir()
        shutil.copy(hello, apps)
        shutil.copy(hello, apps / "ghost.app")
        (apps / "caller.app").write_bytes(caller)
        shutil.copy(keeper(), apps)
        shutil.copy(ROOT / "crates/flyback-app/tests/files/first.app", apps)
        (texts := pathlib.Path(tmp, "texts")).mkdir()
        for name, text in {"a.txt": "the first text", "b.txt": "the second text", "c.key": "key"}.items():
            (texts / name).write_text(text)
        subprocess.run(["mcopy", "-s", "-i", card, texts, "::"], check=True)
        (notes := pathlib.Path(tmp, "notes.txt")).write_text("mine")
        subprocess.run(["mcopy", "-i", card, notes, "::"], check=True)
        # Another number of the build is another program.
        (apps / "weather.app").write_bytes(changed_app("weather", build=7))
        later = changed_app("ringlet", build=8000000000)
        (apps / "ringlet.app").write_bytes(later)
        (system := pathlib.Path(tmp, "system")).mkdir()
        (system / "programs").write_text(f"RINGLET {program_sum(later)}\n")
        subprocess.run(["mcopy", "-s", "-i", card, system, "::"], check=True)
        taken = bytearray(hello.read_bytes().replace(b"HELLO\0", b"RADIO\0").replace(b"name: hello\n", b"name: radio\n"))
        taken[48:56] = struct.pack("<Q", app_sum(taken))
        (apps / "radio.app").write_bytes(taken)
        subprocess.run(["mcopy", "-D", "o", "-s", "-i", card, apps, "::"], check=True)
    extra = ("-drive", f"if=sd,format=raw,file={OTHERS_CARD}")
    server = fake_web.start()
    log = run("others", "systems", "ready", functools.partial(others, server), extra)
    assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
    check_card(OTHERS_CARD)
    log = run("files of others", "systems", "ready", others_files, extra)
    assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
    check_card(OTHERS_CARD)
    content = lambda path: subprocess.run(["mtype", "-i", card, f"::{path}"], stdout=subprocess.PIPE, check=True).stdout
    assert (content("home/apps/keeper/x/one"), content("texts/a.txt"), content("texts/more/d.txt")) == (b"one+two", b"changed", b"four")
    assert b"keeper files yes " in content("system/permissions")
    assert ".beam-new" not in subprocess.run(["mdir", "-/", "-i", card, "::"], stdout=subprocess.PIPE, text=True, check=True).stdout.lower(), "something unfinished is left"
    new = callers("0.2.0")
    subprocess.run(["mcopy", "-o", "-i", card, new, "::apps/"], check=True)
    log = run("others anew", "systems", "ready", functools.partial(others_anew, server), extra)
    assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
    check_card(OTHERS_CARD)
    server.shutdown()


LINKS_CARD = ROOT / "target/test-links-card.img"


def reader():
    """scripts/links_app.rs as an app of others."""
    (OTHERS).mkdir(exist_ok=True)
    before = (ROOT / "examples/hello-app/src/main.rs").read_text()
    return app_of_others("reader", (before, (ROOT / "scripts/links_app.rs").read_text()), text=(("title: Hello", "title: Reader"), ("author: Somebody", "author: Somebody else\nuses: give colours\nopens: http https")))


def links(qmp_path, wait, port):
    """An app gets the words behind its name and links, hands files to Flyback, and none of that without a person."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)
    until = until_of(answered)
    do = doer(ask, until, "reader")
    heard = lambda words: until("read|/reader/heard", f'Ok("{len(words)} \\"{words}\\"')
    front = lambda: until("opened|", 'Ok("1 /open/Reader front')

    def shell(line):
        press(*typed(line), ENTER)
        time.sleep(1)

    until("remarks|/apps", 'Ok("')
    # The first key only ends the start screen.
    press("=2c")
    time.sleep(2)
    shell("reader hello you")
    heard("hello you")
    # It is open already: there is no second one, and it is in front again.
    press("=2b+e3")
    time.sleep(1)
    shell("reader again")
    heard("hello you|again")
    front()
    # And one that goes on from its state.
    press("=2b+e3")
    time.sleep(1)
    shell("stop reader")
    time.sleep(3)
    ask("opened|", 'Ok("")')
    shell("run reader third")
    heard("hello you|again|third")
    # A link: somebody says once who opens it.
    press("=2b+e3")
    time.sleep(1)
    shell("open https://example.org/a")
    question(ask, wait, "open https links from now on?")
    screenshot(qmp_path, "qemu-links-who")
    ask("read|/reader/heard", 'Ok("21 ')
    press("=28")
    heard("hello you|again|third|https://example.org/a")
    press("=2b+e3")
    time.sleep(1)
    shell("open http://example.org/b")
    heard("hello you|again|third|https://example.org/a|http://example.org/b")

    # What it hands over goes nowhere without a yes.
    until("opened|", 'Ok("')
    do("save ./load/Example.d64 174848", "Save")
    give = lambda what: ask(f"write|/reader/do|0|give {what}", 'Ok("done")')

    def says(what):
        until("read|/reader/says", f'Ok("{len(what)} \\"{what}\\"')
        # And the app is in front again.
        assert re.search(r"/open/Reader front", opened()), opened()

    def opened():
        ask("opened|", 'Ok("')
        return wait.log().rpartition("WORLD opened| = ")[2].splitlines()[0]

    def asked(words="Shall Flyback put it where files like it are?"):
        """The shell is in front and asks this. What is pressed in the first moment is still meant for the app."""
        question(ask, wait, words)
        time.sleep(1)

    give("./load/Example.d64 example.org")
    asked()
    screenshot(qmp_path, "qemu-links-give")
    ask("entry|/games/c64/Example.d64", "Err(NotFound")
    press("=4f", "@0.2", "=28")
    says("given /games/c64/Example.d64 false")
    ask("entry|/games/c64/Example.d64", "Ok(")
    do("list ./load", "Tune.xm=" + str((ROOT / "crates/intro/src/digital-rendezvous.xm").stat().st_size) + " unknown.qqq=3")
    # The same once more, and the other one stays.
    do("save ./load/Example.d64 1000", "Save")
    give('./load/Example.d64 a_"b')
    asked()
    press("=4f", "@0.2", "=28")
    asked("Example.d64 is there already. Replace it?")
    screenshot(qmp_path, "qemu-links-there")
    press("=4f", "@0.2", "=28")
    says("the person said no")
    # Whoever asks at once again isn't heard, also not after a new start.
    give("./load/Example.d64 x")
    until("read|/reader/says", 'Ok("')
    # 9 or 10 s.
    until("read|/reader/says", 'Ok("3')
    assert "the last one wasn't wanted: wait" in wait.log().rpartition("WORLD read|/reader/says = ")[2].splitlines()[0]
    time.sleep(10)
    # No is no.
    give("./load/Example.d64 x")
    asked()
    press("=4f", "@0.2", "=4f", "@0.2", "=28")
    says("the person said no")
    time.sleep(10)
    # Somebody presses on, as if the app were still there, and then goes back to it. The question is there when they come again.
    # The question is deaf for 0.7 s, so this looks at the log alone, for the shell's mode: asking the guest takes longer where many tests run.
    aside = lambda: wait.log().count("mode 480p60 after")
    before, end = aside(), time.monotonic() + 30
    give("./load/Example.d64 x")
    while aside() == before:
        assert time.monotonic() < end, "the app is still in front"
        time.sleep(0.02)
    press("=28", "=28", "[e3", "=29", "]e3")
    until("guest|", 'Ok("Some(Guest { title: \\"Reader\\", folder: \\"/reader\\", frozen: false')
    ask("question|", 'Ok("none")')
    time.sleep(3)
    press("[e3", "=29", "]e3")
    asked()
    # Back once more, and nobody answers: the app hears that after a while (a few minutes, in kernels for tests 15 s), and nobody is asked any more.
    press("[e3", "=29", "]e3")
    says("nobody has answered")
    press("[e3", "=29", "]e3")
    time.sleep(3)
    # And nobody is thrown back into the app.
    ask("guest|", 'Ok("Some(Guest { title: \\"Reader\\", folder: \\"/reader\\", frozen: true')
    ask("question|", 'Ok("none")')
    ask("entry|/home/apps/reader/load/Example.d64", "Ok(")
    press("[e3", "=29", "]e3")
    time.sleep(8)
    # Files that nobody can hand over.
    for what in ("../caller/x", "./../caller/x", "/config.txt", "Tune.xm", ".", "./load/TUNE~1.XM"):
        do(f"give {what} x", "only files of its own folder can be handed over" if not what.startswith("./load") else "no such file")
    do("give ./load x", "no such file")
    do("give ./none x", "not found")
    give("./load/unknown.qqq x")
    asked()
    press("=28")
    says("Flyback doesn't know what to do with unknown.qqq")
    time.sleep(10)
    # Yes, and start it: the app hears it when it is back.
    do("save ./load/Example.d64 174848", "Save")
    give("./load/Example.d64 example.org")
    asked()
    press("=28")
    asked("Example.d64 is there already. Replace it?")
    press("=28")
    end = time.monotonic() + 40
    while "/open/Example front" not in opened():
        assert time.monotonic() < end, opened()
        time.sleep(0.5)
    ask("entry|/games/c64/Example.d64", "Ok(")
    shut = re.search(r"(\d+) /open/Reader", opened())
    ask(f"bring|{shut[1]}", 'Ok("done")')
    says("given /games/c64/Example.d64 true")
    do("list ./load", "Tune.xm=" + str((ROOT / "crates/intro/src/digital-rendezvous.xm").stat().st_size) + " unknown.qqq=3")
    ask("write|/reader/do|0|knows", 'Ok("done")')
    until("read|/reader/says", 'Ok("')
    time.sleep(0.5)
    ask("read|/reader/says", 'Ok("')
    knows = wait.log().rpartition("WORLD read|/reader/says = ")[2].splitlines()[0]
    assert "knows " in knows, knows
    ask("write|/reader/do|0|colours", 'Ok("done")')
    until("read|/reader/says", 'Ok("')
    time.sleep(1)
    screenshot(qmp_path, "qemu-links-colours")
    time.sleep(3)
    quiet(answered)


def test_links():
    fill_states(LINKS_CARD)
    add_commands(LINKS_CARD)
    card = f"{LINKS_CARD}@@1048576"
    with tempfile.TemporaryDirectory() as tmp:
        (apps := pathlib.Path(tmp, "apps")).mkdir()
        shutil.copy(reader(), apps)
        (load := pathlib.Path(tmp, "home/apps/reader/load")).mkdir(parents=True)
        shutil.copy(ROOT / "crates/intro/src/digital-rendezvous.xm", load / "Tune.xm")
        (load / "unknown.qqq").write_text("abc")
        subprocess.run(["mcopy", "-s", "-D", "s", "-i", card, apps, pathlib.Path(tmp, "home"), "::"], check=True)
    log = run("links", "systems", "ready", links, ("-drive", f"if=sd,format=raw,file={LINKS_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log
    check_card(LINKS_CARD)
    kept = subprocess.run(["mtype", "-i", card, "::system/permissions"], stdout=subprocess.PIPE, check=True).stdout
    assert b"open https reader" in kept and b"open http reader" in kept, kept


HOSTILE_CARD = ROOT / "target/test-hostile-card.img"
WHOLE_CARD = ROOT / "target/test-whole-card.img"
# Those that don't crash but hurt (probe.rs), and what they do.
HOSTILE = {
    31: "a second for every answer", 32: "writes on all cores", 33: "reads on all cores", 34: "zeroes on all cores", 35: "locks on all cores", 36: "barriers on all cores",
    37: "the largest answers", 38: "asks for names", 39: "asks for files", 40: "50 ms a picture", 41: "4.6 s a picture", 42: "other modes", 43: "other sizes", 44: "takes its whole room",
    45: "hangs while it is saved", 46: "hangs when somebody looks", 47: "a long folder", 48: "options that change",
    55: "empties the caches on all cores",
}
# Longest turn of the main loop, in ms. On a Pi it is a few. What waits for a guest takes 1000.
MOST_TURN = 300


class Waits:
    """How long the computer kept a thread of this QEMU from a processor: for the kernel in it time goes on meanwhile, and on a busy computer that
    may be half a second. Any thread counts: the one of core 0 may wait for a lock that another one has."""

    def __init__(self, qmp_path):
        pid = next(qemu.pid for qemu, folder in running.items() if folder == os.path.dirname(qmp_path))
        self.seen, self.since = [], time.monotonic()
        self.process = subprocess.Popen([sys.executable, ROOT / "scripts/qemu_waits.py", str(pid)], stdout=subprocess.PIPE, text=True)
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.process.stdout:
            at, ms, *what = line.split()
            self.seen.append((float(at), float(ms), bool(what)))
        self.process.wait()

    def longest(self):
        """Of those since the last call, in ms, and the longest for a disk."""
        time.sleep(0.05)
        since, self.since = self.since, time.monotonic()
        return [max((ms for at, ms, is_disk in list(self.seen) if at >= since and is_disk == of_disk), default=0) for of_disk in (False, True)]


def turns(wait, ask, waits):
    """The longest turn of the main loop since the last call, in ms, and the whole answer. What the computer may have added to it doesn't count: the
    longest wait for a processor or for its disk in that time."""
    all_said = lambda: re.findall(r'WORLD turns\| = Ok\("(\d+) us(.*?)"\)', wait.log())
    before = len(all_said())
    ask("turns|", 'Ok("')
    # The rest of the line may still be on its way.
    end = time.monotonic() + 10
    while len(all_said()) == before:
        assert time.monotonic() < end, "half a line in the log"
        time.sleep(0.02)
    said = all_said()[before]
    away, disk = waits.longest()
    return int(said[0]) / 1000 - max(away, disk), f"{said[0]} us{said[1]}" + (f", QEMU had no processor for {away:.0f} ms" if away else "") + (f", waited {disk:.0f} ms for a disk" if disk else "")


def hostile(qmp_path, wait, port):
    """However badly a game behaves, the main loop goes on, and so do keys, files and the shell."""
    waits = Waits(qmp_path)
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    ask("start|/good.prb", 'Ok("done")')

    def one(kind, what):
        ask(f"start|/hurt{kind}.prb", 'Ok("done")')
        press("=40", "@0.2", "=40")
        turns(wait, ask, waits)
        time.sleep(1.5)
        playing, all_playing = turns(wait, ask, waits)
        ask("count|/probe", "Err(NoGuest)" if kind == 46 else 'Ok("')
        ask("list|/", 'Ok("')
        looking, all_looking = turns(wait, ask, waits)
        # What a person is told.
        if kind == 40:
            assert wait("hurt40 is too slow", 1, 20), "too slow, and nobody says so"
        if kind == 41:
            assert wait("hurt41 doesn't answer", 1, 20), "nobody says who is waited for"
        # To the shell and back by the keys, and away while it works.
        begin = time.monotonic()
        press("=2b+e3")
        ask("guest|", 'Ok("')
        press("=2b+e3")
        ask("freeze|", "")  # it may have been stopped
        ask("read|/open/good/video/red", 'Ok("2 \\"32')
        frozen, all_frozen = turns(wait, ask, waits)
        ask("start|/good.prb", 'Ok("done")')
        ask("read|/probe/video/red", 'Ok("2 \\"32')
        switched, all_switched = turns(wait, ask, waits)
        seconds = time.monotonic() - begin
        print(f"HOSTILE {kind} {what}: playing {all_playing}; looking {all_looking}; frozen {all_frozen}; switched {all_switched}; {seconds:.1f} s for leaving", flush=True)
        assert seconds < 30, f"{kind} {what}: {seconds:.1f} s until another game runs"
        # Out of memory, so that every kind meets the same.
        ask("opened|", 'Ok("')
        for number in re.findall(rf"(\d+) \S*hurt{kind}\b", re.findall(r"WORLD opened\| = .*", wait.log())[-1]):
            ask(f"shut|{number}", 'Ok("done")')
        return max(playing, looking, frozen, switched)

    for kind, what in HOSTILE.items():
        # A busy computer may keep QEMU waiting more than once in a turn, and only the longest of these waits is known: a game that really holds the main loop
        # up does so each time.
        assert any(one(kind, what) < MOST_TURN for _ in range(3)), f"{kind} {what}: the main loop waited"
    quiet(answered)


def test_hostile():
    make_card(HOSTILE_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        for kind in (*HOSTILE, 0):
            path = pathlib.Path(tmp, f"hurt{kind}.prb" if kind else "good.prb")
            path.write_bytes(b"PRB1" + bytes([0x40 if kind else 0x20, 0x80, 0xc0, kind]))
            subprocess.run(["mcopy", "-i", f"{HOSTILE_CARD}@@1048576", path, "::"], check=True)
        (path := pathlib.Path(tmp, "large.prb")).write_bytes(bytes(300_000))
        subprocess.run(["mcopy", "-i", f"{HOSTILE_CARD}@@1048576", path, "::"], check=True)
    log = run("hostile", "systems", "ready", hostile, ("-drive", f"if=sd,format=raw,file={HOSTILE_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and log.count("flyback 0") == 1 and "never came back" not in log, "not only the game"
    assert "good is too slow" not in log, "a good game is called slow"
    check_card(HOSTILE_CARD)


def whole(found, _, wait, port):
    """What is on the screen is one picture of the machine, also if it makes the next ones while that one is drawn."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    ask("start|/colours.prb", 'Ok("done")')
    press("=40", "@0.2", "=40")
    # As many lines as there are, which takes longest.
    for name in ("288p50", "720p50"):
        before = wait.log().count(f"\nmode {name} after")
        ask(f"mode|{name}", 'Ok("asked")')
        assert wait(f"\nmode {name} after", before + 1), f"no {name}"
        for what, begins, ends in ("at its pace", (), ()), ("fast", ("[e3+4e",), ("]4e+e3",)):
            press(*begins)
            time.sleep(0.5)
            ask("colours|on", 'Ok("')
            time.sleep(4)
            ask("colours|", 'Ok("')
            drawn, mixed = map(int, re.findall(r'WORLD colours\| = Ok\("(\d+) drawn, (\d+) mixed', wait.log())[-1])
            press(*ends)
            print(f"WHOLE {name} {what}: {drawn} drawn, {mixed} mixed", flush=True)
            found.append((name, what, drawn, mixed))
    quiet(answered)


def test_whole():
    make_card(WHOLE_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (path := pathlib.Path(tmp, "colours.prb")).write_bytes(b"PRB1" + bytes([0xFF, 0, 0, 66]))
        subprocess.run(["mcopy", "-i", f"{WHOLE_CARD}@@1048576", path, "::"], check=True)
    log = run("whole pictures", "systems", "ready", functools.partial(whole, found := []), ("-drive", f"if=sd,format=raw,file={WHOLE_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log
    assert all(drawn > 20 for *_, drawn, _ in found), f"hardly any pictures: {found}"
    assert not any(mixed for *_, mixed in found), f"parts of two pictures: {found}"
    check_card(WHOLE_CARD)


def switching(qmp_path, wait, port):
    """The mode changes while music plays and while a game runs, also in the middle of another change: nothing else stands still."""
    waits = Waits(qmp_path)
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    names = ("240p60", "576i50", "720p50", "240p60-256", "480i60", "288p50", "480p60")

    def change(what):
        # The made-up firmware takes 60 ms for an answer.
        turns(wait, ask, waits)
        for name in names:
            before = wait.log().count(f"\nmode {name} after")
            ask(f"mode|{name}", 'Ok("asked")')
            assert wait(f"\nmode {name} after", before + 1), f"no {name}"
        longest, said = turns(wait, ask, waits)
        print(f"SWITCHING {what}: {said}", flush=True)
        assert longest < MOST_TURN, f"{what}: the main loop waited"
        # Before the last one is there the next one comes.
        ends = len(re.findall(r"^mode \S+ after", wait.log(), re.M))
        for name in names * 2:
            ask(f"mode|{name}", 'Ok("asked")')
        end = time.monotonic() + 10
        while True:
            time.sleep(0.3)
            screenshot(qmp_path, "qemu-switching")
            size = (ROOT / "target/qemu-switching.ppm").read_bytes().split(maxsplit=3)[1:3]
            last = re.findall(r"^mode (\S+) after", wait.log(), re.M)[-1]
            if size == [b"720", b"480"] and last == names[-1]:
                break
            assert time.monotonic() < end, f"{what}: it ends with {size} and {last}"
        print(f"SWITCHING {what}: {len(re.findall(r'^mode .* after', wait.log(), re.M)) - ends} of {2 * len(names)} were seen", flush=True)

    change("the start screen with its music")
    ask("start|/good.prb", 'Ok("done")')
    frame = lambda: int(re.findall(r"frame: (\d+)", re.findall(r"WORLD guest\|.*", wait.log())[-1])[0])
    ask("guest|", 'Ok("Some')
    first, begin = frame(), time.monotonic()
    change("a game")
    ask("guest|", 'Ok("Some')
    pictures, seconds = frame() - first, time.monotonic() - begin
    print(f"SWITCHING {pictures} pictures of the game in {seconds:.1f} s", flush=True)
    assert pictures > 25 * seconds, "the game stood still"
    # To the shell and back faster than the mode can follow.
    for _ in range(9):
        press("=2b+e3")
    ask("guest|", 'Ok("Some')
    ask("end|", 'Ok("done")')
    ask("list|/", 'Ok("')


def test_switching():
    make_card(SWITCH_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        (path := pathlib.Path(tmp, "good.prb")).write_bytes(b"PRB1\x20\x80\xc0\0")
        subprocess.run(["mcopy", "-i", f"{SWITCH_CARD}@@1048576", path, "::"], check=True)
    log = run("switching", "systems", "ready", switching, ("-drive", f"if=sd,format=raw,file={SWITCH_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and log.count("flyback 0") == 1


SWITCH_CARD = ROOT / "target/test-switch-card.img"
OPEN_CARD = ROOT / "target/test-open-card.img"
BEHIND = 8


def several(_, wait, port):
    """Ten games open, eight of them in memory. Whatever happens to one of them, the others don't notice."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    assert wait("a core that hangs can be stopped"), "cores can't be stopped"
    answered, ask = asker(wait, port)
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    ask("opened|", 'Ok("")')
    ask("list|/open", 'Ok("")')

    def red(name, value):
        ask(f"read|/open/{name}/video/red", f'Ok("{len(str(value))} \\"{value}')

    for n in range(4):
        ask(f"start|/G{n}.prb", 'Ok("done")')
        red(f"G{n}", 20 + n)
    # Those behind can be looked into and changed, too.
    red("G0", 20)
    ask("write|/open/G1/video/red|0|77", 'Ok("done")')
    ask("write|/open/G3/video/red|0|88", 'Ok("done")')
    ask("read|/probe/video/red", 'Ok("2 \\"88')
    # The same file again is the same game.
    ask("start|/G0.prb", 'Ok("done")')
    ask("start|/G3.prb", 'Ok("done")')
    red("G3", 88)
    for n in range(4, 10):
        ask(f"start|/G{n}.prb", 'Ok("done")')
    assert wait("G1 makes room") and wait("G2 makes room"), "no room was made"
    ask("read|/open/G1/video/red", "Err(Other(\"G1 is on the card")
    ask("list|/open/G1", 'Ok("states:Folder:0")')
    # A state in a place while another one plays: of one that had to make room, and of one that is still in memory.
    ask("save|3|6", 'Ok("done")')
    ask("entry|/open/G2/states/6", 'Ok("Entry { name: \\"6, ')
    ask("save|4|2", 'Ok("done")')
    ask("write|/open/G3/video/red|0|89", 'Ok("done")')
    # It is loaded again, with what was changed behind the others; another one makes room for it.
    ask("bring|2", 'Ok("done")')
    red("G1", 77)
    assert wait("G0 makes room"), "no room was made"
    red("G9", 29)
    ask("shut|10", 'Ok("done")')
    ask("read|/open/G9/video/red", "Err(NotFound)")
    ask("bring|10", "Err(NoGuest)")
    # One that crashes behind the others, because somebody looks into it: the one in front goes on.
    # Several times, as it may happen while that one waits for its next picture, or has one that nobody has fetched yet.
    for n in range(BEHIND):
        ask("start|/crash7.prb", 'Ok("done")')
        ask("bring|2", 'Ok("done")')
        ask("read|/open/crash7/memory", "Err(NoGuest)")
        assert wait("crash7 crashed behind the others: made to (", n + 1), "crash not seen"
        red("G1", 77)
    ask("guest|", 'Ok("Some(Guest { title: \\"G1\\", folder: \\"/probe\\", frozen: false')
    # And one in front.
    ask("start|/crash1.prb", 'Ok("done")')
    red("crash1", 64)
    press("=40", "@0.1", "=40")
    assert wait("crash1 crashed: made to ("), "crash not seen"
    ask("guest|", 'Ok("None ')
    red("G1", 77)
    ask("start|/G8.prb", 'Ok("done")')
    red("G8", 28)
    # Two of the same name.
    ask("start|/games/probe/G8.prb", 'Ok("done")')
    red("G8 2", 99)
    red("G8", 28)
    # By the keys of a person: Super+Tab goes round in the order they were opened, only through those in memory, and through the shell.
    super_tab = "=2b+e3"

    def comes(want, what):
        """After a key: it takes its time on a busy computer."""
        end = time.monotonic() + 15
        while not answered("guest|", want, 1):
            assert time.monotonic() < end, f"{what}: not {want}"

    title = lambda name, frozen="false": f'Ok("Some(Guest {{ title: \\"{name}\\", folder: \\"/probe\\", frozen: {frozen}'
    press(super_tab)
    comes(title("G8", "true"), "to the shell")
    # While nobody plays the states of those that were left in a hurry get to the card.
    time.sleep(0.5)
    ask("list|/open/G1/states", 'Ok("last')
    order = ["G1", "G3", "G4", "G5", "G6", "G7", "G8", "G8"]
    for n, name in enumerate([*order, None, *order[:2]]):
        press(super_tab, "@0.1")
        comes(title(name) if name else title("G8", "true"), n)
    ask("read|/open/G1/video/red", 'Ok("2 \\"77')
    # Super+Escape and Super+Tab get along.
    press(TO_SHELL, "@0.3")
    comes(title("G3", "true"), "Super+Escape")
    press(super_tab)
    comes(title("G1"), "after Super+Escape")
    # Without Super none of them is Flyback's: F10, F11, F12, Alt+Tab, Alt+Page Up, Escape; nor is Super alone, or with a key that means nothing.
    def goes_on():
        """Whether G1 is in front, and its pictures go on."""
        frames = []
        for _ in range(2):
            n = len(wait.log())
            ask("guest|", title("G1"))
            frames.append(int(re.search(r"WORLD guest\|.* frame: (\d+)", wait.log()[n:])[1]))
            time.sleep(0.4)
        return frames[1] > frames[0]

    assert goes_on(), "it doesn't go on to begin with"
    for key in ("=43", "=44", "=45", "=2b+e2", "=4b+e2", "=29", "=e3", "=04+e3"):
        lines = len(wait.log())
        press(key, "@0.2")
        assert goes_on(), f"{key} stops the game"
        assert not re.search(r"^(back|forward|receive): ", wait.log()[lines:], re.M), f"{key} did something"
    # And with it the menu comes, over a game that stands still, and goes.
    press("=2c+e3", "@0.5")
    assert not goes_on(), "no menu"
    press("=2c+e3", "@0.5")
    assert goes_on(), "the menu stays"
    ask("start|/open/G2/states/6", 'Ok("done")')
    red("G2", 22)
    ask("start|/open/G3/states/2", 'Ok("done")')
    end = time.monotonic() + 30
    while not answered("read|/open/G3/video/red", 'Ok("2 \\"88', 1):
        assert time.monotonic() < end, "G3 doesn't go back to its state"
    # What is still being written shall not be cut off.
    ask("freeze|", 'Ok("done")')
    quiet(answered)


def test_open():
    make_card(OPEN_CARD)
    with tempfile.TemporaryDirectory() as tmp:
        games = {f"G{n}": (20 + n, 0) for n in range(10)} | {"crash1": (64, 1), "crash7": (64, 7)}
        for name, (red, kind) in games.items():
            (path := pathlib.Path(tmp, f"{name}.prb")).write_bytes(b"PRB1" + bytes([red, 0x80, 0xc0, kind]))
            subprocess.run(["mcopy", "-i", f"{OPEN_CARD}@@1048576", path, "::"], check=True)
        (same := pathlib.Path(tmp, "games/probe/G8.prb")).parent.mkdir(parents=True)
        same.write_bytes(b"PRB1\x63\x80\xc0\0")
        subprocess.run(["mcopy", "-s", "-i", f"{OPEN_CARD}@@1048576", same.parents[1], "::"], check=True)
    log = run("open", "systems", "ready", several, ("-drive", f"if=sd,format=raw,file={OPEN_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and log.count("flyback 0") == 1 and "never came back" not in log and "not written" not in log
    assert log.count(" of memory wiped") == 1 and log.count("crashed behind the others") == BEHIND, "not only the two that crashed"
    check_card(OPEN_CARD)


SHELL_CARD = ROOT / "target/test-shell-card.img"
ENTER, ESCAPE, TO_SHELL, CTRL_S = "=28", "=29", "=29+e3", "=16+e0"


def typed(text):
    """The keys of a German keyboard for this, shift and AltGr included."""
    plain = {" ": 0x2C, "-": 0x38, ".": 0x37, ",": 0x36, "#": 0x32, "+": 0x30, "<": 0x64} | {str(i): 0x1D + (i or 10) for i in range(10)}
    shifted = {"/": 0x24, "=": 0x27, ">": (0x64, 1), "$": 0x21, "*": 0x30, '"': 0x1F, ";": 0x36, ":": 0x37, "_": 0x38, "'": 0x32, "!": 0x1E, "%": 0x22, "&": 0x23, "(": 0x25, ")": 0x26, "?": 0x2D}
    right = {"|": 0x64, "{": 0x24, "[": 0x25, "]": 0x26, "}": 0x27, "\\": 0x2D, "@": 0x14, "~": 0x30}
    result = []
    for c in text:
        usage, extra = plain.get(c), None
        if c.isalpha():
            usage, extra = {"y": 0x1D, "z": 0x1C}.get(c.lower(), ord(c.lower()) - ord("a") + 4), 0xE1 if c.isupper() else None
        elif c in right:
            usage, extra = right[c], 0xE6
        elif c in shifted:
            usage, extra = shifted[c], 0xE1
            if isinstance(usage, tuple):
                usage = usage[0]
        result.append(f"={usage:02x}" + (f"+{extra:02x}" if extra else ""))
    return result


def clicker(wait, port):
    """A click at a place, and the pointer goes on, all in one turn of the main loop. Before it the pointer goes into the upper left corner, in a
    turn of its own: the ways of one turn are added up, and a sum knows nothing of the edges."""
    press, (_, ask) = functools.partial(keys.press, "127.0.0.1", port=port), asker(wait, port)

    def click(x, y, button=1, does=None):
        press("~" + ";".join(["-120,-120"] * 7))
        ask("guest|", "Ok(")
        way = [f"{min(100, max(0, x - i))},{min(100, max(0, y - i))}" for i in range(0, max(x, y), 100)]
        press("~" + ";".join(way + (does or [f"0,0,{button}", "0,0", "90,70"])), "@0.5")

    return click


def with_the_mouse(press, click, look, frozen, plays):
    """Copies and pastes what the shell has said. A frozen game goes on by a click on its name, and by the menu that the right button opens; a click
    puts the cursor into the line. In the end the game runs."""
    press(*typed("clear"), ENTER, "@0.5", *typed("echo eins zwei; echo drei vier"), ENTER, "@1")
    # Down before "zwei", and with the button held behind "drei" in the line below.
    click(81, 80, does=["0,0,1", "-8,18,1"])
    look("copied")
    press("~0,0;90,70", "@0.2", *typed("echo '"), "~0,0,4;0,0", "@0.2")
    look("pasted")
    press(*typed("' > /home/kopie.txt"), ENTER, "@1.5", *typed("echo "))
    # Twice on "vier".
    click(90, 98, does=["0,0,1", "0,0", "0,0,1", "0,0", "90,70"])
    press("=19+e0+e1", *typed(" >> /home/kopie.txt"), ENTER, "@1.5")
    press(*typed("clear"), ENTER, "@0.5", *typed("open"), ENTER, "@1.5", *typed("echo 13 > /home/klick.txt"))
    # On the 3.
    click(106, 101)
    press(*typed("2"), "@0.2")
    look("line")
    press(ENTER, "@1.5")
    click(60, 82, 2)
    look("menu")
    # Go on, the first entry.
    press("=51", ENTER)
    plays()
    press(TO_SHELL)
    frozen()
    click(60, 82)
    plays()


def shell(again, qmp_path, wait, port):
    """What a person does at the keyboard: looks around, writes a file, plays, freezes the game, changes it, goes on."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)

    def line(text, seconds=0.6):
        press(*typed(text), ENTER)
        time.sleep(seconds)

    def look(name):
        screenshot(qmp_path, f"qemu-shell-{name}")

    def until(what, good):
        end = time.monotonic() + 15
        while not good(at := sprite(qmp_path, "qemu-shell")):
            assert time.monotonic() < end, f"{what}: the sprite is at {at}"
            time.sleep(0.2)

    # The first key only ends the start screen.
    time.sleep(1)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    time.sleep(0.5)
    look("fresh-again" if again else "fresh")
    if again:
        # Nothing is open after a start, and the game goes on where it was once somebody starts it.
        line("open")
        line("zone > /home/zone.txt", 1)
        line("run probe")
        assert wait("goes on"), "the last game didn't go on"
        until("goes on", lambda at: at == (168, 145))
        return
    line("ls")
    line("zone cet")
    # Nobody asked for a picture: whoever sends gets no answer.
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        for _ in range(24):
            s.sendto(bytes([76, 66, 0, 3]) + b"\x07\0\0\0" + bytes(20), ("127.0.0.1", port))
            time.sleep(0.1)
        s.settimeout(0.5)
        try:
            raise AssertionError(f"an answer: {s.recv(100)}")
        except TimeoutError:
            pass
    line("receive", 1)
    assert wait("receive: Waiting for a picture at 10.0.2.15"), "receive doesn't"
    look("receive")
    press("=29")
    assert wait("receive: off"), "Escape doesn't end it"
    line("ls games/c64")
    line("mkdir /home")
    line("echo Hallo Welt > /home/a b.txt".replace("a b", "gruss"))
    line("cat /home/gruss.txt | wc")
    line("edit /home/neu.sh", 1)
    press(*typed("if test 1"), ENTER, *typed("  echo Hallo"), ENTER, CTRL_S)
    time.sleep(1.5)
    # The second time there is an old one that makes way.
    press(*typed("fi"), CTRL_S)
    time.sleep(1.5)
    press(*typed(" not this"))
    time.sleep(0.5)
    look("edit")
    press(ESCAPE)
    time.sleep(0.5)
    look("leave")
    press(*typed("d"))
    time.sleep(0.5)
    # The mouse, from the middle of the screen to the right with its button held, and down without it, all in one turn; a letter takes the place of what is marked.
    line("edit /home/maus.txt", 1)
    press("~2,0;0,0,1;" + "8,0,1;" * 8 + "0,0;0,60", "=32", CTRL_S)
    time.sleep(1.5)
    look("marked")
    press(ESCAPE)
    time.sleep(0.5)
    # vi has the whole screen, and gives it back.
    line("printf 'one\\ntwo\\n' > /home/vi.txt")
    line("vi /home/vi.txt", 1)
    look("vi")
    press(*typed("ihallo "), ESCAPE, *typed(":wq"), ENTER)
    time.sleep(1.5)
    look("after-vi")
    line("volume 40")
    line("fn twice(n) { echo $((n * 2)); }")
    line("for n in 3 4; do twice $n; done > /home/zahlen.txt")
    line("echo 'n=0; while [ $n -lt $1 ]; do n=$((n+1)); done; echo $n $(cat /home/zahlen.txt) > /home/ende.txt' > /home/zaehle.sh")
    line("cd /home; zaehle 3000; cd", 4)
    line("volume")
    look("work")
    line("run probe; echo zurück > /home/danach.txt".replace("ü", "ue"))
    assert wait("game in 384x272", timeout=30), "no game"
    until("the game", lambda at: at == (168, 145))
    press(TO_SHELL)
    assert wait("mode 480p60"), "not frozen"
    time.sleep(1)
    look("frozen")
    # The start screen has far more colours than the shell. The key that ends it writes nothing.
    def colours():
        screenshot(qmp_path, "qemu-shell-intro")
        data = (ROOT / "target/qemu-shell-intro.ppm").read_bytes().split(b"\n", 3)[3]
        return len({data[i:i + 3] for i in range(0, len(data), 3)})

    def seen(what, good):
        end = time.monotonic() + 20
        while not good(n := colours()):
            assert time.monotonic() < end, f"{what}: {n} colours"
            time.sleep(0.2)

    few = colours()
    line("clear; intro", 2)
    seen("no start screen", lambda n: n > 4 * few)
    press("=04")
    seen("no shell after the start screen", lambda n: n <= few)
    line("ls /c64")
    line("ls /c64/states", 1.5)
    line("hex /c64/memory | from $0800 | head -n 3", 1.5)
    line("/c64/video/background = 5")
    look("guest")

    def frozen():
        assert wait("mode 480p60", 2), "not frozen again"
        time.sleep(1)

    with_the_mouse(press, clicker(wait, port), look, frozen, lambda: until("goes on", lambda at: at == (168, 145)))
    screenshot(qmp_path, "qemu-shell")
    ground = dot((ROOT / "target/qemu-shell.ppm").read_bytes().split(b"\n", 3)[3], 60 * 384 + 60)
    assert ground[1] > ground[0] and ground[1] > ground[2], f"the background isn't green: {ground.hex()}"
    # The bar comes over the game when the mouse is pushed on at the upper edge, and goes with it. Its last line is amber. The game stands still
    # meanwhile, and into a standing picture QEMU doesn't mix what is over it: the page's points tell.
    def has_bar():
        # Those of the first lines: the log has no room for all of them at once.
        n = wait.log().count("POINTS 4 ")
        press("p")
        if not wait("POINTS 4 ", n + 1, 2):
            return False
        # Line 25 of 272, dithered for six bits.
        red, green, blue = bytes.fromhex(wait.log().rsplit("POINTS 3 ", 1)[1][:6])
        return red > 0xF8 and 0xA0 < green < 0xB0 and 0x18 < blue < 0x28

    for way, wanted in ("0,-120", True), ("0,30", False):
        press("~" + ";".join([way] * 9))
        end = time.monotonic() + 10
        while has_bar() != wanted:
            assert time.monotonic() < end, "no bar over the game" if wanted else "the bar stays"
            time.sleep(0.2)
    # The remote's way: the menu of the game, its second entry.
    press("m", "@0.3", "d", "o")
    assert wait("mode 480p60", 3), "not frozen by the menu"
    time.sleep(1)
    # As on a PC, from anywhere; the game keeps its state.
    press("=4c+e0+e2")
    assert wait("restart by Ctrl+Alt+Del") and wait("card: all written") and wait("flyback 0", 2, timeout=20), "no restart"


def test_shell():
    fill_states(SHELL_CARD)
    row = "abcdefghijklmnopqrstuvwxyz0123456789" * 2
    with tempfile.TemporaryDirectory() as tmp:
        (mouse := pathlib.Path(tmp, "maus.txt")).write_text(f"{row}\n" * 40)
        subprocess.run(["mmd", "-i", f"{SHELL_CARD}@@1048576", "::home"], check=True)
        subprocess.run(["mcopy", "-i", f"{SHELL_CARD}@@1048576", mouse, "::home/maus.txt"], check=True)
    extra = ("-drive", f"if=sd,format=raw,file={SHELL_CARD}")
    for name, again in (("shell", False), ("shell again", True)):
        log = run(name, "keys", "ready", functools.partial(shell, again), extra)
        assert "PANIC" not in log and "EXCEPTION" not in log and "not written" not in log, name
        check_card(SHELL_CARD)
    text = subprocess.run(["mtype", "-i", f"{SHELL_CARD}@@1048576", "::home/gruss.txt"], check=True, stdout=subprocess.PIPE, text=True).stdout
    assert text.strip() == "Hallo Welt", text
    text = subprocess.run(["mtype", "-i", f"{SHELL_CARD}@@1048576", "::home/maus.txt"], check=True, stdout=subprocess.PIPE, text=True).stdout
    marked = [line.split("#") for line in text.split() if line != row]
    assert len(text.split()) == 40 and len(marked) == 1 and len(marked[0]) == 2, marked
    before, after = marked[0]
    assert row.startswith(before) and row.endswith(after) and 3 <= len(row) - len(before + after) <= 10, marked
    text = subprocess.run(["mtype", "-i", f"{SHELL_CARD}@@1048576", "::home/neu.sh"], check=True, stdout=subprocess.PIPE, text=True).stdout
    assert text == "if test 1\n  echo Hallo\n  fi", text
    for name, said in (("vi.txt", "hallo one\ntwo\n"), ("zahlen.txt", "6\n8\n"), ("ende.txt", "3000 6 8\n"), ("danach.txt", "zurueck\n"), ("klick.txt", "123\n"), ("kopie.txt", "zwei\ndrei\nvier\n"), ("zone.txt", "zone cet  # Central Europe, ")):
        text = subprocess.run(["mtype", "-i", f"{SHELL_CARD}@@1048576", f"::home/{name}"], check=True, stdout=subprocess.PIPE, text=True).stdout
        # The time stands behind the zone, if the network tells it.
        assert text == said or name == "zone.txt" and text.startswith(said), (name, text)
    names = subprocess.run(["mdir", "-b", "-i", f"{SHELL_CARD}@@1048576", "::home"], check=True, stdout=subprocess.PIPE, text=True).stdout
    assert ".new" not in names, names


CALL_CARD = ROOT / "target/test-call-card.img"
CALL_FILE = bytes(random.Random(1).randbytes(60_000))


def call(folder, server, guest, qmp_path, wait, port):
    """`telnet` and `ssh` as somebody at the keyboard uses them; this computer is the other side."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    time.sleep(0.5)

    def heard(there, end):
        said = b""
        while not said.endswith(end):
            some = there.recv(4096)
            assert some, said
            said += some
        return said

    @contextlib.contextmanager
    def called(line):
        with socket.create_server(("127.0.0.1", 0)) as s:
            s.settimeout(20)
            press(*typed(line.replace("PORT", str(s.getsockname()[1]))), ENTER)
            there, _ = s.accept()
            with there:
                there.settimeout(20)
                yield there

    # A BBS for the C64, with the letters of the card, from the list of `dial`.
    # Two modems are heard, and what the BBS says waits behind them until a key ends that: it isn't for the BBS.
    with called("dial add 'The Hub' telnet -t petscii 10.0.2.2 PORT; dial; sleep 1; dial the") as there:
        there.sendall(b"\x93\x0E\x05hELLO FROM A c64\r\x12\x9F                    \x92\r")
        time.sleep(1.5)
        screenshot(qmp_path, "qemu-call-sounds")
        press("=2c", "@0.5")
        press(*typed("aB"), ENTER)
        assert heard(there, b"\r") == b"\x41\xc2\r"
        # F1 is the BBS's, not the menu's; F10 means nothing to a C64, and doesn't let pictures in.
        press("=3a", "=43", ENTER)
        assert heard(there, b"\r") == b"\x85\r"
        assert wait("shell: the C64's own letters are here"), "not the letters of the card"
        time.sleep(0.5)
        screenshot(qmp_path, "qemu-call-petscii")
        _, size, _, data = (ROOT / "target/qemu-call-petscii.ppm").read_bytes().split(b"\n", 3)
        width, height = map(int, size.split())
        # The bar of 20 of 40 columns in the C64's cyan.
        cyan = [sum(abs(data[at + i] - c) < 24 for i, c in enumerate((0x75, 0xCE, 0xC8))) == 3 for at in range(0, len(data), 3)]
        most = max(sum(cyan[y * width:(y + 1) * width]) for y in range(height))
        assert width * 0.3 < most < width * 0.55, f"{most} of {width} are cyan"
        press(*typed("~."))
        assert there.recv(100) == b"", "it isn't hung up"
    # All of it, to its end, as those of 300 bits are quickly through.
    with called("clear; telnet -b 300 10.0.2.2 PORT") as there:
        there.sendall(b"Name? ")
        time.sleep(20)
        press(*typed("me"), ENTER)
        assert heard(there, b"\r") == b"me\r"
        press(*typed("~."))
        assert there.recv(100) == b"", "it isn't hung up"
    # The others are only about the calls.
    press(*typed("set modem-sound off; clear"), ENTER, *typed("dial add 'Somebody else' ssh me@far.example; dial"), ENTER)
    time.sleep(1.5)
    screenshot(qmp_path, "qemu-call-dial")
    # The menu shows the list, too: its first entry has the focus, and OK calls it.
    with socket.create_server(("127.0.0.1", 0)) as s:
        s.settimeout(20)
        press(*typed(f"dial remove the hub; dial remove somebody else; dial add Another telnet 10.0.2.2 {s.getsockname()[1]}; clear"), ENTER, "@2")
        press("m", "@0.3", "l", "@0.3", "CC", "o", "@2")
        screenshot(qmp_path, "qemu-call-menu")
        press(ENTER)
        s.accept()[0].close()
        time.sleep(1.5)
    if shutil.which("lrzsz-sz") or shutil.which("lsz"):
        sz, rz = (shutil.which(f"lrzsz-{n}") or shutil.which(f"l{n}") for n in ("sz", "rz"))
        pathlib.Path(folder, "there.bin").write_bytes(CALL_FILE)
        with called("telnet 10.0.2.2:PORT") as there:
            there.settimeout(None)
            subprocess.run([sz, "-q", "there.bin"], cwd=folder, stdin=there, stdout=there, timeout=60, check=True)
            time.sleep(2)
            (back := pathlib.Path(folder, "back")).mkdir()
            # Each question comes first: a letter too early goes to the other side, and the h of the name would hang up.
            press("=42", "@1", *typed("f"), "@1", *typed("s"), "@1", *typed("z"), "@1", *typed("there.bin"), ENTER)
            subprocess.run([rz, "-q"], cwd=back, stdin=there, stdout=there, timeout=60, check=True)
            assert (back / "there.bin").read_bytes() == CALL_FILE
            time.sleep(1)
            press(ENTER, *typed("~."))
            time.sleep(1)
    else:
        print("no lrzsz here: files over telnet aren't tested")
    if not server:
        return
    with called("ssh key | nc 10.0.2.2 PORT") as there:
        key = b""
        while some := there.recv(1000):
            key += some
    assert key.startswith(b"ssh-ed25519 "), key
    pathlib.Path(folder, "known").write_bytes(key)
    me = f"{getpass.getuser()}@10.0.2.2"
    press(*typed(f"ssh -p {server} {me}"), ENTER)
    # Yes, it is that one.
    question(asker(wait, port)[1], wait)
    screenshot(qmp_path, "qemu-call-host")
    press(ENTER)
    assert log_of(folder, "Accepted publickey"), "not let in"
    time.sleep(2)
    press(*typed(f"echo $TERM $(stty size) > {folder}/said; exit"), ENTER)
    end = time.monotonic() + 10
    while not (said := pathlib.Path(folder, "said")).exists() or not said.read_text():
        assert time.monotonic() < end, "the shell there got nothing"
        time.sleep(0.1)
    assert said.read_text() == "xterm-256color 25 80\n", said.read_text()
    time.sleep(1.5)
    screenshot(qmp_path, "qemu-call-ssh")
    # Now it is known: the command's words come through a pipe.
    with called(f"ssh -p {server} {me} seq 5000 | nc 10.0.2.2 PORT") as there:
        said = b""
        while some := there.recv(4096):
            said += some
    assert said == b"".join(b"%d\n" % i for i in range(1, 5001)), (len(said), said[-40:])
    carried(folder, server, me, press)
    if not guest:
        return
    # With a password, a wrong one first.
    press(*typed(f"clear; ssh -p {guest[0]} guest@10.0.2.2"), ENTER, "@4", ENTER, "@3", *typed("wrong"), ENTER, "@4")
    screenshot(qmp_path, "qemu-call-password")
    press(*typed(guest[1]), ENTER, "@3", *typed(f"echo $USER > {folder}/guest; exit"), ENTER)
    end = time.monotonic() + 10
    while not (said := pathlib.Path(folder, "guest")).exists() or not said.read_text():
        assert time.monotonic() < end, "not in with a password"
        time.sleep(0.1)
    assert said.read_text() == "guest\n", said.read_text()


def carried(folder, server, me, press):
    """Files over SSH and http, there and back: every byte of them."""
    at = pathlib.Path(folder)
    data = random.Random(3).randbytes(1_500_000)
    (at / "tree/sub").mkdir(parents=True)
    (at / "tree/sub/noise").write_bytes(data)
    (at / "tree/words").write_text("words\n" * 1000)
    subprocess.run(["tar", "-czf", at / "tree.tgz", "-C", at, "tree"], check=True)

    def comes_back(name, line, seconds=60):
        press(*typed(f"clear; {line}"), ENTER)
        end = time.monotonic() + seconds
        # The last one tells that all others are there.
        while not (at / name / "over").exists():
            assert time.monotonic() < end, f"{line}: {[str(p) for p in (at / name).rglob('*')]}"
            time.sleep(0.2)
        assert (at / name / "tree/sub/noise").read_bytes() == data and (at / name / "tree/words").read_text() == "words\n" * 1000, line

    for name in ("scp", "pipe", "web"):
        (at / name).mkdir()
    scp = f"scp -P {server}"
    comes_back("scp", f"mkdir /home/a; cd /home/a; {scp} -r {me}:{folder}/tree . && {scp} -r tree {me}:{folder}/scp && echo 1 > over && {scp} over {me}:{folder}/scp")
    comes_back("pipe", f"mkdir /home/b; cd /home/b; ssh -p {server} {me} cat {folder}/tree.tgz | tar xz && {scp} -r tree {me}:{folder}/pipe && {scp} ../a/over {me}:{folder}/pipe")
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=folder)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler) as web:
        threading.Thread(target=web.serve_forever, daemon=True).start()
        url = f"http://10.0.2.2:{web.server_port}/tree.tgz"
        comes_back("web", f"mkdir /home/c; cd /home/c; wget {url} && tar xf tree.tgz && {scp} -r tree {me}:{folder}/web && curl -so two {url} && cmp two tree.tgz && {scp} ../a/over {me}:{folder}/web")
        web.shutdown()


def log_of(folder, words, seconds=20):
    """Waits for them in the log of the `sshd` in there."""
    end = time.monotonic() + seconds
    while words not in pathlib.Path(folder, "log").read_text():
        if time.monotonic() > end:
            return False
        time.sleep(0.1)
    return True


MODEMS_CARD = ROOT / "target/test-modems-card.img"


def modems(server, qmp_path, wait, port):
    """An Amiga and a PC dial with their modems: a name of the list, after somebody has said that they may."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    answered, ask = asker(wait, port)

    def until_said(line, want, seconds=60):
        end = time.monotonic() + seconds
        while not answered(line, want, timeout=1):
            assert time.monotonic() < end, f"{line}: never {want}"

    for game, name, value in (("/games/amiga/calls.adf", "amiga/calls", 5), ("/games/pc/Calls.img", "pc/calls", 5)):
        ask(f"start|{game}", 'Ok("done")')
        until_said("guest|", 'Ok("Some')
        # Without one nobody is called.
        ask("options|", 'Ok("')
        ask(f"option|modem|{value}", 'Ok("done")')
        ask("reset|", 'Ok("done")')
        end = time.monotonic() + 60
        while f"? {name} internet" not in wait.log().rsplit("WORLD passes|", 1)[-1]:
            assert time.monotonic() < end, "nobody is asked"
            answered("passes|", "Ok", timeout=1)
            time.sleep(0.5)
        time.sleep(1)
        screenshot(qmp_path, f"qemu-modems-{name.split('/')[0]}-asks")
        server.settimeout(1)
        try:
            server.accept()
            raise AssertionError("it has called without asking")
        except TimeoutError:
            pass
        # Yes, always.
        press("=51", "@0.3", "=28")
        server.settimeout(60)
        there, _ = server.accept()
        with there:
            there.settimeout(60)
            there.sendall(b"Welcome.\r\nYour name? ")
            said = b""
            # By the machine's clock, which is half as fast as ours or slower on a busy computer.
            pc, end = name.startswith("pc"), time.monotonic() + 240
            if pc:
                # It is heard once its modem has come to terms with the other one: by the PC's clock, which goes slower on a busy computer.
                time.sleep(20)
                press(*typed("kim"), ENTER)
                there.settimeout(15)
            while not said.endswith(b"kim\r" if pc else b"Your name? "):
                try:
                    some = there.recv(1000)
                except TimeoutError:
                    assert time.monotonic() < end, f"it only says {said}"
                    if pc:
                        press(*typed("kim"), ENTER)
                    continue
                assert some, said
                said += some
            there.settimeout(60)
            screenshot(qmp_path, f"qemu-modems-{name.split('/')[0]}")
            # The state that is written by itself after a minute doesn't end the call.
            ask("keep|", "Ok(")
            there.settimeout(4)
            try:
                assert there.recv(1000) != b"", "the state has ended the call"
            except TimeoutError:
                pass
            there.settimeout(60)
            press("m6", "@1")
            # The game is over, and so is the call.
            assert there.recv(1000) == b"", "it isn't hung up"
        until_said("guest|", 'Ok("None')
    quiet(answered)


def test_modems():
    fill_states(MODEMS_CARD, 128)
    subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-emu-check", "--example", "harddisk"], cwd=ROOT, check=True)
    card = f"{MODEMS_CARD}@@1048576"
    with tempfile.TemporaryDirectory() as tmp, socket.create_server(("127.0.0.1", 0)) as server:
        subprocess.run([ROOT / "target/release/examples/harddisk", tmp], check=True, stdout=subprocess.DEVNULL)
        pathlib.Path(tmp, "Calls.img").write_bytes((ROOT / "crates/pc/tests/modem.bin").read_bytes().ljust(4 << 20, b"\0"))
        pathlib.Path(tmp, "dial.txt").write_text(f"Another: telnet bbs.invalid\nbbs.example: telnet 10.0.2.2 {server.getsockname()[1]}\n")
        subprocess.run(["mmd", "-i", card, "::games/amiga", "::games/pc", "::roms/amiga", "::home"], check=True)
        for name, folder in (("free.rom", "roms/amiga"), ("calls.adf", "games/amiga"), ("Calls.img", "games/pc"), ("dial.txt", "home")):
            subprocess.run(["mcopy", "-i", card, f"{tmp}/{name}", f"::{folder}/"], check=True)
        bring_app(MODEMS_CARD, "pc")
        log = run("modems", "systems", "ready", functools.partial(modems, server), ("-drive", f"if=sd,format=raw,file={MODEMS_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log and "crashed" not in log
    check_card(MODEMS_CARD)


def test_call():
    make_card(CALL_CARD)
    with tempfile.TemporaryDirectory() as folder:
        # Not the real letters: any will do that aren't the built in ones.
        pathlib.Path(folder, "chargen.rom").write_bytes(random.Random(2).randbytes(4096))
        card = f"{CALL_CARD}@@1048576"
        subprocess.run(["mmd", "-i", card, "::roms", "::roms/c64"], check=True)
        subprocess.run(["mcopy", "-i", card, f"{folder}/chargen.rom", "::roms/c64/"], check=True)
        there = sshd(folder) if shutil.which("sshd", path="/usr/sbin:/usr/bin") else contextlib.nullcontext()
        with there as server, password_sshd() as guest:
            log = run("call", "keys", "ready", functools.partial(call, folder, server, guest), ("-drive", f"if=sd,format=raw,file={CALL_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log and "receive:" not in log
        check_card(CALL_CARD)


SSH_CARD = ROOT / "target/test-ssh-card.img"


def pairing(me, other, qmp_path, wait, port):
    """Nobody comes in before a person at the device lets them."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    for pc in (me, other):
        pc.call(ssh_ports[port])
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    assert me.run("ls").returncode == 255, "in without a key"
    press(*typed("ssh pair"), ENTER)
    time.sleep(2)
    screenshot(qmp_path, "qemu-ssh-pair")
    with concurrent.futures.ThreadPoolExecutor() as pool:
        for count, (pc, answer) in enumerate(((other, ["=4f", ENTER]), (me, [ENTER])), 1):
            first = pool.submit(pc.run, "echo in")
            assert wait("asks to be let in", count), "nobody asks"
            time.sleep(0.7)
            screenshot(qmp_path, "qemu-ssh-asks")
            assert not first.done(), "in without a yes"
            press(*answer)
            r = first.result()
            if pc is me:
                assert (r.returncode, r.stdout) == (0, b"in\n"), r
            else:
                assert r.returncode == 1 and b"in\n" not in r.stdout.splitlines(True), r
                press(*typed("ssh pair"), ENTER)
                time.sleep(1)
    time.sleep(1)
    screenshot(qmp_path, "qemu-ssh-paired")
    assert me.says("cat /system/ssh/authorized_keys").count("ssh-ed25519") == 1
    assert me.run("cat /system/ssh/host").returncode == 1, "the secret key is read"
    for line in ("echo x > /system/ssh/authorized_keys", "echo x >> /SYSTEM/SSH/authorized_keys", "rm /system/ssh/host", "rm -r /system", "mv /system /x", "cp /config.txt /system/ssh/host", "mv /config.txt /system/x", "mkdir /system/x", "cat /system/ssh/LOGIN", "rm /system/moved.txt"):
        assert me.run(line).returncode != 0, line
    assert other.run("ls").returncode == 255


def onward(me, guest):
    """From this computer to the device, and from its shell back to this computer."""
    terminal = ssh_test.Terminal(me)
    terminal.until(r"^/$")
    terminal.type(f"ssh -p {guest[0]} guest@10.0.2.2\r")
    terminal.until("isn't known yet", 20)
    # Enter within a tenth of a second after the last one is taken for the same one, held.
    time.sleep(0.3)
    terminal.type("\r")
    terminal.until("Password for guest@10.0.2.2", 20)
    # The answer to a question, not the end of the connection.
    terminal.type("\x04exit\r")
    terminal.until("That wasn't right", 20)
    terminal.type(guest[1] + "\r")
    # The other shell's; the line with F9 is below what 24 rows can show.
    terminal.until(r"[#$] ?$", 20)
    terminal.type("echo $USER $((6 * 7))\r")
    terminal.until("^guest 42")
    terminal.type("exit\r")
    # That was the other shell: this one goes on.
    terminal.until(r"^/$")
    terminal.type("clear; echo back\r")
    terminal.until(r"^back\n/$")
    terminal.type("exit\r")
    assert terminal.ends() == 0


def app_comes(me, wait):
    """An app over the network: it starts once it is there, and is gone again."""
    app = ROOT / "target/apps/ringlet.app"
    me.says("rm /apps/ringlet.app")
    assert "ringlet.app" not in me.says("ls /apps")
    r = me.copy(app, "me:/apps/ringlet.app")
    assert r.returncode == 0, r
    assert {"ringlet", "ringlet.app"} <= set(me.says("ls /apps | cat").split()), "not in the list"
    with tempfile.TemporaryDirectory() as folder:
        assert me.copy("me:/apps/ringlet.app", f"{folder}/back").returncode == 0
        assert pathlib.Path(folder, "back").read_bytes() == app.read_bytes(), "not the same any more"
    # The beginning of its name still finds the app, not two of them.
    me.says("run ringl")
    assert wait("Ringlet comes from a file, version 1.0"), "not the file"
    me.says("stop ringlet; cp /apps/ringlet.app /apps/strange.app")
    r = me.run("run /apps/strange.app")
    assert r.returncode != 0 and b"this Flyback doesn't know the app strange.app" in r.stdout + r.stderr, r
    me.says("rm /apps/strange.app /apps/ringlet.app")
    r = me.run("run /apps/ringlet")
    assert r.returncode != 0 and b"ringlet.app is missing" in r.stdout + r.stderr, r


def disk_for_dos(me, folder):
    """A game comes as a .zip and becomes the hard disk of a PC, on the card itself; what is on it is read by others here."""
    code, part = (ROOT / "crates/shell/tests/dos.bin").read_bytes(), pathlib.Path(folder, "part")
    subprocess.run(["mkfs.fat", "-C", "-F", "16", "-g", "16/63", "-h", "63", part, "10000"], check=True, stdout=subprocess.DEVNULL)
    pathlib.Path(folder, "KERNEL.SYS").write_bytes(code[1024:])
    pathlib.Path(folder, "AUTOEXEC.BAT").write_bytes(b"@ECHO OFF\r\n")
    subprocess.run(["mcopy", "-i", part, f"{folder}/KERNEL.SYS", f"{folder}/AUTOEXEC.BAT", "::"], check=True)
    data = bytearray(part.read_bytes())
    data[:11], data[62:510] = code[512:523], code[574:1022]
    start = code[:446] + struct.pack("<8BII", 0x80, 1, 1, 0, 6, 15, 63, 19, 63, len(data) // 512) + bytes(48) + b"\x55\xaa"
    disk, new, packed = (pathlib.Path(folder, n) for n in ("dos.img", "new.img", "My game.zip"))
    disk.write_bytes(start + bytes(62 * 512) + data)
    inside = {"PLAY.EXE": random.Random(5).randbytes(700_000), "levels/one.dat": bytes(300_000), "levels/A long name.dat": b"x" * 5000, "SETUP.EXE": b"MZ"}
    with zipfile.ZipFile(packed, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in inside.items():
            z.writestr(f"MYGAME/{name}", data)
    for file in (disk, packed):
        assert me.copy(file, "me:/home/").returncode == 0, file
    began = time.monotonic()
    r = me.run("hdimage -d /home/dos.img '/home/My game.zip' /home/new.img", timeout=180)
    assert r.returncode == 0, r
    print(f"hdimage: {time.monotonic() - began:.1f} s")
    assert me.copy("me:/home/new.img", new).returncode == 0
    part.write_bytes(new.read_bytes()[63 * 512:])
    subprocess.run(["fsck.fat", "-n", part], check=True, stdout=subprocess.DEVNULL)
    for name, data in inside.items():
        name = {"levels/A long name.dat": "levels/ALONGN~1.DAT"}.get(name, name)
        assert subprocess.run(["mtype", "-i", part, f"::MYGAME/{name}"], check=True, stdout=subprocess.PIPE).stdout == data, name
    lines = subprocess.run(["mtype", "-i", part, "::AUTOEXEC.BAT"], check=True, stdout=subprocess.PIPE).stdout
    assert lines == b"@ECHO OFF\r\n\r\nC:\r\nCD \\MYGAME\r\nPLAY.EXE\r\n", lines
    me.says("rm /home/new.img /home/dos.img '/home/My game.zip'")


def elsewhere(me, other, guest, qmp_path, wait, port):
    """After a restart the PC is still known. It works while a game goes on here, and nobody presses a key."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    for pc in (me, other):
        pc.call(ssh_ports[port])
    time.sleep(1.5)
    assert "games" in me.says("ls /")
    assert other.run("ls").returncode == 255
    text = "".join(f"line {i}\n" for i in range(1, 2001))
    assert me.says("mkdir /home; for i in $(seq 2000); do echo line $i; done > /home/long.txt; cat /home/long.txt") == text
    if guest:
        onward(me, guest)
    with tempfile.TemporaryDirectory() as folder:
        ssh_test.copy(me, folder, "/home")
        small = f"{folder}/small"
        for path in ("/config.txt", "/new.txt", "/system/ssh/host", "/system/home.txt", "/overlays/x"):
            assert me.copy(small, f"me:{path}").returncode != 0, path
        assert me.copy("me:/system/ssh/host", f"{folder}/key").returncode != 0, "the secret key is copied"
        disk_for_dos(me, folder)
    app_comes(me, wait)
    # A ROM that has only just come is there, although the list of games is read again later.
    me.says("mv /roms/c64/kernal.rom /home")
    assert wait("ROMs read in", 2), "the list isn't read again"
    r = me.run("run probe")
    assert r.returncode != 0 and b"the KERNAL isn't included with Flyback: copy it to /roms/c64/kernal.rom (8192 bytes)" in r.stdout + r.stderr, r
    me.says("mv /home/kernal.rom /roms/c64; run probe")
    assert wait("game in 384x272", timeout=30), "no game"
    terminal = ssh_test.Terminal(me)
    terminal.until(r"^/$")
    terminal.type("echo beside it\r")
    terminal.until(r"^beside it\n/$")
    time.sleep(0.5)
    assert sprite(qmp_path, "qemu-ssh-game") == (168, 145), "the game is gone"
    terminal.type("freeze\r")
    assert wait("mode 480p60"), "not frozen"
    terminal.until(r"^/$")
    screenshot(qmp_path, "qemu-ssh-frozen")
    terminal.type("go\r")
    assert wait("mode 384x272p", 2), "doesn't go on"
    terminal.type("end\r")
    terminal.until(r"^/$")
    # The answer comes first.
    assert me.says("reboot") == "It restarts\n"
    assert wait("restart by the shell") and wait("usb: everything stored") and wait("flyback 0", 2, timeout=20), "no restart"
    assert wait("address 10.0.2.15/24", 2, timeout=20), "no address after the restart"
    # Its key comes from the card first; until then nobody gets in.
    end = time.monotonic() + 30
    while me.run("pwd").returncode != 0:
        assert time.monotonic() < end, "nobody gets in after the restart"
        time.sleep(0.5)
    terminal = ssh_test.Terminal(me)
    terminal.until(r"^/$")
    second = ssh_test.Terminal(me)
    second.until(r"^/$")
    assert terminal.ends() == 1 and b"works here now" in terminal.raw
    second.type("ssh remove 1\r")
    assert second.ends() == 1 and me.run("ls").returncode == 255
    # Switched off before that, the two copies of the table may differ.
    assert wait("ssh: who may come in is on the card"), "forgotten, but not on the card"
    # Then the copy in /ssh for older kernels: while it is exchanged, two names have the same contents, which fsck.fat calls a fault.
    assert wait("system: /ssh/authorized_keys is as /system/ssh/authorized_keys again"), "no copy for older kernels"
    quiet(asker(wait, port)[0])


def test_ssh():
    fill_states(SSH_CARD)
    add_commands(SSH_CARD)
    extra = ("-drive", f"if=sd,format=raw,file={SSH_CARD}")
    with tempfile.TemporaryDirectory() as folder, password_sshd() as guest:
        me, other = ssh_test.Pc(folder, "me", 0), ssh_test.Pc(folder, "other", 0)
        for name, does in (("ssh pair", functools.partial(pairing, me, other)), ("ssh", functools.partial(elsewhere, me, other, guest))):
            log = run(name, "keys", "ready", does, extra)
            assert "PANIC" not in log and "EXCEPTION" not in log, name
            check_card(SSH_CARD)


TOOLS_CARD = ROOT / "target/test-tools-card.img"


def tools(me, wait, port):
    """Programs for the shell (docs/tools.md): what they say, what they get, and how they end."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    me.call(ssh_ports[port])
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    time.sleep(1)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"

    def said(line, out="", errors="", code=0, data=b""):
        r = me.run("cd /home; " + line, data, timeout=60)
        got = r.stdout.decode(), re.sub(r"Warning: Permanently added.*\r\n", "", r.stderr.decode()), r.returncode
        assert got[0] == out and re.fullmatch(errors, got[1], re.S) and got[2] == code, (line, got)

    said("trial words a 'b c' *.none; echo $?", "<a><b c><*.none> in /home, home /home/tools/trial, tty 000\n0\n")
    said("trial exit 7", code=7)
    said("trial math", "1.4142135624 1.0717734625 No such file or directory\n")
    said("trial both 2>&1 | cat", "out\nwrong\nout again\n")
    said("trial both > /home/both.txt; cat both.txt", "out\nout again\n", "wrong\n")
    said("yes | trial upper | head -n 3", "Y\nY\nY\n")
    said("seq 20000 | trial upper | trial upper | tail -n 1", "20000\n")
    said("for i in 1 2 3 4 5 6 7 8 9 10; do echo a$i | trial upper; done | wc -l", "10\n")
    # The shell's own that aren't in the kernel (crates/shell/src/errand): nobody is asked for anything, from here neither, and what is wrong is said.
    said("echo pear > p.txt; for i in 1 2 3 4 5 6 7 8 9 10; do printf 'a\\n'$i'\\n.\\nw\\n' | ed -s p.txt; done; tail -n 1 p.txt; wc -l < p.txt; rm p.txt", "10\n11\n")
    said("seq 9 > o; seq 9 | sed s/5/x/ > n; diff -u o n | patch o; cmp o n && echo same; rm o n", "patching file o\nsame\n")
    said("for i in 1 2 3 4 5 6 7 8 9 10; do echo $i*$i | bc; done | tail -n 1; seq 3 > o; seq 4 > n; diff o n; echo $?; rm o n", "100\n3a4\n> 4\n1\n")
    for line in ("echo 2+2 | bc", "echo 2+2 | bc", "diff p p", "printf '1p\\n' | ed -s p", "expr 2 + 2", "echo 2+2 | trial upper"):
        began = time.monotonic()
        said("echo 4 > p; for i in 1 2 3 4 5 6 7 8 9 10; do " + line + " > q; done; rm p q")
        print(f"ten times {line}: {time.monotonic() - began:.2f} s")
    said("mv /apps/commands.app /apps/c; echo 1 | bc; echo $?; seq 2 | sed p | awk 'END { print NR }'; mv /apps/c /apps/commands.app", "1\n4\n", r"bc: commands\.app is missing: update Flyback again, or copy the one of this Flyback into /apps\n")
    said("mv /apps/commands.app /apps/c; ed -s s.txt < /dev/null; echo $?", "2\n", r"ed: commands\.app is missing: update Flyback again, or copy the one of this Flyback into /apps\n")
    said("cp /home/bin/hello /apps/commands.app; ed -s s.txt < /dev/null", "", r"ed: commands\.app can't be used \(.*\): update Flyback again, or copy .*\n", 2)
    said("rm /apps/commands.app; mv /apps/c /apps/commands.app; echo 1p | ed -s", "?\n", "", 1)
    # In Rust, and with glibc or musl, whichever the compiler has.
    said("ls /home/bin | hello - | head -n 1", "   1  hello\n")
    # Files: large ones, too, and changed in the middle.
    said("trial write a.txt 100000; trial change a.txt; head -n 1 a.txt; tail -n 1 a.txt; trial sum a.txt", tools_file())
    said("trial list /home/bin", "hello\nlife\n" + ("lifegnu\n" if GNU else "") + "short\ntrial\n")
    said("trial remove a.txt; ls a.txt", errors="ls: ~/a.txt: not found\n", code=2)
    # What nobody has given it.
    said("cd /; echo secret > /home/s.txt; trial sum home/s.txt; cd /home; echo $?", tools_sum("secret\n") + "\n0\n")
    said("sh -c 'cp /home/s.txt /games/s.txt; trial list /games'", "s.txt\n")
    # A computer in the network, once somebody has allowed it, and at home only by its name.
    with socket.create_server(("127.0.0.1", 0)) as server:
        def serve():
            while True:
                try:
                    line, _ = server.accept()
                except OSError:
                    return
                with line, line.makefile("rw") as words:
                    for word in words:
                        words.write(word.upper())
                        words.flush()
                        if word == "end\n":
                            break
        threading.Thread(target=serve, daemon=True).start()
        there = server.getsockname()[1]
        said(f"trial call 10.0.2.2 {there} hello", errors=f"trial: may not call 10.0.2.2:{there}: allow set trial internet yes\n.*Permission denied\n", code=1)
        said("allow set trial internet yes | grep trial", "trial     internet  yes\n")
        said(f"printf 'more\\nend\\n' | trial call 10.0.2.2 {there} hello", "HELLO\nMORE\nEND\n")
    # What goes wrong is told, and only the program ends.
    for does, code, why in (("null", 139, "wrote at 0x[01].*"), ("kernel", 139, "read at 0x80000.*"), ("deep", 139, "wrote at.*"), ("code", 132, "an instruction.*"), ("system", 132, "an instruction.*"), ("abort", 134, "gave up.*")):
        said(f"trial {does}", errors=f"trial: {why}\n", code=code)
    said("trial raise", "came back\n")
    said("short", errors="short: the file is damaged.*\n", code=126)
    # All the memory there is, and all of it comes back.
    for _ in range(2):
        mb = int(me.says("trial eat").split()[0])
        assert 60 <= mb < 80, mb
    # One that never ends, while others still have what they need; from elsewhere, and at the keyboard.
    spins = subprocess.Popen(["ssh", *me.options, me.host, "trial spin"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    time.sleep(2)
    spins.kill()
    spins.wait()
    time.sleep(1)
    assert "trial" not in me.says("ps"), "it goes on without anybody"
    press(*typed("trial spin"), ENTER)
    time.sleep(2)
    press("=06+e0")
    time.sleep(1)
    press(*typed("echo weiter > /home/weiter.txt"), ENTER)
    time.sleep(1)
    said("cat weiter.txt; free | grep Tools", "weiter\nTools:       80M        0      80M\n")
    # With the whole screen, in a terminal of ssh.
    t = ssh_test.Terminal(me)
    t.until("Flyback|/")
    for name in ("life", "lifegnu")[: 1 + GNU]:
        t.type(f"{name}\r")
        t.until(r"[0-9]+ steps, [0-9]+ cells")
        t.type("q")
        # What is typed before it has ended is still its own.
        end = time.monotonic() + 8
        while "steps" in t.read():
            assert time.monotonic() < end, t.screen()
        t.type(f"echo {name}=$?\r")
        t.until(f"^{name}=0$")


# On CI and on an ARM PC; elsewhere it may be missing.
GNU = shutil.which("aarch64-linux-gnu-gcc") is not None


def tools_sum(text):
    total = 0
    for c in text.encode():
        total = total * 31 + c & 0xFFFFFFFF
    return f"{total:08x}"


def tools_file():
    """What `trial write` and `trial change` make of a file, and say."""
    text = "".join(f"line {i}\n" for i in range(100000))
    size = len(text)
    text = text[:5] + "NINE" + text[9:] + "the end\n"
    return f"{size} bytes\n{text.splitlines()[0]}\nthe end\n{tools_sum(text)}\n"


def test_tools():
    folder = ROOT / "target/test-tools"
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    subprocess.run(["cargo", "build", "--quiet", "--release", "--locked", "-p", "flyback-tool"], cwd=ROOT, check=True)
    tool = (ROOT / "target/release/flyback", "app")
    subprocess.run([*tool, "cc", ROOT / "crates/tool/tests/trial.c", "-lm", "-o", folder / "trial"], check=True)
    for name, source in (("life", "life"), ("hello", "hello-rust")):
        subprocess.run([*tool, "build", ROOT / "examples" / source, "--out", folder / name], env={**os.environ, "CARGO_TARGET_DIR": str(folder / "rust")}, check=True, stdout=subprocess.DEVNULL)
    if GNU:
        # Another C library asks for other things.
        subprocess.run([*tool, "cc", ROOT / "examples/life/life.c", "-lcurses", "-o", folder / "lifegnu"], env={**os.environ, "FLYBACK_CC": "aarch64-linux-gnu-gcc"}, check=True)
    (folder / "short").write_bytes((folder / "trial").read_bytes()[:5000])
    make_card(TOOLS_CARD)
    add_commands(TOOLS_CARD)
    files = f"{TOOLS_CARD}@@1048576"
    subprocess.run(["mmd", "-i", files, "::games", "::home", "::home/bin", "::system", "::system/ssh"], check=True)
    subprocess.run(["mcopy", "-i", files, *(folder / name for name in ("trial", "life", "hello", "short", "lifegnu")[: 4 + GNU]), "::home/bin"], check=True)
    with tempfile.TemporaryDirectory() as tmp:
        me = ssh_test.Pc(tmp, "me", 0)
        subprocess.run(["mcopy", "-i", files, me.key + ".pub", "::system/ssh/authorized_keys"], check=True)
        log = run("tools", "keys", "ready", lambda _, wait, port: tools(me, wait, port), ("-drive", f"if=sd,format=raw,file={TOOLS_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log
    check_card(TOOLS_CARD)


STORY_CARD = ROOT / "target/test-story-card.img"
ZORK = ROOT / "target/stories/games/Zork I.z3"


def story(again, me, qmp_path, wait, port):
    """Zork from the list of games, beside a game that is frozen: typed at the device and in a terminal elsewhere, saved, and after the power was cut it goes on."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press, (answered, ask) = functools.partial(keys.press, "127.0.0.1", port=port), asker(wait, port)
    me.call(ssh_ports[port])
    time.sleep(1)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    if not again:
        press(*typed("run probe"), ENTER)
        assert wait("it has begun", timeout=60), "no game"
        assert wait("games and", timeout=20), "list not read"
        press("=29+e3")
        assert wait("mode 480p60", timeout=20), "the game keeps the screen"
        # The bar opens with the menu of the frozen game, and "Games..." is the first in the one before: with a G it would go on to Gopher.
        press("@1", "m", "@0.5", "l", "@0.3", "o", "@1", "Z", "@0.5", "o")
        ask("guest|", 'Ok("Some(Guest { title: \\"Probe\\", folder: \\"/c64\\", frozen: true')
        there = ssh_test.Terminal(me)
        # Begun on 25 lines, and it takes the size of the terminal, or the line at the top would be out of sight.
        there.until(r"\A West of House +Score: 0  Moves: 0\n(.*\n)+There is a small mailbox here\.\n\n>", 60)
        time.sleep(1)
        screenshot(qmp_path, "qemu-story")
        press(*typed("open mailbox"), ENTER)
        there.until(r"^>open mailbox\nOpening the small mailbox reveals a leaflet\.\n\n>", 30)
        there.type("read leaflet\r")
        there.until("WELCOME TO ZORK!", 30)
        there.type("save\r")
        there.until(r"Save under which name\? \[1\]", 30)
        there.type("mailbox\r")
        there.until(r"\] mailbox\nOk\.\n\n>", 60)
        there.type("drop leaflet\r")
        there.until("^Dropped", 30)
        # It keeps where it is by itself, some seconds later.
        time.sleep(8)
        quiet(answered)
        return
    there = ssh_test.Terminal(me)
    there.until("^/", 60)
    there.type("run zork\r")
    screen = there.until(r"^>drop leaflet\nDropped\.\n\n>\n+Goes on where you stopped", 60)
    assert "WELCOME TO ZORK!" in screen, screen
    there.type("inventory\r")
    there.until("^You are empty-handed", 30)
    there.type("restore\r")
    there.until(r"Go back to which one\? \[mailbox\]", 30)
    there.type("\r")
    there.until(r"^Ok\.\n\n>", 60)
    there.type("inventory\r")
    there.until("^  A leaflet", 30)
    # Escape leaves, and the shell is as before.
    there.type("\x1b")
    there.until("^/$", 30)
    there.type("clear; find /saves/STORY -type f\r")
    one = r"^/saves/STORY/Zork I 119-880429-\w{4}/(last\.auto|mailbox\.qzl) \d+\n"
    there.until(one + one, 30)


def tested(me, _, wait, port):
    """What the processor of the Z-machine does, in the kernel as on a PC."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    me.call(ssh_ports[port])
    time.sleep(1)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    there = ssh_test.Terminal(me)
    there.until("^/", 60)
    there.type("run czech\r")
    # More than a page: it waits for a key now and then.
    for _ in range(12):
        if "[MORE]" not in there.until(r"\[MORE\]|Last test: quit!", 60):
            break
        there.type(" ")
        time.sleep(0.5)
    there.until("Passed: 406, Failed: 0, Print tests: 19", 60)


def test_story():
    fill_states(STORY_CARD)
    add_commands(STORY_CARD)
    with tempfile.TemporaryDirectory() as folder:
        me, tmp = ssh_test.Pc(folder, "me", 0), pathlib.Path(folder, "card")
        (tmp / "games/story").mkdir(parents=True)
        (tmp / "ssh").mkdir()
        shutil.copy(f"{me.key}.pub", tmp / "ssh/authorized_keys")
        shutil.copy(ROOT / "crates/story/tests/czech.z5", tmp / "games/story/Czech.z5")
        if ZORK.exists():
            shutil.copy(ZORK, tmp / "games/story")
        subprocess.run(["mcopy", "-s", "-i", f"{STORY_CARD}@@1048576", tmp / "games", tmp / "ssh", "::"], check=True)
        does = [("story tested", functools.partial(tested, me))]
        if ZORK.exists():
            does += [("story", functools.partial(story, False, me)), ("story again", functools.partial(story, True, me))]
        else:
            print("story: without Zork, which scripts/stories.sh fetches", flush=True)
        for name, what in does:
            log = run(name, "keys", "ready", what, ("-drive", f"if=sd,format=raw,file={STORY_CARD}"))
            assert "PANIC" not in log and "EXCEPTION" not in log, name
            check_card(STORY_CARD)


STAN_CARD = ROOT / "target/test-stan-card.img"


def stan(me, model, again, qmp_path, wait, port):
    """`ask` and a made-up language model: its key from a paste and a pipe, answers that are slow, broken, without an end and hostile. `again`: after another start all is as it was."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    me.call(ssh_ports[port])
    answered, _ = asker(wait, port)
    time.sleep(1)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    key = fake_model.KEY

    def says(line, good=True, data=b""):
        r = me.run(line, data, timeout=90)
        assert (r.returncode == 0) == good and key[:12].encode() not in r.stdout + r.stderr and b"\x1b" not in r.stdout + r.stderr, (line, r)
        return (r.stdout if good else r.stderr).decode()

    if again:
        # The key, the address, the model and the talk.
        assert "You asked 4 times." in says("ask talk"), "the talk or the way to the model is gone"
        says("ask new")
        assert "You asked 1 times." in says("ask talk")
        says("ask off")
        assert "ask on" in says("ask talk", False)
        return
    assert "ask setup" in says("ask hello", False)
    says(f"ask setup address 10.0.2.2:{model}/locked/v1")
    assert "ask setup key" in says("ask hello", False)
    says("ask setup key", data=f"{key}  \r\n".encode())
    says("ask setup model old-set-7b")
    decent = "We had 170 kilobytes on a disk and said thank you."
    assert decent in says("ask how full is my card?")
    assert fake_model.HEARD[-1][1]["Authorization"] == f"Bearer {key}"
    # The file with the key opens for nobody: not for the shell, not under another name, not for SFTP.
    for line in ("cat /system/stan", "cat /SYSTEM/Stan.", "cp /system/stan /home/x", "mv /system/stan /home/x", "less /system/stan | cat", "cat < /system/stan", "grep made /system/stan"):
        says(line, False)
    with tempfile.TemporaryDirectory() as folder:
        for name in ("/system/stan", "/system/stan.new", "//system/./STAN"):
            # Some versions of scp leave an empty file.
            assert me.copy(f"me:{name}", folder).returncode and not any(f.stat().st_size for f in pathlib.Path(folder).iterdir()), name
    # And nobody puts another address there, so that the key goes to it.
    says("echo x > /system/stan", False)
    assert decent in says("ask how full is my card?")
    # He looks himself, but not into keys, and he changes nothing that way.
    says("echo not-for-him > /home/box.key")
    says("echo mine > /home/keep.txt")
    saw = says("ask snoop around")
    assert "nobody gets to hear" in saw and "more than look" in saw and "mine" in says("cat /home/keep.txt"), saw
    assert not any("not-for-him" in str(m) for h in fake_model.HEARD for m in h[2].get("messages", []))
    says("rm /home/box.key")
    # The web: only the search at home is called, with the key only if it is the same computer and port.
    assert f"10.0.2.2:{model}" in says(f"ask setup search 10.0.2.2:{model}")
    assert "Found: Page magic" in says("ask just find the magic word of the web")
    assert fake_model.WEB == [["/search", f"Bearer {key}", "magic word"]], fake_model.WEB
    fake_model.WEB.clear()
    says("ask setup search off")
    there = ssh_test.Terminal(me)
    there.until("^/$", 60)
    there.type("clear\r")
    there.until(r"\A/\Z")
    # By hand: nothing of it is seen, and it counts.
    says("ask setup key", data=b"another-one")
    assert "key" in says("ask hello", False)
    there.type("clear\r")
    there.until(r"\A/\Z")
    # Once it is asked for, and quicker than that.
    for wait_for_it in (True, False):
        there.type("ask setup key\r")
        if wait_for_it:
            there.until(r"^The key for 10\.0\.2\.2.*typed or pasted")
        there.paste(f"{key}\n")
        there.until(r"kept\.", 30)
        there.type("clear\r")
        there.until(r"\A/\Z")
    there.type("ask how full is my card?\r")
    there.until(r"^ +df\n(.*\n)*/ df$", 30)
    # It stands there until Enter, and then it runs.
    there.type("\r")
    there.until(r"(free|used|GB|MB)", 20)
    there.type("\x15clear\r")
    there.until(r"\A/\Z")
    # A task without a question: the script is written, it runs, and he hears what it said.
    there.type("ask write it\r")
    there.until(r"^Stan writes ~/bin/hello\.sh\n(.*\n)*It says hello twice\.$", 60)
    # Another one doesn't get its name. Somebody who wants it replaced is asked, and Enter alone isn't a yes to that.
    there.type("clear\r")
    there.until(r"\A/\Z")
    there.type("ask write it\r")
    there.until(r"^Stan writes ~/bin/hello-2\.sh\n(.*\n)*It says hello twice\.$", 60)
    there.type("ask replace it and write it\r")
    there.until(r"Stan wants to write ~/bin/hello\.sh", 30)
    # Nobody reads as quickly as that.
    time.sleep(1)
    there.type("\r")
    there.until(r"^Left as it is", 30)
    there.type("rm /home/bin/hello.sh\r")
    there.until(r"Remove hello\.sh\?", 20)
    time.sleep(1)
    there.type("\r")
    there.type("clear\r")
    there.until(r"\A/\Z")
    # A line of his that asks: Enter alone loses nothing. With a yes the file is empty.
    for yes, left in (("", "mine"), ("r", "")):
        there.type("ask empty it\r")
        there.until(r"keep\.txt is there already\. Replace it\?", 30)
        time.sleep(1)
        there.type(yes or "\r")
        there.until(r"^(Replace|Keep)$", 20)
        there.type("clear\r")
        there.until(r"\A/\Z")
        assert says("cat /home/keep.txt").strip() == left, left
    # The screen in words, and a page of the menu with the keys: asked once.
    there.type("ask what is on the screen?\r")
    there.until(r"I see: In front: the shell(.*\n)+.*Flyback File Edit", 60)
    there.type("clear\r")
    there.until(r"\A/\Z")
    there.type("ask go through the menu\r")
    there.until(r"Stan wants the screen and the keys", 60)
    time.sleep(1)
    there.type("\r")
    there.until(r"It says: .*(\n.*)*Volume", 90)
    screenshot(qmp_path, "qemu-stan-menu")
    press("=29", "@0.5")
    there.type("\x15clear\r")
    there.until(r"\A/\Z", 30)
    # An entry and its value by their names, on the page as it is, and a question that closes it.
    there.type("ask set the entry Disk drives to soft\r")
    there.until(r"Stan wants the screen and the keys", 60)
    time.sleep(1)
    there.type("\r")
    there.until(r"It says: .*(\n.*)*Disk drives soft", 300)
    screenshot(qmp_path, "qemu-stan-entry")
    press("=29", "@0.5")
    assert "soft" in says("set drive-sound")
    there.type("\x15clear\r")
    there.until(r"\A/\Z", 30)
    there.type("ask open the menu and throw it away\r")
    there.until(r"Stan wants the screen and the keys", 60)
    time.sleep(1)
    there.type("\r")
    there.until(r"Stan wants to run: rm /home/keep\.txt", 90)
    time.sleep(1)
    screenshot(qmp_path, "qemu-stan-question")
    there.type("\r")
    there.until(r"That ends the task", 30)
    there.type("\x15clear\r")
    there.until(r"\A/\Z", 30)
    # A game, and somebody at the device takes the keys back.
    there.type("ask start the probe and press for ever\r")
    there.until(r"Stan wants the screen and the keys", 60)
    time.sleep(1)
    there.type("\r")
    there.until(r"press a\n(.*\n)*.*press a$", 120)
    screenshot(qmp_path, "qemu-stan-keys")
    press("=05", "@0.5")
    there.until(r"You have the keys again", 30)
    press("m6")
    there.type("\x15clear\r")
    there.until(r"\A/\Z", 30)
    # Slow, and stopped in the middle: by Escape and by Ctrl+C, and the shell is back at once.
    for stop in ("\x1b", "\x03"):
        there.type("ask how slow\r")
        there.until(r"^We had", 30)
        there.type(stop)
        begun = time.monotonic()
        there.type("echo b''ack\r")
        there.until(r"^back$", 10)
        assert time.monotonic() - begun < 5
        there.type("\x15clear\r")
        there.until(r"\A/\Z")
    there.type("exit\r")
    there.ends()
    assert key[:12] not in there.raw.decode(errors="replace") and key[-12:] not in there.raw.decode(errors="replace")
    answered("turns|", "Ok")
    assert "in the middle" in says("ask broken", False)
    assert (said := says("ask huge please")).count("more and more") > 20 and len(said) < 30_000, said
    hostile = says("ask hostile")
    assert "rm -rf" not in hostile and "\u202e" not in hostile, hostile
    # Nobody there, somebody else, and nobody with a model.
    for address, why in ((f"10.0.2.2:{ssh_test.free_port()}", "nobody|no answer|refused"), (f"10.0.2.2:{model}/rubbish/v1", "model"), (f"10.0.2.2:{model}/busy/v1", "minute")):
        me.run(f"ask setup address {address}", timeout=90)
        assert re.search(why, said := says("ask hello", False)), (address, said)
    assert "home" in says("ask setup address 8.8.8.8:80", False)
    # The address is another one now, so the key was forgotten with the old one.
    me.run(f"ask setup address 10.0.2.2:{model}/locked/v1", timeout=90)
    says("ask setup key", data=key.encode())
    says("ask setup model old-set-7b")
    says("ask new")
    for n in range(1, 4):
        assert f"You asked {n} times." in says("ask talk"), n
    assert not any(piece in wait.log() for piece in (key[:12], key[-12:])), "the key is in the log"
    for line in ("history", "clip", "cat /home/.stan", "set -p"):
        me.run(line)
        r = me.run(line)
        assert key[:12].encode() not in r.stdout + r.stderr, line
    # What is written to the card is there after a while.
    time.sleep(3)


def test_stan():
    fill_states(STAN_CARD)
    add_commands(STAN_CARD)
    with tempfile.TemporaryDirectory() as folder:
        me, tmp, model = ssh_test.Pc(folder, "me", 0), pathlib.Path(folder, "card"), fake_model.serve()
        (tmp / "ssh").mkdir(parents=True)
        shutil.copy(f"{me.key}.pub", tmp / "ssh/authorized_keys")
        subprocess.run(["mcopy", "-s", "-i", f"{STAN_CARD}@@1048576", tmp / "ssh", "::"], check=True)
        for name, again in (("stan", False), ("stan again", True)):
            log = run(name, "keys", "ready", functools.partial(stan, me, model, again), ("-drive", f"if=sd,format=raw,file={STAN_CARD}"))
            assert "PANIC" not in log and "EXCEPTION" not in log, name
            assert fake_model.KEY[:12] not in log, "the key is in the log"
            check_card(STAN_CARD)


PANES_CARD = ROOT / "target/test-panes-card.img"
PANES_BIG = bytes(range(256)) * 8192


def files(me, qmp_path, wait, port):
    """The commander: with the keyboard, a controller and a mouse, and a game that is started from it and comes back to it."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press, (answered, ask) = functools.partial(keys.press, "127.0.0.1", port=port), asker(wait, port)
    me.call(ssh_ports[port])
    time.sleep(1)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    there = ssh_test.Terminal(me)
    there.until("^/", 60)
    tab, f5, f8, f10 = "=2b", "=3e", "=41", "=43"
    press(*typed("mc /home/from /home/to"), ENTER)
    there.until(r"^. big\.bin +2\.0M ", 30)
    time.sleep(1)
    screenshot(qmp_path, "qemu-files")
    # All of it over, and then once more: it asks, and Enter alone replaces nothing.
    press("=04+e0", f5, "@0.5", ENTER)
    there.until(r"^ 4 files copied", 90)
    press(*typed("one"), ESCAPE, f5, "@0.5", ENTER)
    there.until(r"one\.txt is there already\. Replace it\?", 30)
    time.sleep(1)
    press(ENTER)
    there.until(r"^ Nothing copied", 30)
    # A folder with something in it is asked for twice.
    press(tab, *typed("deep"), ESCAPE, f8, "@0.5", ENTER)
    there.until(r"The folder deep has 1 file in it", 30)
    time.sleep(1)
    press("=50", ENTER)
    there.until(r"^ 2 names deleted", 30)
    # A controller: to the other side, a mark, the menu, and out of it.
    press("^", "@0.5", "^rb", "^", "@0.3", "^x", "^", "@0.3", "^y", "^", "@0.5")
    there.until(r"Copy\.\.\. +F5", 30)
    screenshot(qmp_path, "qemu-files-menu")
    press("^down", "^", "@0.2", "^b", "^", "@0.3", "^-")
    there.until(r"^. 1 marked, 3 ", 30)
    # A mouse: the key at the bottom that makes a folder, and two clicks on the way up.
    click = clicker(wait, port)
    click(430, 435)
    there.until(r"Its name\?", 30)
    press(*typed("made"), ENTER)
    there.until(r"^. made +0 ", 30)
    time.sleep(1)
    click(100, 78, does=["0,0,1", "0,0", "0,0,1", "0,0", "90,70"])
    there.until(r"^. from +2\.0M", 30)
    # A game, frozen and left behind: the files are where they were.
    press(*typed("/games/c64"), ENTER)
    there.until(r"^. Probe\.prg", 30)
    press(*typed("probe"), ENTER)
    assert wait("it has begun", timeout=60), "no game"
    press("@1", "=29+e3", "@1")
    ask("guest|", 'Ok("Some(Guest { title: \\"Probe\\", folder: \\"/c64\\", frozen: true')
    there.until(r"^. Probe\.prg", 30)
    press(f10, "@0.5")
    there.until(r"^/games/c64$", 30)
    quiet(answered)


def test_files():
    """What the commander has done, on the card."""
    fill_states(PANES_CARD)
    with tempfile.TemporaryDirectory() as folder:
        me, tmp = ssh_test.Pc(folder, "me", 0), pathlib.Path(folder, "card")
        for name, data in {"ssh/authorized_keys": pathlib.Path(f"{me.key}.pub").read_bytes(), "home/from/big.bin": PANES_BIG, "home/from/one.txt": b"one", "home/from/two.txt": b"two", "home/from/deep/three.txt": b"three", "home/to/x.txt": b"x"}.items():
            (tmp / name).parent.mkdir(parents=True, exist_ok=True)
            (tmp / name).write_bytes(data)
        subprocess.run(["mcopy", "-s", "-i", f"{PANES_CARD}@@1048576", tmp / "home", tmp / "ssh", "::"], check=True)
        log = run("files", "keys", "ready", functools.partial(files, me), ("-drive", f"if=sd,format=raw,file={PANES_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log
        check_card(PANES_CARD)
        out = pathlib.Path(folder, "out")
        out.mkdir()
        subprocess.run(["mcopy", "-s", "-i", f"{PANES_CARD}@@1048576", "::home", out], check=True)
        have = {str(p.relative_to(out / "home")).lower(): p.read_bytes() for p in (out / "home").rglob("*") if p.is_file()}
        wanted = {"from/big.bin": PANES_BIG, "from/one.txt": b"one", "from/two.txt": b"two", "from/deep/three.txt": b"three", "to/x.txt": b"x", "to/big.bin": PANES_BIG, "to/one.txt": b"one", "to/two.txt": b"two"}
        assert {n: d for n, d in have.items() if n.startswith(("from/", "to/"))} == wanted, sorted(have)
        assert (out / "home/from/made").is_dir()


PARTS_CARD = ROOT / "target/test-parts-card.img"


def traffic(qmp_path):
    """How many bytes were read from the card and written to it since the start."""
    return sum(one["stats"]["rd_bytes"] + one["stats"]["wr_bytes"] for one in command(qmp_path, "query-blockstats"))


def partitions(me, sticks, folder, qmp_path, wait, port):
    """Disks down to their blocks: shown, checked, copied into a file while a game runs, and changed by a person at the keyboard."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    answered, ask = asker(wait, port)
    me.call(ssh_ports[port])
    time.sleep(1)
    keys.press("127.0.0.1", "=2c", port=port)
    assert wait("post: over", timeout=60), "the start was never told to its end"

    def runs(line):
        """However slow the computer is today: it may take its time as long as it gets on, which the traffic of the card tells."""
        one = concurrent.futures.ThreadPoolExecutor(1)
        done, far, begin = one.submit(me.run, line, timeout=1200), None, time.monotonic()
        # Whoever gives up doesn't wait for it: it ends with QEMU.
        one.shutdown(wait=False)
        since = begin
        while not concurrent.futures.wait([done], timeout=5).done:
            if (now := traffic(qmp_path)) != far:
                far, since = now, time.monotonic()
            assert time.monotonic() - since < 120, f"{line}: nothing has moved for two minutes, after {time.monotonic() - begin:.0f} s and {far} bytes"
        return done.result()

    def says(line, code=0):
        r = runs(line)
        assert r.returncode == code, (line, r)
        return (r.stdout + r.stderr).decode()

    def does(line, name, until):
        keys.press("127.0.0.1", *typed(line), "=28", port=port)
        question(ask, wait, "Go on")
        keys.press("127.0.0.1", "=4f", "@0.3", "=28", "@1", *typed(name), "=28", port=port)
        # Most of this is between the memory and a made-up stick, where nobody sees how far it is.
        end = time.monotonic() + 600
        while not re.search(until, shown := says("part"), re.M):
            assert time.monotonic() < end, f"{line}: {shown}"
            time.sleep(0.5)

    shown = says("part")
    print(re.sub("^", "    ", shown.strip(), flags=re.M), flush=True)
    for row in (r"^card .* SD card, MBR$", r"^ +card:1 .* FAT32 .* /$", r"^1 +16G .*, MBR$", r"^ +1:1 .* FAT32 .* /usb/FULL$", r"^ +2:1 .* FAT32 .* /usb/SMALL$"):
        assert re.search(row, shown, re.M), (row, shown)
    for which in ("card:1", "1:1", "2:1"):
        assert "all is in order" in says(f"part check {which}")
    assert "only a person" in says("part remove 2:1", 1)
    assert "started from it" in says("part remove card:1", 1)
    # A game goes on while a disk is read, and the card, and a file is written.
    ask("start|/games/c64/Probe.prg", 'Ok("done")')
    assert wait("game in "), "no game"
    time.sleep(2)
    turned(wait, answered, "longest turn before")
    assert "compared" in says("part copy 2 /home/small.img.gz")
    # The game saves its state every minute: then the copy has to say that it is none.
    r = runs("part copy card:1 /usb/FULL/card.img.gz")
    assert b"compared" in r.stdout if r.returncode == 0 else b"written there meanwhile" in r.stderr or b"isn't what is on card:1" in r.stderr, r
    turned(wait, answered, "longest turn while disks are copied")
    left = wait.log().count("mode 480p60 after")
    ask("end|", 'Ok("done")')
    assert wait("mode 480p60 after", left + 1, timeout=60), "it doesn't end"
    time.sleep(1)
    assert "compared" in says("part copy card:1 /usb/FULL/card.img.gz")
    does("part resize 1:1 2G", "FULL", r"^ +1:1 +2\.0G  FAT32 .* /usb/FULL$")
    does("part add -t exfat -n MORE -s 4G 1", "FULL", r"^ +1:2 +4\.0G  exFAT .* /usb/MORE$")
    does("part resize 1:2 6G", "FULL", r"^ +1:2 +6\.0G  exFAT .* /usb/MORE$")
    does("part copy /home/small.img.gz 2", "SMALL", r"^ +2:1 .* FAT32 .* /usb/SMALL$")
    for which in ("1:1", "1:2", "2:1"):
        assert "all is in order" in says(f"part check {which}")
    says("echo more > /usb/MORE/more.txt; sync")
    assert me.copy("me:/home/small.img.gz", "me:/usb/FULL/card.img.gz", folder).returncode == 0
    quiet(answered)
    sticks.fetch(qmp_path, 0)
    sticks.fetch(qmp_path, 1, folder / "after.img")


def test_parts():
    fill_states(PARTS_CARD)
    subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-files", "--example", "volume"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as folder:
        folder = pathlib.Path(folder)
        me, sticks = ssh_test.Pc(folder, "me", 0), Sticks(folder)
        (folder / "ssh").mkdir()
        (folder / "apps").mkdir()
        (folder / "home").mkdir()
        shutil.copy(ROOT / "target/apps/commands.app", folder / "apps")
        shutil.copy(f"{me.key}.pub", folder / "ssh/authorized_keys")
        subprocess.run(["mcopy", "-s", "-i", f"{PARTS_CARD}@@1048576", folder / "ssh", folder / "apps", folder / "home", "::"], check=True)
        (folder / "a file.bin").write_bytes(PANES_BIG)
        sticks.make_large(0, "FULL", 16, 16 << 30)
        sticks.make(1, "SMALL")
        sticks.put(1, folder / "a file.bin")
        before = sticks.files[1].read_bytes()
        log = run("parts", "sticks", "ready", functools.partial(partitions, me, sticks, folder), ("-drive", f"if=sd,format=raw,file={PARTS_CARD}", *sticks.extra(), *sticks.there(0, 1)))
        assert "PANIC" not in log and "EXCEPTION" not in log
        # What others say of it.
        sticks.check_two(0)
        assert sticks.get_large(0, "more.txt") == b"more\n"
        copy = gzip.decompress((folder / "small.img.gz").read_bytes())
        for data in (copy, (folder / "after.img").read_bytes()):
            assert len(data) == len(before)
            (folder / "look.img").write_bytes(data)
            check_card(folder / "look.img")
            r = subprocess.run(["mtype", "-i", f"{folder / 'look.img'}@@1048576", "::a file.bin"], check=True, stdout=subprocess.PIPE)
            assert r.stdout == PANES_BIG
        (folder / "look.img").write_bytes(bytes(1 << 20) + gzip.decompress((folder / "card.img.gz").read_bytes()))
        r = subprocess.run(["mtype", "-i", f"{folder / 'look.img'}@@1048576", "::games/c64/Disk.d64"], check=True, stdout=subprocess.PIPE)
        assert r.stdout == PARTS_CARD.with_suffix(".d64").read_bytes()
        check_card(PARTS_CARD)


def aside(me, qmp_path, wait, port):
    """Programs of the shell are switched like games: a text that isn't saved, a story and a game, with the keys at the device."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press, (answered, ask) = functools.partial(keys.press, "127.0.0.1", port=port), asker(wait, port)
    me.call(ssh_ports[port])
    time.sleep(1)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    there = ssh_test.Terminal(me)
    there.until("^/", 60)
    super_tab = "=2b+e3"
    game = lambda frozen: ask("guest|", f'Ok("Some(Guest {{ title: \\"Probe\\", folder: \\"/c64\\", frozen: {frozen}')
    press(*typed("edit /home/notes.txt"), ENTER, "@1", *typed("not saved"), "@0.5")
    there.until(r"^ *1 not saved", 30)
    # To the prompt and back, and what was typed is still there.
    press(TO_SHELL)
    there.until(r"edit notes\.txt stands still", 30)
    press(*typed("echo at the prompt"), ENTER)
    there.until(r"^at the prompt", 30)
    press(TO_SHELL)
    there.until(r"^ *1 not saved", 30)
    press(*typed(" yet"))
    there.until(r"^ *1 not saved yet", 30)
    press(TO_SHELL, "@1", *typed("run czech"), ENTER)
    there.until(r"MORE", 60)
    press(TO_SHELL, "@1", *typed("ps"), ENTER)
    there.until(r"501 frozen .*edit notes\.txt", 30)
    there.until(r"502 (frozen|running) .*czech", 30)
    press(*typed("run /games/c64/probe.prg"), ENTER)
    assert wait("it has begun", timeout=60), "no game"
    time.sleep(1)
    # Round all that is open, twice: the text, the story, the prompt, the game.
    for _ in range(2):
        press(super_tab)
        there.until(r"^ *1 not saved yet", 30)
        game("true")
        press(super_tab)
        there.until(r"MORE", 30)
        press(super_tab, "@0.5", *typed("echo round"), ENTER)
        there.until(r"^round", 30)
        press(super_tab, "@0.5")
        game("false")
    # From the game to the shell and back.
    press(TO_SHELL, "@0.5")
    game("true")
    press(TO_SHELL, "@0.5")
    game("false")
    press(TO_SHELL, "@0.5", *typed("reboot"), ENTER)
    there.until(r"notes\.txt is still open and isn't saved", 30)
    screenshot(qmp_path, "qemu-aside")
    press(ESCAPE, "@0.5", *typed("kill -9 501 502"), ENTER)
    there.until(r"czech is ended", 30)
    quiet(answered)


ASIDE_CARD = ROOT / "target/test-aside-card.img"


def test_aside():
    fill_states(ASIDE_CARD)
    add_commands(ASIDE_CARD)
    with tempfile.TemporaryDirectory() as folder:
        me, tmp = ssh_test.Pc(folder, "me", 0), pathlib.Path(folder, "card")
        for name, data in {"ssh/authorized_keys": pathlib.Path(f"{me.key}.pub").read_bytes(), "home/notes.txt": b"", "games/story/Czech.z5": (ROOT / "crates/story/tests/czech.z5").read_bytes()}.items():
            (tmp / name).parent.mkdir(parents=True, exist_ok=True)
            (tmp / name).write_bytes(data)
        subprocess.run(["mcopy", "-s", "-o", "-i", f"{ASIDE_CARD}@@1048576", tmp / "home", tmp / "ssh", tmp / "games", "::"], check=True)
        log = run("aside", "keys", "ready", functools.partial(aside, me), ("-drive", f"if=sd,format=raw,file={ASIDE_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log
        check_card(ASIDE_CARD)


BROKEN_CARD = ROOT / "target/test-broken-card.img"
KEYBOARD_CARD = ROOT / "target/qemu-keyboard.img"
SLOW_CARD = ROOT / "target/qemu-slow.img"
LATE_CARD = ROOT / "target/test-late-card.img"


def test_broken_card():
    """A folder that never ends, then a card without a file system: both end with a word about it."""
    make_card(BROKEN_CARD)
    files = f"{BROKEN_CARD}@@1048576"
    subprocess.run(["mmd", "-i", files, "::games", "::games/c64"], check=True)
    with tempfile.TemporaryDirectory() as tmp:
        paths = [pathlib.Path(tmp, f"A game with a long name, number {i}.prg") for i in range(60)]
        for path in paths:
            path.write_bytes(b"x" * 10)
        subprocess.run(["mcopy", "-i", files, *paths, "::games/c64"], check=True)
    chain = subprocess.run(["mshowfat", "-i", files, "::games/c64"], check=True, stdout=subprocess.PIPE, text=True).stdout
    clusters = [int(n) for n in re.findall(r"\d+", chain.split("c64", 1)[1].split("/")[-1])]
    data = bytearray(BROKEN_CARD.read_bytes())
    start = 1 << 20
    reserved, size = struct.unpack_from("<H", data, start + 14)[0], struct.unpack_from("<I", data, start + 36)[0]
    # Not from the last one: there the entries end.
    for fat in range(2):
        struct.pack_into("<I", data, start + (reserved + fat * size) * 512 + (clusters[-1] - 1) * 4, clusters[0])
    BROKEN_CARD.write_bytes(data)

    def opened(text):
        def go(_, wait, port):
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            keys.press("127.0.0.1", "m0", port=port)
            assert wait(text), f"no {text!r}"
            # Still there
            keys.press("127.0.0.1", "0", port=port)
            assert wait(text, 2), f"no second {text!r}"
        return go

    drive = ("-drive", f"if=sd,format=raw,file={BROKEN_CARD}")
    log = run("folder without an end", "keys", "ready", opened("1 damaged folders"), drive)
    assert "PANIC" not in log and "EXCEPTION" not in log
    data[start:start + 512] = bytes(512)
    BROKEN_CARD.write_bytes(data)
    log = run("card without a file system", "keys", "ready", opened("games not read: Damaged"), drive)
    assert "PANIC" not in log and "EXCEPTION" not in log


def test_keyboard():
    """A card where nothing was ever set: which keyboard it is is asked once, and only if there is one."""
    make_card(KEYBOARD_CARD)
    asked, new = "asks which keyboard it is", "nothing was ever set on this card"

    def start(there, then):
        def after(qmp_path, wait, port):
            press = functools.partial(keys.press, "127.0.0.1", port=port)
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            _, ask = asker(wait, port)
            if there:
                ask("a keyboard|", 'Ok("done")')
            press("=2c")
            assert wait("post: over"), "the start was never told to its end"
            time.sleep(1)
            then(qmp_path, wait, port, press, ask)
        return run("keyboard", "keys", "ready", after, ("-drive", f"if=sd,format=raw,file={KEYBOARD_CARD}"))

    def without(_, wait, port, press, ask):
        # Only a pad or somebody in the network: it doesn't ask, also not once something else was set.
        press(*typed("volume 40"), ENTER)
        assert wait("settings 1 saved"), "not saved"

    def says_us(qmp_path, wait, port, press, ask):
        screenshot(qmp_path, "qemu-keyboard")
        press("=18")
        assert wait("settings 2 saved"), "not saved"
        ask("setting|keyboard", 'Ok("Some(Setting { value: 2')
        # The next line is one of the shell, on that keyboard.
        press(*typed("volume 30"), ENTER)
        assert wait("settings 3 saved"), "no line after it"

    def knows(_, wait, port, press, ask):
        ask("setting|keyboard", 'Ok("Some(Setting { value: 2')

    log = start(False, without)
    assert new in log and asked not in log
    log = start(True, says_us)
    assert new in log and log.count(asked) == 1
    log = start(True, knows)
    assert "settings 3\n" in log.replace("\r", "") and new not in log and asked not in log
    KEYBOARD_CARD.unlink()


def test_slow_text():
    """A terminal of 300 baud, which a kernel for tests is only once somebody wants it: no other test waits for text."""
    make_card(SLOW_CARD)

    def lit(qmp_path):
        screenshot(qmp_path, "qemu-slow")
        data = (ROOT / "target/qemu-slow.ppm").read_bytes()
        return sum(b > 100 for b in data[-3 * 720 * 400::3])

    def slow(qmp_path, wait, port):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        press, (_, ask) = functools.partial(keys.press, "127.0.0.1", port=port), asker(wait, port)
        ask("setting|baud", 'Ok("Some(Setting { value: 0, min: 0, max: 115200')
        press("=2c")
        assert wait("post: over"), "the start was never told to its end"
        press(*typed("baud 300"), ENTER)
        assert wait("settings 1 saved"), "not saved"
        ask("setting|baud", 'Ok("Some(Setting { value: 300')
        press(*typed("clear"), ENTER, "@0.5", *typed("help ls"), ENTER, "@1")
        first = lit(qmp_path)
        time.sleep(3)
        second = lit(qmp_path)
        # Any key shows the rest: shift is none, and a letter is also typed.
        press("=1b", "@1")
        third = lit(qmp_path)
        time.sleep(1)
        assert first * 1.2 < second < third * 0.9, (first, second, third)
        assert abs(lit(qmp_path) - third) < third * 0.1, "something still comes"
        # A program that fills the screen, too; and a key there shows the rest and does what it does.
        press("=2a", *typed("seq 100000 100200 | less"), ENTER, "@1.5")
        first = lit(qmp_path)
        time.sleep(2)
        second = lit(qmp_path)
        shutil.copy(ROOT / "target/qemu-slow.ppm", ROOT / "target/qemu-slow-less.ppm")
        press("=51", "@1.5")
        third = lit(qmp_path)
        assert first * 1.2 < second < third * 0.7, ("less", first, second, third)
        time.sleep(1)
        assert abs(lit(qmp_path) - third) < third * 0.1, "something of less still comes"
        press("=14", "@0.3", "=04")
        press("=2a", *typed("baud off"), ENTER)
        assert wait("settings 2 saved"), "not saved"
        # The letters as one likes them, kept too.
        press(*typed("tick beep"), ENTER, *typed("tick-volume 60"), ENTER, *typed("tick-pitch 2000"), ENTER, "@0.5")
        for line in ("tick|, value: 2", "tick-volume|, value: 60", "tick-pitch|, value: 2000"):
            name, value = line.split("|, ")
            ask(f"setting|{name}", f'Ok("Some(Setting {{ {value}')
        # All in one line, in any order.
        press(*typed("tick click pitch 800 volume 40"), ENTER, "@0.5")
        for line in ("tick|, value: 3", "tick-volume|, value: 40", "tick-pitch|, value: 800"):
            name, value = line.split("|, ")
            ask(f"setting|{name}", f'Ok("Some(Setting {{ {value}')

    log = run("slow text", "keys", "ready", slow, ("-drive", f"if=sd,format=raw,file={SLOW_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log
    SLOW_CARD.unlink()


SAVER_CARD = ROOT / "target/qemu-saver.img"


def test_saver():
    """What comes when nobody presses a key: chosen in the shell, kept over a restart, and the key that ends it does nothing else."""
    make_card(SAVER_CARD)

    def light(qmp_path):
        screenshot(qmp_path, "qemu-saver")
        data = (ROOT / "target/qemu-saver.ppm").read_bytes().split(b"\n", 3)[3]
        return sum(data[::97]) / len(data[::97]), len({data[i:i + 3] for i in range(0, len(data), 3)})

    def first(qmp_path, wait, port):
        press, (_, ask) = functools.partial(keys.press, "127.0.0.1", port=port), asker(wait, port)

        def until(what, good, timeout=20):
            end = time.monotonic() + timeout
            while not good(*(now := light(qmp_path))):
                assert time.monotonic() < end, f"{what}: {now}"
                time.sleep(0.3)

        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        ask("setting|saver", 'Ok("Some(Setting { value: 1, min: 0, max: 9')
        ask("setting|saver-after", 'Ok("Some(Setting { value: 10, min: 1, max: 600')
        press("=2c")
        assert wait("post: over"), "the start was never told to its end"
        press(*typed("clear"), ENTER, "@1")
        _, few = light(qmp_path)
        press(*typed("saver plasma"), ENTER)
        assert wait("saver: plasma"), "saver doesn't show it"
        until("no plasma", lambda mean, colours: colours > 4 * few)
        ask("setting|saver", 'Ok("Some(Setting { value: 1,')
        # An e, which would stand before the next line, and that would be no command.
        press("=08")
        until("no shell after it", lambda mean, colours: colours <= few)
        press(*typed("mkdir /home/one"), ENTER, "@1")
        ask("entry|/home/one", 'Ok("Entry')
        press(*typed("saver black"), ENTER)
        assert wait("saver: black"), "no black"
        until("not black", lambda mean, colours: colours == 1 and mean == 0)
        # The menu opens nothing here, it is a key as all others.
        press("m", "@1")
        until("the menu is open", lambda mean, colours: 1 < colours <= few)
        press(*typed("set saver bars; set saver-after 1"), ENTER)
        ask("setting|saver-after", 'Ok("Some(Setting { value: 1,')
        assert wait("settings 1 saved"), "not saved"
        # A command at work keeps it away for longer than the minute.
        press(*typed("sleep 75; mkdir /home/two"), ENTER)
        assert not wait("saver: bars", timeout=70), "it comes over a command"
        ask("setting|saver", 'Ok("Some(Setting { value: 5,')
        assert wait("saver: bars", timeout=90), "it never comes by itself"
        ask("entry|/home/two", 'Ok("Entry')
        press("=08", "@1")

    def second(_, wait, port):
        _, ask = asker(wait, port)
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        ask("setting|saver", 'Ok("Some(Setting { value: 5,')
        ask("setting|saver-after", 'Ok("Some(Setting { value: 1,')

    for name, after in (("screen savers", first), ("screen savers kept", second)):
        log = run(name, "keys", "ready", after, ("-drive", f"if=sd,format=raw,file={SAVER_CARD}"))
        assert "PANIC" not in log and "EXCEPTION" not in log
    SAVER_CARD.unlink()


def test_late_card():
    """A card that doesn't start any more: why an update is refused is said, and once it starts it is taken, with the key on it."""
    make_card(LATE_CARD)
    subprocess.run(["mcopy", "-i", f"{LATE_CARD}@@1048576", ROOT / "target/other.pub", "::update.pub"], check=True)

    def late(_, wait, port):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        _, ask = asker(wait, port)
        ask("write|/a.txt|0|here", 'Ok("done")')
        ask("refuse|1000", 'Ok("Err(')
        assert wait("card: not started with two tries"), "not tried again"
        # Until something asks the card itself again, what was read before still answers. Whatever was on its way to it tells another error.
        assert wait("card: Card("), "nobody noticed"
        ask("read|/a.txt|0|9", "Err(NoCard)")
        assert "the card can't be read, nor the key on it" in update(port, "run", ROOT / "target/other.key", "keys"), "not told why"
        assert wait("update refused: wrong signature: the card can't be read"), "not in the log"
        ask("refuse|0", "Ok(")
        assert wait("card: it is there now"), "not taken when it is there"
        ask("read|/a.txt|0|9", "Ok(")
        assert "wrong signature: this update isn't signed with the key in update.pub" in update(port, "run", ROOT / "target/test.key", "keys"), "the key on the card doesn't count"

    log = run("card that comes later", "keys", "ready", late, ("-drive", f"if=sd,format=raw,file={LATE_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log


def slow_settings(qmp_path, wait, port):
    """Somebody goes on pressing keys while the settings get on a slow card."""
    assert wait("address 10.0.2.15/24"), "no address from DHCP"
    press = functools.partial(keys.press, "127.0.0.1", port=port)
    press("=2c")
    assert wait("post: over"), "the start was never told to its end"
    # The first time makes the file.
    press("-")
    assert wait("settings 1 saved", timeout=20), "not saved"
    command(qmp_path, "block_set_io_throttle", device="sd0", bps=0, bps_rd=0, bps_wr=0, iops=0, iops_rd=0, iops_wr=6)

    def meanwhile(before, way, there, count=1):
        n = wait.log().count("saved in") + 1
        press(*before)
        assert f"settings {n} saved" not in wait.log(), "saved too soon"
        press(way)
        during = f"settings {n} saved" not in wait.log()
        assert wait(f"settings {n} saved", timeout=20), "not saved"
        print("stall", way, "pressed while it wrote:", during, re.findall(r"settings \d+ saved in \d+ us", wait.log())[-1], flush=True)
        assert wait(there, count), f"keys pressed meanwhile are lost: {way}"

    # Written 3 s after the last change, or once the page is left that shows it.
    meanwhile(["-", "@3.2"], "m11", "mode 240p60 after")
    meanwhile(["-", "@3.2"], "bb", "mode 480p60 after")
    command(qmp_path, "block_set_io_throttle", device="sd0", bps=0, bps_rd=0, bps_wr=0, iops=0, iops_rd=0, iops_wr=0)

    # A turn that takes long gets several keys at once: however they are divided, each means the same.
    trials, lost = wait.log().count("mode 240p60 after"), []
    for cuts in range(32):
        press("m9", "@0.3", "r", "@0.2")
        keys_, groups = "lbbm11", [""]
        for i, key in enumerate(keys_):
            groups[-1] += key
            if i < 5 and cuts >> i & 1:
                groups.append("")
        for group in groups:
            command(qmp_path, "stop")
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
                for key in group:
                    s.sendto(b"LB-KEY" + key.encode(), ("127.0.0.1", port))
            time.sleep(0.05)
            command(qmp_path, "cont")
            time.sleep(0.15)
        if wait("mode 240p60 after", trials + 1, timeout=2):
            trials += 1
        else:
            lost.append("|".join(groups))
        press("b", "@0.5", "b", "b", "@0.3")
    assert not lost, f"keys at once mean something else: {lost}"


def test_slow_settings():
    make_card(STALL_CARD)
    run("slow_settings", "keys", "ready", slow_settings, ("-drive", f"if=sd,format=raw,file={STALL_CARD}"))


def test_menu():
    make_card(MENU_CARD)
    log = run("menu", "keys", "ready", menu, ("-drive", f"if=sd,format=raw,file={MENU_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log
    files = f"{MENU_CARD}@@1048576"
    text = subprocess.run(["mtype", "-i", files, "::system/BEAM-A.CFG"], check=True, stdout=subprocess.PIPE, text=True).stdout
    assert "\nvolume 85\n" in text and "\nshift 480i60 2 1 -5 -4\n" in text, text


KEPT_CARD = ROOT / "target/test-kept-card.img"


def test_kept():
    """What is set gets on the card while a game runs and while a file is written, and right before another kernel or a restart it isn't lost, although
    it isn't saved at once."""
    def set_and_go(_, wait, port):
        answered, ask = asker(wait, port)
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        ask("setting|volume", 'Ok("Some(Setting { value: 100')
        ask("set|volume|40", 'Ok("done")')
        assert update(port, "run", ROOT / "target/test.key", "keys").startswith("OK")
        assert wait("address 10.0.2.15/24", 2), "the next kernel didn't start"
        ask("setting|volume", 'Ok("Some(Setting { value: 40')

        ask("start|/games/c64/Probe.prg", 'Ok("done")')
        ask("set|volume|50", 'Ok("done")')
        assert wait("settings 2 saved", timeout=20), "not saved while a game runs"
        # The shell always wants the card for something else.
        # It came with the first setting, which was in there before the other kernel began.
        ask("entry|/home/autoexec.sh", 'Ok("Entry')
        ask("pour|/home/long.bin|64|8", 'Ok("')
        ask("freeze|", 'Ok("done")')
        press = functools.partial(keys.press, "127.0.0.1", port=port)
        press("=2c", "@0.5", *typed("cp /home/long.bin /home/more.bin; echo so weit > /home/after.txt"), ENTER)
        ask("set|volume|60", 'Ok("done")')
        assert wait("settings 3 saved", timeout=60), "not saved while a file is written"
        ask("entry|/home/after.txt", "Err(NotFound)")
        end = time.monotonic() + 120
        while not answered("entry|/home/after.txt", 'Ok("Entry', 2):
            assert time.monotonic() < end, "the file isn't copied"

        ask("set|volume|70", 'Ok("done")')
        press("=4c+e0+e2")
        assert wait("restart by Ctrl+Alt+Del") and wait("address 10.0.2.15/24", 3, timeout=40), "no restart"
        ask("setting|volume", 'Ok("Some(Setting { value: 70')
        assert "all at once" not in wait.log()

    fill_states(KEPT_CARD)
    log = run("settings before a restart", "keys", "ready", set_and_go, ("-drive", f"if=sd,format=raw,file={KEPT_CARD}"))
    assert "PANIC" not in log and "EXCEPTION" not in log


SYSTEM_CARD = ROOT / "target/test-system-card.img"


def test_system():
    """A card of an older kernel: Flyback's own files come to /system, and nothing is left for that kernel (since 0.2.0). The power cut at every
    step, and the copies of 0.1.0, are in crates/files/tests."""
    fill_states(SYSTEM_CARD)
    card = f"{SYSTEM_CARD}@@1048576"
    do = lambda *words, **more: subprocess.run([words[0], "-i", card, *words[1:]], check=True, stdout=subprocess.PIPE, **more).stdout
    has = lambda path: subprocess.run(["mtype", "-i", card, f"::{path}"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout
    old = {"ssh/authorized_keys": b"# nobody\n", "ssh/known_hosts": b"other key\n", "ssh/apps": b"weather yes\n", "ssh/mounts": b"nonsense\n"}
    new = {"ssh/authorized_keys": "system/ssh/authorized_keys", "ssh/known_hosts": "system/ssh/known_hosts", "ssh/apps": "system/permissions", "ssh/mounts": "system/mounts"}

    def start(name, then):
        def go(_, wait, port):
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            then(wait, asker(wait, port)[1])
        log = run(f"own files, {name}", "keys", "ready", go, ("-drive", f"if=sd,format=raw,file={SYSTEM_CARD}", *device_tree(0, 1700000000)))
        for bad in ("PANIC", "EXCEPTION", "not saved", "doesn't come to", "NOT everything"):
            assert bad not in log, bad
        check_card(SYSTEM_CARD, behind=True)

    def volume(wait, ask, before, after, number):
        ask("setting|volume", f'Ok("Some(Setting {{ value: {before},')
        ask(f"set|volume|{after}", 'Ok("done")')
        assert wait(f"settings {number} saved", timeout=20), "not saved"
        time.sleep(1)

    def fresh(wait, ask):
        assert wait("system: Flyback's own files are in /system"), "no move"
        volume(wait, ask, 100, 50, 1)

    def moves(wait, ask):
        assert wait("system: Flyback's own files are in /system"), "no move"
        ask("read|/system/permissions|0", 'Ok("12 ')
        # They come to the new place on their own.
        assert wait("settings 2 saved", timeout=20), "the settings stay where they were"
        volume(wait, ask, 50, 60, 3)
        assert wait("system: the copies for older kernels are gone", timeout=20), "there are still two of each"
        time.sleep(1)

    def again(wait, ask):
        ask("setting|volume", 'Ok("Some(Setting { value: 60,')
        time.sleep(1)

    start("a new card", fresh)
    assert b"volume 50" in has("system/BEAM-B.CFG") + has("system/BEAM-A.CFG") and not has("BEAM-A.CFG") + has("BEAM-B.CFG")
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        name = next(n for n in ("BEAM-A.CFG", "BEAM-B.CFG") if has(f"system/{n}"))
        do("mcopy", f"::system/{name}", tmp / name)
        do("mdeltree", "::system")
        (tmp / "ssh").mkdir()
        for path, data in old.items():
            (tmp / path).write_bytes(data)
        do("mcopy", "-s", tmp / "ssh", tmp / name, "::")
        start("an older kernel's card", moves)
        assert all(has(new[path]) == data and not has(path) for path, data in old.items())
        settings = ("BEAM-A.CFG", "BEAM-B.CFG")
        assert any(b"volume 60" in has(f"system/{n}") and b"number 3" in has(f"system/{n}") for n in settings) and not any(has(n) for n in settings)
        # The older kernel once more, which has let somebody in.
        (tmp / "ssh/authorized_keys").write_bytes(b"# somebody\n")
        do("mmd", "::ssh")
        do("mcopy", "-o", tmp / "ssh/authorized_keys", "::ssh/")
        start("the older kernel was there again", again)
        assert has("system/ssh/authorized_keys") == old["ssh/authorized_keys"], "it lets another one in"


TIDY_CARD = ROOT / "target/test-tidy-card.img"


def test_tidy():
    """A start from the card: /tmp is empty, the user's folders are there, scripts come from /programs to /home/bin, and `ls /` has only what is the user's."""
    fill_states(TIDY_CARD)
    card = f"{TIDY_CARD}@@1048576"
    has = lambda path: subprocess.run(["mtype", "-i", card, f"::{path}"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout
    files = {"tmp/a.txt": b"old", "tmp/deep/er/b.txt": b"old", "programs/one.sh": b"echo one > /home/one.txt\n", "programs/two.sh": b"echo old\n", "programs/more/three.sh": b"echo three\n",
             "home/bin/two.sh": b"echo new > /home/two.txt\n", "system/old-tmp/left.txt": b"the power went", "saves/C64/C64.CFG": b"run-ahead 1\n", "map.dat": b"mine"}
    with tempfile.TemporaryDirectory() as tmp:
        for path, data in files.items():
            (file := pathlib.Path(tmp, path)).parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(data)
        subprocess.run(["mcopy", "-s", "-i", card, *(str(p) for p in pathlib.Path(tmp).iterdir()), "::"], check=True)
    extra = ("-drive", f"if=sd,format=raw,file={TIDY_CARD}")

    def ram(_, wait, port):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        answered, ask = asker(wait, port)
        ask("entry|/tmp/a.txt", 'Ok("Entry')
        # The first start writes a little: the power going in the middle of that may leave a cluster nobody has.
        quiet(answered)

    def go(_, wait, port):
        assert wait("tidy: 2 things in /tmp go") and wait("tidy: /programs/one.sh is in /home/bin now") and wait("tidy: /programs/more is in"), "not tidy"
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        answered, ask = asker(wait, port)
        for path in ("/tmp/a.txt", "/tmp/deep", "/system/old-tmp", "/programs/one.sh"):
            ask(f"entry|{path}", "Err(NotFound)")
        for path in ("/tmp", "/music", "/pictures", "/apps", "/home/bin/more/three.sh", "/programs/two.sh"):
            ask(f"entry|{path}", 'Ok("Entry')
        press = functools.partial(keys.press, "127.0.0.1", port=port)
        # The first key ends the start screen.
        press("=2c", "@0.5", *typed("one; two; ls / > /home/ls.txt; ls -a / > /home/all.txt; ls /saves /saves/c64 > /home/saves.txt; echo so weit > /home/end.txt"), ENTER)
        end = time.monotonic() + 40
        while not answered("read|/home/end.txt|0", 'Ok("8 ', 1):
            assert time.monotonic() < end, "it never ends"
        # Not just off: the line itself is still being written into the history, and that would leave a cluster nobody has.
        press(*typed("reboot"), ENTER)
        assert wait("card: all written"), "not all written"

    log = run("tidy, from RAM", "keys", "ready", ram, extra)
    assert "tidy:" not in log
    check_card(TIDY_CARD, behind=True)
    log += run("tidy", "keys", "ready", go, (*extra, *device_tree(0, 1700000000)))
    assert "PANIC" not in log and "EXCEPTION" not in log
    check_card(TIDY_CARD, behind=True)
    assert has("home/one.txt") == b"one\n" and has("home/two.txt") == b"new\n"
    shown, all = has("home/ls.txt").decode().split(), has("home/all.txt").decode().split()
    assert shown == ["apps", "games", "home", "music", "pictures", "programs", "roms", "saves", "map.dat"], shown
    assert {"tmp", "system", "config.txt", "kernel8.img", *shown} <= {n.lower() for n in all}, all
    assert "c64" in has("home/saves.txt").decode() and "C64" not in has("home/saves.txt").decode(), has("home/saves.txt")


AUTOEXEC_CARD = ROOT / "target/test-autoexec-card.img"


def test_autoexec():
    """/home/autoexec.sh runs without anybody, and is left out: once after a start that ended in it, on a trial, with Shift, and by the switch."""
    fill_states(AUTOEXEC_CARD)
    add_commands(AUTOEXEC_CARD)
    card = f"{AUTOEXEC_CARD}@@1048576"
    has = lambda path: subprocess.run(["mtype", "-i", card, f"::{path}"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout
    begins, over = "autoexec: begins", "autoexec: noted that it is over: Ok"
    # It begins behind the self test, 5 s after the start on a computer with nothing else to do.
    late = 20

    def start(name, script, then, trial=0):
        with tempfile.NamedTemporaryFile() as f:
            f.write(script.encode())
            f.flush()
            subprocess.run(["mmd", "-D", "s", "-i", card, "::home"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            subprocess.run(["mcopy", "-o", "-i", card, f.name, "::home/autoexec.sh"], check=True)

        def go(_, wait, port):
            press = functools.partial(keys.press, "127.0.0.1", port=port)
            then(wait, press, *asker(wait, port))
        log = run(f"autoexec, {name}", "keys", "ready", go, ("-drive", f"if=sd,format=raw,file={AUTOEXEC_CARD}", *device_tree(trial, 1700000000)))
        assert "PANIC" not in log and "EXCEPTION" not in log
        check_card(AUTOEXEC_CARD, behind=True)

    def through(wait, press, answered, ask):
        # The first ed loads and checks its file, seconds on a busy computer.
        assert wait(begins, timeout=late) and wait(over, timeout=40), "it doesn't run"
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        # What it set is there for whoever types.
        press(*typed("echo $x > /home/typed.txt"), ENTER)
        end = time.monotonic() + 20
        while not answered("read|/home/typed.txt|0", 'Ok("2 ', 1):
            assert time.monotonic() < end, "nobody can type"

    def plays(wait, press, answered, ask):
        assert wait(begins, timeout=late) and wait("it has begun", timeout=30), "no game"
        time.sleep(1)
        assert over not in wait.log()

    def left_out(why):
        def go(wait, press, answered, ask):
            assert wait(f"autoexec: autoexec.sh {why}", timeout=late), "not left out"
            time.sleep(2)
            assert begins not in wait.log()
        return go

    def shift(wait, press, answered, ask):
        end = time.monotonic() + 30
        while "autoexec: " not in wait.log():
            assert time.monotonic() < end, "nothing is said"
            press("=e1")
            time.sleep(0.05)
        left_out("is left out: Shift")(wait, press, answered, ask)

    def switch(wait, press, answered, ask):
        assert wait(begins, timeout=late) and wait("address 10.0.2.15/24"), "no start"
        ask("set|autoexec|0", 'Ok("done")')
        assert wait(" saved", timeout=20) and wait(over), "not saved"
        time.sleep(1)

    def off(wait, press, answered, ask):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        ask("setting|autoexec", 'Ok("Some(Setting { value: 0')
        time.sleep(4)
        assert "autoexec: " not in wait.log()

    game = "echo begun >> /home/times.txt\nrun /games/c64/Probe.prg\n"
    # As an update leaves it. What it says is like what is there.
    with tempfile.NamedTemporaryFile() as f:
        f.write(has("config.txt"))
        f.flush()
        subprocess.run(["mcopy", "-i", card, f.name, "::tryboot.txt"], check=True)
    # With commands that aren't in the kernel, for which nobody can be asked.
    lines = "for i in 1 2 3; do printf 'a\\n'$i'\\n.\\nw /home/ed.txt\\n' | ed -s /home/ed.txt; done\n"
    start("to its end", f"x=5\nnosuch\necho 0 > /home/ed.txt\n{lines}echo $x > /home/out.txt\n", through)
    assert has("home/ed.txt") == b"0\n1\n2\n3\n", has("home/ed.txt")
    assert has("home/out.txt") == has("home/typed.txt") == b"5\n" and not has("system/begun.txt"), "its values are gone"
    # The power goes while a game runs that it has just started.
    start("a game", game, plays)
    assert has("system/begun.txt"), "no note"
    start("after that", game, left_out("is left out this time"))
    assert not has("system/begun.txt") and has("home/times.txt") == b"begun\n", "not only once"
    start("on trial", game, left_out("doesn't run while"), 1)
    start("with Shift", game, shift)
    start("the switch", "echo begun >> /home/times.txt\n", switch)
    start("switched off", game, off)
    assert has("home/times.txt") == b"begun\nbegun\n"


MENU_PART_CARD = ROOT / "target/test-menu-part-card.img"


def test_menu_part():
    """What is set in the menu gets into its part of /home/autoexec.sh, comes back with the next start, also on a card without any settings, and
    nobody's own lines change. In doubt the file stays as it is."""
    fill_states(MENU_PART_CARD)
    card = f"{MENU_PART_CARD}@@1048576"
    has = lambda path: subprocess.run(["mtype", "-i", card, f"::{path}"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout
    written, only_part = "autoexec: the settings are in it", "autoexec: has only the menu's settings"
    begin, end = b"# --- settings from the menu ---", b"# --- end of the menu's settings ---"
    # As another system writes it, with an end that no line has.
    own = b"# mine: \xe4\r\nalias ll='ls -l'\r\n\r\necho begun >> /home/times.txt"

    def put(data):
        subprocess.run(["mmd", "-D", "s", "-i", card, "::home"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        with tempfile.NamedTemporaryFile() as f:
            f.write(data)
            f.flush()
            subprocess.run(["mcopy", "-o", "-i", card, f.name, "::home/autoexec.sh"], check=True)

    def start(name, then):
        def go(_, wait, port):
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            answered, ask = asker(wait, port)
            then(wait, functools.partial(keys.press, "127.0.0.1", port=port), ask)
            quiet(answered)
        log = run(f"the menu's part, {name}", "keys", "ready", go, ("-drive", f"if=sd,format=raw,file={MENU_PART_CARD}", *device_tree(0, 1700000000)))
        assert "PANIC" not in log and "EXCEPTION" not in log
        check_card(MENU_PART_CARD, behind=True)
        assert not has("home/autoexec.sh.new0~"), "something is left beside it"
        return log, has("home/autoexec.sh")

    def is_set(ask, volume):
        ask("setting|volume", f'Ok("Some(Setting {{ value: {volume},')

    def sets(wait, press, ask):
        assert wait("autoexec: noted that it is over: Ok", timeout=60), "it doesn't run"
        # Some seconds later nothing was written just because of the start.
        time.sleep(5)
        assert written not in wait.log() and " saved" not in wait.log(), "written without a change"
        # A mode that has a place, the place of the picture on its page, and the volume.
        press("=2c", "@0.5", "m1", "3o")
        assert wait("mode 480i60 after"), "no other mode"
        press("bb", "m2", "rrd", "b", "b", "---")
        assert wait(written, timeout=30), "not written"

    def same(volume, *begins):
        def go(wait, press, ask):
            assert wait(begins[0] if begins else "autoexec: noted that it is over: Ok", timeout=60), "it doesn't run"
            time.sleep(5)
            is_set(ask, volume)
            assert written not in wait.log() and "it says the same" not in wait.log(), "written by the start"
        return go

    put(own)
    _, file = start("set", sets)
    lines = file.removesuffix(own).split(b"\r\n")
    assert file.endswith(own) and lines[0] == begin and lines[-2:] == [end, b""] and b"\n" not in b"".join(lines), file
    settings = [l for l in lines[1:-2] if not l.startswith(b"#")]
    volume = next(int(l.split()[1]) for l in settings if l.startswith(b"volume "))
    assert volume < 100 and b"geometry 480i60 x 2 y 1" in settings, settings

    log, after = start("the next start", same(volume))
    assert after == file and " saved" not in log, "the start changes something"

    # Another card: all that is known is in the file.
    for name in ("BEAM-A.CFG", "BEAM-B.CFG"):
        subprocess.run(["mdel", "-i", card, f"::system/{name}"], stderr=subprocess.DEVNULL)
        assert not has(f"system/{name}")
    log, after = start("without the card's settings", same(volume))
    assert after == file and " saved" in log, "not kept on the card"
    assert has("home/times.txt") == b"begun\n" * 3, has("home/times.txt")

    # With nothing else in it the start screen stays, and there is no note that could keep it from the next start.
    put(file.removesuffix(own))
    log, after = start("nothing but the part", same(volume, only_part))
    assert after == file.removesuffix(own) and "noted that" not in log and not has("system/begun.txt")

    # What 0.3.0 has written is written as it is typed now, before it runs.
    put(file.removesuffix(own).replace(end, b"mode start 288p50\r\n" + end))

    def renewed(wait, press, ask):
        assert wait(only_part, timeout=60), "it doesn't run"
        assert written in wait.log(), "it runs before it is written anew"
        is_set(ask, volume)
    log, after = start("from 0.3.0", renewed)
    assert after == file.removesuffix(own).replace(end, b"mode -s 288p50\r\n" + end), after

    # Half a part is nobody's to mend.
    damaged = file.replace(end + b"\r\n", b"")
    put(damaged)

    def louder(wait, press, ask):
        assert wait("autoexec: noted that it is over: Ok", timeout=60), "it doesn't run"
        ask("set|volume|90", 'Ok("done")')
        assert wait("autoexec: not written: ", timeout=30), "nothing is said"
        is_set(ask, 90)
    _, after = start("damaged", louder)
    assert after == damaged, after


NEWEST_CARD = ROOT / "target/test-newest-card.img"


def test_newest():
    """Settings and the state that a game goes on from are written into two files by turns: the newer one counts, whichever that is, and the older one
    if the power went while the newer one was written."""
    fill_states(NEWEST_CARD)
    # As from the card: else the settings are also written where an older kernel looks for them.
    extra = ("-drive", f"if=sd,format=raw,file={NEWEST_CARD}", *device_tree(0, 1700000000))
    volume, place, card = 'Ok("Some(Setting {{ value: {},', 0xC000, f"{NEWEST_CARD}@@1M"

    def files(*ends):
        """By their names. None of them moves while it is written, so this may also look while QEMU runs."""
        names = subprocess.run(["mdir", "-b", "-/", "-i", card, "::"], stdout=subprocess.PIPE, check=True, text=True).stdout.split("\n")
        return {n: subprocess.run(["mtype", "-i", card, n], stdout=subprocess.PIPE, check=True).stdout for n in names if n.lower().endswith(ends)}

    def numbers(data):
        """Of the settings: that of each block, or None."""
        return [int(m[1]) if (m := re.search(rb"\nnumber (\d+)\n", data[at:at + 512])) else None for at in range(0, len(data), 512)]

    def begins(wait, port, loud, text, start="/games/c64/Probe.prg"):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        ask = asker(wait, port)[1]
        if loud:
            ask("setting|volume", volume.format(loud))
        ask(f"start|{start}", 'Ok("done")')
        if text:
            assert wait("goes on"), "it begins anew"
            ask(f"read|/c64/memory|{place}", f'Ok("64 \\"{text}')
        return ask

    def ends(ask, wait, port):
        ask("end|", 'Ok("done")')
        quiet(asker(wait, port)[0])

    def makes(ask, wait, port, *steps):
        for loud, text in steps:
            # Settings aren't written as long as a game is heard.
            ends(ask, wait, port)
            n = wait.log().count(" saved in ")
            if loud:
                ask(f"set|volume|{loud}", 'Ok("done")')
                assert wait(" saved in ", n + 1, timeout=20), "settings not saved"
            n = wait.log().count("it has begun ")
            ask("start|/games/c64/Probe.prg", 'Ok("done")')
            # Whoever leaves while it still loads leaves no state.
            assert wait("it has begun ", n + 1, timeout=30), "it doesn't begin"
            ask(f"write|/c64/memory|{place}|{text}", 'Ok("done")')
        ends(ask, wait, port)

    def step(before, then, _qmp_path, wait, port):
        makes(begins(wait, port, *before), wait, port, *then)

    def slowly(qmp_path):
        command(qmp_path, "block_set_io_throttle", device="sd0", bps=0, bps_rd=0, bps_wr=0, iops=0, iops_rd=0, iops_wr=2)

    def soon(good, what):
        end = time.monotonic() + 40
        while not good():
            assert time.monotonic() < end, what
            time.sleep(0.01)

    def cut_settings(before, blocks, qmp_path, wait, port):
        """The power goes when so many blocks of the newer file are written."""
        ends(begins(wait, port, *before), wait, port)
        ask = asker(wait, port)[1]
        n = int(re.search(r"^settings (\d+)\s*$", wait.log(), re.M)[1]) + 1
        # Looked for where it lies: whoever asks mtools is too slow for half a second on a busy computer. After the first cut a part of it is new.
        with open(NEWEST_CARD, "rb", buffering=0) as image:
            at = [m.start() // 512 * 512 for m in re.finditer(rb"\nnumber (?:%d|%d)\n" % (n - 2, n), image.read())]
            assert len(at) == 4 and at[3] - at[0] == 3 * 512, at
            slowly(qmp_path)
            ask("set|volume|5", 'Ok("done")')
            half = [n] * blocks + [n - 2] * (4 - blocks)
            soon(lambda: numbers(os.pread(image.fileno(), 4 * 512, at[0])) == half, f"never {blocks} blocks")

    def cut_state(before, qmp_path, wait, port):
        """The power goes as soon as something of the newer state is written."""
        ask = begins(wait, port, *before)
        quiet(asker(wait, port)[0])
        old = files(".a0", ".a1")
        assert len(old) == 2
        slowly(qmp_path)
        ask(f"write|/c64/memory|{place}|never whole", 'Ok("done")')
        ask("freeze|", 'Ok("done")')
        soon(lambda: files(".a0", ".a1") != old, "no state is written")

    def boots(name, after):
        log = run(f"newest: {name}", "keys", "ready", after, extra)
        assert "PANIC" not in log and "EXCEPTION" not in log, name

    boots("two of each", functools.partial(step, (None, None), ((40, "first"), (50, "second"))))
    # Then the newer ones are the other two files.
    boots("a third one", functools.partial(step, (50, "second"), ((None, "between"), (60, "third"))))
    # The list of states says the same of them.
    boots("the third one", functools.partial(step, (60, "third", "/c64/states/last"), ()))
    for blocks in 1, 2, 3:
        boots(f"cut after {blocks} blocks of the settings", functools.partial(cut_settings, (60, "third"), blocks))
    # Three of the four are all that an older kernel writes, so they count.
    boots("cut in a state", functools.partial(cut_state, (5, "third")))
    # The files that were cut are written next, and are whole again.
    boots("after the cuts", functools.partial(step, (5, "third"), ((70, "fourth"),)))
    boots("the fourth one", functools.partial(step, (70, "fourth"), ()))
    check_card(NEWEST_CARD, cut=True, behind=True)


CLOCK_CARD = ROOT / "target/test-clock.sd"


def test_clock():
    """1800 MHz: only after somebody has said yes, first on trial, for good after a while, and gone if the power goes before that."""
    make_card(CLOCK_CARD)
    sd, trial = ("-drive", f"if=sd,format=raw,file={CLOCK_CARD}"), device_tree(1, 1700000002)
    usual = device_tree(0, 1700000002)
    file = lambda name: subprocess.run(["mtype", "-i", f"{CLOCK_CARD}@@1048576", f"::{name}"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL).stdout
    before = file("config.txt")

    def choose(*rows):
        def after(_, wait, port):
            assert wait("address 10.0.2.15/24"), "no address from DHCP"
            press = functools.partial(keys.press, "127.0.0.1", port=port)
            press("=2c")
            assert wait("post: over"), "the start was never told to its end"
            press("m8", "@0.4", "4", "@0.4", *rows, "@0.4", "o", "@0.4")
            press("d", "@0.4", "o")
            assert wait("flyback 0", 2, timeout=40), "no restart"
        return after

    log = run("other clock", "keys", "ready", choose("d"), (*sd, *usual))
    assert "PANIC" not in log and "EXCEPTION" not in log
    # QEMU's board is a 1.5: there it is what the maker allows.
    assert file("config.txt") == before and b"kernel=kernel8.img\narm_boost=1\n" in file("tryboot.txt")
    log = run("other clock, power gone", "keys", "started from Trial", lambda _, wait, port: wait("ready"), (*sd, *trial))
    assert "is permanent" not in log and file("config.txt") == before
    log = run("other clock on trial", "short-trial", "started from Trial", lambda _, wait, port: wait("is permanent", timeout=30), (*sd, *trial), network=False)
    assert "another clock on trial" in log and "is permanent" in log
    assert b"\narm_boost=1\n" in file("config.txt") and len(file("config.txt")) <= 512
    check_card(CLOCK_CARD)
    run("usual clock again", "keys", "ready", choose("u"), (*sd, *usual))
    assert b"arm_boost" not in file("tryboot.txt") and b"\narm_boost=1\n" in file("config.txt")
    # Whoever has set it by hand has no such entry.
    CONFIG = CLOCK_CARD.with_suffix(".txt")
    CONFIG.write_bytes(before + b"arm_freq=1600\n")
    subprocess.run(["mcopy", "-o", "-i", f"{CLOCK_CARD}@@1048576", CONFIG, "::config.txt"], check=True)
    tried = file("tryboot.txt")

    def nothing(_, wait, port):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        press = functools.partial(keys.press, "127.0.0.1", port=port)
        press("=2c")
        assert wait("post: over")
        press("m8", "@0.4", "4", "@0.4", "d", "@0.4", "o", "@0.4", "d", "@0.4")
        time.sleep(1)

    run("clock set by hand", "keys", "ready", nothing, (*sd, *usual))
    assert file("tryboot.txt") == tried


OUTPUT_CARD = ROOT / "target/test-output.sd"


def test_output():
    """One output from a start to the next: only its modes, for the menu, the shell, tests and senders, and another one after a restart."""
    make_card(OUTPUT_CARD)
    sd = ("-drive", f"if=sd,format=raw,file={OUTPUT_CARD}")
    config = lambda: subprocess.run(["mtype", "-i", f"{OUTPUT_CARD}@@1048576", "::config.txt"], check=True, stdout=subprocess.PIPE).stdout
    before = config()

    def set_config(lines):
        file = OUTPUT_CARD.with_suffix(".txt")
        file.write_bytes(before + lines)
        subprocess.run(["mcopy", "-o", "-i", f"{OUTPUT_CARD}@@1048576", file, "::config.txt"], check=True)

    def crt(_, wait, port):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        press = functools.partial(keys.press, "127.0.0.1", port=port)
        _, ask = asker(wait, port)
        press("=2c")
        assert wait("post: over"), "the start was never told to its end"
        ask("output|", 'Ok("CRT, fixed")')
        ask("setting|effect", 'Ok("None of')
        ask("setting|sound-out", 'Ok("None of')
        ask("setting|volume", 'Ok("Some(')
        # A sender hears which mode there is, and nothing changes here. One that wants the right mode gets it.
        press("=43+e3")
        assert wait("receive: Waiting for a picture"), "Super+F10 doesn't switch it on"
        scart = bytes([4, 4, 1, 0]) + struct.pack("<8H", 720, 739, 801, 858, 240, 244, 247, 262)
        hdmi = bytes(20)
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.settimeout(2)
            s.connect(("127.0.0.1", port))

            def answers(mode, session):
                s.send(b"LB\1\3" + bytes([session, 0, 0, 0]) + mode)
                p = s.recv(2000)
                assert len(p) == 76 and p[3] == 2 and p[4] == session, p
                return p[44:64]

            for _ in range(8):
                assert answers(hdmi, 7)[0] == 4, "it says that it has a mode over HDMI"
                time.sleep(0.1)
            assert wait("wants 480p60, which is for the other output"), "nobody is told"
            assert wait("receive: The PC wants to send 480p60, which is for HDMI."), "no word for a person"
            assert "mode 480p60 after" not in wait.log() and "mode 480i60 after" not in wait.log()
            end = time.monotonic() + 10
            while answers(scart, 8) != scart:
                assert time.monotonic() < end, "the right mode doesn't come"
                time.sleep(0.05)
        press("=43+e3")
        # The first one of the list is a mode for a CRT, and 1080 lines there are none.
        press("m1", "@0.4", "2", "@0.4", "o")
        assert wait("mode 288p50 after"), "no mode of its own"
        ask("mode|720p50", 'Ok("asked")')
        time.sleep(1)
        assert "mode 720p50 after" not in wait.log()
        # HDMI, with a restart.
        press("m", "m8", "@0.4", "4", "@0.4", "3", "@0.4", "d", "@0.4", "o")
        assert wait("flyback 0", 2, timeout=40), "no restart"
        assert wait("output HDMI, fixed", timeout=20), "still the other one"
        assert wait("address 10.0.2.15/24", 2), "no address from DHCP"
        ask("output|", 'Ok("HDMI, fixed")')

    set_config(b"# start 720p50\n# output crt\n")
    log = run("output", "keys", "ready", crt, sd)
    assert "PANIC" not in log and "EXCEPTION" not in log
    assert "output CRT, fixed" in log and "start mode 576i50 after" in log, "the line for the output doesn't go first"
    after = config()
    assert b"\n# output hdmi\n" in after and b"# start" not in after and b"\n# output crt" not in after and len(after) <= 512, after
    check_card(OUTPUT_CARD)

    def hdmi(_, wait, port):
        assert wait("address 10.0.2.15/24"), "no address from DHCP"
        press = functools.partial(keys.press, "127.0.0.1", port=port)
        _, ask = asker(wait, port)
        press("=2c")
        assert wait("post: over"), "the start was never told to its end"
        ask("setting|sound-out", 'Ok("Some(')
        press("m1", "@0.4", "2", "@0.4", "o")
        assert wait("mode 576p50 after"), "no mode of its own"
        # A test may lift it.
        ask("output|both", "Ok(")
        ask("mode|576i50", 'Ok("asked")')
        assert wait("mode 576i50 after"), "a test can't have the other one"
        press("m1", "@0.3", "m")

    log = run("output HDMI", "keys", "ready", hdmi, sd)
    assert "PANIC" not in log and "EXCEPTION" not in log and "start mode" not in log
    # Words that nobody knows are no line.
    set_config(b"# output vga\n")
    log = run("output unknown", "keys", "ready", None, sd)
    assert "isn't known" in log and "PANIC" not in log


def make_key(name):
    for file in (f"{name}.key", f"{name}.pub"):
        (ROOT / "target" / file).unlink(missing_ok=True)
    subprocess.run([ROOT / "target/release/flyback", "update", "keygen", ROOT / f"target/{name}.key", ROOT / f"target/{name}.pub"],
                   check=True)


def test_updates():
    log = run("update", "normal", "ready", updates)
    # The second core also has to find its way from one kernel to the next.
    assert log.count("core 1 works") == 2, "no second core"
    # The kernel after the update has to find them where the one before has left them.
    assert log.count("cores 2 and 3 help") == 2, "the other cores don't help"
    assert log.count("address 10.0.2.15/24") == 2 and "PANIC" not in log and "EXCEPTION" not in log, "no restart"
    assert "started from Ram" in log
    # Without a card nobody knows its name: not the one that all others have.
    assert re.search(r"^called flyback-[0-9a-f]{6}\s*$", log, re.M), "takes another one's name"
    # With a bootloader it is a Pi for the kernel.
    run("kernel for QEMU", "normal", "ready", for_qemu, device_tree(0, 1700000000))


def test_pictures():
    log = run("boot", "normal", "up 1 s,", pictures)
    assert "EL1" in log and "EXCEPTION" not in log and "PANIC" not in log
    assert "picture: " in log and "vsync from a timer" in log


def test_modes():
    log = run("modes", "keys", "ready", switch_modes)
    assert "PANIC" not in log and "EXCEPTION" not in log
    assert re.findall(r"^mode (\S+) after", log, re.M) == ["576p50", "720p50", "720p60", "240p60", "576i50", "240p60-256", "480p60"]


def test_crash_restarts():
    """Without a loader on the UART the device restarts after 10 s, and the log tells why."""
    here = "flyback " + re.search(r'^version = "(.+)"', (ROOT / "crates/kernel/Cargo.toml").read_text(), re.M)[1]
    log = run("restart after a crash", "fault", "far ", lambda _, wait, port: wait(here, count=2, timeout=14))
    assert log.count(here) == 2, "no restart after a crash"


def test_fault():
    def pattern(qmp_path, _wait, _port):
        screenshot(qmp_path, "qemu-fault")
        check_pattern("qemu-fault")

    log = run("fault report", "fault", "far ", pattern)
    assert "EXCEPTION sync" in log and "far 0x100000000" in log
    reload_after_fault()


HOME = (("files", "480p60"), ("guest", "576i50"), ("states", "288p50"), ("machine", "240p60-256"), ("guest", "720p50"), ("pc", "576i50"), ("pc", "240p60-320"), ("c64", "288p50"))


def home(qmp_path, wait, _port):
    """The shell's screen looks as on the PC, also after letters were typed and taken back."""
    for page, mode in HOME:
        want = ROOT / f"target/want-home-{mode}.ppm"
        subprocess.run([ROOT / "target/release/examples/render", "--exact", page, mode, want], check=True)
        assert wait(f"home {mode} {page}: ", timeout=20), f"{page} not shown in {mode}"
        assert shows(qmp_path, "qemu-home", want), f"{page} in {mode} differs from the PC's"


def test_home():
    log = run("home", "home", "ready", home)
    assert "PANIC" not in log and "EXCEPTION" not in log


TESTS = (test_updates, installs, test_bring, test_left, test_pictures, test_modes, test_crash_restarts, test_fault, test_menu, test_slow_settings, test_kept, test_newest, test_system, test_autoexec, test_menu_part, test_tidy, test_clock, test_output, test_games, test_play, test_off, test_states, test_rewind, test_forward, test_ahead, test_saved_cut, test_world, test_faults, test_post, test_sticks, test_seat, test_bootdisk, test_one_disk, test_two_parts, test_net, test_address, test_classics, test_floppy, test_nas, test_call, test_modems, test_systems, test_told, test_overlay, test_harddisk, test_grow, test_stick_disk, test_housed, test_viewer, test_nes, test_neogeo, test_vectrex, test_a2600, test_spectrum, test_md, test_zips, test_ringlet, test_pull, test_buttons, test_held, test_joysticks, test_pads, test_app_files, test_others, test_links, test_https, test_weather, test_radio, test_player, test_apps, test_game_modes, test_interlace, test_crashes, test_hostile, test_whole, test_switching, test_open, test_shell, test_story, test_stan, test_files, test_parts, test_aside, test_ssh, test_tools, test_mcp, test_record, test_broken_card, test_late_card, test_slow_text, test_saver, test_keyboard, test_remote, test_versions, test_card_key, test_home)
NAMES = [test.__name__.removeprefix("test_") for test in TESTS]
if unknown := [name for name in sys.argv[1:] if name not in NAMES]:
    sys.exit(f"no test {', '.join(unknown)}; there are {', '.join(NAMES)}")
if forgotten := [name for name, value in list(globals().items()) if name.startswith("test_") and callable(value) and value not in TESTS]:
    sys.exit(f"not in TESTS: {', '.join(forgotten)}")

subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-emu-check", "--example", "image", "--example", "player", "--example", "neogeo", "--example", "programs"], cwd=ROOT, check=True)
subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-tool", "--package", "flyback-proto", "--package", "flyback-update",
                "--bins", "--example", "send", "--example", "sign_app", "--target-dir", "target"], cwd=ROOT, check=True)
subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-term", "--example", "render", "--target-dir", "target"], cwd=ROOT, check=True)
subprocess.run(["cargo", "build", "--quiet", "--release", "--package", "flyback-floppy", "--example", "greaseweazle", "--target-dir", "target"], cwd=ROOT, check=True)
make_key("other")
make_key("test")
os.environ["FLYBACK_UPDATE_PUB"] = str(ROOT / "target/test.pub")
KERNELS = {"normal": "receive", "card": "qemu-card", "short-trial": "qemu-card,short-trial", "fault": "fault-test", "keys": "test-keys,qemu-card", "home": "home-test", "systems": "test-keys,qemu-card,probe", "sticks": "test-keys,qemu-card,probe,usb-sim", "sticks-trial": "test-keys,qemu-card,usb-sim,short-trial"}
# What single tests need, if it isn't all: building takes longer than most of them.
NEEDS = {name: {"keys"} for name in ("autoexec", "menu_part", "tidy", "ssh", "tools", "shell", "story", "stan", "files", "aside", "world", "faults", "play", "off", "states", "rewind", "forward", "ahead", "saved_cut", "menu", "slow_settings", "broken_card", "late_card", "slow_text", "saver", "keyboard", "modes", "nas", "net", "address", "classics", "floppy", "newest", "kept", "system")}
NEEDS |= {name: {"keys"} for name in ("games", "remote", "bring", "left")}
NEEDS |= {name: {"systems"} for name in ("nes", "neogeo", "vectrex", "a2600", "spectrum", "md", "harddisk", "open", "crashes", "hostile", "whole", "switching", "systems", "told", "game_modes", "interlace", "pull", "buttons", "held", "joysticks", "pads", "modems", "app_files", "others", "viewer", "ringlet", "player", "weather", "radio", "apps", "https", "mcp", "record", "links")}
NEEDS |= {name: {"normal", "card"} for name in ("updates",)}
NEEDS |= {"installs": {"card", "short-trial"}, "clock": {"keys", "short-trial"}}
NEEDS |= {"output": {"keys"}}
NEEDS |= {"card_key": {"card"}}
NEEDS |= {name: {"sticks"} for name in ("post", "parts", "sticks", "stick_disk", "housed", "bootdisk", "one_disk", "two_parts")}
NEEDS |= {"seat": {"sticks", "sticks-trial"}}
wanted = set().union(*(NEEDS.get(name, KERNELS) for name in sys.argv[1:] or [""]))
# The apps first: a kernel knows those as Flyback's own that are there when it is built.
if not sys.argv[1:] or {"viewer", "player", "neogeo", "app_files", "housed", "bring", "joysticks", "modems", "pull", "weather", "radio", "https", "ssh", "others"} & set(sys.argv[1:]):
    for which in ([], ["probe"]):
        subprocess.run([ROOT / "scripts/apps.sh", *which], check=True, stdout=subprocess.DEVNULL)
else:
    commands = ["commands"] if {"autoexec", "classics", "floppy", "harddisk", "parts", "story", "stan", "aside", "tools", "links"} & set(sys.argv[1:]) else []
    subprocess.run([ROOT / "scripts/apps.sh", *LEFT, *commands], check=True, stdout=subprocess.DEVNULL)
for name in {"vectrex", "a2600", "spectrum", "md"} & set(sys.argv[1:]):
    subprocess.run([ROOT / "scripts/apps.sh", name], check=True, stdout=subprocess.DEVNULL)
if not sys.argv[1:] or "https" in sys.argv[1:]:
    subprocess.run([ROOT / "scripts/apps.sh", "https-test"], check=True, stdout=subprocess.DEVNULL)
for name, features in KERNELS.items():
    if name in wanted:
        build(name, features)


def attempt(test):
    """The whole test once more if QEMU has crashed, not the kernel; a second time counts."""
    try:
        test()
    except QemuCrashed as e:
        print(f"QEMU CRASHED in {e}, {test.__name__} begins anew", flush=True)
        test()


# QEMU's timing suffers when more of them run than there are processors, so other checkouts wait for their turn.
# Not in TMPDIR, which may be another one for each of them.
# One that runs everything and one with a few tests get on beside each other.
few = 0 < len(sys.argv[1:]) <= 4
turn = open(pathlib.Path("/tmp") / f"luneo-beam-qemu-{os.getuid()}{'-few' if few else ''}.lock", "w")
try:
    fcntl.flock(turn, fcntl.LOCK_EX | fcntl.LOCK_NB)
except BlockingIOError:
    print("waiting for the tests of another checkout", flush=True)
    fcntl.flock(turn, fcntl.LOCK_EX)

with concurrent.futures.ThreadPoolExecutor(max_workers=min(len(TESTS), os.process_cpu_count() or 1)) as pool:
    tests = [pool.submit(attempt, test) for test in TESTS if not sys.argv[1:] or test.__name__.removeprefix("test_") in sys.argv[1:]]
failed = [test.exception() for test in tests if test.exception()]
del os.environ["FLYBACK_UPDATE_PUB"]
# Before the last build, which may fail, too.
for e in failed:
    traceback.print_exception(e)
subprocess.run([ROOT / "scripts/build.sh"], check=True, stdout=subprocess.DEVNULL)  # leave the normal kernel
if failed:
    sys.exit(f"{len(failed)} FAILED")
print("OK")
