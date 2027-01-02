#!/usr/bin/env python3
"""The shell over SSH with the real `ssh` of this computer, against the made-up world of crates/remote/examples/serve.rs: scripts/ssh_test.py [-v]"""
import base64
import contextlib
import fcntl
import json
import os
import pathlib
import pty
import random
import re
import select
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time
import unicodedata
import zlib

import fake_model

ROOT = pathlib.Path(__file__).resolve().parent.parent
MCP = (ROOT / "target/debug/flyback", "mcp")
VERBOSE = "-v" in sys.argv


class Pc:
    """Somebody with a key of their own."""

    def __init__(self, folder, name, port, host="127.0.0.1"):
        self.key, self.host = f"{folder}/{name}", host
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", name, "-f", self.key], check=True)
        self.folder, self.name = folder, name
        self.call(port)

    def call(self, port):
        """From now on at this port. The device stays the same."""
        self.options = ["-F", "none", "-i", self.key]
        for option in ["IdentitiesOnly=yes", "StrictHostKeyChecking=accept-new", f"UserKnownHostsFile={self.folder}/known", "HostKeyAlias=beam", "BatchMode=yes", "ConnectTimeout=5", f"Port={port}", f"User={self.name}"]:
            self.options += ["-o", option]

    def run(self, command, data=b"", timeout=20):
        r = subprocess.run(["ssh", *self.options, self.host, command], input=data, capture_output=True, timeout=timeout)
        if VERBOSE:
            print(f"{command!r}: exit {r.returncode}, {len(r.stdout)} bytes, {r.stderr[-200:]!r}")
        return r

    def copy(self, *words):
        """`scp`; `me:` is the device."""
        words = [str(w).replace("me:", f"{self.host}:", 1) if str(w).startswith("me:") else str(w) for w in words]
        return subprocess.run(["scp", "-q", *self.options, *words], stdin=subprocess.DEVNULL, capture_output=True, timeout=30)

    def sftp(self, lines, folder):
        return subprocess.run(["sftp", "-q", "-b", "-", *self.options, self.host], input=lines.encode(), cwd=folder, capture_output=True, timeout=30)

    def says(self, command):
        r = self.run(command)
        assert r.returncode == 0, (command, r)
        return r.stdout.decode()


class Terminal:
    """`ssh` in a terminal, and the letters it would show."""

    def __init__(self, pc, columns=80, rows=24, term="xterm", command=()):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.environ["TERM"] = term
            time.sleep(0.2)
            os.execvp("ssh", ["ssh", "-t", *pc.options, pc.host, *command])
        self.raw, self.text, self.orders = b"", "", []
        self.size(columns, rows)

    def size(self, columns, rows):
        self.columns, self.rows = columns, rows
        self.at, self.cells = [0, 0], [[" "] * columns for _ in range(rows)]
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0))

    def read(self):
        try:
            data = os.read(self.fd, 65536) if select.select([self.fd], [], [], 0.05)[0] else b""
        except OSError:
            data = b""
        self.raw += data
        self.text += data.decode(errors="replace")
        # What is cut off at the end waits for the rest.
        cut = re.search(r"\x1b(\[[?0-9;>$]*|[_P][^\x1b]*\x1b?)?$", self.text)
        text, self.text = (self.text[: cut.start()], self.text[cut.start() :]) if cut else (self.text, "")
        for m in re.finditer(r"\x1b\[([?0-9;>$]*)([A-Za-z])|\x1b([_P][^\x1b]*)\x1b\\|(\r)|(\n)|(.)", text):
            number, order, words, back, down, letter = m.groups()
            if words:
                self.orders.append(words)
            # Marks above a letter take no place.
            if words or letter and unicodedata.combining(letter):
                continue
            y, x = self.at
            if order == "H":
                y, x = [int(n) - 1 for n in (number or "1;1").split(";")]
            elif order == "J":
                self.cells = [[" "] * self.columns for _ in range(self.rows)]
            elif y < self.rows and order == "K":
                self.cells[y][x:] = [" "] * (self.columns - x)
            elif back:
                x = 0
            elif down:
                y += 1
            elif letter:
                if y < self.rows and x < self.columns:
                    self.cells[y][x] = letter
                x += 1
            self.at = [y, x]
        return self.screen()

    def screen(self):
        return "\n".join("".join(r).rstrip() for r in self.cells).rstrip()

    def until(self, pattern, seconds=8):
        end = time.monotonic() + seconds
        while not re.search(pattern, screen := self.read(), re.M):
            assert time.monotonic() < end, f"{pattern!r} never came:\n{screen}"
        if VERBOSE:
            print(f"--- {pattern}\n{screen}")
        return screen

    def type(self, text):
        os.write(self.fd, text.encode())

    def paste(self, text):
        """As a terminal does it: a carriage return for each line, and with a mark around it if it was asked to."""
        text = text.replace("\n", "\r")
        self.type(f"\x1b[200~{text}\x1b[201~" if self.says_paste() else text)

    def says_paste(self):
        return self.raw.rfind(b"\x1b[?2004h") > self.raw.rfind(b"\x1b[?2004l")

    def ends(self, seconds=8):
        end = time.monotonic() + seconds
        while (done := os.waitpid(self.pid, os.WNOHANG))[0] == 0:
            assert time.monotonic() < end, f"ssh never ends:\n{self.screen()}"
            self.read()
        # A terminal gives 4 KB at a time, and there may be more.
        before = -1
        while len(self.raw) > before:
            before = len(self.raw)
            self.read()
        return os.waitstatus_to_exitcode(done[1])


