!!! note "Next release"
    Stan isn't in version 0.3 yet.

Stan is an old TV repairman who lives in Flyback. Ask him to do something, and he does it:

```sh
ask start giana sisters
ask write me a script that counts my games
```

Or ask him how something is done. Then he explains it and puts the command into the line: `Enter` runs it, `Escape` takes it away.

```sh
ask how do I copy a disk to the stick?
```

He answers in your language. Before he does something of more than one step he reads in this manual how it is done. Flyback shows what he reads, and how long he has been thinking.

### What he needs

His words come from a language model on a computer of yours at home, for example with Ollama, llama.cpp or vLLM. Without one he stays silent, and everything else works.

### Set him up

1. Type `ask setup`.
2. Type the address of that computer, such as `192.168.1.20:8000`.
3. Type or paste its key. It isn't shown. Without a key just press `Enter`.
4. Choose a model.

*Ask Stan* in the menu *Flyback* does the same.

Pasting is easiest from a PC that [may come in](copying-files-from-a-pc): `ssh ADDRESS`, then `ask setup key`. A key in a file goes there without typing:

```sh
ssh ADDRESS 'ask setup key' < key.txt
```

### Let him search the web

With a [SearXNG](https://docs.searxng.org) of your own at home he looks up what isn't in the manual, such as tips for a game:

```sh
ask setup search 192.168.1.20:8888
```

Flyback shows what he searches for and which pages he reads. `ask setup search off` ends it. [How it has to be set up](docs:stan.md)

### Talk to him

| | |
|---|---|
| `ask` | A talk, until `Escape` |
| `ask why` | What went wrong with the last command |
| `ask new` | He forgets what was said |
| `ask off`, `ask on` | He goes home, and comes back |

`Escape` or `Ctrl` + `C` stops an answer.

!!! warning
    He can be wrong. A line that begins with `!` is from Flyback itself: it says what would be lost, or how a setting was before.

### What he does at once, and what not

He does by himself what destroys nothing: start games, music and apps, write new files, make folders, copy, change settings. `Escape` stops him.

Flyback asks you before he

- deletes or overwrites something
- formats, restarts or switches off
- installs something or talks with other computers
- starts a script that can do more than look and write new files

After he has read a file, Flyback also asks before he copies something to a stick or a drive in the network, or starts an app.

### Let him press the keys

```sh
ask start giana sisters and press start
ask switch the sound to mono in the menu
ask what is on the screen?
```

For the first two he wants the screen and the keys. Flyback asks you once for each task, and any key of yours takes them back. He can read the shell, the menu and apps, but not what a game paints, unless your model takes pictures.

### What he gets to know

Your question, the talk, the names of your sticks, shares and apps, with `ask why` the last command and its output, and what he looks at: names of files and games, sometimes the text of a file or of the screen. Files called like a key or a password stay shut to him. It goes to your own computer and nowhere else: addresses in the internet are refused. Only the words of a web search leave your home, if you have set one up. [All of it](docs:stan.md)
