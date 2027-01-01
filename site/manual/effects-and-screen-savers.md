### Screen savers

When nobody has pressed a key for ten minutes, the start screen comes back. Something else can come instead:

![Six screen savers: stars, plasma, bars, the name, lines, and the clock](../pictures/manual/savers.png)

| | |
|---|---|
| `intro` | The start screen, with its music |
| `black` | Nothing, which spares a tube most |
| `stars`, `plasma`, `bars`, `name`, `lines` | See above, all without sound |
| `clock` | The time, slowly on its way |
| `random` | Another one every five minutes |
| `off` | The shell stays |

Choose one under *View*, *Screen saver*, or:

```sh
set saver clock
set saver-after 20      # minutes
saver plasma            # show one now
```

The first key only ends it. It never comes over a game, a film or music.

### Effects over HDMI

On a flat display the graphics chip can make a game look as on a tube: *View*, *Effects* has tube, monitor, scanlines and soft, each with controls.

```sh
set effect tube
set effect off
```

A tube has all of that by itself, so with a TV set the effects are missing.
