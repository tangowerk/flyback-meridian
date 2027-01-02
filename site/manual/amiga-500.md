![Test picture with the limits of the Amiga](../machines/amiga.webp "Our own test picture, with the dots and colours of the Amiga")

### What it needs

Kickstart 1.3 in `/roms/amiga`, 262144 bytes, for example as `kick13.rom`. It is known by its contents, so any name will do.

Games are ADF, SCP, IPF or HDF files in `/games/amiga`.

### A game stays black

It may want another Amiga. Open *Settings* in the menu of the game:

- **1 MB** is the usual one.
- **512 KB** is for early games.
- **1.5 MB** is for late ones.

Then choose *Reset to apply*. Flyback keeps it for this game.

### Keys

The keys with the window are the Amiga keys. `Ctrl` and both of them restart the Amiga. On a keyboard without a right one, take the menu key, pressed last.

Any USB mouse is the Amiga's mouse.

### A hard disk

1. Make a folder, such as `/games/amiga/os`, with the disks to start from in it.
2. Make an empty hard disk beside them: `mkdisk -s 20M -n Work work.hdf` {next}{old}, before that `mkdisk work.hdf 20M`{/old}.
3. Start it. With `-n` the disk is formatted already, and is on the Workbench as *Work* {next}.
4. Without that, open the CLI of Workbench 1.3 and type `format drive dh0: name Work`.

[Installing Workbench](installing-workbench) goes on from there, step by step.

As long as nothing is on the hard disk, the Amiga starts from the first disk in the folder.

!!! note "States and hard disks"
    A state brings back the hard disk of its time. What was written after it is gone then. With a hard disk there is no rewind.

### Flickering text

Workbench with 512 lines shows two fields in turn, and Flyback sends the TV set just that. `option interlace off` keeps whole pictures.
