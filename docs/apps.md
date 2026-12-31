# Write an app for Beam

An app is one file, `NAME.app`: a program for the Pi with its name, picture and licences. You write it in Rust, in a repository of your own and under a licence of
your choice: what your program links, the crate `beam-app`, is MIT OR Apache-2.0, not Beam's GPL.

For something that reads and writes text in the shell a [program in C or Rust](tools.md) is less work.

## In five minutes

You need a PC with Linux, [Rust](https://rustup.rs), and from the [release](https://github.com/tangowerk/luneo-beam/releases) `flyback`, the program in
`beam-tools-x86_64-linux.tar.gz` (or `cargo run -p luneo-beam-tool --` in Beam's repository).

```sh
flyback app new hello                    # a folder with a small app
cd hello
cargo run                                # a window: the app as it will be on the TV set
rustup target add aarch64-unknown-none   # once: Rust for the Pi
flyback app build                        # hello.app
```

If `qemu-aarch64` is there (package `qemu-user`), `flyback app build` also starts the program for the Pi as Beam would, and says what goes wrong. `flyback app check hello.app --shots
FOLDER 1,50` writes what it shows in these pictures. `cargo run -- --shots FOLDER 1,50 --press 10=28,30=fire+left` does so on the PC, without a window, and presses keys and
buttons of a controller meanwhile; `cargo run -- --help` has all of it.

The folder's `Cargo.toml` takes the crate `beam-app` from the release that `flyback` is of. For a version that isn't released yet there is no such tag in the repository, and cargo says so:
`flyback app new --local PATH/crates/beam-app hello` takes it from a folder with Beam's source instead, and so does that path in a `Cargo.toml` that is there already.

Copy the file to `/apps` on the card (`scp hello.app beam:/apps/`, or put the card into a PC). It is there at once: in the menu, and in the shell as `/apps/hello`. A newer file with the
same name takes its place. `cat /hello/bounces` reads one of its values while it runs, which is the best way to look into an app on a real Pi.

## The program

Everything is in `src/main.rs`: a value with the trait [`App`](../crates/beam-app/src/lib.rs). Beam calls `run` for every picture, with all that is held on keyboard, mouse and
controllers, and `draw` when it wants to see the picture. The crate's own documentation (`cargo doc --open`) has every function.

- **Time.** At 50 pictures a second there are 20 ms for each. A longer one is a gap in the sound; cut long work into slices. After 5 seconds in one call Beam ends the app.
- **No operating system.** On the Pi there is `alloc`, but no `std`: no threads, files or sockets. For help with a picture there is `Beam::crew`, two more processors.
- **Nothing waits.** Whatever the app wants it asks for with `Beam::ask`, and hears of it in `told`.
- **Memory.** A Pi with 2 GB or more gives an app 128 MB for its program and its data. With `memory: 32` in app.txt it gets 32 MB and also runs on a Pi with 1 GB. Whoever asks for more
  than there is gets ended; `Beam::memory` tells how much is left.
- **Stack.** 2 MB, or more out of the app's memory: `app!(Hello, stack = 16)`. Below such a stack nothing stops a program that goes too deep, so take more rather than less.
- **Its state.** Beam puts an app away when somebody else needs its memory, and brings it back later, even after the power was off. With `keep` and `restore` it goes on where it was;
  F5 and F9 in the window try that.
- **Wishes** are answered one after the other, as often as there is time between two pictures: up to a hundred times a picture as long as something comes, 24 times when nothing does.
  What `told` does with an answer takes time from the next picture, so large work belongs into slices in `run`.
- **Keys.** `Input::keys` has the places that are held. For letters there is `Typing`: ask for `Wish::Layout`, and it makes text of them as the person's keyboard has it, with accents
  and repetition. (In the window on a PC it is always the American one, as nobody tells the place of a key there.)
- **A TV set** cuts off some of the border, and in modes with more than 288 lines whatever is only one line high flickers.

## Files and the internet

| Name in a wish | Where |
|---|---|
| `a.txt` | beside the file that the app was started with (`run a.txt`) |
| `./a.txt` | the app's own folder, `/home/apps/NAME` |
| `/music/a.xm` | anywhere; needs `uses: files` |
| `DATA` | data that the app has brought: `flyback app build --data FILE`, of any size, read in pieces |

An app sees its own folder and the file that somebody has given it, to read it and to write to it. For everything else Beam asks the person in front of the TV set, once, and keeps the
answer. `allow` in the shell shows what each app may, and `allow hello files no` changes it; *What apps may do* in the menu is the same. In the window the question comes in the terminal
(`--yes` answers it), and `target/card` plays the card.

- With `uses: files` allowed it also sees what lies beside the given file, as far as it opens such files, and all of the card and of USB disks. Never the folders of other apps, states of
  games (`/saves`), Beam's own files (`/system`) or storage in the network; and it changes nothing in the root, in `/apps` and what the shell
  runs (`/home/bin`, `/home/autoexec.sh`). That goes for what lies beside the given file, too, but not for that file itself. Nor does it change something by the short name of a FAT card
  (`LETTER~1.TXT`).
- The answer is for this one program. A new version of the file asks again, and the question says that it is new.
- `Wish::Save` writes a whole file, and a power cut leaves the old one or the new one. `Wish::Append` is for files that are larger than one wish (256 KB).
- The last 16 MB of the card stay free for Beam: before that a wish fails with "the card is full".

A call goes to a name and a port (`Wish::Call`), and carries bytes; `Wish::Secure` is the same with TLS, as for https, where Beam looks whether the other side is who it says (on a PC
the program `openssl` does that). Never to devices at home. At most 6 at a time and 60 a minute. `Wish::Noise` gives random numbers.

## app.txt

```text
name: hello               the folder of a running app; up to 8 small letters and digits, a letter first
title: Hello              up to 40 letters
version: 0.1.0            up to 16
author: Somebody
licence: MIT-0            its name; the text is in LICENSE and gets into the file
source: https://...       may be missing, as all that follow
endings: txt md           files that it opens
option: speed = slow *normal fast      something to be set in the menu, up to 8 of them; the star is what holds at first
uses: files internet chip              what it may ask a person for; chip: the graphics chip
memory: 32
```

Lines that begin with `#` are for whoever reads the source. Names of Beam's own apps and folders, and those that look like one, can't be used.

The picture in the file is `picture.png` in the folder of the app (4:3), or else what the app shows after three seconds.

## Whose app is it?

Beam has apps of its own that come as files, too, and those aren't asked for files. It knows them by the SHA-256 of their program: those that were built with the running kernel, and those that a
signed update has brought. Whatever else lies in `/apps` counts as made by others, also Beam's own `radio.app` out of another release or built by yourself: it runs, but asks like all
others, and gets none of the notes that the real one has made. Nobody checks what an app says of its author; the question shows it in quotes.

A new app can't have the name of one of Beam's. Up to 16 apps by others have a place.

## Another language, another linker

`flyback app pack FOLDER PROGRAM` takes any ELF program for 64 bit ARM that is linked with `flyback app link > link.ld`. How it is called and what it answers is in
[`guest.rs`](../crates/beam-app/src/guest.rs), [`ask.rs`](../crates/beam-app/src/ask.rs) and [`answer.rs`](../crates/beam-app/src/answer.rs).

## What stays

`beam-app` 3.x belongs to contract 3 between Beam and apps. While that number stays, things are only added, and a file that runs today runs with every later Beam. If it ever has to go up,
Beam says that the app is too old and leaves it alone.
