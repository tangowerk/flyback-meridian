![Test picture with the limits of the Macintosh](../machines/quadra.webp "Our own test picture, with the dots and colours of the Macintosh")

A Quadra 800: the fastest Macintosh with a processor of the 68k family.

### What it needs

- A Raspberry Pi with 2 GB or more.
- The ROM of a Quadra 800 in `/roms/mac`, 1 MB, for example as `quadra800.rom`.
- The image of a hard disk in `/games/mac`, as IMG or HDA.

System 7.1 to Mac OS 8.1 run on it. No system is included.

### Put a system on an empty disk

1. Make a folder, and an empty disk in it: `mkdisk -s 500M /games/mac/os/disk.img` {next}{old}, before that `mkdisk /games/mac/os/disk.img 500M`{/old}.
2. Copy the image of the system's CD beside it, as ISO, TOAST or CDR.
3. Start `disk.img`. As long as nothing is on the disk, the Macintosh starts from the CD.
4. Prepare the disk with *Drive Setup* or *HD SC Setup*, then install the system.

Up to four CDs beside the disk are on the desktop. So put the CD of a game into the same folder.

### Keys

| | |
|---|---|
| The key with the window, right `Ctrl` | Command |
| `Alt` | Option |

### Switch it off properly

Choose *Shut Down* or *Restart* in the menu *Special*, as on the real one. `Ctrl` + `Alt` + `Del` is the switch at the back.

### Settings worth a look

| | |
|---|---|
| `memory` | `16m`, `32m` or `64m` |
| `speed` | `double` is the usual one, `half` and `quarter` are for old games |
| `start` | `cd`: start from the CD |
| `picture` | `soft`: thin lines flicker less on a TV set |
