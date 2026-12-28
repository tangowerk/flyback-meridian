#!/usr/bin/env bash
# What the original badline gives in the scenarios of crates/emu-check, into its expected.txt:
#   scripts/badline-hashes.sh PATH-TO-BADLINE [COMMIT]     COMMIT: the one of our copy, if not given
# Needed after scripts/sync-badline.sh with a newer commit and after every change of the scenarios, of the C64 in crates/emu
# or of the programs in crates/emu-check/c64. Nothing in badline's directory is changed.
set -euo pipefail
[ $# -ge 1 ] || { sed -n '2,3p' "$0"; exit 2; }
badline=$(realpath "$1")
root=$(realpath "$(dirname "$0")/..")
commit=$(git -C "$badline" rev-parse --verify "${2:-$(sed -n 's/^commit //p' "$root/crates/badline-core/ORIGIN")}^{commit}")

# The same crates/emu and scenarios, but with the original in the place of our copy.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/badline" "$tmp/crates"
git -C "$badline" archive "$commit" Cargo.toml Cargo.lock crates xtask | tar -x -C "$tmp/badline"
cp -r "$root/crates/beam" "$root/crates/systems" "$root/crates/emu" "$root/crates/emu-check" "$tmp/crates/"
sed -i 's|path = "../badline-core"|path = "../../badline/crates/badline-core"|' "$tmp"/crates/*/Cargo.toml
[ "$(grep -l '"../../badline/crates/badline-core"' "$tmp"/crates/*/Cargo.toml | wc -l)" = 2 ] || { echo "crates/emu's Cargo.toml has changed, look at this script" >&2; exit 1; }
{
    printf '[workspace]\nresolver = "3"\nmembers = ["crates/beam", "crates/systems", "crates/emu", "crates/emu-check"]\nexclude = ["badline"]\n\n'
    sed -n '/^\[workspace.package\]/,/^$/p' "$root/Cargo.toml"
} > "$tmp/Cargo.toml"
cp "$root/Cargo.lock" "$tmp/"
CARGO_TARGET_DIR=$root/target/badline-original cargo run --quiet --release --manifest-path "$tmp/Cargo.toml" -p luneo-beam-emu-check > "$tmp/expected.txt"
cp "$tmp/expected.txt" "$root/crates/emu-check/expected.txt"
echo "crates/emu-check/expected.txt: badline ${commit:0:7}"
