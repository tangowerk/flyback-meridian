#!/bin/sh
# Builds the kernel and sends it, signed with the key of scripts/update-key.sh, to a running receiver: scripts/ota.sh run|install ADDRESS [more arguments]
# With an install the apps go along that aren't in the kernel, and those that the receiver has as files.
set -eu
cd "$(dirname "$0")/.."
key=$(scripts/update-key.sh)
# First the apps: the kernel knows them by their sums.
[ "$1" != install ] || scripts/apps.sh > /dev/null
scripts/build.sh > /dev/null
cargo build --quiet --release --package luneo-beam-tool --target-dir target
action=$1
shift
exec target/release/flyback update "$action" --key "$key" "$@"
