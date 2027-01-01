# The apps that come with Flyback

*Apps* in the menu bar starts them, also with a remote or a controller: for music and pictures it goes through the folders of the card, `music` and `pictures` first. In the shell `run`
finds what is in these two and in `apps` from any folder, and Tab finishes the name.

They are open like games: Super+Tab goes through all of them, and one that is left goes on where it was. There is one music player and one picture viewer: another song
or picture takes the place of the one before, and begins at its beginning. The one that is on already just goes on.

## Music

`run song.xm`, `run song.mod` or `run song.sid`; the other songs of the folder follow. Left and right change the song, up and down show the list, space pauses, Page up and Page down
go back and forth in the song, Tab changes the view (waves, notes, names), 1 to 0 mute a channel, Escape ends it.

A SID file often has several tunes: left and right go through them first, and C changes the sound chip (as the file says, 6581, 8580). It doesn't say how long it is, so
each tune plays for three minutes (`option sid-minutes`) or until it is silent, or only a soft, steady tone is left,
or as long as `Songlengths.md5` of the High Voltage SID Collection says, if that is in `/music` or `/music/DOCUMENTS`. The view, the volume, the chip and whether a song is repeated stay
as they were set, for all songs.

## Pictures

`run photo.jpg` (JPEG, PNG, GIF, BMP and the Amiga's IFF); the arrows go through the folder. Enter starts a slide show, up goes nearer, F changes how it fits, I tells the
name and size. Each picture gets the mode that suits it: 240p for pixel art, all the lines there are for a photo.

With a mouse the wheel goes to the next picture, and in the music player through the list.

## Clock and weather

`run weather`. It asks for a place first; nobody in the network hears of you before. Left and right go through three pages: the clock with the weather now and the next
hours, the days to come, and the clock alone in large. OK opens the settings: place, Celsius or Fahrenheit, 24 or 12 hours. Without a network the last forecast stays and says from when it is.
Weather data by [Open-Meteo.com](https://open-meteo.com/) ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), drawn anew and rounded here; it gets the place, rounded to
about a kilometre, and your address in the internet, at most every 15 minutes.

## Web radio

`run radio`. Stations that send MP3, by HTTP or HTTPS: *Search for stations* takes a line of any words, `jazz berlin`, `80s` or
`klassik schweiz`: each has to be in the name, in a genre, or say where the station is, and a country can be set for all searches. [radio-browser.info](https://www.radio-browser.info/)
gets these words and your address, in up to 8 short questions. Or write an address by hand, or `run list.m3u` (or `.pls`) from the card. *Keep this station* puts the one that plays into the list, which is `/saves/RADIO/RADIO.TXT`, an M3U.
OK switches a station on and off, left and right change the volume. The bar shows the seconds that wait against a line that stalls; if that isn't enough it says how many gaps there were.

## Meridian comes home

`run meridian`. A film of three minutes, drawn by the graphics chip while you see it, with thanks to the makers of Frontier: Elite II. The image has it. Updates don't bring it, as it is
too large for them: `showcase.zip` beside the release has `meridian.app` (38 MB) for a card that is there already. It goes into `apps` on the card or on the disk with Flyback's home. It needs a Pi with 2 GB or more. Any key ends it; Flyback's own hotkeys only leave it for a while.

## Bad Apple!!

`run badapple`. A shadow play of three and a half minutes in black and white. There is no video in it and no recording: joints, cloth and curves are computed 50 or 60 times a second, and a small synthesiser plays
our own arrangement. It is a **fan work based on Touhou Project, not official**: the melody and the characters are by ZUN, Team Shanghai Alice. Space or Enter: pause; left and right: other scenes; Escape ends it.
Source and whose work it is: [fan/badapple](../fan/badapple/README.md).

## Ringlet

`run ringlet`. Draw rings of light around the motes and darts, stay away from the thorns, never ring the violet squares. Eight directions and one button to dash; a remote's
arrows and OK will do. Much in one ring is worth far more than one by one.

## Apps in the network

An app that wants to use the network asks once at the TV set, and the answer is kept; *What apps may do* there or `allow` in the shell changes it.
The app never gets a connection of its own: Flyback makes it, only to addresses outside of the home network, and only while the app is the one that is on.

Apps by others are single files, `NAME.app`, copied to `/apps`. Such an app sees the file that it was given and a folder of its own, `/home/apps/NAME`; before it gets any other file, or goes
into the internet, Flyback asks once. A new version asks again. [apps.md](apps.md) says how to write one.

## Apps as files

All emulators, the radio, the weather and Bad Apple!! are files of their own in `apps` on the card: `c64.app`, `amiga.app`, `nes.app`, `pc.app`, `mac.app`, `neogeo.app`, `snes.app`, `vectrex.app`, `radio.app`, `weather.app`, `badapple.app`. The image has them, updates bring them, and without its file such an app
says which one is missing. `https.app` and `commands.app` beside them are no apps: Flyback itself uses the one for [https](https.md), and in the other one are the commands `ed`, `patch`, `cpio`, `art`, `get`, `finger`, `whois`, `news`, `irc`, `gopher`, `gemini` and `ftp` and the player of text adventures. Ringlet, the music player and the picture viewer can come as files, too: `scp ringlet.app ADDRESS:/apps/` brings a newer version, which counts from its next start on, instead of the one that is built in; its
states and settings stay. `rm /apps/ringlet.app` goes back. One that is made for another version of Flyback is left alone, and
`ls /apps` says so. If Flyback's home is a USB disk, `apps` there counts as well: of two files of an app the one that was made later runs. Whatever an app does, it only has its own memory. A Pi with 1 GB only runs those that need little memory: all of these but the Macintosh, the Neo Geo, the player and the viewer, of which the built-in ones run. `ls /apps` says so.

An app may have much data in its file, more than fits onto the card's partition or into an update. Such a file goes into `apps` on the disk with Flyback's home, by `scp` or by carrying the
disk over; it is still one file, and only its program is loaded at the start.
