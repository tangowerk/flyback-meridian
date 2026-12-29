# Work of others in luneo-beam

luneo-beam itself is GPL-3.0-only, see `LICENSE`. In it, and in what is built from it, are:

| What | Where | Author | License |
|---|---|---|---|
| C64, 1541, SID | `crates/badline-core`, `crates/emu-check/c64/heavy.*` | [badline](https://github.com/tangowerk/badline) | MIT OR Apache-2.0 |
| BIOS of the PC and of its graphics card | `crates/pc/bios`, made by `scripts/pc-bios.sh` with our `seabios.patch` | [SeaBIOS](https://www.seabios.org), Kevin O'Connor and others | LGPL-3.0-only |
| Letters of 8x8 pixels | `crates/intro/src/font8x8.bin`, part of `crates/term` and `crates/ringlet` | [font8x8](https://github.com/dhepper/font8x8), Daniel Hepper | public domain |
| Sounds of a 1541 | `crates/emu/src/drives` | [VICE](https://vice-emu.sourceforge.io), Kajtar Zsolt | GPL-2.0-or-later |
| Sounds of an Amiga's drive | `crates/emu/src/drives` | [WinUAE](https://www.winuae.net), James Bagg and Toni Wilen; also in [Amiberry](https://github.com/BlitterStudio/amiberry) under the GPL-3.0 | GPL, no version named |
| Rust's own library | the kernel | The Rust Project Contributors | MIT OR Apache-2.0 |
| Rust crates | the kernel | listed one by one in `licenses.txt` | MIT, BSD-3-Clause, 0BSD, Apache-2.0 |
| Boot firmware | only the card image | Raspberry Pi Ltd, Broadcom | `LICENCE.broadcom`: only for use with a Raspberry Pi |

`scripts/licenses.py` collects the whole texts from the crates that the kernel is built from. The result is `licenses.txt`, on the card and beside
every release. A new part from elsewhere needs a line here; a crate whose license isn't known to the script, or that brings no text, stops the build
of the image.
