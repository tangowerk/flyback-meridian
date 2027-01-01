### Your own music

Put XM, MOD and SID files into `/music` and start one:

```sh
run song.xm
```

The other songs of the folder follow. Without the shell: *Music player* in the menu *Apps*.

![The music player with the waves of each channel](../pictures/manual/player.png)

| | |
|---|---|
| `←`, `→` | The song before, the next one |
| `↑`, `↓` | The list |
| `Space` | Pause |
| `Page Up`, `Page Down` | Back and forth in the song |
| `Tab` | Waves, notes or names |
| `1` to `0` | Mute a channel |
| `C` | The sound chip of a SID file |
| `Escape` | End |

`Super` + `Escape` leads to the shell, and the music plays on {next}. Its name is in the status line then: a click pauses it.

### How long a SID tune is

The files don't say it, so each tune plays for three minutes. If you put `Songlengths.md5` of the High Voltage SID Collection into `/music`, Flyback knows better.

### Web radio

```sh
run radio
```

Choose *Search for stations* and type any words: `80s`, or `klassik schweiz`. OK switches a station on and off, left and right change the volume, and *Keep this station* puts it into your list.

Only stations that send MP3 work. The search goes to [radio-browser.info](https://www.radio-browser.info/), which gets your words and your address in the internet.

A list from elsewhere works, too: `run list.m3u`.
