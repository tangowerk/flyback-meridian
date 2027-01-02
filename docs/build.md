# Build

Needs Rust with the target `aarch64-unknown-none` and the component `llvm-tools`; for the helper for https clang, or gcc for ARM (`aarch64-linux-gnu-gcc`), without any library: `scripts/c-compiler.sh` takes the first that is there; for the card image curl, mtools, dosfstools and sfdisk; for the tests QEMU 9
or later and dtc. `scripts/build.sh` works with a profile of how the emulators run ([crates/kernel/profile](../crates/kernel/profile/README.md)): it says how much of
it fits, and a kernel without it is only slower.

```sh
cargo test                  # on the host
scripts/build.sh            # target/kernel8.img
scripts/apps.sh             # target/apps: apps that are files of their own; "shipped": only those that cards and updates bring
scripts/flash.sh            # target/apps/flash.app: the browser, from its own repository at the commit that is named there; sdcard.sh does it, too
scripts/qemu-test.py        # boots it in QEMU: network, pictures, modes, menu, updates (no video signal there)
scripts/smb_test.py         # storage in the network, with a Samba of its own that only this computer can reach
scripts/usb-qemu-test.py    # the USB driver with sticks, disks, controllers and keyboards that QEMU makes up
scripts/ssh_test.py         # the shell over SSH with the real ssh, scp and sftp, without a Pi
scripts/damage-all.py 600 8  # looks 10 minutes on 8 processors for damaged input that does harm (crates/damage); cargo test tries some thousand cases
scripts/arm-test.sh         # translated code and the cryptography of https on a made-up ARM processor (qemu-user)
scripts/emu-qemu-test.py    # the emulators on the Pi's processor in QEMU: the same picture, sound and memory as the originals
scripts/stories.sh          # fetches Zork I to III for the image, and checks their sums
scripts/programs-c.sh       # Rogue and the C compiler of the image, into target/programs, and programs.zip with them and the games for the Vectrex; fetches what it needs, a compiler, too (git, gcc, qemu-user)
scripts/film-data.sh        # fetches the data of the film (37 MB); without it the image has no film
scripts/sdcard.sh           # target/flyback.img; START=480i60 fixes mode and output
scripts/app_test.py         # the way of somebody who writes an app, from the template to a file
scripts/pc-tools.sh DIR     # flyback, the program for the PC, as a static one for any Linux
scripts/ota.sh run ADDRESS  # starts a new kernel on a running receiver until the next restart; install: for good, with the apps
cargo run --release -p flyback-proto --example send -- ADDRESS --mode 240p60-256   # a moving test picture
```

QEMU has no video signal, no graphics chip, and not the way to the Pi's USB sockets: `scripts/usb-qemu-test.py` tries the USB driver by itself, and all else of these needs a real Pi. A new kernel starts there with `scripts/ota.sh run ADDRESS`, signed with [a key of yours](updates.md#your-own-kernels).

## What is where

