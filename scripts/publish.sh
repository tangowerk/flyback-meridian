#!/bin/sh
# Signs the kernel and the apps of a release that CI has left as a draft, adds them as luneo-beam.update and NAME.app.update and publishes the release:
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
# Before anything is signed.
scripts/showcase-check.py "$dir/showcase.zip" "$tag"
scripts/programs-check.py "$dir/programs.zip"
[ -s "$dir/tinycc-source.tar.gz" ] || { echo "the source of TinyCC is missing, which its licence wants beside it" >&2; exit 1; }
cmp "$dir/e-srg-source.tar.gz" vendor/vectrex/e-srg-source.tar.gz || { echo "the source of E-SRG is missing, which its licence wants beside it" >&2; exit 1; }
apps=target/apps-$tag
rm -rf "$apps"
python3 -m zipfile -e "$dir/apps.zip" "$apps"
[ "$(cd "$apps" && ls)" = "$(cargo run --quiet --release --package luneo-beam-tool --bin beam-update -- apps | sort | sed 's/$/.app/')" ] || { echo "apps.zip has other apps than this version" >&2; exit 1; }
cargo run --quiet --release --package luneo-beam-tool --bin beam-update -- pack --key "$key" "$dir/luneo-beam.update" --kernel "$dir/kernel8.img"
for app in "$apps"/*.app; do
    cargo run --quiet --release --package luneo-beam-tool --bin beam-update -- pack --key "$key" "$dir/${app##*/}.update" --app "$app"
done
rm "$dir/sha256sums.txt"
(cd "$dir" && sha256sum -- * > "../sums-$tag.txt" && mv "../sums-$tag.txt" sha256sums.txt)
gh release upload "$tag" --repo $repo --clobber "$dir"/*.update "$dir/sha256sums.txt"
gh release edit "$tag" --repo $repo --draft=false
