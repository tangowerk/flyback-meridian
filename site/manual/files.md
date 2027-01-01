### Where things are

![The folders: games, roms, saves, music, pictures and home are yours; apps has the apps; usb and net have disks and shares; system is Flyback's own](draw:folders)

`/home` is for your own texts and scripts. `/tmp` is empty after each start. `ls -a /` shows `/system`, but the shell doesn't change it.

### The usual commands

| | |
|---|---|
| `ls -l` | Names with size and date |
| `cat notes.txt` | Show a text |
| `less notes.txt` | Page by page: `Space` goes on, `q` ends it |
| `cp a.txt b.txt` | Copy. Folders go along as a whole |
| `mv a.txt texts` | Move, or rename |
| `mkdir texts` | Make a folder |
| `rm b.txt` | Delete. `rm -r` for folders |
| `find / -name "*.sid"` | Look everywhere |
| `df` | How much room is left |
| `du /saves` | What takes it |

`rm` asks before it deletes, and nothing comes back.

### Two panes

`mc` shows two folders beside each other: one side is where things come from, the other where they go. It is *Files* in the menu *Apps*, too.

![Two folders side by side, and a box that asks whether a file may be replaced](../pictures/files.png)

| | |
|---|---|
| `Enter` | Open a folder, a game, a song, a picture, a text |
| `Tab` | The other side |
| `Space` | Mark |
| `F5`, `F6` | Copy, move |
| `F2`, `F4`, `F7`, `F8` | Rename, edit, make a folder, delete |
| `Alt` + `F1`, `Alt` + `F2` | Choose a disk for the left or the right side |
| `F9`, `F1`, `F10` | Menu, help, end |

With a controller A opens, B goes up, X marks, Y is the menu, and the shoulders change the side.

Copying goes on beside your work. If you pull out a stick in the middle, put it back and choose *Try again*.

### Packed files

| | |
|---|---|
| `unzip a.zip` | Take everything out. `-l` only lists it |
| `zip saves.zip /saves` | Pack files and folders |
| `tar xf a.tgz`, `tar czf a.tgz texts` | The same with a `.tar` |

`mc` opens a `.zip` or `.tar` like a folder. Games may stay in their `.zip`, see [Adding games](adding-games).
