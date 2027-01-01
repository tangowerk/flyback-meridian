# Flyback Meridian

**An operating system for the tube.**\
One user, one app, every cycle.

![The start screen: a picture tube with its three rays and the name FLYBACK MERIDIAN before a blue moon, a grid that runs to the horizon and bars that move with the music](docs/pictures/start.png)

**Flyback Meridian**, short Flyback, is an operating system of its own for a Raspberry Pi 4 and a tube. Its name is the moment in which the tube's ray runs back to begin the next picture. There is no Linux beneath it: one kernel, written in Rust, has the drivers, the network, the files and the shell. The emulators are files beside it, each shut in its own memory.
Up to version 0.2.0 it was called Beam, or luneo-beam.
It plays the games of a C64, an Amiga 500, a NES, a Super Nintendo, a Neo Geo, a Vectrex, a Macintosh and a DOS PC, has a shell with a menu bar, music, radio and pictures, and an AI on your PC can see and control it.

It is for people who still have a CRT TV set, or like a small computer that does one thing at a time: only what is in front runs, and it gets the whole machine. A display with HDMI works as well.

![A ship with its legs out comes down over a field at the sea, in front of a low sun](docs/pictures/film.png)

*Meridian comes home*, the film that comes with Flyback. The graphics chip draws every picture of it while you see it.

| The shell, with its menu bar | Ringlet, a game made for the tube |
|---|---|
| ![The shell: a folder with games, a pipe, a slider for the volume, and the menu Apps open above it](docs/pictures/shell.png) | ![Ringlet: a line of light closes a ring around glowing motes](docs/pictures/ringlet.png) |

| The list of games, with made-up names | Clock and weather, with a made-up forecast |
|---|---|
| ![A list of ten games for C64, NES and Amiga](docs/pictures/games.png) | ![The time, the weather now, and the next hours](docs/pictures/weather.png) |

## What you need

