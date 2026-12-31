# The old services of the network

What was there before the web, and still is: a client for each of them in the shell. `help NAME` tells the options.

None of them has encryption of its own: whoever is on the way can read along, passwords, too. Everything a server says has a limit, and nothing it says can move the cursor, change colours or lead a line
to another computer.

## Gopher

What the web was before the web: menus, texts, pictures and files, one line for a question and one answer. A few hundred servers still run. `gopher` begins with the places that you keep, `gopher gopher.floodgap.com` goes there at once,
and *Gopher* in the menu *Apps* does the same.

| | |
|---|---|
| Up, Down, Enter | choose and open; a click does both |
| Left, Esc | back; F forward again |
| Space, Page Down | on in a long page |
| / and N | find, and find the next |
| G | another address |
| A, H | keep this place; the start page with all that you keep, Delete takes one away |
| S | save the text, or the file that is chosen |
| L | large letters or small ones: 40 or 80 in a line |
| Q | leave |

A controller needs only the stick, OK and Back: Back shows a list with all of these. Texts that were written for 80 columns flow anew if there are only 40; pictures made of letters are cut there, so press L for them.
The signs in front of a line: `►` a menu, `≡` a text, `?` a search, `☼` a picture, `♫` a sound, `▼` a file, `@` a page of the web, `♦` another computer to log in.

Pictures open in Beam's own viewer, and when that ends gopher is where it was. Places are lines in the text `/home/gopher.txt`: `Name: gopher://host/1/path`.

For scripts: `gopher -p ADDRESS` only says the words (a menu line by line, with the address behind each), `gopher -o file ADDRESS` saves what is there.

A menu may name any computer, so one out there can't lead to a device in your own network: that has to be typed.

## FTP

`ftp ftp.example.org` asks who you are (only Enter: `anonymous`), then the words are the ones they have always been: `ls`, `cd`, `get`, `put`, `mget *.txt`, `mput`, `bye`; `help` shows all of them, and their beginning is enough.
`ascii` fits the ends of lines of texts, `binary` is how it begins. `lcd` goes to another folder here.

In one line:

```sh
ftp ftp://ftp.example.org/pub/a.zip          # into the folder one is in
ftp -o - ftp://ftp.example.org/readme.txt    # into the pipe, as curl does it, too
ftp -u ftp://kim@nas/in/ *.txt               # files from here to there
ftp ftp://ftp.example.org/pub/               # look around in there
```

A file that breaks off stays as `name.part`, and `reget name` or `ftp -C` goes on with it. Before something is replaced, here or there, Beam asks. In a script the commands come through the pipe, and the first
that fails ends it:

```sh
printf 'user kim secret\ncd in\nput a.txt\n' | ftp nas
```

The line for a file always goes from here to there (passive), and always to the computer that was called: the address that a server says for it is ignored, only its port counts. FTP with TLS isn't there; `scp` has encryption.
