#!/bin/sh
# Builds the two ROMs of the PC (crates/pc/bios) from the source of SeaBIOS, which is LGPL-3.0. Needs git, gcc, python3.
# The one change: the ROM of the graphics card isn't on a bus or in a file system, but at FFFD0000h, below the BIOS.
set -e
cd "$(dirname "$0")/.."
VERSION=rel-1.17.0
COMMIT=b52ca86e094d19b58e2304417787e96b940e39c6
OUT=$PWD/crates/pc/bios
DIR=$PWD/target/pc-bios
[ -d "$DIR" ] || git clone -q --depth 1 -b $VERSION https://github.com/coreboot/seabios.git "$DIR"
cd "$DIR"
[ "$(git rev-parse HEAD)" = $COMMIT ] || { echo "another SeaBIOS than expected" >&2; exit 1; }
git checkout -q -- .
git apply "$OUT/seabios.patch"

# Else the time and the name of this computer would be in it.
sed -i 's/if not cleanbuild:/if False:/; s/^def git_version():/&\n    return "'$VERSION'-luneo-beam"/' scripts/buildversion.py
build() {
    rm -rf "$1"
    make -s OUT="$1/" olddefconfig >/dev/null 2>&1
    make -s OUT="$1/" PYTHON=python3 "$1/$2" >/dev/null 2>&1
    cp "$1/$2" "$OUT/$2"
}

{
    printf 'CONFIG_QEMU=y\nCONFIG_ROM_SIZE=128\nCONFIG_DEBUG_LEVEL=1\nCONFIG_DEBUG_IO=y\n'
    # Nothing of this is in our PC.
    for no in BOOTMENU BOOTSPLASH BOOTORDER VIRTIO_BLK VIRTIO_SCSI AHCI SDCARD NVME MEGASAS ESP_SCSI LSI_SCSI PVSCSI MPT_SCSI USB LPT SERCON \
        TCGBIOS USE_SMM ACPI SMBIOS PIRTABLE MPTABLE FW_ROMFILE_LOAD DEBUG_SERIAL XEN MTRR_INIT PMTIMER TSC_TIMER S3_RESUME ACPI_PARSE FLASH_FLOPPY; do
        echo "CONFIG_$no=n"
    done
} >.config
build out bios.bin
# With VESA's modes of 256 colours: it asks the card (crates/pc/src/high.rs) how large they may be.
printf 'CONFIG_QEMU=y\nCONFIG_BUILD_VGABIOS=y\nCONFIG_VGA_BOCHS=y\nCONFIG_VGA_PCI=n\nCONFIG_VGA_FIXUP_ASM=n\nCONFIG_VGA_ALLOCATE_EXTRA_STACK=n\nCONFIG_DEBUG_LEVEL=0\n' >.config
build outv vgabios.bin
if strings "$OUT"/*.bin | grep -F "$(uname -n)"; then echo "the name of this computer is in it" >&2; exit 1; fi
cp COPYING.LESSER "$OUT/"
ls -l "$OUT"
