# Install, in more words

The short way is in the [README](../README.md#install).

## What fits

- **Raspberry Pi 4 Model B** with 2 GB or more. Other models don't work. With 1 GB, which was never tried, there is no Neo Geo, no Macintosh and no browser, and of the [apps that are files](programs.md#apps-as-files) only those that need little memory.
- **CRT**: a [Pi2SCART](https://arcadeforge.net) HAT and a TV set that takes RGB over SCART. Other HATs with the same wiring (vga666, RGB666 on GPIO 2-21) are untested.
- **HDMI**: the port next to USB-C.
- **Network**: gigabit ethernet with DHCP, or [Wi-Fi](network.md#without-a-cable) once Flyback runs. Without any network games can be put on the card in a PC.
- **A USB keyboard**, at least to let a PC in and for DOS games: German, US, British, French, Italian or Spanish. For all else a wireless remote with a USB receiver will do, too (one was tested, 1915:1025), or a controller: which ones is in
  [controller.md](controller.md). Guide, or Start and Back together, is the menu key. Two controllers are two players, whichever kinds they are.
- **System ROMs** for the C64, the Amiga, the ZX Spectrum, the Neo Geo and the Vectrex, and a DOS for the PC, are not included: [Games](games.md#where-they-go). A NES, a Super Nintendo, a Mega Drive and an Atari 2600 need nothing.

## The card

Get `flyback.img.zip` from the [releases](https://github.com/tangowerk/flyback-meridian/releases), unpack it and write `flyback.img` to the SD card, with the Raspberry Pi Imager ("Use custom") or `dd`.
This deletes everything on the card. [Formatting a card yourself](storage.md#the-sd-card) works, too.

## CRT or HDMI

With a SCART adapter on its pins the Pi begins with 576i50 for the TV set, without one with 480p60 on the HDMI port next to USB-C. If the picture stays dark, or for an adapter that isn't found: [One output](screen.md#one-output).

`config.txt` on the card is the Raspberry Pi's own file. These lines in it are comments for the Raspberry Pi and settings for Flyback:

| Line | |
|---|---|
| `# output crt`, `# output hdmi` | the output, whatever is on the pins |
| `# start 480i60` | begins with this mode: for a TV set that only takes 60 Hz |
| `# name flyback` | the name in the network, and a new card has this line. Two of them in one network need different ones. Without it the name is `luneo-beam`, as before 0.3.0. `hostname NAME` in the shell sets one, too, and that one goes first |
| `# receive` | nothing but a [screen for a PC](from-a-pc.md): shows pictures from the network without being asked |

How fast the processor runs is in the menu *Flyback* under *System...*, *Processor*: 1800 MHz are normal for a Pi 4 B from revision 1.4 on, and overclocked on older ones.
Flyback writes that line itself and tries it for a minute first; whoever sets the clock or the voltage by hand is left alone.

## The first start

It takes a little longer: the files get the whole card, a page tells how far that is, and the device restarts once by itself. Then the start screen stays until a key is pressed.

After that the device tells how it is: processor, graphics chip, memory, all storage (`boot` is what it was started from, `home` where games and what you save are), keyboards, mice and controllers, and its address.
Another key gets past that at once. And then there is [a shell](shell.md).

With a keyboard plugged in it asks once which one that is: German, US, British, French, Italian or Spanish. `keyboard French` changes it later, or *Keyboard* on the page *System*. Whoever has only a remote or a controller, or comes over the network, isn't asked.

Put games on the card after this first start: before it there is room for about 20 MB only.
