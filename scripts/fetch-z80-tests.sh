#!/usr/bin/env bash
# Fetches public test vectors for the Z80, 1000 cases for each instruction, about 1 GB (MIT licence, not part of this repository because of their size):
#   scripts/fetch-z80-tests.sh FOLDER
# then
#   cargo run --release -p luneo-beam-z80 --example vectors FOLDER/v1/*.json
set -euo pipefail
[ $# -eq 1 ] || { sed -n '2,3p' "$0"; exit 2; }
git clone --depth 1 https://github.com/SingleStepTests/z80 "$1"
