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
        metadata=*)
            case "${CARGO_MANIFEST_DIR-}" in
                "") ;;
                */registry/src/*) arg="metadata=$CARGO_PKG_NAME-$CARGO_PKG_VERSION" ;;
                *) arg="metadata=$CARGO_PKG_NAME" ;;
            esac ;;
        # Built for size, it takes 18 % longer on the Pi when the compiler works with a profile, whatever is in that.
        -Cprofile-use=*) [ "${CARGO_PKG_NAME-}" != luneo-beam-ringlet ] || arg= ;;
    esac
    [ -z "$arg" ] || set -- "$@" "$arg"
    n=$((n - 1))
done
exec "$rustc" "$@"
