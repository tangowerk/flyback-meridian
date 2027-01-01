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
            "/pub/\x1b[31mred": b"x", "/pub/gr\u00fcn.txt": b"green", "/pub/empty": b"", "/pub/lost.bin": BIG,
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
                if verb == "RETR" and (path not in self.files or path == "/pub/lost.bin"):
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
                        lost = False
                        try:
                            while some := data.recv(65536):
                                got += some
                                if path.startswith("/in/full"):
                                    break
                        except ConnectionError:
                            lost = True
                        if path.startswith("/in/full"):
                            say("552 The disk is full")
                            continue
                        self.files[path] = got
                        if lost:
                            say("426 The line broke")
                            continue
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


class Gemini:
    """Without TLS, which a test adds (`tls`: a context). Pages with links of all kinds, questions, places that lead on, and faults."""

    def __init__(self, tls=None):
        self.said, self.tls = [], tls

    def __call__(self, line):
        if self.tls:
            line = self.tls.wrap_socket(line, server_side=True)
        try:
            self.serve(line)
        finally:
            if self.tls:
                line.unwrap()

    def serve(self, line):
        # Whoever doesn't like the certificate hangs up without a word. Whether that is seen here or comes as a fault is chance.
        if not (asked := line.makefile("rb").readline()):
            return
        asked = asked.rstrip(b"\r\n").decode()
        self.said.append(asked)
        way = "/" + asked.partition("://")[2].partition("/")[2]
        page = {
            "/": "# A \x1b[31mcapsule\r\n\r\nWelcome to a place that only exists for tests. Each paragraph is one long line here, and the screen breaks it.\r\nThis one stays apart.\r\n\r\n=> about.gmi About this place\r\n"
                 "=> /ask Asks for a word\n=> /pin Asks for a secret\n=> /old It has moved\n=> /circle Leads in circles\n=> /home Leads to a printer at home\n=> /web Leads into the web\n"
                 "=> light.png A picture\n=> all.zip A file\n=> https://www.example.org/ The web\n=> gopher://192.168.7.9/ Gopher\n=> /gone Nothing\n=> /who Wants to know who you are\n"
                 "## More\n* one\n* two\n> Somebody said that.\n```\n  /\\_/\\   ( drawn )\n```\n",
            "/about.gmi": "# About\n=> . Back to the beginning\n",
            "/text": "",
        }.get(way.partition("?")[0])
        if way.startswith("/ask?") or way.startswith("/pin?"):
            line.sendall(f"20 text/plain\r\nYou said {way[5:]}\r\n".encode())
        elif page is not None:
            line.sendall(b"20 text/gemini; lang=en\r\n" + page.encode())
        elif way == "/light.png":
            line.sendall(b"20 image/png\r\n" + PNG)
        elif way == "/all.zip":
            line.sendall(b"20 application/zip\r\n" + BIG)
        else:
            line.sendall({"/ask": "10 Which word?", "/pin": "11 Which number?", "/old": "31 about.gmi", "/circle": "30 /circle", "/home": "30 gemini://192.168.7.1/", "/web": "30 https://www.example.org/", "/who": "60 Who are you?",
                          "/rubbish": "HTTP/1.1 400 Bad Request"}.get(way, "51 Not \x1b[2Jhere").encode() + b"\r\n")


