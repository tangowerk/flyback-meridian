# The profiles of the kernel and of the apps

`kernel.profdata` says how often each branch is taken while the emulators run. With it the compiler puts together what runs together: on a Raspberry Pi 4 a
C64's picture takes 22 % less time, a NES's 15 %, an Amiga's 9 %, the player's 4 %, and Ringlet's as long as before (`scripts/bench.py`, 2026-12-30). `scripts/build.sh` uses it for every kernel: installed ones, those of the tests, those of CI.

`crates/apps/profile/apps.profdata` is the same for the apps that compute much, the Neo Geo and the PC (`busy` in `scripts/apps.sh`, which uses it): 11 % less time for
a Neo Geo's picture, 3 % for a PC's with a program of 16 bits and 5 % with one of 32. What has been translated runs as before, and that is most of a PC. Two
profiles, as both have crates in common, `crates/emu` above all, and spend their time at other places in them. The other apps wait or have little to do; they are
built for size, without one.

## What it is made from

Only from programs of our own, which are in this repository or made up by `crates/emu-check` (`samples()`), and never from a game: the test programs of the C64,
the Amiga and the NES, a disk that boots a PC, two programs that keep a PC busy (`crates/emu-check/pc`, `crates/pc/tests`), the songs for the player, the pictures for
the viewer, Ringlet, and a cartridge for the Neo Geo that is as busy as a game (`neogeo::busy`). 150 pictures each, with marks to go back to, a few steps back, the picture after the next one, and quickly
forward, and then how core 0 draws them. In the file are names of functions and numbers, nothing else.

## Making it anew

    scripts/profile.sh          # about 3 minutes; commit both .profdata and both made-by.txt
    scripts/profile.sh --check  # do all systems compute the same with it?

1. Build `crates/emu-check/train` with the kernel's settings and counters in every function, for the kernel's own target: for Linux the compiler would put
   other functions into each other, and the counts would fit no more.
2. Link it into a program for Linux, run it with `qemu-aarch64`, once with the systems in the kernel and once with those in the apps. Its clock is made up, so the
   counts are the same each time.
3. Take out the program's own functions and those of crates that never get a profile, write the profiles.
4. Build the kernel and the apps with them and note in `made-by.txt` the compiler, how many of the functions are there by name, and how many fit.

It ends with an error if a whole crate of a profile isn't in what is built with it by name. The first profile was made with an old build of four crates, whose functions
had other names: everything ran, but the NES and the player gained nothing. Only `scripts/profile.sh` looks for that, no build does.
A few functions of the apps' profile never fit: what they call is built for size there, and the compiler counts after it has put small functions into others.

It is time for that when `scripts/build.sh` or `scripts/apps.sh` warns, and after a change to what takes most of an emulator's time.

## When it is old

- A function that has changed or has another name is compiled as without a profile. Both scripts say how many still fit, and warn below 90 % of those that did at first.
- With another version of Rust none fits, as the names of functions depend on it: both warn and build without. CI installs the version in
  `made-by.txt`. After an update of Rust: `scripts/profile.sh`.
- `cargo build`, `LUNEO_BEAM_PROFILE= scripts/build.sh` and `LUNEO_BEAM_APPS_PROFILE= scripts/apps.sh` don't use it.
- `scripts/rustc-names.sh` gives functions names that don't depend on the folder or on our version, and hands the profile only to the crates that compute
  pictures of games. In the shell, the terminal and the kernel's own crate it made 156 KB more of code that nobody waits for, and Ringlet, which is built
  for size, was 18 % slower with it. A new system has to be added to the list there, and if it is an app, to `busy` in `scripts/apps.sh` and `apps` in
  `scripts/profile.sh`.
