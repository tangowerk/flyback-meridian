# Write an app for Flyback

An app is one file, `NAME.app`: a program for the Pi with its name, picture and licences. You write it in Rust, in a repository of your own and under a licence of
your choice: what your program links, the crate `flyback-app`, is MIT OR Apache-2.0, not Flyback's GPL.

For something that reads and writes text in the shell a [program in C or Rust](tools.md) is less work.

## In five minutes

You need a PC with Linux, [Rust](https://rustup.rs), and from the [release](https://github.com/tangowerk/flyback-meridian/releases) `flyback`, the program in
`flyback-tools-x86_64-linux.tar.gz` (or `cargo run -p flyback-tool --` in Flyback's repository).

```sh
flyback app new hello                    # a folder with a small app
cd hello
cargo run                                # a window: the app as it will be on the TV set
rustup target add aarch64-unknown-none   # once: Rust for the Pi
flyback app build                        # hello.app
```

If `qemu-aarch64` is there (package `qemu-user`), `flyback app build` also starts the program for the Pi as Flyback would, and says what goes wrong. `flyback app check hello.app --shots
FOLDER 1,50` writes what it shows in these pictures. `cargo run -- --shots FOLDER 1,50 --press 10=28,30=fire+left` does so on the PC, without a window, and presses keys and
buttons of a controller meanwhile; `cargo run -- --help` has all of it.

The folder's `Cargo.toml` takes the crate `flyback-app` from the release that `flyback` is of. For a version that isn't released yet there is no such tag in the repository, and cargo says so:
`flyback app new --local PATH/crates/flyback-app hello` takes it from a folder with Flyback's source instead, and so does that path in a `Cargo.toml` that is there already.

Copy the file to `/apps` on the card (`scp hello.app flyback:/apps/`, or put the card into a PC). It is there at once: in the menu, and in the shell as `/apps/hello`. A newer file with the
same name takes its place. `cat /hello/bounces` reads one of its values while it runs, which is the best way to look into an app on a real Pi.

## The program

Everything is in `src/main.rs`: a value with the trait [`App`](../crates/flyback-app/src/lib.rs). Flyback calls `run` for every picture, with all that is held on keyboard, mouse and
controllers, and `draw` when it wants to see the picture. The crate's own documentation (`cargo doc --open`) has every function.

- **Time.** At 50 pictures a second there are 20 ms for each. A longer one is a gap in the sound; cut long work into slices. After 5 seconds in one call Flyback ends the app.
- **No operating system.** On the Pi there is `alloc`, but no `std`: no threads, files or sockets. For help with a picture there is `Flyback::crew`, two more processors.
- **Nothing waits.** Whatever the app wants it asks for with `Flyback::ask`, and hears of it in `told`.
- **Memory.** A Pi with 2 GB or more gives an app 128 MB for its program and its data. With `memory: 32` in app.txt it gets 32 MB and also runs on a Pi with 1 GB. Whoever asks for more
  than there is gets ended; `Flyback::memory` tells how much is left.
- **Stack.** 2 MB, or more out of the app's memory: `app!(Hello, stack = 16)`. Below such a stack nothing stops a program that goes too deep, so take more rather than less.
- **Its state.** Flyback puts an app away when somebody else needs its memory, and brings it back later, even after the power was off. With `keep` and `restore` it goes on where it was;
  F5 and F9 in the window try that.
- **Wishes** are answered one after the other, as often as there is time between two pictures: up to a hundred times a picture as long as something comes, 24 times when nothing does.
  What `told` does with an answer takes time from the next picture, so large work belongs into slices in `run`.
- **Keys.** `Input::keys` has the places that are held. For letters there is `Typing`: ask for `Wish::Layout`, and it makes text of them as the person's keyboard has it, with accents
  and repetition. (In the window on a PC it is always the American one, as nobody tells the place of a key there.)
- **Mouse and fire.** The left button of the mouse arrives twice: as `Input::mouse.left`, and as `Pad::FIRE` of the first player, so that a game for controllers can be played with a
  mouse. An app with a pointer and a selection for the controller has to leave `FIRE` alone while `mouse.left` is held, and until both are let go, or one click does two things.
- **A TV set** cuts off some of the border, and in modes with more than 288 lines whatever is only one line high flickers.

A program that reads or writes many numbers at odd places in its memory (pictures, packed files) gets faster if the compiler may do that in one step, as the processor can:
`FLYBACK_APP_RUSTFLAGS=-Ctarget-feature=-strict-align flyback app build`. Flyback's own apps are built like that. It isn't the default, as the compiler still calls the name unstable and says so for every crate.

## Words and links

With `words: yes` in app.txt, what somebody types behind the app's name comes to it: `hello you there` starts it with `you there` in `Start::words`. That is up to 2000 bytes of text without control
characters, and nothing more is known of it: check it as anything that comes from outside. In the window it is what stands behind `--`.

- A file that exists and has one of the app's `endings` is still a file, and comes as `Start::file`.
- If the app is open already it comes to the front and hears the new ones: `told(Wish::Words, Told::Words(text))`, at any time and without having asked. In the window `--tell 50=TEXT` does
  that before the 50th picture.
- An app that goes on from its last state gets `start` with the words first, and `restore` afterwards. So put them aside in `start` and use them once, in the first `run`: nothing in
  `restore` may take them away, and none of it belongs into `keep`. A wish that was asked for in `start` is lost if a state comes behind it.

`opens: http https` says that the app opens such links, and takes words, too. The word that it gets is the link; `open example.org` without a kind comes as it was typed. Up to four kinds, in small
letters.

- `open https://example.org` in the shell starts it. The first time Flyback asks the person whether this app shall have links of that kind from now on, or which one if there are several: an
  app never takes them just because it says so. `open -a NAME` changes it, `open -a ask` forgets it, and `allow` shows it.
- Links in `gopher`, `gemini`, `news` and `irc` get there in the same way, once somebody has chosen one and has said yes to the address that Flyback shows.
- `gopher` and `gemini` links stay with Flyback's own programs until somebody says `open -a`.

## Files and the internet

| Name in a wish | Where |
|---|---|
| `a.txt` | beside the file that the app was started with (`run a.txt`) |
| `./a.txt` | the app's own folder, `/home/apps/NAME` |
| `/music/a.xm` | anywhere; needs `uses: files` |
| `DATA` | data that the app has brought: `flyback app build --data FILE`, of any size, read in pieces |

An app sees its own folder and the file that somebody has given it, to read it and to write to it. For everything else Flyback asks the person in front of the TV set, once, and keeps the
answer. `allow` in the shell shows what each app may, and `allow set hello files no` changes it; *What apps may do* in the menu is the same. In the window the question comes in the terminal
(`--yes` answers it), and `target/card` plays the card.

- With `uses: files` allowed it also sees what lies beside the given file, as far as it opens such files, and all of the card and of USB disks. Never the folders of other apps, states of
  games (`/saves`), Flyback's own files (`/system`) or storage in the network; and it changes nothing in the root, in `/apps` and what the shell
  runs (`/home/bin`, `/home/autoexec.sh`). That goes for what lies beside the given file, too, but not for that file itself. Nor does it change something by the short name of a FAT card
  (`LETTER~1.TXT`).
- The answer is for this one program. A new version of the file asks again, and the question says that it is new.
- `Wish::Save` writes a whole file, and a power cut leaves the old one or the new one. `Wish::Append` is for files that are larger than one wish (256 KB).
- The last 16 MB of the card stay free for Flyback: before that a wish fails with "the card is full".

A call goes to a name and a port (`Wish::Call`), and carries bytes; `Wish::Secure` is the same with TLS, as for https, where Flyback looks whether the other side is who it says (on a PC
the program `openssl` does that). Never to devices at home. At most 6 at a time and 60 a minute. `Wish::Noise` gives random numbers.

[`links_app.rs`](../scripts/links_app.rs) is an app that does all of this and what the next two parts tell.

## Give Flyback a file

What an app has loaded into its own folder it can hand over, if app.txt says `uses: give`: write it with `Wish::Save` and `Wish::Append`, then
`Wish::Give { file: "./load/Elite.d64", from: "example.org" }`. The shell comes to the front, says which app has loaded what, and puts `from` into quotes: up to 80 letters of where it is from, as
the app says. If the person says yes, everything goes as with `get`: Flyback looks at the name and the content, asks for the machine if that isn't clear, unpacks a .zip, asks before it replaces
something, moves the file to where others like it are, and starts it if that was wanted.

- `Told::Given { path, started }`: it is there now, and no longer in the app's folder.
- `Told::Failed(why)`: the person said no, or Flyback doesn't know what to do with it. Then the file is still where it was, and the app may show it, keep it or remove it.
- The answer may take minutes. Somebody may also go back to the app before it: the question waits in the shell, and once the app was in front for three minutes without an answer it hears
  `Told::Failed`, and nobody is asked any more. If Flyback had to put the app away meanwhile, `Told::Given` still comes when it is back, with a `Wish::Give` whose `file` is empty; a no doesn't.
- One file at a time, and until it is done the app's folder can't be changed. After one that stayed the next within 10 seconds fails without a question.
- `Wish::Knows` tells the endings that Flyback puts away without asking for the machine: `Told::Knows(["crt", "d64", ...])`, for a page that wants to mark such links.

In the window the question comes in the terminal, and the file goes to `target/card/games`.

## The shell's colours

`Wish::Colours` with `uses: colours` tells how the shell looks now: `Told::Colours { back, text, dim, link, accent }`, each `0x00RRGGBB`. Ask again when the app comes to the front.

## The graphics chip

With `uses: chip` there is `Crew::chip` in `draw`: the app writes the control lists and the programs of the chip (VideoCore VI) itself, into its own memory, and `Chip::draw` runs up to 16 of them in one go.
The chip sees only this memory: so what it has drawn has to be copied into the picture, which may lie outside, and a list that goes elsewhere or takes too long ends the app. There is no
library for triangles or shaders in the kit, and no chip in the window, in `flyback-app check` or on other computers: there `chip` is missing or the app ends. Try it on a Pi.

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
words: yes                what is typed behind its name comes to it
opens: http https         kinds of links that it opens, up to 4
uses: files internet chip give colours
                          files, internet: what it may ask a person for; the others are above
memory: 32
```

Lines that begin with `#` are for whoever reads the source. Names of Flyback's own apps and folders, and those that look like one, can't be used.

The picture in the file is `picture.png` in the folder of the app (4:3), or else what the app shows after three seconds.

## Whose app is it?

Flyback has apps of its own that come as files, too, and those aren't asked for files. It knows them by the SHA-256 of their program: those that were built with the running kernel, and those that a
signed update has brought. Whatever else lies in `/apps` counts as made by others, also Flyback's own `radio.app` out of another release or built by yourself: it runs, but asks like all
others, and gets none of the notes that the real one has made. Nobody checks what an app says of its author; the question shows it in quotes.

A new app can't have the name of one of Flyback's. Up to 16 apps by others have a place.

## Another language, another linker

`flyback app pack FOLDER PROGRAM` takes any ELF program for 64 bit ARM that is linked with `flyback app link > link.ld`. How it is called and what it answers is in
[`guest.rs`](../crates/flyback-app/src/guest.rs), [`ask.rs`](../crates/flyback-app/src/ask.rs) and [`answer.rs`](../crates/flyback-app/src/answer.rs).

## What stays

`flyback-app` 3.x belongs to contract 3 between Flyback and apps. While that number stays, things are only added, and a file that runs today runs with every later Flyback. An app that says `words`, `opens`,
`uses: give` or `uses: colours` needs a Flyback that knows them: an older one says that the app is for a newer Flyback. If the number ever has to go up,
Flyback says that the app is too old and leaves it alone.
