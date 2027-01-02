# Asking Stan

`ask` is a talk with Stan, an old TV repairman who lives in Flyback and knows its manual by heart, more or less. His words come from a language model on a computer of yours at home. Without one everything else works as before, and nothing of this is seen.

```
/ ask how full is my card?
We had 170 kilobytes on a disk and said thank you. This shows what is used and what is left.
  df
If it gets tight, throw out old states, not me.
/ df
```

## What it needs

A computer in your network with a language model that speaks OpenAI's interface (`/v1/chat/completions`), as llama.cpp, Ollama, vLLM and LM Studio do. He tells it a lot about Flyback before your question, so it wants room for 16,000 tokens at least, and a model with about 30 billion parameters knows much better what it talks about than a small one.
Ollama has less room than that unless it is told (`OLLAMA_CONTEXT_LENGTH=16384`), and like many others it listens only to its own computer at first (`OLLAMA_HOST=0.0.0.0`).

## Setting it up

`ask setup` asks for the address, the key and the model. In the menu *Flyback*, *Ask Stan* does the same. One by one:

| | |
|---|---|
| `ask setup address 192.168.1.20:8000` | where the model is; `http://` and `/v1` can be left out |
| `ask setup key` | asks for the key, if the server wants one. What you type or paste isn't shown |
| `ask setup model` | the models that are there, to choose one; `ask setup model NAME` takes this one |
| `ask -l` | only lists them |

