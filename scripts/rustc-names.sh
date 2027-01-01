#!/bin/sh
# Stands before rustc (RUSTC_WRAPPER): the names of functions depend on what cargo gives as `metadata`, and that on the folder of the checkout, the
# target and the settings. With the name of the crate instead a profile (scripts/profile.sh) fits wherever a kernel is built. Other people's crates with
# their version, as there may be two of them; ours without, or no profile would outlive a release.
rustc=$1
shift
n=$#
while [ "$n" -gt 0 ]; do
    arg=$1
    shift
    case "$arg" in
        # The kernel's program is only a frame, but its level is that of the link step for all crates (crates/kernel/src/program.rs).
        opt-level=*) [ "${CARGO_BIN_NAME-}" != luneo-beam-kernel ] || arg=opt-level=3 ;;
        metadata=*)
            case "${CARGO_MANIFEST_DIR-}" in
                "") ;;
                */registry/src/*) arg="metadata=$CARGO_PKG_NAME-$CARGO_PKG_VERSION" ;;
                *) arg="metadata=$CARGO_PKG_NAME${CARGO_BIN_NAME:+-program}" ;;
            esac ;;
        # Only what computes a picture of a game works with the profile. In the shell and the kernel it makes 180 KB more of code that nobody waits for,
        # and Ringlet, which is built for size, takes 18 % longer on the Pi with it.
        -Cprofile-use=*)
            case "${CARGO_PKG_NAME-}" in
                badline-core | luneo-beam-a500 | luneo-beam-emu | luneo-beam-jit | luneo-beam-neogeo | luneo-beam-nes | luneo-beam-opl3 | luneo-beam-pc | luneo-beam-pc486 | luneo-beam-proto | luneo-beam-snes | luneo-beam-tune | luneo-beam-ym2610 | luneo-beam-z80) ;;
                *) arg= ;;
            esac ;;
    esac
    [ -z "$arg" ] || set -- "$@" "$arg"
    n=$((n - 1))
done
exec "$rustc" "$@"
