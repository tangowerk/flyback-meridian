# The kernel's profile

`kernel.profdata` says how often each branch is taken while the emulators run. With it the compiler puts together what runs together: on a Raspberry Pi 4 a
C64's picture takes 22 % less time, a NES's 15 %, an Amiga's 9 %, the player's 4 %, a PC's 2 %, and Ringlet's as long as before (`scripts/bench.py`, 2026-12-30). `scripts/build.sh` uses it for every kernel: installed ones, those of the tests, those of CI.

## What it is made from

Only from programs of our own, which are in this repository or made up by `crates/emu-check` (`samples()`), and never from a game: the test programs of the C64,
the Amiga and the NES, a disk that boots a PC, two programs that keep a PC busy (`crates/emu-check/pc`, `crates/pc/tests`), the songs for the player, the pictures for
the viewer, and Ringlet, which is part of the kernel. 150 pictures each, with marks to go back to, a few steps back, the picture after the next one, and quickly
forward, and then how core 0 draws them. In the file are names of functions and numbers, nothing else.

## Making it anew

    scripts/profile.sh          # about 3 minutes; commit kernel.profdata and made-by.txt
    scripts/profile.sh --check  # do all systems compute the same with it?

1. Build `crates/emu-check/train` with the kernel's settings and counters in every function, for the kernel's own target: for Linux the compiler would put
   other functions into each other, and the counts would fit no more.
2. Link it into a program for Linux, run it with `qemu-aarch64`. Its clock is made up, so the counts are the same each time.
3. Take out the program's own functions, write the profile.
4. Build the kernel with it and note in `made-by.txt` the compiler and how many of the functions are in the kernel by name.

It ends with an error if a whole crate of the profile isn't in the kernel by name. The first profile was made with an old build of four crates, whose functions
had other names: everything ran, but the NES and the player gained nothing. Only `scripts/profile.sh` looks for that, no build does.

It is time for that when `scripts/build.sh` warns, and after a change to what takes most of an emulator's time.

## When it is old

- A function that has changed or has another name is compiled as without a profile. `build.sh` says how many still fit, and warns below 90 %.
- With another version of Rust none fits, as the names of functions depend on it: `build.sh` warns and builds without. CI installs the version in
  `made-by.txt`. After an update of Rust: `scripts/profile.sh`.
- `cargo build` and `LUNEO_BEAM_PROFILE= scripts/build.sh` don't use it.
- `scripts/rustc-names.sh` gives functions names that don't depend on the folder or on our version, and hands the profile only to the crates that compute
  pictures of games. In the shell, the terminal and the kernel's own crate it made 156 KB more of code that nobody waits for, and Ringlet, which is built
  for size, was 18 % slower with it. A new system has to be added to the list there.
