#!/bin/sh
# The tests of translated code and of the memory functions, which only run on ARM, and those of https, with what ring has for the Pi's processor: built
# for Linux on ARM, run by qemu-aarch64 (package qemu-user). Needs a C compiler (scripts/c-compiler.sh).
# Once before: rustup target add aarch64-unknown-linux-musl. ROUNDS=20000 for a long run, FROM=n ROUNDS=1 for one random program.
set -e
cd "$(dirname "$0")/.."
target=aarch64-unknown-linux-musl
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUNNER="qemu-aarch64 -cpu cortex-a72"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C target-cpu=cortex-a72"
. scripts/c-compiler.sh
# Without the instructions that the Pi 4 lacks.
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C target-cpu=cortex-a72 -C target-feature=-aes,-sha2" \
    cargo test --target "$target" -p luneo-beam-tls --features as-on-the-pi "$@"
exec cargo test --target "$target" -p luneo-beam-jit -p luneo-beam-pc486 -p luneo-beam-m68040 -p luneo-beam-emu-check -p luneo-beam-memory --test asm --test native --test own --test pc --test mac --test all "$@"
