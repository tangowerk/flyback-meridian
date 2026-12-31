#!/bin/sh
# Looks for input that does harm (crates/damage): damage.sh list, damage.sh TARGET SECONDS [FOLDER] [SEED], damage.sh case TARGET FILE...,
# damage.sh small TARGET FILE. The compiler counts which branches are taken, so that each case that goes a new way is kept and changed further.
# Nothing but the stable compiler is needed for that. All targets on several processors: damage-all.py.
set -eu
cd "$(dirname "$0")/.."
host=$(rustc --print host-tuple)
# Only for the target: neither the programs that build something nor the standard library are counted.
flags="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=3 -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table"
flags="$flags -Cllvm-args=-sanitizer-coverage-trace-compares -Ccodegen-units=1"
env "CARGO_TARGET_$(echo "$host" | tr a-z- A-Z_)_RUSTFLAGS=$flags" cargo build --quiet --profile damage --target "$host" -p luneo-beam-damage
[ "${1-}" = build ] || exec "target/$host/damage/luneo-beam-damage" "$@"
