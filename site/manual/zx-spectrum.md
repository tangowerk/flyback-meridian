The ZX Spectrum {next} has one chip for the picture and the keyboard, and it stops the processor whenever both want the same memory. Flyback counts each of these clocks, so pictures drawn into the border are where they belong. There are two models: the 48K of 1982, and the 128K of 1986 with a better sound.

![Test picture with the limits of the ZX Spectrum](../machines/spectrum.webp "Our own test picture, with the dots and colours of the ZX Spectrum")

### What it needs

The ROMs in `/roms/spectrum`:

- `48.rom`, 16384 bytes: always.
- `128.rom`, 32768 bytes: for games of the 128K. Two halves, `128-0.rom` and `128-1.rom`, will do as well.

The files `spectrum.zip` and `spec128.zip` of MAME work as they are.

Games are tapes (TAP, TZX) or snapshots (Z80, SNA) in `/games/spectrum`. A tape starts by itself.

### Keys

| Spectrum | Controller | Keyboard |
|---|---|---|
| Joystick | Cross or left stick | Arrows |
| Fire | A | the right `Ctrl` key |
| Enter, Space | Start, B | `Enter`, `Space` |
| 1, 2, 3, 4, 0 | X, Y, the shoulders, Select | the digits |
| Caps Shift | | `Shift` |
| Symbol Shift | | the left `Ctrl` key |
| Delete, Break | | `Backspace`, `Escape` |
| Stop or start the tape, rewind it | | `F1`, `F2` |

Signs such as `"` or `+` are typed as on your PC.

### The controller does nothing?

Most games ask for the joystick in their own menu. Choose *Kempston* there, or *Sinclair* if there is no Kempston. If that doesn't help, try another one under *Settings*, `joystick`, or type this and then `reset`:

```sh
option joystick cursor
```

### Loading as it was

Tapes load as fast as possible. To see the stripes and hear the noise, for some minutes:

```sh
option loading real
```

### The wrong model?

If `(128K)` is in the name of the file, it runs on a 128K. Otherwise choose it under *Settings*, `model`.

### BASIC

Type `spectrum` in the shell, or choose *ZX Spectrum* in the menu *Apps*.

As long as the cursor is a **K**, a key writes a whole word: `P` is `PRINT`, `J` is `LOAD`, `R` is `RUN`. This prints a 4:

1. Press `P`. The line begins with `PRINT`.
2. Type `2+2`.
3. Press `Enter`.

### What it can't do

It doesn't save to tape, and it has no disks. Later models than the 128K are missing.
