#!/bin/sh
# Makes crates/kernel/profile and crates/apps/profile anew: how often each branch is taken, for the compiler of the kernel and of the apps that compute much.
# crates/emu-check/train is built as the kernel is, and runs as a program for Linux on ARM (qemu-aarch64, package qemu-user), once for what is in the kernel
# and once for what is in the apps. When, why and from what: crates/kernel/profile/README.md. Needs once:
# rustup target add aarch64-unknown-linux-musl; rustup component add llvm-tools
# --check makes nothing: it builds the same program without the profile and with it, and compares what all systems compute. Words behind it go to `train`.
set -eu
cd "$(dirname "$0")/.."
# Systems that are apps with a profile (`busy` in scripts/apps.sh), as `train` names them: only these, and all without them.
apps="PC/ NEOGEO/ NES/ C64/"
others="-PC/ -NEOGEO/ -NES/ -C64/"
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
    for of in "" kernel apps; do
        LUNEO_BEAM_PROFILE=${of:+$PWD/crates/$of/profile/$of.profdata} scripts/build.sh --crate crates/emu-check/train/Cargo.toml --target-dir "$build" --config "$raw/settings.toml" \
            2> "$raw/says.txt" || { cat "$raw/says.txt" >&2; exit 1; }
        program check
        case $of in kernel) words=$others ;; apps) words=$apps ;; *) words= ;; esac
        qemu-aarch64 -cpu cortex-a72 "$build/check" $words "$@" > "$raw/sums$of.txt"
        [ -z "$of" ] || cat "$raw/sums$of.txt" >> "$raw/with.txt"
    done
    sort "$raw/sums.txt" > "$raw/without.txt"
    sort "$raw/with.txt" | diff "$raw/without.txt" - || { echo "with the profile it computes something else" >&2; exit 1; }
    echo "the same with the profile: $(wc -l < "$raw/sums.txt") programs"
    exit
fi
# RUSTC_BOOTSTRAP only for no-profiler-runtime: there is none for this target, that of Linux is linked to it.
export RUSTC_BOOTSTRAP=1
LUNEO_BEAM_PROFILE= LUNEO_BEAM_FLAGS="-C profile-generate=$raw -Z no-profiler-runtime" scripts/build.sh --crate crates/emu-check/train/Cargo.toml --target-dir "$build" --config "$raw/settings.toml"
unset RUSTC_BOOTSTRAP
program train "-u __llvm_profile_runtime"
version=$(rustc --version)
for of in kernel apps; do
    if [ $of = kernel ]; then words=$others; else words=$apps; fi
    LLVM_PROFILE_FILE="$raw/$of.profraw" qemu-aarch64 -cpu cortex-a72 "$build/train" $words "$@"
    # As text, to take out what is only here: the program's own functions, which have the names of others in the kernel; and those of crates that never get a
    # profile. What never ran, as most of the other one's, isn't in it anyway.
    "$bin/llvm-profdata" merge --sparse --text -o "$raw/all.txt" "$raw/$of.profraw"
    python3 - "$raw/all.txt" > "$raw/$of.txt" <<'PY'
import re, sys
get = re.search(r"^ *(badline-core \|[^)]*)\)", open("scripts/rustc-names.sh").read(), re.M)[1].replace("-", "_").split(" | ")
theirs = re.compile("|".join(f"_{len(name)}{name}" for name in get))
# Two lines about the file come first.
head, functions = re.match(r"((?:[#:][^\n]*\n)*)(.*)", open(sys.argv[1]).read(), re.S).groups()
print(head, end="")
for f in functions.split("\n\n"):
    name = f.lstrip().split("\n")[0].split(";")[-1]
    if theirs.search(name) and "7___rustc" not in name and "16luneo_beam_train" not in name:
        print(f, end="\n\n")
PY
    mkdir -p "crates/$of/profile"
    "$bin/llvm-profdata" merge --sparse -o "crates/$of/profile/$of.profdata" "$raw/$of.txt"
    printf '%s\n0\n' "$version" > "crates/$of/profile/made-by.txt"
done
LUNEO_BEAM_SONG= LUNEO_BEAM_PROFILE_NOTE=note scripts/build.sh
LUNEO_BEAM_PROFILE_NOTE=note scripts/apps.sh c64 neogeo nes pc
ls -l crates/kernel/profile/kernel.profdata crates/apps/profile/apps.profdata
