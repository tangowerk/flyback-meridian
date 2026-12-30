//! Packs the two ROMs of `bios/` to less than half: what the kernel weighs goes over the network and to the card with every update.

use std::{env, fs, path::Path};

fn main() {
    for name in ["bios.bin", "vgabios.bin"] {
        let from = Path::new("bios").join(name);
        println!("cargo::rerun-if-changed={}", from.display());
        let rom = fs::read(&from).expect("a ROM");
        fs::write(Path::new(&env::var_os("OUT_DIR").expect("cargo sets it")).join(name), lz4_flex::block::compress(&rom)).expect("room for it");
    }
}
