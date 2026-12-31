# Network

Gigabit ethernet with DHCP, no Wi-Fi. Beam is called `luneo-beam` there; a line `# name beam-two` in `config.txt` on the card gives it another name, which two of them in one network need.

## From a PC

The same shell answers over SSH, with the same picture of it on the screen and in the terminal. Nobody can come in at first, and there are no passwords, only keys (ed25519).

1. Type `ssh pair` at the device. For two minutes it lets one PC ask, and shows the address and the fingerprint of its own key.
2. On the PC: `ssh ADDRESS`. If you have no key yet: `ssh-keygen -t ed25519`.
3. The device shows the fingerprint of the PC's key. Say yes there; nobody can do that from elsewhere.

From then on `ssh ADDRESS` gives the shell, `ssh ADDRESS 'ls /games'` the answer of a single line as text with its exit status, and `scp`, `sftp` and file managers (`sftp://ADDRESS/games`) reach the
files. What the device starts from and Beam's own (files in `/`, `overlays`, `/system`) can only be read there, and its secret keys not even that. A running game goes on meanwhile; `freeze` stops it, `go` lets it go on. There is one shell, so a second PC takes the place of the first
one; files can be copied beside it. `ssh` alone tells who may come in, `ssh remove 1` takes that back, `ssh off` closes the door until `ssh on`.

A device without a screen: put the public key of the PC into the file `system/ssh/authorized_keys` on the card.

On a paired PC there are two more programs: [`beam-mcp`](mcp.md) lets an AI see and control the device, [`beam-record`](record.md) makes videos.

## To other computers

`ssh user@name` opens a terminal on another computer (80x25, 256 colours), `ssh user@name command` only brings what the command says, also through pipes. `ssh key` shows the key of the device for the other side's `authorized_keys`;
passwords work, too. The other side needs an ed25519 key of its own.

`scp`, `curl` and `wget` bring files, `ping`, `nslookup` and `traceroute` tell whether somebody is there: see [the shell](shell.md#network). `curl` and `wget` know [https](https.md), too; what does the cryptography there is a pre-release that nobody has audited, so don't put a password through it that matters.

FTP and other services from before the web: [classics.md](classics.md).

## BBS systems

`telnet name port` calls a BBS: 80x25 with the letters and colours of a PC, `-t petscii` a C64 with 40 columns, `-t amiga` an Amiga. If the C64's character set is in `roms/c64`, its own letters are used. F9 (Back on a remote) sends and receives
files with ZMODEM, YMODEM, XMODEM or Punter, and hangs up; a file sent with ZMODEM comes by itself. Enter `~` `.` hangs up at once.

`dial` is the list of those one calls again: `dial add` asks for a name and an address, OK on an entry calls it, `dial name` does so without the list. If nobody picks up it calls again until somebody does, if you want. It is a text on the card, `/home/dial.txt`, with lines like
`My BBS: telnet -t petscii bbs.example 6400`.

## Safety

- **The shell** opens only to PCs with a key that somebody at the device said yes to. There are no passwords.
- **Updates** are taken only with the right [signature](updates.md#your-own-kernels).
- **The log** can be read by anybody in the network, with `beam-update log ADDRESS`.
- **Apps** never get a connection of their own, see [Apps in the network](programs.md#apps-in-the-network).
- **Pictures**: as long as Beam receives them, which is off at first, anybody in the network can send one while nobody else does. That needs no pairing and has no encryption.

Use it at home, not in a network with strangers.
