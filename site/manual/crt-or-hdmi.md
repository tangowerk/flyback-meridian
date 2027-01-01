The picture goes to a TV set over SCART or to a display over HDMI, never to both. Flyback decides that at each start.

### By itself

If there is a SCART adapter on the pins, it is the TV set. Otherwise it is HDMI, at the port next to USB-C.

### Say it yourself

In the menu: *Flyback*, *System*, *Output*. The device restarts.

If the screen is dark, put the card into a PC and write one of these lines into `config.txt`:

| | |
|---|---|
| `# output crt` | The TV set, whatever is on the pins |
| `# output hdmi` | HDMI, also with an adapter on the pins |
| `# start 480i60` | Begin with this mode: for a TV set that only takes 60 Hz |

The `#` belongs to the line.

### What is different

| | CRT | HDMI |
|---|---|---|
| Signal of a game | lines and refresh rate of its machine | 480p60, 576p50, 720p50 or 720p60 |
| Geometry | yes | no |
| Effects | not needed | tube, monitor, scanlines, soft |
| Sound | jack | display and jack |
| Pull the picture down | yes | no |

### Is it safe for my TV set?

A signal that could harm a TV set is refused, and each one is measured before it gets to the pins.
