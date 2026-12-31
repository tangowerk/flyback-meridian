# The free Vectrex games on the card image

The games and demos in `boot/card/games/vectrex/Homebrew` are others' work, unchanged. `CREDITS.txt` there is what people read, with the texts of the licences in `Licences`; this is
where each file is from and where its licence was read, on 2026-12-31. `scripts/licenses.py` stops if a file has no line here with its sum, or none there.

They are in this repository because all of them are smaller together than a picture, and an image can be built without asking six servers. `scripts/programs-c.sh` puts them into `programs.zip`, too.
None of them has the ROM of the console in it, and Beam doesn't bring that.

| File | From | Its licence, in its own words |
|---|---|---|
| `E-SRG.bin`<br>`d6b47a583ce6f13fe21aec33389005a6a5b5ae95f18015fdb546fee02e57b1aa` | release [v1.1.1](https://github.com/emmulator/vectrex-e-srg/releases/tag/v1.1.1), `e-srg-1.1.1v.bin`; commit a890ca6b | `README.md`: "you can redistribute it and/or modify it under the terms of the GNU General Public License […] either version 3 of the License, or (at your option) any later version"; `LICENSE` is the GPL 3 |
| `Malleus.bin`<br>`4e4be45a8202acbc16de87532cc377bd1482176f987eda31543d34e6b155187a` | [MountainGoatEntertainment/Vectrex](https://github.com/MountainGoatEntertainment/Vectrex), commit ce44fb80, `Malleus/malleus.bin` | `LICENSE`: "Apache License / Version 2.0, January 2004", for the whole repository; there is no NOTICE |
| `Marine Fox.bin`<br>`31514a97232eb8428b0626217a94eef928379299d027e4fdfb4651f859ed5fc5` | the same, `MarineFox/marinefox-1.3.bin` | the same |
| `Quartz's Quest.bin`<br>`d46bc671199564f800e82c2107db97932fef9459c3e8c0a2f202fc3f42db9f7f` | [itch.io](https://denebola-interactive.itch.io/quartzs-quest), `Quartz's_Quest_Free_1.2.bin` of 2020-01-30 | its page there: "Asset license: Creative Commons Attribution v4.0 International"; its second screen: "CHARACTERS AND WORLD CC SA BY 2018 DENEBOLA INTERACTIVE". Both are named and kept to |
| `VecNIST.bin`<br>`877539d669acadd94dc041a92be00f3052338ed7ed24c7afd86a45f90d97c590` | [magneato/vecinst](https://github.com/magneato/vecinst), commit 1f84a595, `rom/vecnist.bin` | `LICENSE`: "BSD 3-Clause License / Copyright (c) 2026, Robert Sitton". An earlier repository of the same author, `magneato/vecnist`, has the same file under the Clear BSD License; the later one counts |
| `Vector Vaders.vec`<br>`c899686a60f3f4fc4abb885ecfe4747dc54c4bb50c4316353fa536a3e0ef0781` | [archive.org](https://archive.org/details/vectrex-vectorvaders), `VectorVadersbyJohnDondzila-1996.vec` | its title, also as text in the file: "BY JOHN DONDZILA / RELEASED TO THE PUBLIC DOMAIN" |
| `Vectrex Frogger.bin`<br>`e1347772d9de8d669183e382bf6c79ee390914978d703dfee617a3beaca7fab9` | [malbanGit/VectrexFrogger](https://github.com/malbanGit/VectrexFrogger), commit 4fca5e01, `FROGGER.BIN` | `README.md` and `FROGGER.TXT`: "No copyright. The game is public domain, source is available and may be freely distributed, altered, sold", "You are hereby explicitly allowed to include vectrex frogger in any publishing you may think of". Its longer tune is Yankee Doodle |
| `Demos/AniFace.bin`<br>`4f0c5388e9ada52697c885868ddd2b6f325b11771852d0ed19b95d2264d7df72` | [enlight.ru](https://enlight.ru/roi/); source: [aniface](https://github.com/petersobolev/aniface), commit 30619a80 | `LICENSE` of its repository: "MIT License / Copyright (c) 2024 Peter Sobolev"; `README.md`: "License: MIT". The repository has the source, not the file; all lines of data in the source are in the file |
| `Demos/Christmas Tree.bin`<br>`543deda91f6326aa2f9ed8cd2575c2fea010893be15a9c8ccda881277b3974e8` | the same; source: [ctgtp](https://github.com/petersobolev/ctgtp), commit 34327439 | `LICENSE` of its repository: "MIT License / Copyright (c) 2023 Peter Sobolev"; `README.md`: "License: MIT". The repository has the source, not the file; all lines of data in the source are in the file |
| `Demos/Electric Force.bin`<br>`c4afb98ec7bc50ce92ddd90e3891a362dff3bd6f29faf6a836952a9fc7241e06` | the same; source: [electric-force](https://github.com/petersobolev/electric-force), commit 3c0f574d | `LICENSE` of its repository: "MIT License / Copyright (c) 2016 Peter Sobolev"; `README.md`: "License: MIT". The repository has the source, not the file; all lines of data in the source are in the file |
| `Demos/Face.bin`<br>`5e1f2d38b48830c51f048439c77de3b00db40e7612dada647915be04ddca4546` | the same; source: [face](https://github.com/petersobolev/face), commit 09b35ede | `LICENSE` of its repository: "MIT License / Copyright (c) 2024 Peter Sobolev"; `README.md`: "License: MIT". The repository has the source, not the file; all lines of data in the source are in the file |
| `Demos/Rainy.bin`<br>`664a470114efcfb165cd3f51430684cc495cbb98c2d4d51946c968f2bd338c57` | the same; source: [rainy](https://github.com/petersobolev/rainy), commit 696ca44c | `LICENSE` of its repository: "MIT License / Copyright (c) 2016 Peter Sobolev"; `README.md`: "License: MIT". The repository has the source, not the file; all lines of data in the source are in the file |
| `Demos/Springs.bin`<br>`fe1bca1a8d31c1436d29b2316d9286ead461a518f757af7e77634e14c6a2506a` | the same; source: [springs](https://github.com/petersobolev/springs), commit a3b93638 | `LICENSE` of its repository: "MIT License / Copyright (c) 2017 Peter Sobolev"; `README.md`: "License: MIT". The repository has the source, not the file; all lines of data in the source are in the file |

`e-srg-source.tar.gz` is the source of E-SRG 1.1.1 as its tag v1.1.1 has it, without the two photographs in `docs/images`: the GPL wants it beside the game, so `scripts/ci.sh` puts it into each release.
The release of E-SRG has two files: the one for emulators expects a beam that stops at once, which no console's does, nor Beam's: the dome falls apart. Here is the one for a real Vectrex.

Looked through for work of others:

- E-SRG is linked with the start code of Peer Johannsen's PeerC ("can freely be used by everyone for writing Vectrex games", credit asked for) and a division of GCC's library, which has its exception.
- Several games have short pieces of the ROM's drawing routines copied into them, as was usual, to save the time of a call: 53 bytes in a row at most (Quartz's Quest).
- Tunes: from the ROM (which isn't here), their own, or older than any copyright.

## Left out

- **Computer Space** 1.1 (djmips, GPL-2.0-or-later by its README): its source says that the wait for a picture and the zeroing of the beam are "Alex Herbert's FRWAIT (from Protector)", and 55 bytes in a row are those of Protector.
  Protector is "freeware, but copyrighted", to be passed on only as its own unchanged .zip. Whether the author of this port was allowed to use them isn't said anywhere.
