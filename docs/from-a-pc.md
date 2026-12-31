# Pictures from a PC

Beam can also be a screen in the network: pictures arrive over gigabit ethernet and leave as 15 kHz RGB over SCART, with exactly the pixels and the refresh rate of the machine they come from, or over HDMI.
The sender is [luneo](https://github.com/tangowerk/luneo), a desktop for Arch Linux, for which the TV set is one more monitor and a screen for retro games. Whoever wants to write another one: [the protocol](protocol.md).

- **The TV set is the clock.** The receiver reports every vertical sync and the sender draws on it: no tearing, no drift, no frames
  dropped to make up for a rate that doesn't fit.
- **Real modes**: 240p, 288p, 480i and 576i, with 256, 320, 384 or 720 pixels a line, and free timings for everything else (arcade boards). A signal that
  could harm a TV set is refused, and each one is measured before it gets to the pins.

## Set it up

In luneo, enter the device in `~/.config/luneo/luneo.toml`; it appears as a monitor. It needs a luneo newer than 0.9.0. On the device Super+F10 switches receiving on.

```toml
[[beam]]
name = "tv"
address = "luneo-beam"   # or the address it tells after the start
mode = "576i50"
```

If it is to be nothing but a screen for a PC, add a line `# receive` to `config.txt` on the card: then pictures from the network are shown without anybody asking for them.

## Whose screen it is

Pictures from the network are off until somebody wants them: Super+F10 switches them on and off from anywhere (it freezes a game), and the program `receive` shows them until
Escape. Super+Escape or Back goes from such a picture to the shell. A picture has the screen as long as it is sent, but never takes it from a game. After ten minutes without a key the start screen comes back, or another [screen saver](screen.md#screen-savers); `intro` shows it at once.

Over such a picture, with no menu open, the digits 1 to 9 call scenes: what they do is up to the sender.

If `receive` says that the PC or this device needs an update, luneo and luneo-beam speak different versions of the
[protocol](protocol.md): bring the one it names up to date.
