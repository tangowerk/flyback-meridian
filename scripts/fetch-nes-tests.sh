#!/usr/bin/env bash
# Fetches the public test programs for the NES, which are not part of this repository because nobody says under which licence they are:
#   scripts/fetch-nes-tests.sh FOLDER
# then for example
#   cargo run --release -p luneo-beam-nes --example verdict FOLDER/cpu_interrupts_v2/rom_singles/*.nes
#   cargo run --release -p luneo-beam-nes --example verdict log=FOLDER/other/nestest.log FOLDER/other/nestest.nes
set -euo pipefail
[ $# -eq 1 ] || { sed -n '2,3p' "$0"; exit 2; }
git clone --depth 1 https://github.com/christopherpow/nes-test-roms "$1"
