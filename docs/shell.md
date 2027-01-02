# The shell

What the device shows after the start is a line to type into, as on a home computer of old. This page is for whoever sees it for the first time.
On the device `help` has all commands on one page, `help files` a line for each command of a group, `help cp` or `cp --help` how one is used: all its options and two examples.

Nobody has to type: the menu has *Games* and *Apps*, at the top for a mouse and a keyboard, at the left edge for a remote or a controller (menu key, arrows, OK), and what the shell answers can be walked through with the arrows and OK.

## First steps

```sh
ls                  # what is here: OK or a click on a name opens it
cd /games/c64       # go there; cd .. up again, cd alone to /home, where your own texts are
run gal             # start the only game whose name begins like that
```

- **Tab** finishes a word: names of files, commands, settings, values, and after a `-` the options. Several fit? Tab again goes through them. The grey rest behind the cursor is a guess, the right arrow takes it.
- **Up** brings back lines from before. **Tab on an empty line**, or Shift+Up, goes up into the answers; Escape comes back.
- **Ctrl+C** stops whatever takes too long.
- **Long output** runs through without a question. Page up or the mouse's wheel goes back in it: the last 2000 lines of a command are kept, and 6000 of all together. `| head`, `| tail` and `| grep` pick from more.
- Large and small letters are the same to it in names of files and commands. A name with spaces needs quotes: `run "Giana Sisters"`. Tab puts them there.
- `columns 40` makes the letters large enough for the sofa, `columns 80` small again, `columns` says how many there are (the same as the setting `letters`, large and small). Pictures that are only 256 or 320 wide always have 40.
- `keyboard US` says that it is a US keyboard; there are `German`, `US`, `British`, `French`, `Italian` and `Spanish`, with AltGr and the keys for accents as on other systems. `keyboard ask` asks as it did at the first start. This is for text: games and the machines themselves go by where a key is, as before. `volume` alone shows a slider. `set` lists all settings, `set -p` only [what you have changed](#with-the-start). `set drive-sound off`, `soft`, `normal` or `loud`: how loud disk drives are in all games. `set system-sound off`, `quiet` or `normal`: how loud Flyback itself is when [something happens](screen.md#sound), `sound` lets you hear it. `set modem-sound off`, `on` or `all`: whether `telnet` and `dial`, or `ssh` as well, sound like a modem. `baud off`, `300`, `1200`, `2400` or `9600`: how fast text [comes in](screen.md#sound) on the screen. `set sound-out both`, `jack` or `hdmi`: where the sound goes, and `set effect tube`: how games look, `off` is without any effect; both only on a device whose picture goes over HDMI. `set show-mode off`: a new mode of the picture isn't told.
- `bluetooth pair` pairs a controller, a keyboard or a mouse without a cable, see [controller.md](controller.md#without-a-cable). `pads` shows live what the controllers send.
- `wifi join` goes into a network without a cable, see [network.md](network.md#without-a-cable).
- `menu` names all pages of the menu, `menu sound` opens one. `mode` shows the modes of the picture, `mode 288p50` puts one on trial for 15 seconds, as the page does, `mode -s 288p50` has Flyback begin with it (`none`: whichever it is). `output hdmi`, `crt` or `auto` says where the picture goes, `cpu 1800` or `1500` how fast the processor runs; both restart the device and ask first. `geometry` shows [place and size](screen.md#place-and-size) of the picture in this mode, `geometry x 2 y -1` moves it, `geometry width -1.2` makes it narrower, on trial as well; `shape` has the black sides and bends of a PC's picture. `overlay` shows all about the picture and how well a game keeps pace, in [a box over it](screen.md#the-overlay), and takes it away again, as Super+F1 does; `overlay on` and `overlay off` say which.
- `ask how do I copy a disk?` asks [Stan](stan.md), once a computer of yours at home has a language model for him.
- `zone cet` or `zone uk` sets the clock to where you live, summer time included, `zone +5:30` to any other zone. Until then all times are UTC. The files on the card get this local time, too, as PCs expect it.

## With a mouse, or without

Any USB mouse will do. What lights up under the pointer does something.

| mouse | without one | |
|---|---|---|
| left button | Enter, OK | on with a game, open a folder or a text, press a button; in the line it puts the cursor there |
| right button | OK held for half a second, or F2 | opens the menu bar with what can be done with this thing: for a game *States*, *Reset*, *End*; for a file *Run* or *Open*, *Take name*, *Delete*. Again, or Escape: it closes |
| left button on the bar | F2 or the menu key, then the arrows | the menus: a second click chooses, or hold the button and let go on what you want |
| left button held over text | | marks it, and letting go copies it. At the edge of the screen the text moves on. Twice on a word marks that, three times the whole line |
| middle button | Ctrl+Shift+V, or F2, *Edit*, *Paste* | puts what was copied where the cursor is |
| middle button on a name | F2, *Take name* | puts the name into the line, with quotes if it needs them, unless something is marked |
| wheel | Page up and down | back through the answers |

Several lines that are pasted stay several, and none of them runs before Enter. In `edit` they go to the cursor, in `vi` only while letters are typed (`i` first). What is pasted in the terminal of another computer, over SSH, is treated the same, and `edit` and `vi` don't indent it further. Ctrl+Shift+C copies again what is
marked. `ls | clip` copies what a command says, `clip` alone says what was copied, and `clip > file` keeps it.

### The status line

The line below the text says where you are, so the prompt only has the name of the folder. To the right of it stands what there is to say just now, and then the time:

- **What plays.** Music goes on when you go from the music player or the radio to the shell with Super+Escape: its name stands here, with a bar that says how far it is. A click on the sign before it pauses the music or lets it go on, as does the play key of a
  remote or a keyboard; a click on the name leads to the player, as does `go`. Without a mouse `freeze` makes it quiet, and `echo 2 > /player/song/number` plays the second song of the folder. A game that is started ends the music.
- `exit 1`: the last line ended with that, until one goes well. It is the same as `$?`.
- `warm`, `slowed down` or `too little voltage`: why the processor is slower than it could be. Most devices never show that.
- `2 open`: so many games and programs stand still. `open` lists them.

Where there is little room the bar of the song goes first, then long names and paths are made short. A program that fills the screen has all of it, without this line and without the menu bar. `set status off`, or *Status line* in the menu *View*, switches it off: then the clock is in the
menu bar again and the prompt shows the whole path. In a script `status=...` and `$status` are an ordinary variable, unlike `volume=15`: too many scripts call one so.

### Several programs

A program that fills the screen, like `edit`, `vi`, `less`, `mc`, `irc` or a text adventure, is switched like a game. Super+Escape goes from it to the prompt at once, and pressed again back. Super+Tab
goes round all that is open: the games, these programs, the prompt. Whatever one leaves stands still and stays open just as it was, with its text, its question and its place, also if the text isn't saved.

- In the transcript a line stays of it, and Enter there goes back. `go zork1`, `go notes.txt` and the menu *Apps* do so, too. `ps` and `open` list what stands still, `kill 501` ends it: an open text that
  isn't saved asks first, but not with `kill -9`.
- Four of them may stand still. For the fifth one of them has to end first.
- They really stand still, as a game does: a `top` counts nothing, and what `mc` copies goes on when one is back. Only `irc` stays in the network, and a story still keeps where it is. A call with `ssh` or `telnet`
  stands still, too, and the other computer may end it after some time.
- A program from a file stands still as soon as it wants something of Flyback. One that only calculates goes on until then.
- `poweroff`, `reboot` and the menu say so if a text isn't saved. Ctrl+Alt+Del doesn't ask.
- A line that has ended up in such a program goes on with its own values: what is set at the prompt meanwhile isn't seen there, and the other way round.
- If a game was started out of `mc`, Super+Escape leads from the game to `mc`, and pressed again back to the game.
- Whoever works over SSH has the screen that all see. What they have open isn't put aside from the device.

`vi`, `ssh` and `telnet` have the whole screen. There the bar comes with Super+space, or when the pointer is pushed on at the upper edge.

**Pull it down.** The whole picture can be pulled down at its bar, as on an Amiga: hold the left button on the bar between the titles, or on the clock, and pull. Without a mouse: *Pull down* in the menu
(*View*, over a game in its own), then up and down, OK leaves it there, Back takes it back. What is behind it comes out: behind a game the next open one or the shell, behind the shell the last game. What is in front goes on where it
was let go, with all keys; what is behind stands still. A click on what is behind brings it to the front, and so does letting go right at the bottom. This is only for a CRT; over HDMI the bar stays where it is.

Nothing is deleted or reset without a question, and no question is answered by a key or a button that was held before it came: press it once more. In a call (`ssh`, `telnet`) the mouse belongs to the program at the other end if that wants one. Behind the menus are pages: there a click chooses a
row, the wheel or a click on `<` and `>` changes its value, and the right button goes back.

## Files

`/games`, `/music`, `/pictures`, `/roms` and `/saves` are folders on the SD card, or on the USB disk that is Flyback's home; `/home` is yours.

| | |
|---|---|
| `ls -l` | with size, date and time, saved states of games, too (`ls -l /c64/states`). On a screen of 40 columns the time of day stays away and long names are shortened in the middle, `The Great Gi…+9].d64`; so it is with all tables. Through a pipe, into a file and over SSH all of it goes |
| `cat notes.txt` | shows a text |
| `less notes.txt`, `ls -l \| less` | page by page, on the whole screen: Space goes on, `b` back, `/word` finds, `n` the next one, `q` ends it. The wheel works, too. `man cp` shows the help of a command like that |
| `man`, `man disks` | the manual, as it is [on the web](https://tangowerk.github.io/flyback-meridian/manual/): all pages with a few words each, or one of them. `man amiga-500 hard disk` opens only that part, `man -k sound` looks through commands and pages. It is always the manual of this very version, and it is in `commands.app` |
| `edit notes.txt` | writes one (UTF-8, up to 256 KB) in a frame below the line. Ctrl+S saves, and nothing else does; Ctrl+F finds, Ctrl+Z and Ctrl+Y go back and again, Ctrl+C, X and V copy, cut and paste what Shift marks, Escape leaves. While it saves, the new text is beside the old one until all of it is on the card. `vi` is there, too, on the whole screen; `:q` gives it back |
| `cp a.txt b.txt`, `mv a.txt texts` | copy, move or rename. Folders go along as a whole |
| `mkdir texts`, `rm b.txt` | a new folder, and away with a file. `rm -r` for folders. It asks before, and nothing comes back |
| `mkdisk -n Games save.adf`, `mkdisk -s 20M work.hdf` | an empty disk with that name, for the C64 (`.d64`) or the Amiga (`.adf`); without a name it isn't formatted yet. Or a hard disk: `.hdf` [for the Amiga](games.md#the-amiga), `.img` for a PC or [for the Macintosh](games.md#the-macintosh); `-n` formats that, too, and `-t` says how: `ofs`, `ffs`, `fat16`, `fat32`. [More](storage.md#partitions-and-copies-of-whole-disks) |
| `hdimage cave.zip`, `hdimage -r play -s 100M folder my.img` | makes a hard disk for the PC from a DOS game in a folder or .zip: with DOS from the image in `/roms/pc` (or `-d dos.img`, FAT16), and it starts the game by itself; if several programs could, it asks. `-r` names the program for that, `-s` the size. Without a name it is `/games/pc/cave.img`. Long names are shortened as DOS wants them, and it tells which |
| `floppy read game.adf`, `floppy write game.adf`, `floppy` | [real floppy disks](floppy.md) in drives at a Greaseweazle: into a file, from a file (it asks each time, and everything on the disk is gone then), and what is there |
| `unzip a.zip`, `unzip -l a.zip` | takes all files out of a .zip, or lists them; `unzip a.zip disk.img -d games/pc` only this one, and to there. It asks before it replaces something |
| `zip saves.zip /saves` | packs files and folders into a new .zip |
| `tar czf saves.tgz /saves`, `tar xf saves.tgz -C /home`, `tar tf saves.tgz` | the same with a .tar, which other systems like: makes it, takes it apart, lists it; `z` packs it with gzip. It works through a pipe, too: `ssh kim@pc cat a.tgz \| tar xz`. Links and names that a card can't have are left out, and told |
| `find . \| cpio -o > all.cpio`, `cpio -id < all.cpio`, `cpio -itv -F all.cpio` | the same with a .cpio, as Unix has it: the names of the files come through the pipe. It writes `newc`, or the old `odc` with `-H odc`, and reads both, also packed with gzip. `find . -name "*.d64" \| cpio -pd /usb/STICK/disks` copies files with their folders. It asks nothing: what is there and as new stays, unless you say `-u` |
| `gzip notes.txt`, `gunzip notes.txt.gz`, `zcat notes.txt.gz` | packs one file, unpacks it, shows it |
| `find / -name "*.sid"` | looks everywhere |
| `tree /home`, `stat a.txt`, `file a.bin` | a folder with all that is in it; size and time of a file; what is in a file |
| `md5sum *.d64 > list.md5`, `md5sum -c list.md5` | whether files are still the same. `sha256sum` is the safer one, `cksum` and `sum` are the short ones of old systems |
| `diff -ruN old new > new.diff`, `patch -p1 < new.diff` | what has changed in a folder, and the same change somewhere else. `patch -C` only says what would happen, `-R` takes it back; what finds no place is in `a.txt.rej` |
| `iconv -f CP437 readme.txt \| less` | texts of DOS, old Macs and Windows with the right letters |
| `uudecode a.uu`, `uuencode a.prg a.prg` | files out of old mails, and into letters |
| `dd if=disk.img of=boot.bin bs=512 count=1` | some of the bytes of a file; `printf '\1' \| dd of=a.prg bs=1 seek=100 conv=notrunc` changes one in the middle |
| `df`, `du /saves` | how much room is left, and what takes it |
| `usb`, `eject HOLIDAY` | what is plugged in; store everything on a stick, so that it can be pulled out |
| `sync` | waits until all that was written is stored for good: on the card, on sticks and in the network |
| `ver` | which Flyback this is, when it was built, the file it was started from, and what Raspberry Pi |
| `format -t fat32 -n HOLIDAY 1` | erases a whole USB disk and makes it new; `format` alone shows which ones there are. It asks twice |
| `format -t system -n T7 1` | the same with two partitions: a small one that Flyback can start from, `/usb/FLYBACK-SYS`, and the rest as `/usb/T7` |
| `part`, `part screen` | all disks with their partitions, and what can be done with them: `part check 1:1`, `part copy 1 /net/nas/stick.img.gz`, `part add`, `remove`, `format`, `name`, `resize`. [More](storage.md#partitions-and-copies-of-whole-disks) |
| `home set /usb/T7` | copies games, states and the like to a USB disk and uses that from then on; `home set card` goes back, `home` tells how it is |
| `bootdisk /usb/STICK` | copies the system to a stick or disk with FAT32, so that Flyback starts from it without the card; it can be the home, too |
| `mount -u kim //nas/music` | a share of a NAS or PC as the folder `/net/music`; `mount -k music` or "Keep it" keeps it for the next start, `umount music` ends it |
| `grow` | gives the files the whole card; it says what it does and asks first |

`|` gives what one command says to the next one, `>` writes it into a file, `>>` adds it at the end:

```sh
ls /games/c64 | grep -i giana  # still a game: OK starts it; -i: large and small letters are the same
find / -name "*.d64" | wc -l   # how many disks there are
date >> diary.txt
sed -i 's/colour/color/g' notes.txt                      # change a word everywhere in a text
awk -F, '{ n += $3 } END { print n }' table.csv          # add up the third column
find / -name "*.txt" -mtime -7 | xargs grep -l disk      # texts of this week that have a word
diff old.txt new.txt                                     # what has changed
sort -t, -k2,2n -k1,1 table.csv                          # by the second column, and by the first where that is the same
awk '{ print > ($1 ".txt") }' all.txt                    # each line into a file that has its first word as a name
printf '%s\n' 1d w q | ed -s notes.txt                   # ed: a text changed by commands, here without its first line
```

And some that others have, too: `watch ls /usb` shows again and again what a command says, `free` the memory, `uptime` since when it is on, `top` what is busy, `cal` a calendar,
`echo '2^100' | bc` calculates with numbers of any length (`bc` alone does it line by line), `xxd` and `od` show bytes, `base64` makes letters of them,
`tail -f log.txt | ts` puts the time in front of each line, `expand` makes blanks of tabs.

### In two panes

`mc` (or `commander`, or `norton`) shows two folders beside each other, as the commanders of old did: one side is where things come from, the other where they go.
`mc /home /usb/STICK` opens these two, `mc` alone those of the last time.

![Two panes with files, and a box that asks whether a file may be replaced](pictures/files.png)

| | |
|---|---|
| Enter, or two clicks | opens what has the bar: a folder, a game, music, a picture, a text. A `.zip` or `.tar` opens like a folder, and F5 takes out of it what is marked |
| Tab, Backspace, letters | the other side; one folder up; finds names, Escape ends that |
| Space or Insert, `+` `-` `*` | marks one; marks by a pattern, takes such marks away, turns all round. Ctrl+A marks all |
| F5, F6 | copies or moves to the other side, or to another name |
| F2, F3, F4, F7, F8 | renames, shows (what isn't a text as bytes), edits, makes a folder, deletes |
| Alt+F1, Alt+F2, `/`, `~` | card, USB disks and shares for the left or the right side; goes to a folder that is typed |
| Ctrl+U, `=`, Ctrl+S | changes the sides; opens the same folder on the other one; order by name, size, date or kind, a second time the other way round |
| F9, F1, F10 | a menu with all of this, help, and the end. The shell is then in the folder where you were |

It copies beside everything else: the line below the panes says how far it is, and what is copied next waits its turn. Ctrl+J shows more, and can hold it or stop it. A file that is there is only replaced after a question:
this one, all, none, or only by newer ones. If a stick is pulled out in the middle, put it back and choose *Try again*; nothing is taken away from where it was before the copy is written and read. While a game is in front, the copying stands still, too.
The sizes of folders come one after the other. A folder that has something in it is deleted only after a second question that says how much that is.

On a screen of 40 columns there is one pane, and Tab shows the other. With a controller: A opens, B goes up, X marks, Y is the menu, and the shoulders change the side; it is *Files* in the menu *Apps*. In a terminal over SSH it is the same with the size of the terminal; if the connection breaks, it copies to the end what it has begun and then leaves.

What the device starts from can't be changed or removed here. More about cards, USB disks and shares: [storage.md](storage.md).

## Games and apps

What each machine takes and can do is in [games.md](games.md), the apps are in [programs.md](programs.md).

| | |
|---|---|
| `run name` | a game, a song, a picture or an app (`ls /apps`). A [text adventure](stories.md) has the shell's own screen. `run A.zip/B` takes one of several games in a .zip, `ls A.zip/` lists them |
| `cp /usb/T7/ringlet.app /apps` | another version of an app, instead of the one that is there. `ls /apps` says if a file doesn't fit this Flyback |
| Super+Escape, or Back on a remote over a game | from a game or a program to the prompt and back. It stands still meanwhile |
| Super+Tab, or select and right shoulder | the next of all that is open: games and apps, [programs of the shell](#several-programs), the prompt |
| Super+Page Up, or select and left trigger, held | back in the game, and on from where they are let go. Not on a PC, nor on an Amiga with a hard disk |
| Super+Page Down, or select and right trigger, held | faster than time. Super+End, or select and left shoulder, keeps it so, and ends it |
| `save 1`, `load 1` | keeps the state of the game in one of eight places, goes back to it |
| `open`, `go gal`, `stop gal` | what is open, on with one of them, end one. It goes on there next time |
| `ps`, `top`, `kill gal` | what is at work, the same every two seconds, end a game or an app at once, without a state |
| `disk 2` | the second disk, when a game asks for it |
| `option`, `option floppy fast` | what can be set for this game alone, from the next `reset` on (`drive-sound`, `run-ahead` and `interlace` at once; `as set`: as `set drive-sound`, or the menu for the other two, says for all games) |
| `reset` | from the beginning, with its disks as the game left them; `reset -n` takes these as they are in their files |
| `fast`, `rewind` | faster than time until `fast` once more, back by 10 seconds |
| `option -a run-ahead 1`, `option machine 2` | the same for all games of this system, and all that makes the system's second machine |
| `button b up`, `button -r 3 a fire` | what the buttons of the controllers do in this game, with `-a` in all of its system. `button` shows them, `button reset` forgets it |
| `port 1` | the first player's joystick into port 1, or 2 |

`save 1` keeps the game that was used last in place 1 of the menu, `load 1` goes back to it; `load last` and `load before` are the two states that Flyback keeps by itself. `save 1 gal` means
another open one, and `save` or `load` alone shows what there is. *Undo* in the menu under *Load state* takes back a `load`, too.

A game that was started has a line in the shell that says what became of it: it is in front, still open, or it ended; Enter goes on with it, or starts it once more.
An open game is a folder, too: `ls /c64` shows its memory, disks, picture and states, and `/c64/video/border = 2` changes a colour. Eight can be open at once. Its
states are in `/c64/states`, and `run` starts one from there.

A few of the commands aren't in the kernel but in a file beside it, `/apps/commands.app`: `ed`, `patch`, `diff`, `bc`, `hdimage`, `cpio`, `art`, `get`, `finger`, `whois`, `news`, `irc`, `gopher`, `gemini`, `ftp`, [`floppy`](floppy.md), `part`, `ask`, `man`, the player of [text adventures](stories.md), and what `curl` and `wget` do with `ftp://`. Nothing about them is different, and nobody is asked for
anything. The file comes with the image and with updates, and belongs to its kernel: if it is missing, or is another one, they say so, and all else works.
They run as [programs](tools.md) do, so they need what those need. On a Pi with 1 GB there is no memory for them while a [recording](record.md) runs: `ed: a recording has the memory for programs`. Beside eight
other programs there is no room for one more: `ed: too many programs run already`. Stop the recording, or one of the others, and type it again.

What comes from a server can't do more than these commands need. `ed` only writes files that you name, `patch` only those that you name or that are in its folder, `floppy` only the one that you name, `cpio` only what is below the folder it works in. What Flyback starts by itself (`autoexec.sh`, `bin`) and
what games and apps keep (`/saves`, for example) is only open to `patch`, `cpio`, `gopher`, `gemini`, `news` and `ftp` if you name it or are in that folder. And if a server out there leads to a device in your own network, Flyback asks before it goes there.

## Network

More about pairing, BBS systems and safety: [network.md](network.md).

- **From a PC to here**: type `ssh pair`, then `ssh ADDRESS` on the PC, and say yes on the device. After that the same shell is on the PC, and `scp` and `sftp` bring files. A device without a screen: put the public key of the PC into the file `system/ssh/authorized_keys` on the card.
  A question that the shell asked in a terminal ends with its connection. While one is open, `ssh ADDRESS COMMAND` says so after a second and ends with 1.
- **From here to a computer**: `ssh user@name`. `ssh key` shows the key that has to be let in there.
- **BBS systems**: `telnet name port`, with `-t petscii` as a C64 and `-t amiga` as an Amiga. F9 sends and gets files. `dial add` keeps an address, `dial` shows the list,
  `dial name` calls. You hear the modems meanwhile, [unless you don't want to](network.md#bbs-systems).
- **Files from the web**: `wget http://nas/new.d64` keeps one, `curl -s http://nas/list.txt | head -n 5` shows one; `-o` says the name, `-L` goes on if the server leads elsewhere, `-d` sends a form. Both know
  http and [https](https.md), and there is no switch to accept a wrong certificate. Whoever types an address may call devices at home, too; a server out there can't lead to them.
- **The old services**: `gopher` for menus and texts from before the web, `gemini` for its younger brother, `news` for the Usenet, `irc` to talk with people, `finger`, `whois`, `tftp`, `ftp name`, or `ftp ftp://name/path` in one line: see [classics.md](classics.md).
- **Files over SSH**: `scp kim@pc:music/song.mod /home` gets one, `scp -r /home/pictures kim@pc:` brings a folder. Keys and known computers are those of `ssh`; `*` and `?` work there, too. A file is here only once all of it came.
- **Programs**: `get tetris` looks for them in the Internet Archive, CSDb and places of your own, and loads them to where their system looks: see [get.md](get.md).
- **A picture each time**: `art` shows a painting made of letters, with who has painted it: see [classics.md](classics.md#art).
- **The own address**: `ip` shows it, `ip set` gives a fixed one, on trial at first: see [network.md](network.md#the-address).
- **Is it there?** `ping name`, `nslookup name`, `traceroute name`.
- **Apps in the internet, and your files**: an app that wants to go there, or one by others that wants more of your files than its own and the one you gave it, asks once, at the TV set, and Flyback keeps the answer. `allow` shows what each may, `allow set weather yes`, `no` or `ask`
  changes it. Apps never reach the devices at home, only the world outside. An app by others asks again when there is a new version of it.
- `receive` shows the [picture of a PC](from-a-pc.md) that sends one.

## Scripts

A text whose name ends in `.sh` holds lines as you would type them, and its name starts it, without the `.sh`. In `/home/bin` it is found from every folder:

```sh
mkdir /home/bin
edit /home/bin/evening.sh
```

What a word at the beginning of a line means is looked for in this order: words of the shell (`if`), your functions and short names (`alias`), the built-in commands, settings (`volume`), and then the
folders in `$PATH`, one after the other. That is `/home/bin:/apps` at first, so the name of an app starts it, too: `ringlet`. `PATH=$PATH:/usb/STICK/bin` adds a folder. Behind them come the folder you are in
and `/programs`; `./name` always means the one here. `type name` says what it is and where. A text without `.sh` is a script if it begins with `#!/bin/sh`, and in the folders of `$PATH` also if its name has no ending at all.

It is the language of every Unix shell, so what you find in books mostly works. `x=5` keeps a value and `$x` is it, `$1` is the first word behind the script's name. `help script` has
the rest on a few lines.
`sh file` runs a script whose name doesn't end in `.sh`, too.

Programs of your own work the same way: one in C or Rust in `/home/bin` is a command, in pipes and scripts, too. [tools.md](tools.md) says how to make one in five minutes. It sees the files that you
name, for others and for the internet it asks once, and `allow` shows the answers.

### One way to type

All commands follow the same rules:

- The command, then options, then what it works on, then where to: `cp -r texts /usb/STICK`.
- An option is a `-` with one letter. Several may stand together (`ls -lt`), `--` ends them. A letter is that of the Unix command which does the same: `-f` doesn't ask, `-r` is with all folders, `-n` a number or a name, `-t` the kind, `-s` the size, `-o` the file to write. Many have the long name of GNU, too: `--force`, `--recursive`, `sort --key=size`.
- `-h` and `--help` say how a command or a setting is used, like `help NAME`. A few have a `-h` of their own, as everywhere: `ls`, `df`, `du`, `free`, `sort`, `grep`, `poweroff`, `whois`.
- What is set has its name, its value and then pairs of a name and a value, in any order: `tick beep volume 40 pitch 800`, `geometry x 2 y -1`, `set saver clock after 5`. One of them is enough: `tick pitch 900`. If one is wrong, none is
  set.
- Without a word it says how it is, as one would type it, and what else there is behind a `#`: `tick beep volume 40 pitch 800  # or off, tick or click`. With the name of a part it says only that: `tick volume`. Lists and tables stay what they
  are (`mode`, `geometry`, `dial`), and a few things are done at once instead: `overlay`, `fast`, `rewind`.
- Commands for what stays have a verb behind their name, as `ip` and `git` have: `list`, `add`, `remove`, `set`, `on`, `off`. Without one they tell what there is: `bluetooth`, `dial`, `ssh`, `allow`, `home`.
- Mistakes go to the error output. `$?` is 0 if it went well, 1 if not or if nothing was found, 2 if it was typed wrongly, 127 if there is no such command, 130 if it was stopped.
- Older names of settings go on working: `tick-volume 40` is `tick volume 40`.

Up to 0.3.0 some of Flyback's own commands were typed in another way. That is over, and whoever types it is told the new one:

| up to 0.3.0 | now |
|---|---|
| `format 1 exfat NAME` | `format -t exfat -n NAME 1` |
| `mkdisk save.adf Games` | `mkdisk -n Games save.adf` |
| `mkdisk work.hdf 20M` | `mkdisk -s 20M work.hdf` |
| `home /usb/NAME`, `home card` | `home set /usb/NAME`, `home set card` |
| `mode start 576i50` | `mode -s 576i50` |
| `disk 2 2`, `disk none 2` | `disk -d 2 2`, `disk -d 2 -e` |
| `reset new` | `reset -n` |
| `button a fire auto 3` | `button -r 3 a fire` |
| `allow weather no` | `allow set weather no` |
| `tftp nas get file` | `tftp get nas file` |
| `ssh hosts remove NAME` | `ssh forget NAME` |
| `ssh forget 1`, `wifi forget NAME`, `bluetooth forget 1` | `remove` instead of `forget` |
| `ls \| sort size` | `ls \| sort -k size` |
| `head 5`, `tail 5` | `head -n 5`, `tail -n 5` |

What the menu has written into `autoexec.sh` is changed by Flyback itself, with the first start. Lines that you wrote are yours: change them where a start says so.

What is there and what isn't, compared with other systems: [posix.md](posix.md).

**Not so loud, large letters, and a game.** `evening` starts Galaga, `evening krakout` another one:

```sh
# evening.sh
volume=15
letters=2
run "${1:-galaga}"
```

**All states into a folder with today's date**, once a day:

```sh
# backup.sh
to="/home/backup/$(date +%Y-%m-%d)"
if [ -e "$to" ]; then
  echo "There is one of today already"
  exit 1
fi
mkdir -p "$to"
cp -r /saves "$to" && echo "$(find "$to" -type f | wc -l) files are in $to"
```

**Any disk will do.** `any` chooses a C64 game by chance, `any amiga` one for the Amiga:

```sh
# any.sh
cd "/games/${1:-c64}" || exit 1
set -- *.d64
[ -e "$1" ] || set -- *.adf
[ -e "$1" ] || { echo "No disks here"; exit 1; }
shift $((RANDOM % $#))
echo "Today it is ${1%.*}"
run "$1"
```

A script that starts a game goes on when the game is frozen or ends. Ctrl+C stops a script.

### With the start

`/home/autoexec.sh` runs by itself when the shell has begun, as if you had typed `. /home/autoexec.sh`: names, `alias` and functions that it makes stay, and it may start a game or an app. The shell comes without a key
then. Nobody is asked anything meanwhile. If a line fails, `autoexec.sh, line 3: ...` says so, and it goes on with the next one.

```sh
# autoexec.sh
alias ll='ls -l'
volume 60
run ringlet
```

### What the menu writes there

What you set in the menu, or with a command that keeps a setting (`volume 40`, `zone cet`, `geometry 288p50 x 2`), also gets into this file, as the line that you would type. These lines have a part of their own, which comes first:

```sh
# --- settings from the menu ---
# Flyback changes the lines of this part when you set something in the menu.
# Your own lines go below it: they run later and win.
volume 40
keyboard US
# --- end of the menu's settings ---
alias ll='ls -l'
run ringlet
```

- Only the line of what you have set is changed, and everything outside of the part stays as it is, byte for byte. You may change lines in the part: the next start takes them. If you take one out, the setting stays as it is: `volume 100` is how to get back.
- Lines of your own below the part win at every start. If one of them says something else than what you have just set, a message names it: `Your own line 9 in autoexec.sh, volume 60, sets this back with each start`.
- The part comes with the first setting that you change, never just by a start or an update. Without a file there is one then. A setting that is as Flyback came has no line.
- It is written some seconds after the last change, beside the old file, and compared before it takes its place: if the power goes, one of them is whole. While the file is open in `edit` or `vi`, it waits until you close that. Other editors (`ed`, or one on a PC)
  write over what has come meanwhile.
- If one of the two marking lines is missing or there twice, if the file is write protected, larger than 64 KB or no text, or if the disk with it isn't there, nothing in it is changed, and a message says so.
- Passwords and keys are never there.

Flyback also keeps all settings on the card in `/system`: for the first picture, which comes before the shell, and for starts that leave the file out. Settings that only a display over HDMI has may stand in the file on a CRT, too. Another `width` or `height` of a mode than the
one on the card wants somebody at the screen who says that it is good: a start doesn't try it and says so. A file with nothing but the menu's part doesn't bring the shell to the screen: the start screen stays until you press a key.

`set -p` prints the same lines at any time, to read them or to take them to another card: `set -p > settings.sh`.

Four things leave it out:

- Shift, held from the start or pressed until the lines about the device are through. Ctrl+C stops it later.
- *Run autoexec.sh* in the menu *Flyback*, or `set autoexec off`, until you switch it on again.
- A start that ended while it ran, or in the first half minute of a game that it started: the next start leaves it out, once, and says so. So a file that stops the device never locks you out. Pulling the plug that early looks the same.
- A new kernel that an update tries for the first time.

## When something is odd

- A command isn't known: `help all` shows them all. Many names from elsewhere (`dir`, `copy`, `del`, `man`) just work, others are answered with the one that is used here.
- Every command says what is wrong in the same way: its name, what it is about, and how it is used. `ls -Q` is answered with `ls: there is no -Q. Use: ls ...`; nothing that was typed is left out silently.
- A game crashed: the shell says why, everything else goes on, and Enter starts it again from its last state.
- "too much": there is no disk that memory could go to, so everything has a limit. One value, or the words of one command: 256 KB. All values, functions and running scripts together: 4 MB. A script: 64 KB. `sort` and `tail`: 10000 lines, about 3 MB. Files behind a pattern: 10000, with `rm -r`, `cp -r` and `find` 70000 at once.
- `ps` lists the games and apps that are open, with their numbers, and below them the parts of Flyback. STATE is `running`, `frozen`, `stored` (its machine had to make room, its state is on the card) or `hangs`.
  CPU% is the share of one of the four processors in the last second, TIME all of it since the start; of a game that is the processor that computes it, not those that help. `top` shows it again
  and again, what is busy first, until a key is pressed. `kill 3` or `kill gal` ends a game or an app at once, also one that hangs: what it did since its last state is lost, the state stays. `stop` is
  the gentle way. [Programs of the shell](#several-programs) that stand still are in the list, too. Parts of Flyback can't be ended.
- `poweroff` (also `shutdown -h now`, `halt`), or *Switch off* in the first menu: games keep their states as with a restart, card, disks and shares are stored, connections and Bluetooth end. Then the screen
  says that the plug can be pulled, for six seconds, and goes dark: the Pi halts. If something can't be stored, because a disk was pulled out, it says so and asks before anything ends. Not in a script. A Pi has no
  switch: to have it back, pull the plug and put it in again. Its red light stays on as long as it has power.
- Ctrl+Alt+Del restarts the device, and so does `reboot`, also over SSH, but not in a script. A game keeps its state, a text that isn't saved is lost. With an imitated machine in front (C64, Amiga, PC ...) it only resets that: Super+space first, then it is the device again, however hung the machine is.
