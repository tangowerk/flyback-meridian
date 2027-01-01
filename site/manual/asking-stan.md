!!! note "Next release"
    Stan isn't in version 0.3 yet.

Stan is an old TV repairman who lives in Flyback. Ask him when you don't know how something is done:

```sh
ask how do I copy a disk to the stick?
```

He answers in your language and puts the command for it into the line. `Enter` runs it, `Escape` takes it away.

He also gets things started. He looks for the file himself:

```sh
ask start giana sisters
```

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

### Talk to him

| | |
|---|---|
| `ask` | A talk, until `Escape` |
| `ask why` | What went wrong with the last command |
| `ask new` | He forgets what was said |
| `ask off`, `ask on` | He goes home, and comes back |

`Escape` or `Ctrl` + `C` stops an answer.

!!! warning
    He can be wrong. Read a command before you press `Enter`. A line that begins with `!` is from Flyback itself: it says what would be lost.

### Give him a task

```sh
ask unpack games.zip and tell me what was in it
```

Before each step Flyback shows the command and asks:

- **Run it** – this one
- **All of this task** – this one and all others that lose nothing
- **No** – the task ends

What deletes or replaces something is always asked about one by one. He can write scripts, too: you read the text before it is written.

### What he gets to know

Your question, the talk, the names of your sticks, shares and apps, with `ask why` the last command and its output, and what he looks at: names of files and games, sometimes the text of a file. Files called like a key or a password stay shut to him. It goes to your own computer and nowhere else: addresses in the internet are refused. [All of it](docs:stan.md)
