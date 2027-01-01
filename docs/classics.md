# The old services of the network

What was there before the web, and still is: a client for each of them in the shell. `help NAME` tells the options.

Only Gemini has encryption of its own, and news and IRC have it on request; with all others whoever is on the way can read along, passwords, too. Everything a server says has a limit, and nothing it says can move the cursor, change colours or lead a line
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

Pictures open in Flyback's own viewer, and when that ends gopher is where it was. Places are lines in the text `/home/gopher.txt`: `Name: gopher://host/1/path`.

Links to the web need an app that opens them. Flyback shows the address and asks before it goes there, and the first time also which app it shall be ([more](apps.md#words-and-links)). In `news` O opens a link
of an article, in `irc` it is Ctrl+O or `/open`, for the last nine of a window.

For scripts: `gopher -p ADDRESS` only says the words (a menu line by line, with the address behind each), `gopher -o file ADDRESS` saves what is there.

A menu may name any computer, so one out there can't lead to a device in your own network: that has to be typed.

The same goes for what `gopher`, `gemini`, `news`, `irc` and `get` keep in their texts. If an address there leads to a device in your own network and you have never typed it, Flyback asks once and then remembers it in `/system/visits`.

## Gemini

Gopher's younger brother, from 2019: pages of plain text with links, and always encrypted. The same program shows both, and links lead from one to the other. `gemini geminiprotocol.net` goes there,
`gemini` alone shows the same places as `gopher`. The keys are the same, and so are `-p` (what the server sends, as it is) and `-o file`.

- A page may ask for a word, or for a secret one, which isn't shown while you type it.
- Its servers make their certificates themselves, so nobody vouches for them. Flyback keeps the fingerprint of the one that a server shows the first time, in `/home/.gemini`, a line for each. If a server shows another one later, Flyback says so and sends nothing there until you
  choose *Take the new one*. In a script that is an error. The first time nobody can tell whether it is the right server.
- Some places want a certificate of yours to know you again. Flyback has none, and says so.
- It needs `https.app` of this version, like everything with encryption, and that code [hasn't been audited](https.md).

## News

The groups of the Usenet: messages that everybody can read, sorted by subject, and answers below what they answer to. `news` asks for a server the first time, then *Find groups* looks for a word in their names.
Free servers for reading and writing want you to register on their web page; some let everybody read.

| | |
|---|---|
| Enter, Left | open, back |
| Space | on; at the end of an article the next new one |
| N, P | the next new one, the one before |
| +, Delete | keep a group, give it up |
| W, R | write, answer |
| C, U | all of the group are read; this one is new again |
| S, / | save, find |
| L, O | look for new ones; another server (both in the list of groups) |
| F1, or Back on a controller | all of these |

A text is written in Flyback's editor, Esc ends it, and then Flyback asks before it goes out: what is sent can't be taken back. Until then it is kept as `/home/article.txt`. The name and address that you give stand in every article, for everybody.

Server, name and user are lines in `/home/news.txt`:

```
server: news.example.org tls
name: Kim <kim@example.org>
user: kim
```

What was read is in `/home/.newsrc`, as other programs have it. A password is asked for once each time and never written down. For scripts: `news -g word`, `news -p group`, `news -p group number`.

Of a group the last 1000 articles are shown, and of an article 512 KB.

## IRC

`irc` asks for a server and a nick the first time. `irc -t irc.example.org retro` goes to a channel at once: without `#`, which begins a comment in the shell.

What you type is said in the window that is open. `/join channel`, `/part`, `/msg nick words`, `/me waves`, `/nick name`, `/topic`, `/names`, `/quit`; `/help` shows them. Tab completes a nick, Ctrl+N and Ctrl+P change the window,
Page Up shows what was before. A window with `•` has news, one with `!` has your name in it or is from somebody who writes only to you.

The line stays while a game is in front: go back to the shell, start `irc`, and go on with the game. If the line is gone, Enter calls again. Channels to go to each time: `join: #one #two` in `/home/irc.txt`.

Flyback tells the server your nick and nothing else, and answers no questions about which program this is.

## TLS for news and IRC

*With TLS* (`tls` in the text, `-t` for irc) nobody on the way reads along, and the server has to prove its name. The cryptography is the same as for [https](https.md): it was never audited, so use a password there that you use nowhere
else. It needs the helper `https.app` on the card, of 0.2.0 or later (an update brings it), and the right time.

## Small ones

- `finger kim@host`, `finger @host`: who somebody is there.
- `whois example.org`: whom a name or an address belongs to. It begins at whois.iana.org and goes on to the one that knows more.
- `tftp host get file`, `tftp host put file`: one file in packets, as routers and other devices are fed. It has no names and no lists.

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

A file that breaks off stays as `name.part`, and `reget name` or `ftp -C` goes on with it. Before something is replaced, here or there, Flyback asks. In a script the commands come through the pipe, and the first
that fails ends it:

```sh
printf 'user kim secret\ncd in\nput a.txt\n' | ftp nas
```

The line for a file always goes from here to there (passive), and always to the computer that was called: the address that a server says for it is ignored, only its port counts. FTP with TLS isn't there; `scp` has encryption.

## Art

`art` shows a picture made of letters, in colour and as wide as the screen has room, another one each time. It is an oil painting of the [Cleveland Museum of Art](https://www.clevelandart.org/open-access), which gives away the pictures of its works that
nobody has rights to any more (Creative Commons Zero) and lets programs ask for them. Below it stand its title, who has painted it, and where the museum tells more. [Over SSH](network.md) it is the picture itself, if the terminal can show one. Only what the museum calls CC0 is shown.

| | |
|---|---|
| `art` | any one of about 900. As a line in `/home/autoexec.sh` it greets you with another one at each start |
| `art -d` | the one of the day |
| `art -o` | one that was drawn for Flyback, without the network. It is there, too, if the museum can't be reached, and says why |
| `art FILE` | makes letters of a picture (JPEG, PNG, GIF, BMP, IFF), or shows a drawing for terminals (`.ans`, `.asc`) in its colours, with title and artist if the file has them (SAUCE) |
| `art https://example.org/cat.jpg` | the same with one from the web |
| `art -p` | the letters without colours, as in a pipe: `art \| cat` |

The museum hears which painting is wanted, and as with every server your address; nothing else about you or the device.
