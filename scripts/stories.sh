#!/bin/sh
# Fetches Zork I to III into target/stories/games, for the card image and for tests: scripts/stories.sh
# The text adventures of Infocom are still somebody's, but Microsoft, whose they are now, has put these three under the MIT license. The compiled files come
# from the same repositories as the sources. They aren't in this one, and "Zork" is only the title of these files here.
# `scripts/stories.sh tests` fetches test programs that don't say under which license they are, into target/stories/tests.
# Needs curl; for the tests tar and gzip, too.
set -eu
cd "$(dirname "$0")/.."
if [ "${1-}" = tests ]; then
    to=target/stories/tests
    mkdir -p "$to"
    from=https://ifarchive.org/if-archive/infocom/interpreters/tools
    curl -fsSL -o "$to/strictz.z5" "$from/strictz.z5"
    curl -fsSL "$from/etude.tar.Z" | gzip -dc | tar -xf - -C "$to"
    ls "$to"
    exit
fi
to=target/stories/games
sums=$PWD/boot/stories.sha256
mkdir -p "$to"
if (cd "$to" && sha256sum --quiet --status -c "$sums" 2>/dev/null); then exit; fi
fetch() {
    curl -fsSL -o "$to/$3.new" "https://raw.githubusercontent.com/historicalsource/$1/$2/COMPILED/$1.z3"
    mv "$to/$3.new" "$to/$3"
}
fetch zork1 97b7b3d68c075dd9af7da499c3e9690ada3471fd "Zork I.z3"
fetch zork2 3da9661098809788a99cef00f00c865c6c204f96 "Zork II.z3"
fetch zork3 3ec9ed412b5f3cafe65d83c727d07db1fe4a86a8 "Zork III.z3"
(cd "$to" && sha256sum --quiet -c "$sums")
