A state is a photograph of the whole machine: memory, disks and picture. Flyback goes back to it exactly.

![A line of time: rewind reaches back about a minute, the automatic state is at most a minute old, and eight places keep what you save yourself](draw:states)

### The state that Flyback keeps

It is saved every minute, when the menu opens, and when the game ends. You don't have to do anything for it.

### Eight places of your own

*Save state* and *Load state* in the menu of the game, or in the shell:

```sh
save 1
load 1
```

![The page Load state with eight places](../pictures/manual/load.png)

Loaded the wrong one? *Undo* at the end of the page *Load state* takes back the last loading, and also a reset.

### Back in time

Hold `Super` + `Page Up`, or Select and the left trigger. The game runs backwards, and goes on from where you let go.

| | How far |
|---|---|
| C64, Atari 2600, ZX Spectrum | minutes |
| Amiga, Neo Geo, Super Nintendo, Mega Drive | about a minute |
| Vectrex | 40 seconds or more |
| PC, Amiga with a hard disk | not possible |

*Back 10 seconds* in the menu, or `rewind` in the shell, is one step.

### Faster than time

Hold `Super` + `Page Down`, or Select and the right trigger, to skip what takes long. `Super` + `End` keeps it fast until you press it again.

### What belongs to a state

What a game writes to its disk, such as high scores, is part of its state. The file of the disk itself is never changed.

Hard disks are different: their image is written. A state brings back the hard disk of its time, and what was written after it is gone then.

### Keep them safe

All states are in `/saves`. To keep them, copy that folder:

```sh
cp -r /saves /usb/STICK
```
