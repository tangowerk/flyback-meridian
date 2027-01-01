![Test picture with the limits of the C64](../machines/c64.webp "Our own test picture, with the dots and colours of the C64")

### What it needs

| In `/roms/c64` | Size |
|---|---|
| `kernal.rom` | 8192 bytes |
| `basic.rom` | 8192 bytes |
| `chargen.rom` | 4096 bytes |
| `dos1541.rom`, only for disks | 16384 bytes |

Games are D64, PRG or CRT files in `/games/c64`.

### Exact to the clock

Processor, picture, sound and drive run cycle by cycle, 50.12 pictures a second. Effects that depend on single cycles work.

### Keys

| | |
|---|---|
| Arrows, right `Ctrl` | Joystick |
| `Escape` | RUN/STOP |
| `Page Up` | RESTORE |

The joystick is in port 2, where most games want it. If nothing moves, swap the ports in the menu of the game.

### Look inside

While a game is frozen, it is a folder:

```sh
ls /c64
/c64/video/border = 2       # a red border
```

### A modem

The C64 can call a BBS with a terminal program of its time: `option modem user-port`, then `reset`. See [Calling a BBS](calling-a-bbs).
