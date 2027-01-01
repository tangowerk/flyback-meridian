A script is a text with lines as you would type them. Its name ends in `.sh`.

### Your first one

```sh
mkdir /home/bin
edit /home/bin/evening.sh
```

Type this, save it with `Ctrl` + `S`, and leave with `Escape`:

```sh
# evening.sh
volume=15
letters=2
run ringlet
```

`evening` starts it now, from every folder.

### Something to choose

`$1` is the first word behind the name of the script. This one starts any C64 disk, or with `any amiga` one for the Amiga:

```sh
# any.sh
cd "/games/${1:-c64}" || exit 1
set -- *.d64
[ -e "$1" ] || set -- *.adf
[ -e "$1" ] || { echo "No disks here"; exit 1; }
shift $((RANDOM % $#))
run "$1"
```

It is the language of every Unix shell, so what you find in books mostly works. `help script` has the rest on a few lines.

### With every start: autoexec.sh

`/home/autoexec.sh` runs by itself after the start:

```sh
# autoexec.sh
alias ll='ls -l'
volume 60
run ringlet
```

The menu keeps its settings in this file, too, in a marked part at the top {next}. Write your own lines below it: they run later, and win.

So the device can begin with your game, your clock or your radio. If a line fails, Flyback says which one and goes on with the next.

### Start without it

- Hold `Shift` while Flyback starts.
- Or switch off *Run autoexec.sh* in the menu *Flyback*.

A file that stops the device never locks you out: if a start ended while it ran, the next one leaves it out once.

### Programs in C and Rust

Programs of your own work like commands, in pipes, too. `tcc`, a C compiler, is on the card. [Hello in five minutes](docs:tools.md)
