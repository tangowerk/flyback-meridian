The PC starts from the image of a hard disk, and has no floppy drive and no CD. So DOS has to be on an image already when it comes to Flyback.

### Bring DOS once

1. On your computer, install DOS in an emulator there, onto a disk of 32 to 500 MB with FAT16. [FreeDOS](https://www.freedos.org) is free. Put no games on it.
2. The image has to be a raw one, with the ending `.img`.
3. Copy it to Flyback: `scp dos.img ADDRESS:/roms/pc/`. The computer has to be [paired](copying-files-from-a-pc). A stick does it, too: `cp /usb/NAME/dos.img /roms/pc`.

### A disk for a game

```sh
hdimage cave.zip
run cave
```

`hdimage` takes DOS from `/roms/pc` and the game from a folder or a `.zip`, and makes `/games/pc/cave.img`. The game starts by itself. `hdimage -r play cave.zip` names the program, and `-s 100M` the size.

### DOS alone

To work in DOS, take a copy. What you write there stays on it:

```sh
cp /roms/pc/dos.img /games/pc/dos.img
run dos
```

### An empty disk

`mkdisk -s 200M -n GAMES empty.img` makes one with FAT16, but without DOS: nothing starts from it. That is for an emulator elsewhere, where DOS comes from its floppy: `SYS C:` puts it there.

### If it doesn't start

- **"a PC needs DOS":** `ls /roms/pc` shows whether the image is there. If there are several, `hdimage -d` names the right one.
- **It has to be FAT16**, in the first 504 MB for an old DOS. `part show /roms/pc/dos.img` shows what it has.
- **It waits in its title picture.** It may want a mouse: [DOS PC](dos-pc#a-game-waits-in-its-title-picture)
