#!/bin/sh
# Fetches what the tests of crates/pc486 use, if it is there, to target/80386-tests:
# - vectors/: 941 files, 580 MB, public domain (SingleStepTests), recorded from a real 386 in real mode
# - rom/: test386.asm (GPL-3.0), a ROM that tests protected mode, paging and tasks. Needs nasm.
set -eu
cd "$(dirname "$0")/.."
vectors=96d4dca7dca4111928391204e0bec7b15ebae757
rom=cfd052d1e64d5375dea5a681c1eadeed64ceda2c
to=target/80386-tests
mkdir -p "$to/vectors"
if [ "$(cat "$to/vectors/version" 2>/dev/null)" != "$vectors" ]; then
    curl -sSfL "https://codeload.github.com/SingleStepTests/80386/tar.gz/$vectors" | tar -xz -C "$to/vectors" --strip-components=2 --wildcards '*/v1_ex_real_mode/*.MOO.gz'
    echo "$vectors" > "$to/vectors/version"
fi
if [ "$(cat "$to/rom/version" 2>/dev/null)" != "$rom" ]; then
    mkdir -p "$to/rom"
    curl -sSfL "https://codeload.github.com/barotto/test386.asm/tar.gz/$rom" | tar -xz -C "$to/rom" --strip-components=1
    # All tests, and its text to a port of its own.
    sed -i -e 's/^ROM128 equ .*/ROM128 equ 1/' -e 's/^OUT_PORT equ .*/OUT_PORT equ 0xE9/' "$to/rom/src/configuration.asm"
    # NASM 3 wants the size at the first operand.
    sed -i -E 's/^(\s+mov\s+)(\[[^]]*\]), word /\1word \2, /' "$to/rom/src/real_m.asm"
    nasm -w-all "-i$to/rom/src/" -f bin "$to/rom/src/test386.asm" -l "$to/rom/test386.lst" -o "$to/rom/test386.bin"
    echo "$rom" > "$to/rom/version"
fi
