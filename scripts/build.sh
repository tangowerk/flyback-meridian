#!/bin/sh
# Builds target/kernel8.img. Arguments go to cargo (e.g. --features fault-test).
set -eu
cd "$(dirname "$0")/.."
target=aarch64-unknown-none
# Applies only to this target; no home directory in the binary.
# Without strict-align a word at any address is read as one, not byte by byte: all our memory allows that once the MMU is on, and nothing happens
# before. Rust means to take the name away one day: then everything is as right as before, only slower.
align=,-strict-align
rustc --target $target -C target-feature=-strict-align --print cfg >/dev/null 2>&1 || align=
export CARGO_TARGET_AARCH64_UNKNOWN_NONE_RUSTFLAGS="-C target-cpu=cortex-a72 -C target-feature=-aes,-sha2$align --cfg getrandom_backend=\"custom\" --remap-path-prefix=$HOME=/home/user"
# Music of your own for the start screen: an XM module, and a line that says what it is. Never in the repository.
song=${LUNEO_BEAM_SONG-$HOME/.config/luneo-beam/song.xm}
song_size=0
unset LUNEO_BEAM_SONG
if [ -n "$song" ] && [ -f "$song" ]; then
    export LUNEO_BEAM_SONG="$song"
    song_size=$(stat -c %s "$song")
    [ ! -f "${song%.xm}.txt" ] || export LUNEO_BEAM_SONG_CREDIT="${LUNEO_BEAM_SONG_CREDIT-$(cat "${song%.xm}.txt")}"
fi
cargo build --quiet --release --manifest-path crates/kernel/Cargo.toml --target-dir target --target $target "$@"
objcopy=$(rustc --print sysroot)/lib/rustlib/$(rustc --print host-tuple)/bin/llvm-objcopy
"$objcopy" -O binary target/$target/release/luneo-beam-kernel target/kernel8.img
ls -l target/kernel8.img
# Large statics must start as zeros, or the file grows and loading it over the UART takes a minute.
# What only tests have in it may come on top.
case " $* " in *test-keys*) most=5700000 ;; *) most=5400000 ;; esac
[ "$(stat -c %s target/kernel8.img)" -lt $((most + song_size)) ] || { echo "kernel8.img is too large" >&2; exit 1; }
# The counter that all empty `Arc<[T]>` made by `Arc::default()` share: a guest that touches it crashes. `Arc::new([])` has its own.
! "${objcopy%objcopy}nm" target/$target/release/luneo-beam-kernel | grep -q STATIC_INNER_SLICE || { echo "Arc::default() of a slice or str in the kernel or a guest" >&2; exit 1; }
