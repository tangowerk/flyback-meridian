# The scene: what the engine draws, and in which form it gets the land

`crates/scene` draws, `tools/scene` prepares. This page is the contract between the engine and whoever makes the land, the city and their pictures. The place is one of
our own: nothing in it is modelled after a scene, a ship or a building of another work.

## World
- Metres. x to the east, y up, z to the **south**. The sea is y = 0.
- The land is a square of 16384 m around (0, 0). Whoever flies sees at most about 12 km of it.
- `light.json` lies with the land's data and is packed from there, no number of it is fixed anywhere (the one here is its first version): directions to the sun and the moon (not of length 1, normalise), their light and that of the sky, linear. **Both sides read this file**; whoever changes it
  bakes the land again. All colours are linear light unless it says sRGB. A white surface that faces the sun gives `sun / pi`.

## Files (little endian, in one folder)
| File | What | Size |
|---|---|---|
| `land.raw` | heights, 2048 x 2048 `f32`, metres; rows from north to south, in them west to east; point (i, j) lies at x = (i - 1024) * 8, z = (j - 1024) * 8 | read on the PC only |
| `baked.tex` | 4096², ASTC 6x6 **sRGB**: light that leaves the ground / `baked_scale`, with colour, sun, sky, shadows of land, buildings and plants on it, no haze | 9.7 MB |
| `fine.tex` | may be missing: like `baked`, 4096², but only 4096 m wide, 1 m for each texel; `places.json` says where. The same light and colours as `baked` | 9.7 MB |
| `fine_night.tex` | 4096², ASTC 8x8 sRGB, where `fine` lies: like `baked_night` | 5.6 MB |
| `glow.tex` | 1024², ASTC 6x6 linear, repeats: red, green, blue are three patterns of lit windows, mixed by `chance` | 0.6 MB |
| `baked_night.tex` | 2048², the same at night / `baked_night_scale`: moon, and the pools of light under lamps and windows | 2.4 MB |
| `facing.tex` | 2048², ASTC 6x6 linear: R, G = x and z of the direction the ground faces, `n * 0.5 + 0.5`; B how open to the sky; A how much sun gets there (0 in shadow) | 2.4 MB |
| `mask.tex` | 2048², ASTC 6x6 linear: how much of near material 1, 2, 3 there is (R, G, B); material 0 is the rest. Soft edges, sum at most 1. A: 1 | 2.4 MB |
| `near0.tex` to `near3.tex` | 1024², ASTC 5x5 linear, repeats: **no colour, only what differs from the mean**. R brightness / mean * 0.5; G, B slope to x and z, `* 0.5 + 0.5`; A warmth, 0.5 is none | 0.9 MB each |
| `near.json` | metres that one repeat of each material covers, e.g. `[9, 14, 11, 7]` | |
| `models.bin`, `things.bin`, `lamps.bin`, `atlas.tex` | below | |
| `places.json` | `{"pad": [x, y, z, yaw], "city": [x, y, z], "fine": [x, z, side], ...}`; `fine`: its corner in the north-west, all three multiples of 256 | |

`.tex`: `u32` side, block (5, 6 or 8), levels, 1 if sRGB; then for each level `u32` length and the blocks as astcenc writes them (without its head of 16 bytes), lines from
the north down. All levels to 1 x 1, made from linear light. `astc()` in `effects/assets.py` writes it. Uncompressed pictures aren't needed.
Texel (0, 0) of the large ones begins at x = z = -8192.

## The ground
- One shader for all of it: colour and light always come from `baked`, so there is no edge between near and far. Within 700 m the four materials are laid on top of it, as a
  factor and as slopes, and fade out from 350 m on. So a material must not bring a colour of its own: that belongs into `baked`.
- `fine` takes the place of `baked` square by square: only the outermost 256 m of it read both and go from one to the other. So all of its edge must lie where the two look alike.
- Each material is read twice, at its size and turned by 37 degrees at 4.7 times of it, mixed by a slow noise. This hides the repetition only if the picture has **no
  single thing one remembers** (no lone stone, no dark spot) and no slope of brightness from edge to edge.
- `baked` should have detail down to its own 4 m: paths, fields, shores, changes of plants. That is what one sees from the air; the near materials only show below 150 m.
- Squares of 32 x 32 cells, cell 8 m to 64 m by distance, vertices of 8 bytes: `i16` x, y * 8, z, 1. The engine makes them from `land.raw`. So **heights from -100 to 4000 m**,
  and nothing narrower than 16 m in the heights: walls, quays and roads are models or belong into `baked`.
