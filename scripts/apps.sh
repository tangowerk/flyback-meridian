#!/bin/sh
# Builds the apps that are files of their own (crates/apps), each as target/apps/NAME.app: program, name, picture, version, licence.
# With "probe": the one for tests, and nothing else.
set -eu
cd "$(dirname "$0")/.."
target=aarch64-unknown-none
# As in build.sh, where it says why.
align=,-strict-align
rustc --target $target -C target-feature=-strict-align --print cfg >/dev/null 2>&1 || align=
export CARGO_TARGET_AARCH64_UNKNOWN_NONE_RUSTFLAGS="-C target-cpu=cortex-a72 -C target-feature=-aes,-sha2$align --remap-path-prefix=$HOME=/home/user"
mkdir -p target/apps
# Of two files of an app Beam takes the one with the higher number: the time, as beam-update has it for a kernel.
build=$(date +%s)
app() {
    name=$1 version=$2
    shift 2
    cargo build --quiet --release --locked --manifest-path crates/apps/Cargo.toml --target-dir target --target $target --bin "$name" "$@"
    cargo run --quiet --release -p luneo-beam-emu-check --example app -- "$name" "$version" "$build" "target/$target/release/$name" "target/apps/$name.app" ${needs-}
}
# With "probe chip" it may use the graphics chip.
if [ "${1-}" = probe ]; then
    needs=${2-}
    app probe 1 --features probe
    exit
fi
# Folder of the system, version: raise it with every change that people get to see.
if [ "${1-}" = meridian ]; then
    app meridian 1.0
    exit
fi
app ringlet 1.0
app player 1.0
app viewer 1.0
app neogeo 1.0
app pc 1.0
