The Mega Drive {next}, called Genesis in America, runs at the rate it had: 49.70 pictures a second for European cartridges, 59.92 for all others. The tube follows, and nothing judders.

![Test picture with the limits of the Mega Drive](../machines/megadrive.webp "Our own test picture, with the dots and colours of the Mega Drive")

### What it needs

Games are MD, GEN, SMD or BIN files in `/games/md`, also in a .zip. The console itself needs no ROM.

### Keys

| Mega Drive | Controller | Keyboard |
|---|---|---|
| Cross | Cross | Arrows |
| A, B, C | the left, lowest and right button | the three keys at the lower left |
| X, Y, Z | left shoulder, upper button, right shoulder | `A`, `S`, `D` |
| Start, Mode | Start, Select | `Enter`, `Tab` |

Two can play. Each has six buttons; for the few games that are confused by that, set `controller` to `3 buttons` under *Settings*.

### The country

The cartridge says where it was sold, and the console follows. If it names several countries, Flyback takes America, or else Japan: 60 pictures a second, as most games were made for. *Settings*, then `region`, says otherwise, from the next reset on.

### The picture

The colour around the picture belongs to it: many games change it, and a bright one shines into the room. `border` set to `black` takes it away.

Some games switch between 320 and 256 dots a line. Both are as wide as on the real console, so the TV set notices nothing.

Single dots that flicker in a few games were there on the real console, too: they come whenever a game changes a colour while the beam is in the picture. `dots` set to `off` takes them away.

### The sound

The first consoles had a filter that makes them sound a little dull, and the music was written on them. `sound` set to `clean` leaves it out.

### What is missing

The Mega-CD, the 32X, cartridges that are plugged onto another one, the one game with a processor of its own for polygons, light guns, the mouse, and adapters for more than two players.
