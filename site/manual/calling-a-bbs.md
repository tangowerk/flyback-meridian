Some bulletin board systems still answer, now over the network instead of the telephone.

### Call one

```sh
telnet bbs.example 6400
```

| | |
|---|---|
| `telnet -t petscii name` | As a C64, with 40 columns |
| `telnet -t amiga name` | As an Amiga |
| `telnet -b 1200 name` | As slow as a modem was |

You hear it dial, ring and greet the other modem. Any key skips that.

### Keys during a call

| | |
|---|---|
| `F9` | Send and get files, hang up |
| `Enter` `~` `.` | Hang up at once |

### A list of numbers

```sh
dial add            # asks for a name and an address
dial                # the list
dial harbour        # calls this one
```

![The list of dial with three entries](../pictures/manual/dial.png)

If nobody picks up, Flyback goes on calling if you want.

### With the program of that time

A C64, an Amiga and a PC can have a modem: set `modem` under *Settings* of the game, then reset. In the terminal program, dial with `ATDT bbs.example 6400`, or with a name from your list. Flyback asks once whether the program may call.

[Settings for each machine](docs:games.md#a-modem)

### More from before the web

| | |
|---|---|
| `gopher` | Menus and texts. A few hundred servers still run |
| `gemini` | Its younger brother, always encrypted |
| `news` | The groups of the Usenet |
| `irc` | Talk with people |
| `ftp name` | Files |
| `finger`, `whois` | Who is that? |

`help gopher` and so on have the details, or read [the old services](docs:classics.md).

!!! note
    With most of these, whoever is on the way can read along, passwords, too. Use none that you use elsewhere.
