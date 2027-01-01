# Control by an AI: flyback mcp

`flyback mcp` is an [MCP](https://modelcontextprotocol.io) server. It runs on a PC and gives an AI there (Claude Code or any other MCP client) what a person has in front of the TV set:
the picture, keyboard, mouse and joystick, and the shell and the files on the card besides. Everybody in the room sees what it does.

## Set up

1. Pair the PC, as for SSH: `ssh pair` at the device, `ssh ADDRESS` on the PC, yes at the device. Every PC that is paired may control the device, and nobody else.
2. Get it: `flyback` is in `flyback-tools-x86_64-linux.tar.gz` of each [release](https://github.com/tangowerk/flyback-meridian/releases) (`aarch64` for ARM), for any Linux. Or build it: `cargo build --release -p flyback-tool`, then it is `target/release/flyback`. It needs `ssh` and `sftp` of OpenSSH.
3. Tell the client. Claude Code:

   ```sh
   claude mcp add flyback -- /path/to/flyback mcp ADDRESS
   ```

   Others mostly want something like this:

   ```json
   { "mcpServers": { "flyback": { "command": "/path/to/flyback", "args": ["mcp", "ADDRESS"] } } }
   ```

A setting with `beam-mcp`, as this was called until version 0.2.0, goes on if that is a link to `flyback` or a copy of it with this name. The archive has the link.

ADDRESS is whatever `ssh` takes: a number, a name, `user@name`, or a host from `~/.ssh/config`. `-i KEY`, `-F FILE` and `-o OPTION` go before it and are those of `ssh`. The program asks nothing
and keeps no secrets: if a question has to be answered, `ssh ADDRESS` in a terminal does that.

## Tools

| Tool | |
|---|---|
| `status` | what has the screen, what is open, which disk is in the drive, whether a person has the keys |
| `screenshot` | the picture: a machine's own pixels, or the shell's page |
| `run` | a line for the shell: its words and its exit status |
| `press`, `type` | keys by their names, held if need be; a text |
| `mouse` | steps, clicks, dragging |
| `pad` | joystick or controller, for two players |
| `wait` | until the picture stands still, or changes |
| `open` | another open game, or the shell |
| `insert_disk` | another disk of a game, also into a second drive |
| `put_file`, `get_file` | a file to the card and from it |

Flyback's own menu bar is always at the top of the shell; over a game `super+space` calls it, and the game stands still as long. Arrows, `enter`, `escape` and first letters are enough for all of it, the mouse works, too, and
`screenshot` shows it. `status` says so if it is there. A picture that was pulled down at its bar is in it with what is behind.

`ctrl+amiga+rightamiga` restarts an Amiga and nothing else. `ctrl+alt+delete` resets the machine in front, a PC by its own BIOS; the whole device
restarts by it in the shell, with an app in front, or over a game after `super+space`. `run` with `reboot` does the same from anywhere.

`press` with `super+pagedown` and a `hold_ms` lets a game run as fast as it can, for example while it loads; `super+pageup` goes back in it, and `super+end` switches the speed on and off.

`super+f1` puts [a box](screen.md#the-overlay) over the picture with the mode, the speed of a game, its different pictures a second, load, late pictures and gaps in the sound; it is in every `screenshot` until `super+f1` comes again.

Those that press or change something can return the next picture at once (`look`).

**The mouse has no positions.** A real Amiga only learns how many steps its mouse went, and its system makes pixels of them, one, two or half a one for each step, and more when it goes fast. So the AI
moves, looks and corrects, as a person does. `from_corner` pushes the pointer into the upper left corner first: from there the same steps lead to the same place.
That never calls the menu bar over a game, as a hand on the mouse does by pushing on at the upper edge.

**Letters** depend on the keyboard that the system in front believes in. The shell's is known (`keyboard`: `de`, `us`, `gb`, `fr`, `it` or `es` as `layout`), a C64 has its own, an Amiga is taken for a US one until `layout` says otherwise.

## Who goes first

- While a program has the screen and the keys, a small sign with its name is at the upper right of the TV set, below the menu bar, or somewhere else while a menu or a page is there. It isn't in the pictures that are sent:
  they have what is under it. A minute after the last call it is gone.
- **Any key, button or mouse at the TV set goes first.** What is held from afar is let go before that key counts, and for five seconds after the last one nothing from afar gets in; the AI is told so. Pictures, the shell's
  lines and files still work meanwhile.
- One program at a time. Whether another PC may come in can only be answered at the device.
- `ssh remove 1` takes it back from a PC, `ssh off` closes the door for all.

## The protocol

`ssh -s ADDRESS control` (a subsystem of the SSH connection) speaks it, `crates/control` has both sides. The PC asks, the device answers in the same order; each message is a length (u32, little endian), a kind and its fields. Pictures are
packed as QOI packs them, some lines in every turn of the main loop, so that the sound of a game goes on. Keys come as a list of steps with pauses between them, and the device keeps the time.