class Mcp:
    """An AI's client of `flyback mcp`, which goes to the device as this PC."""

    def __init__(self, pc, program):
        self.process = subprocess.Popen([*program, *pc.options, pc.host], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.count = 0
        hello = self.ask("initialize", protocolVersion="2025-06-18", capabilities={}, clientInfo={"name": "test", "version": "1"})
        assert hello["serverInfo"]["name"] == "flyback" and "status" in hello["instructions"], hello
        self.process.stdin.write(b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n')
        self.tools = [t["name"] for t in self.ask("tools/list")["tools"]]

    def ask(self, method, **params):
        self.count += 1
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.count, "method": method, "params": params}).encode() + b"\n")
        self.process.stdin.flush()
        answer = json.loads(self.process.stdout.readline())
        assert answer["id"] == self.count and "error" not in answer, answer
        return answer["result"]

    def call(self, tool, fails=False, **arguments):
        """What it says; a picture is in `picture` after that: width, height, and red, green and blue of all pixels."""
        begin = time.monotonic()
        r = self.ask("tools/call", name=tool, arguments=arguments)
        words = "\n".join(c["text"] for c in r["content"] if c["type"] == "text")
        if VERBOSE:
            print(f"{tool} {arguments}: {words} ({time.monotonic() - begin:.2f} s)")
        assert r.get("isError", False) == fails, (tool, arguments, words)
        for c in r["content"]:
            if c["type"] == "image":
                self.picture = png(base64.b64decode(c["data"]))
        return words

    def close(self):
        self.process.stdin.close()
        assert self.process.wait(timeout=5) == 0


def png(data):
    """Of one without filters, as `flyback mcp` makes them."""
    assert data.startswith(b"\x89PNG\r\n\x1a\n"), data[:8]
    at, packed = 8, b""
    while at < len(data):
        size, kind = struct.unpack_from(">I4s", data, at)
        chunk = data[at + 8:at + 8 + size]
        assert zlib.crc32(kind + chunk) == struct.unpack_from(">I", data, at + 8 + size)[0], kind
        if kind == b"IHDR":
            width, height = struct.unpack_from(">II", chunk)
        packed += chunk if kind == b"IDAT" else b""
        at += 12 + size
    lines, step = zlib.decompress(packed), width * 3 + 1
    assert len(lines) == step * height and not any(lines[::step])
    return width, height, b"".join(lines[i + 1:i + step] for i in range(0, len(lines), step))


given = set()
giving = threading.Lock()


def free_port():
    """Free for TCP and UDP, and never the same one twice: tests that run at the same time ask before they use it."""
    while True:
        with giving, socket.socket() as tcp, socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as udp:
            tcp.bind(("127.0.0.1", 0))
            port = tcp.getsockname()[1]
            try:
                udp.bind(("127.0.0.1", port))
            except OSError:
                continue
            if port not in given:
                given.add(port)
                return port


def main():
    subprocess.run(["cargo", "build", "--quiet", "-p", "flyback-remote", "--example", "serve"], cwd=ROOT, check=True)
    subprocess.run(["cargo", "build", "--quiet", "-p", "flyback-tool"], cwd=ROOT, check=True)
    port = free_port()
    with tempfile.TemporaryDirectory() as folder:
        me, other = Pc(folder, "me", port), Pc(folder, "other", port)
        log = open(f"{folder}/log", "w+")
        server = subprocess.Popen([ROOT / "target/debug/examples/serve", str(port), "ssh pair"], stderr=log)
        try:
            time.sleep(0.5)
            check(me, other)
        finally:
            server.terminate()
            log.seek(0)
            if VERBOSE:
                print(log.read())
        with serving(folder, "--fast") as (me, _):
            large(me, folder)
        with serving(folder, "--crawl") as (me, log):
            crawl(me, folder, log)
        with serving(folder, "--net", {"FLYBACK_KEY": fake_model.KEY}) as (me, log):
            stan(me, log)
    print("OK")


