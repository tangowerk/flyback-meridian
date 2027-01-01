Most settings are on the pages of the menu. Each one is kept by itself and is there again after the next start.

### The ones you need first

| | In the menu | In the shell |
|---|---|---|
| Volume | *Flyback*, *Sound* | `volume 60` |
| Keyboard | *Flyback*, *System* | `keyboard German` |
| Time zone | *Flyback*, *System* | `zone cet`, `zone uk`, `zone +5:30` |
| Large or small text | *View* | `columns 40`, `columns 80` |
| Screen saver | *View*, *Screen saver* | `set saver clock` |
| Speed of the text | *View*, *Terminal* | `baud off` |

![The page System with start, output, processor, keyboard and time zone](../pictures/manual/system.png)

`set` shows all of them, and `help set` says more.

### For one game alone

A game can have its own settings: *Settings* in its menu, or `option` in the shell. See [Playing](playing).

### How fast the processor runs

*Flyback*, *System*, *Processor*. 1800 MHz are normal for a Raspberry Pi 4 B from revision 1.4 on, and overclocked on older ones. Flyback tries a new speed for a minute first.

### Settings in a file

What you set in the menu also gets into `/home/autoexec.sh` {next}, as the line that you could have typed. These lines have a part of their own:

```sh
# --- settings from the menu ---
# Flyback changes the lines of this part when you set something in the menu.
# Your own lines go below it: they run later and win.
volume 40
# --- end of the menu's settings ---
```

So you can read them, change them, and take them to another card. Passwords are never there. Whatever else is in the file stays as you wrote it, see [Scripts and autoexec.sh](scripts-and-autoexec-sh).

If a setting comes back with every start, a line of your own says something else. A message names that line when you change the setting in the menu.
