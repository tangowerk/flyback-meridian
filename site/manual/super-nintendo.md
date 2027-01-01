!!! note "Next release"
    The Super Nintendo isn't in version 0.3 yet.

![Test picture with the limits of the Super Nintendo](../machines/snes.webp "Our own test picture, with the dots and colours of the Super Nintendo")

### What it needs

Games are SFC or SMC files in `/games/snes`. The console itself needs no ROM.

### Keys

| SNES | Controller | Keyboard |
|---|---|---|
| Cross | Cross | Arrows |
| B, A, Y, X | the lowest, right, left and upper button | the three keys at the lower left are Y, B and A; `S` is X |
| L, R | Shoulders | `A`, `D` |
| Start, Select | the same | `Enter`, `Tab` |

The buttons lie as on the real controller, whatever is printed on yours.

### Chips in cartridges

SA-1, Super FX, CX4, S-DD1, SPC7110 and OBC1 work without a file.

DSP-1 to DSP-4, ST010 and ST011 need the program of the chip in `/roms/snes`, such as `dsp1.rom`. A game that misses one says which.

Games for the light guns and for five controllers don't find these. The adapter for Game Boy cartridges isn't there.

### The mouse

Set `mouse` to `socket 1` or `socket 2` under *Settings*, where the game wants it. Yours moves it.
