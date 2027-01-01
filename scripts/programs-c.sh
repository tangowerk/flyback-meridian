#!/bin/sh
# Builds the programs in C that are on the card image: Rogue (vendor/rogue) and the C compiler TinyCC (scripts/tcc). They go into target/programs/home, as
# they are on the card. With them and the free games for the Vectrex target/programs.zip is made beside a release, for cards that are there already: an update only
# brings the kernel and the apps. The games have a folder of their own, so that nobody's files are replaced.
set -eu
cd "$(dirname "$0")/.."
FLYBACK_CC=${FLYBACK_CC:-${BEAM_CC:-$(scripts/zig.sh)}}
export FLYBACK_CC
cargo build --quiet --release --locked --package luneo-beam-tool
scripts/tcc/build.sh > /dev/null
rm -rf target/programs target/programs.zip
mkdir -p target/programs/home/tools/rogue
cp -r target/tcc/card/home target/programs/
target/release/flyback app build vendor/rogue --out target/programs/home/bin/rogue > /dev/null
cp vendor/rogue/LICENSE.TXT target/programs/home/tools/rogue/licence.txt
mkdir -p target/programs/games/vectrex
cp -r boot/card/games/vectrex/Homebrew target/programs/games/vectrex/
for program in rogue tcc; do target/release/flyback app check "target/programs/home/bin/$program" > /dev/null; done
# Who has built it is nobody's business.
if grep -rlF "$HOME/" target/programs; then echo "a path of this PC is in there" >&2; exit 1; fi
python3 - <<END
import pathlib, zipfile
root = pathlib.Path("target/programs")
with zipfile.ZipFile("target/programs.zip", "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for path in sorted(p for p in root.rglob("*") if p.is_file()):
        z.writestr(zipfile.ZipInfo(str(path.relative_to(root))), path.read_bytes(), zipfile.ZIP_DEFLATED, 9)
END
du -sh target/programs | cut -f1
