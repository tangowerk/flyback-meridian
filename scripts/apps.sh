#!/bin/sh
# Builds the apps that are files of their own (crates/apps), each as target/apps/NAME.app: program, name, picture, version, licence.
# With "probe": the one for tests, and nothing else, with "probe chip" one that may use the graphics chip. With "shipped": those that no kernel has, which cards, updates and releases bring; their names
# are printed. With "https-test": target/apps-test/https.app, the helper that only believes the made-up root of the tests. In LUNEO_BEAM_DATA, a folder, NAME.bin is the data of an app that reads some of its own; it ends up in the same file.
set -eu
cd "$(dirname "$0")/.."
target=aarch64-unknown-none
# As in build.sh, where it says why.
align=,-strict-align
rustc --target $target -C target-feature=-strict-align --print cfg >/dev/null 2>&1 || align=
flags="-C target-cpu=cortex-a72 -C target-feature=-aes,-sha2$align --remap-path-prefix=$HOME=/home/user"
# Those that compute much have a profile of their own (crates/apps/profile, made by scripts/profile.sh). LUNEO_BEAM_APPS_PROFILE= builds without.
profile=${LUNEO_BEAM_APPS_PROFILE-$PWD/crates/apps/profile/apps.profdata}
busy="neogeo pc"
. scripts/profile-use.sh
profile_use "$profile"
use="$use --cfg=names_$(cksum < scripts/rustc-names.sh | cut -d' ' -f1)"
mkdir -p target/apps
begun=target/said-begun.txt
: > "$begun"
# Of two files of an app Beam takes the one with the higher number: the time, as beam-update has it for a kernel.
build=$(date +%s)
# Folder of the system, version: raise it with every change that people get to see. "small": a Pi with 1 GB has enough memory for it, too.
list='ringlet 1.0 small
player 1.0
viewer 1.0
neogeo 1.0
vectrex 1.0 small
pc 1.1 small
mac 0.1
radio 1.0 small
weather 1.0 small
https 1.0
commands 1.0
badapple own
meridian 1.0'
app() {
    name=$1 version=$2 needs=$3
    shift 3
    case "$name" in https | commands)
        helper "$name" "$version" target/apps
        return ;;
    badapple)
        # A fan work in a folder of its own, whose app.txt has its version: built as anybody builds an app.
        cargo run --quiet --release -p luneo-beam-tool --bin beam-app -- build fan/badapple --out target/apps/badapple.app >&2
        return ;;
    esac
    case " $busy " in
        *" $name "*)
            # The names of functions as in the profile, and the level that it was made with.
            CARGO_TARGET_AARCH64_UNKNOWN_NONE_RUSTFLAGS="$flags$use" RUSTC_WRAPPER="$PWD/scripts/rustc-names.sh" cargo build --quiet --release --locked --manifest-path crates/apps/Cargo.toml --target-dir target \
                --target $target --bin "$name" --config profile.release.package.luneo-beam-emu.opt-level=3 "$@" 2> "target/said-$name.txt" || { cat "target/said-$name.txt" >&2; exit 1; } ;;
        *) CARGO_TARGET_AARCH64_UNKNOWN_NONE_RUSTFLAGS="$flags" cargo build --quiet --release --locked --manifest-path crates/apps/Cargo.toml --target-dir target --target $target --bin "$name" "$@" ;;
    esac
    cargo run --quiet --release -p luneo-beam-emu-check --example app -- "$name" "$version" "$build" "target/$target/release/$name" "target/apps/$name.app" ${LUNEO_BEAM_DATA:+$(ls "$LUNEO_BEAM_DATA/$name.bin" 2>/dev/null)} $needs
}
# A helper isn't an app: crates/NAME, a folder for the file, features. The one for https has parts in C and assembler (vendor/ring).
helper() {
    name=$1 version=$2 to=$3
    shift 3
    mkdir -p "$to"
    . scripts/c-compiler.sh
    CARGO_TARGET_AARCH64_UNKNOWN_NONE_RUSTFLAGS="$flags" \
        cargo build --quiet --release --locked --manifest-path "crates/$name/Cargo.toml" --target-dir target --target $target "$@"
    cargo run --quiet --release -p luneo-beam-emu-check --example app -- "$name" "$version" "$build" "target/$target/release/$name" "$to/$name.app"
}
if [ "${1-}" = https-test ]; then
    helper https 1 target/apps-test --features test-root,probe
    exit
fi
if [ "${1-}" = probe ]; then
    app probe 1 "${2-small}" --features probe
    exit
fi
# With names of apps: only these.
only=$(printf '%s\n' "$@")
if [ "${1-}" = shipped ]; then
    only=$(cargo run --quiet --release --package luneo-beam-tool --bin beam-update -- apps)
    echo "$only"
fi
while read -r name version needs; do
    if [ -z "$only" ]; then
        app "$name" "$version" "$needs" < /dev/null
    elif echo "$only" | grep -qx "$name"; then
        app "$name" "$version" "$needs" < /dev/null >&2
        only=$(echo "$only" | grep -vx "$name" || echo none)
    fi
done <<APPS
$list
APPS
# One that this list doesn't know would be missing everywhere.
[ -z "$only" ] || [ "$only" = none ] || { echo "no version for: $only" >&2; exit 1; }
# How much of the profile still fits, if all of them have been built now.
case "$use" in
    *profile-use*)
        said= programs=
        for name in $busy; do
            [ "target/apps/$name.app" -nt "$begun" ] || exit 0
            said="$said target/said-$name.txt" programs="$programs target/$target/release/$name"
        done
        cat $said > target/said-apps.txt
        scripts/profile-fits.py ${LUNEO_BEAM_PROFILE_NOTE:+--note} crates/apps/profile/apps.profdata target/said-apps.txt $programs >&2 ;;
    *) for name in $busy; do [ ! -f "target/said-$name.txt" ] || cat "target/said-$name.txt" >&2; done ;;
esac
