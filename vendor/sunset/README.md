# sunset, with changes of ours

The SSH library [sunset](https://github.com/mkj/sunset) by Matt Johnston and contributors, license 0BSD (`LICENSE`).

- Upstream: revision `bf8dd1f0691a7ad489532121f7dec6150a1313ef` (after 0.6.0): `src`, `sshwire-derive`, `Cargo.toml`, `LICENSE`, `changelog.md`.
  Not here: `async`, `stdasync`, `sftp`, `demo`, `fuzz`, `docs`, `testing`, `Cargo.lock`, `rust-toolchain.toml`, and its own `README.md`.
- The first commit of this folder is upstream unchanged; `changes.patch` is everything since then but `Cargo.toml` and this file, to be applied in a checkout of sunset with `git apply`.

## Changes
1. `Runner::set_channel_limits(window, max_packet)` and `Runner::grow_channel_window(&chan, window)`: how much the other side may send before
   it has to wait. It was 1000 bytes always, which held file transfers at 7 MB/s. The defaults are the same as before. (`runner.rs`, `channel.rs`, `traffic.rs`)
2. Fault: when a packet had been read, its header was given back to the window with the data, 14 bytes too many each time, so the window grew
   without end. (`traffic.rs`: `channel_data_start`)
3. Fault: for the renewal of the keys every packet sent counted as the whole free output buffer. Now its own length counts. (`encrypt.rs`)
4. `chacha/`, a crate of its own: ChaCha20 four blocks at a time, NEON on aarch64, plain Rust elsewhere. The crate `chacha20` reads and writes single
   bytes on targets with `strict-align`, such as `aarch64-unknown-none`: 7.9 ns a byte on a Raspberry Pi 4, this one 4.6. (`ssh_chapoly.rs`)
5. `Cargo.toml`: without the members that aren't here, and with `chacha`.
6. Fault: a channel that the other side refuses to open never counted as closed, so whoever waited for it waited for ever. (`channel.rs`)

## A newer revision
Copy the files named above over these, `git apply --directory=vendor/sunset vendor/sunset/changes.patch`, do `Cargo.toml` by hand, make the patch anew
(`git diff --relative=vendor/sunset COMMIT_OF_THE_COPY -- vendor/sunset/src vendor/sunset/chacha`), then:

    cargo test --manifest-path vendor/sunset/Cargo.toml --workspace --features std --target-dir target/vendor
    scripts/ssh_test.py
