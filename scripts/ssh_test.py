#!/usr/bin/env python3
"""The shell over SSH with the real `ssh` of this computer, against the made-up world of crates/remote/examples/serve.rs: scripts/ssh_test.py [-v]"""
import fcntl
import os
import pathlib
import pty
import re
import select
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import termios
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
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

    def run(self, command, data=b"", timeout=6):
        r = subprocess.run(["ssh", *self.options, self.host, command], input=data, capture_output=True, timeout=timeout)
        if VERBOSE:
            print(f"{command!r}: exit {r.returncode}, {len(r.stdout)} bytes, {r.stderr[-200:]!r}")
        return r

    def says(self, command):
        r = self.run(command)
        assert r.returncode == 0, (command, r)
        return r.stdout.decode()


class Terminal:
    """`ssh` in a terminal, and the letters it would show."""

    def __init__(self, pc, columns=80, rows=24):
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.environ["TERM"] = "xterm"
            time.sleep(0.2)
            os.execvp("ssh", ["ssh", "-t", *pc.options, pc.host])
        self.raw, self.text = b"", ""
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
        cut = re.search(r"\x1b(\[[?0-9;]*)?$", self.text)
        text, self.text = (self.text[: cut.start()], self.text[cut.start() :]) if cut else (self.text, "")
        for m in re.finditer(r"\x1b\[([?0-9;]*)([A-Za-z])|(\r)|(\n)|(.)", text):
            number, order, back, down, letter = m.groups()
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

    def ends(self, seconds=8):
        end = time.monotonic() + seconds
        while (done := os.waitpid(self.pid, os.WNOHANG))[0] == 0:
            assert time.monotonic() < end, f"ssh never ends:\n{self.screen()}"
            self.read()
        self.read()
        return os.waitstatus_to_exitcode(done[1])


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def main():
    subprocess.run(["cargo", "build", "--quiet", "-p", "luneo-beam-remote", "--example", "serve"], cwd=ROOT, check=True)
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
    print("OK")


def check(me, other):
    assert me.says("echo in") == "in\n"
    r = other.run("ls")
    assert r.returncode == 255 and b"Permission denied" in r.stderr, r
    commands(me)
    terminal(me)


def commands(me):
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
    assert r.returncode == 1 and b"A text is open" in r.stderr, r
    a.type("abc\x13")
    a.until("saved|5 lines")
    a.type("\x1b")
    a.until("opens it")
    assert me.says("cat /home/notes.txt").startswith("abcone\n")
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
    assert a.ends() == 1 and b"works here now" in a.raw and b"\x1b[?1049l" in a.raw
    b.type("seq 100000\r")
    b.until("50|100")
    b.type("\x03")
    b.until("stopped")
    b.type("exit\r")
    assert b.ends() == 0 and b.raw.count(b"\x1b[?1049l") == 1
    c = Terminal(me)
    c.until(r"^/$")
    c.type("\x04")
    assert c.ends() == 0


if __name__ == "__main__":
    main()
