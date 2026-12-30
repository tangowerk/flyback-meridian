# luneo-beam

**A high-performance, CRT-native, AI-enabled bare-metal OS with a progressive UX.**\
One user, one app, every cycle.

luneo-beam turns a Raspberry Pi 4 into a screen in the network for a CRT TV set: pictures arrive over gigabit ethernet and leave as
15 kHz RGB over SCART, with exactly the pixels and the refresh rate of the machine they come from. It also drives HDMI displays.

What runs on it is **Beam**, an operating system of its own, written in Rust from the first instruction on: one kernel with its own drivers, network, files, shell
and emulators, and nothing underneath. It plays the games of a C64, an Amiga 500, a NES, a Neo Geo and a DOS PC by itself, without a PC beside it. It is made for one person, one screen and one thing at a time: only what is in front runs.

- **The TV set is the clock.** The receiver reports every vertical sync and the sender draws on it: no tearing, no drift, no frames
  dropped to make up for a rate that doesn't fit.
- **Real modes**: 240p, 288p, 480i and 576i, with 256, 320, 384 or 720 pixels a line, and free timings for everything else (arcade boards). A signal that
  could harm a TV set is refused, and each one is measured before it gets to the pins.
- **Sound** from the Pi's jack, in the display's clock, and with a picture over HDMI from the display as well, if it says that it has speakers.
- **A menu bar on the TV set**, for a mouse, a keyboard, a controller or a wireless remote in the Pi: modes on trial, position, size, shape of the picture, test images and tones.
- **Effects** over HDMI, drawn by the Pi's graphics chip: tube, monitor, scanlines, soft, each with controls. The shaders are
  compiled on a PC (`tools/shaders`), the chip needs no driver but ours.
