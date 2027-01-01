The image of a hard disk with DOS goes here (IMG, any name), for games that
come as a folder or as a .zip. DOS is not part of flyback. FreeDOS is free:
install it on a disk of 32 to 500 MB in an emulator on a computer, so that its
partition gets FAT16. MS-DOS 4 and later should do as well.

Then, on Flyback:

  hdimage game.zip

makes /games/pc/game.img with everything that is on this disk and the game,
which starts by itself after the AUTOEXEC.BAT that is there. So keep the disk
small, with drivers for sound and mouse, and without a menu at its end. Some
games want expanded memory (EMS): a driver for it belongs there, too.
