# Real floppy disks

A [Greaseweazle](https://github.com/keirf/greaseweazle) is a small board between USB and the cable of a floppy drive. With one, `floppy` in the shell reads real disks into files and writes files to real disks: those of the Amiga, of
the Commodore 64, of PCs and the Atari ST, and as bare flux any other one, too.

**Until now this was only tried with a made-up device**: a program that answers as the firmware of a Greaseweazle does, with disks that are only numbers, and that does everything wrong which a real one can do wrong. The program of the Greaseweazle's makers reads the
same files as `floppy` and gets along with that made-up device, too (`scripts/floppy_gw.py`). But it hasn't yet read or written a real disk. Begin with disks that you can spare.

The disks don't get into a running game from there: read one, and run the file.

## Connect it

Flyback knows all models that keep the commands of firmware 1.0 or newer. Firmware is updated on a PC, with the program of its makers.

A 5.25 inch drive needs 12 V, so a power supply of its own. Many 3.5 inch ones run from USB, but a Raspberry Pi 4 only has 1.2 A for all its sockets together.

Nothing in a drive tells what it is, and a wrong guess ruins disks. So say it once:

```sh
floppy set a 3.5hd      # 3.5 inch, 80 tracks
floppy set b 5.25dd     # 5.25 inch for 360 KB, 40 tracks
floppy set b 5.25hd     # 5.25 inch for 1.2 MB, 80 tracks
floppy                  # looks at the drive and the disk in it
```

`a` and `b` are the two drives at the cable of a PC, the one behind the twist is `a`. At a cable of Shugart's they are `0`, `1` and `2`. What you set is in `/home/floppy.txt`.

## Read a disk

```sh
floppy read game.adf            # Amiga
floppy read game.d64            # Commodore 64, or .g64
floppy read dos.img             # PC, Atari ST
floppy read game.scp            # any disk
floppy read -d b -n 20 old.d64  # the other drive, and up to 20 attempts for a track
```

The ending says what you want. An `.scp` keeps the flux itself, with copy protections and all that nobody knows, and is large: 10 to 30 MB. The others keep the sectors.

There is a line for each track. Sectors with a wrong sum are read again, from both sides, and what stays unreadable is listed at the end: in the file are zeros there, or what could be heard.

"... is written." alone means that all of the disk is in the file. Else it says what isn't, and ends with an error: damaged sectors, tracks behind the last one that such a file takes (some disks have 81 or 82, or a C64's 41), sectors that no such disk has, or a second side.
An `.scp` and a `.g64` take damage and copy protections as they are, and it says how many sectors nobody can read there.

What kind of disk it is, several tracks on both sides have to say, and the first sector of a PC's disk. If they don't agree, nothing is guessed: it asks for `-t`, as in `floppy read -t 720k dos.img`.

A 5.25 inch disk that is turned over to its second side has its index hole elsewhere: `floppy read -i` does without. If the other side of a disk was written that way, it says so.

`floppy convert game.scp game.adf` makes one file of another, without any drive.

## Write a disk

```sh
floppy write game.adf
floppy erase
```

**Everything that was on the disk is gone then.** So

- it asks each time, says what is on the disk now, and no script can answer it,
- it measures first whether the drive turns as fast as such a one should, and looks at the numbers of the tracks on the disk: if they say that the drive isn't what you have set, it writes nothing. A disk with nothing on it can't tell, then it is up to you,
- each track is read back and compared, and the first one again at the end,
- tracks that the file doesn't have are named before it asks and at the end. They are empty then, as all behind the last one is: nothing of the old disk stays there.

Only if every sector of a whole disk was read back does it say so. `floppy erase` looks at each track, too, whether there are still sectors.

A drive for 1.2 MB has a narrow head. It can write a disk for the Commodore 64 or one with 360 KB, and erases what is between the tracks, but a drive with 40 tracks may still not read it. Take a 5.25dd for these, or a disk that was never written.

Disks that are turned over can only be read: writing needs the index hole.

## More

| | |
|---|---|
| `floppy rpm` | how fast the drive turns, five times |
| `floppy seek 40` | moves the head there |
| `floppy clean` | moves the head over a disk for cleaning |
| `floppy read -c 0-9 -s 0 part.scp` | only these tracks, and this side |
| `floppy read -r 5 weak.scp` | keeps five turns of each track |

An `.scp` has to fit in 34 MB. Where that is too small, `-r 1` keeps one turn of each track. Disks of the Apple II and the Macintosh go into an `.scp` only: nothing here knows their sectors yet.
