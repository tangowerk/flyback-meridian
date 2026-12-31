# ring, with changes of ours

The cryptography library [ring](https://github.com/briansmith/ring) by Brian Smith and contributors, with parts of BoringSSL; licenses Apache-2.0 and ISC (`LICENSE`,
`LICENSE-BoringSSL`, `LICENSE-other-bits`, `src/polyfill/once_cell`, `third_party/fiat/LICENSE`).

- Upstream: the crate 0.17.14 from crates.io. Here are only the files that aarch64 needs, with the Perl scripts that its assembler code (`pregenerated`) was made by.
- The first commit of this folder is upstream unchanged; `changes.patch` is everything since then but this file.
- Only `crates/https` takes it, for `aarch64-unknown-none`. Tests on a PC use the same version from crates.io (`crates/tls`).

## Changes
1. `build.rs`: a target without an operating system gets the assembler code as well; without it the crate can't be linked there. For such a target the C code is compiled
   without the headers of a C library and without a stack protector.
2. `Cargo.toml`: without the tests, which aren't here, and without a remark of newer compilers.

ring looks for the processor's instructions for AES, SHA-2 and long products only when it is compiled if there is no operating system. The Pi 4 has none, so `scripts/apps.sh`
switches them off, and `crates/https` doesn't compile if they are on.

## A newer version
Copy the same files over these, `git apply --directory=vendor/ring vendor/ring/changes.patch`, make the patch anew (`git diff --relative=vendor/ring COMMIT_OF_THE_COPY -- vendor/ring`,
without this file and the patch itself), then what `docs/https.md` says under "Changing a version".
