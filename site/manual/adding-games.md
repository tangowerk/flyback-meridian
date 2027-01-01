A game is a file in the folder of its machine. Flyback finds it there by itself.

### Where each machine looks

| Machine | Games | Folder | System ROMs |
|---|---|---|---|
| C64 | D64, PRG, CRT | `/games/c64` | `/roms/c64` |
| Amiga | ADF, SCP, IPF, HDF | `/games/amiga` | `/roms/amiga` |
| NES | NES | `/games/nes` | none |
| Super Nintendo {next} | SFC, SMC | `/games/snes` | none |
| Mega Drive {next} | MD, GEN, SMD, BIN | `/games/megadrive` | none |
| Atari 2600 {next} | A26, BIN | `/games/a2600` | none |
| ZX Spectrum {next} | TAP, TZX, Z80, SNA | `/games/spectrum` | `/roms/spectrum` |
| Neo Geo | a `.zip` for each game | `/games/neogeo` | `/roms/neogeo` |
| Vectrex | VEC, BIN, GAM | `/games/vectrex` | `/roms/vectrex` |
| Macintosh | IMG, HDA; ISO, TOAST, CDR for CDs | `/games/mac` | `/roms/mac` |
| DOS PC | IMG | `/games/pc` | `/roms/pc` |
| Text adventures | Z1 to Z5, Z7, Z8, DAT | `/games/story` | none |

Folders in these folders are fine. Which ROMs a machine needs is in its own chapter.

### Bring them over

There are three ways:

- **From a PC**, over the network: `scp game.nes ADDRESS:/games/nes/`. The PC has to be paired once, see [Copying files from a PC](copying-files-from-a-pc).
- **On a USB stick** with the same folders on it. Its games are in the list at once, without copying. See [USB disks](usb-disks).
- **With the card in a PC.** Do this after the first start: before it there is only room for about 16 MB.

![Three ways for a game: over the network, on a USB stick, or with the card in a PC](draw:ways)

### Start them

*Games* in the menu *Apps* shows the list.

![The list of games](../pictures/manual/games.png)

Up and down go through it, left and right turn a whole page, and a letter jumps. `0` reads the card again.

In the shell, the beginning of the name is enough:

```sh
run light
```

### Games in a .zip

A game may stay in its `.zip`. Its states and settings are kept as with any other file.

If there are several games in one, `ls NAME.zip/` lists them, and `run NAME.zip/GAME` starts one.

Images of hard disks are written while the machine runs, so take them out first: `unzip NAME.zip`.

### Several disks

Disks whose names differ only in their number become one game:

```
Quiet Orbit (Disk 1 of 2).d64
Quiet Orbit (Disk 2 of 2).d64
```
