# From a button to the picture

How long it takes until a button is seen in a game that runs on the Pi, what of it is Flyback's, and how to measure it again. Without the controller and the display: what they take comes on top.

## When a picture is begun

The display sets the pace. For each vsync a game computes one picture, and everything that is pressed until its beginning is in it. So it is begun as late as possible: the longest picture of the last
few minutes, with the time to draw it and 2.5 ms in reserve, still has to be ready for the next vsync (`crates/emu/src/late.rs`).

- At first, and after one that came too late because of this, pictures begin right at the vsync. From there on each begins 1/1600 of a period later than the one before, so that the sound never runs out.
- After one that came too late there are 2 ms more in reserve, at most 6. They are taken back slowly.
- The first 256 pictures of a game are forgotten afterwards: games take longer when they start.

A game whose rate is within 2 % of the display's runs at the display's rate. Any other one keeps its own (`crates/emu/src/pace.rs`): if it is slower, some pictures are shown for two vsyncs; if it is
faster, there are two pictures for one vsync now and then, and only the second is shown. A game that is too slow for the Pi shows fewer pictures, but never none.

## The numbers

Measured on 2026-12-30 on a Raspberry Pi 4 with 8 GB at 1500 MHz, 40 changes of the button each, on average. The first column is an earlier kernel that began each picture right at the vsync, measured with the
same programs. The other ones are of one run of the command below; the same run half an hour before differed by up to 0.2 vsyncs.

| Game, mode | Vsyncs, begun at the vsync | Vsyncs now | ms now | of it: until it is read | the game's own | Flyback: compute, draw | to the vsync | Begun after the vsync |
|---|---|---|---|---|---|---|---|---|
| C64, its own mode | 4.50 | 3.33 | 57.1 | 9.8 | 39.9 | 4.8 | 2.6 | 12.5 ms |
| Amiga, its own mode | 4.50 | 3.38 | 56.2 | 10.2 | 40.1 | 3.4 | 2.6 | 14.1 ms |
| NES, its own mode | 3.50 | 2.23 | 29.1 | 8.5 | 16.6 | 1.3 | 2.6 | 12.7 ms |
| NES, 576i50 | not measured | 2.30 | 34.8 | 10.2 | 14.2 | 2.6 | 7.8 | 14.7 ms |
| C64, 720p60 | 5.00 | 4.20 | 61.4 | 11.2 | 40.4 | 7.1 | 2.6 | 6.9 ms |
| C64, its own mode, one picture ahead | 3.50 | 2.60 | 41.0 | 10.8 | 19.9 | 7.7 | 2.6 | 9.7 ms |

About 17 ms of the first line are Flyback's, more than half of it because a button is read once in a picture and on average half a picture passes until then. The rest is the program's: it shows two pictures later what it has
seen. Only `run-ahead` takes something of that away.

How steady it is, from the lines that begin with `game:` in the log (`flyback update log ADDRESS`): among the last 500 pictures of each of these runs none missed its vsync, and
there was no gap in the sound. A program for the NES that
needs 3 ms a picture ran for two minutes in 576i50, 60 pictures a second on a display with 50: 7500 pictures, none late, no gap. Before there were two pictures for one vsync, it was too slow there and
had 812 gaps in two minutes.

## Measure it again

It takes a Pi in the network that accepts updates signed with your key. Nothing is written to its card: the kernel runs from RAM, brings its games along, and in the end the Pi goes back to the kernel on
its card.

```
scripts/bench.py ADDRESS --build --lag c64:own nes:576i50 c64:own:1
```

Each part is a game, a mode, and how many pictures ahead (`run-ahead`), and takes about a minute. The three games are programs made for this, for the C64, the Amiga and the NES
(`crates/emu-check/c64/lag.asm` is the first). The picture is red as long as the fire button of the first controller is down. The C64's and the Amiga's look at the button once in a picture, work out the next
one, and show that when it begins, as many games do. After 35 s, when the beginning has moved as far as it goes, the button is pressed and let go over the network, 40 times in all, at any time of a
picture. The kernel looks at the corner of each picture that it has drawn and writes a line that begins with `lag:` to the log for each change (`crates/kernel/src/play/lag.rs`).

- `vsyncs`: from the button to the vsync from which on the picture is on the display, counted in vsyncs.
- `ms`: the same as time, the sum of the next six.
- `until it is read`: the button waits for the beginning of the next picture. `game`: the pictures until the program shows it. `computed`: the one that shows it. `waits`: until it is drawn, `drawn`:
  drawing it, `to the vsync`: until the display begins with it.
- `begun`: how long after the vsync pictures begin. `missed`, `gaps`: pictures that were not ready for their vsync, and gaps in the sound, among the last 500 pictures.

Only the rules are tested on a PC, with a simulated display: `cargo test -p flyback-emu --lib pace`. QEMU is too slow for these numbers.
