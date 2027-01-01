#!/bin/sh
# Fetches the data of the film "Meridian comes home" (37 MB) into target/film, where scripts/sdcard.sh looks for it: scripts/film-data.sh [DIR]
# DIR: a folder that has it already. Without: from the release with this tag, which has only this data. Checked against tools/scene/film/data.sha256.
set -eu
tag=film-data-1
from=${1:+$(realpath "$1")}
cd "$(dirname "$0")/.."
sums=$PWD/tools/scene/film/data.sha256
mkdir -p target/film
cd target/film
if sha256sum --quiet --status -c "$sums" 2>/dev/null; then exit; fi
while read -r _ file; do
    if [ -n "$from" ]; then
        cp "$from/$file" "$file"
    else
        curl -fsSL --retry 3 -o "$file" "https://github.com/tangowerk/flyback-meridian/releases/download/$tag/$file"
    fi
done < "$sums"
sha256sum --quiet -c "$sums"
