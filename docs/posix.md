# POSIX and Beam

The shell is written as POSIX has it, and what people use in short scripts and at the prompt works. It isn't a complete POSIX shell: there are no processes and no users here.
This page says what is there, what isn't, and why. `crates/shell/tests/posix.rs` runs the same scripts in `dash`, in `bash --posix` and here, and compares what they say.

## The language

| | |
|---|---|
| there | `if` `while` `until` `for` `case` `{ }` `( )` functions, `&&` `\|\|` `!` `;` pipes, `$( )` and `` ` ` ``, `$(( ))`, quotes, here documents (also inside `$( )`), `>` `>>` `<` `2>` `2>&1` `>&2` `>\|` `<&-` `2>&-`, patterns `* ? [a-z] [!a-z]` |
| values | `$1` `$#` `$@` `$*` `$?` `$-` `$$` `$0`, `$HOME` `$PWD` `$OLDPWD` `$PATH` `$IFS` `$USER` `$SHELL` `$TERM` `$PPID` `$LINENO` `$OPTARG` `$OPTIND`, `${x:-a}` `${x:=a}` `${x:?a}` `${x:+a}` `${#x}` `${x#a}` `${x##a}` `${x%a}` `${x%%a}` |
| commands of the shell | `.` `:` `break` `cd` `alias` `command -p -v -V` `continue` `eval` `exec` `exit` `export` `getopts` `hash` `local` `read -r` `readonly` `return` `set -e -u -x -f -a` `set -- a b` `shift` `test` `[` `time` `trap` `type` `unalias` `unset`; `env` `printenv`; `sh file`, `sh -c`, `sh -e -u -x -n`, and `#!/bin/sh -e` in the first line |
| from bash | `[[ ]]` with `==` `=~` `<` `-v` `&&` `\|\|`, `(( ))`, `let`, `for ((i = 0; i < 5; i++))`, `$((2 ** 8))`, `function name { }`, `x+=text`, `declare -i -r -x -g -p -F` (and `typeset`), `read -p -s -n -t -d`, `printf -v` and `%q`, `source`, `cd -`, `set -E` and `-o pipefail`, `trap ... ERR`, `;&` and `;;&` in `case`, `${x/a/b}` `${x//a/b}` `${x:1:2}` `${x^^}` `${x,,}` `${!x}`, `$RANDOM` `$SECONDS` `$COLUMNS` `$_`, `$'\n'`, `&>` `>&` `\|&`, `<<<`, `{a,b}` `{1..9}` |
| names below `/dev` | `/dev/null` everywhere, `/dev/zero` to read. `/dev/stdin`, `/dev/stdout`, `/dev/stderr` and `/dev/tty` (whoever sits there) behind `<`, `>` and `2>`; `-` and `/dev/stdin` as the only file of a command are the pipe |
| not there | `&` `jobs` `fg` `bg` (one thing runs at a time; `wait` has nothing to wait for), `exec 3>file` (only 0, 1 and 2 are known), arrays (`set -- a b` and `$1`, or lines in a text do it), `<( )` (a file in between), `select`, `coproc`, `shopt`, `!!` (arrow up), `fc`, `times`, `set -v -o noclobber`, `trap` for DEBUG and RETURN |

### Codes and errors

