#!/bin/sh
# Builds beam-update, beam-app, beam-mcp and beam-record for any Linux PC, static, with the licenses of what is in them: scripts/pc-tools.sh DIR
# makes DIR/beam-tools-x86_64-linux.tar.gz and DIR/beam-tools-aarch64-linux.tar.gz.
# Needs the targets x86_64-unknown-linux-musl and aarch64-unknown-linux-musl of Rust, and no compiler for C: Rust brings musl and a linker.
set -eu
out=$(realpath -m "${1:?output directory}")
cd "$(dirname "$0")/.."
mkdir -p "$out" target/pc-tools
scripts/licenses.py --pc target/pc-tools/licenses.txt
rust=$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html
flags="-C strip=symbols --remap-path-prefix=$HOME=/home/user"
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="$flags" CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="$flags"
for cpu in x86_64 aarch64; do
    cargo build --quiet --release --locked --target $cpu-unknown-linux-musl --target-dir target -p luneo-beam-tool -p luneo-beam-mcp -p luneo-beam-video
    name=beam-tools-$cpu-linux
    dir=target/pc-tools/$name
    rm -rf "$dir"
    mkdir "$dir"
    for program in beam-update beam-app beam-mcp beam-record; do
        file=target/$cpu-unknown-linux-musl/release/$program
        # Static, or it isn't for any Linux.
        ! readelf -d "$file" | grep NEEDED || { echo "$program needs a library" >&2; exit 1; }
        cp "$file" "$dir/"
    done
    cp LICENSE "$dir/gpl-3.0.txt"
    cp target/pc-tools/licenses.txt "$dir/"
    cp "$rust" "$dir/licenses-rust-library.html"
    cp tools/pc/README.txt "$dir/"
    tar -C target/pc-tools --sort=name --owner=0 --group=0 --numeric-owner -czf "$out/$name.tar.gz" $name
done