@contextlib.contextmanager
def serving(folder, how, more={}):
    """A device of its own, and somebody who is paired with it."""
    port = free_port()
    with tempfile.TemporaryDirectory(dir=folder) as own, open(f"{own}/log", "w+") as log:
        me = Pc(own, "me", port)
        server = subprocess.Popen([ROOT / "target/debug/examples/serve", str(port), how, "ssh pair"], stderr=log, env=os.environ | more)
        try:
            time.sleep(0.5)
            assert me.says("echo in") == "in\n"
            yield me, log
            assert server.poll() is None
        finally:
            server.kill()
            server.wait()
            log.seek(0)
            if VERBOSE:
                print(log.read())


def large(me, folder):
    """Large files: how much is on its way at once, other sizes of packets, new keys in the middle, several together, and one that is cut off."""
    source, back = pathlib.Path(folder, "large"), pathlib.Path(folder, "back")
    data = random.Random(2).randbytes(20_000_001)
    source.write_bytes(data)

    def both(*options, size=len(data)):
        begin = time.monotonic()
        source.write_bytes(data[:size])
        for words in ((source, "me:/home/large"), ("me:/home/large", back)):
            r = me.copy(*options, *words)
            assert r.returncode == 0, (options, r)
        assert back.read_bytes() == data[:size], options
        back.unlink()
        if VERBOSE:
            print(f"{size} bytes there and back with {options}: {time.monotonic() - begin:.2f} s")
        return time.monotonic() - begin

    # With 1000 bytes at a time it was slow on every device: the numbers tell, whatever else this computer does.
    r = subprocess.run(["ssh", "-vvv", *me.options, "-s", me.host, "sftp"], stdin=subprocess.DEVNULL, capture_output=True, timeout=10)
    window, packet = map(int, re.search(rb"open confirm rwindow (\d+) rmax (\d+)", r.stderr).groups())
    more = int(re.search(rb"rcvd adjust (\d+)", r.stderr)[1])
    assert packet >= 16384 and window <= 16384 and window + more >= 1 << 18, (window, packet, more)
    r = subprocess.run(["ssh", "-vvv", *me.options, me.host, "echo x"], stdin=subprocess.DEVNULL, capture_output=True, timeout=10)
    assert b"rcvd adjust" not in r.stderr, r.stderr
    # Ten times as long as it takes here.
    assert (took := both()) < 20, took
    for cipher in ("chacha20-poly1305@openssh.com", "aes256-ctr"):
        both("-c", cipher, size=3_000_000)
    # What OpenSSH does after 1 GB: every megabyte, both ways.
    both("-o", "RekeyLimit=1M")
    # Requests of other sizes, one after the other and many at once. More than 32 KB is more than the device says it takes.
    for size, requests in ((700, 64), (8000, 1), (20_001, 16), (32768, 200)):
        both("-X", f"buffer={size}", "-X", f"nrequests={requests}", size=2_000_000)
    # Several at a time, and somebody in the shell.
    source.write_bytes(data)
    several = [subprocess.Popen(["scp", "-q", *me.options, str(source), f"{me.host}:/home/several{i}"], stdin=subprocess.DEVNULL) for i in range(3)]
    waits = []
    while any(p.poll() is None for p in several):
        begin = time.monotonic()
        assert me.says("echo beside") == "beside\n"
        waits.append(time.monotonic() - begin)
    assert all(p.returncode == 0 for p in several) and max(waits) < 5, waits
    for i in range(3):
        assert me.copy(f"me:/home/several{i}", back).returncode == 0 and back.read_bytes() == data, i
    # A line that is cut off in the middle, in both directions: what came is there, and the next one gets in.
    for words in ((str(source), f"{me.host}:/home/cut"), (f"{me.host}:/home/several0", str(back))):
        cut = subprocess.Popen(["scp", "-q", "-l", "20000", *me.options, *words], stdin=subprocess.DEVNULL, start_new_session=True)
        time.sleep(1.5)
        assert cut.poll() is None, "it was over already"
        os.killpg(cut.pid, signal.SIGKILL)
        cut.wait()
    assert me.copy("me:/home/cut", back).returncode == 0
    begun = back.read_bytes()
    assert 0 < len(begun) < len(data) and data.startswith(begun), len(begun)
    both(size=1_000_000)


