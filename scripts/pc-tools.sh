#!/bin/sh
# Builds flyback, the program for a PC (crates/tool), for any Linux, static, with the licenses of what is in it: scripts/pc-tools.sh DIR
# makes DIR/flyback-tools-x86_64-linux.tar.gz and DIR/flyback-tools-aarch64-linux.tar.gz.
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
    cargo build --quiet --release --locked --target $cpu-unknown-linux-musl --target-dir target -p flyback-tool
    name=flyback-tools-$cpu-linux
    dir=target/pc-tools/$name
    rm -rf "$dir"
    mkdir "$dir"
    file=target/$cpu-unknown-linux-musl/release/flyback
    # Static, or it isn't for any Linux.
    ! readelf -d "$file" | grep NEEDED || { echo "flyback needs a library" >&2; exit 1; }
    cp "$file" "$dir/"
    # What its words were called until 0.2.0, each a program of its own: scripts and settings of people name them. They go with 1.0.
    for word in update app mcp record; do ln -s flyback "$dir/beam-$word"; done
    cp LICENSE "$dir/gpl-3.0.txt"
    cp target/pc-tools/licenses.txt "$dir/"
    cp "$rust" "$dir/licenses-rust-library.html"
    cp tools/pc/README.txt "$dir/"
    tar -C target/pc-tools --sort=name --owner=0 --group=0 --numeric-owner -czf "$out/$name.tar.gz" $name
    # As somebody unpacks it, on the processors that this computer can run.
    trial=target/pc-tools/trial
    rm -rf $trial
    mkdir $trial
    tar -xzf "$out/$name.tar.gz" -C $trial
    case $cpu in "$(uname -m)") with= ;; aarch64) with=$(command -v qemu-aarch64) || continue ;; *) continue ;; esac
    version=$(sed -n '/^\[workspace.package\]/,/^$/s/^version = "\(.*\)"/\1/p' Cargo.toml)
    [ "$($with $trial/$name/flyback --version)" = "flyback $version" ] || { echo "flyback doesn't start" >&2; exit 1; }
    # An emulator tells a program the name that it was given itself, so that link is only looked at.
    for word in update app mcp record; do
        [ "$(readlink "$trial/$name/beam-$word")" = flyback ]
        [ -n "$with" ] || "$trial/$name/beam-$word" 2>&1 | grep -q "usage: beam-$word " || { echo "beam-$word doesn't start" >&2; exit 1; }
    done
    rm -rf $trial
done
