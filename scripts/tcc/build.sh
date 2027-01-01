#!/usr/bin/env bash
# A C compiler for Flyback's shell: TinyCC, with musl as its library and the small curses. Makes the folder target/tcc/card:
#   home/bin/tcc             the compiler
#   home/tools/tcc           what it reads: its own folder on Flyback, so it needs no question for that
# and target/tcc/tinycc-source.tar.gz, all that it is made of, as its licence wants it: whoever passes the compiler on passes that on, too.
# The card image has both programs (scripts/programs-c.sh). For another card: scp -r target/tcc/card/home flyback:/, then on Flyback: tcc hello.c -o hello; ./hello
#
# TinyCC is under the LGPL-2.1-or-later, musl under the MIT licence; nothing of either is in this repository. Their texts go into the folder.
# Needs git, curl, a C compiler for this PC and qemu-aarch64; what builds for ARM is fetched (scripts/zig.sh).
set -euo pipefail
cd "$(dirname "$0")/../.."

from=https://github.com/TinyCC/tinycc.git
commit=30afb50e6436175e0eacf4b6d407d2eb867b265a
musl_version=1.2.6
musl_sum=d585fd3b613c66151fc3249e8ed44f77020cb5e6c1e635a616d3f9f82460512a
work=$PWD/target/tcc
card=$work/card
own=$card/home/tools/tcc
flyback=${FLYBACK:-target/release/flyback}
export FLYBACK_CC=${FLYBACK_CC:-${BEAM_CC:-$(scripts/zig.sh)}}

[ -x "$flyback" ] || cargo build --release --locked -p flyback-tool
flyback=$(realpath "$flyback")

mkdir -p "$work"
musl=$work/musl-$musl_version-made
if [ ! -f "$musl/lib/libc.a" ]; then
    rm -rf "$work/musl" "$musl"
    mkdir "$work/musl"
    curl -fsSL -o "$work/musl/musl.tar.gz" "https://musl.libc.org/releases/musl-$musl_version.tar.gz"
    echo "$musl_sum  $work/musl/musl.tar.gz" | sha256sum --quiet -c
    tar -xzf "$work/musl/musl.tar.gz" -C "$work/musl" --strip-components=1
    (
        cd "$work/musl"
        # Zig brings a library of its own, which this is instead of.
        ./configure --target=aarch64-linux-musl --prefix="$musl" --syslibdir="$musl/lib" --disable-shared --disable-wrapper \
            CC="$FLYBACK_CC cc -target aarch64-linux-musl -fno-sanitize=undefined -g0 -s" AR="$FLYBACK_CC ar" RANLIB="$FLYBACK_CC ranlib" LIBCC=" " > configure.log
        make -s -j"$(nproc)" install > make.log 2>&1 || { tail -n 30 make.log >&2; exit 1; }
        cp COPYRIGHT "$musl/"
    )
fi

if [ ! -d "$work/src/.git" ]; then
    git clone -q "$from" "$work/src"
fi
git -C "$work/src" checkout -qf "$commit"
git -C "$work/src" apply "$PWD/scripts/tcc/flyback.patch"

rm -rf "$card" "$work/made"
mkdir -p "$card/home/bin" "$own/include" "$own/lib" "$own/licences" "$work/made"
cp -r "$musl/include/." "$own/include/"
# Not for programs: what only the kernel of Linux is asked with.
rm -rf "$own"/include/{linux,asm,asm-generic}
cp -r "$work/src/include/." "$own/include/"
rm -rf "$own/include/winapi" "$own/include/tccdefs.h"
cp crates/tool/kit/curses.h "$own/include/"
cp "$musl"/lib/{crt1.o,crti.o,crtn.o,libc.a} "$own/lib/"
cp "$work/src/COPYING" "$own/licences/tcc.txt"
cp "$musl/COPYRIGHT" "$own/licences/musl.txt"
cat > "$own/licences/source.txt" <<END
tcc is TinyCC, commit $commit, with small changes for Flyback. It is free software under the GNU Lesser General Public
License, version 2.1 or later: tcc.txt. Its source with these changes is beside each release of Flyback as tinycc-source.tar.gz:
https://github.com/tangowerk/flyback-meridian/releases
The C library in lib and most of include is musl $musl_version, unchanged: musl.txt.
END

