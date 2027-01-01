# Known limits

Flyback Meridian is young. It runs daily with one Raspberry Pi 4, one Pi2SCART HAT and one TV set; two more Raspberry Pis are only for tests. This is what doesn't work, and what was hardly tried.

- Wi-Fi was only tried with one router and between two Raspberry Pis. WPA3 alone doesn't work.
- https works, for `curl`, `wget`, the weather, the radio and other apps, with rustls and ring. [What it doesn't promise](https.md#what-it-doesnt-promise).
- The browser [flash](programs.md#flash-a-web-browser) is young and nobody has audited it. Nothing stands between one site and another in it: it isn't for banking, or for passwords that matter. It has no video, no sound and no tabs, and it needs 2 GB.
- [Stan](stan.md) needs a computer at home with a language model. He was tried with one model of 35 billion parameters, and he can be wrong.
- HDMI had far less testing than SCART. Its effects and its sound were measured, but hardly seen and heard on a real display.
- Shares were only tried with Samba and one NAS, not yet with Windows.
- By Bluetooth an Xbox controller and Apple's keyboard, which is paired with a code, were tried. Others should work, too, also those with Low Energy, and mice; no real one was tried yet.
- Of the controllers by cable or with a receiver few were tried with a real one: [the list](controller.md#which-ones-work).
- Neo Geo cartridges with encrypted chips don't run. The Vectrex has no 3D glasses. Games from cassette and cartridges with a processor don't run on the Atari 2600. The Mega Drive has no Mega-CD, no 32X, no light guns and no adapter for more than two controllers, and cartridges that want another one on top, or have a processor of their own, don't run as they should. A ZX Spectrum can't save to tape, and has no disks. The PC has no joystick: a controller presses keys there.
- The program for the PC, `flyback`, is for Linux only.
- Anybody in your network can read the device's log, and send a picture while it receives. [Use it at home](network.md#safety).

[Games](games.md) says for each machine what it can't do yet, and how exact it is.
