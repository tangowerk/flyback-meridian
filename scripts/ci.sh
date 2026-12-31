#!/usr/bin/env bash
# CI inside an Arch Linux container, as root:
#   scripts/ci.sh test         tests on the host
#   scripts/ci.sh qemu         the kernel in QEMU's Raspberry Pi 4, the emulators on its processor
#   scripts/ci.sh image DIR    the SD card image, the kernel, the apps, the film's package and the programs for a PC of a release, with their sums, into DIR
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo}

deps=(base-devel git rustup)
case "${1:-}" in
    test) deps+=(mtools dosfstools exfatprogs python openssh openssl samba) ;;
    # clang: ring, for https.app.
    qemu) deps+=(clang qemu-system-aarch64 qemu-user qemu-hw-usb-redirect python openssh dtc mtools dosfstools exfatprogs ffmpeg samba zig aarch64-linux-gnu-gcc aarch64-linux-gnu-glibc) ;;
    # qemu-user: the C compiler for the card builds its own small library.
    image) deps+=(clang mtools dosfstools python zip qemu-user) ;;
    *) sed -n '2,5p' "$0"; exit 2 ;;
esac
pacman -Syu --noconfirm --needed "${deps[@]}" >/dev/null
# The version that the kernel's profile was made with: with any other the kernel is right, but slower (crates/kernel/profile).
rust=$(sed -n '1s/^rustc \([0-9.]*\) .*/\1/p' crates/kernel/profile/made-by.txt)
rustup toolchain install "$rust" --profile minimal --component llvm-tools,clippy --target aarch64-unknown-none,aarch64-unknown-linux-musl >/dev/null
rustup default "$rust" >/dev/null

case "$1" in
test)
    # Tests play them if they are there.
    scripts/stories.sh
    cargo build --release --workspace --locked
    cargo test --release --workspace --locked
    # Code that only ARM compiles, which clippy on a PC never sees.
    cargo clippy --locked --target aarch64-unknown-linux-musl --tests -p luneo-beam-jit -p luneo-beam-pc486 -p luneo-beam-m68040 -p luneo-beam-emu-check -p luneo-beam-memory -- -D warnings
    cargo test --manifest-path vendor/sunset/chacha/Cargo.toml --target-dir target/vendor
    scripts/licenses.py target/licenses.txt
    scripts/licenses.py --pc target/licenses-pc.txt
    scripts/ssh_test.py
    scripts/smb_test.py
    ;;
qemu)
    scripts/stories.sh
    # All of the lock file: the tests build apps as other people do, without the network, and nothing else here needs what those take.
    cargo fetch --locked --quiet
    scripts/qemu-test.py
    scripts/emu-qemu-test.py
    scripts/usb-qemu-test.py
    scripts/app_test.py
    ;;
image)
    out=$(realpath -m "${2:?output directory}")
    mkdir -p "$out"
    # Or it fails: a release has the film. LUNEO_BEAM_FILM: a folder with its data, to try this before that is published.
    scripts/film-data.sh ${LUNEO_BEAM_FILM:+"$LUNEO_BEAM_FILM"}
    # The own tune, never a song from the builder's home.
    LUNEO_BEAM_SONG= scripts/sdcard.sh
    cp target/kernel8.img target/licenses.txt target/showcase.zip "$out/"
    # Built for the image just now. In one file: GitHub takes none whose name ends with .app.
    apps=$(cargo run --quiet --release --package luneo-beam-tool --bin beam-update -- apps)
    (cd target/apps && zip -q -9 "$out/apps.zip" $(printf '%s.app ' $apps))
    # Rogue, the C compiler and the games for the Vectrex of the image, for cards that are there already, and the sources that their licences want beside them.
    scripts/programs-check.py target/programs.zip
    cp target/programs.zip target/tcc/tinycc-source.tar.gz vendor/vectrex/e-srg-source.tar.gz "$out/"
    (cd target && zip -q -9 "$out/luneo-beam.img.zip" luneo-beam.img)
    rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl >/dev/null
    scripts/pc-tools.sh "$out"
    (cd "$out" && sha256sum -- * > sha256sums.txt && cat sha256sums.txt)
    ;;
esac
