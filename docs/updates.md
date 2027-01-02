# Updates

A new version of Flyback comes over the network, from a PC with Linux. It is signed, and starts on trial.

## Send one

```sh
flyback update send flyback.update *.app.update ADDRESS   # from the release
flyback update log ADDRESS                                   # what the receiver has to say, also after a crash
```

PC and device have to be in the same network, and nothing has to be paired. The new version starts on trial: once it has an address from the network it stays, else the old one is back after about a minute.
`flyback update status ADDRESS` says `card` or `confirmed` when all is well, and `trial` meanwhile. Games, states and settings stay as they are.

If Flyback runs from a USB disk, it has the disk stop and start after writing, about 3 seconds, and reads the new version and what else the next start needs again. If anything differs, `flyback update` says that this disk
doesn't keep what is written to it, nothing is restarted, and the old version goes on. This can't find everything: a cheap stick may still lose its last blocks when its power goes. A good stick or an SSD is the better place for a system.
The new version is also started with the firmware's watchdog (`kernel_watchdog_timeout`), which restarts the Pi if it hangs before it looks after itself.

The apps have files of their own, and belong to the kernel: one that was made for another version of Flyback doesn't run. They are written beside the old ones, which make way when
the new kernel has proved itself; if that goes back, so do they. If the card has no room for one that it doesn't have yet, or the file isn't there to be sent,
the kernel isn't sent either, so nothing is lost (Bad Apple!! and the browser flash may be missing); with `--no-apps` it goes alone. `ls /apps` says whatever is missing or doesn't fit. A receiver from before this gets them after the kernel; by hand, `scp pc.app ADDRESS:/apps/` does the same.

The browser flash, 12 MB, is larger than versions up to 0.3.0 take. `flyback` of version 0.4.0 or later knows that: it sends all else first, then the kernel, and flash once the new version runs for good. With an older `flyback` all else comes as always, but flash is left out, after a minute or so
of trying: send it again when the new version runs, `flyback update send flash.app.update ADDRESS`.

Up to version 0.2.0 the C64, the Amiga and the NES were in the kernel, and up to 0.3.0 the music player, the picture viewer and Ringlet. A newer one that comes to such a receiver looks for `c64.app`, `amiga.app`, `nes.app`, `player.app`,
`viewer.app` and `ringlet.app` before it stays: if one of them is missing or damaged it waits 20 seconds for `flyback update` to bring it, and then the old kernel is back; `flyback update log ADDRESS` says why. Whoever removes one of them later has decided that, and later updates don't mind.
Who copies `kernel8.img` onto the card by hand has to copy these files, too: `apps.zip` beside the release has them, they go into the folder `apps`. Without them Flyback says so after the start.

## flyback, the program for the PC

`flyback` runs on a PC with Linux, and its first word says what it does: `flyback update` is this here, [`flyback app`](apps.md) makes apps, [`flyback mcp`](mcp.md) lets an AI at the keys, [`flyback record`](record.md) makes videos.
`flyback help update` lists all options, `flyback --version` says which release it is of. Each release has it in `flyback-tools-x86_64-linux.tar.gz` (`aarch64` for ARM). It needs nothing installed to start:

```sh
tar xzf flyback-tools-x86_64-linux.tar.gz
flyback-tools-x86_64-linux/flyback update status ADDRESS   # or copy it to a folder of your PATH, ~/.local/bin for example
```

Until version 0.2.0 these were four programs: `beam-update`, `beam-app`, `beam-mcp`, `beam-record`. In the archive these names are links to `flyback`, and it does the same when it is called by one of them, so scripts
and settings go on. That stays until version 1.0. Whoever copies only `flyback` makes the links anew where they are needed: `ln -s flyback beam-update`.

Whoever has [Rust](https://rustup.rs) builds it from this repository: `cargo build --release -p flyback-tool`, then it is `target/release/flyback`. For Windows and
macOS there is none yet. There `scp` still brings games and apps; a new version of Flyback goes onto the card in a PC, as `kernel8.img` and with what is in `apps.zip` in the folder `apps`. The release has both.

## Back to an older kernel

*System*, *Previous kernel* in the menu *Flyback* starts the one before. Kernels from before 2026-12-31 keep the settings in the root of the card and the keys in `/ssh`; newer ones have both in `/system`. The first start of a newer one that stays copies them there,
and until version 0.2.0 it keeps the old places up to date, too. So an older one, started on trial or put back by hand, still knows its settings, who may come in and what is paired, and whoever was thrown out stays out.
Since version 0.4.0 the settings also stand as lines in [`/home/autoexec.sh`](shell.md#what-the-menu-writes-there). Version 0.3.0 runs this file, too, but doesn't change these lines: what you set there is undone by them at the next start. Change the lines yourself, or switch the file off with `set autoexec off`.
The other way round only the settings come along: keys, pairings and permissions that the older kernel was given are gone when the newer one is back. Scripts have moved from `/programs` to `/home/bin`, where an older one
doesn't look by itself: there they start with their path.

## Your own kernels

The receiver only takes updates signed with the key in `update.pub` on its card. In the image that is the project's; an empty file refuses all updates. For kernels of your own:

1. `flyback update keygen ~/my.key update.pub` makes a key. Keep `~/my.key` to yourself, outside of the repository.
2. Switch off, copy `update.pub` to the card in a PC, over the one that is there. Over the network that isn't possible: whoever is let in shall not be able to change it. From now on the
   project's updates are refused (`wrong signature`), until its [update.pub](../boot/update.pub) is back.
3. `FLYBACK_UPDATE_KEY=~/my.key scripts/ota.sh run ADDRESS` builds a kernel and starts it until the next restart, `install` instead of `run` for good. Without the variable it takes `~/.config/flyback/update.key`.
   (`LUNEO_BEAM_UPDATE_KEY` and `~/.config/luneo-beam/update.key`, as they were called until version 0.2.0, still count after those.)
