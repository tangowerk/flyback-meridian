You need a Raspberry Pi 4 Model B with 2 GB or more, an SD card, and a display: a CRT TV set with RGB over SCART and a [Pi2SCART](https://arcadeforge.net) HAT, or anything with HDMI. Other models of the Raspberry Pi don't work.

### Write the card

1. Download `flyback.img.zip` from the [releases](https://github.com/tangowerk/flyback-meridian/releases) and unpack it.
2. Write `flyback.img` to the SD card with the Raspberry Pi Imager: choose *Use custom* and then the file.

!!! warning
    This deletes everything on the card.

### Switch it on

Put the card in, connect the network, a keyboard or a controller, and the power. Flyback finds the SCART adapter by itself. Without one the picture is on the HDMI port next to USB-C.

The first start takes a little longer, because the files get the whole card. The device restarts once, and then you see the start screen.

![The start screen with the name Flyback Meridian](../pictures/start.png)

Press any key. Flyback shows what it has found, asks once which keyboard you have, and then waits for you.

### Look around

Press `F2` for the menu, or Guide on a controller. The arrows and `Enter` get you everywhere. To try a game at once, type:

```sh
run ringlet
```

Ringlet comes with Flyback. `Super` + `Escape` takes you back to the shell, and again to the game.

### Bring your games

Let your PC in first. On the device:

```sh
ssh pair
```

Flyback tells you what to type on the PC, and you choose *Let in*. From then on, the PC copies files with:

```sh
scp game.nes ADDRESS:/games/nes/
```

Flyback shows its address with `ip`. Then choose the game in *Apps*, *Games*, or type `run` and the beginning of its name.

A NES game needs nothing else. The C64, the Amiga, the Neo Geo, the Vectrex and the Macintosh need their system ROMs, and the PC needs a DOS. They are not included. If one is missing, Flyback says which file has to go where.

### The picture stays dark?

Write a line into the file `config.txt` on the card, with a PC: `# output crt` for the TV set, or `# output hdmi`. If your TV set only takes 60 Hz, add `# start 480i60`.
