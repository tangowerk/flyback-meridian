#!/usr/bin/env bash
# A C compiler for Beam's shell: TinyCC, with musl as its library and the small curses. Makes the folder target/tcc/card:
#   home/bin/tcc             the compiler
#   home/tools/tcc           what it reads: its own folder on Beam, so it needs no question for that
# Copy both to the card (scp -r target/tcc/card/home beam:/), then on Beam: tcc hello.c -o hello; ./hello
#
# TinyCC is under the LGPL-2.1-or-later, musl under the MIT licence; nothing of either is in this repository. Their texts go into the folder.
# MUSL: a folder with include and lib of musl for 64 bit ARM (Arch: package musl-aarch64), MUSL_COPYRIGHT: its licence.
set -euo pipefail
cd "$(dirname "$0")/../.."

from=https://github.com/TinyCC/tinycc.git
commit=30afb50e6436175e0eacf4b6d407d2eb867b265a
musl=${MUSL:-/usr/aarch64-linux-musl/lib/musl}
work=$PWD/target/tcc
card=$work/card
own=$card/home/tools/tcc
app=${BEAM_APP:-target/release/beam-app}

[ -f "$musl/lib/libc.a" ] || { echo "no musl for 64 bit ARM in $musl: set MUSL" >&2; exit 1; }
[ -x "$app" ] || cargo build --release --locked -p luneo-beam-tool --bin beam-app
app=$(realpath "$app")

if [ ! -d "$work/src/.git" ]; then
    mkdir -p "$work"
    git clone -q "$from" "$work/src"
fi
git -C "$work/src" checkout -qf "$commit"
git -C "$work/src" apply "$PWD/scripts/tcc/beam.patch"

rm -rf "$card" "$work/made"
mkdir -p "$card/home/bin" "$own/include" "$own/lib" "$own/licences" "$work/made"
cp -r "$musl/include/." "$own/include/"
# Not for programs: what only the kernel of Linux is asked with.
rm -rf "$own"/include/{linux,asm,asm-generic}
cp -r "$work/src/include/." "$own/include/"
rm -rf "$own/include/winapi" "$own/include/tccdefs.h"
cp crates/tool/kit/curses.h "$own/include/"
cp "$musl"/lib/{crt1.o,crti.o,crtn.o,libc.a} "$own/lib/"
"${STRIP:-aarch64-linux-gnu-strip}" -g "$own/lib/libc.a"
cp "$work/src/COPYING" "$own/licences/tcc.txt"
cp "${MUSL_COPYRIGHT:-/usr/share/licenses/musl-aarch64/COPYRIGHT}" "$own/licences/musl.txt"

made=$work/made
cc -DC2STR "$work/src/conftest.c" -o "$made/c2str"
"$made/c2str" "$work/src/include/tccdefs.h" "$made/tccdefs_.h"
echo '#define TCC_VERSION "0.9.28rc"' > "$made/config.h"
"$app" cc -w -DONE_SOURCE=1 -DTCC_TARGET_ARM64 -DCONFIG_TCC_STATIC=1 -DCONFIG_TCC_SEMLOCK=0 -DCONFIG_TCC_BACKTRACE=0 -DCONFIG_TCC_BCHECK=0 -DCONFIG_TCC_PREDEFS=1 \
    '-DCONFIG_TCCDIR="/home/tools/tcc"' '-DCONFIG_TCC_CRTPREFIX="{B}/lib"' '-DCONFIG_TCC_LIBPATHS="{B}/lib"' '-DCONFIG_TCC_SYSINCLUDEPATHS="{B}/include"' \
    -I"$made" -I"$work/src" "$work/src/tcc.c" -o "$card/home/bin/tcc"

# Its own small library, and the curses, made by itself.
tcc=(qemu-aarch64 "$card/home/bin/tcc" "-B$own")
objects=()
for file in "$work"/src/lib/{lib-arm64.c,stdatomic.c,atomic.S,builtin.c,alloca.S,dsohandle.c,armflush.c}; do
    object=$made/$(basename "${file%.*}").o
    "${tcc[@]}" -c "$file" "-I$work/src" -o "$object"
    objects+=("$object")
done
"${tcc[@]}" -ar rcs "$own/lib/libtcc1.a" "${objects[@]}"
"${tcc[@]}" -c crates/tool/kit/curses.c -Icrates/tool/kit -o "$made/curses.o"
"${tcc[@]}" -ar rcs "$own/lib/libcurses.a" "$made/curses.o"
# libm and the like are in musl's libc.
for name in m pthread rt; do printf '!<arch>\n' > "$own/lib/lib$name.a"; done

"${tcc[@]}" examples/hello-c/hello.c -o "$made/hello"
"${tcc[@]}" examples/life/life.c -lcurses -o "$made/life"
[ "$(qemu-aarch64 "$made/hello" Kim)" = "Hello, Kim!" ]
"$app" check "$made/life"
du -sh "$card" | cut -f1
