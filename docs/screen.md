# Screen, menu and sound

## The menu

One menu, drawn in two ways:

- **The bar** is at the top of the shell, for a keyboard and a mouse: Super+space, F1 or F2, or a click.
- **The column** is at the left edge, over whatever is on the screen, for a controller and for games: Guide, or Start and Select together, or the menu key of a remote. It opens in the shell and on the start screen, too, and over a game or an app
  Super+space opens it for everybody. The menus are the symbols at its edge. To the right one sees the game, which stands still, with the picture of its last state; where the picture is narrow there is only the column.

Only a mouse pushed on at the upper edge calls the bar over a game: there the picture can be pulled down.

| Menu | |
|---|---|
| *Flyback* | about, help, sound with test tones, what the controllers send, Bluetooth, USB disks, the network with its shares, the system (mode at the start, output, processor, keyboard, time zone, the kernel before), diagnostics, a lag test, whether `autoexec.sh` runs, restart, switch off |
| *File* | what can be done with the thing that has the focus, and with the folder |
| *Edit* | the keys of the editor, or of the line, and *Letters* to type with a controller |
| *View* | 40 or 80 columns, pulling the picture down, mode, [geometry](#place-and-size), with a PC's picture on the screen also *PC picture*, effects, test images, the [overlay](#the-overlay), whether a new mode is told, the [status line](shell.md#the-status-line), the [screen saver](#screen-savers) |
| *Apps* | games, files in [two panes](shell.md#in-two-panes), apps, a list of whom to call (`dial`), pictures from a PC, which apps may use the network, what is open: to go on with it or to end it |
| the program in front | go on, to the shell, states, back and fast forward, disks, its settings, its controller, joystick port, reset, end |

| | The bar | The column |
|---|---|---|
| another menu | left and right | left to the edge, there up and down; or LB and RB, Tab on a keyboard |
| in a menu | up and down, OK or A or Enter chooses, B or Back or Escape closes | the same |
| a keyboard | a letter goes to the next entry that begins with it | the same |
| a mouse | click twice, or hold the button and let it go on what you want | the same |

Digits open pages at once: after the menu key 0 is *Games*, 1 *Mode*, 2 *Geometry*, 3 *PC picture* (without one it only says what that is), 4 *Test images*, 5 *Sound*, 6 *Lag test*, 7 *Diagnostics*, 8 *System*, 9 *Effects*. In the menu of a game they are 1 *Go on*, 2 *Save state*, 3 *Load state*,
4 the joystick's port, 5 *Reset*, 6 *End*, 7 *Fast forward*, 8 *Back 10 seconds*, 9 *Disks*.

What ends in dots opens a page over the picture; Back leads to the menu again. `menu` in the shell names all pages, `menu sound` opens one, and whatever they do has a command, too. *Games* is a list: up and down, left and right or page up and down (LB and RB) for a
whole page, a letter on a keyboard jumps to it, 0 reads the card again. A mode is on trial for 15 seconds: without OK the old one comes back. In lists the digits jump. Volume and mute work any time. Settings are kept on the card, and stand as lines in [`/home/autoexec.sh`](shell.md#what-the-menu-writes-there).

*Letters* in the menu *Edit* is a small keyboard for a controller: the arrows and A type into the line of the shell, LB deletes, RB is a space, *Enter* runs the line. In the files it types a name into the box that asks for one.

## One output

The picture goes to a CRT or to a display over HDMI, never to both, and that is decided at each start. Menus, commands and senders only have the modes and settings of that one: geometry is for a CRT,
effects and where the sound goes are for HDMI.

- **By itself**: an adapter for a CRT is found by its resistors, which join the six pins of each colour. The Pi only looks, for a millisecond and before it makes any signal: no pin is driven. With an adapter
  it is the CRT, else HDMI.
- **Fixed**: *System*, *Output* in the menu, or a line in `config.txt`: `# output crt` or `# output hdmi`. It is for adapters that aren't found, and for a Pi that has an adapter and shall use HDMI. A device
  whose picture is dark now gets it back with that line, written on a PC.
- Another board that pulls all pins of the colours low looks just like an adapter with a TV set at it, so the Pi takes it for one. There, too, the line in `config.txt` settles it: with it the pins don't count.
- A line `# start MODE` fixes the output as well, as on older cards: that of the mode. *Output* in the menu takes it out.
- Not found are adapters with a video chip or buffers instead of resistors. RGB-Pi and others that have the colours on other pins (GPIO 20 to 25) show no right picture anyway.

## Modes

Over SCART there are 240p, 288p, 480i and 576i with 720 pixels a line, 240p and 288p with 256 and 320, and 240p with 384; and each imitated machine has [a signal of its own](games.md#the-picture). Over HDMI there are 480p60, 576p50, 720p50 and 720p60.
*View*, *Mode* changes it, or `mode 288p50` in the shell (`mode` alone shows all); `# start 480i60` in `config.txt` or *System*, *Start* in the menu, or `mode start 480i60`, says with which one Flyback begins.

When the mode has changed, two lines in the upper right corner say for three seconds which one it is now, whoever changed it: a game, an app, the menu, the shell or a PC.

```
720 x 576 interlaced
50 Hz  15.6 kHz  PAL
```

That is the picture's size, how often it (interlaced: each half of it) comes in a second, how many lines the TV set draws in a second, and which standard that is; signals of arcade boards are neither PAL nor NTSC. Over HDMI it is
the size and the rate. The time begins a second after the picture is there, as a tube needs a moment. Whoever goes from one open program to another is told each time, also if both have the same mode. A program that changes on and on by itself is told of once more when it has come to rest for four seconds. The menu, the volume and questions go first. *Tell a new mode* in the menu
*View* or `set show-mode off` switches it off.

A signal that could harm a TV set is refused, and each one is measured before it gets to the pins.

## Place and size

*View*, *Geometry* shows at once where the picture of this mode is and how large, with an image that shows how many percent the TV set hides:

| | the arrows | in the shell |
|---|---|---|
| **Place** | move the picture, until the image has equal steps all round | `geometry x 2 y -1`: 2 to the right, 1 up |
| **Size** | make it wider and narrower, higher and lower, until the circle is round | `geometry width -1.2 height 0.4`: percent of the standard's size |

- OK or A goes from one pair to the other; the marked one is that of the arrows. 0 sets it back to nothing, 5 shows the running picture instead of the image.
- Another size is another signal, so it is on trial for 15 seconds, on the page and from the shell: without OK the old one comes back. It has steps of about half a percent, and the nearest one is taken. If a picture gets no lower, make it narrower first.
- All of it is made in the signal, so it holds for everything on the screen: shell, games, apps and a PC's picture. Each mode has its own, and `geometry` in a script reads and sets them: `geometry` shows all four, `geometry x` one of them,
  `geometry 288p50 y 1` is for another mode (its size only while the picture has it, as somebody has to say yes).

**The picture of a PC** can have more, as the PC computes it: so many pixels that stay black at the left, the right, the top and the bottom, and bends that make its sides straight: pincushion, trapezoid, slant and bow. Nothing else on the screen has that. So *PC picture*
is only in the menu *View* while such a picture is there; `shape left 8 pincushion -3` sets the same at any time, for each mode. A small symbol at each value shows what it does; those of the bends turn round with a value below zero.

## The overlay

Super+F1 shows a box over whatever is on the screen: a game, an app, the shell, the start screen or a picture from a PC. It stays until Super+F1 comes again; a game goes on and keeps all its keys. *Overlay* in the menu *View*, `overlay` in
the shell and the key with the microphone on a remote do the same. After a restart it is off.

```
576i50           SCART
720x576i PAL  50.00 Hz
Lines       15.625 kHz
Place            +2 -1
Speed     50.0 of 50.0
fps                 25
Load       34% top 41%
Late, 10 s           0
Gaps, 10 s           0
Chip     52 C 1500 MHz
```

| | |
|---|---|
| the first two lines | the mode and where it goes, its size, and how often the picture (interlaced: each half of it) really comes, measured in the last second |
| *Lines* | how many the TV set draws in a second |
| *Place*, *Size*, and with a PC's picture *Black*, *Pincushion* ... | what [*Geometry* and *PC picture*](#place-and-size) have for this mode; a size of 0 and whatever else is 0 is left out. Over HDMI there is the *Effect* instead |
| *Speed* | pictures that the machine makes in a second, and how many it should. Less than that, and the game is too slow |
| *fps* | how many different pictures a second are on the screen. A machine always makes 50 or 60, but a game that only moves every second time has 25 or 30, and one that waits for a key 0 |
| *Load* | how much of its time the machine needs for its pictures, and how much of the time for one the longest of the last ten seconds took |
| *Late*, *Gaps* | in the last ten seconds: pictures that came too late, so that the one before stayed, and holes in the sound |
| *Chip* | how warm and how fast the processor is; below it why, if the firmware has slowed it down |

With a picture from a PC *fps* is how many come in a second, *Skipped* those that there was no room for, and *Repeated* how often the last one stayed, which is as it should be when nothing moves there.

## Effects

Over HDMI the Pi's graphics chip can make a game look as on a tube: *View*, *Effects* has tube, monitor, scanlines and soft, each with controls, and `set effect off` is without any. A tube has all of that by itself, so there they are missing.

## Sound

The sound comes out of the Pi's jack. With a picture over HDMI the sound comes out of the display and of the jack at the same time. `set sound-out jack` or `hdmi` (or *Goes to* on the page *Sound*) leaves one of them, `both` is as usual. With
`hdmi` the jack is only silent while the sound really goes there: with a display that takes none, it comes out of the jack as before. With a CRT it is always the jack, and there is no such setting. A display that says nothing about itself gets sound only
with `hdmi`. [hdmi-sound.md](hdmi-sound.md) tells how to try it.

**What Flyback itself sounds like.** Something that happens can be heard: a game or an app that crashes explodes, a USB disk and a controller say that they come and go, a command that fails and one that was at work for more
than ten seconds and is done now have a sound, and so have a recording that ends, a lost disk or share, a controller's battery that is nearly empty, the start and switching off. All of it is computed, there are no recordings.

- *System* on the page *Sound*, or `set system-sound off`, `quiet` or `normal`, says how loud they are. The volume and mute hold for them, too.
- `sound` shows them all, and OK plays one; `sound crash` plays that one, `sound all` one after the other. `sound left`, `right` and `both` are test tones, `sound sweep` goes from the lowest to the highest.
- While a game or music plays only what matters is heard: a crash, a lost disk or share, an empty battery, switching off. Several of the same in a row are one, and what is plugged in when Flyback starts says nothing.

**A terminal of the 70s.** Whatever is written on the screen comes in at 300 baud, thirty letters a second, and each letter ticks quietly, as does each key: what the shell answers, and what programs show that fill the screen (a text
adventure, `less`, `edit`, `vi`, `mc`, `irc`, a call to another computer).

- Any key, button or turn of the wheel shows the rest at once, and does what it does besides. A full screen takes about a minute at 300 baud. `baud off` ends it for good, `baud 4800` is faster, and any number up to 115200 will do. The shell says so once on each card.
- The letters sound as you like them: `tick beep` is a clear tone as from a Morse key, `tick click` a relay, `tick tick` the usual one and `tick off` none. `tick volume 60` is louder (20 is usual, up to 100), `tick pitch 2000` higher
  (in Hz, 1200 is usual), and `tick beep volume 40 pitch 800` says all of it. Each of them plays a few letters at once. All of it is on the page *Terminal* in the menu *View*, too.
- Only what is new has to come: a text that moves up is there, but for its new line, and so are colours. What you type is there at once. If a program shows something else before all of it has come, it goes on with that: `top` is never behind.
- Only the picture is slow. Commands, scripts and pipes are as fast as ever, and so is everything from elsewhere: SSH, SFTP, MCP. Whoever works over SSH doesn't wait, and then the screen of the device doesn't either. Questions are there at once,
  and a call with a speed of its own (`telnet -b 2400`) has that one.
- It is silent while a game or music sounds, and with `system-sound off`.

## Screen savers

When nobody has pressed a key for ten minutes, the start screen comes back with its music. Something else can come instead, all of it silent and computed for each picture:

| | |
|---|---|
| `intro` | the start screen, the usual one |
| `black` | nothing, which spares a tube most |
| `stars` | a flight between stars |
| `plasma` | colours that flow into each other |
| `bars` | bars of copper that swing over the whole picture |
| `name` | Flyback's name, which bounces off the edges |
| `lines` | bodies of glowing lines, as on a vector screen |
| `clock` | the time, slowly on its way; without a time set it is one with nothing to say |
| `random` | one of those that move, and another one every five minutes |
| `off` | none, the shell stays |

- *Screen saver* in the menu *View* chooses it and says after how many minutes it comes; *Show it now* shows it at once. In the shell that is `set saver plasma`, `set saver-after 20` (1 to 600 minutes) and `saver`; `saver clock` shows that one without choosing it. Both settings stay, and scripts may
  set them, too.
- The first key, button or move of the mouse only ends it and does nothing else.
- It never comes over a game, a film, music or another app that has the screen, over an open menu, a command that is at work, a question that waits for its answer, or a recording, and not while somebody looks at the screen from elsewhere ([MCP](mcp.md)). A connection
  over SSH in which nobody types doesn't keep it away.
- Nothing stays at one place for long, and each of them comes out of black and goes back there.
