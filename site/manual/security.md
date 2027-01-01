Flyback is made for your home. Use it there, and not in a network with strangers.

### Who can do what

| | |
|---|---|
| The shell and your files | only PCs with a key that somebody at the device said yes to |
| Updates | anybody in your network can send one, but only those with the right signature are taken |
| The log | anybody in your network can read it |
| Pictures from a PC | anybody in your network, but only while you receive them, which is off at first |

There are no passwords for the device itself.

### Apps

Every emulator and every app has only its own memory. An app can't open a connection: it asks Flyback, and Flyback asks you, once. Apps never reach the devices in your home.

```sh
allow                  # what each app may do
allow set weather no   # change it; up to 0.3.0: allow weather no
```

### What lies on the card

Keys, pairings and what opens your network drives are in `/system`. No command shows them, and no app gets them, but **they aren't encrypted**: whoever has the card can read them.

If you give the card away, erase it first.

### Encryption

`https`, Gemini, and TLS for news and IRC use well-known libraries, rustls and ring. Nobody has audited how Flyback puts them to use. So take a password there that you use nowhere else.

There is no switch to accept a wrong certificate. [What it doesn't promise](docs:https.md#what-it-doesnt-promise)

### Your own signature

If you build Flyback yourself, you can put your own key on the card. Then it takes your updates, and no longer those of the project. An empty file refuses all updates. [How to do it](docs:updates.md#your-own-kernels)
