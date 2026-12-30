# Sound over HDMI

With a picture over HDMI the sound goes to the display and to the Pi's jack. With a CRT it only goes to the jack. Which of them a device has is decided at its start: see *One output* in the [README](../README.md#one-output).

## Try it

1. Plug a TV set, or a monitor that has speakers or a socket for headphones, into the HDMI port next to USB-C. Not through an adapter to DVI or VGA, which carries no
   sound. Turn its volume up.
2. Switch the Pi on. The music of the start screen comes out of the display.
3. *Beam* → *Sound...* in the menu bar has test tones: *Left* and *Right* have to come from their own side, and *Sweep* rises evenly from 40 to 15000 Hz. Leave a tone on for some minutes: it
   has to stay clean, without clicks or gaps, and the picture must not flicker.
4. *Goes to* on the same page: `both`, `jack` or `hdmi`. In the shell it is `set sound-out hdmi`.

Speakers at the jack and in the display at the same time may sound like an echo: many displays take their time with the sound, the jack doesn't. Then choose one of the two.

## If nothing is heard

- With `both` Beam asks the display whether it takes sound. `hdmi` sends it also if the display says nothing about itself, so try that.
- The log (`beam-update log ADDRESS`) has a line that begins with `hdmi:`. `sound, and the jack at 74250 kHz` means that it is on its way; the number is that of the picture's pixels.
  `no display that takes sound` means that the display says it has no speakers, or says nothing.
- A display that is plugged in or switched on later is asked again.

What is sent: two channels, 48 kHz, 16 bits, not compressed. That is what every display with sound over HDMI has to take.
