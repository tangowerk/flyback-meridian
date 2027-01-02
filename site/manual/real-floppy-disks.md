With a Greaseweazle, a small board for USB, and an old floppy drive Flyback reads your real disks and writes new ones {next}.

It was only tried with a made-up device so far, not with a real drive. Begin with disks that you can spare.

### Say what your drive is

Nothing in a drive tells what it is. A wrong answer can ruin a disk, so look at its label.

```sh
floppy set a 3.5hd       # 3.5 inch
floppy set b 5.25dd      # 5.25 inch for 360 KB
floppy set b 5.25hd      # 5.25 inch for 1.2 MB
```

`a` is the drive behind the twist in the cable. Then put a disk in, and look:

```sh
floppy                   # drive a
floppy -d b              # drive b
```

### Read a disk

```sh
floppy read /games/amiga/mygame.adf
floppy read /games/c64/mygame.d64
```

The ending of the name says what disk it is. Then `run` the file as any other.

Some disks have a copy protection, or are of a machine that Flyback doesn't know. Their name has to end with `.scp`: that keeps everything that the head hears.

It tells which sectors can't be read, and what else of the disk isn't in the file. Clean the head, or let it try more often: `floppy read -n 20 mygame.adf`.

### Write a disk

```sh
floppy write mygame.adf
```

Everything that was on that disk is gone then. Flyback asks before, and reads back every track after it was written.

For a Commodore 64 take a drive for 360 KB. One for 1.2 MB writes narrow tracks that a 1541 may not read.

More about it is in [Real floppy disks](https://github.com/tangowerk/flyback-meridian/blob/main/docs/floppy.md).
