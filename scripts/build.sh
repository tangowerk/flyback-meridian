#!/bin/sh
# Builds target/kernel8.img. Arguments go to cargo (e.g. --features fault-test). LUNEO_BEAM_OUTPUT=hdmi or crt with --features test-keys: a kernel
# for tests from RAM that has this output, whatever the card and the pins say.
set -eu
cd "$(dirname "$0")/.."
target=aarch64-unknown-none
# Applies only to this target; no home directory in the binary.
# Without strict-align a word at any address is read as one, not byte by byte: all our memory allows that once the MMU is on, and nothing happens
# before. Rust means to take the name away one day: then everything is as right as before, only slower.
align=,-strict-align
rustc --target $target -C target-feature=-strict-align --print cfg >/dev/null 2>&1 || align=
# How often each branch is taken when games run (crates/kernel/profile): a C64 takes a fifth less time with it. What has changed since is compiled as
# without. From another compiler nothing fits, as the names of all functions depend on its version. LUNEO_BEAM_PROFILE= builds without.
profile=${LUNEO_BEAM_PROFILE-$PWD/crates/kernel/profile/kernel.profdata}
use=
if [ -n "$profile" ] && [ -f "$profile" ]; then
    made=$(head -n 1 crates/kernel/profile/made-by.txt)
    if [ "$made" = "$(rustc --version)" ]; then
        # With its sum, or cargo wouldn't build other people's crates anew for a new profile.
        use=" -Cprofile-use=$profile --cfg=profile_$(cksum < "$profile" | cut -d' ' -f1)"
    else
        echo "warning: the profile is from $made, so this kernel is slower than it could be: that version, or scripts/profile.sh" >&2
    fi
fi
# With its sum, too: cargo doesn't see that names have changed.
export RUSTC_WRAPPER="$PWD/scripts/rustc-names.sh"
use="$use --cfg=names_$(cksum < scripts/rustc-names.sh | cut -d' ' -f1)"
export CARGO_TARGET_AARCH64_UNKNOWN_NONE_RUSTFLAGS="-C target-cpu=cortex-a72 -C target-feature=-aes,-sha2$align --cfg getrandom_backend=\"custom\" --remap-path-prefix=$HOME=/home/user$use ${LUNEO_BEAM_FLAGS-}"
# Music of your own for the start screen: an XM module, and a line that says what it is. Never in the repository.
song=${LUNEO_BEAM_SONG-$HOME/.config/luneo-beam/song.xm}
song_size=0
unset LUNEO_BEAM_SONG
if [ -n "$song" ] && [ -f "$song" ]; then
    export LUNEO_BEAM_SONG="$song"
    song_size=$(stat -c %s "$song")
    [ ! -f "${song%.xm}.txt" ] || export LUNEO_BEAM_SONG_CREDIT="${LUNEO_BEAM_SONG_CREDIT-$(cat "${song%.xm}.txt")}"
fi
# Whatever scripts/apps.sh has built until now is Beam's own: apps first, then the kernel. One that is built later is by others for this kernel, unless
# a signed update brings it.
mkdir -p target
also=
case " $* " in *test-keys*|*qemu-card*) also=target/apps-test ;; esac
scripts/programs.py target/programs.bin target/apps $also
export LUNEO_BEAM_PROGRAMS="$PWD/target/programs.bin"
# Another crate with the kernel's settings: scripts/profile.sh.
if [ "${1-}" = --crate ]; then
    manifest=$2
    shift 2
    exec cargo build --quiet --release --manifest-path "$manifest" --target $target "$@"
fi
said=target/said.txt
mkdir -p target
if [ -t 2 ]; then export CARGO_TERM_COLOR=${CARGO_TERM_COLOR-always}; fi
cargo build --quiet --release --manifest-path crates/kernel/Cargo.toml --target-dir target --target $target "$@" 2> $said || { cat $said >&2; exit 1; }
if [ "${use#*profile-use}" != "$use" ]; then scripts/profile-fits.py target/$target/release/luneo-beam-kernel $said; else cat $said >&2; fi
objcopy=$(rustc --print sysroot)/lib/rustlib/$(rustc --print host-tuple)/bin/llvm-objcopy
"$objcopy" -O binary target/$target/release/luneo-beam-kernel target/kernel8.img
ls -l target/kernel8.img
# Large statics must start as zeros, or the file grows and loading it over the UART takes a minute.
# What only tests have in it may come on top.
case " $* " in *bench*) most=7000000 ;; *test-keys*) most=5800000 ;; *) most=5500000 ;; esac
[ "$(stat -c %s target/kernel8.img)" -lt $((most + song_size)) ] || { echo "kernel8.img is too large" >&2; exit 1; }
# The counter that all empty `Arc<[T]>` made by `Arc::default()` share: a guest that touches it crashes. `Arc::new([])` has its own.
! "${objcopy%objcopy}nm" target/$target/release/luneo-beam-kernel | grep -q STATIC_INNER_SLICE || { echo "Arc::default() of a slice or str in the kernel or a guest" >&2; exit 1; }
# Until the MMU is on all memory is a device's: a word at an odd place is a fault, and so are the vector registers of memcpy. Core 0 is the only one
# with compiled code there, from main to where the MMU goes on; cores 1 to 3 and the way to another kernel are assembler (boot.s, cores.rs, load.rs).
early=$("${objcopy%objcopy}objdump" -d --no-show-raw-insn --disassemble-symbols=main target/$target/release/luneo-beam-kernel | sed '/msr[[:space:]]*SCTLR_EL1/q')
case "$early" in *SCTLR_EL1*) ;; *) echo "main doesn't switch the MMU on where build.sh looks for it" >&2; exit 1 ;; esac
! echo "$early" | grep -E '\s(ld|st)[a-z0-9.]*\s+\{?[qv][0-9]|<(memcpy|memset|memmove|memcmp|bcmp|beam_mem[a-z]*)>' || { echo "vector registers or memcpy before the MMU is on" >&2; exit 1; }
