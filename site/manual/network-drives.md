A share of a NAS, a PC or a server with Samba becomes a folder:

```sh
mount -u kim //nas/music
ls /net/music
```

Flyback asks for the password of `kim`. Without `-u` it goes there as a guest. `nas` is a name or an address.

### Keep it

After the first time, Flyback asks whether the share shall come back with each start: *Keep it* or *Not now*.

| | |
|---|---|
| `mount` | What is there, and how it stands |
| `umount music` | End it |

### Games on a share

They are in the list of games if they are in folders such as `games/c64`. States and settings stay on the card, or on the disk that is Flyback's home.

### What works

SMB 2.1 to 3.1.1. It was tried with Samba and one NAS, not yet with Windows. The first version of SMB isn't safe and isn't spoken.

### How safe it is

With a password everything is signed, so nobody on the way can change it. It is only encrypted if the server demands it.

If you keep a share, what opens it lies on the card, and isn't encrypted. Give Flyback a user of its own on the server, one that may do nothing else.