| | |
|---|---|
| `crates/kernel` | the receiver: ethernet, video, sound, USB, SD card; a workspace of its own |
| `crates/proto` | the [protocol](protocol.md), for the receiver and for senders |
| `crates/menu`, `crates/intro` | menu, test images and start screen, plain computation |
| `crates/saver` | the screen savers, any line of any picture by itself; `cargo run --release -p flyback-saver --example render DIR` writes pictures |
| `crates/home`, `crates/term` | the own system: what its parts know of each other, and its screen, plain computation |
| `crates/post` | the words and columns of what the device tells about itself after the start |
| `crates/systems` | the one list of systems: names, folders, files, ROMs |
| `crates/games` | the list of games, folders and files on the SD card |
| `crates/files` | all files and folders on the card with long names, for reading and changing |
| `crates/floppy` | real [floppy disks](floppy.md) at a Greaseweazle: its commands, flux, sectors and files of disks, and a made-up device to test all of it (`--example greaseweazle`) |
| `crates/storage` | USB sticks: SCSI, partitions, what is still to be written, and a made-up device to test all of it |
| `crates/platter` | disks down to their blocks, for `part`: tables, FAT and exFAT, images of old computers, the check, another size |
| `crates/grow` | gives the files the whole card, with the first start or when somebody wants it |
| `crates/heap` | the kernel's memory: small blocks are found at once, however many there are |
| `crates/modem` | the one modem of all machines: Hayes commands, the numbers of the list of `dial`, and what a call sounds like (`--example wav` writes it) |
| `crates/shell`, `crates/remote` | the shell, and the same one over SSH with `sftp` |
| `crates/commands` | `/apps/commands.app`: the shell's commands that aren't in the kernel, the same code as in `crates/shell`, which speaks with the shell through `errand` there |
| `crates/sftp` | the asking side of it, for `scp` in the shell |
| `crates/net` | connections of the shell to others: TCP, UDP, echoes, SSH |
| `crates/smb` | storage in the network: a client for SMB, and a made-up server that does everything wrong |
| `crates/usb`, `crates/usb-check` | devices and their reports; the USB driver against the devices that QEMU has, without the rest of the kernel |
| `crates/manual` | the pages of `site/manual` as plain text, at build time, for `man` in `crates/commands` |
| `crates/update` | signed updates |
| `crates/bluetooth` | controllers, keyboards and mice without a cable |
| `crates/wifi` | the network without a cable: how the chip starts, looks around and joins |
| `crates/catalog` | what `get` asks the Internet Archive, CSDb and sources of one's own, and what they answer |
| `crates/classic` | the asking side of FTP, Gopher, Gemini, news, IRC and TFTP, and what mails are made of, for the shell |
| `crates/tty`, `crates/web` | a terminal for SSH, Telnet and BBS systems; what the apps need to understand of the web |
| `crates/signal`, `crates/gpu` | a change of the video mode in short steps; the effects over HDMI (`tools/shaders` compiles their programs on a PC, the chip needs no driver but ours) |
| `crates/saves` | states of games: what is in such a file, and where on the card it lies |
| `crates/memory` | copying and comparing memory, fast on the Pi's processor |
| `crates/tool` | `flyback`, the program for the PC: `flyback update`, and `flyback app` for those who [write an app](apps.md) or a [program for the shell](tools.md) |
| `crates/flyback-app`, `examples/hello-app` | what an app links, how several processors share its work, and one to begin with: not under Flyback's GPL |
| `crates/shadow` | shadow plays in real time, for apps: solids of which only the outline is seen, joints, cloth and hair, smooth edges, and a synthesiser; nothing of Flyback itself needs it |
| `fan` | fan works, which aren't Flyback's: an app each with a notice of its own; neither the image nor `programs.zip` has them, and no build or test needs the folder |
| `crates/emu` | the emulators behind one interface; how to add one is in its `lib.rs` |
| `crates/app`, `crates/apps` | an app as one file: what is in it and whether it can be loaded, and the programs themselves (`scripts/apps.sh`); a workspace of its own |
| `crates/tls`, `crates/https`, `crates/secure` | https: TLS as a machine for bytes, the helper that it runs in, and what the kernel and that one say to each other; [what it promises](https.md) |
| `crates/a500` | the Amiga 500: 68000, chips and drives on one bus, clock by clock |
| `crates/zip` | .zip, .gz and .tar, read and written in small steps, and the deflate of PNG |
| `crates/nes` | the NES: processor, picture, sound and cartridges, cycle by cycle; `scripts/fetch-nes-tests.sh` gets the public test programs |
| `crates/pc`, `crates/pc486`, `crates/opl3` | the PC: its board, its processor, and the FM sound of its sound card |
| `crates/keep` | a machine as bytes and back, for its states: every struct names its fields once |
| `crates/m68040` | the processor of a late 68k Macintosh: a 68040 with its MMU and FPU, as an interpreter, and a translator to ARM code for what runs often; `scripts/m68040-qemu.py` compares it with QEMU, `scripts/arm-test.sh` one with the other |
| `crates/quadra` | a Macintosh Quadra 800 around that processor: VIAs, ADB, SCSI with hard disks and CDs, sound, picture, clock. Apple's ROM isn't here: with one, `--example try` starts System 7.5 and Mac OS 8.1 from their CDs |
| `crates/jit` | what translators of processors have in common |
| `crates/neogeo` | the board of the Neo Geo: which chip of a cartridge is what, picture, clock, memory card |
| `crates/z80`, `crates/ym2610` | its sound: a Z80 that passes the public test vectors (`scripts/fetch-z80-tests.sh`) and is the ZX Spectrum's as well, and the YM2610 with FM, squares, noise and samples |
| `crates/snes` | the Super Nintendo: 65C816, SPC700 and S-DSP cycle by cycle, the picture up to the beam's dot whenever a register changes. `--example singles` compares both processors with the SingleStepTests, `--example shots` writes pictures |
| `crates/megadrive` | the Mega Drive: both processors with their buses, what the chips take from them, cartridges with banks, batteries and EEPROMs, controllers with three and six buttons. `--example survey` runs a folder of games and says what became of each, `--example shots` writes pictures and the sound |
| `crates/vdp`, `crates/ym2612`, `crates/sn76489` | its chips, each alone: the picture with the time of each access to its memory, the FM sound (the operators are those of `crates/ym2610`), and the small one with three tones and noise |
| `crates/a2600` | the Atari 2600: 6507, TIA and RIOT colour clock by colour clock, the cartridges, and what a TV set makes of the lines; its own small programs are in `programs`. `--example singles` compares the processor with the SingleStepTests, `--example survey` runs a folder of games and says what became of each |
| `crates/spectrum` | the ZX Spectrum: its ULA with the clocks that it takes from the processor, tapes, snapshots; `programs` has a ROM and programs of our own for the tests, built by `make.sh` with sdcc's assembler. `--example survey` runs a folder of games and says what became of each |
| `crates/ay` | the sound chip AY-3-8912 of the Vectrex and the ZX Spectrum |
| `crates/vectrex` | the Vectrex: its 6809 and 6522, the beam with its integrators, and how its light becomes a picture; `tools/vectrex/compare.py` runs random programs in it and in MAME |
| `crates/story` | the Z-machine for text adventures, with its screen and its states; `scripts/stories.sh tests` fetches two more test programs than those it has |
| `crates/scene` | the film's scenes: what the graphics chip needs to draw them; `tools/scene` makes its data, `scripts/showcase.sh` the package |
| `crates/tune`, `crates/pictures`, `crates/ringlet` | songs and pictures for the apps, and the game; the apps themselves are in `crates/emu` beside the emulators |
| `crates/control`, `crates/mcp` | control from afar: the protocol, and `flyback mcp` for the PC |
| `crates/record`, `crates/video` | recordings: the stream with pictures and sound, and `flyback record` for the PC |
| `crates/badline-core` | the C64 of [badline](https://github.com/tangowerk/badline) without the standard library, made by `scripts/sync-badline.sh` |
| `site` | the [page of all machines](https://tangowerk.github.io/flyback-meridian/): `site/make.py DIR` builds it from `machines.toml`, `.github/workflows/site.yml` publishes it |
| `crates/emu-check` | what every system has to do, and scenarios that must give the same as with the original badline (`scripts/badline-hashes.sh`) |
