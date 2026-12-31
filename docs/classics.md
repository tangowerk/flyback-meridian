# The old services of the network

What was there before the web, and still is: a client for each of them in the shell. `help NAME` tells the options.

None of them has encryption of its own: whoever is on the way can read along, passwords, too. Everything a server says has a limit, and nothing it says can move the cursor, change colours or lead a line
to another computer.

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
