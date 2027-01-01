### Does it run on a Raspberry Pi 5, 3 or Zero?

No. Only on the Raspberry Pi 4 Model B.

### Can I use it without a CRT?

Yes, over HDMI. It had far less testing there.

### Is this RetroPie?

No. There is no Linux in it, and no emulators of others: both the system and the machines are written for this one.

### Where do I get games and ROMs?

Not from us. ROMs of a system come from your own machine. Many authors let you pass on their games: [Finding programs](finding-programs) shows the licence if one is said.

### How exact are the emulators?

The C64, the Amiga, the NES and the Vectrex run cycle by cycle. The Neo Geo is drawn by lines. PC and Macintosh run at full and even speed, but don't count cycles. [More about it](how-exact-it-is)

### Which machines come next?

[The table of all machines](https://tangowerk.github.io/flyback-meridian/) shows what runs and what may follow.

### Does it have a web browser?

Yes, flash {next}, a small one of our own: [Web pages](web-pages). It is young, and not for banking or passwords. For single files there are `wget` and `curl`, and for older places [gopher and others](calling-a-bbs#more-from-before-the-web).

### Can I just pull the plug?

Yes, mostly: files that were there stay whole, and a game loses at most its last minute. `poweroff` is better, because it stores everything first.

### Does it phone home?

No. It asks your router for an address and the time. Everything else happens only when you start it, such as the weather or `get`.

### Can I show the screen of my PC on it?

The device can receive pictures from a PC, but there is no ready program that sends them at the moment. [What it takes](docs:from-a-pc.md)

### May I change it?

Yes. It is free software under the GPL 3.0. [How to build it](building-flyback)

### Where are the two names from?

Until version 0.2.0 it was called Beam, or luneo-beam. Some old file names still say so.
