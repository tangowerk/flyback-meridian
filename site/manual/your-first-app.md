An app is one file for the folder `/apps`. You write it in Rust on a PC, and try it there in a window before the Pi ever sees it. No TV set is needed for that.

It may be under any licence you like: what an app links from Flyback is MIT OR Apache-2.0.

### What you need

- A PC with Linux, and [Rust](https://rustup.rs).
- `flyback`, the program for the PC. It is in `flyback-tools-x86_64-linux.tar.gz` of the [release](https://github.com/tangowerk/flyback-meridian/releases).

### Make one

{code docs:apps.md#in-five-minutes}

`cargo run` opens a window with a word that jumps from side to side, and a sound when it meets the border.

![The app Hello: a large word on dark blue, and below it how often it has bounced](../pictures/manual/hello.png "The app that you begin with.")

### Change something

Open `src/main.rs`. Put your name into `WORD`, other colours into `COLORS`, and start it again with `cargo run`.

Nearly everything happens in two places:

| | |
|---|---|
| `run` | comes once for each picture: read the keys, move things, make the sound |
| `draw` | paints the picture |

At 50 pictures a second both together have 20 ms. What takes longer is heard as a gap in the sound, so do large work in small pieces.

### Bring it to the TV set

```sh
scp hello.app ADDRESS:/apps/
```

It is in the menu *Apps* at once, and `run hello` starts it. While it runs, look into it from the shell with `Super` + `Escape`:

```sh
cat /hello/bounces
```

A new version is the same again: build, copy, start.

### What an app may do

It has its own memory and its own folder, `/home/apps/NAME`. For other files and for the internet it asks Flyback, and Flyback asks the person in front of the TV set. It never reaches the devices at home. So a mistake in your app can't harm anything else: Flyback ends it and says why.

What you want to ask for stands in `app.txt`, beside the name and the title of the app.

### Further

- [App reference](app-reference) has everything: files, links, calls, options, the graphics chip, and what stays the same in later versions.
- `cargo doc --open` in the folder of your app explains every function.
- For a command of the shell, without pictures and sound, a program in C or Rust is less work. [Hello in five minutes](docs:tools.md)
