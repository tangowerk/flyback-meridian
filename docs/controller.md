# The buttons of a controller

Each button does what is usual on its machine, and can do something else: in one game, or in all games of a system. What you choose holds for both controllers.

## Choosing

1. While the game runs, open its menu (Guide, or Start and Select together; F12 on a keyboard) and choose *Controller...*
2. Press the button that you mean. A, B and the directions move and choose in the menu: go to them with the arrows and press A.
3. Choose what it shall do: a direction (*Up* on B to jump, for example), fire, a key of the machine, a button of the mouse, or *Nothing*. *Key ...* takes any key: press it on the keyboard.

*For* says whether that is for *this game* or for *all games* of the system; A, left and right change it. What is chosen for a game goes before what is chosen for all of them.
The last line sets all buttons back.

## Autofire

The first line on a button's page: held down, the button is pressed again and again, once every 2, 3, 5 or 10 pictures. The list shows the number beside the button, or
in narrow modes a line under what it does.

While you play, **Select held (Back or View on an Xbox controller), then A, B, X or Y** switches the autofire of that button on or off, and the screen says so. The game sees neither of the two. On a machine that has
a Select of its own, press it alone: it arrives when you let go, or after half a second.

## A PC

A PC has no joystick here. The arrows, the keypad and right Ctrl of a keyboard are its keys, and a controller presses keys, too: the arrows, Ctrl (A), Alt (B), Space (X), Enter (Y and Start),
Shift (LB), Tab (RB) and Esc (Select). The triggers are the mouse's buttons. On all other machines the arrows, the keypad and right Ctrl are the joystick.

## The files

Text in the folder `saves`, which can be changed on a PC: `C64/C64.CFG` for all games of the C64, `C64/1A837D82.CFG` for one of them, together with its settings. A line for each button
that was changed:

```
button-b up
button-x space
button-rb fire auto-3
button-y key-0a
```

The buttons are `up down left right a b x y lb rb lt rt select start l3 r3`. `key-` and two digits is any key by its USB usage (0a is G), `auto-` a number of pictures from 2 to 60.
Lines that Beam doesn't understand stay as they are.
