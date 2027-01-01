# Flyback Meridian

**An operating system for your tube.**\
One user, one app, every cycle.

![The start screen: a picture tube with its three rays and the name FLYBACK MERIDIAN before a blue moon, a grid that runs to the horizon and bars that move with the music](docs/pictures/start.png)

Flyback Meridian, short Flyback, is an operating system for the Raspberry Pi 4 and CRT displays. It is written in Rust and runs on the bare metal, without Linux. It emulates consoles and home computers, and has a shell, a menu, apps and a network of its own.

Version 0.3, in early development. Up to 0.2.0 it was called Beam, or luneo-beam.

## Features

- **Bare metal.** Kernel, drivers, emulators and apps are written from scratch, for speed and efficiency.
- **Eleven machines**, with emulators of our own: C64, Amiga 500, NES, Super Nintendo¹, Mega Drive¹, Atari 2600¹, ZX Spectrum¹, Neo Geo, Vectrex, Macintosh Quadra and a 486 PC. [Table of all machines](https://tangowerk.github.io/flyback-meridian/), also those that may follow. [Adding games](https://tangowerk.github.io/flyback-meridian/manual/adding-games.html)
- **The original signal, PAL and NTSC.** Over SCART, each game runs at the native speed of its machine, and the tube follows: same lines, same refresh rate, in sync picture by picture. 50.12 Hz for a PAL C64, 60.10 Hz for an American NES. Nothing is converted, so nothing judders.
- **Cycle accuracy** for the C64, Amiga, NES, Vectrex, Atari 2600¹ and ZX Spectrum¹. [How exact each machine is](https://tangowerk.github.io/flyback-meridian/manual/how-exact-it-is.html)
- **States and rewind.** Games save themselves every minute and continue where you stopped. Most can be rewound. [States and rewind](https://tangowerk.github.io/flyback-meridian/manual/states-and-rewind.html)
- **A shell** with pipes, scripts and an editor, close to [POSIX](https://tangowerk.github.io/flyback-meridian/manual/posix.html). Everything is also in a menu, for a mouse, a controller or a remote. [The shell](https://tangowerk.github.io/flyback-meridian/manual/the-shell.html)
- **Network:** SSH and SFTP, shares of a NAS (SMB/CIFS), Wi-Fi¹, BBSes by modem, and [programs from the Internet Archive](https://tangowerk.github.io/flyback-meridian/manual/finding-programs.html). [Copying files from a PC](https://tangowerk.github.io/flyback-meridian/manual/copying-files-from-a-pc.html)
- **Apps** for music, web radio, pictures and weather, each in protected memory of its own. [Write one](https://tangowerk.github.io/flyback-meridian/manual/your-first-app.html)
- **A web browser**¹, [flash](https://github.com/tangowerk/luneo-flash), small and fast, with an engine of its own and JavaScript. It is young, and not for banking or passwords. [Web pages](https://tangowerk.github.io/flyback-meridian/manual/web-pages.html)
- **AI access.** An MCP server lets an AI on your PC see the screen and use the device. [AI access](https://tangowerk.github.io/flyback-meridian/manual/ai-access.html)
- **Stan**¹, an old TV repairman. `ask` him when you don't know how something is done: he finds his words with a language model of yours at home. [Asking Stan](https://tangowerk.github.io/flyback-meridian/manual/asking-stan.html)
- **Safe updates.** They are signed, and the old version comes back if a new one doesn't start. [Updates](https://tangowerk.github.io/flyback-meridian/manual/updates.html)

¹ From the next release on.

| Shell and menu | Ringlet, a game that comes with it |
|---|---|
| ![The shell: a folder with games, a pipe, a slider for the volume, and the menu Apps open above it](docs/pictures/shell.png) | ![Ringlet: a line of light closes a ring around glowing motes](docs/pictures/ringlet.png) |

## Requirements

- Raspberry Pi 4 Model B with 2 GB or more, and an SD card. Other models don't work.
- A CRT TV set with RGB over SCART and a [Pi2SCART](https://arcadeforge.net) HAT, or a display with HDMI. Composite video for a CRT is planned.
- A USB keyboard or a [controller](https://tangowerk.github.io/flyback-meridian/manual/controllers.html).
- Games, and for most machines their system ROMs; the PC needs a DOS. They are not included. [What goes where](https://tangowerk.github.io/flyback-meridian/manual/adding-games.html)

## Install

1. Download `flyback.img.zip` from the [releases](https://github.com/tangowerk/flyback-meridian/releases) and unpack it.
2. Write `flyback.img` to the SD card with the Raspberry Pi Imager ("Use custom") or `dd`. This deletes everything on the card.
3. Start the Raspberry Pi with the card. The first start restarts once by itself.

F2 or Guide opens the menu, `help` lists the commands. To copy games from a PC, type `ssh pair` and follow what it says, then:

```sh
scp game.nes ADDRESS:/games/nes/
```

More: [the manual](https://tangowerk.github.io/flyback-meridian/manual/welcome.html), step by step and with pictures. The [reference](docs) has every detail.

## Known limits

- HDMI, Wi-Fi and Bluetooth have had far less testing than SCART and Ethernet.
- The companion program for the PC, `flyback`, is for Linux only. Windows and macOS are planned.
- It is made for a home network: anybody in it can read the device's log. [Security](https://tangowerk.github.io/flyback-meridian/manual/security.html)

[All known limits](https://tangowerk.github.io/flyback-meridian/manual/known-limits.html)

## Build

It needs Rust with the target `aarch64-unknown-none` and the component `llvm-tools`, and QEMU 9 or later for the tests.

```sh
cargo test              # on the host
scripts/build.sh        # target/kernel8.img
scripts/qemu-test.py    # boots it in QEMU
scripts/sdcard.sh       # target/flyback.img, for an SD card
```

[More about building](https://tangowerk.github.io/flyback-meridian/manual/building-flyback.html)

## License

GPL-3.0-only. Parts of others and their licenses are in [this list](https://tangowerk.github.io/flyback-meridian/manual/licences.html). The boot firmware and the firmware of the radio chip (Bluetooth and Wi-Fi¹) on the card aren't free software: they may only be used with a Raspberry Pi and with chips of that maker.
