#!/bin/sh
# Makes the package of the showcase, "Meridian comes home": scripts/showcase.sh DATA NOTICE [OUT.zip]
# DATA: what tools/scene/film/app.py has made of the film. NOTICE: the licence of the Fluid SoundFont, whose choir is in its music. Neither is in this
# repository, so this isn't for CI: the package is made here, and scripts/publish.sh checks it and puts it beside a release. The app only runs with a Beam of the same contract
# (crates/app), so a new one is needed whenever that changes.
set -eu
data=$(realpath "$1") notice=$(realpath "$2") out=$(realpath -m "${3:-target/showcase.zip}")
cd "$(dirname "$0")/.."
grep -q "Frank Wen" "$notice" || { echo "$2 isn't the notice of the Fluid SoundFont" >&2; exit 1; }
dir=target/showcase
rm -rf "$dir"
mkdir -p "$dir/data" "$dir/showcase"
ln -s "$data" "$dir/data/meridian.bin"
LUNEO_BEAM_DATA=$dir/data scripts/apps.sh meridian
cp target/apps/meridian.app "$dir/showcase/"
cp LICENSE "$dir/showcase/LICENSE.txt"
cat > "$dir/showcase/README.txt" <<'TEXT'
Meridian comes home
A film of three minutes, drawn by the graphics chip of a Raspberry Pi 4 while you see it. For Beam, https://github.com/tangowerk/luneo-beam

It needs a Pi 4 with 2 GB or more, and 40 MB of room.

1. Copy meridian.app to the folder "apps": on the SD card, or on the USB disk that is Beam's home.
   Over the network: scp meridian.app ADDRESS:/apps/
2. Start it: Apps in the menu, or "run meridian". Any key ends it.

If Beam says that it is made for another version, take the showcase.zip of the release that you have.

With thanks to the makers of Frontier: Elite II, 1993. Nothing in here is from that game.

Film and program: Copyright (C) 2026 tangowerk, GPL-3.0-only, see LICENSE.txt. Source: the address above.
By others: the choir in the music is from the Fluid (R3) General MIDI SoundFont, see NOTICE-Fluid.txt. The other instruments are from VSCO 2 Community
Edition and VCSL, Versilian Studios, the surfaces near by from ambientCG; both CC0-1.0.
TEXT
cp "$notice" "$dir/showcase/NOTICE-Fluid.txt"
rm -f "$out"
# The data is packed already.
python3 - "$dir/showcase" "$out" <<'PY'
import pathlib
import sys
import zipfile
folder, out = map(pathlib.Path, sys.argv[1:])
with zipfile.ZipFile(out, "w") as zip:
    for file in sorted(folder.iterdir()):
        zip.writestr(zipfile.ZipInfo(f"{folder.name}/{file.name}", (2026, 1, 1, 0, 0, 0)), file.read_bytes(), zipfile.ZIP_STORED if file.suffix == ".app" else zipfile.ZIP_DEFLATED)
PY
rm -rf "$dir"
ls -l "$out"
