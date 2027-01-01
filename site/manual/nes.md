![Test picture with the limits of the NES](../machines/nes.webp "Our own test picture, with the dots and colours of the NES")

### What it needs

Nothing but games: NES files in `/games/nes`.

### Keys

| NES | Controller | Keyboard |
|---|---|---|
| Cross | Cross or left stick | Arrows |
| A | the right button | `X` or `Space` |
| B | the lowest button | the key left of `X` |
| Start | Start | `Enter` |
| Select | Select | `Tab` |

### Europe or America

A game with `(Europe)` in its name runs on a PAL console with 50 pictures a second, all others with 60. If one is wrong, set `region` under *Settings*.

If your TV set takes no 60 Hz, see [Modes and geometry](modes-and-geometry).

### Settings worth a look

| | |
|---|---|
| `palette` | `neutral` or `warm` colours |
| `overscan` | Hides the edges that a TV set of the time didn't show |
| `sprite-limit` | `off`: figures flicker less |
| `sound` | `famicom` has deeper basses |
| `zapper` | `on`: the light gun, moved with the mouse |

### Exact to the clock

It runs cycle by cycle and knows 78 kinds of cartridges. What a cartridge keeps with its battery is kept with the states.
