#!/bin/sh
# Makes crates/kernel/profile anew: how often each branch is taken, for the kernel's compiler. crates/emu-check/train is built as the kernel is, and runs as a
# program for Linux on ARM (qemu-aarch64, package qemu-user). When, why and from what: crates/kernel/profile/README.md. Needs once:
# rustup target add aarch64-unknown-linux-musl; rustup component add llvm-tools
# --check makes nothing: it builds the same program without the profile and with it, and compares what all systems compute. Words behind it go to `train`.
set -eu
cd "$(dirname "$0")/.."
out=$PWD/crates/kernel/profile/kernel.profdata
raw=$PWD/target/profile
build=target/profile-build
bin=$(rustc --print sysroot)/lib/rustlib/$(rustc --print host-tuple)/bin
rm -rf "$raw" "$build"
mkdir -p "$raw"
# The kernel's own optimisation levels: the compiler counts after the first inlining, which depends on them.
python3 - > "$raw/settings.toml" <<'PY'
import tomllib
release = tomllib.load(open("crates/kernel/Cargo.toml", "rb"))["profile"]["release"]
value = lambda v: f'"{v}"' if isinstance(v, str) else str(v).lower()
# Nothing is optimised beyond its crate here: what counts happens before.
release["lto"] = "off"
print("[profile.release]", *(f"{k} = {value(v)}" for k, v in release.items() if k != "package"), sep="\n")
for name, of in release["package"].items():
    print(f"[profile.release.package.{name}]", *(f"{k} = {value(v)}" for k, v in of.items()), sep="\n")
PY
# program NAME: links what was built into a program for Linux. $2: more for the linker.
program() {
    musl=$(rustc --print sysroot)/lib/rustlib/aarch64-unknown-linux-musl/lib
    "$bin/rust-lld" -flavor gnu -static -z noexecstack ${2-} -o "$build/$1" "$musl"/self-contained/crt1.o "$musl"/self-contained/crti.o \
        "$build/aarch64-unknown-none/release/libluneo_beam_train.a" "$musl"/libprofiler_builtins-*.rlib "$musl"/self-contained/libc.a "$musl"/self-contained/crtn.o
}
if [ "${1-}" = --check ]; then
    # The same work by programs that are built as a kernel is, without the profile and with it: undefined behaviour would show only there.
    shift
    sed -i "s/^lto = .*/lto = \"$(sed -n 's/^lto = "\(.*\)"/\1/p' crates/kernel/Cargo.toml)\"/" "$raw/settings.toml"
    for with in "" "$out"; do
        LUNEO_BEAM_PROFILE=$with scripts/build.sh --crate crates/emu-check/train/Cargo.toml --target-dir "$build" --config "$raw/settings.toml" \
            2> "$raw/says.txt" || { cat "$raw/says.txt" >&2; exit 1; }
        program check
        qemu-aarch64 -cpu cortex-a72 "$build/check" "$@" > "$raw/sums${with:+-with}.txt"
    done
    diff "$raw/sums.txt" "$raw/sums-with.txt" || { echo "with the profile it computes something else" >&2; exit 1; }
    echo "the same with the profile: $(wc -l < "$raw/sums.txt") programs"
    exit
fi
# RUSTC_BOOTSTRAP only for no-profiler-runtime: there is none for this target, that of Linux is linked to it.
export RUSTC_BOOTSTRAP=1
LUNEO_BEAM_PROFILE= LUNEO_BEAM_FLAGS="-C profile-generate=$raw -Z no-profiler-runtime" scripts/build.sh --crate crates/emu-check/train/Cargo.toml --target-dir "$build" --config "$raw/settings.toml"
unset RUSTC_BOOTSTRAP
program train "-u __llvm_profile_runtime"
qemu-aarch64 -cpu cortex-a72 "$build/train" "$@"
# As text, to take out what is only here: the program's own functions, which have the names of others in the kernel.
"$bin/llvm-profdata" merge --sparse --text -o "$raw/all.txt" "$raw"/*.profraw
python3 - "$raw/all.txt" > "$raw/kernel.txt" <<'PY'
import re, sys
head, *functions = open(sys.argv[1]).read().split("\n\n")
print(*[f for f in [head, *functions] if not re.search(r"^(\S+;)?(main|\S*(7___rustc|16luneo_beam_train)\S*)$", f, re.M)], sep="\n\n")
PY
"$bin/llvm-profdata" merge --sparse -o "$out" "$raw/kernel.txt"
rustc --version > crates/kernel/profile/made-by.txt
echo "0" >> crates/kernel/profile/made-by.txt
LUNEO_BEAM_SONG= scripts/build.sh
scripts/profile-fits.py target/aarch64-unknown-none/release/luneo-beam-kernel target/said.txt note
ls -l "$out"
