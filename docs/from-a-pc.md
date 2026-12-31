# Pictures from a PC

Beam can also be a screen in the network: pictures arrive over gigabit ethernet and leave as 15 kHz RGB over SCART, with exactly the pixels and the refresh rate of the machine they come from, or over HDMI.

**There is no ready program for a PC that sends them at the moment.** Until the end of 2026 that was a part of [luneo](https://github.com/tangowerk/luneo), a desktop for Arch Linux. It has been taken out, because a sender shouldn't need a whole desktop: small ones of their own are planned, for Linux first. What the device does is all still here, and whoever wants to write one finds what it takes in [the protocol](protocol.md); `crates/proto/examples/send.rs` is a simple one that sends test images.

- **The TV set is the clock.** The receiver reports every vertical sync and the sender draws on it: no tearing, no drift, no frames
  dropped to make up for a rate that doesn't fit.
- **Real modes**: 240p, 288p, 480i and 576i, with 256, 320, 384 or 720 pixels a line, and free timings for everything else (arcade boards). A signal that
  could harm a TV set is refused, and each one is measured before it gets to the pins.

## Switch it on

Super+F10 on the device switches receiving on. If it is to be nothing but a screen for a PC, add a line `# receive` to `config.txt` on the card: then pictures from the network are shown without anybody asking for them.

## Whose screen it is

Pictures from the network are off until somebody wants them: Super+F10 switches them on and off from anywhere (it freezes a game), and the program `receive` shows them until
Escape. Super+Escape or Back goes from such a picture to the shell. A picture has the screen as long as it is sent, but never takes it from a game. After ten minutes without a key the start screen comes back, or another [screen saver](screen.md#screen-savers); `intro` shows it at once.

Over such a picture, with no menu open, the digits 1 to 9 call scenes: what they do is up to the sender.

If `receive` says that the PC or this device needs an update, the sender and luneo-beam speak different versions of the
[protocol](protocol.md): bring the one it names up to date.
