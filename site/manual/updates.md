### From a PC with Linux

1. Get `flyback-tools-x86_64-linux.tar.gz`, `flyback.update` and all files that end in `.app.update` from the [releases](https://github.com/tangowerk/flyback-meridian/releases).
2. Unpack the tools.
3. Send the update:

```sh
flyback update send flyback.update *.app.update ADDRESS
```

The PC doesn't have to be paired, but must be in the same network.

### What happens then

The new version starts on trial. Once it has an address from the network it stays. If it doesn't get that far, the old one is back after about a minute.

![An update: the new version is written beside the old one and starts on trial; if it works it stays, otherwise the old one comes back](draw:update)

Games, states and settings stay as they are. Only updates with the right signature are taken.

```sh
flyback update status ADDRESS       # trial, confirmed or card
flyback update log ADDRESS          # what the device has to say
```

`ver` on the device shows which version it is.

### From Windows or macOS

There is no program for them yet. Put the card into the PC and copy `kernel8.img` from the release over the one on the card, and the files in `apps.zip` into the folder `apps`.

### Back to the version before

*Flyback*, *System*, *Previous kernel*.

### What an update doesn't bring

Free games, text adventures and the film are only on new cards. The release has them as files: `programs.zip` and `showcase.zip`.
