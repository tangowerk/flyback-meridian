#!/usr/bin/env bash
# Makes crates/badline-core again from badline (https://github.com/tangowerk/badline) at a commit, by default the noted one:
#   scripts/sync-badline.sh PATH-TO-BADLINE [COMMIT]
# The copy is the original without the standard library: nothing in it is changed by hand, every change is made here.
# Only commits are read, never the working tree. After an update: scripts/badline-hashes.sh, then the tests.
set -euo pipefail
[ $# -ge 1 ] || { sed -n '2,3p' "$0"; exit 2; }
badline=$(realpath "$1")
root=$(realpath "$(dirname "$0")/..")
copy=$root/crates/badline-core
commit=$(git -C "$badline" rev-parse --verify "${2:-$(sed -n 's/^commit //p' "$copy/ORIGIN")}^{commit}")

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git -C "$badline" archive "$commit" Cargo.toml LICENSE-MIT LICENSE-APACHE crates/badline-core/Cargo.toml crates/badline-core/src | tar -x -C "$tmp"
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$tmp/Cargo.toml")
lz4=$(sed -n 's/^lz4_flex = { version = "\([^"]*\)".*/\1/p' "$tmp/crates/badline-core/Cargo.toml")
[ -n "$version" ] && [ -n "$lz4" ] || { echo "badline's Cargo.toml has changed, look at this script" >&2; exit 1; }
# A dependency that this script doesn't know must not get lost silently.
others=$(sed -n '/^\[dependencies\]/,/^\[/s/^\([a-z0-9_-]*\) *=.*/\1/p' "$tmp/crates/badline-core/Cargo.toml" | grep -vx lz4_flex || true)
[ -z "$others" ] || { echo "new dependencies in badline-core: $others" >&2; exit 1; }

src=$tmp/crates/badline-core/src
find "$src" -name '*.rs' -print0 | xargs -0 sed -i -E \
    -e 's/\bstd::(borrow|boxed|collections|format|rc|string|sync::Arc|vec)\b/alloc::\1/g' \
    -e 's/\bstd::/core::/g' \
    -e "s/\\bKC's\\b/our/g" -e 's/\bKC\b/we/g'
# After the module's description: what the standard library's prelude has and core's hasn't.
find "$src" -name '*.rs' ! -path "$src/lib.rs" -print0 | while IFS= read -r -d '' file; do
    awk '!done && !/^\/\/!/ { print "#[allow(unused_imports)]\nuse crate::prelude::*;"; done = 1 } { print }' "$file" > "$tmp/out"
    cat "$tmp/out" > "$file"
done
# What happens in every cycle becomes a part of the loop over a picture. Without this only a build with "fat" LTO does it.
sed -i -E 's/^(    )((pub )?fn (tick|fetch|execute|branch|special)<B: Bus>)/\1#[inline]\n\1\2/' "$src/cpu/mod.rs"
sed -i -E 's/^(    )(pub fn phi[12]\()/\1#[inline]\n\1\2/' "$src/c64/vic.rs"
awk '!done && !/^\/\/!/ {
    print "#![no_std]\n#![allow(clippy::all)]\n\nextern crate alloc;\n\nmod prelude;"; done = 1
} { print }' "$src/lib.rs" > "$tmp/out"
cat "$tmp/out" > "$src/lib.rs"

cat > "$src/prelude.rs" <<'RUST'
//! Not from badline: what the standard library gives and core doesn't (scripts/sync-badline.sh).
#![allow(unused_imports)]

pub use alloc::{
    borrow::ToOwned,
    boxed::Box,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

/// The functions of `f32` and `f64` that need a library. They may differ from the PC's in the last bit;
/// crates/emu-check proves that nothing of it is seen or heard.
#[allow(dead_code)]
pub trait Float: Sized {
    fn round(self) -> Self;
    fn floor(self) -> Self;
    fn ceil(self) -> Self;
    fn trunc(self) -> Self;
    fn sqrt(self) -> Self;
    fn exp(self) -> Self;
    fn ln(self) -> Self;
    fn ln_1p(self) -> Self;
    fn log10(self) -> Self;
    fn powf(self, n: Self) -> Self;
    fn powi(self, n: i32) -> Self;
    fn sin(self) -> Self;
    fn cos(self) -> Self;
}

macro_rules! float {
    ($t:ty, $($name:ident $lib:ident),*; $pow:ident) => {
        impl Float for $t {
            $(#[inline]
            fn $name(self) -> Self {
                libm::$lib(self)
            })*
            #[inline]
            fn powf(self, n: Self) -> Self {
                libm::$pow(self, n)
            }
            /// By squaring, as the compiler's own library does it: the same bits.
            fn powi(self, n: i32) -> Self {
                let (mut base, mut left, mut r) = (self, n.unsigned_abs(), 1.0);
                while left > 0 {
                    if left & 1 != 0 {
                        r *= base;
                    }
                    left >>= 1;
                    base *= base;
                }
                if n < 0 { 1.0 / r } else { r }
            }
        }
    };
}

float!(f64, round round, floor floor, ceil ceil, trunc trunc, sqrt sqrt, exp exp, ln log, ln_1p log1p, log10 log10, sin sin, cos cos; pow);
float!(f32, round roundf, floor floorf, ceil ceilf, trunc truncf, sqrt sqrtf, exp expf, ln logf, ln_1p log1pf, log10 log10f, sin sinf, cos cosf; powf);
RUST

cat > "$tmp/Cargo.toml" <<TOML
# Made by scripts/sync-badline.sh, don't edit.
[package]
name = "badline-core"
description = "Cycle-exact C64 emulation core: badline's, without the standard library"
version = "$version"
edition = "2024"
license = "MIT OR Apache-2.0"
repository = "https://github.com/tangowerk/badline"
publish = false

[dependencies]
libm = "0.2"
lz4_flex = { version = "$lz4", default-features = false, features = ["alloc", "safe-encode", "safe-decode"] }
TOML
cat > "$tmp/ORIGIN" <<TEXT
crates/badline-core of badline, https://github.com/tangowerk/badline
commit $commit
version $version
Changed only by scripts/sync-badline.sh, which makes this directory again: no standard library.
MIT OR Apache-2.0, see LICENSE-MIT and LICENSE-APACHE.
TEXT

rm -rf "$copy"
mkdir -p "$copy"
cp -r "$src" "$tmp/Cargo.toml" "$tmp/ORIGIN" "$tmp/LICENSE-MIT" "$tmp/LICENSE-APACHE" "$copy/"
echo "crates/badline-core: badline $version, ${commit:0:7}"
