#!/bin/sh
# Signs the kernel of a release that CI has left as a draft, adds it as luneo-beam.update and publishes the release:
# scripts/publish.sh vX.Y.Z. The secret key never leaves this computer.
set -eu
cd "$(dirname "$0")/.."
tag=${1:?tag like v0.1.0}
key=${LUNEO_BEAM_UPDATE_KEY:-$HOME/.config/luneo-beam/update.key}
repo=tangowerk/luneo-beam
dir=target/release-$tag
rm -rf "$dir"
mkdir -p "$dir"
gh release download "$tag" --repo $repo --dir "$dir"
(cd "$dir" && sha256sum --quiet -c sha256sums.txt)
cargo run --quiet --release --package luneo-beam-tool -- pack --key "$key" "$dir/luneo-beam.update" --kernel "$dir/kernel8.img"
(cd "$dir" && sha256sum luneo-beam.img.zip kernel8.img licenses.txt luneo-beam.update > sha256sums.txt)
gh release upload "$tag" --repo $repo --clobber "$dir/luneo-beam.update" "$dir/sha256sums.txt"
gh release edit "$tag" --repo $repo --draft=false