- A Raspberry Pi 4 Model B with 2 GB or more, and an SD card. Other models don't work.
- For a CRT: a [Pi2SCART](https://arcadeforge.net) HAT and a TV set that takes RGB over SCART. Else a display with HDMI.
- A USB keyboard: German, US, British, French, Italian or Spanish. For games and menus a [controller](docs/controller.md) or a wireless remote will do.
- Ethernet for all that has to do with the network, or [Wi-Fi](docs/network.md#without-a-cable), which is new and wants three files of the chip's maker.
- For the C64, the Amiga, the Macintosh, the Neo Geo and the Vectrex their system ROMs, for the Macintosh a system, too, and for the PC a DOS. They are not included, and neither are games, except some free ones for the Vectrex. A NES and a Super Nintendo need nothing.

## Install

1. Get `flyback.img.zip` from the [releases](https://github.com/tangowerk/flyback-meridian/releases), unpack it, and write `flyback.img` to the SD card with the Raspberry Pi Imager ("Use custom") or `dd`.
   This deletes everything on the card.
2. Put the card in, connect the network, switch on. With a SCART adapter the picture is on the TV set, without one on the HDMI port next to USB-C. If it stays dark: [One output](docs/screen.md#one-output).
3. The first start gives the files the whole card and restarts once by itself. Then the start screen stays until you press a key.

[Install, in more words](docs/install.md) has the rest: a TV set that only takes 60 Hz, a name of its own, the processor's clock.

## The first ten minutes

After the start screen Flyback tells what it found in the device, and then there is a line to type into. F2 opens the menu bar, Guide on a controller the same menu at the left edge, and nobody has to type: arrows and OK get everywhere.

```sh
help                # all commands on one page; help cp tells how one is used
run ringlet         # a game. Super+Escape goes to the shell and back, Super+space opens its menu
volume              # a slider: left and right move it, Enter goes back to the line
zone cet            # the clock, with summer time; zone uk, or zone +5:30 for any other zone
ls /games           # a folder for each machine; go up with Tab, and Enter opens one
ssh pair            # lets your PC in: it says what to type there, then choose Let in here
```

From then on the PC brings games:

```sh
scp game.nes ADDRESS:/games/nes/
```

`run game` starts it, and so does *Games* in the menu *Apps*. If something is missing, a ROM for example, Flyback says which file has to be where.
[The shell](docs/shell.md) is a page for the first evening, with scripts to copy.

## What it can do

| More about | In short |
|---|---|
| [Games](docs/games.md) | C64, Amiga 500, NES, Super Nintendo, Neo Geo, Vectrex, a Macintosh with a 68040 and a PC with a 486, from files or out of a .zip. On a CRT each has the signal of its machine, 50.12 Hz for the C64. States, going back, and pictures ahead for a quicker answer |
| [Text adventures](docs/stories.md) | Zork I to III are on the card, and it takes any other story for the Z-machine. In amber or green, if you like |
| [Shell](docs/shell.md) | commands, pipes and scripts as [POSIX](docs/posix.md) has them, an editor and `vi`. What it answers stays alive: open a folder, start a game, move a slider |
| [Menu bar and screen](docs/screen.md) | for a mouse, a keyboard, a controller or a remote. Place and size of the picture, test images, effects over HDMI |
| [Apps](docs/programs.md) | music (XM, MOD, SID), web radio, pictures, clock and weather, Ringlet, and the film from above. [Write one yourself](docs/apps.md) |
| [Storage](docs/storage.md) | USB disks and sticks with FAT and exFAT, shares of a NAS or PC as folders, a start without an SD card |
| [Network](docs/network.md) | SSH and SFTP from a PC and to others, BBS systems with the letters of a C64, an Amiga or a PC, [programs](docs/get.md) from the Internet Archive and other places |
| [Controllers](docs/controller.md) | two players, each button as you like it, autofire; some without a cable |
| [An AI at the keys](docs/mcp.md) | `flyback mcp`, an MCP server for your PC: Claude Code or another client sees the picture, presses keys and uses the shell. Any key at the TV set goes first |
| [Videos](docs/record.md) | `flyback record` records on a PC what is on the screen, pixel by pixel and without a camera |
| [Pictures from a PC](docs/from-a-pc.md) | the TV set shows what a PC sends over the network. The device can do it, a sender for the PC is still to come |
| [Updates](docs/updates.md) | over the network, signed. A new kernel starts on trial; if it doesn't work, the old one comes back |

Every game and app runs in a room of its own, guarded by the processor. One that crashes takes only itself along: the shell says why, and everything else goes on.

## How far it is

**Early: version 0.3.** It runs daily with one Raspberry Pi 4, one Pi2SCART HAT and one TV set; two more Raspberry Pis are only for tests. What to know before you begin:

- Wi-Fi was only tried between two Raspberry Pis, not yet with a router. WPA3 alone doesn't work.
- https works, for `curl`, `wget`, the weather, the radio and other apps, with rustls and ring. [What it doesn't promise](docs/https.md#what-it-doesnt-promise).
- HDMI had far less testing than SCART. Its effects and its sound were measured, but hardly seen and heard on a real display.
- Shares were only tried with Samba and one NAS, not yet with Windows.
- By Bluetooth an Xbox controller and Apple's keyboard, which is paired with a code, were tried. Others should work, too, also those with Low Energy, and mice; no real one was tried yet.
- Of the controllers by cable or with a receiver few were tried with a real one: [the list](docs/controller.md#which-ones-work).
- Neo Geo cartridges with encrypted chips don't run. The Vectrex has no 3D glasses. The PC has no joystick: a controller presses keys there.
- The program for the PC, `flyback`, is for Linux only.
- Anybody in your network can read the device's log, and send a picture while it receives. [Use it at home](docs/network.md#safety).

## Build

It needs Rust with the target `aarch64-unknown-none` and the component `llvm-tools`, and QEMU 9 or later for the tests.

```sh
cargo test              # on the host
scripts/build.sh        # target/kernel8.img
scripts/qemu-test.py    # boots it in QEMU
scripts/sdcard.sh       # target/flyback.img, for an SD card
```

[docs/build.md](docs/build.md) has all scripts, and what is in which crate.

## License

GPL-3.0-only. What is from others, and under which license, is in [docs/third-party.md](docs/third-party.md); all texts are in `/system/licenses` on the card and beside every release, and `about` in the shell says where.
Two things on the card aren't free software and have licenses of their own: the Raspberry Pi's boot firmware (`LICENCE.broadcom`), only for use with a Raspberry Pi, and the program of its Bluetooth chip
(`/system/firmware/LICENSE.cypress`), only for use with chips of that maker.
