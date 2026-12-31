# For scripts that build ring for ARM: . scripts/c-compiler.sh. It needs a C compiler that knows aarch64, and no library: any clang does, or gcc for
# Linux on ARM. Another one: CC_aarch64_unknown_none=...
if [ -z "${CC_aarch64_unknown_none-}" ]; then
    for cc in clang aarch64-linux-gnu-gcc none; do
        ! command -v $cc >/dev/null || break
    done
    [ $cc != none ] || { echo "https needs a C compiler for ARM: install clang" >&2; exit 1; }
    export CC_aarch64_unknown_none=$cc
fi
export CC_aarch64_unknown_linux_musl="$CC_aarch64_unknown_none"