0 is a yes, 1 a no or something that didn't work, 2 a command that was used wrongly (and any error of `grep`, `diff`, `cmp`, `sort`, `test`, `ls`, `awk`, `sed`, `expr`, where 1 is an answer),
126 a script for another language, 127 a name that nobody knows, 130 stopped by Ctrl+C, 142 `read -t` when nobody typed. If one of several files isn't there, the rest is done all the same, the error
names it, and the code says so. A program that failed badly ends with 132 to 139, see [tools.md](tools.md#what-it-is). An error in the middle of a pipe is told, but only `set -o pipefail` counts it.

### Names of commands

A name alone is looked for among the words of the shell, functions and short names, its own commands, then in the folders of `$PATH` (`/home/bin:/apps`), then in the folder one is in and in `/programs`,
and at last among names of other systems (`dir`, `copy`). So a script can't replace `ls`; `PATH=` finds no scripts and apps, but all commands. `/bin/sh`, `/usr/bin/env` and the like are the
commands here. A script needs no `chmod`: its ending `.sh` or its first line is enough. Neither does a [program of your own](tools.md), which is known by its first bytes.

## The tools

| | |
|---|---|
| there | `awk` `basename` `bc` `cat` `cmp` `comm` `cp` `cut` `date` `df` `diff` `dirname` `du` `echo` `expr` `find` `fold` `grep` `head` `join` `less` `ls` `mkdir` `mktemp` `mv` `nl` `od` `paste` `printf` `pwd` `rm` `rmdir` `sed` `sleep` `sort` `split` `strings` `tail` `tar` `tee` `touch` `tr` `uniq` `vi` `wc` `xargs`; also `tac` `rev` `seq` `realpath` `egrep` `fgrep` `man` `tree` `stat` `file` `watch` `free` `uptime` `uname` `hostname` `cal` `md5sum` `sha256sum` `base64` `xxd` `yes` |
| no users | `chmod` `chown` `chgrp` `umask` `id` `su`: everything belongs to whoever sits in front of it, and the card (FAT) couldn't remember more. In a script `chmod`, `chown`, `chgrp`, `umask`, `ulimit` and `sync` do nothing and are content; who types them is told why |
| no processes | `nice` `nohup`; `$$` is always 1. Ctrl+C stops what runs. `ps` and `top` show the games and apps that are open and the parts of Beam (options like `aux` and `-ef` change nothing), `kill` ends a game or an app by its number or name; signals (`-9`) make no difference |
| no links | `ln`: FAT has none, so `readlink -f` only tells the whole name |
| not built | `ed` `make` `patch` `at` `cron` |

Options are the usual ones, not all: `help sort` tells which.

- `scp` knows `-r`, `-P` and `-q`; it asks before it replaces a file here, and doesn't go from one other computer to another.
- `gopher` has the keys of a browser, not those of the old client; `-p` is for scripts.
- `finger` only asks other computers: nobody is logged in here. `whois` knows only `-h`, `tftp` only one file in a line.
- `ftp` is always passive and has no TLS, no macros and no `~/.netrc`; `-u` brings files, as in BSD.
- `curl` and `wget` know http, https and ftp, and the options that scripts use most (not `-k`: a wrong certificate is always a no); `curl` ends with the codes it has elsewhere.
- `gzip` `gunzip` `zcat` `zip` `unzip` are there, too. `tar` reads what GNU, POSIX and old systems write, but no files with holes. It asks before it replaces something (`-U` doesn't, `-k` keeps
  what is there), except in scripts, and `zip` always makes a new file.
- `sed` has all commands but `w`, and `-n -e -f -E -i`, `-i.bak` too.
- `awk` has the whole language but `system()`, `|` and `>` inside a program; put them behind it. `getline < file` works.
- `find` has `-name -path -type -size -mtime -newer -empty -mindepth -maxdepth -prune -print`, `!`, `-o` and `( )`. `-exec` and `-delete` stand at the end.
- `xargs` takes names out of `ls` and `find` as whole ones, whatever spaces they have.
- `less` reads only as far as somebody goes, and keeps 16 MB. In a pipe, a file or a script nobody can turn pages: there it is `cat`.
- `bc` has the language of GNU's with `-l`, but numbers of 4000 digits at most, no `read()` and no arrays as parameters. Statements before a `quit` in the same line still count.
- `od` shows one kind of numbers at a time. `stat -c` knows `%n %s %F %y %Y`.
- `date` has `-d` with `2026-12-31 18:00`, `@0`, `yesterday`, `+2 weeks`, `3 days ago`, `next month`, and `-u -r -I`; `%N` is always 0, since the clock knows whole seconds. It can't be set:
  the network does that.
- `cp -i`, `mv -i` and `rm -i` ask whoever sits there, or take the answers out of the pipe; in a line that comes over SSH nobody is asked, and nothing is replaced or removed.
- `seq` counts in whole numbers. `du` counts bytes, not blocks of the card.
- `tail -f` follows one file, and looks every second. `cp -p`, `cp -a` and `mkdir -m` are taken, but a copy has the time it was made.

## Different on purpose

- Large and small letters are the same in names and patterns of files, as on the card (`find -name`, `*.TXT`, `ls | sort`). `grep`, `sed`, `awk`, `case` and the
  lines of a text in `sort` know the difference: `grep -i` and `sort -f` are the way without. `sort` has the order of the letters' numbers, as with `LC_ALL=C`: `B` before `a`.
- `$((010))` is 10, not 8, so that `$(( $(date +%m) + 1 ))` works in August, too.
- A command that fails leaves the file behind its `>` as it was, unless it could do a part: one of several files that isn't there is only told.
- `read` is content with a last line that has no line feed.
- `a=2 eval ...` and the like: the value doesn't stay afterwards.
- `set` alone shows the settings of the device, and `set volume 40` changes one; `declare` shows the values. In a script `set a b` is `set -- a b`, unless `a` is the name of a setting.
- `exec > file` at the prompt counts only for its line.
- `read -d ''` takes a line in a loop behind `find -print0`, where a name is a line, and a text that is only for it as a whole.
- What runs with `>` has its own `exec`: `{ exec > a; } > b` leads nobody else into `a`.
- `rm`, `cp` and `mv` ask at the prompt before something is lost. In a script they don't, but with `-i`.
- `wc` alone at the prompt says a sentence (`5 lines  6 words  30 bytes`); in front of a pipe, in a script or with an option it has the usual numbers.
- `ls` shows folders first, and what is in several of them as one list, without their names; `ls -R` has the names.
- `\x41` and `\101` make letters, not bytes.
- `trap` is for scripts and `( )`. There are no signals but the end, Ctrl+C and `ERR`, which is a command that failed.

## Limits

Everything has one, because there is no disk that memory could go to: 256 KB for a value, 4 MB for all, 100 functions or scripts inside each other, fewer if they call each other in long pipes. `awk` has 3.5 MB for its values, 20000 fields
in a line and 200 functions inside each other. `sort`, `tac` and `diff` take 10000 lines. Lines of more than 1000 letters are split by all but `sed`, `awk`, `diff` and the like.
