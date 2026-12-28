#!/bin/sh
# Fetches the test vectors for the 68000 to target/m68000-tests: 127 files, 138 MB, MIT licence, made with MAME's core. The test
# `vectors` of crates/a500 uses them if they are there.
set -eu
cd "$(dirname "$0")/.."
version=64b253116a3de04aaac4346c43680960dc9b67e5
to=target/m68000-tests
mkdir -p "$to"
[ "$(cat "$to/version" 2>/dev/null)" != "$version" ] || exit 0
curl -sSfL "https://codeload.github.com/SingleStepTests/m68000/tar.gz/$version" | tar -xz -C "$to" --strip-components=2 --wildcards '*/v1/*.json.bin'
echo "$version" > "$to/version"
