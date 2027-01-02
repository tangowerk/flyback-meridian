The shell is the line you type into. It answers on the same page, and its answers are alive: names can be opened, values can be changed.

### Three lines to begin with

```sh
ls                  # what is here
cd /games/c64       # go there; cd .. is one up, cd alone is /home
run gal             # start the only game whose name begins like that
```

Large and small letters are the same in names of files and commands. A name with spaces needs quotes, and `Tab` puts them there.

### Let it finish your words

`Tab` finishes names, commands, settings and options. If several fit, `Tab` again goes through them. The grey rest behind the cursor is a guess: `→` takes it.

### Work with the answers

`Tab` on an empty line, or `Shift` + `↑`, goes up into the answers. The arrows move, `Enter` opens, and `Escape` comes back to the line.

Hold OK on a remote, or press the right mouse button, to see what else can be done: a file can be opened, renamed or deleted, a game has states and a reset.

### Change a setting

```sh
volume              # a slider
volume 40           # 40 at once
set                 # all settings
```

### Put commands together

`|` gives what one command says to the next one. `>` writes it into a file, and `>>` adds it at the end.

```sh
ls /games/c64 | grep -i maze       # still games: Enter starts them
find / -name "*.d64" | wc -l       # how many disks there are
date >> diary.txt
```

Most commands that you know from Unix are there: `grep`, `sed`, `awk`, `sort`, `diff`, `find`, `tar` and many more. [What is there and what isn't](posix)

### Get help

| | |
|---|---|
| `help` | All commands on one page |
| `help files` | A line for each command of a group |
| `help cp` | How one is used, with examples |

If you type something wrong, the command says what, and how it is used.

{old}
### Ways to type that have changed

With the next release some of Flyback's own commands are typed as on Unix {next}. This manual has the new way already. Until then, type the old one:

| Up to 0.3.0 | From then on |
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

Whoever types the old way later is told the new one. Look through your own scripts, too.
{/old}

### The status line

The line below the text shows the folder you are in, what plays, and the time {next}.{old} Until then the clock is in the menu bar.{/old} `set status off` switches it off.

### Larger letters

`columns 40` makes the text large enough for the sofa, and `columns 80` small again.

### Letters that come slowly

Text comes in at 300 baud, as on a terminal of the 70s, and ticks while it does. Any key shows the rest at once. `baud 2400` is faster, and `baud off` ends it.
