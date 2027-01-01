### Volume

`volume` in the shell, or *Flyback*, *Sound* in the menu. The keys for volume and mute on a remote or a keyboard work at any time.

### Where it comes out

- **With a TV set:** always out of the jack of the Raspberry Pi.
- **Over HDMI:** out of the display and the jack at the same time. *Goes to* on the page *Sound* leaves one of them.

If you hear an echo, the display is later than the jack. Choose one of the two.

### Test it

*Left*, *Right* and *Both* on the page *Sound* are test tones. *Sweep* goes from 40 to 15000 Hz.

![The page Sound](../pictures/manual/sound.png)

### What you can switch off

| | |
|---|---|
| `set drive-sound off` | Disk drives in games: also `soft`, `normal`, `loud` |
| `set system-sound off` | Flyback itself, for example when a stick is plugged in: also `quiet`, `normal` |
| `set modem-sound off` | The telephone and the modems of a call |
| `tick off` | The letters that tick while text comes in |
| `baud off` | Text at once, without ticking |

`sound` lists everything that Flyback can say, and `sound crash` plays one of them.

### Nothing to hear over HDMI?

Choose `hdmi` at *Goes to*. Flyback sends the sound then even if the display doesn't say that it takes any. An adapter to DVI or VGA carries none.
