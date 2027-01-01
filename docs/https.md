# https

What Flyback's https can do, who does it, and what it doesn't promise.

## Who does what

- The kernel opens the line, looks up names, and carries bytes. It knows no certificate and no cipher (`crates/net/src/secure.rs`, `crates/kernel/src/https.rs`).
- A helper does TLS: `/apps/https.app`, about 0.7 MB (`crates/https`, `crates/tls`). It is no app and nobody starts it. The first line with https loads it, and it stays in memory until the next start.
- The helper is locked in like a game: it sees its own 16 MB and nothing else, no card, no network, no screen. It gets a question as bytes and gives an answer as bytes (`crates/secure`), and the
  kernel believes neither lengths nor numbers in it. If it crashes, or thinks for too long, the open https lines end with a message, and the next one loads it anew.
- It runs on the Pi's fourth processor, which some games use as well. Whoever comes first has it: a picture that finds it taken is made by the others, and a question to the helper that waits for more than
  30 ms gets it before the next picture.

The file comes with the card image, with updates and with `scripts/apps.sh`. Without it all else works, and whoever wants https reads `https.app is missing: update Flyback again, or copy it into /apps`.

## What is checked

- TLS 1.2 and 1.3, nothing older. ChaCha20 or AES-GCM, key exchange with X25519, P-256 or P-384, in this order: what the Pi's processor does quickest comes first, and the server chooses.
- The certificate: signed by one of the roots that Mozilla trusts, through a chain that is allowed to do this (dates, purpose, depth, limits for names), for the name that was called. No SHA-1, no RSA under
  2048 bits, no name that is only in the old field. There is no switch that turns this off.
- Gemini is the one exception (`What::Trust`, only the shell's [`gemini`](classics.md#gemini) asks for it): its servers make their certificates themselves, so any is taken if the server has the key for it, and the shell compares its
  fingerprint with the one of the last time before anything is sent.
- The clock. Without the time no certificate can be judged, so there is no https before Flyback knows it: `no https: nobody has told Flyback the time yet`. The time comes from the router.

## What it doesn't promise

- **Nobody has audited Flyback's part.** [rustls](https://github.com/rustls/rustls) does TLS itself and judges certificates, [ring](https://github.com/briansmith/ring) calculates; both are released
  and widely used. What carries the bytes between them and the network is ours, and so are two changes of how ring is built ([vendor/ring](../vendor/ring/README.md)), none of what it calculates.
- **Nothing here is made for computers of the future** (post-quantum key exchange): ring has none. Whoever records a line today may read it when such a computer exists.
- **Withdrawn certificates aren't noticed.** Flyback asks nobody whether one was revoked. It is believed until it expires.
- **The time isn't proven.** The router's answer isn't signed (SNTP). Whoever controls your network can turn the clock back, and then an expired certificate holds again.
- **Random numbers come from the Pi's chip and nowhere else.** Each question to the helper brings 32 fresh bytes. If the chip gives none there is no https: `no https: the chip gives no random numbers`.
- **The roots are as old as your Flyback.** They are built into the helper. A root that is new or has lost its trust gets here with an update.
- **Weather and the search for stations go on without https** if Flyback itself can't do it: no time yet, or no helper. Whoever listens then reads the place, or the words of the search. A bad certificate is
  never a reason for that. Stations with `https://` never go on without.

## Limits

| | |
|---|---|
| Lines with https at a time | 12 for all of Flyback, 6 for an app |
| Until a line is open | 25 s |
| Calls of an app | 60 in a minute, ports 80 to 90, 443 and from 1024 on, never to devices at home |

Each line has one connection. A second one to the same server is quicker, as the helper remembers the session (16 servers, until the next start); it isn't used by several questions at a time, and there is no HTTP/2.

## Beside a game

Measured on 2026-12-30 on a Raspberry Pi 4 with 2 GB at 1500 MHz with `scripts/apps.sh https-test` and `scripts/bench.py ADDRESS --build --https c64:own:1 amiga:own:2 pc:own`: games of our own that need the most time, the
C64 with one picture ahead and the Amiga with two. In none of these was a picture late or had the sound a gap.

| Beside it | C64, a picture | Amiga | PC | longest turn of core 0 |
|---|---|---|---|---|
| nothing | 12.7 ms | 10.7 ms | 5.9 ms | 0.3 ms |
| a page of 100 MB with http, 4.3 MB/s | 12.7 | 10.7 | 5.9 | 1.0 |
| the same with https, 4.3 MB/s | 12.8 | 10.8 | 6.0 | 0.5 |
| four of them, 17 MB/s together | 13.1 | 11.3 | 6.1 | 1.0 |
| 100 greetings in a second, each with a new server, four at a time | 12.8 | 11.0 | not measured | 0.3 |

That was with the cryptography of Flyback 0.1.0. With ring, on 2026-12-31 on a Raspberry Pi 4 with 8 GB and nothing beside it: 50 greetings one after the other, each with a page and the end of the line, take
14 to 15 ms each, with a server that is known 13 to 14. The helper itself works for 1.8 ms of that, or 0.9, against 4.7 and 1.2 before. A page of 10 MB takes 0.36 s instead of 0.50. The longest
question to the helper that we have seen is 13 ms: public servers whose certificates are signed with P-384.

## For apps

`Wish::Secure { host, port }` is `Wish::Call` with TLS, and everything after it is the same: `Say`, `Take`, `HangUp`. A person is asked once whether the app may use the network, for both. A failure is a
sentence for people; it begins with `no https: ` if it is Flyback that can't. `Wish::Noise` gives 32 random bytes from the chip's generator. An app from a file says in its head that it wants these
(`SECURE`, `NOISE` in `crates/app`), so that an older Flyback says that it is too old. Apps from before go on working.

## Changing a version

rustls, ring and the roots are pinned to the last digit in `crates/tls/Cargo.toml`. To raise one:

1. Read its release notes. For ring: `vendor/ring/README.md`, the same version in `vendor/ring`, `crates/tls` and `crates/https`.
2. `cargo update` in the root and in `crates/https`, both lock files belong into the commit.
3. `cargo test -p flyback-tls`: made-up chains with one fault each, damaged and cut-off records, a server that is OpenSSL, and what ring calculates against what OpenSSL does. `scripts/arm-test.sh`
   runs the same with the code that the Pi takes.
4. `cargo run -p flyback-tls --example look -- badssl.com expired.badssl.com wrong.host.badssl.com ...`: real servers, from the PC.
5. `scripts/qemu-test.py https`: the helper in its cage, also one that crashes.

What is offered, and in which order, is said in `provider.rs`. Raise the roots before every release.
