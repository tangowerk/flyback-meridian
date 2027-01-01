#!/bin/sh
# Fetches the C compiler that a release's programs in C are built with, and says where it is: FLYBACK_CC=$(scripts/zig.sh)
# Always the same one, so that the same programs come out: a distribution's is a newer one next month. For Linux on x86-64; needs curl, tar and xz.
set -eu
cd "$(dirname "$0")/.."
version=0.17.1
sum=3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a
name=zig-x86_64-linux-$version
to=$PWD/target/zig
if [ ! -x "$to/$name/zig" ]; then
    mkdir -p "$to"
    new=$(mktemp -d "$to/new.XXXXXX")
    trap 'rm -rf "$new"' EXIT
    curl -fsSL -o "$new/zig.tar.xz" "https://ziglang.org/download/$version/$name.tar.xz"
    echo "$sum  $new/zig.tar.xz" | sha256sum --quiet -c >&2
    tar -xJf "$new/zig.tar.xz" -C "$new"
    rm -rf "${to:?}/$name"
    mv "$new/$name" "$to/$name"
fi
echo "$to/$name/zig"
