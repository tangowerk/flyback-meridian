# Bad Apple!! on the tube

**This is a fan work based on Touhou Project. It is not official, and nobody who holds rights to Touhou Project has made, checked or approved it.**

A demo for Beam: a shadow play of three and a half minutes in black and white, drawn and played by the computer while you watch. There is no video and no
recording in it. Every picture, 50 or 60 a second, is computed from joints, cloth and curves, and every tone comes from a small synthesiser.

```
beam-app build fan/badapple        # makes fan/badapple/badapple.app
```

Copy the file into `/apps` on the card, then type `badapple` or choose it in the menu Apps.

| Key | |
|---|---|
| Space, Enter, button | pause, and on |
| Left, Right | the scene before, the next one |
| Escape | ends it |

At its end it begins again. If you look at something else in between it goes on where it was, for ten minutes; after a restart it begins at the beginning. The option `pictures` is 50 (576i50) or 60 (480i60).

## Whose it is

- **The theme** is "Bad Apple!!" from the game *Lotus Land Story* (1998), composed by **ZUN, Team Shanghai Alice**. Only his melody is
  used. The arrangement is our own, written note by note in [src/score.rs](src/score.rs): chords, bass, drums, fills and form. No recording and no arrangement of anybody else is
  used, and no MIDI file, module, samples or words of any song.
- **The figures** are after characters of *Touhou Project* by **ZUN, Team Shanghai Alice**. Their shapes and dances here are drawn and made up for this demo.
- **What made it famous**, and what gave us the idea of a play of shadows: the arrangement by **Alstroemeria Records** (Masayoshi Minoshima, sung by nomico) and
  the shadow film by **Anira**. Nothing is taken from either: no sound, no words, no picture, no outline, no order of scenes. Thank you.

## Licences

- The **program** (engine in `crates/shadow`, the code in this folder): GPL-3.0-only, like the rest of the repository, see [LICENSE](LICENSE).
- The **theme and the characters** aren't ours, so we can't give them to you under the GPL. For them the
  [guidelines for fan works of Touhou Project](https://touhou-project.news/guideline/) apply ([in English](https://touhou-project.news/guidelines_en/)). Whoever passes this on or changes
  it has to keep to them; among other things the note at the top stays, and works may only be handed out where the guidelines allow it.

That is why all of it lives in this folder and in one app file. Nothing else needs it: Beam is built, tested and released without it, and
deleting the folder leaves nothing behind.
