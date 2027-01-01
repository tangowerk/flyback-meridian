# Write a program for Flyback's shell

Flyback's [shell](shell.md) runs programs of your own, in C, Rust or whatever else makes programs for 64 bit ARM. Such a program gets words, reads and writes, and ends with a number, as on
every Unix, so it works in pipes, redirections and scripts like a command of the shell. For something with pictures and sound that fills the TV set there are [apps](apps.md).

## Hello in five minutes

You need a PC with Linux, a C compiler for ARM, and `flyback`, the program in `flyback-tools-x86_64-linux.tar.gz` of the
[release](https://github.com/tangowerk/flyback-meridian/releases) (or `cargo run -p flyback-tool --` in Flyback's repository). The compiler is one package:
[zig](https://ziglang.org/download/), which has a complete C compiler in it, or `gcc-aarch64-linux-gnu` (Debian, Ubuntu), `aarch64-linux-gnu-gcc` (Arch).

```sh
flyback app new --c hello       # a folder with hello.c
flyback app build hello         # hello/hello, the program
scp hello/hello flyback:/home/bin/ # or put the card into the PC
```

On Flyback:

```sh
hello Kim
ls | hello -
```

If `qemu-aarch64` is there (package `qemu-user`), `qemu-aarch64 hello/hello Kim` runs the same file on the PC.

`flyback app new --rust hello` makes the same in Rust, with all of its standard library but threads and the network; once before it: `rustup target add aarch64-unknown-linux-musl`.

`flyback app build FOLDER` compiles all `.c` files of the folder. What else the compiler is to be told stands in `flags.txt`. A larger project with a makefile of its own takes
`flyback app cc` for its compiler: `make CC="flyback app cc"`. It takes the words of every other one and adds what Flyback needs. `FLYBACK_CC` names another compiler (until 0.2.0 that was `BEAM_CC`, which still
counts). Without `flyback` it is

```sh
aarch64-linux-gnu-gcc -static-pie -O2 -s hello.c -o hello
zig cc -target aarch64-linux-musl -static -pie -O2 -s hello.c -o hello
```

Examples: [hello-c](../examples/hello-c), [hello-rust](../examples/hello-rust), [factor](../examples/factor) (words and pipes), [life](../examples/life) (the whole screen), [domain](../examples/domain) (the network),
and [Rogue](../vendor/rogue), a game of 1980 with 30 files, which is on the card image: `rogue`.

## What it is

A static program for Linux on ARM64: Flyback answers the calls that such a program makes to its system, as far as they make sense here. So the C library is a proven one,
musl with zig, glibc with gcc, and the same file runs on a Raspberry Pi with Linux. Your program is under a licence of your choice: it links nothing of Flyback (the small curses is MIT-0).

| There is | There isn't |
|---|---|
| words, `getenv`, `exit`, `stdin`, `stdout`, `stderr`, `isatty` | `fork`, `exec`, `system`, `popen`: one program is one program |
| `malloc`, up to about 75 MB | threads |
| files and folders: `fopen`, `open`, `opendir`, `stat`, `mkdir`, `remove`, `rename` | rights and owners, links |
| `time`, `localtime`, `clock`, `sleep`, `nanosleep` | signals from outside (`signal` and `raise` work inside) |
| `math.h`, `setjmp`, `getopt`, `errno`, random numbers | `mmap` of files |
| calls to other computers, by [names of files](#the-network) | `socket`, `getaddrinfo` |
| `tcsetattr`, `poll` and `select` on the keyboard, the size of the screen | shared libraries |

A call that Flyback doesn't know fails with `ENOSYS`.

- **Memory.** All programs that run at one time share 80 MB, at most eight of them. On a Pi with 1 GB they and a [recording](record.md) can't be at once.
  `sysinfo` says how much there is and how much is free.
- **Files** are kept in memory while they are open, up to 16 MB of them, and come to the card with `fclose` or at the end: either all of the new file or the old one, also if somebody pulls the plug.
  Larger ones are read and written in pieces, in order.
- The last 16 MB of the card stay free for Flyback: before that writing fails with `ENOSPC`, "the card is full".
- **Time.** It runs when nobody else needs the fourth processor, in slices of a few milliseconds. So it may compute as long as it likes, a game beside it still has its sound, and the
  start of a small one takes about a millisecond. While a game has the screen the shell stands still, and its programs with it; those of somebody who came over SSH go on.
- **The end.** Ctrl+C ends it, `kill` too (`ps` shows it), and whatever is open then isn't stored. Codes as elsewhere: 126 it can't start, 130 Ctrl+C, 132 an instruction that there isn't, 134 `abort`, 137 no memory,
  139 an address that isn't its own; then a line says where, for `addr2line -e`.

## Whose files

A program sees and changes without a question

- what stands on its command line, also as `--out=file` and `-ofile`, and everything below a folder that stands there,
- what comes through the pipe, and where the shell leads what it says,
- its own folder, `/home/tools/NAME`: that is `$HOME` for it, and it is made when something is first written there,
- files in `/tmp` that it has made itself, and the names (not the contents) in the folder one is in.

For everything else the shell asks once (Enter alone says "Not now"), and Flyback keeps the answer for this one program; a new version of the file asks again. `allow` shows what was said, `allow set hello yes`, `no` or `ask` changes it. Where
nobody can be asked, in a line that comes over SSH or at the start, it doesn't get the file and says so. Not even then does it write into Flyback's own files (`/system`), `/apps`, `/saves`,
`/home/bin`, `/home/autoexec.sh` or what the Pi starts from; keys and passwords it never reads.

So `mytool notes.txt` just works, and a program from somewhere can't look around in secret. What it is told it may do: whoever types `mytool /` has given it everything.

## The network

A line to another computer is a file with a name like in bash: `/dev/tcp/HOST/PORT`, and `/dev/tls/HOST/PORT` with TLS on it, as for https, where Flyback looks up the name and checks the certificate.

```c
int line = open("/dev/tls/example.org/443", O_RDWR);
if (line < 0) return perror("example.org"), 1;
dprintf(line, "GET / HTTP/1.0\r\nHost: example.org\r\n\r\n");
while ((n = read(line, bytes, sizeof bytes)) > 0) write(1, bytes, n);
close(line);
```

`poll` and `select` wait for it and the keyboard at the same time. Up to six at once.

The first call of a program is a question to the person: may it use the internet? The answer is kept as for files, `allow set hello internet yes` says it before. A computer at home (`nas`, `192.168.1.5`)
has to stand on the command line besides, and mail (ports 25, 465, 587) is for none. Which program was turned down, and why, the shell says by itself.

## The terminal

What a program says are lines in the shell, with a question at the end if there is one (`printf("Name? "); fgets(...)`). Colours and other codes are left out there. As soon as it wants
every key by itself (`tcsetattr` without `ICANON`) or puts letters somewhere (`ESC [ row ; column H`), it gets the whole screen: 80 columns and 25 rows, or what fits into the window over SSH, as an `xterm` with 256
colours, UTF-8 and a mouse. F9 is for Flyback: it ends the program. A TV set shows no more than about 25 rows well, and letters on black are easier to read than dark blue.

The kit has a small curses for this: `#include <curses.h>`, and `-lcurses` for `flyback app cc` (`build` sees it by itself). Windows, colours, keys, `printw`, boxes; no pads, no terminfo. With a controller
the cross gives arrows and the first button Enter; the second opens the menu that ends the program.

```c
#include <curses.h>

int main(void) {
    initscr(); raw(); noecho(); keypad(stdscr, TRUE);
    mvprintw(12, 30, "Any key ends this");
    getch();
    endwin();
}
```

## A compiler on Flyback itself

[TinyCC](https://repo.or.cz/tinycc.git) is on the card image: `/home/bin/tcc`, with its headers and libraries in `/home/tools/tcc`, 5 MB in 230 files. It is the work of others (LGPL, with musl under the MIT licence;
its source is beside each release). An update doesn't bring it to a card that is there already: unpack `programs.zip` of the release, then `scp -r home ADDRESS:/`. Without a PC:

```sh
edit hello.c
tcc hello.c -o hello && ./hello
tcc life.c -lcurses -o /home/life
```

It needs about a fifth of a second for `hello.c` on a Pi 4. It hardly optimizes: of our two trials one was as fast as from a large compiler, the other a fifth slower. Everything on this page holds for them. `tcc -run` isn't possible here: no program may make code and run it by itself. `n++` and `n += 1`
on an `_Atomic` variable aren't atomic in it, `atomic_fetch_add` is.
If a file is too much for it, it names the file and the line: `big.c:17: error: memory full: 12 of 80 MB are free, 65 are needed at once`.

## Trouble

| It says | Then |
|---|---|
| it wants to be at a fixed address | `-static-pie` is missing (zig: `-static -pie`) |
| it needs shared libraries | the same |
| a program for another processor | the compiler was the PC's own |
| no such command | it isn't in `/home/bin`, or a command of the shell has that name: those go first, `./name` means yours |

`flyback app check FILE` tells the same on the PC.