class Nntp:
    """Groups for kim (password secret) and everybody; `private.group` wants a name, `test.slow` hangs up after each article list."""

    def __init__(self):
        self.lock = threading.Lock()
        text = "Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: "
        flowed = text + "quoted-printable\r\n\r\nWhat somebody writes with a program of today is one long line for each paragraph, and that has to fit =\r\non every screen.\r\n\r\nGr=C3=BC=C3=9Fe\r\n-- \r\nJo\r\n"
        latin = "Content-Type: text/plain; charset=iso-8859-1\r\n\r\n".encode() + "Jo wrote:\r\n> What somebody writes\r\n\r\nSch\u00f6n \x1b[2J gesagt.\r\n.with a point\r\n\r\nSee <https://news.example/tv?a=1>.\r\n".encode("latin-1")
        mixed = ("Content-Type: multipart/mixed; boundary=xx\r\n\r\n--xx\r\n\r\nA picture.\r\n--xx\r\nContent-Type: image/png; name=tower.png\r\nContent-Transfer-Encoding: base64\r\n\r\neHg=\r\n--xx--\r\n").encode()
        self.groups = {
            "comp.sys.tv": [
                ("Which tube is the best?", "Jo Smith <jo@a.example>", "<1@a>", "", flowed.encode()),
                ("=?utf-8?Q?Gr=C3=BC=C3=9Fe?= to all", "=?iso-8859-1?Q?J=F6rg?= <j@a.example>", "<2@a>", "", b"\r\nHello.\r\n"),
                ("Re: Which tube is the best?", "Ada <ada@a.example>", "<3@a>", "<1@a>", latin),
                ("Re: Which tube is the best?", "Kim <kim@a.example>", "<4@a>", "<1@a> <3@a>", mixed),
                ("Scan \x1b[31mlines", "Max <max@a.example>", "<5@a>", "", b"\r\n" + b"".join(b"line %d\r\n" % i for i in range(100))),
            ],
            "comp.sys.tv.repair": [("Smoke", "Jo <jo@a.example>", "<9@a>", "", b"\r\nIt is gone.\r\n")],
            "comp.empty": [], "private.group": [("Secret", "Kim <kim@a.example>", "<10@a>", "", b"\r\nYou may read this.\r\n")],
            "test.slow": [("Slow", "Jo <jo@a.example>", "<11@a>", "", b"\r\nstill here\r\n")], "test.ever": [("Ever", "Jo <jo@a.example>", "<12@a>", "", b"\r\n")],
        }
        self.sent = []

    def head(self, name, i):
        subject, who, id_, answers, body = self.groups[name][i]
        return f"Subject: {subject}\r\nFrom: {who}\r\nMessage-ID: {id_}\r\n" + (f"References: {answers}\r\n" if answers else "") + f"Newsgroups: {name}\r\nDate: Thu, {i + 1} Oct 2026 12:0{i}:00 +0000\r\n"

    def __call__(self, line):
        file = line.makefile("rb")
        say = lambda words: line.sendall(words.encode() + b"\r\n")
        user, known, group, first = "", False, None, 101
        say("200 made-up news, posting allowed")
        while words := file.readline(2000).decode().split():
            word = " ".join(words[:2]).upper() if words[0].upper() in ("AUTHINFO", "LIST", "MODE") else words[0].upper()
            if word == "MODE READER":
                say("200 posting allowed")
            elif word == "AUTHINFO USER":
                user = words[2]
                say("381 and the password?")
            elif word == "AUTHINFO PASS":
                known = (user, words[2]) == ("kim", "secret")
                say("281 welcome" if known else "481 no")
            elif word == "LIST ACTIVE":
                part = words[2].strip("*") if len(words) > 2 else ""
                rows = [f"{n} {first + len(g) - 1} {first} y\r\n" for n, g in self.groups.items() if part in n]
                say("215 groups\r\n" + "".join(rows) + "bad\x1b[31m 1 1 y\r\n.")
            elif word == "GROUP":
                if words[1] not in self.groups:
                    say("411 no such group")
                elif words[1].startswith("private") and not known:
                    say("480 who are you?")
                else:
                    group = words[1]
                    n = len(self.groups[group])
                    say(f"211 {n} {first} {first + n - 1} {group}")
            elif word == "OVER":
                say("500 what?")
            elif word == "XOVER" and group:
                a, b = (int(n) - first for n in words[1].split("-"))
                rows = []
                for i in range(max(a, 0), min(b + 1, len(self.groups[group]))):
                    subject, who, id_, answers, body = self.groups[group][i]
                    rows.append(f"{first + i}\t{subject}\t{who}\tThu, {i + 1} Oct 2026 12:0{i}:00 +0000\t{id_}\t{answers}\t{len(body)}\t9\r\n")
                say("224 here\r\n" + "".join(rows) + ".")
                if group == "test.slow":
                    return
            elif word == "ARTICLE" and group:
                i = int(words[1]) - first
                if not 0 <= i < len(self.groups[group]):
                    say("423 not any more")
                    continue
                say("220 here")
                body = self.groups[group][i][4].replace(b"\r\n.", b"\r\n..")
                # The body brings the rest of its head.
                line.sendall(self.head(group, i).encode() + body)
                while group == "test.ever":
                    line.sendall(b"and on\r\n" * 1000)
                line.sendall(b".\r\n")
            elif word == "POST":
                say("340 go on")
                text = b""
                while not text.endswith(b"\r\n.\r\n"):
                    text += file.readline()
                head = dict(l.split(": ", 1) for l in text.decode().replace("\r\n ", " ").split("\r\n\r\n")[0].split("\r\n"))
                if "bad" in head["Subject"]:
                    say("441 we don't want this")
                    continue
                with self.lock:
                    rest = "".join(f"{n}: {v}\r\n" for n, v in head.items() if n.startswith(("Content", "MIME")))
                    body = text[text.index(b"\r\n\r\n") + 4:-3].replace(b"\r\n..", b"\r\n.")
                    self.groups[head["Newsgroups"]].append((head["Subject"], head["From"], f"<{len(text)}@b>", head.get("References", ""), rest.encode() + b"\r\n" + body))
                say("240 thank you")
            elif word == "QUIT":
                say("205 bye")
                return
            else:
                say("500 what?")


