# The profiles of the kernel and of the apps

A profile says how often each branch is taken while a machine runs. With it the compiler puts together what runs together: on a Raspberry Pi 4 a
C64's picture takes 22 % less time, a NES's 15 %, a Neo Geo's 11 %, an Amiga's 9 %, a PC's 3 to 5 %, the player's 4 %, and Ringlet's as long as before (`scripts/bench.py`, 2026-12-30). Of a Super Nintendo it is 5 % for most, 11 and 30 % for
cartridges with a processor of their own, and nothing where the chips for the picture have as much to do as they can (2027-01-01). What
has been translated runs as before, and that is most of a PC.

`crates/apps/profile` has one for each app that computes much (`busy` in `scripts/apps.sh`, which uses them): the Amiga, the C64, the Neo Geo, the NES, the PC, the player and the Super Nintendo. The other apps wait or have
little to do; they are built for size, without one. `kernel.profdata` is for what the kernel does with all of them: it asks them, understands their answers, and brings their pictures to the screen. It also plays the music of the start screen.
`scripts/build.sh` uses it for every kernel: installed ones, those of the tests, those of CI.

Each app has its own, because they have crates in common, `crates/emu` above all, and spend their time at other places in them. And what is worth its room is measured against all
that is in the profile: beside a Neo Geo and a PC hardly anything of a C64 was, and it took 7 % longer.

## What it is made from

Only from programs of our own, which are in this repository or made up by `crates/emu-check` (`samples()`), and never from a game: the test programs of the C64,
the Amiga and the NES, cartridges for the Super Nintendo that do nothing but work (`crates/emu-check/src/snes.rs`), a disk that boots a PC, two programs that keep a PC busy (`crates/emu-check/pc`, `crates/pc/tests`), the songs for the player, the pictures for
the viewer, Ringlet, and a cartridge for the Neo Geo that is as busy as a game (`neogeo::busy`). 150 pictures each, with marks to go back to, a few steps back, the picture after the next one, and quickly
forward, and for the kernel also how core 0 draws them. In the file are names of functions and numbers, nothing else.

## Making it anew

    scripts/profile.sh          # about 6 minutes; commit every .profdata and made-by.txt
    scripts/profile.sh --check  # do all systems compute the same with it?

1. Build `crates/emu-check/train` with counters in every function, for the kernel's own target, once with the kernel's settings and once with those of the apps: with other levels, or for
   Linux, the compiler would put other functions into each other, and the counts would fit no more. With the kernel's settings for all, a C64's most used function had none.
2. Link it into a program for Linux, run it with `qemu-aarch64`, once for the kernel, with the player, the viewer and Ringlet, and once for each app. Its clock is made up, so the
   counts are the same each time.
3. Take out the program's own functions, those of crates that never get a profile, and for the kernel what only guests do. Write the profiles.
4. Build the kernel and the apps with them and note in `made-by.txt` the compiler, how many of the functions are there by name, and how many fit.

It ends with an error if a whole crate of a profile isn't in what is built with it by name. The first profile was made with an old build of four crates, whose functions
had other names: everything ran, but the NES and the player gained nothing. Only `scripts/profile.sh` looks for that, no build does.

It is time for that when `scripts/build.sh` or `scripts/apps.sh` warns, and after a change to what takes most of an emulator's time.

## When it is old

- A function that has changed or has another name is compiled as without a profile. Both scripts say how many still fit, and warn below 90 % of those that did at first.
- With another version of Rust none fits, as the names of functions depend on it: both warn and build without. CI installs the version in
  `made-by.txt`. After an update of Rust: `scripts/profile.sh`.
- `cargo build`, `FLYBACK_PROFILE= scripts/build.sh` and `FLYBACK_APPS_PROFILE= scripts/apps.sh` don't use it.
- `scripts/rustc-names.sh` gives functions names that don't depend on the folder or on our version, and hands the profile only to the crates that compute
  pictures of games. In the shell, the terminal and the kernel's own crate it made 156 KB more of code that nobody waits for, and Ringlet, which is built
  for size, was 18 % slower with it. A new system has to be added to the list there, and if it is an app, to `busy` in `scripts/apps.sh` and to `apps` and `words` in
  `scripts/profile.sh`.
