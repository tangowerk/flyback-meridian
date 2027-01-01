### Modes

Each machine has the signal of the original, with its own lines and its own refresh rate, and Flyback chooses it by itself. Two lines in the corner say which one it is now.

For everything else, *View*, *Mode* shows the list.

![The page Mode with the modes and their rates](../pictures/manual/mode.png)

A new mode is on trial for 15 seconds. Without your OK the old one comes back, so you can't lock yourself out.

| | |
|---|---|
| `240p`, `288p` | Few lines that stand still, as games had them |
| `480i`, `576i` | Twice as many lines, in two halves that take turns |
| The number behind it | 50 or 60 pictures a second |

### Place and size

No two TV sets are alike. *View*, *Geometry* moves the picture and changes its size.

![The page Geometry over a test image with a circle and steps at all four edges](../pictures/manual/geometry.png)

1. Move the picture with the arrows until the steps are equal all round.
2. Press OK to get to the size.
3. Change it until the circle is round. Without your OK it goes back after 15 seconds.

`0` sets everything back. Each mode has its own values, and they hold for everything on the screen.

In the shell:

```sh
geometry x 2 y -1       # 2 to the right, 1 up
geometry width -1.2     # a little narrower
```

### Test images

*View*, *Test images* has grids, bars and grey steps to set up a TV set.

### Facts about the picture

`Super` + `F1` shows a box with mode, rate and temperature, and how well a game keeps pace.

### Pull it down

As on an Amiga, the picture can be pulled down at its bar: hold the left mouse button on the bar and pull. What is behind it comes out. Over HDMI the bar stays where it is.
