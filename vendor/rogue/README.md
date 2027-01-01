# Rogue

Rogue 5.4.4, "Exploring the Dungeons of Doom", by Michael Toy, Ken Arnold and Glenn Wichman (1980 to 1999), as a program for Beam's shell and an example of a
larger one in C ([docs/tools.md](../../docs/tools.md)). `flyback app build vendor/rogue` makes `vendor/rogue/rogue`; it isn't a part of the kernel.

From: <https://github.com/phs/rogue/archive/v5.4.4/rogue-5.4.4.tar.gz>, SHA-512
`21ce904a5f5b0410a02001f79c51e668ec14bc2fb850fed526e75c9b59345c8d6aebb0a6b0c870fc65b5fc7c9e2117efa283a3da83ec0afde801fdba9938743f`

Licence: BSD with three clauses, see [LICENSE.TXT](LICENSE.TXT); `rogue -l` prints it. Of the "portions" that it names `state.c` is here, `mdport.c` and `xcrypt.c`
aren't.

What was changed, each place marked with "Beam" in the source:

- `beam.c` and `beam.h` are new and stand in for `mdport.c` (what differs between systems) and `config.h`: keys, colours, places of files. `xcrypt.c`, the
  scripts and the files for other systems were left out.
- `rogue` alone goes on with the game that was saved; `rogue -n` begins a new one, `rogue -l` prints the licence, `rogue -s` the scores.
- The game is saved with each new level, and `S` asks nothing. The file stays until the game is over. Saved game and scores are in `$HOME`.
- Enter goes down the stairs or looks around, and is enough after `--More--`: so a controller will do.
- Four faults of the original: a list was written behind its end when a game was loaded, whoever stood in a passage then was in no room, `a` (again) could use something that had left the pack, and what
  was picked up with an empty pack stayed on the floor, too.
