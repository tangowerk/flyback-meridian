# Controllers

By cable, some also without, one or two of them, of any kinds. Each button does what is usual on its machine, and can do something else: in one game, or in all games of a system.
What you choose holds for both controllers.

## Two players

The first controller that is plugged in is player 1, the next one player 2. Both work the menu: Guide, or Start and Select together, opens it at the left edge; the arrows, A and B, and LB and RB for the menu before and after. [More about it](screen.md#the-menu).
Files are copied, moved and deleted with a controller in [`mc`](shell.md#in-two-panes): X marks, Y is its menu, the shoulders change the side.

Who is pulled out and put back has the old place again, also when both were out and come back in the other order. Two of the same kind are told apart by their sockets.
After a minute the place is forgotten: whoever is plugged in then gets the first one that is free. A third controller has no place until one of the two is pulled out and a button is
pressed on the third.

| Machine | Player 1 | Player 2 |
|---|---|---|
| C64 | port 2, where most games want it | port 1 |
| Amiga | port 2 | port 1, which is the mouse's, too: whoever was used last has it |
| NES | the first socket | the second one, where a game for the light gun has the gun |
| Super Nintendo | the first socket | the second one. Where the mouse is, the controller of player 1 has the other one |
| Mega Drive | the first socket | the second one |
| Vectrex | the first socket | the second one |
| Atari 2600 | the left socket; with paddles the first one of a pair | the right socket; the second paddle |
| ZX Spectrum | Kempston for a game that asks for it, or else Sinclair's first one, the keys 6 to 0 | Sinclair's second one, the keys 1 to 5; beside a Kempston the first one |
| PC | presses keys, see below | presses the same keys |

*Joystick in port 2*, or *You are player 1* where there are no numbered ports, in the menu of a game swaps the two, for games that want it the other way round. It is for this
game, also after a reset or when a state of it is loaded; a game that is started has the ports as in the table. The arrows and right Ctrl of a keyboard are player 1.

## Which ones work

Buttons count by their place, not by their letter: the lowest of the four is A here, also where B is printed on it.

| Controller | How | Tried with a real one |
|---|---|---|
| Xbox Series | its own protocol | **yes** |
| Xbox One | the same protocol | no |
| Xbox 360 by cable | its own protocol | no |
| PlayStation 4 and 5 (DualShock 4, DualSense) | as it describes itself; without lights and touchpad | no |
| Nintendo Switch Pro | is greeted first, then its own reports; the lights show the player. The middle of the sticks is the usual one, not the one measured in the factory | no |
| Others made for the Switch, by cable | as they describe themselves | no |
| 8BitDo NEOGEO Wireless Controller, with its receiver for 2.4 GHz | as an Xbox 360 controller | **yes** |
| Other 8BitDo | switch at X: as an Xbox 360 controller, at S: as a Switch Pro, at D: as it describes itself, with the buttons by a table | no |
| Cheap ones like a Super Nintendo's (0079:0011, 081f:e401 and others) | as they describe themselves, with the buttons by a table | no |
| Adapters for two old controllers | the second one has its place when a button on it is pressed | no |
| Any other gamepad or joystick for a PC | as it describes itself; buttons may be in the wrong places | no |

"No" means: only made-up reports, built after public descriptions of the real ones, were read (`crates/usb/tests/makers.rs`), and made-up devices for some of them were
plugged into an emulated computer (`scripts/usb-qemu-test.py two alike broken`). If yours does something else, the log says what it sent (`usb: ... controller sent ...`).

**Controllers by radio with a receiver in a USB socket** need some distance to disks with USB 3: these disturb just the 2.4 GHz that the receivers use. With the receiver in a
socket of the Pi, beside an SSD, the 8BitDo was gone after half a minute to a minute, again and again, in the black sockets, too; in a hub at the end of its cable it stayed. An extension cable
does the same. Flyback's warning about the current of all devices counts what they say that they may take, and many receivers say 500 mA without needing them.

Not at all: the PlayStation 3's controller, the Xbox 360's receiver, and other receivers that don't behave as one of these.

## Without a cable

Nothing has to be typed: *Bluetooth* in the menu *Flyback* switches it on, pairs, and forgets a device again. In the shell it is `bluetooth`.

By Bluetooth: the Xbox controllers since 2021 with their current firmware (tried with one of the Xbox Series X|S: all buttons and sticks, also in a game, and it comes back by itself after a restart or after it was switched off), those of the PlayStation 4 and 5, of the Switch and most of 8BitDo
(**not tried with real ones yet**), Apple's Magic Keyboard with Touch ID (tried), and other keyboards and mice of both kinds of Bluetooth (**not tried with real ones yet**, either). Six devices can be connected at once. No lights, no rumble, no gyroscope.

1. The radio's chip wants a file of its maker. Flyback's image has it, updates don't bring it. If your card doesn't have `/system/firmware/BCM4345C0.hcd`: put it there, from
   [Raspberry Pi's collection](https://github.com/RPi-Distro/bluez-firmware/tree/pios/trixie/debian/firmware/broadcom). It is for the chip on the Raspberry Pi, and only for that.
2. `bluetooth pair`, and hold the small button of the controller until its light blinks fast (PlayStation: Share or Create together with the PS button). Flyback shows what calls; choose yours.
   For a keyboard Flyback shows six digits: type them on it, then Enter.
   If it says that the device doesn't answer: take the power from it for 10 seconds (battery out, cable off), hold the button again until the light blinks fast, and try once more. An Xbox controller needed that after Flyback had lost its pairing.
3. From then on it comes back by itself when it is switched on or a key is pressed. `bluetooth` shows those that are paired, `bluetooth remove 1` ends it for the first. `pads` shows how good the radio is, see [below](#trying-one).
   Behind what is connected stands how full its battery is (`battery 80 %`, or `medium`), if it says so and Flyback knows how to read it: some say it only when it changes. Tried with an Xbox controller by Bluetooth, no other one yet.

`bluetooth off` switches the radio off, as it is from the start. The pairings are on the card in `/system/bluetooth`, which the shell doesn't show: whoever has that file could pretend to be the controller, or read what a keyboard types.
`bootdisk` asks whether they come along to a disk that Flyback is to start from.
What was paired with something else in between has to be paired again. A keyboard that is still paired with a computer goes there first: switch Bluetooth off on the computer meanwhile.

A keyboard is only paired with the digits typed on it, and keys only count on an encrypted connection with a full key. Whatever was paired without digits can play and point, but not type.
With most keyboards the two radios make their key from the digits, or check it with them: then nobody can sit in between. Some say of themselves that they have no keys for that, among them Apple's Magic Keyboard.
With those the connection is made first, and Flyback then waits for the digits as ordinary keys; until they are right nothing else hears them, and after wrong ones or 40 seconds the keyboard is forgotten again.
That shows that the keyboard in your hands is the one that is connected. It is weaker, though: somebody nearby with the right equipment who sits in between **while you pair** and passes everything on wouldn't be noticed, and could read what is typed from then on.
Whoever comes later finds a connection that is encrypted already. A keyboard that says it has keys for a code has to use them.
Apple's keyboards in the ISO form (with a key between the left shift and the first letter) name that key and the one left of 1 the wrong way round; Flyback puts it right, also by cable. One that doesn't say its form counts as ISO with any layout but the US one.
Flyback can't be found by others, and only devices that are paired get an answer.

## Trying one

*Controllers...* in the menu *Flyback*, or `pads` in the shell, shows live what they send, also while a game stands still behind it. One has the whole page, two are side by side.

- A button is lit as long as it is held, with the number of times it was pressed since the page was opened: press one 20 times, and it says 20 if none was lost and none counted twice. `#18` is a button that Flyback has no name for.
- The sticks are dots in their circles, with their way in percent. The marks around the left one are the directions that games get from it, from the inner circle on. In the inner circle of the right one nothing happens.
- The triggers are bars; from the white line on they are pressed.
- `119/s`: reports in the last second. `gap 12 ms`: the longest time without one while a stick was moving, in the last 5 seconds; from 30 ms on it is orange. Move a stick in circles for it: many controllers only send when something changes,
  and `quiet` or `still` is just a calm hand.
- `gone 3 s`: it isn't there any more. When it comes back the presses go on, and the page says how long it was away.

Buttons do nothing else there. **B held for a second** goes back, also Guide, or Start and Select together; on a keyboard Escape or Enter at once.
A receiver looks like a controller by cable to Flyback, so for most of them it says `USB`.

## Choosing

1. While the game runs, open its menu (Guide, or Start and Select together; Super+space on a keyboard) and choose *Controller...*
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
Lines that Flyback doesn't understand stay as they are.
