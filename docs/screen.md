# Screen, menu and sound

## The menu bar

It is always there at the top of the shell, and over a game or the picture of a PC when somebody calls it: with the menu key (F12, in the shell also F1 and F2, Guide on a controller) or with a mouse
that is pushed on at the upper edge. A game stands still as long.

| Menu | |
|---|---|
| *Beam* | about, help, sound with test tones, USB disks, what the controllers send, diagnostics, a lag test, the system (mode at the start, output, processor, the kernel before), whether `autoexec.sh` runs, restart |
| *File* | what can be done with the thing that has the focus, and with the folder |
| *Edit* | the keys of the editor, or of the line |
| *View* | 40 or 80 columns, pulling the picture down, mode, geometry, shape, effects, test images, whether a new mode is told |
| *Apps* | games, apps, a list of whom to call (`dial`), pictures from a PC, which apps may use the network, what else is open |
| the program in front | go on, states, joystick port, reset, end, fast forward and back, disks, its settings, its controller |

Left and right go through the menus, up and down through one of them, OK or Enter chooses, Back or Escape closes, a letter goes to the next entry that begins with it. With a mouse: click twice, or hold the button and let it go on what you want.
Digits open pages at once: after the menu key 0 is *Games*, 1 *Mode*, 2 *Geometry*, 3 *Shape*, 4 *Test images*, 5 *Sound*, 6 *Lag test*, 7 *Diagnostics*, 8 *System*, 9 *Effects*, and in the menu of a game the entry with that number.

What ends in dots opens a page over the picture; Back leads to the menu again. *Games* is a list: up and down, left and right or page up and down for a whole page, a letter on a keyboard
jumps to it, 0 reads the card again. A mode is on trial for 15 seconds: without OK the old one comes back. *Geometry* moves and
stretches the picture, with an image that shows how many percent the TV set hides; *Shape* straightens its sides. In lists the digits jump. Volume and mute work any time. Settings are kept on the card.

## One output

The picture goes to a CRT or to a display over HDMI, never to both, and that is decided at each start. Menus, commands and senders only have the modes and settings of that one: geometry and shape are for a CRT,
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
*View*, *Mode* changes it; `# start 480i60` in `config.txt` or *System*, *Start* in the menu says with which one Beam begins.

When the mode has changed, two lines in the upper right corner say for three seconds which one it is now, whoever changed it: a game, an app, the menu, the shell or a PC.

```
720 x 576 interlaced
50 Hz  15.6 kHz  PAL
```

That is the picture's size, how often it (interlaced: each half of it) comes in a second, how many lines the TV set draws in a second, and which standard that is; signals of arcade boards are neither PAL nor NTSC. Over HDMI it is
the size and the rate. The time begins a second after the picture is there, as a tube needs a moment. A program that changes fast is told of once, when it has come to rest for four seconds. The menu, the volume and questions go first. *Tell a new mode* in the menu
*View* or `set show-mode off` switches it off.

A signal that could harm a TV set is refused, and each one is measured before it gets to the pins.

## Effects

Over HDMI the Pi's graphics chip can make a game look as on a tube: *View*, *Effects* has tube, monitor, scanlines and soft, each with controls, and `set effect 0` is without any. A tube has all of that by itself, so there they are missing.

## Sound

The sound comes out of the Pi's jack. With a picture over HDMI the sound comes out of the display and of the jack at the same time. `set sound-out jack` or `hdmi` (or *Goes to* on the page *Sound*) leaves one of them, `both` is as usual. With
`hdmi` the jack is only silent while the sound really goes there: with a display that takes none, it comes out of the jack as before. With a CRT it is always the jack, and there is no such setting. A display that says nothing about itself gets sound only
with `hdmi`. [hdmi-sound.md](hdmi-sound.md) tells how to try it.

**What Beam itself sounds like.** Something that happens can be heard: a game or an app that crashes explodes, a USB disk and a controller say that they come and go, a command that fails and one that was at work for more
than ten seconds and is done now have a sound, and so have a recording that ends, a lost disk or share, a controller's battery that is nearly empty, the start and switching off. All of it is computed, there are no recordings.

- *Beam itself* on the page *Sound*, or `set system-sound off`, `quiet` or `normal`, says how loud they are. The volume and mute hold for them, too.
- `sound` shows them all, and OK plays one; `sound crash` plays that one, `sound all` one after the other.
- While a game or music plays only what matters is heard: a crash, a lost disk or share, an empty battery, switching off. Several of the same in a row are one, and what is plugged in when Beam starts says nothing.

**A terminal of the 70s.** What the shell answers comes in at 300 baud, thirty letters a second, and each letter ticks quietly, as does each key.

- Any key, button or turn of the wheel shows the rest at once. `baud off` ends it for good, as does *Terminal* on the page *Sound*; `baud 1200`, `2400` and `9600` are faster. The shell says so once on each card.
- Only the picture is slow. Commands, scripts and pipes are as fast as ever, and so is everything from elsewhere: SSH, SFTP, MCP. What fills the screen (`less`, `edit`, `vi`, `top`, a text adventure, a call to another computer) and every question are there at once.
- It is silent while a game or music sounds, and with `system-sound off`.
