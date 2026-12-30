#!/usr/bin/env python3
"""Storage in the network (crates/smb) against a real Samba on this computer, at a port of its own and only for 127.0.0.1: scripts/smb_test.py [-v] [speed]

Samba runs as whoever runs this, with everything it needs in a temporary folder; no service of the system is touched. Without `smbd` nothing is tested.
"""
import contextlib
import getpass
import os
import pathlib
import random
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time

from ssh_test import free_port

ROOT = pathlib.Path(__file__).resolve().parent.parent
VERBOSE = "-v" in sys.argv
PASSWORD = "Größe 7 & more"


class Samba:
    """A server with the shares FILES (with a password), OPEN (for guests), LOCKED (only to be read) and SECRET (only encrypted)."""

    def __init__(self, folder, *lines, password=PASSWORD):
        self.folder, self.port, self.user = pathlib.Path(folder), free_port(), getpass.getuser()
        for name in ["files", "open", "locked", "secret", "state", "log"]:
            (self.folder / name).mkdir(exist_ok=True)
        dirs = "\n".join(f"{kind} directory = {self.folder}/state" for kind in ["private", "lock", "state", "cache", "pid"])
        extra = "\n".join(lines)
        share = lambda name, more: f"[{name}]\npath = {self.folder}/{name.lower()}\nread only = no\n{more}\n"
        self.conf = self.folder / "smb.conf"
        self.conf.write_text(f"""[global]
server role = standalone server
netbios name = TESTNAS
interfaces = 127.0.0.1
bind interfaces only = yes
smb ports = {self.port}
disable netbios = yes
load printers = no
disable spoolss = yes
rpc start on demand helpers = no
map to guest = Bad User
guest account = {self.user}
passdb backend = tdbsam:{self.folder}/state/passdb.tdb
{dirs}
ncalrpc dir = {self.folder}/state/ncalrpc
log file = {self.folder}/log/smbd
log level = 1
server min protocol = SMB2_02
{extra}

{share("FILES", "")}
{share("OPEN", "guest ok = yes")}
{share("LOCKED", "read only = yes")}
{share("SECRET", "server smb encrypt = required")}
""")
        subprocess.run(["pdbedit", "-s", self.conf, "-a", "-u", self.user, "-t"], input=f"{password}\n{password}\n".encode(), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
        self.start()

    def start(self):
        self.out = open(self.folder / "log/out", "ab")
        self.process = subprocess.Popen(["smbd", "-F", "--no-process-group", "-s", self.conf, "-l", self.folder / "log"], stdin=subprocess.DEVNULL, stdout=self.out, stderr=self.out, start_new_session=True)
        end = time.monotonic() + 15
        while True:
            with contextlib.suppress(OSError), socket.create_connection(("127.0.0.1", self.port), 1):
                if self.is_whole():
                    return
            if self.process.poll() is not None or time.monotonic() > end:
                self.stop()
                raise AssertionError("the server didn't come up: " + (self.folder / "log/out").read_text() + self.log())
            time.sleep(0.05)

    def is_whole(self):
        """Its port is open before its notify daemon has said its name, a process of its own. Until then it answers whoever wants a share with
        NT_STATUS_NO_MEMORY (c0000017), however much memory there is."""
        return subprocess.run(["smbcontrol", "-s", self.conf, "-t", "2", "notify-daemon", "ping"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0

    def log(self):
        return "".join(p.read_text(errors="replace") for p in (self.folder / "log").glob("log.smbd*"))

    def stop(self):
        """With all its children: only those of the group that was made for it."""
        with contextlib.suppress(ProcessLookupError):
            os.killpg(self.process.pid, signal.SIGKILL)
        self.process.wait()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.stop()


def there_is_samba():
    return all(map(shutil.which, ["smbd", "pdbedit", "smbcontrol"]))


class Client:
    """`--example nas` with a share."""

    def __init__(self, port, share, *who):
        self.process = subprocess.Popen([ROOT / "target/release/examples/nas", f"127.0.0.1:{port}", f"//TESTNAS/{share}", *who], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def ask(self, *words):
        self.process.stdin.write("\t".join(map(str, words)) + "\n")
        self.process.stdin.flush()
        line = self.process.stdout.readline().rstrip("\n")
        assert line, (words, self.process.stderr.read())
        good, ms, said = line.split("\t", 2)
        if VERBOSE:
            print(f"{' '.join(map(str, words))}: {good} {said[:150]} ({ms} ms)")
        self.ms = int(ms)
        return good == "ok", said

    def says(self, *words):
        good, said = self.ask(*words)
        assert good, (words, said)
        return said

    def fails(self, *words):
        good, said = self.ask(*words)
        assert not good, (words, said)
        return said

    def close(self):
        """What it logged."""
        self.process.stdin.close()
        log = self.process.stderr.read()
        assert self.process.wait(10) == 0, log
        if VERBOSE:
            print(log)
        return log


def names(listing):
    return [e.split(":")[0] for e in listing.split("|") if e]


def everything(nas, tmp, share, log, *who):
    """Whatever can be done with files, and whether the server has the same."""
    c, there = Client(nas.port, share, *who), nas.folder / share.lower()
    c.says("ready")
    assert c.says("ls", "/") == ""
    data = random.Random(3).randbytes(5_000_003)
    (tmp / "a").write_bytes(data)
    (tmp / "empty").write_bytes(b"")
    # There and back.
    assert c.says("put", tmp / "a", "/A long näme.bin") == str(len(data))
    c.says("settle", "/")
    assert (there / "A long näme.bin").read_bytes() == data
    c.says("get", "/a LONG näme.bin", tmp / "b")
    assert (tmp / "b").read_bytes() == data
    c.says("pieces", "/A long näme.bin", tmp / "a")
    c.says("put", tmp / "empty", "/none")
    assert c.says("find", "/NONE") == "none:File:0" and (there / "none").read_bytes() == b""
    # Behind the end, and in the middle.
    c.says("append", tmp / "a", "/none")
    c.says("append", tmp / "a", "/none")
    # Whoever writes in the middle changes nothing by which it is known.
    was = c.says("stamp", "/none")
    time.sleep(0.02)
    c.says("patch", tmp / "a", "/none", 1000)
    assert c.says("stamp", "/none") == was
    assert "shorter" in c.fails("patch", tmp / "a", "/none", 6_000_000)
    c.says("settle", "/none")
    assert (there / "none").read_bytes() == data[:1000] + data + data[1000:]
    # Folders and names.
    c.says("mkdir", "/Folder")
    assert "exists" in c.fails("mkdir", "/folder") or "already" in c.fails("mkdir", "/folder")
    c.says("mkdir", "/Folder/in it")
    c.says("mv", "/none", "/Folder/in it/x")
    assert "not found" in c.fails("find", "/none") and "not found" in c.fails("get", "/none", tmp / "b")
    assert "not found" in c.fails("ls", "/nothing/here") and "not found" in c.fails("find", "/nothing/here")
    c.fails("rm", "/Folder")
    c.fails("mv", "/A long näme.bin", "/Folder/in it/X")
    c.says("over", "/A long näme.bin", "/Folder/in it/X")
    assert (there / "Folder/in it").is_dir() and [p.read_bytes() for p in (there / "Folder/in it").iterdir()] == [data]
    c.says("mv", "/Folder", "/FOLDER")
    assert names(c.says("ls", "/")) == ["FOLDER"]
    c.says("rm", "/folder/in it/x")
    c.says("rm", "/folder/in it")
    c.says("rm", "/folder")
    assert list(there.iterdir()) == []
    # What is no name here never gets to the server.
    for bad in ["/a:b", "/a*", "/x/../y", "/a?", "/a\\b"]:
        assert "not found" in c.fails("find", bad)
        c.fails("put", tmp / "empty", bad)
    free, room = map(int, c.says("df").split())
    assert 0 < free < room and abs(shutil.disk_usage(there).free - free) < 1 << 30
    # Sorted, folders first, more than one answer has.
    (there / "many").mkdir()
    for i in range(3000):
        (there / f"many/{'Xx'[i % 2]}{i * 7919 % 3000:05} with a longer name.txt").touch()
    (there / "many/z").mkdir()
    listed = names(c.says("ls", "/many"))
    assert listed == ["z"] + sorted((n for n in os.listdir(there / "many") if n != "z"), key=str.lower)
    shutil.rmtree(there / "many")
    # Nobody else is in the way for long.
    c.says("put", tmp / "empty", "/left")
    c.says("hold", 1.5)
    c.says("leave")
    c.says("rm", "/left")
    log_ = c.close()
    assert all(l in log_ for l in log), log_


def refusals(nas, tmp):
    user = nas.user
    for who, share, words in [
        ((user, "wrong"), "FILES", "wrong user or password"), (("nobody-here", "x"), "FILES", "Without -u"), ((), "FILES", "wants a user"), ((user, PASSWORD), "NOTHING", "no share NOTHING"), ((), "SECRET", "guest"), ((user, PASSWORD), "IPC$", "no files"),
    ]:
        c = Client(nas.port, share, *who)
        assert words in (said := c.fails("ready")), said
        # It isn't tried again and again.
        c.fails("ls", "/")
        assert c.ms < 50 and ("Failed" if share == "NOTHING" else "Refused") in c.says("state")
        c.close()
    c = Client(nas.port, "LOCKED", user, PASSWORD)
    (nas.folder / "locked/x").write_text("text")
    c.says("get", "/x", tmp / "b")
    assert (tmp / "b").read_text() == "text"
    for line in [("put", tmp / "empty", "/y"), ("rm", "/x"), ("mv", "/x", "/y"), ("mkdir", "/z")]:
        # Which of them depends on the server and on who runs it.
        said = c.fails(*line)
        assert any(why in said for why in ("allow", "read", "can't be changed")), said
    c.close()


def lost(nas, tmp):
    """The server goes away and comes back."""
    c, there = Client(nas.port, "FILES", nas.user, PASSWORD), nas.folder / "files"
    (tmp / "piece").write_bytes(bytes(100_000))
    c.says("put", tmp / "piece", "/x")
    nas.stop()
    # What only the server's memory may have had is told.
    c.says("hold", 0.2)
    assert "lost" in (said := c.fails("settle", "/")), said
    c.says("settle", "/")
    c.fails("ls", "/")
    nas.start()
    c.says("hold", 4.1)
    assert names(c.says("ls", "/")) == ["x"]
    c.says("get", "/x", tmp / "b")
    # Reading goes on by itself with a new connection.
    nas.stop()
    nas.start()
    c.says("get", "/x", tmp / "b")
    assert (tmp / "b").read_bytes() == bytes(100_000)
    c.says("rm", "/x")
    assert "gone" in c.close()


class Middleman:
    """Between client and server: from byte `after` of what the server says on, one byte in 50000 is another one."""

    def __init__(self, to, after):
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.port, self.to, self.after = self.listener.getsockname()[1], to, after
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self):
        with contextlib.suppress(OSError):
            while True:
                here = self.listener.accept()[0]
                there = socket.create_connection(("127.0.0.1", self.to))
                threading.Thread(target=self.carry, args=(here, there, False), daemon=True).start()
                threading.Thread(target=self.carry, args=(there, here, True), daemon=True).start()

    def carry(self, a, b, changes):
        said, change = 0, self.after
        with contextlib.suppress(OSError):
            while data := bytearray(a.recv(65536)):
                while changes and change < said + len(data):
                    data[change - said] ^= 1
                    change += 50_000
                said += len(data)
                b.sendall(data)
        for s in (a, b):
            with contextlib.suppress(OSError):
                s.shutdown(socket.SHUT_RDWR)


def changed_on_the_way(nas, tmp):
    """Whoever sits in between can end it, but not change a byte of a file."""
    data = random.Random(5).randbytes(1_000_000)
    for share in ["FILES", "SECRET"]:
        (nas.folder / share.lower() / "x").write_bytes(data)
        for after in [*range(5, 1500, 61), 30_000, 700_000]:
            c = Client(Middleman(nas.port, after).port, share, nas.user, PASSWORD)
            (tmp / "b").unlink(missing_ok=True)
            good, said = c.ask("get", "/x", tmp / "b")
            assert not good or (tmp / "b").read_bytes() == data, (share, after)
            # Far behind, what came before it is good, and a new connection goes on from there.
            assert not good or after > 128 << 10, (share, after)
            c.close()
        (nas.folder / share.lower() / "x").unlink()


def speed(nas, tmp):
    size = 256 << 20
    (tmp / "large").write_bytes(random.Random(1).randbytes(1 << 20) * (size >> 20))
    for share, who in [("OPEN", ()), ("FILES", (nas.user, PASSWORD)), ("SECRET", (nas.user, PASSWORD))]:
        c = Client(nas.port, share, *who)
        c.says("ready")
        for line in [("put", tmp / "large", "/large"), ("settle", "/"), ("get", "/large", tmp / "back")]:
            c.says(*line)
            print(f"{share} {line[0]}: {c.ms} ms, {size / 1000 / max(c.ms, 1):.0f} MB/s")
        c.says("rm", "/large")
        print(c.close().strip())


KINDS = [
    # Lines for its settings, and what the log says then.
    ([], ["SMB 3.1.1"]),
    (["server smb3 signing algorithms = AES-128-CMAC"], ["SMB 3.1.1"]),
    (["server smb encrypt = required", "server smb3 encryption algorithms = AES-128-GCM"], ["SMB 3.1.1, encrypted"]),
    (["server smb encrypt = required", "server smb3 encryption algorithms = AES-128-CCM"], ["SMB 3.1.1, encrypted"]),
    (["server max protocol = SMB3_02", "server signing = mandatory"], ["SMB 3.0.2, signed"]),
    (["server max protocol = SMB3_00", "server smb encrypt = required"], ["SMB 3.0.0, encrypted"]),
    (["server max protocol = SMB2_10"], ["SMB 2.1.0, signed"]),
]


def main():
    if not there_is_samba():
        print("SKIPPED: there is no smbd here")
        return
    subprocess.run(["cargo", "build", "--quiet", "--release", "-p", "luneo-beam-smb", "--example", "nas"], cwd=ROOT, check=True)
    (ROOT / "target/t").mkdir(parents=True, exist_ok=True)
    for i, (lines, log) in enumerate(KINDS):
        with tempfile.TemporaryDirectory(dir=ROOT / "target/t") as folder, Samba(folder, *lines) as nas:
            tmp = nas.folder / "tmp"
            tmp.mkdir()
            try:
                if "speed" in sys.argv:
                    speed(nas, tmp)
                    break
                everything(nas, tmp, "FILES", log, nas.user, PASSWORD)
                if i == 0:
                    everything(nas, tmp, "OPEN", ["as a guest"])
                    everything(nas, tmp, "SECRET", ["encrypted"], nas.user, PASSWORD)
                    refusals(nas, tmp)
                    changed_on_the_way(nas, tmp)
                    lost(nas, tmp)
            except BaseException:
                print(nas.log()[-3000:])
                raise
            print("OK", *lines)


if __name__ == "__main__":
    main()