class Irc:
    """A channel #tv with ada, who answers `hello` and says some things that no terminal should get; `quit` there makes the server hang up, and `later` lets it ask who is there 5 s later."""

    def __init__(self):
        self.said = []

    def __call__(self, line):
        file = line.makefile("rb")
        say = lambda words: line.sendall(words.encode() + b"\r\n")
        nick, known = "", False
        say(":irc.example NOTICE * :*** Looking up your hostname...")
        while text := file.readline(2000).decode():
            word, _, rest = text.strip().partition(" ")
            self.said.append(text.strip())
            where, _, words = rest.partition(" :")
            if word == "NICK":
                if rest == "taken":
                    say(":irc.example 433 * taken :Nickname is already in use")
                    continue
                if known:
                    say(f":{nick}!u@h NICK :{rest}")
                nick = rest
            elif word == "PONG":
                say(f":ada!a@h PRIVMSG #tv :pong was {rest}")
            elif word == "PING":
                say(f":irc.example PONG irc.example {rest}")
            elif word == "JOIN":
                if rest == "#closed":
                    say(f":irc.example 473 {nick} #closed :Cannot join channel (+i)")
                    continue
                say(f":{nick}!u@h JOIN {rest}\r\n:irc.example 332 {nick} {rest} :Tubes \x02and\x02 more \x1b[2J\r\n:irc.example 353 {nick} = {rest} :{nick} @ada +Bob[1]\r\n:irc.example 353 {nick} = {rest} :max\r\n:irc.example 366 {nick} {rest} :End")
                say("PING :are you there")
            elif word == "PART":
                say(f":{nick}!u@h PART {rest}")
            elif word == "PRIVMSG":
                if words == "hello":
                    say(f":ada!a@h PRIVMSG {where} :hello {nick}, this is \x0304red\x03 and \x1b[31mnot this\r\n:ada!a@h PRIVMSG {where} :\x01ACTION waves\x01\r\n:max!m@h PRIVMSG {nick} :only for you\r\n:max!m@h PRIVMSG {nick} :\x01VERSION\x01\r\n:max!m@h QUIT :Ping timeout")
                elif words == "flood":
                    line.sendall(b":x!x@h JOIN #tv\r\n\xff\xfe\x00garbage\r\n:\r\n" * 3000 + b"".join(b":n%d!x@h PRIVMSG %s :hi\r\n" % (i, nick.encode()) for i in range(100)) + b"x" * 100000 + b"\r\n:ada!a@h PRIVMSG #tv :after it\r\n")
                elif words == "quit":
                    return
                elif words == "later":
                    threading.Timer(5, say, ["PING :behind"]).start()
                elif words == "said?":
                    say(f":ada!a@h PRIVMSG {where} :" + " | ".join(self.said[-6:-1]).replace("\x01", "^"))
            elif word == "QUIT":
                say("ERROR :bye")
                return
            if word == "USER" or word == "NICK" and not known and nick and any(s.startswith("USER") for s in self.said):
                known = True
                say(f":irc.example 001 {nick} :Welcome to a made-up network\r\n:irc.example 372 {nick} :- be kind")


