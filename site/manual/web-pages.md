The browser flash {next} comes with Flyback. It is small, made by the same people, and has an engine of its own.

```sh
flash example.org
```

Without an address it begins with a page that has your marks and all keys. Without the shell: *Apps* in the menu. Words that are no address are searched for. Before the first page Flyback asks whether flash may go online: choose *Yes*. It asks again when there is a new version of flash.

| | Keyboard | Controller |
|---|---|---|
| Type an address, or words | `Ctrl` + `L` | Start |
| From link to link | `Tab` | the cross |
| Follow a link | `Enter` | A |
| Back | `Alt` + `←` | B |
| Forward | `Alt` + `→` | Y |
| Set a mark, or take it away | `Ctrl` + `D` | X |
| Only the text, or all again | `F9` | L and R together |
| Larger, smaller | `Ctrl` + `+`, `Ctrl` + `-` | |
| End | `Ctrl` + `Q` | |

A mouse works as well: click a link, and scroll with the wheel.

### Easy to read on a tube

`F9` is the quickest way to a page that you can read from the sofa: only its text and pictures, in the colours of the shell. Size of the letters, thicker lines and a softer white are in *Settings*.

### Links from elsewhere

`open https://example.org` in the shell, and links in `gopher`, `gemini`, `news` and `irc`, open in flash. The first time Flyback asks whether it may.

### Files

flash can load files. It asks where a file goes, and a disk or a game can start at once.

### What it isn't for

flash is young, and nobody has audited it. All pages share one memory, so nothing stands between one site and another if one of them finds a fault. Don't use it for banking, or with passwords that matter. Your files and the rest of Flyback are out of its reach, as for any app.

- Many sites work, others look wrong or don't work.
- There is no video, no sound and no WebGL, and there are no tabs. Pages inside of pages stay empty.
- Chinese, Japanese and Korean show as empty boxes: flash has no letters for them.
- Cookies are gone when it ends.
- A very large page may lose its scripts, or its end.
- It needs a Raspberry Pi with 2 GB or more.

flash is also [a browser for Linux](https://github.com/tangowerk/luneo-flash), with the same engine.
