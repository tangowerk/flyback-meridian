Plug in a stick or a disk with FAT16, FAT32 or exFAT. It becomes a folder with its name:

```sh
usb                 # what is plugged in
ls /usb/HOLIDAY
```

Games on it are in the list if they are in folders such as `games/c64`.

### Before you pull it out

```sh
eject HOLIDAY
```

It says when everything is stored. *USB disks* in the menu *Flyback* does the same.

### Make one new

```sh
format              # which disks there are, with numbers
format -t exfat -n Holiday 1
```

!!! warning
    This erases **all** of the disk. Flyback shows what is on it, asks twice, and you have to type its name.

FAT32 is read by everything, but has no files of 4 GB and more. exFAT has them.

### Partitions and copies {next}

```sh
part                                 # all disks, with what is on them
part check 1:1                       # do its files and folders fit together?
part copy 1 /net/nas/stick.img.gz    # a whole disk into a file
part copy /net/nas/stick.img.gz 1    # and back
part resize 1:1 20G                  # larger or smaller, the files stay
```

A copy is read again and compared with the disk. Places without files are left out, which the last line says; `part copy -a` takes them, too.

*Disks* in the menu *Apps* has the same as a list: Enter on a line says what can be done with it. Whatever changes a disk asks twice. The images of hard disks change in the same way, with the name of the file in the place of the number: `part add -n Games work.hdf`. [All about it](docs:storage.md#partitions-and-copies-of-whole-disks)

### All games on a disk

A large disk can be the home of Flyback. Games, ROMs, states, music and pictures are there then, and no longer on the card:

```sh
home set /usb/T7
```

Flyback copies everything, compares every file and restarts. On the card all stays as it was, and `home set card` goes back {next}.{old} [Until then](the-shell) it is `home /usb/T7` and `home card`.{/old}

![The home on the card, or on a USB disk: the same folders, once here and once there](draw:home)

If the disk isn't plugged in at a start, Flyback waits for it for 8 seconds, and then takes the card for that time. States of the card and of the disk are never mixed.

### Start without a card

The system fits on a disk, too. `format -t system -n T7 1` erases a disk and makes two partitions: a small one for the system and a large one for everything else. Then:

```sh
home set /usb/T7
bootdisk /usb/FLYBACK-SYS
```

Switch off, take the card out, and switch on again. [All about it](docs:storage.md#starting-without-a-card)

### It isn't there

- NTFS and ext4 can't be read. They are never touched.
- All USB sockets of a Pi 4 together deliver 1.2 A. A disk that needs more wants a hub with a power supply.
