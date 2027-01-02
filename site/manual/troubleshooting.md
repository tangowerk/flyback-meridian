### The screen stays dark

- **Is it the right HDMI port?** It is the one next to USB-C.
- **Is the adapter not found?** Put the card into a PC and write `# output crt` into `config.txt`. For a display it is `# output hdmi`.
- **Does your TV set only take 60 Hz?** Add `# start 480i60`.
- **Did you format the card yourself?** It needs FAT32 and an MBR, not exFAT and not GPT.

### The picture rolls or has no colours

Choose another mode with *View*, *Mode*, or write `# start 480i60` into `config.txt`. The adapter has to be one with the wiring of a Pi2SCART. RGB-Pi has the colours on other pins and shows no right picture.

### The picture isn't in the middle

[Place and size](modes-and-geometry#place-and-size).

### There is no sound

- `volume` shows how loud it is, and `volume 70` sets it. The key for mute on a remote or a keyboard works at any time.
- With a TV set the sound always comes out of the jack of the Raspberry Pi: the cable has to go from there to the adapter or the TV set.
- Over HDMI, choose `hdmi` at *Goes to* on the page *Sound*. An adapter to DVI or VGA carries none.
- *Left* and *Right* on that page are test tones. If you hear them, it is the game. [Sound](sound)

### A game doesn't start

The shell says why. Most often a ROM is missing, or has the wrong size: [Adding games](adding-games) has the folders. `ls /apps` shows whether the file of an emulator is missing or doesn't fit.

### A game isn't in the list

Is it in the right folder, such as `/games/c64`, with the right ending? Press `0` in the list to read the card again. 7Z and GZ files aren't read.

### The joystick does nothing

- Swap the ports: *Joystick in port 2* in the menu of the game.
- Look at *Flyback*, *Controllers*, whether your presses arrive.

### A game is too slow, or the sound has gaps

Press `Super` + `F1`. If *Chip* says `too little voltage`, the power supply is too weak. If it says that the processor was slowed down, it is too hot.

On a PC, set `speed` to `486`.

### The PC can't come in

- `ip` shows the address. Is it the one you typed?
- `ssh pair` waits for two minutes only. Type it again.
- Did the PC get a new key? Pair it again.

### A question doesn't take my key

No question is answered by a key that was held before it came. Press it once more.

### Everything hangs

`Ctrl` + `Alt` + `Del` restarts the device. Over a game it only resets the machine: press `Super` + `Space` first. If nothing helps, pull the plug. At most the last minute of a game is lost.

### It started without my autoexec.sh

The start before ended while the file ran, so Flyback left it out once. The next start takes it again.

### Tell us

[Open an issue](https://github.com/tangowerk/flyback-meridian/issues) with what `ver` says, and the log if you can:

```sh
flyback update log ADDRESS
```
