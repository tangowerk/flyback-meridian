#!/bin/sh
# Makes the .bin files beside their sources anew, with the assembler of SDCC: crates/spectrum/programs/make.sh
set -e
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for name in rom probe heavy; do
    sdasz80 -o "$tmp/$name.rel" $name.asm
    sdldz80 -n -i "$tmp/$name.ihx" "$tmp/$name.rel"
    sdobjcopy -I ihex -O binary "$tmp/$name.ihx" $name.bin
done
