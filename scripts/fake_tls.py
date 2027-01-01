#!/usr/bin/env python3
"""A server with TLS for tests, whose certificates are those of crates/tls/tests/chains: only the helper of `scripts/apps.sh https-test` believes them. `scripts/fake_tls.py [PORT]`"""
import base64
import contextlib
import pathlib
import socketserver
import ssl
import sys
import tempfile
import threading

CHAINS = pathlib.Path(__file__).resolve().parent.parent / "crates/tls/tests/chains"


def pem(kind, der):
    return f"-----BEGIN {kind}-----\n{base64.encodebytes(der).decode()}-----END {kind}-----\n"


def context(usual="good"):
    """It shows a chain by the name it is asked for: `expired.w.example` gets expired.der, all without a chain of their own get `usual`. good.der is for a.example, *.w.example
    and 10.0.2.2, which is this computer for a Flyback in QEMU."""
    def one(name):
        chain, data = (CHAINS / f"{name}.der").read_bytes(), pem("PRIVATE KEY", (CHAINS / "leaf.key").read_bytes())
        while chain:
            n = int.from_bytes(chain[:2], "big")
            data, chain = data + pem("CERTIFICATE", chain[2:2 + n]), chain[2 + n:]
        c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        with tempfile.NamedTemporaryFile("w", suffix=".pem") as file:
            file.write(data)
            file.flush()
            c.load_cert_chain(file.name)
        return c

    contexts = {name: one(name) for name in ("good", "expired", "stranger")}

    def choose(sock, name, _):
        sock.context = contexts.get((name or "").split(".")[0], contexts[usual])

    contexts[usual].sni_callback = choose
    return contexts[usual]


# It begins anew after 64 KB.
PATTERN = bytes(i * 7 + (i >> 8) & 255 for i in range(1 << 16))


def page(n):
    return (PATTERN * (n // len(PATTERN) + 1))[:n]


def told(n):
    """What `fetch` of the test world says of `/N` (crates/kernel/src/world.rs)."""
    total = 0
    for b in page(n):
        total = (total << 5 | total >> 27) & 0xFFFFFFFF ^ b
    return f"{n} {total:08x}"


def start(host="127.0.0.1", port=0, tls=True):
    """The page `/N` has N bytes. The server runs beside; its port is `server_address[1]`."""
    ours = context() if tls else None

    class Page(socketserver.BaseRequestHandler):
        def handle(self):
            with contextlib.suppress(OSError), ours.wrap_socket(self.request, server_side=True) if ours else self.request as s:
                asked = s.recv(1000).split()
                s.sendall(page(int(asked[1][1:]) if len(asked) > 1 else 0))
                if ours:
                    s.unwrap()

    class Server(socketserver.ThreadingTCPServer):
        allow_reuse_address = daemon_threads = True
        request_queue_size = 50

    server = Server((host, port), Page)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


if __name__ == "__main__":
    server = start("0.0.0.0", int(sys.argv[1]) if len(sys.argv) > 1 else 8443)
    print(f"on port {server.server_address[1]}", flush=True)
    threading.Event().wait()
