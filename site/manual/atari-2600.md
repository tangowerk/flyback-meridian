The Atari 2600 {next} has no memory for a picture: its program makes each line while the beam draws it. So Flyback follows the clock of its colours, 228 steps for each line.

![Test picture with the limits of the Atari 2600](../machines/atari2600.webp "Our own test picture, with the dots and colours of the Atari 2600")

### What it needs

Nothing but games: A26 or BIN files in `/games/a2600`.

Most games stand still until you press Reset: `F2`, or Start on a controller.

### Keys

| Console | Controller | Keyboard |
|---|---|---|
| Joystick | Cross or left stick | Arrows |
| Fire | any of the four buttons | the right `Ctrl` key |
| Reset | Start | `F2` or `Enter` |
| Select | Select | `F1` or `Tab` |
| Colour, black and white | | `F3`, `F4` |
| Left difficulty, A and B | | `F5`, `F6` |
| Right difficulty, A and B | | `F7`, `F8` |

### Paddles

Turn them with the mouse, or with the left stick of a controller. Flyback sees what a game wants to have. If it is wrong, choose *Settings*, `controllers`, or type this and then `reset`:

```sh
option controllers paddles
```

`paddle-speed` says how far a paddle turns. Keypads and driving wheels work, too.

### Wrong colours?

Set `region` under *Settings* to `ntsc`, `pal` or `secam`. By itself Flyback goes by the number of lines, and by the country in the name of the file.

### What it can't do

Games from cassette, for the Supercharger, don't run, and neither do cartridges with a processor of their own. Flyback says so when you start one.