def finger(line):
    asked = line.makefile("rb").readline(500).decode().strip()
    if asked == "ever":
        while True:
            line.sendall(b"and on\r\n" * 500)
    line.sendall(f"Login: {asked}\r\nName: Kim \x1b[2JExample\r\nPlan:\tnone\r\n".encode())


class Whois:
    """The first says that the second (this one again, by another name) knows more."""

    def __call__(self, line):
        asked = line.makefile("rb").readline(500).decode().strip()
        line.sendall(f"% made up\r\nrefer: whois.home.example\r\ndomain: {asked}\r\n".encode())


def tftp(port=0):
    """`old/NAME` is served without options, `lossy/NAME` loses every third packet and says others twice; what is brought can be fetched."""
    files = {"boot.bin": BIG[:200_000], "even.bin": BIG[:4096], "empty": b""}
    listener = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    listener.bind(("0.0.0.0", port))

    def one(packet, who):
        line = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        line.bind(("0.0.0.0", 0))
        line.settimeout(0.3)
        words = packet[2:].split(b"\0")
        name, puts = words[0].decode(), packet[1] == 2
        kind, _, last = name.rpartition("/")
        sent = 0

        def say(data):
            nonlocal sent
            sent += 1
            for _ in range(0 if kind == "lossy" and sent % 3 == 2 else 2 if kind == "lossy" else 1):
                line.sendto(data, who)

        def ask(data, good):
            for _ in range(30):
                say(data)
                try:
                    while not good(answer := line.recvfrom(2000)[0]):
                        pass
                    return answer
                except TimeoutError:
                    pass
            raise OSError

        each = 512 if kind == "old" else 1024
        options = b"\0\6blksize\x001024\0tsize\0%d\0" % len(files.get(last, b""))
        try:
            if puts:
                all_, block, answer = b"", 1, b"\0\4\0\0" if kind == "old" else options
                while True:
                    data = ask(answer, lambda p: p[:4] == b"\0\3" + block.to_bytes(2, "big"))[4:]
                    all_ += data
                    answer = b"\0\4" + block.to_bytes(2, "big")
                    block = block + 1 & 0xFFFF
                    if len(data) < each:
                        break
                files[last] = all_
                say(answer)
                say(answer)
            elif last not in files:
                line.sendto(b"\0\5\0\1not \x1b[31mhere\0", who)
            else:
                if kind != "old":
                    ask(options, lambda p: p == b"\0\4\0\0")
                data = files[last]
                for i in range(len(data) // each + 1):
                    number = (i + 1 & 0xFFFF).to_bytes(2, "big")
                    ask(b"\0\3" + number + data[i * each:(i + 1) * each], lambda p: p == b"\0\4" + number)
        except OSError:
            pass

    def all_():
        while True:
            packet, who = listener.recvfrom(2000)
            threading.Thread(target=one, args=(packet, who), daemon=True).start()

    threading.Thread(target=all_, daemon=True).start()
    return listener.getsockname()[1]


SERVERS = {"finger": lambda: finger, "whois": Whois, "irc": Irc, "ftp": Ftp, "gopher": Gopher, "gemini": Gemini, "nntp": Nntp}


def start(ports=None, **own):
    """Starts all of them; their ports. `own`: these instead of fresh ones, for whoever wants to know what they heard."""
    ports = ports or {}
    return {name: serve(own.get(name) or make(), ports.get(name, 0)) for name, make in SERVERS.items()} | {"tftp": tftp(ports.get("tftp", 0))}


if __name__ == "__main__":
    wanted = dict(word.split("=") for word in sys.argv[1:])
    print(json.dumps(start({name: int(port) for name, port in wanted.items()})), flush=True)
    sys.stdin.read()
