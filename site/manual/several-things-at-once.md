You can have several games and programs open. One of them is in front and runs, the others stand still, exactly where you left them.

![Super and Tab go round: from a game to the next open one, to the programs, to the prompt, and back to the game](draw:round)

### Go from one to the next

| | |
|---|---|
| `Super` + `Tab` | Round through everything that is open |
| `Super` + `Escape` | To the prompt, and back again |

On a controller, Select and the right shoulder do the same as `Super` + `Tab`.

### See what is open

```sh
open                # all that is open
go ringlet          # on with this one
stop ringlet        # end it, and keep its state
```

*Open* in the menu *Apps* is the same list.

### How many

- **Games and apps:** eight stay in memory. For one more, the one that wasn't used for longest has to make room. Its state is on the card, and `go` loads it from there.
- **Programs of the shell**, such as `edit`, `mc` or a text adventure: four may stand still.

After switching on, nothing is open. Games start where you stopped all the same.

### What goes on behind your back

- **Music** from the player or the radio plays on while you are in the shell {next}. A game ends it.
- **`irc`** stays connected.

Everything else waits. A call with `ssh` or `telnet` stands still, too, and the other side may end it after some time.

### When something hangs

`ps` lists what is at work, and `kill ringlet` ends it at once. What it did since its last state is lost, the state stays.
