#!/bin/sh
# Builds target/apps/flash.app, the browser flash, from its own public repository: scripts/flash.sh
# It is at one commit, which is named here and nowhere else, and so are the files with the fonts. All of it is checked and stays in target/flash, so only
# the first time needs the network. scripts/licenses.py reads the licences there.
# Needs git, curl and python.
set -eu
cd "$(dirname "$0")/.."
# A commit of github.com/tangowerk/luneo-flash. Whoever raises it: `flyback app check target/apps/flash.app`, its version in docs, and a look at THIRD-PARTY.md there.
commit=b6a11f1bfe5c8a93ebd83a08b35aa643e4a37d5c
home=$PWD
work=$PWD/target/flash
source=$work/source
fonts=$work/fonts
mkdir -p "$fonts" target/apps
if [ "$(git -C "$source" rev-parse HEAD 2>/dev/null)" != $commit ] || [ ! -f "$source/Cargo.toml" ]; then
    rm -rf "$source"
    git init -q "$source"
    # By its name, which is a sum of all that is in it.
    git -C "$source" fetch -q --depth 1 https://github.com/tangowerk/luneo-flash $commit
    git -C "$source" -c advice.detachedHead=false checkout -q $commit
fi
[ -z "$(git -C "$source" status --porcelain)" ] || { echo "somebody has changed $source: remove it" >&2; exit 1; }
# Liberation (OFL) and DejaVu Sans, as their makers publish them.
font() {
    (cd "$fonts" && echo "$1  $2" | sha256sum --quiet --status -c 2>/dev/null) || curl -fsSL --retry 3 -o "$fonts/$2" "$3"
    (cd "$fonts" && echo "$1  $2" | sha256sum --quiet -c)
    tar -xf "$fonts/$2" -C "$fonts"
}
font 7191c669bf38899f73a2094ed00f7b800553364f90e2637010a69c0e268f25d0 liberation-fonts-ttf-2.1.5.tar.gz \
    https://github.com/liberationfonts/liberation-fonts/files/7261482/liberation-fonts-ttf-2.1.5.tar.gz
font fa9ca4d13871dd122f61258a80d01751d603b4d3ee14095d65453b4e846e17d7 dejavu-fonts-ttf-2.37.tar.bz2 \
    https://github.com/dejavu-fonts/dejavu-fonts/releases/download/version_2_37/dejavu-fonts-ttf-2.37.tar.bz2
liberation=$fonts/liberation-fonts-ttf-2.1.5
dejavu=$fonts/dejavu-fonts-ttf-2.37

# From here on as tools/beam-app.sh there, which takes what the system has for fonts and licences.
app=$source/crates/light/beam
ln -sfn "$home" "$app/beam"
mkdir -p "$app/data"
strip() { python3 "$source/tools/strip-font.py" "$1" "$app/data/$2.ttf" "Flash ${2%%-*}"; }
for f in Sans-Regular Sans-Bold Sans-Italic Sans-BoldItalic Serif-Regular Serif-Bold Serif-Italic Mono-Regular Mono-Bold; do
    strip "$liberation/Liberation$f.ttf" "$f"
done
strip "$dejavu/ttf/DejaVuSans.ttf" Signs
scripts/licenses.py --flash "$source" "$liberation/LICENSE" "$dejavu/LICENSE" "$app/LICENSE"

# With what its lock file names, or not at all.
cargo metadata --locked --format-version 1 --manifest-path "$app/Cargo.toml" > /dev/null
# As in build.sh, where it says why.
flags=
! rustc --target aarch64-unknown-none -C target-feature=-strict-align --print cfg >/dev/null 2>&1 || flags=-Ctarget-feature=-strict-align
cargo build --quiet --release --package flyback-tool
CARGO_TARGET_DIR="$work/build" FLYBACK_APP_RUSTFLAGS="$flags" target/release/flyback app build "$app" --out target/apps/flash.app
