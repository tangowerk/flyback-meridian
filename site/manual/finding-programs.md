```sh
get tetris
```

Flyback looks for programs with that word in the network, and shows a list with title, maker, year, size and licence, if one is said. *Find programs* in the menu *Apps* does the same.

!!! note
    What is there is the work of others. Whether you may load and use it is up to you to know.

### Load one

| | |
|---|---|
| `Enter` | All about it, and there: load the file |
| `L` | Load at once |
| `W` | Other words |
| `N`, `P` | Next and previous page |
| `S` | Other places to look at |
| `Escape` | Back |
| `F1` | All of this as a list |
| `Q` | Leave |

A program goes to the folder of its machine, a `.zip` is unpacked, and Flyback asks whether to start it.

### Where it looks

- **[Internet Archive](https://archive.org)**: programs for every system.
- **[CSDb](https://csdb.dk)**: the C64 scene.
- **Your own places**: `E` opens the list `/home/sources.txt`. A text on a web server at home is enough, [see how](docs:get.md#sources-of-your-own).

None of them hears more than your words and the name and version of Flyback.

### A file whose address you know

```sh
wget http://nas/new.d64
```

### Apps by others

An app is a single file, `NAME.app`. Copy it to `/apps`, and it is in the menu *Apps*. It sees only its own folder and the file you give it. Before it gets more, or goes into the internet, Flyback asks.

`allow` shows what you have answered. [Write an app yourself](your-first-app)
