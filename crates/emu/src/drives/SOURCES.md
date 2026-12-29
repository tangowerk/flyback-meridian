# Sources of recorded.bin

| What | From | Author | License |
|---|---|---|---|
| 1541 | [VICE](https://vice-emu.sourceforge.io), `src/drive/drive-sound.c` | Kajtar Zsolt | GPL-2.0-or-later |
| Amiga | [WinUAE](https://www.winuae.net), `drive_click.wav`, `drive_snatch.wav`, `drive_startup.wav`, `drive_spin.wav`; the same files are in [Amiberry](https://github.com/BlitterStudio/amiberry) (GPL-3.0) | James Bagg, Toni Wilen | GPL, no version named |

Packed into 8 bits by `tools/drives/make.py`: the 1541 cut, filtered and brought to 22,050 Hz, the Amiga in blocks with a scale of their own at 44,100 Hz.
