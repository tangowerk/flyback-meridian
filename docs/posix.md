# POSIX and Beam

The shell is written as POSIX has it, and what people use in short scripts and at the prompt works. It isn't a complete POSIX shell: there are no processes and no users here.
This page says what is there, what isn't, and why. `crates/shell/tests/posix.rs` runs the same scripts in `dash`, in `bash --posix` and here, and compares what they say.

## The language

| | |
|---|---|
| there | `if` `while` `until` `for` `case` `{ }` `( )` functions, `&&` `\|\|` `!` `;` pipes, `$( )` and `` ` ` ``, `$(( ))`, quotes, here documents, `>` `>>` `<` `2>` `2>&1` `>\|`, patterns `* ? [a-z]` |
| values | `$1` `$#` `$@` `$*` `$?` `$-` `$RANDOM`, `${x:-a}` `${x:=a}` `${x:?a}` `${x:+a}` `${#x}` `${x#a}` `${x##a}` `${x%a}` `${x%%a}`, `IFS` |
| commands of the shell | `.` `:` `break` `cd` `alias` `command` `continue` `eval` `exit` `export` `getopts` `local` `read` `readonly` `return` `set -e -u -x -f` `shift` `test` `[` `time` `trap` `type` `unalias` `unset`; `sh file` and `sh -c` |
| from bash | `[[ ]]` with `==` `=~` `<` `&&` `\|\|`, `(( ))`, `$((2 ** 8))`, `function name { }`, `source`, `cd -`, `set -o pipefail`, `${x/a/b}` `${x//a/b}` `${x:1:2}` `${x^^}`, `$'\n'`, `&>`, `<<<`, `{a,b}` `{1..9}` |
| not there | `&` `jobs` `fg` `bg` (one thing runs at a time), `exec 3>file` (only 0, 1 and 2 are known), arrays and `for ((;;))` (bash's own; `for x in a b`, `set -- a b` and `while` do it), `&` at the end of an arm of `case` |

## The tools

| | |
|---|---|
| there | `awk` `basename` `cat` `cmp` `comm` `cp` `cut` `date` `df` `diff` `dirname` `du` `echo` `expr` `find` `fold` `grep` `head` `ls` `mkdir` `mktemp` `mv` `nl` `paste` `printf` `pwd` `rm` `rmdir` `sed` `sleep` `sort` `tail` `tar` `tee` `touch` `tr` `uniq` `vi` `wc` `xargs`; also `tac` `rev` `seq` `realpath` `egrep` `fgrep` |
| no users | `chmod` `chown` `chgrp` `umask` `id` `su`: everything belongs to whoever sits in front of it, and the card (FAT) couldn't remember more. In a script `chmod`, `chown`, `chgrp`, `umask` and `sync` do nothing and are content; who types them is told why |
| no processes | `ps` `kill` `nice` `nohup` `ulimit`; `$$` is always 1. Ctrl+C stops what runs |
| no links | `ln`: FAT has none, so `readlink -f` only tells the whole name |
| not built | `ed` `join` `split` `od` (`hex` is there) `bc` (`awk` calculates) `make` `patch` `at` `cron` |

Options are the usual ones, not all: `help sort` tells which.

- `scp` knows `-r`, `-P` and `-q`; it asks before it replaces a file here, and doesn't go from one other computer to another.
- `curl` and `wget` know http, not https, and the options that scripts use most; `curl` ends with the codes it has elsewhere.
- `gzip` `gunzip` `zcat` `zip` `unzip` are there, too. `tar` reads what GNU, POSIX and old systems write, but no files with holes. It asks before it replaces something (`-U` doesn't, `-k` keeps
  what is there), except in scripts, and `zip` always makes a new file.

- `sed` has all commands but `w`, and `-n -e -f -E -i`.
- `awk` has the whole language but `system()`, `|` and `>` inside a program; put them behind it. `getline < file` works.
- `find` has `-name -path -type -size -mtime -newer -empty -mindepth -maxdepth -prune -print`, `!`, `-o` and `( )`. `-exec` and `-delete` stand at the end.
- `xargs` takes names out of `ls` and `find` as whole ones, whatever spaces they have.
- `tail -f` follows one file, and looks every second. `cp -p`, `cp -a` and `mkdir -m` are taken, but a copy has the time it was made.

## Different on purpose

- Large and small letters are the same in names and patterns of files, as on the card (`find -name`, `*.TXT`, `ls | sort`). `grep`, `sed`, `awk`, `case` and the
  lines of a text in `sort` know the difference: `grep -i` and `sort -f` are the way without. `sort` has the order of the letters' numbers, as with `LC_ALL=C`: `B` before `a`.
- `$((010))` is 10, not 8, so that `$(( $(date +%m) + 1 ))` works in August, too.
- A command that fails leaves the file behind its `>` as it was.
- `read` is content with a last line that has no line feed.
- `a=2 eval ...` and the like: the value doesn't stay afterwards.
- `rm` asks at the prompt. In a script it doesn't.
- `\x41` and `\101` make letters, not bytes.
- `trap` is for scripts and `( )`. There are no signals but the end and Ctrl+C.

## Limits

Everything has one, because there is no disk that memory could go to: 256 KB for a value, 4 MB for all, 100 functions or scripts inside each other. `awk` has 3.5 MB for its values, 20000 fields
in a line and 200 functions inside each other. `sort`, `tac` and `diff` take 10000 lines. Lines of more than 1000 letters are split by all but `sed`, `awk`, `diff` and the like.
