!!! note "Next release"
    Wi-Fi isn't in version 0.3 yet.

```sh
wifi join
```

Flyback shows the strongest networks. Choose yours and type its password, which isn't shown. *Join a Wi-Fi* on the page *Network* does the same.

From then on Flyback goes there by itself. A cable goes first: as long as it is plugged in Wi-Fi rests, and when you pull it out Flyback goes into the network at once. `wifi scan` and `wifi join` work beside the cable, too.

### The other commands

| | |
|---|---|
| `wifi` | How it stands, and which networks it knows |
| `wifi scan` | The networks around |
| `wifi remove NAME` | Forget one, with its password |
| `wifi on`, `wifi off` | The radio |

### With a Bluetooth controller

Wi-Fi and Bluetooth share one antenna, and Flyback lets them take turns. You can leave Wi-Fi on. If a controller doesn't connect all the same, type `wifi off`, or plug in a cable.

### Which networks work

Those with WPA2 and a password, and open ones. Networks with WPA3 alone don't, nor hidden ones, nor those where each person has an account.

It was only tried with one router and between two Raspberry Pis.

### "needs a file from the maker of the radio's chip"

A new card has the three files. A card from before doesn't, and an update doesn't bring them. [Where they are](docs:network.md#without-a-cable)

### The password

It is on the card in `/system/wifi`. The shell doesn't show it, but whoever has the card can read it.
