#!/bin/sh
# Makes crates/kernel/profile and crates/apps/profile anew: how often each branch is taken, for the compiler of the kernel and of each app that computes much.
# crates/emu-check/train is built as the kernel is, and runs as a program for Linux on ARM (qemu-aarch64, package qemu-user), once for what the kernel does
# with a guest and once for each of the apps. When, why and from what: crates/kernel/profile/README.md. Needs once:
# rustup target add aarch64-unknown-linux-musl; rustup component add llvm-tools
# --check makes nothing: it builds the same program without the profile and with it, and compares what all systems compute. Words behind it go to `train`.
set -eu
cd "$(dirname "$0")/.."
# The apps with a profile (`busy` in scripts/apps.sh). `words NAME`: what `train` is to run for one, or for the kernel: all the others, and the player, for
# the start screen has its music from the same code.
apps="amiga c64 neogeo nes pc player snes"
words() {
    case $1 in amiga) echo Amiga/ ;; c64) echo C64/ ;; neogeo) echo NEOGEO/ ;; nes) echo NES/ ;; pc) echo PC/ ;; player) echo PLAYER/ ;; snes) echo SNES/ ;; kernel) for app in $apps; do [ "$app" = player ] || echo "-$(words "$app")"; done ;; esac
}
folder() {
    if [ "$1" = kernel ]; then echo crates/kernel/profile; else echo "crates/apps/profile/$1"; fi
}
raw=$PWD/target/profile
build=target/profile-build
bin=$(rustc --print sysroot)/lib/rustlib/$(rustc --print host-tuple)/bin
rm -rf "$raw" "$build"
mkdir -p "$raw"
# The optimisation levels of the kernel and of the apps with a profile: the compiler counts after the first inlining, which depends on them.
for of in kernel apps; do
    python3 - $of > "$raw/$of.toml" <<'PY'
import sys, tomllib
of = sys.argv[1]
release = tomllib.load(open(f"crates/{of}/Cargo.toml", "rb"))["profile"]["release"]
if of == "apps":
    # As scripts/apps.sh has it for them.
    release["package"]["flyback-emu"] = {"opt-level": 3}
value = lambda v: f'"{v}"' if isinstance(v, str) else str(v).lower()
# Nothing is optimised beyond its crate here: what counts happens before.
release["lto"] = "off"
print("[profile.release]", *(f"{k} = {value(v)}" for k, v in release.items() if k != "package"), sep="\n")
for name, of in release["package"].items():
    print(f"[profile.release.package.{name}]", *(f"{k} = {value(v)}" for k, v in of.items()), sep="\n")
PY
done
settings() {
    if [ "${1:-kernel}" = kernel ]; then echo "$raw/kernel.toml"; else echo "$raw/apps.toml"; fi
}
# program NAME: links what was built into a program for Linux. $2: more for the linker.
program() {
    musl=$(rustc --print sysroot)/lib/rustlib/aarch64-unknown-linux-musl/lib
    "$bin/rust-lld" -flavor gnu -static -z noexecstack ${2-} -o "$build/$1" "$musl"/self-contained/crt1.o "$musl"/self-contained/crti.o \
        "$build/aarch64-unknown-none/release/libflyback_train.a" "$musl"/libprofiler_builtins-*.rlib "$musl"/self-contained/libc.a "$musl"/self-contained/crtn.o
}
if [ "${1-}" = --check ]; then
    # The same work by programs that are built as a kernel and the apps are, without the profile and with it: undefined behaviour would show only there.
    shift
    for of in kernel apps; do
        sed -i "s/^lto = .*/lto = \"$(sed -n 's/^lto = "\(.*\)"/\1/p' crates/$of/Cargo.toml)\"/" "$raw/$of.toml"
    done
    for of in "" kernel $apps; do
        FLYBACK_PROFILE=${of:+$PWD/$(folder "$of")/$of.profdata} scripts/build.sh --crate crates/emu-check/train/Cargo.toml --target-dir "$build" --config "$(settings "$of")" \
            2> "$raw/says.txt" || { cat "$raw/says.txt" >&2; exit 1; }
        program check
        qemu-aarch64 -cpu cortex-a72 "$build/check" $(words "$of") "$@" > "$raw/sums$of.txt"
        [ -z "$of" ] || cat "$raw/sums$of.txt" >> "$raw/with.txt"
    done
    sort "$raw/sums.txt" > "$raw/without.txt"
    # The player is in there twice.
    sort -u "$raw/with.txt" | diff "$raw/without.txt" - || { echo "with the profile it computes something else" >&2; exit 1; }
    echo "the same with the profile: $(wc -l < "$raw/sums.txt") programs"
    exit
fi
# RUSTC_BOOTSTRAP only for no-profiler-runtime: there is none for this target, that of Linux is linked to it.
for of in kernel apps; do
    RUSTC_BOOTSTRAP=1 FLYBACK_PROFILE= FLYBACK_FLAGS="-C profile-generate=$raw -Z no-profiler-runtime" scripts/build.sh --crate crates/emu-check/train/Cargo.toml --target-dir "$build" --config "$(settings $of)"
    program "train-$of" "-u __llvm_profile_runtime"
done
version=$(rustc --version)
for of in kernel $apps; do
    train=$build/train-apps
    [ $of != kernel ] || train=$build/train-kernel
    LLVM_PROFILE_FILE="$raw/$of.profraw" qemu-aarch64 -cpu cortex-a72 "$train" $(words "$of") "$@"
    # As text, to take out what is only here: the program's own functions, which have the names of others in the kernel; and those of crates that never get a
    # profile. What never ran, as most of the others', isn't in it anyway. And for the kernel what only guests do: beside that nothing of its own would count.
    "$bin/llvm-profdata" merge --sparse --text -o "$raw/all.txt" "$raw/$of.profraw"
    python3 - "$raw/all.txt" $of > "$raw/$of.txt" <<'PY'
import re, sys
get = re.search(r"^ *(badline-core \|[^)]*)\)", open("scripts/rustc-names.sh").read(), re.M)[1].replace("-", "_").split(" | ")
theirs = re.compile("|".join(f"_{len(name)}{name}" for name in get))
guests = re.compile("12badline_core|11flyback_emu(?:6player|6viewer|7ringlet|4desk|6drives|6rewind)") if sys.argv[2] == "kernel" else None
# Two lines about the file come first.
head, functions = re.match(r"((?:[#:][^\n]*\n)*)(.*)", open(sys.argv[1]).read(), re.S).groups()
print(head, end="")
for f in functions.split("\n\n"):
    name = f.lstrip().split("\n")[0].split(";")[-1]
    if theirs.search(name) and "7___rustc" not in name and "13flyback_train" not in name and not (guests and guests.search(name)):
        print(f, end="\n\n")
PY
    mkdir -p "$(folder "$of")"
    "$bin/llvm-profdata" merge --sparse -o "$(folder "$of")/$of.profdata" "$raw/$of.txt"
    printf '%s\n0\n' "$version" > "$(folder "$of")/made-by.txt"
done
FLYBACK_PROFILE_NOTE=note scripts/build.sh
FLYBACK_PROFILE_NOTE=note scripts/apps.sh $apps
ls -l crates/kernel/profile/kernel.profdata crates/apps/profile/*/*.profdata
