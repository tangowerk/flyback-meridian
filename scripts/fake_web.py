#!/usr/bin/env python3
"""A small web for tests: the weather, places, radio stations and a list of programs, all of it made up. `scripts/fake_web.py [PORT]`

Apps are led here whatever they call (the test world's `detour|IP:PORT`, `SERVER` of the example `online`).
"""
import http.server
import io
import json
import pathlib
import random
import sys
import threading
import time
import urllib.parse
import zipfile

# A chord of our own: ffmpeg -f lavfi -i "aevalsrc=0.3*sin(2*PI*441*t)|0.3*sin(2*PI*661.5*t):s=44100:d=6" -b:a 64k -reservoir 0 -write_xing 0 -id3v2_version 0 tone.mp3,
# and of that 150 frames from the middle, where it isn't faded.
TONE = (pathlib.Path(__file__).resolve().parent.parent / "crates/emu/src/radio/tone.mp3").read_bytes()
TONE_KBITS = 64

CODES = [2, 61, 3, 71, 95, 0, 45, 80]


def forecast(now=None, heat=-3.4):
    now = int(now or time.time())
    hour, day = now // 3600 * 3600, now // 86400 * 86400
    hours, days = range(48), range(7)
    return {
        "latitude": 52.52, "longitude": 13.41, "utc_offset_seconds": 3600,
        "current": {"time": now // 900 * 900, "interval": 900, "temperature_2m": heat, "apparent_temperature": heat - 5, "relative_humidity_2m": 81, "is_day": 1, "weather_code": 63,
                    "wind_speed_10m": 18.5, "wind_direction_10m": 257},
        "hourly": {"time": [hour + i * 3600 for i in hours], "temperature_2m": [round(heat + i % 24 / 2, 1) for i in hours], "precipitation_probability": [i * 7 % 101 for i in hours],
                   "weather_code": [CODES[i // 2 % 8] for i in hours], "is_day": [int(7 < (hour // 3600 + 1 + i) % 24 < 17) for i in hours]},
        "daily": {"time": [day - 3600 + i * 86400 for i in days], "weather_code": [CODES[i] for i in days], "temperature_2m_max": [2 + i * 1.7 for i in days], "temperature_2m_min": [-6 + i * 1.1 for i in days],
                  "precipitation_probability_max": [i * 13 for i in days], "sunrise": [day + i * 86400 + 26200 for i in days], "sunset": [day + i * 86400 + 54000 for i in days]},
    }


# Name, genres, state, country and clicks; the name is also the path.
STATIONS = [("good", "jazz,smooth jazz", "Berlin", "DE", 50), ("old", "1980s,rock", "Hamburg", "DE", 90), ("stall", "jazz", "Bayern", "DE", 70), ("cut", "rock", "Berlin", "DE", 60), ("rubbish", "noise", "", "US", 5), ("aac", "jazz", "", "FR", 4),
            ("none", "", "", "DE", 3)]
COUNTRIES = {"DE": "Germany", "US": "The United States Of America", "FR": "France"}


def stations(query):
    """As radio-browser.info does it: all that is asked has to fit, genres and countries by their exact letters."""
    def fits(s):
        name, tags, state, code, _ = s
        return (query.get("name", "").lower() in f"test {name}" and query.get("tag", "") in tags and all(t in tags for t in query.get("tagList", "").split(","))
                and query.get("state", "").lower() in state.lower() and query.get("countrycode", code).upper() == code and query.get("country", "") in COUNTRIES[code])
    return [{"name": f"Test {n}", "url": "", "url_resolved": f"http://radio.example/{n}", "codec": "MP3", "bitrate": TONE_KBITS, "tags": tags, "state": state, "countrycode": code, "country": COUNTRIES[code], "clickcount": clicks, "hls": 0}
            for n, tags, state, code, clicks in sorted(filter(fits, STATIONS), key=lambda s: -s[4])][:int(query.get("limit", 1000))]


PLACES = [("Berlin", "Berlin", "Germany", 52.52, 13.41), ("Berlin", "New Hampshire", "United States", 44.47, -71.19), ("Berlin", "Wisconsin", "United States", 43.97, -88.94), ("Berlín", "", "El Salvador", 13.5, -88.53)]


def two_disks():
    """Bytes that no packer makes smaller, so that it takes a while."""
    with zipfile.ZipFile(data := io.BytesIO(), "w", zipfile.ZIP_DEFLATED) as pack:
        for n in (1, 2):
            pack.writestr(zipfile.ZipInfo(f"Two/disk {n}.d64"), random.Random(n).randbytes(174_848))
        pack.writestr(zipfile.ZipInfo("Two/read?me.txt"), "Two disks.\n")
    return data.getvalue()


# For `get`, as a source of one's own: a line for each program, and the files.
PROGRAMS = {"two.zip": two_disks(), "small.prg": b"\x01\x08\0\0"}
LIST = "# made up\nTwo disks | programs/two.zip | Kim Example | 1990 | 350000 | CC0\nSmall | programs/small.prg | Pat | 1991 | 4 | https://creativecommons.org/licenses/by/4.0/\nMissing | programs/none.prg\n"


class Web(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    # All that was asked, and what is to be answered: "good", "rubbish", "error", "silent".
    asked = []
    mood = "good"

    # Seconds that a station sends at once at first, and what is sent instead of silence.
    burst = 4
    # Lines to stations that are open.
    lines = 0

    def station(self, name):
        """The tone again and again, as fast as it is heard, with a title between it. `stall`: nothing for some seconds, once; `cut`: it hangs up after some."""
        icy = self.headers.get("Icy-MetaData") == "1"
        self.wfile.write(b"ICY 200 OK\r\n" if name == "old" else b"HTTP/1.0 200 OK\r\n")
        self.wfile.write(b"Content-Type: " + {"aac": b"audio/aacp", "page": b"text/html"}.get(name, b"audio/mpeg") + b"\r\nicy-name: Test " + name.encode() + b"\r\n" + (b"icy-metaint: 8000\r\n" if icy else b"") + b"\r\n")
        self.close_connection = True
        start, sent, until_title, titles, stalled = time.monotonic(), 0, 8000, 0, 0
        type(self).lines += 1
        try:
            while True:
                second = sent / (TONE_KBITS * 125)
                if name == "stall" and second > 12 and not stalled:
                    stalled = 9
                    time.sleep(stalled)
                if name == "cut" and second > 12:
                    return
                time.sleep(max(0, start + stalled + second - type(self).burst - time.monotonic()))
                piece = bytes(random.randrange(256) for _ in range(500)) if name == "rubbish" else TONE[sent % len(TONE):][:min(500, until_title)]
                self.wfile.write(piece)
                sent += len(piece)
                until_title -= len(piece)
                if icy and not until_title:
                    text = f"StreamTitle='Tester - Tone {titles // 8}';".encode() if titles % 8 == 0 else b""
                    text += bytes(-len(text) % 16)
                    self.wfile.write(bytes([len(text) // 16]) + text)
                    until_title, titles = 8000, titles + 1
        except OSError:
            pass
        finally:
            type(self).lines -= 1

    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        query = {k: v[0] for k, v in urllib.parse.parse_qs(url.query).items()}
        type(self).asked.append((self.headers["Host"], self.path))
        if type(self).mood == "silent":
            time.sleep(60)
        elif type(self).mood == "error":
            self.send_error(503)
        elif type(self).mood == "rubbish":
            self.wfile.write(b"\x00\xff" * 5000)
            self.close_connection = True
        elif url.path == "/v1/forecast":
            self.say(forecast())
        elif url.path == "/v1/search":
            found = [p for p in PLACES if p[0].lower().startswith(query["name"].lower())]
            self.say({"results": [dict(zip(("name", "admin1", "country", "latitude", "longitude"), p)) for p in found]} if found else {})
        elif url.path == "/json/stations/search":
            self.say(stations(query))
        elif url.path in ("/list.m3u", "/list.pls"):
            text = "#EXTM3U\n#EXTINF:-1,Good\nhttp://radio.example/good\n" if url.path.endswith("m3u") else "[playlist]\nFile1=http://radio.example/good\n"
            self.send_response(200)
            self.send_header("Content-Type", "audio/x-mpegurl" if url.path.endswith("m3u") else "audio/x-scpls")
            self.send_header("Content-Length", str(len(text)))
            self.end_headers()
            self.wfile.write(text.encode())
        elif url.path == "/programs.txt" or url.path.removeprefix("/programs/") in PROGRAMS:
            data = LIST.encode() if url.path.endswith(".txt") else PROGRAMS[url.path.removeprefix("/programs/")]
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        elif url.path == "/moved":
            self.send_response(302)
            self.send_header("Location", "/good")
            self.send_header("Content-Length", "0")
            self.end_headers()
        elif url.path.strip("/") in ("good", "old", "stall", "cut", "rubbish", "aac", "page"):
            self.station(url.path.strip("/"))
        else:
            self.send_error(404)

    def say(self, answer):
        """In chunks, as the real ones do it."""
        data = json.dumps(answer, ensure_ascii=False).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()
        for i in range(0, len(data), 1000):
            self.wfile.write(b"%x\r\n%s\r\n" % (len(data[i:i + 1000]), data[i:i + 1000]))
        self.wfile.write(b"0\r\n\r\n")

    def log_message(self, *_):
        pass


def start(port=0):
    """The server, which runs beside; its port is `server_port`, what it was asked in `web`."""
    # Each has its own list of what was asked: tests run side by side.
    web = type("Web", (Web,), {"asked": [], "lines": 0})
    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), web)
    server.web = web
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


if __name__ == "__main__":
    server = start(int(sys.argv[1]) if len(sys.argv) > 1 else 8099)
    print(f"on port {server.server_port}", flush=True)
    while True:
        time.sleep(1)
        while server.web.asked:
            print(*server.web.asked.pop(0), flush=True)
