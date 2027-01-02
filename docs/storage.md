# Storage

| Folder | |
|---|---|
| `/games`, `/roms`, `/saves`, `/music`, `/pictures`, `/home` | yours: on the SD card, or on the USB disk that is [Flyback's home](#flybacks-home-on-a-usb-disk) |
| `/apps` | [apps that are files](programs.md#apps-as-files) |
| `/home/bin` | your scripts |
| `/tmp` | empty after each start |
| `/usb/NAME` | [USB disks and sticks](#usb-disks-and-sticks) |
| `/net/NAME` | [storage in the network](#storage-in-the-network) |
| `/card` | the card, if a USB disk is the home |
| `/system` | Flyback's own: settings, keys, what is paired, licenses. `ls -a /` shows it, together with what the Raspberry Pi starts from; the shell changes neither |

## The SD card

The image is only 96 MB, but a fresh card takes all the room it has by itself: with its first start a page tells how far it is, after some seconds the device restarts once, and then
the games have the whole card. It does so only if nothing else is on the card. A card in use stays as it is until you type `grow` in the shell: it says how much room there is to gain and how long
it takes, and asks before it begins. That is also the way for a card that was written with the image again, on which the device finds something from before. All files are copied behind the old
partition and compared, and only then the new one counts, so nothing is lost if the power goes; a copy of what matters to you is wise all the same. If the card turns out to be smaller than it says,
everything stays as it was. `df` tells how much is free.

You can also format a card yourself: **one FAT32 partition** and an MBR
partition table (not exFAT, which cards over 32 GB come with and the Raspberry Pi doesn't start from, and not GPT), and all files of the image on it. The Raspberry Pi needs nothing else to start from it. Up to 2 TB of a card are used.

## USB disks and sticks

Whatever has a FAT16, FAT32 or exFAT file system can be plugged in: sticks, card readers, disks with a power supply of their own; without a partition table, with an MBR
or a GPT one, up to eight volumes at once. Each is a folder with its name in `/usb`, as `/usb/HOLIDAY`; a second one of that name becomes `HOLIDAY 2`. `usb` lists what is
plugged in, `df` how much room is left. Files are copied to it and from it like anywhere else. `mv` reads the copy again before it removes the original.

**Before pulling one out: `eject`** (or `eject HOLIDAY`, if there are several; in the menu: *USB disks*). It says when everything is stored. Whoever pulls it out too early loses at most what was
written last: the files that were there before stay whole. If something wasn't stored yet, Flyback says so: put it back within ten seconds, and it goes on where it was. The same happens by itself with a stick that
hangs for a moment. Nothing goes to another disk, or to one that was changed meanwhile.

At most two disks are written at the same time, a third one takes turns with them: three old sticks at once were too much for a Pi 4, one after the other hung.

- Games on a stick are in the list, with its name below them, if they are in the [folders for them](games.md#where-they-go); the apps show its folders `music` and `pictures`. A game whose stick is pulled out goes on as far as it
  can. States are on the SD card, not on the stick, unless the disk is Flyback's home (below). The device's settings and keys are always on the card.
- On exFAT files may be larger than 4 GB. If an exFAT disk was pulled out of something in the middle of a change, Flyback looks through all of it before it writes there for the first time, which takes a while on a
  full one; if two files share the same place, it is only read, and wants to be checked on a PC.
- Not possible yet: NTFS, ext4 and other file systems (they are named, and never touched), devices with blocks of 4096 bytes. By itself Flyback never formats anything.
- A volume whose file system has errors, or that is write protected, can only be read.
- All USB sockets of a Pi 4 together deliver 1.2 A. `usb` and the log tell when the devices may need more: then take a hub with a power supply.

**`format` makes one new, and erases ALL of it.** Alone it lists what is plugged in, with numbers; `format 1` or `format HOLIDAY` begins, `format -t exfat -n Holiday 1` says the file system and the name, too. It shows the
maker, the size and what is on it, and asks twice: the second time the name of the disk has to be typed, so this needs a keyboard, also from the menu. The SD card isn't in the list, and what
has a game or an app open is refused. There is one partition afterwards, on whole 4 MB, behind an **MBR**: PCs, TV sets, cameras and the Raspberry Pi's firmware all read that, while many TV sets can't read a GPT. An
MBR reaches 2 TB; the rest of a larger disk stays unused. **FAT32** (what it takes if nothing is said) is read by everything, and a Raspberry Pi can start from it, but it has no files of 4 GB and more; **exFAT** has them.

`format -t system -n T7 1` makes **two partitions**: a small one with FAT32, 1 GB (a quarter of a disk below 4 GB), named `FLYBACK-SYS`, and all the rest with exFAT, named `T7`. The Raspberry Pi starts from the small one, the large one is for games and
states: see [Starting without a card](#starting-without-a-card). Windows, macOS and Linux show both.

## Partitions, and copies of whole disks

`part` shows all disks down to their partitions, `part screen` the same between menu bar and status line, where Enter on a line tells what can be done with it and O opens an image:

```
~ part
card  29G  SD card, MBR
  card:1   29G  FAT32  21G free  /
1  57G  Ultra, MBR
  1:1      28G  FAT32  12G free  /usb/HOLIDAY
  -        29G  free
```

`card` is what is in the slot, `1` the first disk, `1:2` the second partition of it. `part show 1:1` tells all about one, `part check 1:1` looks whether its files and folders fit together: it reads every folder, and repairs
nothing. Images of disks are named by their file, as `part show game.hdf`: also those of a C64, an Amiga and a Macintosh.

**Copies.** `part copy 1 /net/nas/stick.img.gz` makes a file of a whole disk, `part copy 1:1 ...` of one partition, and `part copy stick.img.gz 1` writes it back: **all that was on the disk is gone then**. `part copy 1 2` goes from
disk to disk. The file is a plain image that every PC can write, too. With `.gz` at the end of its name it gets packed. Of FAT and exFAT only what is used is read, and of a disk with an MBR or GPT not the places that no partition has: the
last line says so, and `-a` reads every block. All else is copied block by block, also what Flyback has no name for. Then the disk and the file are read again and compared. Escape stops it: an unfinished file goes away, and a disk that wasn't written to its end shows as empty. A file on a FAT disk can't have 4 GB or more: `-b 2G` makes several, at most 200, `stick.img.gz.001` and so on, and the first
of them is enough to write all of them back. If one of them is missing or hasn't the size it should have, it says so, and nothing is written. Without `.gz` there is a small file `stick.img.size` beside them, which says how long all of it is: keep it with them. If it is missing, or the files are from another program, the question before says that the end may be missing, unless the image itself tells it. A file of the same name keeps its place until the new copy is compared. Two things to know: whoever copies the card while something writes to it is told so, and has to do it again (an open game saves every minute: end it first); and a file is written back as a whole, with all the empty places, which takes its time on a
large disk.

**Changes.** `part add 1` makes a partition where nothing is, `part remove 1:2` takes one away, `part format 1:2` empties one, `part name 1:2 GAMES` calls it something else, and **`part resize 1:1 20G` makes one larger or smaller with everything on it**, FAT32 and
exFAT (`+2G`, `-2G`, or no size: as large as it can get). Each asks twice, and the second time the name of the disk has to be typed. In an image it asks once, unless there are only zeros in it. If another disk has got the number meanwhile, nothing is changed.
An Amiga's disk counts its partitions one after the other: when one is gone those behind it have other numbers, and `part` says which.

If the power goes in the middle, `add`, `remove`, `name` and `resize` leave the disk as it was or as it should be. There is one moment in `resize` after which it has to be finished: `part` says then that a change was cut off, no PC
takes the partition for anything, and `part finish 1` brings it to its end. A copy of what matters is wise all the same.

What `part` doesn't change: what Flyback was started from, its home, a disk with an open game, disks with a GPT (they are read), logical partitions (from 5 on), and a disk of which something doesn't fit together or isn't known: `part` says what. `format` makes a whole disk new, whatever is on it.

**Images of hard disks** change with the same words, with the name of the file in the place of the number: `part add -n Games work.hdf`, `part remove dos.img:2`, `part resize win.img:1`. An empty one comes from `mkdisk`:

| | |
|-|-|
| `mkdisk -s 20M -n Work work.hdf` | for the Amiga, one volume with its old file system (OFS), as Flyback's Amiga and most emulators take it. `-t ffs`: the fast one, which Kickstart 1.3 (and so Flyback's Amiga) doesn't know by itself |
| `mkdisk -s 100M big.hdf`, then `part add -n Workbench -s 20M big.hdf`, `part add -n Games big.hdf` | for the Amiga with several partitions: a table (RDB), DH0, DH1 and so on. Flyback's own Amiga has only one of them, the one that it is meant to start from, as DH0 |
| `mkdisk -s 200M -n GAMES dos.img` | for a PC: a partition with FAT16 (up to 2 GB), or with `-t fat32`. A PC starts from it as soon as a DOS is on it: start from a floppy, `SYS C:`. DOS before Windows 95 sees no more than the first 504 MB of a disk |
| `mkdisk -s 500M disk.img` | for a Macintosh, without a name: the Macintosh's own program prepares it, because such a disk needs a driver from Apple |

Changing an image asks once, and not at all as long as nothing is on it. It can't be changed while a game has it open, and states of a game from before don't fit it any more: they belong to the disk as it was. Images in the network
and packed ones are only read, floppy disks are made new with `mkdisk`, and real disks of an Amiga are only read, too.

## Flyback's home on a USB disk

`home set /usb/NAME` copies the folders `games`, `roms`, `saves`, `music`, `pictures` and `home` from the SD card to that disk, compares every file, and restarts Flyback. From then on these folders are those of
the disk: `/games` is the disk's, also in the list of games and over `sftp`. FAT32 and exFAT both do. On the card everything stays as it was, as `/card/games` and so on. The card still starts the
Raspberry Pi, and keeps the kernel, `config.txt`, the settings of the device and the keys. No game can be played while it copies.

**With its start Flyback looks for that disk, for 8 seconds, and what it takes then it keeps until the next start:**

- The disk is there: it is the home. It is known by a number that is on both, not by its name; another disk, also one that was somebody else's home, never takes its place.
- The disk isn't there: this time it is the card, with the games and states that are on it, and Flyback says so. What you save then stays on the card. If the disk comes later, it counts from the next start on.
- It is pulled out in the middle: its folders are gone until it is back, and nothing can be saved, on the card neither. It loses at most what was written last. `eject NAME` first is better; games have to be closed for that.

Nothing is ever merged: states of the card and those of the disk stay apart. `home` alone tells how it is. `home set card` goes back to the card as it was; the disk keeps everything, and `home set /usb/NAME` takes it again as it
is, without a copy. To fetch something from the other one: `cp /card/games/c64/new.d64 /games/c64`.

## To a PC and back

`scripts/disk-copy.py fetch ADDRESS /usb/NAME FOLDER` copies a USB disk to a computer over `sftp`, reads it a second time and compares every file by its checksum, in both directions; `back` does the same the other way,
onto an empty disk, and `check` only compares. The computer has to be paired. Then `home set /usb/NAME` takes the disk as it is. Images of hard disks are known by where they lie, so the script lets Flyback note them first (`home note`); without that
they wouldn't find their states after a copy.

## Starting without a card

`bootdisk /usb/NAME` copies the system from the SD card to a USB disk or stick: firmware, kernel, settings and apps. It asks before, compares every file, and erases and formats nothing.
Before the disk can be started from, everything is read again from the disk itself; one that doesn't keep what is written to it is refused.

- The disk has to be FAT32, `format` makes one of any size, with clusters of at most 32 KB. From exFAT a Raspberry Pi can't start. **One disk can be both**, Flyback's home and what it starts from: `home set /usb/NAME` first,
  then `bootdisk /usb/NAME`. A large disk with exFAT stays the home, and a small stick beside it has the system: leave both plugged in.
- **Or one disk with two partitions**, the best for a large one. It has files over 4 GB, and another computer it is plugged into has nothing to write where the system is, so pulling it out too early there can't hurt that.
  `format -t system -n T7 1` ERASES it and makes both; then `home set /usb/T7`, and after the restart `bootdisk /usb/FLYBACK-SYS`. Started from it, the small one is `/`, and the large one is Flyback's home and `/usb/T7`. Pulling it out
  always means both. So does `eject` when Flyback was started from the card; while it runs from the disk, `eject` is refused: switch off before you pull it out.
- Then switch off, take the card out, and switch on. Most Raspberry Pis look at the card first, so putting it back is the way back. Some look at USB first and start from the stick also with the card in; there
  pulling the stick out is the way back. `bootdisk` says which one yours is, or that it doesn't start from USB at all. Nothing in its bootloader is changed.
- While Flyback runs from the disk it doesn't touch the card. Settings and updates are those of the disk, an update is tried there and taken back if it fails, as on the card. SSH has to be paired anew.
  If something is paired by Bluetooth, `bootdisk` asks whether the pairings come along. They are keys, so *Leave them here* comes first: right for a disk that somebody else gets.
- So card and disk may have different versions. With the card in, `home` says whether the disk has a system, too, and whether it is another one.
- If the disk is the home, too, its games and states are the same either way: with the card as `/usb/NAME` and Flyback's home, without it as the only disk there is.
- Until the disk is found the picture is 480p60 over HDMI, on a CRT nothing: about a second longer than with a card.

## Storage in the network

`mount //nas/music` makes the share `music` of the computer `nas` the folder `/net/music`: NAS, Samba and Windows, with SMB 2.1 to 3.1.1. The first version of SMB isn't safe and isn't
spoken. The server is a name or an address, `//nas:4450/music` has another port.

- `mount //nas/music -u kim` asks for the password of `kim`; without `-u` it goes there as a guest. `mount //nas/music songs` calls the folder `/net/songs`.
- `mount` alone lists what is there and how it stands, `umount music` stores what was written and ends it.
- `ls`, `cp`, `mv`, `rm`, `find`, `df`, `run` and `sftp` work there as on a USB stick, and games in [their folders](games.md#where-they-go) on a share are in the list, too.
- A file that is copied there is called `NAME.new~` until all of it has arrived. If the connection is lost in the middle, the command says so, and nothing half done has the real name. The
  next one who wants something there makes a new connection by itself.
- After the first time that a share is there Flyback asks whether it shall come back after each start: "Not now" or "Keep it". It asks once for each share until the next start of Flyback, and
  never in a script, in `autoexec.sh` or for a single line over SSH.
- `mount -k music` says the same without a question: it comes back after each start, until `umount music`. The start doesn't wait for it.

**How safe that is.** With a password everything is signed: nobody on the way can change it, and a server that doesn't know the password is refused. It is encrypted only if the server
demands it (Samba: `server smb encrypt = required`); else whoever listens in the network can read the files, and try passwords against what they heard of the login: a long one is what helps. As a guest there are neither signatures nor
encryption. For a share that is kept, what opens the server lies in `/system/mounts` on the SD card: not the password itself, but a hash that does the same there. No command, app, `sftp` or `flyback mcp` gets to
read it, but it isn't encrypted: **whoever takes the card out has it.** So give Flyback a user of its own that may do nothing else on the server.

Not there: Kerberos and Windows domains, AES-256, links between servers (DFS). States and settings of games are never kept there.
