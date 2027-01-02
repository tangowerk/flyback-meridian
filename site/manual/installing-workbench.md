Workbench 1.3 goes from its disks onto a hard disk, and the Amiga starts from there. You need:

- Kickstart 1.3 in `/roms/amiga`. [Amiga 500](amiga-500#what-it-needs)
- The disk *Workbench 1.3* as an ADF file, and *Extras 1.3* if you have it. Neither comes with Flyback.

### Prepare the folder

The disks and the new hard disk have to be in the same folder, and nothing else:

```sh
mkdir /games/amiga/os
cp /home/workbench.adf /games/amiga/os/1-workbench.adf
cp /home/extras.adf /games/amiga/os/2-extras.adf
mkdisk -s 20M -n Work /games/amiga/os/work.hdf
run /games/amiga/os/work.hdf
```

With the numbers the disk with Workbench is the first one. 20 MB are plenty: all of Workbench is less than 2 MB. `hdimage` is only for the PC, and an ADF isn't an archive: `unzip` can't open it.

The Amiga now starts from the disk with Workbench, as nothing is on the hard disk yet. *Work* is on its desktop, too.

### Copy the disks

Open the disk *Workbench*, then the CLI or the Shell in it, and type there:

```text
copy df0: dh0: all
```

For the second disk go to the shell of Flyback with `Super` + `Escape`, and type `disk 2`. Back in the Amiga, type the same line once more.

These lines belong to the Amiga. In Flyback's shell they do nothing.

### Start from it

Type `reset` in the shell of Flyback. Now there is something on the hard disk, so the drive stays empty and the Amiga starts from *Work*. From now on `run /games/amiga/os/work.hdf` is enough.

### If it doesn't work

- **It asks for Workbench with a hand and a disk.** The first disk in the folder isn't the one with Workbench, or the copy stopped halfway. Delete `work.hdf`, make it again and begin anew.
- **There is no `dh0:`.** You have started the disk and not `work.hdf`.
- **The hard disk isn't formatted.** It was made without `-n`. Type `format drive dh0: name Work` in the CLI, or make it again.
- **It has to be OFS.** That is what `mkdisk -n` makes. Kickstart 1.3 doesn't know FFS by itself.
