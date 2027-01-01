# Text adventures

Flyback plays story files for the Z-machine: the adventures of Infocom, and the many that people have written for it since. Zork I, II and III are on the card image. Their owner has published them under the MIT license; the files are from
[github.com/historicalsource](https://github.com/historicalsource).

```
run zork i
```

or choose it in the list of games. Then type in English what you do: `open mailbox`, `read leaflet`, `go north`, `take all`, `inventory`. Each story answers for itself what it understands.

**A card from before 0.2.0** doesn't have them, and an update doesn't bring them: copy the three files from `games/story` of the new image, or fetch them with `scripts/stories.sh` and `scp` them to `/games/story`.

## Files

| Ending | What it is |
|---|---|
| Z1 to Z5, Z7, Z8 | story files, by the version of the machine they are for |
| DAT | the same, as they once came on disks: only in `games/story` they are in the lists; `run PATH` starts one anywhere |
| Z6 | has pictures and windows of its own, and can't be played |

They go into `games/story` on the card, a USB disk or a share. Newer ones are at [ifdb.org](https://ifdb.org) and [ifarchive.org](https://ifarchive.org); a .zip has to be unpacked first, and files called `.zblorb` or `.ulx` aren't for this machine.

## Playing

| Key | |
|---|---|
| Escape, or Back on a remote | leaves; next time it goes on there |
| Super+Escape | to the prompt and back, [as with a game](shell.md#several-programs): the story stays open |
| Page up, page down, the wheel | looks back at what was said |
| Up, down | the lines you typed before |
| F9 | colours: white, amber, green, blue. The amber and the green screen have one colour and show no others |
| any key at `[MORE]` | the next page |

- **It goes on where you stopped**, also after the power was cut: the state is stored when you leave, and some seconds after your last line. `restart` begins anew.
- `save` and `restore` ask for a name. Escape there means neither.
- `undo` takes back a move, also in old stories that don't know the word: up to 50 of them.
- `quit` ends the story. The next time you are where you were before it.

The states are in `/saves/STORY`, in a folder for each story. `NAME.qzl` has the format Quetzal, which other interpreters read, too.

It works the same in a terminal over [SSH](network.md#from-a-pc), and beside a game that is frozen.

## What isn't there

Transcripts, sounds other than bleeps, and the font with graphics that a few stories of version 5 ask for: they are told so, and most do without.