A key is long, so paste it. From a PC that [is paired](shell.md#network):

```
ssh ADDRESS             # then: ask setup key, paste, Enter
ssh ADDRESS 'ask setup key' < key.txt
```

As a word of the line (`ask setup key abc`) it isn't taken, because it would stand in the history of both computers.

## Letting him search the web

Without this he only knows what his model has learned, what the manual says and what is on the device. With a search of your own he looks up the rest: tips for a game, the weather, what is new.

```
ask setup search 192.168.1.20:8888
/ ask how do I get past the first guard in that game?
Stan searches the web: ...
Stan reads www.example.org/tips
```

- He needs a [SearXNG](https://docs.searxng.org) at home that listens in your network. Its `settings.yml` must allow JSON, which it doesn't at first: `search:`, `formats: [html, json]`. Flyback asks it for `/search` with `format=json`; another path can stand in the address.
- A service of your own does, too, if its address ends with `/api/search`: it gets `{"query": "..."}` and answers with a list of `{"title", "url", "content"}`. If it is at the same address and port as the model it also gets its key. Nobody else ever does.
- `ask setup search off` ends it. Nothing is searched before you have set it up.
- A dim line from Flyback says what he looks for and which page he reads. He can only read pages that were found, or whose address you have written, and only out there, never at home. `robots.txt` counts, and a page has at most 1 MB, of which he gets 6,000 letters.
- If he has read a file of yours or what a script said since your question, Flyback asks before anything goes out, as a page could have told him to take it there. What he has read in the web counts as somebody else's words (see [what Flyback asks you first](#what-flyback-asks-you-first)).
- The words of the search go to your SearXNG and from there to the search engines that it uses. The pages see the address of your network and `flyback` as the name of the browser.

## Talking

| | |
|---|---|
| `ask how do I copy a disk?` | one answer |
| `ask` | a talk, until Escape |
| `ask why` | what went wrong: he gets the last command and what it said. After an error a small line reminds you of it |
| `ask next` | goes on with a task after 12 steps |
| `ask new` | he forgets what was said |
| `ask off`, `ask on` | he goes home, and comes back |

Escape or Ctrl+C stops an answer. He answers in the language of the question.

Ask him to do something and he does it. Ask him how it is done and he tells you, and the command waits in the line.

```
/ ask start giana sisters for me
Stan looks: find /games -name "*giana*"
Giana Sisters, the C64 one.
/ run "/games/c64/Giana Sisters.d64"
```

What changes nothing he looks at himself, without a question: names of files and games, room, settings, the help. A dim line says what it was. Flyback decides what only looks: `ls`, `find`, `df`, `cat`, `grep` and the like, and never anything that writes, starts something or goes into the network.
He gets at most 6,000 bytes of what such a command says, and nothing out of files whose names say that they are secret (`*.key`, `*password*`, `id_ed25519` ...), nor out of `/system`.

How something is done he looks up, too: the help of a command and the [manual](shell.md) that `man` shows. A dim line says what he reads (`Stan reads: man amiga-500, help mkdisk`). Flyback sees to it that he does:

- What the manual has about your question he gets in any case, if it clearly has something. The question may be in German, the manual is in English.
- A command of more than one step that he hasn't used in this talk, such as `mkdisk`, `unzip` or `format`, doesn't run before he has read how it is used.
- If he says that something can't be done and hasn't looked, he has to look first.
- After an error he gets the help of that command.

As long as he thinks, a dim line says what he is doing and, after 3 seconds, for how long. It goes when he speaks. Some models think for minutes; Escape stops them.

He isn't good at numbers, so Flyback counts for him: how many names there are, how many percent are free and on which disk games and states are, and what of the picture's place you have chosen yourself. A list of what you have is written by Flyback, up to 60 names.

### What he does at once

Whatever destroys nothing, if you ask for it: he starts games, music and apps, writes new files and scripts, makes folders, copies to where nothing is yet, and changes settings. A setting says what it was before, in a line that begins with `!`.

```
/ ask write me a script that counts my games
Stan writes ~/count.sh
/ sh /home/count.sh
214 games
The script is /home/count.sh, and it counts all folders below /games.
```

What takes several steps he does one after the other. He hears what each one said, and only then he tells you what came of it. If one fails the ones behind it don't run, and he has to think again. After 12 steps he stops, and `ask next` goes on. A game ends the task, as it has the screen then, unless he has the keys.
Escape, Ctrl+C or another line stops him at once. What has run stays as it is.

### When he takes the keys

He can press, type, point and use the controller, in a game, in an app and in the menu:

```
/ ask start giana sisters and press start
Stan wants the screen and the keys for this. Any key of yours takes them back.
   Let him    No
```

- That is asked once for each task. `Stan` stands in the corner of the picture as long as he has them, for 5 minutes and 40 steps at most.
- Any key of yours, the mouse or a button of a controller takes them back at once and ends the task. A PC that controls the device and Stan don't do it at the same time: if one has the screen his task ends, and Flyback says why.
- He never presses in the shell, in Flyback's own questions, where a password is typed, and on no page of the menu where something is paired, allowed, deleted, updated or switched off. There he doesn't read what stands on the screen either.
- On a page of the menu he takes entries and values by their names (`press -t system`, `press -t quiet`). If there is no such value the entry keeps the one it had.
- If a line of his needs your answer, the game stands still until you have given it, and a page of the menu closes. That is also so before he types into a program after he has read a file of yours.

He sees what Flyback itself has written: the shell, the menu, apps. Ask him *what is on the screen?* and you see what he sees (`screen` shows it, too). What a game paints he can't read. If the model on your computer takes pictures he gets the picture as well; if not, he says that he can't see it.
What stands on the screen is somebody else's words to him and allows nothing.

### What Flyback asks you first

Flyback decides this, and not Stan:

- what deletes, overwrites or moves onto something that is there; `!` says what would be lost, and *No* is the first button
- formatting, restarting, switching off, installing, keys and pairing. Keys, pairing, the network, permissions and his own setup he doesn't even propose while he does something for you, unless you have asked for that
- programs that talk with other computers, and what runs by itself at a start, such as `autoexec.sh`
- more lines behind a script of yours, a name that means something else until now (`dir.sh`, `ll.sh`, a script called like a game) and the lists that Flyback goes by, such as `sources.txt` and `dial.txt`
- scripts that do more than look, calculate, wait, ask you something, make folders and write new files; Flyback reads them first. One that never ends you stop with Escape
- a line that puts what is in a file with keys or passwords into another file or an archive (`tar -cf backup.tar *`, `md5sum * > sums.txt`), once and before it begins. Such files say it by their names: `box.key`, `passwords.txt`, `api-token.txt`, also `.history`, where what you have typed is
- a name that only comes out when the line runs (`$x`, `$(...)`, `/home/b*n`), where it says what to do or where something goes. If its beginning is known (`mkdir "disk$i"`, `cp a.txt "new/$f"`) it is looked at while it runs
- everything it doesn't know

A text that he has read may have been written by somebody who wants something from him. So once he has looked into a file or seen what a script or an app printed, Flyback also asks before something is copied to a stick or a drive in the network, before an app starts or a script that does more than look and make new files, and before a new command is put into `/home/bin`. This ends with your next question.

If an archive or a folder brings something that starts by itself, or a name that means something else until now, the question says so (`It brings ~/autoexec.sh`). A yes is for the line and for what the question has named: if something of that kind turns up that wasn't named, it is refused, and he has to ask about it with a line of its own.

*No* ends the task.

What runs without a question is watched while it runs, whatever the line looked like: a copied folder, an archive or a script may bring what nobody saw in it. Then these are refused, and he hears why, so that he can write a line that asks you:

- what starts by itself (`/home/autoexec.sh`, `/home/bin`), and Flyback's own files: `/apps`, `/system`, `/roms`, and what the Pi starts from
- replacing or deleting a file that was there before, and moving one to `/tmp`, where it is gone with the power
- sticks and drives in the network, once he has read something that isn't from you
- whatever would only harm later: more lines behind a script of yours or in one of the lists, a file under whose name you start something else, and a script where he has moved yours away
- whatever `part` changes on a disk or in an image that was there before, and copies of whole disks: nobody can tell by a name what is in there. Looking at disks (`part`, `part show`, `part check`) is free
- writing or erasing the floppy disk in the drive. `floppy info` and `floppy rpm` are free, too
- keys and passwords under another name. If a line has read one you see what it says, and he doesn't, and from then on the line writes nothing more. Copying or moving a key as it is, under a name that still says so, is fine
- changes of who may come in, of his own setup and of the name of the device

After a key was on the screen he gets no picture of it until you type `clear` or press Ctrl+L. Of a line that has read a key he hears only whether it went well.

What short names and functions mean and where programs are looked for (`PATH`, `IFS`, `HOME`) is after such a line as it was before.

While he only looks at something, nothing at all can change.

### When you only want to know

To a question such as *how do I copy a disk?* the commands come into the line when he is done, one after the other: Enter runs one, Escape takes them away. In the talk they stand below his answer, and Enter alone runs the first one. Where something would be lost Enter in the talk only puts the command into the line.
He knows by the words which of the two you want, in English and German. In another language the commands always wait for you, unless the sentence begins with an English or German word for doing something.

Flyback looks at each command before you see it: whether there is such a command, with these options, and whether the game, the files and the folders are there. If not, he gets the nearest names and has to think again. That doesn't make it right.

A text or a script goes below `/home` or `/tmp` and has up to 150 lines. Flyback checks the commands in a script. If the file is there already you see all of the new one, and the question is *No* or *Write it*. If one of his lines leads to a question of Flyback's, such as *Replace it?*, the answer that loses nothing is chosen: Enter alone keeps what is there.

Without somebody in front of it (`ask "..." | cat`, `ssh ADDRESS ask ...`) his commands and texts are only words. That is on purpose: nobody is there to answer a question.

Flyback doesn't take his word for a script. If one was asked for and none was written, he has to write it before he may say anything of it; a name that is taken gets a number behind it (`hello-2.sh`), unless the file itself is meant; if he names only a folder, the text gets a name in it, from your words or its first comment; what the card doesn't take goes back to him with the reason; a line that has run in this task already, or that wants a file that isn't there, goes back to him and not to the person; and a file that he names at the end and that isn't there is said to be missing.

## What goes where

- The computer with the model gets your question, the talk, what he looked up, the version of Flyback, the folder you are in, the names of sticks, shares, apps and settings and the game in front; with `ask why` also the last command and what it said. And what the commands said with which he has looked at something, as names of files; the text of a file if he has looked into it. What is on the screen goes there when he looks at it, in words, and as a picture if the model takes pictures.
- Without a search nothing leaves your network. With one, its words and the addresses of the pages do.
- Only a computer at home is asked for his words. Key and talk go there over plain http, which anybody in between can read; that is why an address out there is refused.
- Address and key are in `/system/stan` on the card. Neither the shell nor SFTP shows that file, and the program that talks with the model doesn't get to see them either. Whoever has the card can read it. Another address forgets the key.
- The talk is in `/home/.stan`, the last 12 questions of it. `ask new` empties it.
- What a model says are words to Flyback, and nothing else: control characters are taken out, an answer has an end, and nothing in it starts anything.

He is a language model in an old work coat: he can be wrong, in good sentences.
