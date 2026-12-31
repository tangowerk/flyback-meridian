#!/usr/bin/env python3
"""Made-up servers of the old kind for tests: FTP here, others below. Each behaves well for most names and badly for some.

fake_classics.py [NAME=PORT ...] starts all of them, prints one line with their ports as JSON, and runs until its input ends.
"""
import json
import socket
import sys
import threading
import time

BIG = bytes((i * i >> 9) & 255 for i in range(1_000_003))


def serve(answer, port=0):
    """A thread for each caller. The port."""
    listener = socket.create_server(("0.0.0.0", port), backlog=20)

    def one(line):
        try:
            with line:
                answer(line)
        except (OSError, ValueError, IndexError):
            pass

    def all_():
        while True:
            line, _ = listener.accept()
            threading.Thread(target=one, args=(line,), daemon=True).start()

    threading.Thread(target=all_, daemon=True).start()
    return listener.getsockname()[1]


class Ftp:
    """Users: anonymous, kim (password secret), old (knows nothing new, and names another computer for its files), dos (as Windows writes lists)."""

    def __init__(self):
        self.files = {
            "/readme.txt": b"hello\r\nfrom there\r\n", "/pub/big.bin": BIG, "/pub/cut.bin": BIG, "/pub/a b.txt": b"spaces\r\n", "/pub/one.txt": b"1\r\n", "/pub/two.txt": b"2\r\n",
            "/pub/\x1b[31mred": b"x", "/pub/gr\u00fcn.txt": b"green", "/pub/empty": b"",
        }
        self.folders = {"/", "/pub", "/in"}
        self.said = []

    def whole(self, folder, name):
        parts = [] if name.startswith("/") else [p for p in folder.split("/") if p]
        for part in name.split("/"):
            if part == "..":
                parts = parts[:-1]
            elif part not in ("", "."):
                parts.append(part)
        return "/" + "/".join(parts)

    def inside(self, folder):
        stem = folder.rstrip("/") + "/"
        for name in sorted(self.folders):
            if name != "/" and name.startswith(stem) and "/" not in name[len(stem):]:
                yield name[len(stem):], None
        for name, data in list(self.files.items()):
            if name.startswith(stem) and "/" not in name[len(stem):]:
                yield name[len(stem):], len(data)

    def __call__(self, line):
        user, folder, rest, door, old = "", "/", 0, None, None
        cut = True
        file = line.makefile("rb")

        def say(text):
            line.sendall(text.encode("latin-1" if user == "old" else "utf-8") + b"\r\n")

        say("220-Welcome to nowhere\r\n220-  220 is what this line isn't\r\n220 Ready")
        while raw := file.readline():
            text = raw.decode("latin-1" if user == "old" else "utf-8").rstrip("\r\n")
            self.said.append(text)
            verb, _, what = text.partition(" ")
            verb = verb.upper()
            path = self.whole(folder, what)
            if verb == "USER":
                user = what
                say("230 come in" if what in ("old", "dos") else "331 Password?")
            elif verb == "PASS":
                say("230 Hello " + user if user != "kim" or what == "secret" else "530 Wrong password")
            elif verb == "FEAT" and user != "old":
                say("211-What there is\r\n SIZE\r\n REST STREAM\r\n UTF8" + ("" if user == "dos" else "\r\n MLST type*;size*;") + "\r\n211 End")
            elif verb in ("TYPE", "OPTS", "NOOP"):
                say("200 fine")
            elif verb == "PWD":
                say(f'257 "{folder}" is where you are')
            elif verb in ("CWD", "CDUP"):
                path = path if verb == "CWD" else self.whole(folder, "..")
                if path in self.folders:
                    folder = path
                    say("250 there")
                else:
                    say("550 No such folder")
            elif verb == "SIZE" and user != "old":
                say(f"213 {len(self.files[path])}" if path in self.files else "550 No such file")
            elif verb in ("EPSV", "PASV") and (verb == "PASV" or user != "old"):
                door = socket.create_server(("0.0.0.0", 0))
                door.settimeout(10)
                port = door.getsockname()[1]
                # Another computer: nobody may go there.
                say(f"229 Go to (|||{port}|)" if verb == "EPSV" else f"227 Go to (10,0,0,1,{port >> 8},{port & 255})")
            elif verb == "REST":
                rest = int(what)
                say("350 and now?")
            elif verb in ("RETR", "STOR", "LIST", "MLSD"):
                if door is None:
                    say("425 no line")
                    continue
                if verb == "RETR" and path not in self.files:
                    say("550 No such file")
                    door.close()
                    continue
                data, _ = door.accept()
                door.close()
                door = None
                say("150 here it comes")
                with data:
                    if verb == "STOR":
                        got = b""
                        while some := data.recv(65536):
                            got += some
                            if path.startswith("/in/full"):
                                break
                        if path.startswith("/in/full"):
                            say("552 The disk is full")
                            continue
                        self.files[path] = got
                    elif verb == "RETR":
                        out = self.files[path][rest:]
                        broken = path == "/pub/cut.bin" and cut
                        data.sendall(out[: len(out) // 2] if broken else out)
                        if broken:
                            cut = False
                            say("426 The line broke")
                            continue
                    else:
                        out = "total 7\r\n" if verb == "LIST" and user != "dos" else ""
                        for name, size in self.inside(self.whole(folder, what)):
                            if verb == "MLSD":
                                out += f"type={'dir' if size is None else 'file'};size={size or 0}; {name}\r\n"
                            elif user == "dos":
                                out += f"12-31-26  11:20PM  {'<DIR>' if size is None else size:>12} {name}\r\n"
                            else:
                                out += f"{'d' if size is None else '-'}rw-r--r--   1 ftp      ftp  {size or 0:>12} Dec 31 12:00 {name}\r\n"
                        data.sendall(out.encode("latin-1" if user == "old" else "utf-8"))
                rest = 0
                say("226 That was all")
            elif verb == "DELE" and path in self.files:
                del self.files[path]
                say("250 gone")
            elif verb == "MKD":
                self.folders.add(path)
                say(f'257 "{path}" made')
            elif verb == "RMD" and path in self.folders:
                self.folders.discard(path)
                say("250 gone")
            elif verb == "RNFR" and path in self.files:
                old = path
                say("350 to what?")
            elif verb == "RNTO" and old:
                self.files[path] = self.files.pop(old)
                say("250 renamed")
            elif verb == "QUIT":
                say("221 Bye")
                return
            else:
                say("502 Never heard of it" if verb in ("FEAT", "SIZE", "EPSV", "MLSD") else "550 No")


PNG = bytes.fromhex(
    "89504e470d0a1a0a0000000d4948445200000002000000020802000000fdd49a730000001249444154789c63f8cfc0f0ff3f030383080010f702fe5e0d1a3a0000000049454e44ae426082")


class Gopher:
    """Menus with all kinds of lines, also bad ones, and one that leads to a computer at home."""

    def __init__(self):
        self.said = []

    def __call__(self, line):
        file = line.makefile("rb")
        asked = file.readline().rstrip(b"\r\n").decode()
        self.said.append(asked)
        host, port = line.getsockname()[0], line.getsockname()[1]
        way, _, word = asked.partition("\t")

        def menu(*rows):
            out = ""
            for row in rows:
                kind, name, selector, *there = row
                there = there or (["error.host", 1] if kind in "i3" else [self.host, port])
                out += f"{kind}{name}\t{selector}\t{there[0]}\t{there[1]}\r\n"
            line.sendall(out.encode() + b".\r\n")

        if way == "":
            menu(
                ("i", " _____         A small place", ""), ("i", "|     |        with a picture made of letters", ""), ("i", "|_____|  /\\/\\/\\/\\/\\/\\/\\/\\/\\/\\/\\/\\/\\/\\/\\/\\/\\", ""), ("i", "", ""),
                ("i", "Welcome to a server that only exists for tests. It has a few things of", ""), ("i", "every kind, and one or two that nobody should follow.", ""), ("i", "", ""),
                ("0", "About this place, in a text that has some more words in its name than fit into forty columns", "/about.txt"), ("1", "Weather and tides", "/deep"), ("7", "Look for something", "/find"), ("i", "", ""),
                ("I", "A picture of a lighthouse", "/light.png"), ("s", "Sound of the sea", "/sea.wav"), ("9", "Everything in one file", "/all.zip"), ("h", "The same on the web", "URL:http://www.example.org/"),
                ("8", "Log in", "guest"), ("1", "The printer at home", "/x", "192.168.7.1", port), ("0", "Goes on for ever", "/ever"), ("0", "Says nothing", "/silent"), ("0", "\x1b[31mRed", "/red"), ("3", "This one is broken", ""), ("h", "A page", "/page.html"))
        elif way == "/deep":
            menu(*(("0", f"Day {i}", f"/day/{i}") for i in range(1, 101)))
        elif way == "/find":
            menu(("i", f"You looked for {word}", ""), ("0", f"All about {word}", "/about.txt"))
        elif way == "/about.txt":
            line.sendall(b"ABOUT\r\n\r\nThis text was written for a terminal with eighty columns, as they all\r\nwere, and it flows anew on a TV set that has only forty of them.\r\n\r\n"
                         b"..one point\r\n" + b"".join(b"line %d\r\n" % i for i in range(60)) + b"the end, \x1b[2J\x1b[31mnot red\r\n.\r\n")
        elif way == "/light.png":
            line.sendall(PNG)
        elif way == "/all.zip":
            line.sendall(BIG)
        elif way == "/page.html":
            line.sendall("<html><title>Page</title><p>One &amp; <b>two</b></html>".encode())
        elif way == "/ever":
            for _ in range(4000):
                line.sendall(b"and on and on and on\r\n" * 100)
        elif way == "/silent":
            time.sleep(100)
        elif way.startswith("/day/"):
            line.sendall(f"Day {way[5:]}\r\n".encode())
        else:
            menu(("3", "There is no such thing", ""))

    host = "192.168.7.9"


SERVERS = {"ftp": Ftp, "gopher": Gopher}


def start(ports=None):
    """Starts all of them; their ports."""
    return {name: serve(make(), (ports or {}).get(name, 0)) for name, make in SERVERS.items()}


if __name__ == "__main__":
    wanted = dict(word.split("=") for word in sys.argv[1:])
    print(json.dumps(start({name: int(port) for name, port in wanted.items()})), flush=True)
    sys.stdin.read()
