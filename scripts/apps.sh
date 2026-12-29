#!/bin/sh
# Builds the apps that are files of their own (crates/apps), each as target/apps/NAME.app: program, name, picture, version, licence.
set -eu
cd "$(dirname "$0")/.."
target=aarch64-unknown-none
# As in build.sh.
export CARGO_TARGET_AARCH64_UNKNOWN_NONE_RUSTFLAGS="-C target-cpu=cortex-a72 -C target-feature=-aes,-sha2 --remap-path-prefix=$HOME=/home/user"
cargo build --quiet --release --locked --manifest-path crates/apps/Cargo.toml --target-dir target --target $target
mkdir -p target/apps
# Folder of the system, version: raise it with every change that people get to see.
while read -r name version; do
    cargo run --quiet --release -p luneo-beam-emu-check --example app -- "$name" "$version" "target/$target/release/$name" "target/apps/$name.app"
done <<LIST
ringlet 1.0
LIST
