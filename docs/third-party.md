# Work of others in flyback

Flyback itself is GPL-3.0-only, see `LICENSE`. Only `crates/flyback-app`, which apps of others link, is MIT OR Apache-2.0, and what is there for copying is MIT-0: the folders in `examples` and the small curses in `crates/tool/kit`. In it, and in what is built from it, are:

| What | Where | Author | License |
|---|---|---|---|
| C64, 1541, SID | `crates/badline-core`, `crates/emu-check/c64/heavy.*` | [badline](https://github.com/tangowerk/badline) | MIT OR Apache-2.0 |
| BIOS of the PC and of its graphics card | `crates/pc/bios`, made by `scripts/pc-bios.sh` with our `seabios.patch` | [SeaBIOS](https://www.seabios.org), Kevin O'Connor and others | LGPL-3.0-only |
| Letters of 8x8 pixels | `crates/intro/src/font8x8.bin`, part of `crates/term`, `crates/ringlet` and `crates/shadow`; also in `crates/flyback-app/src/letters.bin` | [font8x8](https://github.com/dhepper/font8x8), Daniel Hepper | public domain |
| "Digital Rendezvous", the music of the start screen | `crates/intro/src/digital-rendezvous.xm`, unchanged | [Drozerix](https://modarchive.org/index.php?request=view_by_moduleid&query=180821) | public domain, says its author there |
| Sounds of a 1541 | `crates/emu/src/drives` | [VICE](https://vice-emu.sourceforge.io), Kajtar Zsolt | GPL-2.0-or-later |
| Sounds of an Amiga's drive | `crates/emu/src/drives` | [WinUAE](https://www.winuae.net), James Bagg and Toni Wilen; also in [Amiberry](https://github.com/BlitterStudio/amiberry) under the GPL-3.0 | GPL, no version named |
| MP3 decoder of the radio | the crate [nanomp3-core](https://github.com/robbie01/nanomp3), after [minimp3](https://github.com/lieff/minimp3) | Robert B. Langer; lieff | MIT OR Apache-2.0; CC0-1.0 |
| Choir in the film's music | `apps/meridian.app`, whose data isn't in this repository but fetched by `scripts/film-data.sh` | Fluid (R3) General MIDI SoundFont, Frank Wen | MIT, its text is in `licenses.txt` and in `showcase.zip` |
| All other instruments of that music | the same | [VSCO 2 Community Edition](https://github.com/sgossner/VSCO-2-CE) and [VCSL](https://github.com/sgossner/VCSL), Versilian Studios | CC0-1.0 |
| Melody and characters of Bad Apple!!, a fan work | `fan/badapple`, `/apps/badapple.app`; program, arrangement and pictures are our own | ZUN, Team Shanghai Alice | not under the GPL: the [guidelines for fan works of Touhou Project](https://touhou-project.news/guidelines_en/) |
| Grass, earth and rock near by in the film | the same | [ambientCG](https://ambientcg.com): Grass004, Ground037, Ground054, Rock030 | CC0-1.0 |
| Rogue 5.4.4 | `vendor/rogue`, a program for the shell of its own, not in the kernel; on the card image as `/home/bin/rogue` | Michael Toy, Ken Arnold, Glenn Wichman; Nicholas J. Kisseberth | BSD-3-Clause, its text is in `vendor/rogue/LICENSE.TXT` and in the program (`rogue -l`) |
| TinyCC, a C compiler | only the card image: `/home/bin/tcc` and `/home/tools/tcc`, fetched and built by `scripts/tcc/build.sh` with the changes in `scripts/tcc/flyback.patch` | Fabrice Bellard and [others](https://repo.or.cz/tinycc.git) | LGPL-2.1-or-later, its text is in `/home/tools/tcc/licences`; the source, with the changes, is `tinycc-source.tar.gz` beside each release |
| musl 1.2.6, a C library, unchanged | only the card image: in `rogue` and `tcc`, and in `/home/tools/tcc`, from where `tcc` puts it into what it builds | [musl](https://musl.libc.org), Rich Felker and others | MIT, its text is in `licenses.txt` and in `/home/tools/tcc/licences` |
| E-SRG, a game for the Vectrex | the card image and `programs.zip`: `/games/vectrex/Homebrew` | [John Emmer](https://github.com/emmulator/vectrex-e-srg) | GPL-3.0-or-later; its source is `e-srg-source.tar.gz` beside each release and in `vendor/vectrex` |
| Six more games and six demos for the Vectrex | the same | listed one by one in `CREDITS.txt` there, in `licenses.txt` and, with where each licence was read, in `vendor/vectrex/README.md` | Apache-2.0, BSD-3-Clause, MIT, CC BY 4.0 and CC BY-SA 4.0, public domain; their texts are in `Licences` there |
| Zork I, II and III, the text adventures | only the card image: `/games/story`, fetched by `scripts/stories.sh` | Infocom; [Microsoft](https://github.com/historicalsource), which published sources and compiled files | MIT, its text is beside them and in `licenses.txt` |
| Test programs Czech and Praxix | `crates/story/tests`, not in what is built | Amir Karger; Andrew Plotkin and Dannii Willis | Czech's own, see `crates/story/tests/README.md`; public domain |
| flash, the browser | `/apps/flash.app`, built by `scripts/flash.sh` from [its own repository](https://github.com/tangowerk/luneo-flash) at the commit that is named there | the makers of Flyback | GPL-3.0-only |
| The fonts Liberation 2.1.5, without instructions and names of glyphs, therefore renamed: Flash Sans, Flash Serif, Flash Mono | the same | [Liberation](https://github.com/liberationfonts/liberation-fonts), Google, Red Hat | OFL-1.1 |
| The font DejaVu Sans 2.37, changed in the same way: Flash Signs | the same | [DejaVu](https://dejavu-fonts.github.io), Bitstream, Tavmjong Bah | the licence of Bitstream Vera |
| Tables and some code of Brotli, libwebp, libopus, FFmpeg's AAC decoder and fdlibm | the same | Google; Xiph.Org and others; Oded Shimon, Maxim Gavrilov; Sun Microsystems | MIT; BSD-3-Clause; BSD-3-Clause; LGPL-2.1-or-later; fdlibm's own |
| The Public Suffix List; tables from the Unicode Character Database and CLDR | the same | [Mozilla and others](https://publicsuffix.org); Unicode, Inc. | MPL-2.0; Unicode-3.0 |
| Rust's own library | the kernel | The Rust Project Contributors | MIT OR Apache-2.0 |
| The roots that https trusts | `/apps/https.app`, by the crate [webpki-roots](https://github.com/rustls/webpki-roots) | Mozilla's list | CDLA-Permissive-2.0 |
| ring, the cryptography of https, with parts of BoringSSL, fiat-crypto and once_cell | `vendor/ring`, `/apps/https.app` | [ring](https://github.com/briansmith/ring), Brian Smith and others; the authors of BoringSSL, fiat-crypto and once_cell | Apache-2.0 AND ISC |
| Rust crates | the kernel, `/apps/https.app`, `/apps/commands.app` | listed one by one in `licenses.txt` | MIT, ISC, BSD-3-Clause, 0BSD, Apache-2.0 |
| Program for the Bluetooth chip | only the card image: `/system/firmware/BCM4345C0.hcd`, fetched by `scripts/sdcard.sh` | Cypress Semiconductor (Infineon), from Raspberry Pi's [bluez-firmware](https://github.com/RPi-Distro/bluez-firmware) | `LICENSE.cypress` beside it: only for use with chips of Cypress |
| Program for the Wi-Fi chip, with two files beside it | only the card image: `cyfmac43455-sdio-minimal.bin`, `cyfmac43455-sdio.clm_blob` and `brcmfmac43455-sdio.txt` in `/system/firmware`, fetched by `scripts/sdcard.sh` | Cypress Semiconductor (Infineon), from Raspberry Pi's [firmware-nonfree](https://github.com/RPi-Distro/firmware-nonfree) | `LICENSE.cypress` beside them: only for use with chips of Cypress |
| The order of steps and the names of registers for that chip, no code | `crates/wifi` | [embassy](https://github.com/embassy-rs/embassy)'s cyw43 and Linux's brcmfmac | MIT OR Apache-2.0; ISC |
| Boot firmware | only the card image | Raspberry Pi Ltd, Broadcom | `LICENCE.broadcom`: only for use with a Raspberry Pi |
| How far the objects of an Atari 2600 move, a table that somebody measured | `crates/a2600/tests/motion.rs`, only for the test | Brad Mott, Stella mailing list, 1998-04-24 | numbers that were measured; no licence named |
| How the chips of the Mega Drive behave: what people have measured and written down, none of their code | `crates/vdp`, `crates/ym2612`, `crates/megadrive` | [Kabuto's hardware notes](https://plutiedev.com/mirror/kabuto-hardware-notes), [Plutiedev](https://plutiedev.com), [Nemesis and others at SpritesMind](https://gendev.spritesmind.net/forum/) | descriptions, nothing copied |
| How loud each of the 16 steps of an AY-3-8912 is in a Spectrum 128K, a table that somebody measured | `crates/spectrum/src/sound.rs` | [Matthew Westcott, with a correction by Russell Marks](https://groups.google.com/g/comp.sys.sinclair/c/-zCR2kxMryY), comp.sys.sinclair, 2001-12-21 | numbers that were measured; no licence named |

The weather app shows data of [Open-Meteo.com](https://open-meteo.com/) under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), and names it on the screen. The radio finds
stations with [radio-browser.info](https://www.radio-browser.info/), whose data is in the public domain. Nothing of either is in this project.

TinyCC brings a file with GCC's libatomic (`lib/atomic.S`, GPL-3.0-or-later with GCC's exception). It isn't in the compiler on the card: `scripts/tcc/atomic.c` is there instead.
What `tcc` builds has musl in it (MIT) and TinyCC's own small library.

`scripts/licenses.py` collects the whole texts from the crates that the kernel and its two helpers in `/apps` are built from. What flash has in it is there, too, and in `flash.app` itself. The result is `licenses.txt`, on the card (`/system/licenses`) and beside
every release. A new part from elsewhere needs a line here; a crate whose license isn't known to the script, or that brings no text, stops the build
of the image.
