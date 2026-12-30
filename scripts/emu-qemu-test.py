#!/usr/bin/env python3
"""Runs the scenarios of crates/emu-check on the Pi's kind of processor, bare metal in QEMU: picture, sound and memory of the
emulators must be those of the originals (crates/emu-check/expected.txt).

Arguments: names of single scenarios. QEMU computes floating point as the processor does, but shows nothing of its caches or speed.
"""
import concurrent.futures
import os
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = "aarch64-unknown-none"
TIMEOUT = 300


def build():
    flags = f"-C target-cpu=cortex-a72 -C target-feature=-strict-align --remap-path-prefix={pathlib.Path.home()}=/home/user"
    subprocess.run(["cargo", "build", "--quiet", "--release", "--locked", "--manifest-path", ROOT / "crates/emu-check/bare/Cargo.toml",
                    "--target-dir", ROOT / "target", "--target", TARGET], check=True,
                   env=os.environ | {"CARGO_TARGET_AARCH64_UNKNOWN_NONE_RUSTFLAGS": flags})
    return ROOT / f"target/{TARGET}/release/luneo-beam-emu-check-bare"


def run(kernel, number):
    # The number of the scenario goes where the kernel looks for it (WHICH in main.rs).
    qemu = subprocess.run(["qemu-system-aarch64", "-M", "virt", "-cpu", "cortex-a72", "-m", "512", "-display", "none", "-monitor", "none",
                           "-serial", "stdio", "-nic", "none", "-kernel", kernel, "-device", f"loader,addr=0x401ff000,data={number},data-len=4"],
                          stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=TIMEOUT)
    return qemu.stdout.decode(errors="replace").strip()


def main():
    expected = (ROOT / "crates/emu-check/expected.txt").read_text().splitlines()
    names = [line.split()[0] for line in expected]
    if unknown := set(sys.argv[1:]) - set(names):
        sys.exit(f"no scenario {', '.join(unknown)}; there are {', '.join(names)}")
    wanted = [i for i, name in enumerate(names) if name in (sys.argv[1:] or names)]
    kernel = build()
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        results = list(pool.map(lambda i: run(kernel, i), wanted))
    failed = 0
    for i, result in zip(wanted, results):
        right = result == expected[i]
        failed += not right
        print(f"{'ok    ' if right else 'FAILED'} {result}" + ("" if right else f"\n       expected {expected[i]}"))
    sys.exit(f"{failed} of {len(wanted)} scenarios differ from the original" if failed else 0)


if __name__ == "__main__":
    main()
