An AI on your PC can see the screen and use the device: keyboard, mouse, controller, shell and files. It works with Claude Code and every other client that knows [MCP](https://modelcontextprotocol.io).

Everybody in the room sees what it does. To ask something at the device itself there is [Stan](asking-stan).

### Set it up

1. Pair the PC, as in [Copying files from a PC](copying-files-from-a-pc).
2. Get `flyback-tools-x86_64-linux.tar.gz` from the [releases](https://github.com/tangowerk/flyback-meridian/releases) and unpack it. It is for Linux only.
3. Tell your client. For Claude Code:

```sh
claude mcp add flyback -- /path/to/flyback mcp ADDRESS
```

Others mostly want this:

```json
{ "mcpServers": { "flyback": {
    "command": "/path/to/flyback",
    "args": ["mcp", "ADDRESS"] } } }
```

### What to ask for

- "Look at the screen and tell me what is open."
- "Put this disk into `/games/c64` and start it."
- "Write a script that copies my states to the stick once a day."

### You go first

Any key, button or mouse at the device goes first: whatever the AI holds is let go, and it has to wait for five seconds. A small sign on the screen shows that it is there.

### Take it back

`ssh remove 1` takes the access from a PC, and `ssh off` closes the door for all.

### Videos

The same program makes videos of everything that Flyback shows and plays. It needs `ffmpeg`:

```sh
flyback record ADDRESS video.mkv
```

`Ctrl` + `C` ends it. [More about it](docs:record.md)