- **Games on the SD card** in a list on the TV set, disks of one game together. A C64 (the core of [badline](https://github.com/tangowerk/badline)), an Amiga 500, a NES, a Neo Geo and a PC
  with a 486 play them on the Pi itself. On a CRT each has a signal of its own, with 50.12 Hz for the C64 and 49.92 Hz for the Amiga.
- **USB sticks**, several at once: each volume is a folder in `/usb`, for the shell, the games, the apps and `sftp`.
- **Storage in the network**: a share of a NAS, of Samba or of Windows is a folder in `/net`, for reading and writing.
- **Apps of its own**: a music player (XM, MOD, SID), web radio, a picture viewer that chooses the mode of the TV set for each picture, clock and weather, and Ringlet, a game
  made for the tube. Bare metal, too.
- **A game that crashes takes only itself along.** Every game and app runs in a room of its own, guarded by the processor: it can't touch the system, a device or another game.
  The shell says why it ended, and everything else goes on.
- **Updates over the network**, signed. A new kernel starts on trial; if it doesn't work, the old one comes back.

**Status: early (0.1).** It runs daily with one Raspberry Pi 4, one Pi2SCART HAT and one TV set; two more Raspberry Pis are only for tests. The sender for pictures from a PC is
[luneo](https://github.com/tangowerk/luneo), a desktop for Arch Linux, for which the TV set is one more monitor and a screen for
retro games.

## What you need

- A Raspberry Pi 4 Model B with 2 GB or more, and an SD card. Other models don't work. With 1 GB (never tried) there is no Neo Geo.
- For the C64, the Amiga, the Neo Geo and the PC their system ROMs or a DOS, which are not included ([Games](#games)). A NES needs nothing.
- For a CRT: a [Pi2SCART](https://arcadeforge.net) HAT and a TV set that takes RGB over SCART. Other HATs with the same wiring (vga666, RGB666 on GPIO 2-21)
  are untested.
- Gigabit ethernet with DHCP. There is no Wi-Fi. Games can also be put on the card in a PC, without any network.
- A USB keyboard, at least to let a PC in and for DOS games. For all else a wireless remote with a USB receiver will do, too. One was tested (1915:1025). Game controllers by cable work the menu, too: Xbox, PlayStation 4 and 5,
  Switch Pro, 8BitDo and those that follow the USB HID standard (two were tested, see [docs/controller.md](docs/controller.md), also for those without a cable). Guide, or Start
  and Back together, is the menu key.
- Two controllers are two players, whichever kinds they are.

## Install

1. Get `luneo-beam.img.zip` from the [releases](https://github.com/tangowerk/luneo-beam/releases), unpack it and write `luneo-beam.img` to the SD card,
   with the Raspberry Pi Imager ("Use custom") or `dd`. This deletes everything on the card.
2. **CRT or HDMI:** with a SCART adapter on its pins the Pi begins with 576i50 for the TV set, without one with 480p60 on the HDMI port next to USB-C. For a TV set that
   only takes 60 Hz open `config.txt` on the card and add the line `# start 480i60`: a comment for the Raspberry Pi and a setting for luneo-beam. More in [One output](#one-output).
   Two of them in one network need different names: a line `# name beam-2` makes it one (else it is `luneo-beam`).
   If it is to be nothing but a screen for a PC, add a line `# receive`: then pictures from the network are shown without anybody asking for them.
   How fast the processor runs is in the menu under System, Processor: 1800 MHz are normal for a Pi 4 B from revision 1.4 on, and overclocked on older ones.
   Beam writes that line itself and tries it for a minute first; whoever sets the clock or the voltage by hand is left alone.
3. Put the card in, connect the network, switch on. The first start takes a little longer: the files get the whole card, a page tells how far that is, and the device restarts once by itself.
   Then the start screen stays until a key is pressed; the device tells how it is: processor, graphics chip, memory, all storage (`boot` is what it was started from, `home` where games and what you save are), keyboards, mice and controllers,
   and its address. And then there is a shell. With a keyboard plugged in it asks once which one that is, German or US;
   `keyboard 1` and `keyboard 2` change it later. Whoever has only a remote or a controller, or comes over the network, isn't asked.
4. Put a game on it, best after this first start: before it the card has room for 18 MB only. Either switch off and copy it to the card in a PC, or over the network, once the PC is let in ([From a PC](#from-a-pc)):

   ```sh
   scp game.nes ADDRESS:/games/nes/
   ```

   Then choose *Games* in the menu *Apps* (F2 opens the menu bar), or type `run game`. If something is missing, a ROM for example, it says which file has to be where.
5. For pictures from a PC: in luneo, enter the device in `~/.config/luneo/luneo.toml`; it appears as a monitor. It needs a luneo newer than 0.9.0. On the device F10 switches receiving on.

   ```toml
   [[beam]]
   name = "tv"
   address = "luneo-beam"   # or the address it tells after the start
   mode = "576i50"
   ```

### The shell

At the first key the device tells what it found in itself, and then there is a shell; another key gets there at once. `help` shows what it can do on one page, `help ls` tells more about `ls`, `help all` has a line for each command. [docs/shell.md](docs/shell.md) is a page for the first evening with it, with scripts to copy. What it answers stays alive: go up with Tab or the arrows of a remote
or a controller, open a folder, start a game, move a slider. Things go through pipes as things: `ls /games/c64 | grep -i gal` still shows a game that can be started.

At the top is a menu bar: click on it, or press F2. The same menus come over a game when they are called. Any USB mouse works: left does what Enter does, right (without a mouse OK held for half a second) opens the menu for the game, folder or file
under it, and middle puts its name into the line. With the left button held text is marked and copied; the middle button, or Ctrl+Shift+V, pastes it.
A game or the shell can be pulled down at the bar with the mouse, as on an Amiga, to see what is open behind it (over SCART).
In the picture viewer the wheel goes to the next picture, in the music player through the list.

Ctrl+Alt+Del is for the machine you sit at. With an imitated one in front it resets only that, as *Reset* in the menu does, and *Undo* in *Load state* takes it back. A PC gets the keys
itself, and its BIOS starts it again; if it hasn't after a second, because it hangs or its program doesn't care, it is reset like the others. Everywhere else, also in Beam's own apps, the
keys restart the device: a game keeps its state, a text that isn't saved is lost. Over a game, however hung it is, press F12 first: with the menu bar open they are Beam's, and
*Restart...* is in its menu *Beam*.
In an Amiga the Windows keys are the Amiga keys. Ctrl and both of them restart it as they do there: what survives a reset in its memory survives, and only the Amiga starts anew.
On a keyboard without a right one the menu key does it, pressed last.

It is a language, too, written as POSIX has it: `for f in *.d64; do echo "$f"; done`, `if`, `while`, `case`, functions, `$( )`, `$(( ))`, `test`, `read`. A text whose name ends
in `.sh` is a program: its name starts it, from the same folder, and from `/home/bin` or another folder in `$PATH` anywhere. The name of an app starts it as well. `volume=40` changes a setting, `$volume` is its value. One thing runs at a time: a script
that starts a game goes on when the game is frozen or ends. Not there: `&`. `help script` tells more.

- `ls`, `cd`, `cat`, `less`, `cp`, `mv`, `rm`, `mkdir` and the like work on the card, and `man cp` tells how. What the Raspberry Pi starts from can't be changed there.
- `mkdisk save.adf Games` makes an empty disk with that name, for the C64 (`.d64`) or the Amiga (`.adf`); without a name it isn't formatted yet. `mkdisk work.hdf 20M` makes
  a hard disk for the Amiga.
- `hdimage game.zip` makes a hard disk for the PC from a DOS game in a .zip or a folder, which starts by itself. DOS comes from the image of a hard disk of yours in `/roms/pc`.
- `edit name` writes a text (UTF-8, up to 256 KB) in a frame below the line. Ctrl+S saves, and nothing else does; Ctrl+F finds, Ctrl+Z and Ctrl+Y go back and
  again, Ctrl+C, X and V copy, cut and paste what Shift marks, Escape leaves. While it saves, the new text is beside the old one until all of it is on the card.
- `run gal` starts the only game whose name begins like that. While it is frozen, it is a folder: `/c64/memory`, `/c64/disk`, `/c64/video`, `/c64/states`.
- Several games can be open: starting another one freezes the one before. Alt+Tab (on a pad select with the right shoulder button) goes to the next one at once, round and round,
  and the shell is one of them. `open` shows them all, `go gal` and `stop gal` mean one of them, and each has its folder: `/open/Galaga`. Eight stay in memory;
  then the one that wasn't used for longest makes room, and is loaded from its state by `go`. After switching on nothing is open.
- `volume`, `letters` (2: large ones, for the sofa), `keyboard` (1 German, 2 US) and `effect` are settings: alone a slider, with a number a new value. `drive-sound` is one with words: `set drive-sound off`.
- `zone cet` sets the clock to Central Europe, `zone uk` to the United Kingdom, both with summer time, `zone +5:30` to any other zone. Until then all times are UTC. The files on the card get this local time, too, as PCs expect it.

Pictures from the network are off until somebody wants them: F10 switches them on and off from anywhere (it freezes a game), and the program `receive` shows them until
Escape. F11 or Back goes from such a picture to the shell. A picture has the screen as long as it is sent, but never takes it from a game. After ten minutes without a key the start screen comes back; `intro` shows it at once.

### From a PC

The same shell answers over SSH, with the same picture of it on the screen and in the terminal. Nobody can come in at first, and there are no passwords, only keys (ed25519).

1. Type `ssh pair` at the device. For two minutes it lets one PC ask, and shows the address and the fingerprint of its own key.
2. On the PC: `ssh ADDRESS`. If you have no key yet: `ssh-keygen -t ed25519`.
3. The device shows the fingerprint of the PC's key. Say yes there; nobody can do that from elsewhere.

From then on `ssh ADDRESS` gives the shell, `ssh ADDRESS 'ls /games'` the answer of a single line as text with its exit status, and `scp`, `sftp` and file managers (`sftp://ADDRESS/games`) reach the
files. What the device starts from (files in `/`, `overlays`, `ssh`) can only be read there. A running game goes on meanwhile; `freeze` stops it, `go` lets it go on. There is one shell, so a second PC takes the place of the first
one; files can be copied beside it. `ssh` alone tells who may come in, `ssh remove 1` takes that back, `ssh off` closes the door until `ssh on`.

### By an AI

`beam-mcp ADDRESS` on a paired PC is an MCP server: Claude Code or another client sees the picture, presses keys, moves the mouse, runs lines in the shell and copies files. The TV set shows a sign while that
happens, and any key there goes first. [docs/mcp.md](docs/mcp.md) tells how to set it up.

### As a video

`beam-record ADDRESS video.mkv` on a paired PC records what is on the screen and what is heard, pixel by pixel and without a camera; with `--restart` from the first picture of the start screen on, and with `--script FILE` while a script types and
plays. [docs/record.md](docs/record.md) tells more.

### To other computers and BBS systems

`ssh user@name` opens a terminal on another computer (80x25, 256 colours), `ssh user@name command` only brings what the command says, also through pipes. `ssh key` shows the key of the device for the other side's `authorized_keys`;
passwords work, too. The other side needs an ed25519 key of its own.

`telnet name port` calls a BBS: 80x25 with the letters and colours of a PC, `-t petscii` a C64 with 40 columns, `-t amiga` an Amiga. If the C64's character set is in `roms/c64`, its own letters are used. F9 (Back on a remote) sends and receives
files with ZMODEM, YMODEM, XMODEM or Punter, and hangs up; a file sent with ZMODEM comes by itself. Enter `~` `.` hangs up at once.

`dial` is the list of those one calls again: `dial add` asks for a name and an address, OK on an entry calls it, `dial name` does so without the list. If nobody picks up it calls again until somebody does, if you want. It is a text on the card, `/home/dial.txt`, with lines like
`My BBS: telnet -t petscii bbs.example 6400`.

### Games

Copy them to the card, with `scp` or in a PC, into `games/c64` (D64, PRG, CRT; folders in it are fine), `games/amiga` (ADF, also extended ones, SCP, IPF, HDF), `games/nes` (NES), `games/neogeo` or `games/pc` (both below). In each of these folders a `README.txt` says what it takes. System ROMs belong into `roms/c64` (`basic.rom`, `kernal.rom`, `chargen.rom`, and `dos1541.rom` for disks) and `roms/amiga` (Kickstart 1.3, for example as `kick13.rom`); none are included, and a NES needs none. They are known by their contents, so any name will do; changed ones for the C64 need these names. What is missing or wrong is said when a game starts. *Games* in the
menu shows the list, `run name` in the shell starts one without it. It holds up to 32768 files in 1024 folders and says so if something was left out.
A game may stay in its .zip: it starts from there, with the states and settings it has as a file, and several disks in one .zip, or each in its own, are one game. Which system it is for is seen by what is in it.
What a game writes to such a disk is kept with its states, the .zip never changes. If several games are in one, `ls NAME.zip/` lists them and `run NAME.zip/GAME` starts one. Images of hard disks have to be taken out of it, because they are written while the machine runs: `unzip NAME.zip`.
While a game runs, the arrows with the right control key, the keypad, a remote's arrows with OK and a controller are the joystick, and a keyboard is the C64's
(Escape: RUN/STOP, page up: RESTORE). F11 or Back on a remote freeze the game and go to the shell, F11 goes on. The menu key, F12 or Guide on a
controller stop it and open its menu in the bar, as a mouse does that is pushed on at the upper edge: save and load a state,
joystick port, fast forward, ten seconds back, disks, reset, end. For systems with a mouse any USB mouse will do, a remote's pointer, or a controller's right stick with the triggers as buttons (right trigger: left button).

*Controller* in the menu of a game chooses what each button of a controller does, for this game or for all of its system, with autofire: [docs/controller.md](docs/controller.md). *Controllers* in the menu *Beam*, or `pads`, shows live what they send, to try one.

Every system has a signal of its own over SCART, with exactly its lines, pixels and pictures a second. It is chosen by itself and stands in the menu's list of
modes under the system's name: *Geometry* moves and stretches it, in the game or without one, and leaves all other modes as they are.

An Amiga program may make a picture of two fields, one after the other, with twice the lines (interlace: Workbench with 512 lines, many drawings). Then the signal over SCART has two fields as well, with the
same lines, pixels and place, and each of them shows its own half. It changes 0.2 seconds after the program did, and back in the same way; a TV set may need a moment for it, while the sound goes on. Who switches
again soon waits longer, 2 seconds and then 10: a program that does it all the time never makes the signal jump, and shown is everything meanwhile. Where machine and signal begin with different fields, a picture is seen
one field later (20 ms). With fast forward and back only one half is shown, each line twice. A mode that you have chosen yourself stays: 576i50 shows both fields, too, 720p50 both at once unless there is an effect.
`option interlace off` (or *Settings* on the game's page) keeps whole pictures for this game, at once; `interlace: all Amiga` there does it for all of them.

The NES has two controllers: the lower and the right button of yours are B and A, with Start and Select. On a keyboard the first one is the arrows, X or space for A, the key
left of it for B, Enter for Start and Tab for Select. It is made cycle by cycle and knows 78 kinds of cartridges; another one is named when the game starts. A game with `(Europe)` in its name gets a
PAL console with 50 pictures a second. *Settings*: `region`, `palette` (`neutral`, `warm`), `overscan` (hides the edges that a TV set of the time didn't show), `sprite-limit` (`off`: nothing flickers any more
because of more than eight figures in a line), `sound` (`famicom` has deeper basses) and `zapper` (`on`: the light gun in the place of the second controller, moved with the mouse, its left button shoots). What a cartridge keeps with a battery is kept with the game's states.

The PC has a 486, 16 MB, VGA, a Sound Blaster 16 and one hard disk, the image of which (`.img`) is the game: it goes into `games/pc`. `hdimage game.zip` makes one from a DOS game. For that the
image of a hard disk with DOS has to be in `roms/pc`, 32 to 500 MB with FAT16: DOS isn't included, [FreeDOS](https://www.freedos.org) is free. *Settings*: `speed` (`286`, `386`, `486`, `full`) for games
that are as fast as the processor, and `refresh`. It has no joystick: a controller presses the keys that most games use.

The Neo Geo is an app of its own, `apps/neogeo.app` on the card: the image has it, and updates bring it. Put the board's BIOS as `roms/neogeo/neogeo.zip` (the set that MAME uses; it isn't included, and a message says what is missing)
on the card, and the games into `games/neogeo`, each in its .zip with one file for each chip. It needs a Pi with 2 GB or more. The whole cartridge is unpacked at the start, a large one takes some seconds. The buttons of the
controller are A to D, Start is start, Select puts in a coin; on a keyboard Z, X, C and V, Enter and 5. The setting *board* chooses the country. Cartridges whose chips are encrypted don't run yet and say so.

Disks whose names differ only in their number (`Name (Disk 1 of 2).d64`) are one game. When it asks for another one, choose it under *Disk* on the game's page, or
type `disk 2` in the shell. What was written to each of them is kept.

Some systems can be set for each game alone: *Settings* on the game's page, or `option` in the shell (`option floppy fast`, `option chips ecs`). It holds from the next `reset` on
and is kept beside the game's states. For the music player and the pictures it is one setting for all files, and what is changed within them is kept as well. An Amiga with `option drives 2` has two drives: `disk 2 2` puts the second disk into the second one, `disk none 2` takes it out.

The disk drives of the C64 and the Amiga can be heard: motor, steps of the head, the rattle at the first track. `set drive-sound off`, `soft`, `normal` or `loud` (as long as nothing is said) is for all
games, as is *Disk drives* on the menu's page *Sound*. A game may differ: `option drive-sound loud`, and `option drive-sound as set` to follow the others again. Both hold at once, without a reset.
The sounds are recordings of real drives, that of the Amiga the one that WinUAE has. What is loaded faster than it was, as a C64's first program is, stays silent.

With a picture over HDMI the sound comes out of the display and of the jack at the same time. `set sound-out jack` or `hdmi` (or *Goes to* on the page *Sound*) leaves one of them, `both` is as usual. With
`hdmi` the jack is only silent while the sound really goes there: with a display that takes none, it comes out of the jack as before. With a CRT it is always the jack, and there is no such setting. A display that says nothing about itself gets sound only
with `hdmi`. [docs/hdmi-sound.md](docs/hdmi-sound.md) tells how to try it.

A hard disk for the Amiga is an image of a single partition (HDF). `mkdisk work.hdf 20M` makes an empty one; put it into a folder with the disks (ADF) to start from: the first of them is in the drive as
long as nothing is on the hard disk, up to eight can be changed with `disk`. Under Workbench 1.3 `format drive dh0: name Work` in the CLI makes it ready. Unlike a disk the image itself is written. A state brings back the hard
disk of its time, too, as long as less than about 4 MB were written since then; an older one can't be loaded any more, and what was written after a state is gone when you go back to it.

A game goes on where you stopped, also after a power cut: its state is saved every minute, when the menu opens and when the game ends. *Reset* starts it from the
beginning. There are eight more places for states of your own (in the menu, or with `save 1` and `load 1` in the shell), and *Undo* in *Load state* takes back the last loading or reset. What a game writes to its disk
(high scores, for example) is part of the state; the disk image itself is never changed (a hard disk's is). All of it is in `saves` on the card: whoever wants to keep it copies that folder.
The dates come from the router if it answers questions for the time (NTP); nobody else is asked.

If an emulator crashes or hangs (it has five seconds to answer), Beam ends it and tells why in the shell; Enter starts the game again from its last state.

What isn't in the font is written in plain letters: "Müde" becomes "Muede". `Name (Disk 1 of 2).d64` and `Name (Disk 2 of 2).d64` are one entry.

The image is only 64 MB, but a fresh card takes all the room it has by itself: with its first start a page tells how far it is, after some seconds the device restarts once, and then
the games have the whole card. It does so only if nothing else is on the card. A card in use stays as it is until you type `grow` in the shell: it says how much room there is to gain and how long
it takes, and asks before it begins. That is also the way for a card that was written with the image again, on which the device finds something from before. All files are copied behind the old
partition and compared, and only then the new one counts, so nothing is lost if the power goes; a copy of what matters to you is wise all the same. If the card turns out to be smaller than it says,
everything stays as it was. `df` tells how much is free.

You can also format a card yourself: **one FAT32 partition** and an MBR
partition table (not exFAT, which cards over 32 GB come with and the Raspberry Pi doesn't start from, and not GPT), and all files of the image on it. The Raspberry Pi needs nothing else to start from it. Up to 2 TB of a card are used.

If `receive` says that the PC or this device needs an update, luneo and luneo-beam speak different versions of the
[protocol](docs/protocol.md): bring the one it names up to date.

### USB sticks

Whatever has a FAT16, FAT32 or exFAT file system can be plugged in: sticks, card readers, disks with a power supply of their own; without a partition table, with an MBR
or a GPT one, up to eight volumes at once. Each is a folder with its name in `/usb`, as `/usb/HOLIDAY`; a second one of that name becomes `HOLIDAY 2`. `usb` lists what is
plugged in, `df` how much room is left. Files are copied to it and from it like anywhere else. `mv` reads the copy again before it removes the original.

**Before pulling one out: `eject`** (or `eject HOLIDAY`, if there are several; in the menu: *USB disks*). It says when everything is stored. Whoever pulls it out too early loses at most what was
written last: the files that were there before stay whole.

- Games in `games/c64`, `games/amiga` and `games/nes` on a stick are in the list, with its name below them; the apps show its folders `music` and `pictures`. A game whose stick is pulled out goes on as far as it
  can. States are on the SD card, not on the stick, unless the disk is Beam's home (below). The device's settings and keys are always on the card.
- On exFAT files may be larger than 4 GB. If an exFAT disk was pulled out of something in the middle of a change, Beam looks through all of it before it writes there for the first time, which takes a while on a
  full one; if two files share the same place, it is only read, and wants to be checked on a PC.
- Not possible yet: NTFS, ext4 and other file systems (they are named, and never touched), devices with blocks of 4096 bytes. By itself Beam never formats anything.
- A volume whose file system has errors, or that is write protected, can only be read.
- All USB sockets of a Pi 4 together deliver 1.2 A. `usb` and the log tell when the devices may need more: then take a hub with a power supply.

**`format` makes one new, and erases ALL of it.** Alone it lists what is plugged in, with numbers; `format 1` or `format HOLIDAY` begins, `format 1 exfat Holiday` says the file system and the name, too. It shows the
maker, the size and what is on it, and asks twice: the second time the name of the disk has to be typed, so this needs a keyboard, also from the menu. The SD card isn't in the list, and what
has a game or an app open is refused. There is one partition afterwards, on whole 4 MB, behind an **MBR**: PCs, TV sets, cameras and the Raspberry Pi's firmware all read that, while many TV sets can't read a GPT. An
MBR reaches 2 TB; the rest of a larger disk stays unused. **FAT32** (what it takes if nothing is said) is read by everything, and a Raspberry Pi can start from it, but it has no files of 4 GB and more; **exFAT** has them.

`format 1 system T7` makes **two partitions**: a small one with FAT32, 1 GB (a quarter of a disk below 4 GB), named `BEAM-SYSTEM`, and all the rest with exFAT, named `T7`. The Raspberry Pi starts from the small one, the large one is for games and
states: see [Starting without a card](#starting-without-a-card). Windows, macOS and Linux show both.

### Beam's home on a USB disk

`home /usb/NAME` copies the folders `games`, `roms`, `saves`, `music`, `pictures`, `home` and `programs` from the SD card to that disk, compares every file, and restarts Beam. From then on these folders are those of
the disk: `/games` is the disk's, also in the list of games and over `sftp`. FAT32 and exFAT both do. On the card everything stays as it was, as `/card/games` and so on. The card still starts the
Raspberry Pi, and keeps the kernel, `config.txt`, the settings of the device and the keys. No game can be played while it copies.

**With its start Beam looks for that disk, for 8 seconds, and what it takes then it keeps until the next start:**

- The disk is there: it is the home. It is known by a number that is on both, not by its name; another disk, also one that was somebody else's home, never takes its place.
- The disk isn't there: this time it is the card, with the games and states that are on it, and Beam says so. What you save then stays on the card. If the disk comes later, it counts from the next start on.
- It is pulled out in the middle: its folders are gone until it is back, and nothing can be saved, on the card neither. It loses at most what was written last. `eject NAME` first is better; games have to be closed for that.

Nothing is ever merged: states of the card and those of the disk stay apart. `home` alone tells how it is. `home card` goes back to the card as it was; the disk keeps everything, and `home /usb/NAME` takes it again as it
is, without a copy. To fetch something from the other one: `cp /card/games/c64/new.d64 /games/c64`.

### Everything on the home, to a PC and back

`scripts/disk-copy.py fetch ADDRESS /usb/NAME FOLDER` copies a USB disk to a computer over `sftp`, reads it a second time and compares every file by its checksum, in both directions; `back` does the same the other way,
onto an empty disk, and `check` only compares. The computer has to be paired. Then `home /usb/NAME` takes the disk as it is. Images of hard disks are known by where they lie, so the script lets Beam note them first (`home note`); without that
they wouldn't find their states after a copy.

### Starting without a card

`bootdisk /usb/NAME` copies the system from the SD card to a USB disk or stick: firmware, kernel, settings and apps. It asks before, compares every file, and erases and formats nothing.

- The disk has to be FAT32, `format` makes one of any size, with clusters of at most 32 KB. From exFAT a Raspberry Pi can't start. **One disk can be both**, Beam's home and what it starts from: `home /usb/NAME` first,
  then `bootdisk /usb/NAME`. A large disk with exFAT stays the home, and a small stick beside it has the system: leave both plugged in.
- **Or one disk with two partitions**, the best for a large one. It has files over 4 GB, and another computer it is plugged into has nothing to write where the system is, so pulling it out too early there can't hurt that.
  `format 1 system T7` ERASES it and makes both; then `home /usb/T7`, and after the restart `bootdisk /usb/BEAM-SYSTEM`. Started from it, the small one is `/`, and the large one is Beam's home and `/usb/T7`. `eject` and pulling it out
  always mean both.
- Then switch off, take the card out, and switch on. Most Raspberry Pis look at the card first, so putting it back is the way back. Some look at USB first and start from the stick also with the card in; there
  pulling the stick out is the way back. `bootdisk` says which one yours is, or that it doesn't start from USB at all. Nothing in its bootloader is changed.
- While Beam runs from the disk it doesn't touch the card. Settings and updates are those of the disk, an update is tried there and taken back if it fails, as on the card. SSH has to be paired anew.
- So card and disk may have different versions. With the card in, `home` says whether the disk has a system, too, and whether it is another one.
- If the disk is the home, too, its games and states are the same either way: with the card as `/usb/NAME` and Beam's home, without it as the only disk there is.
- Until the disk is found the picture is 480p60 over HDMI, on a CRT nothing: about a second longer than with a card.

### Storage in the network

`mount //nas/music` makes the share `music` of the computer `nas` the folder `/net/music`: NAS, Samba and Windows, with SMB 2.1 to 3.1.1. The first version of SMB isn't safe and isn't
spoken. The server is a name or an address, `//nas:4450/music` has another port.

- `mount //nas/music -u kim` asks for the password of `kim`; without `-u` it goes there as a guest. `mount //nas/music songs` calls the folder `/net/songs`.
- `mount` alone lists what is there and how it stands, `umount music` stores what was written and ends it.
- `ls`, `cp`, `mv`, `rm`, `find`, `df`, `run` and `sftp` work there as on a USB stick, and games in `games/c64`, `games/amiga` and `games/nes` of a share are in the list, too.
- A file that is copied there is called `NAME.new~` until all of it has arrived. If the connection is lost in the middle, the command says so, and nothing half done has the real name. The
  next one who wants something there makes a new connection by itself.
- `mount -k music` has it come back after each start, until `umount music`. The start doesn't wait for it.

**How safe that is.** With a password everything is signed: nobody on the way can change it, and a server that doesn't know the password is refused. It is encrypted only if the server
demands it (Samba: `server smb encrypt = required`); else whoever listens in the network can read the files, and try passwords against what they heard of the login: a long one is what helps. As a guest there are neither signatures nor
encryption. With `mount -k` what opens the server lies in `/system/mounts` on the SD card: not the password itself, but a hash that does the same there. No command, app, `sftp` or `beam-mcp` gets to
read it, but it isn't encrypted: **whoever takes the card out has it.** So give Beam a user of its own that may do nothing else on the server.

Not there: Kerberos and Windows domains, AES-256, links between servers (DFS). States and settings of games are never kept there.

### Apps

*Apps* in the menu bar starts them, also with a remote or a controller: for music and pictures it goes through the folders of the card, `music` and `pictures` first. In the shell `run`
finds what is in these two and in `apps` from any folder, and Tab finishes the name.

An app that wants to use the network asks once at the TV set, and the answer is kept; *Network for apps* there or `allow` in the shell changes it.
The app never gets a connection of its own: Beam makes it, only to addresses outside of the home network, and only while the app is the one that is on.

A game's picture is begun as late as possible: just early enough to be drawn before the TV set wants it, so what is pressed until then is already in it. How long pictures take is learned from the
last few minutes; one that comes too late is seen one picture later, and the next ones begin early again for a while. [docs/lag.md](docs/lag.md) has the numbers, and how to measure them.

*Settings* → `run-ahead`, or `option run-ahead 1` in the shell, makes a game of the C64, the Amiga, the NES or the Neo Geo answer sooner: the picture shown is the one that will be there one or two
pictures later if nothing changes. Most games of that time show what a button does only after two pictures or more, and so much of it can be taken away; with more than that, figures jump. The sound, states and
disks are those of the game itself, which doesn't notice. It is off until somebody wants it, for this game or, one row below, for all games of the system, and it holds at once. It is work: if a
game leaves no time for it, the screen says so, and it stays off until the next start. While a PC records there is none.

Alt+Page Up held, or select with the left trigger of a controller, goes back in the game: twice as fast as it went on, after a moment four times, and it goes on from
where the keys are let go. The C64 remembers minutes, an Amiga and a Neo Geo about a minute; a PC, and an Amiga with a hard disk, can't go back. Alt+Page Down held, or select with the right trigger, goes
forward faster than time; Alt+End, or select with the left shoulder button, keeps it so until the next time. Remotes with rewind and fast forward keys do the same.

The PC, the Neo Geo, the radio and the weather are files of their own in `apps` on the card: `pc.app`, `neogeo.app`, `radio.app`, `weather.app`. The image has them, updates bring them, and without its file such an app
says which one is missing. Ringlet, the music player and the picture viewer can come as files, too: `scp ringlet.app ADDRESS:/apps/` brings a newer version, which counts from its next start on, instead of the one that is built in; its
states and settings stay. `rm /apps/ringlet.app` goes back. One that is made for another version of Beam is left alone, and
`ls /apps` says so. If Beam's home is a USB disk, `apps` there counts as well: of two files of an app the one that was made later runs. Whatever an app does, it only has its own memory. A Pi with 1 GB only runs those that need little memory: all of these but the Neo Geo, the player and the viewer, of which the built-in ones run. `ls /apps` says so.

They are open like games: Alt+Tab goes through all of them, and one that is left goes on where it was. There is one music player and one picture viewer: another song
or picture takes the place of the one before, and begins at its beginning. The one that is on already just goes on.

- **Music**: `run song.xm`, `run song.mod` or `run song.sid`; the other songs of the folder follow. Left and right change the song, up and down show the list, space pauses, Page up and Page down
  go back and forth in the song, Tab changes the view (waves, notes, names), 1 to 0 mute a channel, Escape ends it.
  A SID file often has several tunes: left and right go through them first, and C changes the sound chip (as the file says, 6581, 8580). It doesn't say how long it is, so
  each tune plays for three minutes (`option sid-minutes`) or until it is silent, or only a soft, steady tone is left,
  or as long as `Songlengths.md5` of the High Voltage SID Collection says, if that is in `/music` or `/music/DOCUMENTS`. The view, the volume, the chip and whether a song is repeated stay
  as they were set, for all songs.
- **Pictures**: `run photo.jpg` (JPEG, PNG, GIF, BMP and the Amiga's IFF); the arrows go through the folder. Enter starts a slide show, up goes nearer, F changes how it fits, I tells the
  name and size. Each picture gets the mode that suits it: 240p for pixel art, all the lines there are for a photo.
- **Clock and weather**: `run weather`. It asks for a place first; nobody in the network hears of you before. Left and right go through three pages: the clock with the weather now and the next
  hours, the days to come, and the clock alone in large. OK opens the settings: place, Celsius or Fahrenheit, 24 or 12 hours. Without a network the last forecast stays and says from when it is.
  Weather data by [Open-Meteo.com](https://open-meteo.com/) ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), drawn anew and rounded here; it gets the place, rounded to
  about a kilometre, and your address in the internet, at most every 15 minutes, by plain HTTP.
- **Web radio**: `run radio`. Stations that send MP3 by plain HTTP: *Search for stations* takes a line of any words, `jazz berlin`, `80s` or
  `klassik schweiz`: each has to be in the name, in a genre, or say where the station is, and a country can be set for all searches. [radio-browser.info](https://www.radio-browser.info/)
  gets these words and your address, in up to 8 short questions. Or write an address by hand, or `run list.m3u` (or `.pls`) from the card. *Keep this station* puts the one that plays into the list, which is `/saves/RADIO/RADIO.TXT`, an M3U.
  OK switches a station on and off, left and right change the volume. The bar shows the seconds that wait against a line that stalls; if that isn't enough it says how many gaps there were.
- **Meridian comes home**: `run meridian`. A film of three minutes, drawn by the graphics chip while you see it, with thanks to the makers of Frontier: Elite II. The image has it. Updates don't bring it, as it is
  too large for them: for a card that is there already `showcase.zip` beside the release has `meridian.app` (38 MB), which goes into `apps` on the card or on the disk with Beam's home. It needs a Pi with 2 GB or more; any key ends it.
- **Ringlet**: `run ringlet`. Draw rings of light around the motes and darts, stay away from the thorns, never ring the violet squares. Eight directions and one button to dash; a remote's
  arrows and OK will do. Much in one ring is worth far more than one by one.

### Updates

```sh
beam-update send luneo-beam.update *.app.update ADDRESS   # from the release
beam-update log ADDRESS                                   # what the receiver has to say, also after a crash
```

The apps that aren't in the kernel have files of their own, and belong to it: one that was made for another version of Beam doesn't run. They are written beside the old ones, which make way when
the new kernel has proved itself; if that goes back, so do they. If the card has no room for one that it doesn't have yet, or the file isn't there to be sent,
the kernel isn't sent either, so nothing is lost; with `--no-apps` it goes alone. `ls /apps` says whatever is missing or doesn't fit. A receiver from before this gets them after the kernel; by hand, `scp pc.app ADDRESS:/apps/` does the same.

An app may have much data in its file, more than fits onto the card's partition or into an update. Such a file goes into `apps` on the disk with Beam's home, by `scp` or by carrying the
disk over; it is still one file, and only its program is loaded at the start.

`beam-update` runs on a PC with Linux. Each release has it in `beam-tools-x86_64-linux.tar.gz` (`aarch64` for ARM), together with `beam-mcp` and `beam-record`. The three need nothing installed to start:

```sh
tar xzf beam-tools-x86_64-linux.tar.gz
beam-tools-x86_64-linux/beam-update status ADDRESS      # or copy them to a folder of your PATH, ~/.local/bin for example
```

Whoever has [Rust](https://rustup.rs) builds them from this repository: `cargo build --release -p luneo-beam-tool -p luneo-beam-mcp -p luneo-beam-video`, then they are in `target/release`. For Windows and
macOS there are none yet. There `scp` still brings games and apps; a new version of Beam goes onto the card as `kernel8.img` in a PC, and the release has that file, too. PC and device
have to be in the same network, and nothing has to be paired. The new version starts on trial: once it has an address from the network it stays, else the old one is back after about a minute.
`beam-update status ADDRESS` says `card` or `confirmed` when all is well, and `trial` meanwhile. Games, states and settings stay as they are.

**Back to an older kernel.** Kernels from before 2026-12-31 keep the settings in the root of the card and the keys in `/ssh`; newer ones have both in `/system`. The first start of a newer one that stays copies them there,
and until version 0.2.0 it keeps the old places up to date, too. So an older one, started on trial or put back by hand, still knows its settings, who may come in and what is paired, and whoever was thrown out stays out.
The other way round only the settings come along: keys, pairings and permissions that the older kernel was given are gone when the newer one is back. Scripts have moved from `/programs` to `/home/bin`, where an older one
doesn't look by itself: there they start with their path.

The receiver only takes updates signed with the key in `update.pub` on its card. In the image that is the project's; an empty file refuses all updates. For kernels of your own:

1. `beam-update keygen ~/my.key update.pub` makes a key. Keep `~/my.key` to yourself, outside of the repository.
2. Switch off, copy `update.pub` to the card in a PC, over the one that is there. Over the network that isn't possible: whoever is let in shall not be able to change it. From now on the
   project's updates are refused (`wrong signature`), until its [update.pub](boot/update.pub) is back.
3. `LUNEO_BEAM_UPDATE_KEY=~/my.key scripts/ota.sh run ADDRESS` builds a kernel and starts it until the next restart, `install` instead of `run` for good.

### Safety

Sending pictures needs no pairing and has no encryption: anybody in the network can send a picture while nobody else does, and read the log. Use it at home, not in
a network with strangers.

## The menu bar

It is always there at the top of the shell, and over a game or the picture of a PC when somebody calls it: with the menu key (F12, in the shell also F1 and F2, Guide on a controller) or with a mouse
that is pushed on at the upper edge. A game stands still as long.

| Menu | |
|---|---|
| *Beam* | help, sound with test tones, USB disks, what the controllers send, diagnostics, a lag test, the start mode, the output, restart |
| *File* | what can be done with the thing that has the focus, and with the folder |
| *Edit* | the keys of the editor, or of the line |
| *View* | 40 or 80 columns, mode, geometry, shape, effects, test images |
| *Apps* | games, apps, a list of whom to call (`dial`), what else is open |
| the program in front | go on, states, joystick port, reset, end, disks, its settings |

Left and right go through the menus, up and down through one of them, OK or Enter chooses, Back or Escape closes, a letter goes to the next entry that begins with it. With a mouse: click twice, or hold the button and let it go on what you want.
Digits open pages at once: after the menu key 0 is *Games*, 1 *Mode*, 2 *Geometry*, 3 *Shape*, 4 *Test images*, 5 *Sound*, 6 *Lag test*, 7 *Diagnostics*, 8 *System*, 9 *Effects*, and in the menu of a game the entry with that number.

What ends in dots opens a page over the picture; Back leads to the menu again. *Games* is a list: up and down, left and right or page up and down for a whole page, a letter on a keyboard
jumps to it, 0 reads the card again. A mode is on trial for 15 seconds: without OK the old one comes back. *Geometry* moves and
stretches the picture, with an image that shows how many percent the TV set hides; *Shape* straightens its sides. In lists the digits jump. Volume and mute work any time. Over the picture of a PC, with nothing open, the digits 1 to 9 call scenes:
what they do is up to the sender. Settings are kept on the card.

## One output

The picture goes to a CRT or to a display over HDMI, never to both, and that is decided at each start. Menus, commands and senders only have the modes and settings of that one: geometry and shape are for a CRT,
effects and where the sound goes are for HDMI.

- **By itself**: an adapter for a CRT is found by its resistors, which join the six pins of each colour. The Pi only looks, for a millisecond and before it makes any signal: no pin is driven. With an adapter
  it is the CRT, else HDMI.
- **Fixed**: *System*, *Output* in the menu, or a line in `config.txt`: `# output crt` or `# output hdmi`. It is for adapters that aren't found, and for a Pi that has an adapter and shall use HDMI. A device
  whose picture is dark now gets it back with that line, written on a PC.
- Another board that pulls all pins of the colours low looks just like an adapter with a TV set at it, so the Pi takes it for one. There, too, the line in `config.txt` settles it: with it the pins don't count.
- A line `# start MODE` fixes the output as well, as on older cards: that of the mode. *Output* in the menu takes it out.
- Not found are adapters with a video chip or buffers instead of resistors. RGB-Pi and others that have the colours on other pins (GPIO 20 to 25) show no right picture anyway.

## Build

Needs Rust with the target `aarch64-unknown-none` and the component `llvm-tools`; for the card image curl, mtools, dosfstools and sfdisk; for the tests QEMU 9
or later and dtc. `scripts/build.sh` works with a profile of how the emulators run ([crates/kernel/profile](crates/kernel/profile/README.md)): it says how much of
it fits, and a kernel without it is only slower.

```sh
cargo test                  # on the host
scripts/build.sh            # target/kernel8.img
scripts/apps.sh             # target/apps: apps that are files of their own; "shipped": only those that aren't in the kernel
scripts/qemu-test.py        # boots it in QEMU: network, pictures, modes, menu, updates (no video signal there)
scripts/smb_test.py         # storage in the network, with a Samba of its own that only this computer can reach
scripts/emu-qemu-test.py    # the emulators on the Pi's processor in QEMU: the same picture, sound and memory as the originals
scripts/film-data.sh        # fetches the data of the film (37 MB); without it the image has no film
scripts/sdcard.sh           # target/luneo-beam.img; START=480i60 fixes mode and output
scripts/pc-tools.sh DIR     # beam-update, beam-mcp and beam-record as static programs for any Linux
scripts/ota.sh run ADDRESS  # starts a new kernel on a running receiver until the next restart; install: for good, with the apps
cargo run --release -p luneo-beam-proto --example send -- ADDRESS --mode 240p60-256   # a moving test picture
```

| | |
|---|---|
| `crates/kernel` | the receiver: ethernet, video, sound, USB, SD card; a workspace of its own |
| `crates/proto` | the [protocol](docs/protocol.md), for the receiver and for senders |
| `crates/menu`, `crates/intro` | menu, test images and start screen, plain computation |
| `crates/beam`, `crates/term` | the own system: what its parts know of each other, and its screen, plain computation |
| `crates/post` | the words and columns of what the device tells about itself after the start |
| `crates/systems` | the one list of systems: names, folders, files, ROMs |
| `crates/games` | the list of games, folders and files on the SD card |
| `crates/files` | all files and folders on the card with long names, for reading and changing |
| `crates/storage` | USB sticks: SCSI, partitions, what is still to be written, and a made-up device to test all of it |
| `crates/grow` | gives the files the whole card, with the first start or when somebody wants it |
| `crates/heap` | the kernel's memory: small blocks are found at once, however many there are |
| `crates/shell`, `crates/remote` | the shell, and the same one over SSH with `sftp` |
| `crates/net` | connections of the shell to others: TCP, UDP, echoes, SSH |
| `crates/smb` | storage in the network: a client for SMB, and a made-up server that does everything wrong |
| `crates/usb`, `crates/update` | key reports, signed updates |
| `crates/bluetooth` | controllers without a cable |
| `crates/tty`, `crates/web` | a terminal for SSH, Telnet and BBS systems; what the apps need to understand of the web |
| `crates/signal`, `crates/gpu` | a change of the video mode in short steps; the effects over HDMI |
| `crates/saves` | states of games: what is in such a file, and where on the card it lies |
| `crates/memory` | copying and comparing memory, fast on the Pi's processor |
| `crates/tool` | `beam-update` |
| `crates/emu` | the emulators behind one interface; how to add one is in its `lib.rs` |
| `crates/app`, `crates/apps` | an app as one file: what is in it and whether it can be loaded, and the programs themselves (`scripts/apps.sh`); a workspace of its own |
| `crates/a500` | the Amiga 500: 68000, chips and drives on one bus, clock by clock |
| `crates/zip` | .zip, .gz and .tar, read and written in small steps, and the deflate of PNG |
| `crates/nes` | the NES: processor, picture, sound and cartridges, cycle by cycle; `scripts/fetch-nes-tests.sh` gets the public test programs |
| `crates/pc`, `crates/pc486`, `crates/opl3` | the PC: its board, its processor, and the FM sound of its sound card |
| `crates/jit`, `crates/crew` | what translators of processors have in common, and how several of the Pi's processors share the work of one machine |
| `crates/neogeo` | the board of the Neo Geo: which chip of a cartridge is what, picture, clock, memory card |
| `crates/z80`, `crates/ym2610` | its sound: a Z80 that passes the public test vectors (`scripts/fetch-z80-tests.sh`), and the YM2610 with FM, squares, noise and samples |
| `crates/scene` | the film's scenes: what the graphics chip needs to draw them; `tools/scene` makes its data, `scripts/showcase.sh` the package |
| `crates/tune`, `crates/pictures`, `crates/ringlet` | songs and pictures for the apps, and the game; the apps themselves are in `crates/emu` beside the emulators |
| `crates/control`, `crates/mcp` | control from afar: the protocol, and `beam-mcp` for the PC |
| `crates/record`, `crates/video` | recordings: the stream with pictures and sound, and `beam-record` for the PC |
| `crates/badline-core` | the C64 of [badline](https://github.com/tangowerk/badline) without the standard library, made by `scripts/sync-badline.sh` |
| `crates/emu-check` | what every system has to do, and scenarios that must give the same as with the original badline (`scripts/badline-hashes.sh`) |

## License

GPL-3.0-only. What is from others, and under which license, is in [docs/third-party.md](docs/third-party.md); all texts are in `/system/licenses` on the card and beside every release, and `about` in the shell says where. Two things on the card aren't free software and have licenses of their own: the Raspberry Pi's boot firmware (`LICENCE.broadcom`), only for use with a Raspberry Pi, and the program of its Bluetooth chip (`/system/firmware/LICENSE.cypress`), only for use with chips of that maker.
