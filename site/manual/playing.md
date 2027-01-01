### The controls

With a controller, each button does what is usual on its machine. Without one, the arrows are the joystick and the right `Ctrl` key is fire, and all other keys are those of the machine.

Mice work in games that want one. A controller's right stick is a mouse, too, with the triggers as buttons.

### Pause, and the menu

`Super` + `Space`, or Guide on a controller, stops the game and opens its menu.

![The menu of a game at the left edge, with the game beside it](../pictures/manual/column.png)

`Super` + `Escape` freezes the game and goes to the shell. The same keys go on.

### It goes on where you stopped

Flyback saves the state of a game every minute, when the menu opens, and when the game ends. Start it again, and you are where you were, even after a power cut.

To begin from the beginning, choose *Reset*. More in [States and rewind](states-and-rewind).

### The wrong joystick port?

Some C64 and Amiga games want the joystick in the other port. *Joystick in port 2* in the menu of the game changes it.

### Settings of a game

*Settings* in its menu, or `option` in the shell:

```sh
option              # what there is for this game
option floppy fast  # change one
reset               # most of them hold from the next reset on
```

### Less delay

A game shows what a button does only after two pictures or more: most of them were made like that. Flyback can take a part of that away:

```sh
option run-ahead 1
```

It shows the picture that will be there one picture later. With too much of it, figures jump, so begin with 1. Not for the PC and the Macintosh.

### Two players

The first controller that is plugged in is player 1, the next one player 2. See [Controllers](controllers).

### How well does it run?

`Super` + `F1` shows a box over the game. *Speed* should be as large as the number behind it, and *Late* and *Gaps* should be 0.

![A box over the picture with mode, speed, load and temperature](../pictures/manual/overlay.png)

### If a game crashes

Flyback ends it and says why in the shell. Everything else goes on. `Enter` starts the game again from its last state.
