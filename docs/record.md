# Videos of what Beam shows and plays: flyback record

`flyback record` runs on a PC, takes every picture and every sample of a luneo-beam in the network, and makes a video of them: from the first picture after the start over shell, menu and games, through all changes of the mode.
Nothing is filmed or guessed: the device sends the pixels it shows, and the samples that go to its jack.

## Use

1. Pair the PC, as for SSH: `ssh pair` at the device, `ssh ADDRESS` on the PC, yes at the device.
2. Get it: `flyback` is in `beam-tools-x86_64-linux.tar.gz` of each [release](https://github.com/tangowerk/luneo-beam/releases) (`aarch64` for ARM), for any Linux. Or build it: `cargo build --release -p luneo-beam-tool`, then it is `target/release/flyback`. It needs `ssh` and `ffmpeg`.
3. Record:

   ```sh
   flyback record ADDRESS video.mkv                                             # until Ctrl+C
   flyback record --restart --seconds 60 ADDRESS video.mp4                      # restarts the device, begins with its first picture
   flyback record --restart --script docs/demo.beamscript ADDRESS video.mkv     # and lets a script work with it
   ```

ADDRESS is whatever `ssh` takes; `-i KEY`, `-F FILE` and `-o OPTION` are those of `ssh`. `flyback help record` lists all options. `--next` waits for a start that somebody else causes, such as `flyback update run` with a new kernel.

The video is 1440x1080 (1920x1080 if all of it is 16:9) with 50 or 60 pictures a second, whichever was on the screen for longer. Every mode gets the shape it has on a TV set of 4:3: as meant by the standard, without
what somebody has moved or stretched for a set of their own. Interlaced modes become whole pictures, one for each field. A mode with another rate than the video loses or repeats single pictures; `--fps` decides otherwise.
`--raw` keeps everything as it was sent instead: a file without loss for each mode, and the sound. `--keep` keeps the recording, from which `--from` makes other videos later.

At the end it says how many pictures were dropped, whether the sound had gaps, and whether it was the device's to the last sample. The time in the video is that of the sound, so the two can't drift apart.
What is dropped if the network or the PC is too slow are pictures, never sound.

While somebody records, `ssh` in the shell and the status page of the menu say who, and the log tells what it costs. The picture itself has no sign, since it would be in the video. The sign for control from afar is left out
of the video, too (not in QEMU), and so is the device's address in its self test: both would tell everybody names from your network.

## Scripts

One thing in each line, one after the other; `#` begins a comment. [demo.beamscript](demo.beamscript) is an example.

| Line | |
|---|---|
| `sleep 1.5` | seconds |
| `wake` | ends the start screen or the screen saver |
| `type words` | types as a person does; `\n` is Enter |
| `enter words` | the same, and Enter |
| `press super+escape`, `press left space 0.5` | keys one after the other, as in `flyback mcp`; seconds (with a point) to hold each of them |
| `down shift`, `up shift` | holds keys, lets go of them |
| `pad left fire 0.5` | joystick, all of them together, for so many seconds |
| `mouse 40 -10 click right` | moves it, then does something: `move`, `click`, `double_click`, `down`, `up` |
| `open galaga`, `open shell` | brings something that is open to the front |
| `disk 2` | puts another disk in |
| `run freeze` | a line for the shell over SSH, which nobody sees |
| `until start`, `until shell`, `until game NAME` | until that is on the screen |
| `until text words` | until the shell shows them, all in one line |
| `until still`, `until change` | until the picture stands still, or changes |

`until` waits for 30 seconds, or as long as `within 60` at its end says; if it doesn't come by then the script ends, and the recording with it. (`still` and `change` go on.) If somebody at the TV set presses a key, the script ends as well.
Letters inside a game can't be read.

## How it works

The PC asks over SSH: subsystem `record`, two bytes: version (1) and 1 (from now on), 2 (from the next start on) or 3 (the same, and restart). The answer is a 0 and a text for people (no), or 1, a port (24199, little endian as everything
here) and 64 random bytes: the key for this one recording. So only paired PCs get one, and only one records at a time.

The stream is a TCP connection to that port:

1. The device sends 12 random bytes. The PC answers with 16 that prove that it has the key (`hello` in `crates/record/src/seal.rs`). Whoever doesn't is sent away.
2. The device sends pieces: length - 1 in two bytes, up to 16 KB of contents encrypted with ChaCha20, and the 16 bytes of Poly1305 that vouch for them. The number of the piece is the nonce, so nothing can be changed, left out or sent twice.
3. The PC sends nothing more. When it closes its side, the device sends what is left and an end with its own count.

The contents are events (`crates/record/src/event.rs`): a mode with its shape, a picture (one field if interlaced) with the number of the sample that was to be heard at that moment, its lines, samples, silence, the end.
Lines are packed without loss against the picture before (`pack.rs`): what stays costs next to nothing, the start screen about 4 to 6 MB a second.

In the device, everything waits in a ring of its own. A picture is packed in small parts, one in each turn of the main loop, from the page that is on the screen; none is copied or held for that. If the page is needed before all of it was
packed, or the ring is nearly full, that picture is dropped and counted.

| RAM | |
|---|---|
| `0x0F04_0000`, 112 bytes | the note for the next start: key and PC. Read once, then deleted |
| `0x4000_0000` to `0x6000_0000` | while something is recorded: the picture before, then the ring. More than a minute of the start screen |
| `0x1A00_0000` to `0x2000_0000` | the same on a Pi with 1 GB |

The recording ends when the connection does, when the PC may not come in any more (`ssh off`, `ssh remove`), and when nobody has come for it after two minutes.
