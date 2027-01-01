![Test picture with the limits of the Neo Geo](../machines/neogeo.webp "Our own test picture, with the dots and colours of the Neo Geo")

### What it needs

- A Raspberry Pi with 2 GB or more.
- `neogeo.zip` in `/roms/neogeo`, the set of the board's ROMs as MAME has it.
- Games in `/games/neogeo`, each in its `.zip` as MAME has them. Leave them packed.

If something is missing in `neogeo.zip`, Flyback says what. A large game takes some seconds to start.

### Keys

| Neo Geo | Controller | Keyboard |
|---|---|---|
| A, B, C, D | the four buttons | `Z`, `X`, `C`, `V` |
| Start | Start | `Enter` |
| Coin | Select | `5` |

So on a controller: Select for a coin, then Start.

### Country

`board` under *Settings* chooses the country. Some games have another name or other texts then.

### What it can't do

- Cartridges whose chips are encrypted don't run, and say so.
- The picture is drawn line by line, not dot by dot. That is less exact than the C64, the Amiga and the NES.
