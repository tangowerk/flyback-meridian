### edit

```sh
edit notes.txt
```

The text opens in a frame below the line. Type, and press `Ctrl` + `S` to save. Nothing else saves.

![The editor with a short script](../pictures/manual/edit.png)

| | |
|---|---|
| `Ctrl` + `S` | Save |
| `Ctrl` + `F` | Find |
| `Ctrl` + `Z`, `Ctrl` + `Y` | Undo, and do it again |
| `Shift` + arrows | Mark |
| `Ctrl` + `C`, `Ctrl` + `X`, `Ctrl` + `V` | Copy, cut, paste |
| `Escape` | Leave |

If the text isn't saved, `Escape` asks first. A text may have up to 256 KB.

While Flyback saves, the old file stays until the new one is whole. So you have one of the two even if the power goes.

### vi

`vi notes.txt` has the whole screen and the keys that you know from elsewhere. `i` begins to write, `Escape` ends that, `:w` saves and `:q` leaves.

### Without opening a file

```sh
echo "Two stamps" >> notes.txt              # add a line
sed -i 's/colour/color/g' notes.txt         # change a word everywhere
```

### Texts of old systems

Texts from DOS or an old Macintosh have other letters. `iconv` turns them into today's:

```sh
iconv -f CP437 readme.txt | less
```
