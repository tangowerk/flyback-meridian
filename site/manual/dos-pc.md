![Test picture with the limits of a PC with VGA](../machines/pc.webp "Our own test picture, with the dots and colours of VGA")

A 486 with 16 MB, VGA, a Sound Blaster 16 and one hard disk.

### What it needs

**A DOS.** Put the image of a hard disk with DOS into `/roms/pc`: 32 to 500 MB, FAT16. [FreeDOS](https://www.freedos.org) is free. Install it in an emulator on your PC: [A hard disk for DOS](a-hard-disk-for-dos).

### Make a game ready

A game comes as a folder or a `.zip`. Flyback makes a hard disk of it that starts the game by itself:

```sh
hdimage cave.zip
run cave
```

If there are several programs in it, Flyback asks which one. `hdimage -r play cave.zip` names it.

### Keys

The keyboard is the PC's, and a USB mouse its mouse. There is no joystick: a controller presses keys.

| Controller | Key |
|---|---|
| Cross | Arrows |
| A, B, X, Y | `Ctrl`, `Alt`, `Space`, `Enter` |
| LB, RB | `Shift`, `Tab` |
| Select, Start | `Escape`, `Enter` |
| Triggers | the buttons of the mouse |

### A game is too fast

Old games run as fast as the processor. Set `speed` to `286` or `386` under *Settings*, then reset.

### A game waits in its title picture

It may wait for a click of the mouse. DOS needs a mouse driver for that, in the `AUTOEXEC.BAT` of the image in `/roms/pc`.

### A game wants EMS

Load a memory manager such as EMM386 or JEMM386 in the `CONFIG.SYS` of that image.

### The sound has gaps

A few games are too much for the Pi at full speed. Set `speed` to `486`.

### Many colours

Pictures of up to 640 by 480 with 256 colours by VESA work {next}. Larger ones and more colours don't.
