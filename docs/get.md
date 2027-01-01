# Programs from the network

`get tetris` looks for programs with that word in the network. Its page is a list with title, who has made it, year, size and licence, if one is said. Enter shows all about one of them, a key loads it, and Flyback asks whether it is to start. `get` alone, or *Find programs* in the menu *Apps*, begins with the places to look at.

What is there is the work of others. **Whether you may load and use it is up to you to know**: the page says so the first time. Flyback only fetches it, and knows no place that is made for copies nobody may give away. In the list of the Internet Archive F1 has *Only with a licence*, which leaves out what says nothing about its rights.

| Key | |
| --- | --- |
| Enter | about it, and there: load the file that is chosen |
| L | load at once, if it is clear which file |
| W | other words, or an address |
| N, P | the next and the previous page |
| S | the places to look at |
| E | your own ones |
| Esc, left | back |
| F1, or the button for the menu | all of that as a list |
| Q | leave |

## Where it looks

- **[Internet Archive](https://archive.org)**: programs for every system. Its search is open to programs. What it only lends or shows in a browser can't be loaded.
- **[CSDb](https://csdb.dk)**, the database of the C64 scene. It is made for people, so Flyback asks it only when you press a key: one question for the words, one for what you open, one for a file, with a pause of some seconds between them. Nothing is fetched ahead, a list is forgotten with its page, and scripts can't use it.
- **Your own**: lines in the text `/home/sources.txt`, which E opens.

None of them hears more than your words and the name and version of Flyback.

## Where it goes

To where the system for it looks: `/games/c64`, `/games/amiga` and so on, music to `/music`, pictures to `/pictures`. Files that are for more than one system it asks about. A .zip is unpacked into a folder of its own there; a program for DOS stays packed, as [`hdimage`](games.md) makes a disk of it. What nobody here knows is saved where you say.

Before it loads more than 16 MB it asks, any key ends it, and then nothing of it is left; only if it was unpacking already, it says which files are there. If the server says a checksum, the file is compared with it. What is there already is only replaced if you say so.

## Sources of your own

A line has a name, an address, and how that answers. `{words}` in the address is what you search for; without it all of the list is fetched, and searched here.

    club  https://example.org/search?q={words}
    nas   http://nas/games.txt
    shelf https://example.org/api?q={words} json list=results title=name file=url

The first two answer with a text, a line for each program: `title | address | by | year | bytes | licence`. Everything behind the address may be missing, an address may be short (`games/tiny.d64`), and lines with `#` are for people. So a folder on a web server at home only needs such a text beside its files.

The third one answers with JSON. `list=` says where the list is, and the others what its things call `title`, `file` (the address), `by`, `year`, `size`, `licence` and `kind`. `a.b` is `b` in `a`, `a.0` the first one of a list. Those with the same name needn't be said.

## In scripts

| | |
| --- | --- |
| `get -l words` | the list as text: number, address, title and the rest |
| `get -l -p 2 words` | the next ones |
| `get -l -c words` | only what names a licence |
| `get -n 3 words` | loads the third one |
| `get archive:NAME`, `get https://…` | loads this; `archive:NAME/FILE` if there are several |
| `get -s club words` | looks in another place |
| `get -t mac disk…` | says for which system it is |
| `get -o file …` | puts it there, as it is |
| `get -f …` | replaces, and loads what is large, without asking |

In a pipe or a script it says only where the file or the folder is: `ls "$(get archive:NAME)"`.