def stan(me, log):
    """The key of a language model is pasted or comes through a pipe, and nobody sees it. The device watches its own side: it ends if a piece of it can be seen there."""
    key, port = fake_model.KEY, fake_model.serve(0, "127.0.0.1")
    pieces = [key[:12], key[len(key) // 2:][:12], key[-12:]]
    assert len(key) >= 200

    def heard():
        log.seek(0)
        return [line for line in log.read().splitlines() if line.startswith("the key is ")]

    def waits(what, seconds=5):
        end = time.monotonic() + seconds
        while heard()[-1:] != [f"the key is {what}"]:
            assert time.monotonic() < end, (what, heard())
            time.sleep(0.05)

    says = me.says(f"ask setup address 192.168.7.9:{port}/locked/v1")
    assert "192.168.7.9" in says, says
    r = me.run("ask are you there")
    assert r.returncode == 1 and b"ask setup key" in r.stderr, r
    for columns, has_marks, paste in [(80, True, key), (80, True, key + "\n"), (40, True, f"  {key}  \n\n"), (80, False, key + "\n"), (80, False, f"{key}   \n"), (40, False, f"\n{key}\nsecond line\n")]:
        assert me.run("ask setup key", b"something-else\n").returncode == 0
        a = Terminal(me, columns, 24)
        a.until(r"^/$")
        a.type("clear\r")
        a.until(r"\A/\Z")
        a.type("ask setup key\r")
        a.until(r"^/ ask setup key\n(.*\n)*.*[Kk]ey.*:")
        time.sleep(0.5)
        assert a.says_paste()
        text = paste.replace("\n", "\r")
        a.type(f"\x1b[200~{text}\x1b[201~" if has_marks else text)
        if "\n" not in paste:
            time.sleep(0.3)
            a.type("\r")
        waits("kept")
        a.until(r"kept\.")
        # Neither in the lines from before, nor what is copied.
        a.type("\x1b[A")
        time.sleep(0.3)
        a.type("\x15clip; history; cat /home/.stan; set -p; echo done\r")
        a.until(r"^done\n(.*\n)?/$")
        a.type("exit\r")
        assert a.ends() == 0
        raw = a.raw.decode(errors="replace")
        assert not any(piece in raw for piece in pieces) and "second line" not in raw, raw
        # A few at a time would be seen as well: nothing stands for a letter either.
        assert key[40:44] not in raw
    for data in [key, key + "\n", key + "  \r\n\n"]:
        assert me.run("ask setup key", b"something-else\n").returncode == 0
        waits("gone")
        r = me.run("ask setup key", data.encode())
        assert r.returncode == 0 and not any(piece.encode() in r.stdout + r.stderr for piece in pieces), r
        waits("kept")
    # As an argument it would be in the history of both sides.
    r = me.run("ask setup key not-this-one")
    assert r.returncode != 0 and b"history" in r.stderr, r
    assert "not-this-one" not in me.says("history")
    # And it opens the door.
    assert me.says("ask how full is my card") == "We had 170 kilobytes on a disk and said thank you.\n  df\n  ls -l /home\nIf it gets tight, throw out old states, not me.\n"
    # While he thinks it says for how long, on whatever terminal, and nothing of that stays.
    for term, columns in (("xterm", 80), ("vt100", 40)):
        a = Terminal(me, columns, 24, term)
        a.until(r"^/$")
        a.type("clear\r")
        a.until(r"\A/\Z")
        a.type("ask how do you ponder\r")
        a.until(r"^Stan thinks  3 s$")
        a.until(r"^We had(.*\n)*.*not me\.$")
        assert "Stan thinks" not in a.screen(), a.screen()
        a.type("\x03")
        time.sleep(0.5)
        a.type("exit\r")
        assert a.ends() == 0
    r = me.run("ask how do you ponder")
    assert r.returncode == 0 and b"thinks" not in r.stdout + r.stderr, r
    assert "thinks" not in me.says("cat /home/.stan")
    r = me.run("ask hostile")
    assert b"\x1b" not in r.stdout + r.stderr and b"rm -rf" not in r.stdout, r
    assert not any(piece in me.says("cat /home/.stan; history; clip") for piece in pieces)
    assert heard()[-1] == "the key is kept", heard()[-3:]


def crawl(me, folder, log):
    """A card that is much slower than the network: the PC waits, not the memory of the device."""
    source = pathlib.Path(folder, "large")
    source.write_bytes(bytes(6_000_000))
    copy = subprocess.Popen(["scp", "-q", *me.options, str(source), f"{me.host}:/home/slow"], stdin=subprocess.DEVNULL)
    time.sleep(1)
    begin = time.monotonic()
    assert me.says("echo beside") == "beside\n" and time.monotonic() - begin < 3
    assert copy.wait(timeout=40) == 0
    log.seek(0)
    waited = max(map(int, re.findall(r"(\d+) bytes wait", log.read())))
    assert waited < 1_500_000, waited


def check(me, other):
    assert me.says("echo in") == "in\n"
    r = other.run("ls")
    assert r.returncode == 255 and b"Permission denied" in r.stderr, r
    commands(me)
    files(me, other)
    control(me, other)
    questions(me)
    terminal(me)


def questions(me):
    """Nobody has to wait for an answer that somebody else, or nobody, has to give."""
    for line, asks in (("read -p 'Name: ' x", "^Name:"), ("rm -i /home/notes.txt", "notes.*[?]"), ("less /home/notes.txt", "q end")):
        a = Terminal(me)
        a.until(r"^/$")
        a.type(f"{line}\r")
        a.until(asks)
        os.kill(a.pid, signal.SIGKILL)
        os.waitpid(a.pid, 0)
        os.close(a.fd)
        assert me.says("echo free") == "free\n"
    a = Terminal(me)
    a.until(r"^/$")
    mcp = Mcp(me, MCP)
    # Asked right away, or while the line waits behind the one that asks.
    for line, wait in (("rm -i /home/notes.txt", True), ("sleep 1; read -p 'Name: ' x", False)):
        a.type(f"clear; {line}\r")
        if wait:
            a.until("notes.*[?]")
        else:
            time.sleep(0.5)
        begin = time.monotonic()
        r = me.run("echo no")
        assert (r.returncode, r.stdout) == (1, b"") and b"waits for an answer" in r.stderr, r
        assert "waits for an answer" in mcp.call("run", command="echo no")
        assert time.monotonic() - begin < 5
        # The question is still theirs.
        a.type("\x03")
        a.until("stopped")
        assert me.says("echo free") == "free\n"
    mcp.close()
    # Enter that is held over a question, as a terminal sends it, isn't an answer. Pressed once more it is.
    a.type("clear; echo x > /home/held1; echo x > /home/held2; clear; echo begun\r")
    a.until("^begun")
    a.type("rm -i /home/held1 /home/held2\r")
    time.sleep(0.5)
    for _ in range(60):
        a.type("\r")
        time.sleep(0.033)
    a.until("held1.*[?]")
    end = time.monotonic() + 0.5
    while time.monotonic() < end:
        assert not re.search("held2.*[?]", a.read()), a.screen()
    a.type("\r")
    a.until("held2.*[?]")
    a.type("r")
    time.sleep(0.5)
    assert me.says("ls /home/held1 /home/held2 2> /dev/null; echo free") == "free\n"
    a.type("exit\r")
    assert a.ends() == 0


def control(me, other):
    """The made-up screen of `serve` shows the line that is typed: 8 lines as bright as each letter."""
    mcp = Mcp(me, MCP)
    line = lambda: bytes(mcp.picture[2][y * 720 * 3] for y in range(0, 576, 16)).rstrip(b"\0").decode()
    assert "the shell" in mcp.call("status")
    text = "echo 'a|b' > ~/x{1}; öÄß @\\"
    mcp.call("type", text=text)
    assert mcp.call("wait", **{"for": "still"}).startswith("The picture stands still")
    assert mcp.call("screenshot").startswith("720x288 pixels, here every pixel 1 wide and 2 high")
    assert mcp.picture[:2] == (720, 576) and line() == text, line()
    assert "Nothing changed" in mcp.call("wait", timeout_ms=200, **{"for": "change"})
    mcp.call("press", keys=["ctrl+u"], look=True)
    assert line() == ""
    # Two at once: the second one hears why not.
    second = Mcp(me, MCP)
    assert "Another program controls" in second.call("status", fails=True)
    # Its shell and files are free all the same.
    assert second.call("run", command="echo beside; exit 3") == "beside\n\n[exit status 3]"
    second.close()
    # Somebody at the device takes the keys.
    mcp.call("press", keys=["shift"], action="down")
    mcp.call("run", command="brightness 13")
    assert "Somebody at the TV set" in mcp.call("press", fails=True, keys=["a"])
    assert "A person" in mcp.call("status")
    time.sleep(2)
    mcp.call("press", keys=["a"], look=True)
    assert line() == "a"
    mcp.call("press", keys=["backspace"])
    with tempfile.TemporaryDirectory() as folder:
        there = pathlib.Path(folder, 'it\'s [a] "file"*')
        there.write_bytes(b"\0\1\2" * 5000)
        mcp.call("put_file", **{"from": str(there), "to": f"/home/{there.name}"})
        back = pathlib.Path(folder, "back")
        mcp.call("get_file", **{"from": f"/home/{there.name}", "to": str(back)})
        assert back.read_bytes() == there.read_bytes()
        assert "there already" in mcp.call("get_file", fails=True, **{"from": f"/home/{there.name}", "to": str(back)})
        assert "not found" in mcp.call("get_file", fails=True, **{"from": "/home/none", "to": f"{folder}/none"})
    for wrong in ({"command": 5}, {}, {"command": "ls", "timeout_seconds": 0}):
        mcp.call("run", fails=True, **wrong)
    # No option for `ssh`: a word for the shell, which doesn't know it.
    assert "exit status" in mcp.call("run", command="-oProxyCommand=false")
    mcp.close()
    stranger = Mcp(other, MCP)
    for tool, args in (("status", {}), ("run", {"command": "ls"}), ("screenshot", {})):
        words = stranger.call(tool, fails=True, **args)
        assert "isn't paired" in words, (tool, words)
    stranger.close()


def commands(me):
    r = me.run("edit x")
    assert r.returncode == 1 and b"only somebody in the shell" in r.stderr, r
    assert me.says("ls /games/c64").splitlines()[0] == "Galaga.d64"
    r = me.run("cat nothing; echo on; exit 5")
    assert (r.returncode, r.stdout) == (5, b"on\n") and b"not found" in r.stderr, r
    assert me.says("seq 60000") == "".join(f"{i}\n" for i in range(1, 60001))
    # Two at once wait for each other.
    both = [subprocess.Popen(["ssh", *me.options, me.host, f"seq 3000; echo {i}"], stdout=subprocess.PIPE, stdin=subprocess.DEVNULL) for i in range(2)]
    assert [b.communicate(timeout=15)[0].splitlines()[-1] for b in both] == [b"0", b"1"]
    # Whoever hangs up ends the command.
    endless = subprocess.Popen(["ssh", *me.options, me.host, "while true; do true; done"], stdin=subprocess.DEVNULL)
    time.sleep(0.7)
    endless.kill()
    endless.wait()
    assert me.says("echo free") == "free\n"


def files(me, other):
    with tempfile.TemporaryDirectory() as folder:
        copy(me, folder, "/home")
        for path in ("/config.txt", "/new.txt", "/system/ssh/authorized_keys", "/SYSTEM/x"):
            assert me.copy(f"{folder}/small", f"me:{path}").returncode != 0, path
        assert other.copy(f"{folder}/small", "me:/home/x").returncode != 0
        r = me.sftp("cd /home\npwd\nmkdir sub\nput small sub/a\nput small sub/b\nls -l sub\nrename sub/a sub/b\nls sub\n-rmdir sub\nrm sub/b\nrmdir sub\n-ls sub\n", folder)
        lines = [l for l in r.stdout.decode().splitlines() if not l.startswith("sftp>")]
        assert r.returncode == 0 and "Remote working directory: /home" in lines and [l.split()[-1] for l in lines if l.startswith("-rw")] == ["a", "b"], r
        assert [l.strip() for l in lines].count("sub/b") == 1 and b"remote rmdir" in r.stderr and b"not found" in r.stderr, r


def copy(me, folder, there):
    """There and back, also over an old one, with a name that needs care, and a whole folder."""
    many, back = pathlib.Path(folder, "Schöne Dinge"), pathlib.Path(folder, "back")
    many.mkdir()
    for i in range(70):
        (many / f"file {i}.txt").write_bytes(b"x" * i * 100)
    pathlib.Path(folder, "small").write_bytes(b"small\n")
    pathlib.Path(folder, "large").write_bytes(random.Random(1).randbytes(700_001))
    for name in ("large", "small"):
        for source, target in ((name, f"me:{there}/it's here"), (f"me:{there}/it's here", "again")):
            r = me.copy(*[x if x.startswith("me:") else f"{folder}/{x}" for x in (source, target)])
            assert r.returncode == 0, r
        assert pathlib.Path(folder, "again").read_bytes() == pathlib.Path(folder, name).read_bytes(), name
    assert (r := me.copy("-r", many, f"me:{there}/")).returncode == 0, r
    assert (r := me.copy("-r", f"me:{there}/{many.name}", back)).returncode == 0, r
    assert {p.name: p.read_bytes() for p in back.iterdir()} == {p.name: p.read_bytes() for p in many.iterdir()}


def pasted(me, a):
    """What is pasted arrives as it is, and nothing of it runs by itself."""
    code = "int main(void)\n{\n    for (;;) {\n\tputs(\"ü\");\n        if (x)\n            break;\n    }\n}\n" * 40
    for command, before, after in [("vi", "i", "\x1b:wq\r"), ("edit", "", "\x13\x1b")]:
        a.type(f"{command} /home/{command}.c\r")
        a.until(r"^" + command + r"\.c  new")
        a.type(before)
        a.paste(code)
        a.until(r" 321:1$")
        a.type(after)
        a.until(command + r" /home/" + command + r"\.c\n/$")
        # Without the marks the lines went further and further to the right.
        assert (said := me.says(f"cat /home/{command}.c; rm /home/{command}.c")).rstrip("\n") == code.rstrip("\n"), said
    a.paste("echo first\necho second\n")
    a.until(r"^/ echo first\necho second$")
    time.sleep(0.3)
    assert "\nfirst" not in a.read()
    a.type("\r")
    a.until(r"^first\nsecond\n/$")
    # Whoever reads lines gets all of them.
    a.type("clear\r")
    a.until(r"\A/\Z")
    a.type("read x; read y; echo got $y $x\r")
    time.sleep(0.3)
    a.paste("1 a\n2 b\n")
    a.until(r"^got 2 b 1 a\n/$")


def terminal(me):
    a = Terminal(me)
    a.until(r"^/$")
    a.type("echo hällo\r")
    a.until(r"^hällo\n/$")
    a.type("ls /games/c64\r")
    a.until("Krakout")
    # A slider under the arrows.
    a.type("volume\r")
    a.until(r"^volume \[#+-+\] 65")
    a.type("\x1b[C\x1b[C")
    a.until(r"^volume \[#+-+\] 75")
    a.type("\x1b")
    time.sleep(0.2)
    a.type("edit /home/notes.txt\r")
    a.until("  1 one")
    r = me.run("ls")
    assert r.returncode == 1 and b"Something is open" in r.stderr, r
    a.type("abc\x13")
    a.until("saved|5 lines")
    a.type("\x1b")
    # Only the line stays that opened it.
    a.until(r"edit /home/notes\.txt\n/$")
    assert me.says("cat /home/notes.txt").startswith("abcone\n")
    # vi has the whole terminal, also a larger one than the screen has letters, and gives it back.
    a.size(100, 40)
    os.kill(a.pid, signal.SIGWINCH)
    a.type("vi /home/notes.txt\r")
    screen = a.until(r"^notes\.txt.*:q leave +1:1$")
    lines = screen.split("\n")
    assert len(lines) == 40 and lines[0].startswith("  1 abcone") and lines[38].strip() == "~", screen
    a.type(":q\r")
    screen = a.until(r"vi /home/notes\.txt\n/$")
    assert "~" not in screen and "1 abcone" not in screen, screen
    pasted(me, a)
    # The same for a text that is only read. The wheel comes as arrow keys here.
    a.type("seq 300 | less\r")
    screen = a.until(r"^the pipe  39 .*q end$")
    assert screen.startswith("1\n2\n"), screen
    a.type(" \x1b[B\x1b[B")
    a.until(r"\A42\n(.*\n)*the pipe  80 ")
    a.type("/^2.5\r")
    a.until(r"\A205\n")
    a.type("q")
    screen = a.until(r"seq 300 \| less\n/$")
    assert "205" not in screen, screen
    # A smaller window.
    a.size(50, 10)
    os.kill(a.pid, signal.SIGWINCH)
    a.type("echo small\r")
    a.until(r"^small\n/$")
    a.type("clear\r")
    a.until(r"\A/\Z")
    # The second one takes over, and leaves by itself.
    b = Terminal(me)
    b.until(r"^/$")
    assert a.ends() == 1 and b"works here now" in a.raw and b"\x1b[?1049l" in a.raw and not a.says_paste()
    b.type("seq 100000\r")
    b.until("50|100")
    b.type("\x03")
    b.until("stopped")
    # What a command asks for isn't meant for the connection.
    b.type("clear\r")
    b.until(r"\A/\Z")
    b.type("read x; echo got $x\r")
    time.sleep(0.5)
    b.type("\x04exit\r")
    b.until(r"^got exit\n/$")
    b.type("exit\r")
    assert b.ends() == 0 and b.raw.count(b"\x1b[?1049l") == 1 and not b.says_paste()
    c = Terminal(me)
    c.until(r"^/$")
    assert c.says_paste()
    c.type("\x04")
    assert c.ends() == 0 and not c.says_paste()
    dressed(me)


QUESTION = b"\x1b[?2026$p\x1b[c"
KITTY = "\x1bP>|kitty(0.46.0)\x1b\\\x1bP1$r0;48:2:1:2:3m\x1b\\\x1b[?2026;2$y\x1b[?62;52;c"
PLACE = "\U0010eeee"


def asked(t):
    end = time.monotonic() + 8
    while QUESTION not in t.raw:
        assert time.monotonic() < end, t.raw
        t.read()


def dressed(me):
    """Terminals that say what they can do have the colours, the bar, the status line and pictures."""
    with tempfile.TemporaryDirectory() as folder:
        picture = pathlib.Path(folder, "picture.png")
        rows = b"".join(b"\0" + bytes([200, 40, y]) * 90 for y in range(60))
        part = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
        picture.write_bytes(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", 90, 60, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b""))
        assert me.copy(picture, "me:/home/picture.png").returncode == 0
    a = Terminal(me, 100, 30, "xterm-kitty")
    asked(a)
    a.type(KITTY + "clear\r")
    # What it has answered is in no line.
    screen = a.until(r"\A Flyback   File   Edit   View   Apps *\n/\n\n*(.*\n)* / .*▶ Three Voices ━+ +\d\d:\d\d\Z").split("\n")
    assert len(screen) == 30 and not any(screen[2:29]), screen
    assert b"\x1b[0;38;2;255;168;32;48;2;" in a.raw and a.raw.count(b"\x1b[?2026h") == a.raw.count(b"\x1b[?2026l") > 0
    a.type("cd /games/c64\recho in\r")
    a.until(r"^c64 echo in\nin\nc64\n(\n)* /games/c64 ")
    # Half blocks at first, and its own dots as soon as they are there.
    a.type("clear\rart /home/picture.png\r")
    screen = a.until(f"^ *{PLACE}+\nc64$")
    places = [line for line in screen.split("\n") if PLACE in line]
    sent = [o[2:].split(";") for o in a.orders if o.startswith("_G") and ";" in o]
    assert sent[0][0].startswith("a=t,f=24,t=d,") and "s=90,v=60" in sent[0][0], sent[0][0]
    assert base64.b64decode("".join(s[1] for s in sent)) == b"".join(bytes([200, 40, y]) * 90 for y in range(60))
    placed = [o for o in a.orders if "a=p,U=1" in o]
    assert len(placed) == 1 and f"c={len(places[0].strip())},r={len(places)}," in placed[0], (placed, places)
    assert "▀" in a.raw.decode(errors="replace")
    # vi has all of it, and gives it back.
    a.type("vi /home/notes.txt\r")
    assert a.until(r"^notes\.txt.*1:1$").startswith("  1 ")
    a.type(":q\r")
    a.until(r"\A Flyback   File ")
    # Too small for a frame.
    a.size(38, 10)
    os.kill(a.pid, signal.SIGWINCH)
    a.type("clear\r")
    a.until(r"\A/games/c64\Z")
    a.type("cd /\rexit\r")
    assert a.ends() == 0 and a.raw.endswith(b"\x1b[?1049l") or b"\x1b[?1049l" in a.raw[-200:], a.raw[-200:]
    assert any("a=d,d=I" in o for o in a.orders) and a.raw.count(b"\x1b[?1049h") == 1
    # The answers come late, over a slow line: until then it is as any other.
    b = Terminal(me, 100, 30, "xterm-256color")
    asked(b)
    assert "Flyback   File" not in b.until(r"^/$")
    b.type("\x1bP>|tmux 3.5a\x1b\\\x1b[?1;2;4c")
    b.until(r"\A Flyback   File ")
    assert b"\x1b[0;38;5;214;48;5;232m" in b.raw and b"38;2;255" not in b.raw
    b.type("\x04")
    assert b.ends() == 0
    # Nonsense, far too long, and never an end: none of it is an order, and the keys come back.
    c = Terminal(me, 80, 24, "xterm-256color")
    asked(c)
    c.type("\x1b_" + "x" * 400 + "\x1bP" + "1" * 50)
    time.sleep(3.5)
    c.type("clear\recho keys\r")
    c.until(r"^keys\n/$")
    c.type("exit\r")
    assert c.ends() == 0
    # One that says nothing of itself isn't asked, nor is a command.
    d = Terminal(me, 80, 24, "dumb")
    d.type("clear\r")
    assert d.until(r"\A/\Z") and QUESTION not in d.raw and not d.orders and b";2;" not in d.raw
    d.type("exit\r")
    assert d.ends() == 0
    e = Terminal(me, 80, 24, "xterm-kitty", ["echo one"])
    assert e.ends() == 0 and e.raw.split(b"one")[0] == b"" and b"\x1b" not in e.raw, e.raw


if __name__ == "__main__":
    main()
