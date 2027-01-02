# Games

Flyback plays the games of a C64, an Amiga 500, a NES, a Super Nintendo, a Mega Drive, an Atari 2600, a ZX Spectrum, a Neo Geo, a Vectrex and a DOS PC. System ROMs and DOS are not included, and neither are games, except [some free ones for the Vectrex](#free-games). For text adventures, Zork among them, see [stories.md](stories.md).

## Where they go

| Folder | Files | System ROMs |
|---|---|---|
| `games/c64` | D64, PRG, CRT | `roms/c64`: `basic.rom`, `kernal.rom`, `chargen.rom`, and `dos1541.rom` for disks |
| `games/amiga` | ADF (also extended ones), SCP, IPF, HDF | `roms/amiga`: Kickstart 1.3, for example as `kick13.rom` |
| `games/nes` | NES | none |
| `games/snes` | SFC, SMC | none |
| `games/md` | MD, GEN, SMD, BIN | none |
| `games/a2600` | A26, BIN | none |
| `games/spectrum` | TAP, TZX, Z80, SNA | `roms/spectrum`: `48.rom`, and `128.rom` for games of the 128K |
| `games/neogeo` | a .zip for each game, as MAME has them | `roms/neogeo/neogeo.zip` |
| `games/mac` | IMG or HDA, the image of a hard disk; ISO, TOAST or CDR, that of a CD | `roms/mac`: that of a Quadra 800, for example as `quadra800.rom` |
| `games/vectrex` | VEC, BIN, GAM | `roms/vectrex`: `exec_rom.bin` or `vectrex.rom` |
| `games/pc` | IMG, the image of a hard disk | `roms/pc`: the image of a hard disk with DOS, for `hdimage` |

Copy them to the card in a PC, or with [`scp`](network.md#from-a-pc). Folders in these folders are fine, and in each of them a `README.txt` says what it takes. A [USB disk](storage.md#usb-disks-and-sticks) or a
[share in the network](storage.md#storage-in-the-network) with such folders is in the list, too.

The ROMs are known by their contents, so any name will do; changed ones for the C64, the ZX Spectrum and the Vectrex need the names in the table. What is missing or wrong is said when a game starts.

*Games* in the menu *Apps* shows the list, `run name` in the shell starts one without it. It holds up to 32768 files in 1024 folders and says so if something was left out.

A game may stay in its .zip: it starts from there, with the states and settings it has as a file, and several disks in one .zip, or each in its own, are one game. Which system it is for is seen by what is in it.
What a game writes to such a disk is kept with its states, the .zip never changes. If several games are in one, `ls NAME.zip/` lists them and `run NAME.zip/GAME` starts one. Images of hard disks have to be taken out of it, because they are written while the machine runs: `unzip NAME.zip`.

Disks whose names differ only in their number, as `Name (Disk 1 of 2).d64` and `Name (Disk 2 of 2).d64`, are one game and one entry in the list. When it asks for another one, choose it under *Disk* on the game's page, or
type `disk 2` in the shell. What was written to each of them is kept.

What isn't in the font is written in plain letters: "Müde" becomes "Muede".

## How exact the machines are

Machines that were all alike are to be exact to the clock. Of those that were sold in many speeds no game expects that: they do what the real ones did, at full and even speed.

| Machine | How it is made |
|---|---|
| C64, Amiga 500, NES, Vectrex, Atari 2600, ZX Spectrum | Cycle by cycle. Processor, picture and sound meet at the moment they did in the real one, so effects that depend on single cycles work. |
| Super Nintendo | Both processors, the bus and the sound cycle by cycle. The picture is drawn up to the dot where the beam is before a register changes, so what a game changes within a line is seen there; what the chips fetch while they draw has no times of its own. |
| Mega Drive | Both processors and their buses by clocks, and the picture by the places in a line at which its chip gets to its memory: when a write has to wait, how long a transfer takes and where on a line a colour changes come from that. How long the two processors wait for each other is counted in whole accesses, not measured at the clock. |
| Neo Geo | By lines: each is drawn at once when it begins, and the two processors take turns. That is less exact. Whether a Pi 4 can do it cycle by cycle isn't known yet. |
| PC, Macintosh | Not by cycles. The number of instructions is the clock, and timers, picture and sound follow it. Speed doesn't match any one model. |

Exact is the aim, not a promise for each game: if one of the six at the top behaves otherwise than on the real machine, that is a fault, and worth an [issue](https://github.com/tangowerk/flyback-meridian/issues).

## Playing

While a game runs, the arrows with the right control key, the keypad, a remote's arrows with OK and a controller are the joystick, and a keyboard is the C64's
(Escape: RUN/STOP, page up: RESTORE). Super+Escape or Back on a remote freeze the game and go to the shell, Super+Escape goes on. Super+space, the menu key or Guide on a
controller stop it and open its menu at the left edge: save and load a state,
joystick port, fast forward, ten seconds back, disks, reset, end. For systems with a mouse any USB mouse will do, a remote's pointer, or a controller's right stick with the triggers as buttons (right trigger: left button).

*Controller* in the menu of a game chooses what each button of a controller does, for this game or for all of its system, with autofire: [controller.md](controller.md). *Controllers* in the menu *Flyback*, or `pads`, shows live what they send, to try one.

`run gal` starts the only game whose name begins like that. While a game is frozen it is a folder, for one of the C64 with `/c64/memory`, `/c64/disk`, `/c64/video`, `/c64/states`.

**Flyback's own hotkeys** all begin with Super, the key with the window, so every other key is the game's, F1 to F12 as well:

| | |
|---|---|
| Super+Tab | the next open game or app, then the open [programs of the shell](shell.md#several-programs), and the prompt |
| Super+Escape | to the shell and back |
| Super+space | the menu |
| Super+F1 | [what there is to know about the picture](screen.md#the-overlay), in a box over it, and how well the game keeps pace; once more takes it away |
| Super+Page Up, Super+Page Down, Super+End | back in time, faster than time, and stay fast |
| Super+F10 | [pictures from a PC](from-a-pc.md) on and off |

A keyboard without that key has the menu key, a mouse at the upper edge calls the menu, too, and a controller and a remote have their own ways.

Several games can be open: starting another one freezes the one before. Super+Tab (on a pad select with the right shoulder button) goes to the next one at once, round and round,
and the shell is one of them. `open` shows them all, `go gal` and `stop gal` mean one of them, and each has its folder: `/open/NAME`. Eight stay in memory, and apps from files beside them as far as there is room;
then the one that wasn't used for longest makes room, and is loaded from its state by `go`. After switching on nothing is open.

**Ctrl+Alt+Del** is for the machine you sit at. With an imitated one in front it resets only that, as *Reset* in the menu does, and *Undo* in *Load state* takes it back. A PC gets the keys
itself, and its BIOS starts it again; if it hasn't after a second, because it hangs or its program doesn't care, it is reset like the others. Everywhere else, also in Flyback's own apps, the
keys restart the device: a game keeps its state, a text that isn't saved is lost. Over a game, however hung it is, press Super+space first: with the menu open they are Flyback's, and
*Restart...* is in its menu *Flyback*.

## Going on, and going back

A game goes on where you stopped, also after a power cut: its state is saved every minute, when the menu opens and when the game ends. *Reset* starts it from the
beginning. There are eight more places for states of your own (in the menu, or with `save 1` and `load 1` in the shell), and *Undo* in *Load state* takes back the last loading or reset. What a game writes to its disk
(high scores, for example) is part of the state; the disk image itself is never changed (a hard disk's is). All of it is in `saves` on the card: whoever wants to keep it copies that folder.
The dates come from the router if it answers questions for the time (NTP); nobody else is asked.

Super+Page Up held, or select with the left trigger of a controller, goes back in the game: twice as fast as it went on, after a moment four times, and it goes on from
where the keys are let go. The C64 remembers minutes, an Amiga, a Neo Geo, a Super Nintendo and a Mega Drive about a minute, a Vectrex 40 seconds or more, an Atari 2600 and a ZX Spectrum minutes; a PC, and an Amiga with a hard disk, can't go back. Super+Page Down held, or select with the right trigger, goes
forward faster than time; Super+End, or select with the left shoulder button, keeps it so until the next time. Remotes with rewind and fast forward keys do the same.

If an emulator crashes or hangs (it has five seconds to answer), Flyback ends it and tells why in the shell; Enter starts the game again from its last state.

## The picture

Every system has a signal of its own over SCART, with exactly its lines, pixels and pictures a second. It is chosen by itself and stands in the menu's list of
modes under the system's name: *Geometry* moves and stretches it, in the game or without one, and leaves all other modes as they are.

An Amiga program may make a picture of two fields, one after the other, with twice the lines (interlace: Workbench with 512 lines, many drawings). Then the signal over SCART has two fields as well, with the
same lines, pixels and place, and each of them shows its own half. It changes 0.2 seconds after the program did, and back in the same way; a TV set may need a moment for it, while the sound goes on. Who switches
again soon waits longer, 2 seconds and then 10: a program that does it all the time never makes the signal jump, and shown is everything meanwhile. Where machine and signal begin with different fields, a picture is seen
one field later (20 ms). With fast forward and back only one half is shown, each line twice. A mode that you have chosen yourself stays: 576i50 shows both fields, too, 720p50 both at once unless there is an effect.
`option interlace off` (or *Settings* on the game's page) keeps whole pictures for this game, at once; `interlace: all Amiga` there does it for all of them.

## How soon it answers

A game's picture is begun as late as possible: just early enough to be drawn before the TV set wants it, so what is pressed until then is already in it. How long pictures take is learned from the
last few minutes; one that comes too late is seen one picture later, and the next ones begin early again for a while. [lag.md](lag.md) has the numbers, and how to measure them.

*Settings* → `run-ahead`, or `option run-ahead 1` in the shell, makes a game of the C64, the Amiga, the NES, the Super Nintendo, the Mega Drive, the Atari 2600, the ZX Spectrum, the Neo Geo or the Vectrex answer sooner: the picture shown is the one that will be there one or two
pictures later if nothing changes. Most games of that time show what a button does only after two pictures or more, and so much of it can be taken away; with more than that, figures jump. The sound, states and
disks are those of the game itself, which doesn't notice. It is off until somebody wants it, for this game or, one row below, for all games of the system, and it holds at once. It is work: if a
game leaves no time for it, the screen says so, and it stays off until the next start. While a PC records there is none.

## Settings

Some systems can be set for each game alone: *Settings* on the game's page, or `option` in the shell (`option floppy fast`, `option chips ecs`). It holds from the next `reset` on
and is kept beside the game's states. For the music player and the pictures it is one setting for all files, and what is changed within them is kept as well. An Amiga with `option drives 2` has two drives: `disk -d 2 2` puts the second disk into the second one, `disk -d 2 -e` takes it out.

## Sound of the drives

The disk drives of the C64 and the Amiga can be heard: motor, steps of the head, the rattle at the first track. `set drive-sound off`, `soft`, `normal` or `loud` (as long as nothing is said) is for all
games, as is *Disk drives* on the menu's page *Sound*. A game may differ: `option drive-sound loud`, and `option drive-sound as set` to follow the others again. Both hold at once, without a reset.
The sounds are recordings of real drives, that of the Amiga the one that WinUAE has. What is loaded faster than it was, as a C64's first program is, stays silent.

## A modem

A C64, an Amiga and a PC can have a modem that reaches BBSes in the network: *Settings* → `modem` on the game's page, or `option modem` in the shell, then `reset`. A terminal program of that time finds it where one was.

| | the setting `modem` | in the terminal program |
|---|---|---|
| C64 | `user-port`, up to 2400 bits a second, or `swiftlink`, a cartridge for up to 38400 | a Hayes modem at the user port, or SwiftLink at $DE00 |
| Amiga | `300`, `2400`, `14400`, `33600`, or `fast`: as fast as the port is set | `serial.device`, unit 0, RTS/CTS |
| PC | the same | COM1 (3F8, IRQ 4), a 16550A; not for a mouse |

It knows the usual Hayes commands: `ATDT bbs.example 6400` dials, `+++` and `ATH` hang up, `ATI3` says how fast it is. What can be dialled:

- **an address**: `bbs.example`, `bbs.example:6400`, or `192.0.2.7` for a program that takes nothing else also as twelve digits, `192000002007`;
- **a name from the list of [`dial`](network.md#bbs-systems)**, or its beginning: `ATDT my bbs`;
- **a number** where a program takes only digits: three or more digits that stand in the name (`BBS 5551234`), the name typed on the keys of a telephone (`FLYBACK` is 2326), or its place in the list.

**You are asked once for each game** whether it may call, as with apps; `allow` in the shell shows what you said and changes it. A device at home is only reached if you have put its address into the list of `dial`: a program that dials it by itself gets `NO CARRIER`.

- You hear it dial, ring and greet the other modem, as loud as the program wants it (`ATM0` is silent, `ATL0` to `ATL3`). It takes as long as it did, unless the modem is told `ATM0`.
- `BUSY` says that the other side has refused the call, `NO ANSWER` that nobody is there, `NO CARRIER` that there is no such name or that the connection is over.
- It speaks telnet with the other side and keeps that from the program. `ATNET0` lets every byte through as it is, `ATNET1` ends that.
- Flyback can't be called, so `ATA` only says `NO CARRIER`.
- Whoever loads a state or goes back finds the connection gone. A state can be loaded with another `modem` than it was made with.

## The C64

The core is that of [badline](https://github.com/tangowerk/badline), exact to the clock. Over SCART it has 50.12 pictures a second, as the real one.

## The Amiga

An Amiga 500 with Kickstart 1.3, 49.92 pictures a second over SCART. *Settings...* in its menu has the usual one with 1 MB, one with 512 KB for early games and one with 1.5 MB for late ones.

In an Amiga the keys with the window are the Amiga keys, but for Flyback's own hotkeys. Ctrl and both of them restart it as they do there: what survives a reset in its memory survives, and only the Amiga starts anew.
On a keyboard without a right one the menu key does it, pressed last.

A hard disk for the Amiga is an image (HDF) of a single volume, or one with a table of partitions (RDB), of which the Amiga has the one that it is meant to start from. `mkdisk -s 20M -n Work work.hdf` makes an empty one that is formatted; put it into a folder with the disks (ADF) to start from: the first of them is in the drive as
long as nothing is on the hard disk, up to eight can be changed with `disk`. Without `-n Work` it isn't formatted: under Workbench 1.3 `format drive dh0: name Work` in the CLI does that. Unlike a disk the image itself is written. A state brings back the hard
disk of its time, too, as long as less than about 4 MB were written since then; an older one can't be loaded any more, and what was written after a state is gone when you go back to it.

## The NES

The NES has two controllers: the lower and the right button of yours are B and A, with Start and Select. On a keyboard the first one is the arrows, X or space for A, the key
left of it for B, Enter for Start and Tab for Select. It is made cycle by cycle and knows 78 kinds of cartridges; another one is named when the game starts. A game with `(Europe)` in its name gets a
PAL console with 50 pictures a second. *Settings*: `region`, `palette` (`neutral`, `warm`), `overscan` (hides the edges that a TV set of the time didn't show), `sprite-limit` (`off`: nothing flickers any more
because of more than eight figures in a line), `sound` (`famicom` has deeper basses) and `zapper` (`on`: the light gun in the place of the second controller, moved with the mouse, its left button shoots). What a cartridge keeps with a battery is kept with the game's states.

## The Super Nintendo

Super Nintendo or Super Famicom: the cartridge says which, a European one gets a PAL console with 50 pictures a second. It is a file of its own, `apps/snes.app`, and needs no ROM of the console: the 64 bytes with which its sound chip starts are written anew here.
The four buttons of a controller lie as on the real one, whatever is printed on them: the lowest is B, the right one A, the left one Y, the upper one X, and L, R, Start and Select are where they were. On a keyboard the first one is the arrows, the three keys at the lower left
(Z, X and C on an American one) Y, B and A, S is X, A and D are L and R, Enter is Start and Tab Select.

Pictures always have 512 dots in a line, as some games use them, and games that show both halves of a picture in turn get an interlaced signal (*Settings*: `interlace`). `region` chooses the console, and with `mouse` the console's mouse is in `socket 1` or `socket 2`, where the game wants it; yours moves it.
What a cartridge keeps with a battery is kept with the game's states.

Some cartridges have a chip of their own that computes with them. DSP-1 to DSP-4, ST010 and ST011 are here, but not the programs inside them, which belong to their makers: they go into `roms/snes` on the card as `dsp1b.rom` (or `dsp1.rom`), `dsp2.rom`, `dsp3.rom` and `dsp4.rom`
(8192 bytes each), `st010.rom` and `st011.rom` (53248 bytes each), and a game that misses one says which. SA-1, Super FX, CX4, S-DD1, SPC7110, OBC1 and the clocks need no file; the time is that of Flyback. What isn't here yet (ST018, and the adapter for cartridges of the Game Boy) says so.
Games for the light guns and the adapter for five controllers don't find these.

## The PC

The PC has a 486, 16 MB, VGA with VESA, a Sound Blaster 16 and one hard disk, the image of which (`.img`) is the game: it goes into `games/pc`. `hdimage game.zip` makes one from a DOS game. For that the
image of a hard disk with DOS has to be in `roms/pc`, 32 to 500 MB with FAT16: DOS isn't included, [FreeDOS](https://www.freedos.org) is free. *Settings*: `speed` (`286`, `386`, `486`, `full`) for games
that are as fast as the processor, and `refresh`. It has no joystick: a controller presses the keys that most games use.

The graphics card also has pictures of up to 640 by 480 with 256 colours by VESA's BIOS (VBE 2.0, 1 MB), no larger ones and none with more colours. Many games want a mouse driver, which DOS has to load at its start (`AUTOEXEC.BAT` of the
image in `roms/pc`): one that seems to stay in its title picture may just wait for a click. Those that want EMS need a memory manager such as EMM386 or JEMM386 in its `CONFIG.SYS`. A few are too much for the
Pi at full speed, and the sound has gaps: some with pictures of 640 by 480, and some that call the memory manager or the mouse driver all the time. Set `speed` to `486` for those (from the next reset on).

## The Macintosh

A Quadra 800, the fastest Macintosh with a processor of the 68k family: 68040 with FPU, 16, 32 or 64 MB, 640 by 480 points with up to 256 colours and more, stereo sound, a hard disk and CDs. It is a file of its own,
`apps/mac.app`, and needs a Pi with 2 GB or more. Its ROM (1 MB, the one that begins with `F1ACAD13`) goes into `roms/mac`; neither that nor a system is included. System 7.1 to Mac OS 8.1 run on this machine.

What is started is the image of its hard disk in `games/mac`: one of a whole disk, not of a single volume. The images of CDs beside it, up to four, are on the desktop as soon as that is there; so a game's CD goes into the same
folder. To put a system on an empty image (`mkdisk -s 500M /games/mac/disk.img` makes one), have the system's CD as the first by its name beside it: as long as nothing is on the disk it starts from the CD. There *Drive Setup* or
*HD SC Setup* prepares the disk. With the setting `start` at `cd` it does so later, too. The image of a CD can also be started by itself, if it has a system; the CD of a game says which disk to start instead. What the machine writes is written to the image, and states bring back the disk of their time as
with a PC. With `memory` at `64m` there may be no state once programs have filled more than about 35 MB; `32m`, the usual one, always has one.

The key with the window is Command (but for Flyback's own hotkeys), as is the right Ctrl, and Alt is Option. Ctrl+Alt+Del is the switch at the back of the machine: choose *Shut Down* or *Restart* under *Special* instead whenever you can. *Settings*: `memory`, `speed`
(`full` is about that of a Quadra 800, `double` the usual one; `half` and `quarter` for programs that are as fast as the processor), `start`, and `picture` (`soft`: lines that are one point high flicker less on a TV set).

## The Mega Drive

Called Genesis in America. It is a file of its own, `apps/md.app` on the card: the image has it, and updates bring it. It needs no ROM. Games go into `games/md`, as MD, GEN, SMD or BIN files; other things end in MD and BIN, too, so files with these are only games in that folder.

The signal over SCART has the console's own lines and rate: 59.92 pictures a second for Japan and America, 49.70 for Europe. Games change between 320 and 256 dots, some of them within a picture. Both are as wide on the TV set as they were, with the same border, and the signal stays as it is. Games with twice the lines (interlace) get two fields, [as the Amiga's](#the-picture).

| Controller | Keyboard | |
|---|---|---|
| Left, lowest and right button | the three keys at the lower left, from the left | A, B, C |
| Left shoulder, upper button, right shoulder | `A`, `S`, `D` | X, Y, Z |
| Start | Enter | Start |
| Select | Tab | Mode |

| *Settings* | |
|---|---|
| `region` | `auto`: what the cartridge says, and if it says several, America, then Japan. `japan`, `america` and `europe` say it themselves: some games are in another language then, some refuse to start, and a game for 60 Hz is slower on a European console, as it was |
| `controller` | `6 buttons`, or `3 buttons` for the few games that are confused by the others |
| `border` | `real`: the colour around the picture, as the console sends it. `black`: none |
| `sound` | `first`: as the first consoles sound, a little dull. `clean`: without their filter |
| `dots` | `real`: where a game changes a colour while the beam is in the picture, a dot of that colour is seen, as on the console. `off`: without them |
| `run-ahead`, `interlace` | [as with the others](#how-soon-it-answers) |

What a cartridge keeps with a battery or in an EEPROM is kept here, too. Cartridges up to 4 MB run, and larger ones with banks.

What is missing: the Mega-CD and the 32X, games that want another cartridge on top, the one with a processor for its polygons, light guns, the mouse, and adapters for more than two controllers. Some cartridges that were never licensed have circuits of their own against copying, which aren't known here.

## The Atari 2600

The console has no memory for a picture: its program makes each line while the beam draws it. So everything here goes by the clock of the colours, 228 of them a line, with the processor, the objects, their moves and the sound at their places in it.
It is a file of its own, `apps/a2600.app` on the card: the image has it, and updates bring it. It needs no ROM. Games go into `games/a2600`, as A26 or BIN files.

How many lines a picture has is the program's business: most make 262, some 250 or 290, European ones about 312. Flyback lets a game run for a moment before it starts, counts them, and takes a signal over SCART with 240 or 288 lines. A picture with a few lines more or less stays where it is; its rate stays
its own, so a program with 275 lines is as slow as it was.

| Controller | |
|---|---|
| Joysticks | Two can play. Any of the four buttons fires. On a keyboard the arrows with the right control key |
| Paddles | The mouse, or the left stick or the cross of a controller; the button is the left one of the mouse, or any of the controller. Two can play |
| Keypads | On a keyboard, by the places of the keys: 1 2 3, Q W E, A S D, Z X C for the left one, 8 9 0, I O P, K L ;, comma, full stop and / for the right one |
| Wheels | As the paddles, but without an end |
| The console | F1 or Tab: Select. F2 or Enter: Reset, with which most games begin. F3 and F4: colour, and black and white. F5 and F6: the left player's difficulty A and B, F7 and F8 the right one's. On a controller Select and Start are Select and Reset |

What a game wants to have is seen by what it asks for before it starts. That is right for nearly all; where it isn't, *Settings* says otherwise:

| *Settings* | |
|---|---|
| `region` | the colours and the clock: `ntsc`, `pal` or `secam`, which has eight colours. `auto`: by the lines, and by the country in the file's name |
| `controllers` | `joysticks`, `paddles`, `keypads`, `wheels`, or `keypad and joystick` |
| `paddle-speed` | how far a paddle turns with the mouse or the stick |
| `picture`, `left-player`, `right-player` | the switches of the console: set here they hold from the next `reset` on, the keys above change them at once |
| `run-ahead` | [as with the others](#how-soon-it-answers) |

Cartridges of 2 and 4 KB run, and those that change between parts of their ROM: F8, F6, F4, EF, F0, FE, E0, E7, 3F, 3E, UA, 0840, DF and BF, also with memory (SuperChip, FA, CV), and the one with a chip of its own, DPC. Nothing in a file says which it is: Flyback tries.
Games from cassette, for the Supercharger, and cartridges with a processor in them (DPC+, CDF) don't run, and say so.

## The ZX Spectrum

The 48K of 1982 and the 128K of 1986. In both one chip, the ULA, makes the picture and stops the processor whenever both want the same memory; programs that draw in the border, or change the colours of a line while the beam is in it, count on
each of these clocks, and so does Flyback. The 48K has 312 lines and 50.08 pictures a second, the 128K 311 and 50.02, and the signal over SCART is exactly that.

It is a file of its own, `apps/spectrum.app` on the card: the image has it, and updates bring it. Two ROMs go into `roms/spectrum`; neither is included, and a message says which one is missing:

| ROM | Size | CRC-32 | |
|---|---|---|---|
| `48.rom` | 16384 bytes | `ddee531f` | always needed |
| `128.rom` | 32768 bytes | `2cbe8995` | for games of the 128K, also in two halves of 16384 bytes: `128-0.rom` (`e76799d2`) and `128-1.rom` (`b96a36be`) |

They are known by their contents, under any name. MAME's sets, `spectrum.zip` and `spec128.zip`, will do as they are. Another version, or one from another country, runs, too, if it has the name in the table.

Games go into `games/spectrum`: tapes (TAP, TZX) and snapshots (Z80, SNA). A tape starts by itself. Which model it is for is in few files: a TZX may say so, a snapshot always does, and otherwise `(128K)` in the file's name does. Everything else
runs on a 48K, as long as `model` under *Settings* says nothing else. Snapshots of other models, as the +2A, the +3 or the Pentagon, are tried on a 128K.

Without a game it starts with BASIC: *ZX Spectrum* in the menu *Apps*, or `spectrum` in the shell.

**The keyboard.** Letters and digits are where they are printed, and signs are typed as on the PC: Flyback presses what makes them. Shift is Caps Shift, the left Ctrl Symbol Shift, Tab both together, Backspace is Delete, and Escape is Break.
On a 48K, and in the 128K's *48 BASIC*, a key at the beginning of a line is a whole word: the cursor is a **K** then, and `J` writes `LOAD`, `P` writes `PRINT`, `R` writes `RUN`. So `LOAD ""` is `J`, then twice Shift+2 on a German keyboard. Where the cursor is an **L**, letters are letters. Ctrl
with a key writes the red word or sign on it. Tab makes an **E** of the cursor: the next key writes the word above it, or with Ctrl the one below it. In *128 BASIC* words are typed letter by letter.

**Joysticks.** There were several kinds, and a game wants one of them. By itself Flyback is a Kempston for a game that asks for it, and otherwise Sinclair's, which are the keys 6 to 0. Many games have to be told first, in their own menu: choose *Kempston*, or *Sinclair* or *Interface 2*. In BASIC and in the menu of the
128K the directions move the cursor, and fire is Enter. On a keyboard the arrows with the right Ctrl are the joystick. The other buttons of a controller are keys: B is Space, X, Y and the shoulders 1 to 4, Start is Enter and Select 0. [Any can be another key](controller.md).

| *Settings* | |
|---|---|
| `model` | `auto`, `48k`, `128k` |
| `joystick` | `auto`, `kempston`, `sinclair`, `cursor` (the keys 5 to 8 and 0) |
| `loading` | `fast`: a tape of the usual kind is there at once, one with a loader of its own runs as fast as the Pi can. `real`: both take their minutes, with stripes and noise |
| `board` | `issue 2`: for a few programs of 1982 whose keys don't work otherwise |
| `run-ahead` | [as with the others](#how-soon-it-answers) |

F1 stops the tape and starts it, F2 rewinds it. It also starts when a program begins to listen, and stops when it no longer does.

What is missing: saving to tape, disks (the +3, Beta), the models after the 128K, and what can be plugged in, such as a Multiface or a light gun. Of the ULA's faults the snow is missing that it makes when a program puts its table of interrupts into the memory of the picture.
Exactness was checked with the programs that others wrote for that and with the pictures that real machines gave for them; what a warm ULA does a clock later isn't there: it is always a cold one.

## The Neo Geo

It is a file of its own, `apps/neogeo.app` on the card: the image has it, and updates bring it. Put the board's BIOS as `roms/neogeo/neogeo.zip` (the set that MAME uses; it isn't included, and a message says what is missing)
on the card, and the games into `games/neogeo`, each in its .zip with one file for each chip. It needs a Pi with 2 GB or more. The whole cartridge is unpacked at the start, a large one takes some seconds. The buttons of the
controller are A to D, Start is start, Select puts in a coin; on a keyboard Z, X, C and V, Enter and 5. The setting *board* chooses the country. Cartridges whose chips are encrypted don't run yet and say so.

## The Vectrex

A Vectrex has no lines and no dots: its beam draws the figures themselves. Flyback computes that beam, with the voltages of its two integrators, what they drift and how late the switches open, and lays the light of it over the lines of
the TV set. Where it was slow or came twice it is brighter; it glows, and fades as phosphor does. It is a file of its own, `apps/vectrex.app` on the card: the image has it, and updates bring it.

The machine's ROM has to be in `roms/vectrex`, 8192 bytes; it isn't included. A game is in it, which runs without a file: *Vectrex* in the menu *Apps*, or `vectrex` in the shell. Cartridges go into `games/vectrex`, also those of
64 KB with two banks. Games for the 3D glasses don't run: they wait for them, and the screen stays dark.

The left stick of a controller counts as far as it is pushed, the cross is a stick pushed to its end. The four buttons are, from the left: X, Y, A and B. On a keyboard the arrows are the stick, and A, S, D and F, or 1 to 4, the buttons. Two can play.

| *Settings* | |
|---|---|
| `mode` | `576i50` has the finest lines, but what lies flat flickers a little, as everything does with 50 half pictures; `480i60` flickers less. `288p50` and `240p60` stand still and are coarser |
| `top` | for a TV set that lies on its side: `left` or `right` is where the top of the picture is then. All of the picture is larger by a quarter |
| `beam` | `fine`, `normal`, `wide` |
| `glow`, `afterglow` | how much light is around the lines, and how long it stays |
| `foil` | the colour of a foil in front of the glass, as each game had one: `blue`, `green`, `yellow`, `orange`, `red`, `violet` |
| `light-pen` | `on`: a light pen in the socket of player 2, moved with the mouse. See below |

Over HDMI all 576 lines are shown at once.

### The light pen

Programs for drawing and animation want a light pen and do nothing without one: their menu stands there and waits. Set `light-pen` to `on` (*Settings* on the game's page, or `option light-pen on` and `reset` in the shell); the game keeps
that setting. A small cross shows where the pen is, and the mouse moves it.

To choose something, put the cross on it, on a word's small square or a figure's dot, and when all else disappears or it gets brighter, press the left button: that is button 3 of the console. The right one is button 1, which draws
in those programs, and the middle one button 2, which draws a straight line; hold them while you move. Button 4 is F or 4 on the keyboard, or B on a controller. The pen sees only what is lit, as the real one did: to move a figure or the
program's own cross go slowly enough that it can follow.

Cartridges that have memory of their own for such drawings have it here, too, and a state keeps what is in it. A new start begins with an empty one.

### Films

A film doesn't fit a cartridge. For the flash cartridges of Sprite_tm and VEXTREME it comes as two files: a small program, and `vec.bin`, of any size. Put both into one folder, `games/vectrex/My film` for example, and start the
program; `vec.bin` keeps its name. Flyback brings no films.

For who writes such a program: a 2 written to `$7FFF` puts the next 1536 bytes of `vec.bin` at `$4000`. They are there with the next instruction: if the card is too slow, the whole machine stands still until then. After the last
whole piece comes the first one again. What is in a piece is the program's business. Cartridges of more than 32 KB can't do this, and nothing else of those flash cartridges is there: no menu, no lights, no writing. The files with the
ending `v4e` for a VecFever are something else and don't run.

### Free games

Seven games and six small demos that their authors let everybody pass on are on the card image, in `games/vectrex/Homebrew`. They need the machine's ROM like all others.

| | |
|---|---|
| E-SRG | John Emmer, 2026. A dome that turns, missiles, and the radar of Elite. X fires, Y jumps |
| Quartz's Quest | Denebola Interactive, 2018. A dragon looks for its knight: a small role-playing game |
| Vector Vaders | John Dondzila, 1996. The first new game for the Vectrex after 12 years |
| Vectrex Frogger | Christopher Salomon, 1998. Across the road and the river |
| Malleus, Marine Fox | Mountain Goat Entertainment, 2015. Turning tokens until they fit, and diamonds among sharks |
| VecNIST | Robert Sitton, 2026. Draw a digit with the stick, and a neural network reads it |
| `Demos` | Peter Sobolev, 2015 to 2024. AniFace, Christmas Tree, Electric Force, Face, Rainy and Springs, each smaller than 1 KB |

`CREDITS.txt` in that folder has the licence of each and where it is from. **A card from before 0.2.0** doesn't have them, and an update doesn't bring them: unpack `programs.zip` of the release, then `scp -r games ADDRESS:/`.
It only writes into the folder `Homebrew`.
