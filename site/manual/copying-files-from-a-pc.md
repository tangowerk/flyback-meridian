Your PC uses what it has already: `ssh`, `scp` and `sftp`. There are no passwords, only keys, and a PC has to be let in once.

### Let the PC in

![Three steps: ssh pair on the device, ssh and the address on the PC, and yes on the device](draw:pair)

1. On the device, type `ssh pair`. It shows its address and waits for two minutes.
2. On the PC, type `ssh ADDRESS`.
3. On the device, compare the fingerprint and say yes.

If your PC says that it has no key, make one with `ssh-keygen -t ed25519`.

![What the device shows after ssh pair](../pictures/manual/pair.png)

### Copy files

```sh
scp game.nes ADDRESS:/games/nes/            # one file
scp -r music ADDRESS:/                      # a whole folder
scp ADDRESS:/home/notes.txt .               # and back
```

File managers that know SFTP open `sftp://ADDRESS/games`.

### Use the shell from the PC

`ssh ADDRESS` opens the same shell as on the TV set. `ssh ADDRESS 'ls /games'` only brings the answer.

There is one shell: what you type there is seen on the screen, too.

### Who may come in

| | |
|---|---|
| `ssh` | Who has a key |
| `ssh remove 1` | Take it back from the first one |
| `ssh off`, `ssh on` | Close the door for all, open it again |

### A device without a screen

Put the public key of the PC into the file `system/ssh/authorized_keys` on the card.
