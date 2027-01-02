### Change the disk

When a game asks for the next disk, open its menu and choose *Disks*. In the shell:

```sh
disk                # what there is
disk 2              # the second one
```

Flyback knows which disks belong together by their names: `Name (Disk 1 of 2).d64` and `Name (Disk 2 of 2).d64` are one game.

### A second drive

For an Amiga game:

```sh
option drives 2
reset
disk -d 2 2         # the second disk into the second drive
disk -d 2 -e        # and out again
```

### An empty disk

{old}The options are new {next}. [Until then](the-shell) name or size stand behind the file.{/old}

```sh
mkdisk -n SAVES /games/c64/save.d64        # for the C64
mkdisk -n Games /games/amiga/save.adf      # for the Amiga
mkdisk -s 20M -n Work /games/amiga/os/work.hdf   # a hard disk for the Amiga
mkdisk -s 200M -n GAMES /games/pc/dos.img  # one for the PC, with FAT16
mkdisk -s 500M /games/mac/disk.img         # a hard disk for the Macintosh
```

With a name a hard disk is formatted, too {next}. `part` shows what is in such an image, and [changes its partitions](usb-disks#partitions-and-copies-next).

### What a game writes

It is kept with the states of the game. The file of the disk stays as it was, so you can always begin anew. `reset -n` does that {next}{old}, before it was `reset new`{/old}: it takes the disks as they are in their files.

Images of hard disks are the exception. They are written.

### The sound of the drive

Motor, steps of the head, the rattle at the first track: you hear them as loud as you want.

```sh
set drive-sound soft        # off, soft, normal or loud, for all games
option drive-sound loud     # for this game
```

### Faster loading

For the Amiga, `option floppy fast` makes the drive faster than it was. Some games check how fast their drive is: set it back if one doesn't start.

With any machine you can hold `Super` + `Page Down` while it loads.