made=$work/made
cc -DC2STR "$work/src/conftest.c" -o "$made/c2str"
"$made/c2str" "$work/src/include/tccdefs.h" "$made/tccdefs_.h"
echo '#define TCC_VERSION "0.9.28rc"' > "$made/config.h"
"$flyback" app cc -w -DONE_SOURCE=1 -DTCC_TARGET_ARM64 -DCONFIG_TCC_STATIC=1 -DCONFIG_TCC_SEMLOCK=0 -DCONFIG_TCC_BACKTRACE=0 -DCONFIG_TCC_BCHECK=0 -DCONFIG_TCC_PREDEFS=1 \
    '-DCONFIG_TCCDIR="/home/tools/tcc"' '-DCONFIG_TCC_CRTPREFIX="{B}/lib"' '-DCONFIG_TCC_LIBPATHS="{B}/lib"' '-DCONFIG_TCC_SYSINCLUDEPATHS="{B}/include"' \
    -I"$made" -I"$work/src" "$work/src/tcc.c" -o "$card/home/bin/tcc"

# Its own small library, and the curses, made by itself.
tcc=(qemu-aarch64 "$card/home/bin/tcc" "-B$own")
objects=()
for file in "$work"/src/lib/{lib-arm64.c,stdatomic.c,builtin.c,alloca.S,dsohandle.c,armflush.c}; do
    object=$made/$(basename "${file%.*}").o
    # Its name is in there: without the folder of this PC.
    (cd "$work/src/lib" && "${tcc[@]}" -c "$(basename "$file")" -I.. -o "$object")
    objects+=("$object")
done
# Instead of the one from GCC.
"$flyback" app cc -c -O2 -g0 -ffreestanding -fno-stack-protector -mno-outline-atomics -Wno-unused-parameter scripts/tcc/atomic.c -o "$made/atomic.o"
"${tcc[@]}" -ar rcs "$own/lib/libtcc1.a" "${objects[@]}" "$made/atomic.o"
"${tcc[@]}" -c crates/tool/kit/curses.c -Icrates/tool/kit -o "$made/curses.o"
"${tcc[@]}" -ar rcs "$own/lib/libcurses.a" "$made/curses.o"
# libm and the like are in musl's libc.
for name in m pthread rt; do printf '!<arch>\n' > "$own/lib/lib$name.a"; done

"${tcc[@]}" examples/hello-c/hello.c -o "$made/hello"
"${tcc[@]}" examples/life/life.c -lcurses -o "$made/life"
"${tcc[@]}" scripts/tcc/atomic-test.c -lpthread -o "$made/atomic"
[ "$(qemu-aarch64 "$made/hello" Kim)" = "Hello, Kim!" ]
[ "$(qemu-aarch64 "$made/atomic")" = "1 0 7 -240000 128 43392 80000 7" ]
"$flyback" app check "$made/life"

# The source: TinyCC as it was, what is changed in it, and what builds it. The same each time.
rm -rf "$work/source"
mkdir -p "$work/source/tinycc-for-flyback"
git -C "$work/src" archive --format=tar --prefix=tinycc-for-flyback/tinycc/ "$commit" | tar -xf - -C "$work/source"
cp scripts/tcc/flyback.patch scripts/tcc/build.sh scripts/tcc/atomic.c "$work/source/tinycc-for-flyback/"
cat > "$work/source/tinycc-for-flyback/README.txt" <<END
The source of the C compiler tcc on the card image of Flyback: TinyCC, $from,
commit $commit, under the LGPL-2.1-or-later (tinycc/COPYING).
flyback.patch is what is changed in it, atomic.c is there instead of tinycc/lib/atomic.S, build.sh how it was built: scripts/tcc/build.sh in https://github.com/tangowerk/flyback-meridian,
where it finds what else it needs. The C library beside it on the card is musl $musl_version (MIT), https://musl.libc.org, unchanged.
END
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -cf - -C "$work/source" tinycc-for-flyback | gzip -n -9 > "$work/tinycc-source.tar.gz"
du -sh "$card" | cut -f1
