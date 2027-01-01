# Flyback Meridian

**An operating system for the tube.**\
One user, one app, every cycle.

![The start screen: a picture tube with its three rays and the name FLYBACK MERIDIAN before a blue moon, a grid that runs to the horizon and bars that move with the music](docs/pictures/start.png)

Flyback Meridian, short Flyback, is an operating system for the Raspberry Pi 4 and CRT displays. It is written in Rust and runs without Linux. It emulates consoles and home computers, and has a shell, a menu, apps and a network of its own.

Version 0.3, in early development. Up to 0.2.0 it was called Beam, or luneo-beam.

## Features

- **Eight machines**, with emulators of our own: C64, Amiga 500, NES, Super Nintendo¹, Neo Geo, Vectrex, Macintosh Quadra and a 486 PC. [Table of all machines](https://tangowerk.github.io/flyback-meridian/), also those that may follow. [Games](docs/games.md)
- **The original signal.** Over SCART, games have the lines and the refresh rate of their machine, for example 50.12 Hz for the C64.
- **Cycle accuracy** for the C64, Amiga, NES and Vectrex. [How exact each machine is](docs/games.md)
- **States and rewind.** Games save themselves every minute and continue where you stopped. Most can be rewound.
- **A shell** with pipes, scripts and an editor, close to [POSIX](docs/posix.md). Everything is also in a menu, for a mouse, a controller or a remote. [Shell](docs/shell.md)
- **Network:** SSH and SFTP, shares of a NAS, Wi-Fi¹, BBSes by modem, and [programs from the Internet Archive](docs/get.md). [Network](docs/network.md)
- **Apps** for music, web radio, pictures and weather, each in protected memory of its own. [Write one](docs/apps.md)
- **AI access.** An MCP server lets an AI on your PC see the screen and use the device. [MCP](docs/mcp.md) The other way round, `ask`¹ talks with a language model of yours at home. [Stan](docs/stan.md)
- **Safe updates.** They are signed, and the old version comes back if a new one doesn't start. [Updates](docs/updates.md)

¹ From the next release on.

| Shell and menu | Ringlet, a game that comes with it |
|---|---|
| ![The shell: a folder with games, a pipe, a slider for the volume, and the menu Apps open above it](docs/pictures/shell.png) | ![Ringlet: a line of light closes a ring around glowing motes](docs/pictures/ringlet.png) |

## Requirements

- Raspberry Pi 4 Model B with 2 GB or more, and an SD card. Other models don't work.
- A CRT TV set with RGB over SCART and a [Pi2SCART](https://arcadeforge.net) HAT, or a display with HDMI.
- A USB keyboard or a [controller](docs/controller.md).
- System ROMs for the C64, Amiga, Neo Geo, Vectrex and Macintosh, and a DOS for the PC. They are not included. Commercial games aren't either.

## Install

1. Download `flyback.img.zip` from the [releases](https://github.com/tangowerk/flyback-meridian/releases) and unpack it.
2. Write `flyback.img` to the SD card with the Raspberry Pi Imager ("Use custom") or `dd`. This deletes everything on the card.
3. Start the Raspberry Pi with the card. The first start restarts once by itself.

F2 or Guide opens the menu, `help` lists the commands. To copy games from a PC, type `ssh pair` and follow what it says, then:

```sh
scp game.nes ADDRESS:/games/nes/
```

More: [the manual](https://tangowerk.github.io/flyback-meridian/manual/welcome.html), step by step and with pictures. In every detail: [installation](docs/install.md), [screen](docs/screen.md), [storage](docs/storage.md).

## Known limits

- HDMI, Wi-Fi and Bluetooth have had far less testing than SCART and Ethernet.
- The program for the PC, `flyback`, is for Linux only.
- It is made for a home network: anybody in it can read the device's log. [Safety](docs/network.md#safety)

[All known limits](docs/limits.md)

## Build

It needs Rust with the target `aarch64-unknown-none` and the component `llvm-tools`, and QEMU 9 or later for the tests.

```sh
cargo test              # on the host
scripts/build.sh        # target/kernel8.img
scripts/qemu-test.py    # boots it in QEMU
scripts/sdcard.sh       # target/flyback.img, for an SD card
```

[More about building](docs/build.md)

## License

GPL-3.0-only. Parts of others and their licenses are in [docs/third-party.md](docs/third-party.md). The boot firmware and the firmware of the Bluetooth chip on the card aren't free software: they may only be used with a Raspberry Pi and with chips of that maker.
