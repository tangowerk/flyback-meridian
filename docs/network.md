# Network

Gigabit ethernet, with DHCP or a fixed address, or [Wi-Fi](#without-a-cable). A new card is called `flyback` there, by the line `# name flyback` in its `config.txt`; two of them in one network need different names. A card from before 0.3.0 has no such line and keeps its old name, `luneo-beam`. `hostname flyback-two` in the shell does the same, without the card in a PC (`hostname -r` takes it back).

## The address

`ip` shows how it stands: address, mask, gateway, servers for names, where all that is from, and the cable. The page Network of the menu has it, too, under Address.

| | |
|---|---|
| `ip set 192.168.1.50/24 192.168.1.1 9.9.9.9` | a fixed address, then the gateway and who knows names (up to 3; without them it is the gateway). `ip set` alone asks for each |
| `ip dhcp` | the one from the network again |
| `ip renew` | asks the network for it anew |
| `ip keep`, `ip back` | keeps a new address, or ends it |
| `ip get address` | one value alone, for scripts: `address mask gateway names from left link mac name` |

**A new address is on trial for two minutes.** If nobody says `ip keep` until then, the one before comes back by itself; it also does with a restart. Whoever works from a PC loses the connection with
the change, comes back at the new address and says `ip keep` there: a wrong address locks nobody out. `-k` keeps it at once, for scripts at the device itself; by SSH it isn't taken.

SSH, shares, the clock, apps and what a PC sends follow the new address without a restart. What is kept stands in `/system/network` on the card. If that file is damaged or gone the address comes from the network, and
kernels from before don't read it.

## Without a cable

Wi-Fi is off until somebody wants it. The cable goes first: as long as one is plugged in everything goes over it, and Wi-Fi rests, 5 seconds after the cable is in.
It is in no network then and looks for none. When the cable is pulled out it goes there at once. `wifi scan` and `wifi join` work beside the cable, too: `join` tries the password and keeps it, then Wi-Fi rests again.

1. The radio's chip wants three files of its maker. Flyback's image has them, updates don't bring them. If your card doesn't have them in `/system/firmware`: they are in
   [Raspberry Pi's collection](https://github.com/RPi-Distro/firmware-nonfree/tree/bookworm/debian/config/brcm80211), as `cypress/cyfmac43455-sdio-minimal.bin`, `cypress/cyfmac43455-sdio.clm_blob` and
   `brcm/brcmfmac43455-sdio.txt`. With a PC that may come in: `scp FILES ADDRESS:/system/firmware/`. They are for the chip on the Raspberry Pi, and only for that (`LICENSE.cypress` beside them).
2. `wifi join` shows the strongest networks and asks for the password of the one you choose, which isn't shown. In the menu it is on the page *Network*.
3. From then on Flyback goes there by itself, also after a restart.

| | |
|---|---|
| `wifi` | whether it is on or rests, in which network, and which ones it knows |
| `wifi scan` | the networks around: how strong, how they are closed, their names |
| `wifi join NAME` | goes to this one |
| `wifi remove NAME` | forgets it, and its password |
| `wifi on`, `wifi off` | the radio |

- Networks with WPA2 and a password work, and open ones, in which anybody can listen. Those that only have WPA3, and those where each person has an account, don't. Nor do hidden ones, which don't tell their name.
- A fixed address of `ip set` holds for both, the cable and Wi-Fi.
- The maker's program for the chip is from 2021: the newer ones leave WPA2 to the computer, which Flyback can't do yet. Faults that were found in it since stay.
- Wi-Fi and Bluetooth share one antenna. Beside Wi-Fi a controller that was switched on couldn't connect, so Wi-Fi rests beside the cable. Without a cable, and with Bluetooth on, it saves power: it leaves the air while nothing is to do.
  Between two Raspberry Pis that was as fast as without, and a ping after a pause took 2 ms, not 1. Tried with one Xbox controller: it connected at once three times out of three, beside the cable and in Wi-Fi. If another one doesn't: `wifi off`, and on again once it is there.
- Names and passwords are on the card in `/system/wifi`. Neither the shell nor SSH shows that file, but whoever has the card can read it.
- Measured between two Raspberry Pis beside each other: about 7 MB in a second, and a ping takes 1 ms. Also tried with one router.

## From a PC

The same shell answers over SSH, with the same picture of it on the screen and in the terminal. Nobody can come in at first, and there are no passwords, only keys (ed25519).

1. Type `ssh pair` at the device. For two minutes it lets one PC ask, and shows the address and the fingerprint of its own key.
2. On the PC: `ssh ADDRESS`. If you have no key yet: `ssh-keygen -t ed25519`.
3. The device shows the fingerprint of the PC's key. Say yes there; nobody can do that from elsewhere.

From then on `ssh ADDRESS` gives the shell, `ssh ADDRESS 'ls /games'` the answer of a single line as text with its exit status, and `scp`, `sftp` and file managers (`sftp://ADDRESS/games`) reach the
files. What the device starts from and Flyback's own (files in `/`, `overlays`, `/system`) can only be read there, and its secret keys not even that. A running game goes on meanwhile; `freeze` stops it, `go` lets it go on. There is one shell, so a second PC takes the place of the first
one; files can be copied beside it. `ssh` alone tells who may come in, `ssh remove 1` takes that back, `ssh off` closes the door until `ssh on`.

In a terminal with 256 colours or more the shell looks as it does on the tube: amber on nearly black, the menu bar on top (F2 opens it, the arrows go through it) and the [status line](shell.md#the-status-line) below, if it is on and there are at least 40 columns
and 12 lines. `art` shows real pictures in kitty and Ghostty, and two colours in each letter elsewhere. When you come in Flyback asks the terminal what it can do; one that doesn't answer, or calls itself `dumb`, `linux` or `vt100`, gets plain letters in its own colours,
so `TERM=vt100 ssh ADDRESS` is the way to have that anywhere. The mouse stays the terminal's, to mark and copy.

A device without a screen: put the public key of the PC into the file `system/ssh/authorized_keys` on the card.

On a paired PC [`flyback mcp`](mcp.md) lets an AI see and control the device, [`flyback record`](record.md) makes videos.

## To other computers

`ssh user@name` opens a terminal on another computer (80x25, 256 colours), `ssh user@name command` only brings what the command says, also through pipes. `ssh key` shows the key of the device for the other side's `authorized_keys`;
passwords work, too. The other side needs an ed25519 key of its own.

`scp`, `curl` and `wget` bring files, `ping`, `nslookup` and `traceroute` tell whether somebody is there: see [the shell](shell.md#network). `curl` and `wget` know [https](https.md), too.

FTP and other services from before the web: [classics.md](classics.md).

## BBS systems

`telnet name port` calls a BBS: 80x25 with the letters and colours of a PC, `-t petscii` a C64 with 40 columns, `-t amiga` an Amiga. If the C64's character set is in `roms/c64`, its own letters are used. F9 (Back on a remote) sends and receives
files with ZMODEM, YMODEM, XMODEM or Punter, and hangs up; a file sent with ZMODEM comes by itself. Enter `~` `.` hangs up at once.

`dial` is the list of those one calls again: `dial add` asks for a name and an address, OK on an entry calls it, `dial name` does so without the list. If nobody picks up it calls again until somebody does, if you want. It is a text on the card, `/home/dial.txt`, with lines like
`My BBS: telnet -t petscii bbs.example 6400`.

**It sounds like a call.** While `telnet` and `dial` make the connection you hear the telephone and two modems: dial tone, the number (a name is typed on the keys with its letters), ringing until somebody is there, then what modems of that speed say to
each other, after the norms of the ITU: V.21, V.22, V.22bis, V.32bis or V.34. Busy, nobody there and a wrong name have tones of their own. All of it is computed. The connection is made meanwhile, and the other side gets its answers; the screen opens when the
modems are through. Any key skips the rest, Ctrl+C ends the call.

- `set modem-sound off` is for good, `on` is as usual, `all` is for `ssh`, too. *Modem* on the page *Sound* is the same. With the volume at 0 nothing is played and nobody waits. Scripts, and whoever works over SSH, are never kept waiting.
- `telnet -b 1200 name` is as slow as such a modem was, from 300 to 115200 bits a second, and sounds like it. Without `-b` a C64's terminal sounds like 2400, an Amiga's like 14400, all others like 33600, and all are as fast as the network. In the list:
  `Old times: telnet -b 300 bbs.example`. Files come at full speed.

A C64, an Amiga or a PC reaches BBSes with its own terminal program and [a modem](games.md#a-modem), which knows the names in this list, too.

## A language model at home

`ask setup` leads to a computer of yours with a language model, for [Stan](stan.md). Only addresses at home are taken.

## Safety

- **The shell** opens only to PCs with a key that somebody at the device said yes to. There are no passwords.
- **Updates** are taken only with the right [signature](updates.md#your-own-kernels).
- **The log** can be read by anybody in the network, with `flyback update log ADDRESS`.
- **Apps** never get a connection of their own, see [Apps in the network](programs.md#apps-in-the-network).
- **Pictures**: as long as Flyback receives them, which is off at first, anybody in the network can send one while nobody else does. That needs no pairing and has no encryption.

Use it at home, not in a network with strangers.
