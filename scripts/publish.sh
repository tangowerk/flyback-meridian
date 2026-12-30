#!/bin/sh
# Signs the kernel and the apps of a release that CI has left as a draft, adds them as luneo-beam.update and NAME.app.update and publishes the release:
# scripts/publish.sh vX.Y.Z [SHOWCASE.zip]. The secret key never leaves this computer.
# SHOWCASE.zip: what scripts/showcase.sh has made. CI can't, as the film's data isn't in the repository. Without it the release has none.
set -eu
showcase=${2:+$(realpath "$2")}
cd "$(dirname "$0")/.."
tag=${1:?tag like v0.1.0}
# Before anything is signed.
[ -z "$showcase" ] || scripts/showcase-check.py "$showcase" "$tag"
key=${LUNEO_BEAM_UPDATE_KEY:-$HOME/.config/luneo-beam/update.key}
repo=tangowerk/luneo-beam
dir=target/release-$tag
rm -rf "$dir"
mkdir -p "$dir"
gh release download "$tag" --repo $repo --dir "$dir"
(cd "$dir" && sha256sum --quiet -c sha256sums.txt)
cargo run --quiet --release --package luneo-beam-tool -- pack --key "$key" "$dir/luneo-beam.update" --kernel "$dir/kernel8.img"
for app in "$dir"/*.app; do
    [ ! -f "$app" ] || cargo run --quiet --release --package luneo-beam-tool -- pack --key "$key" "$app.update" --app "$app"
done
[ -z "$showcase" ] || cp "$showcase" "$dir/showcase.zip"
rm "$dir/sha256sums.txt"
(cd "$dir" && sha256sum -- * > "../sums-$tag.txt" && mv "../sums-$tag.txt" sha256sums.txt)
gh release upload "$tag" --repo $repo --clobber "$dir"/*.update ${showcase:+"$dir/showcase.zip"} "$dir/sha256sums.txt"
gh release edit "$tag" --repo $repo --draft=false