- Under the sea at least 3 m deep from 40 m off the shore on, or it flickers. Flat (within 0.1 m) for 60 m around `pad` and under each building.

## Things: buildings, plants, rocks
`models.bin`: `u32` count, then for each `u32` corners, triangles, what it is (0 solid, 1 a building, glows at night, 2 its alpha in the atlas counts: near plants, crossed cards), corners * 24 bytes, triangles * 3 `u16`. At most 65,000 corners each.
Corner, the same as for the ship: 3 `f32` place; `u32` direction, 10 bits signed each, x lowest; `u32` tangent in the same way, its highest 2 bits the sign of the third axis;
2 `u16` in the picture, 65535 is 1. Counterclockwise from outside. Buildings fill -0.5 to 0.5 in x and z and 0 to 1 in y; plants and rocks are in metres, y = 0 is the ground.

`things.bin`: `u32` groups; for each `u16` model near, model far (0xFFFF: none), `f32` metres where the far one takes over, `f32` metres where it ends, `u32` first, count; then all things,
16 bytes each: `i16` x * 4, y * 8, z * 4, turn (65536 is once around, counterclockwise from above); `u8` width * 2, height, depth * 2 for buildings, or three times size * 32 for
plants and rocks; `u8` kind; `u8` red, green, blue as a factor * 128; `u8` chance (which windows are lit, how it sways).
Things shrink into the ground over the last 15 % before `ends`, and the painted ground shows them behind it: so `baked` and `fine` need them painted there.
**A group is what is drawn or left out together**: one kind of thing within one square of 256 m. Things in it: best the tallest first.

`atlas.tex`: 2048², ASTC 6x6 sRGB with alpha, for all models. Alpha says how many of a pixel's four samples are covered, 0.5 is the edge: let it go through that over 2 to 3 texels, and scale each level so that the covered share stays the same. It costs dearly (the chip can't sort out hidden pixels early): leaves only, and solid far models.

`lamps.bin`: `u32` count, then 12 bytes each: `i16` x * 4, y * 8, z * 4; `u16` radius in cm; `u8` red, green, blue (sRGB), brightness (128 is as bright as a street lamp). Sorted by squares of 256 m.

## Limits, for one picture (a field of 720 x 288, 50 each second, 4 samples for each pixel)
Measured on a Pi 4 with everything else in the picture; together it has to stay below 15 ms.
| | At most in view | In the whole land |
|---|---|---|
| Triangles of the ground | 100,000 (the engine sees to it) | |
| Buildings | 1,500, 30 to 60 triangles each | 4,000 |
| Plants and rocks | 3,000; near models up to 300 triangles, far ones up to 12, near only up to 120 m | 40,000 |
| Triangles of all things | 60,000 | |
| Groups of things | 400: one is only a first instance and a count, its state is written once for each model | 2,000 |
| Models | | 24 |
| Lamps | 4,000 | 8,000 |
| Memory | | 45 MB for everything here |

What costs is **pixels, and textures read for each**, not triangles: 4 materials from 3 sides with anisotropic filtering took 44 ms, one texture 7 ms. What is thinner than a pixel
(720 x 288!) flickers: rails, masts and twigs need at least 1/300 of their distance, or go before that. Many tiny triangles are dear too, their edges are calculated several times.

Seen from the camera in the first scenes: from west to east at 70 to 420 m, through the valley with its river (its water is the sea, y = 0) to the
city at the head of the bay, and on to the pad on the headland east of it. The sun stands behind, over the sea in the south-west.

## The film's own files
- `film/meridian.scene`: shots and what moves in them, at the music's cues; `film/script.py` says how it is written. `film/meridian.words`: the lettering, set by `film/words.py`.
- `film/air.py`: what the air does with the light, from `light.json`. `film/make.py`: the programs, after every change in `crates/scene/film/shaders`. `film/pack.py`: all of it into one file.
- `film/towns.py`: the lights of the world's night as it is seen from space, a picture of 2048 x 2048 with warm and white light. `film/tones.py`: other tones for meadows, woods and houses of a
  finished land, as a copy.
- The ship is a folder: `ship.json` with its parts (body, doors, legs, engine, a simple one from far away), their `.mesh` files and four `.tex`.
- From the first moment of `night` on, the ground is `dusk`: `baked` turns to `baked_night` and near materials are left out.
