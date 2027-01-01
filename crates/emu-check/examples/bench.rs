//! ROMs, games and songs of our own that need the most time, as files for scripts/bench.py: bench FOLDER
use flyback_emu_check::{Model, A2600_HEAVY, A2600_PROBE, DOS, KERNAL, LAG, NES_LAG, amiga, megadrive, snes, songs, spectrum};

fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder"));
    let write = |name: &str, data: &[u8]| {
        let file = folder.join(name);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("made");
        std::fs::write(file, data).expect("written");
    };
    let letters: Vec<u8> = (0..0x1000u32).map(|i| ((i / 8 + 1).wrapping_mul(0x9e37_79b1) >> (i % 8 * 3)) as u8).collect();
    for (name, data) in [("basic.rom", &[0; 0x2000][..]), ("kernal.rom", KERNAL), ("chargen.rom", &letters), ("dos1541.rom", DOS)] {
        write(&format!("roms/c64/{name}"), data);
    }
    write("roms/amiga/free.rom", &amiga::rom());
    write("games/c64/heavy.prg", include_bytes!("../c64/heavy.prg"));
    write("games/amiga/heavy.adf", &amiga::disk(amiga::Kind::Heavy));
    write("games/nes/heavy.nes", include_bytes!("../nes/heavy.nes"));
    write("games/a2600/heavy.a26", A2600_HEAVY);
    write("games/a2600/probe.a26", A2600_PROBE);
    write("roms/spectrum/48.rom", &spectrum::rom(Model::K48));
    write("roms/spectrum/128.rom", &spectrum::rom(Model::K128));
    write("games/spectrum/heavy.z80", &spectrum::z80(Model::K128, spectrum::HEAVY));
    write("games/spectrum/probe.z80", &spectrum::z80(Model::K128, spectrum::PROBE));
    write("games/megadrive/heavy.md", &megadrive::heavy(b"U  "));
    write("games/megadrive/heavy50.md", &megadrive::heavy(b"E  "));
    write("games/snes/heavy.sfc", &snes::heavy());
    write("games/snes/plain.sfc", &snes::probe(false));
    write("games/snes/ground.sfc", &snes::ground());
    write("games/snes/second.sfc", &snes::second());
    write("games/snes/drawn.sfc", &snes::drawn());
    // How long a button takes to be seen.
    write("games/c64/lag.prg", LAG);
    write("games/amiga/lag.adf", &amiga::lag());
    write("games/nes/lag.nes", NES_LAG);
    let mut disk = include_bytes!("../pc/heavy.bin").to_vec();
    disk.resize(1 << 20, 0);
    write("games/pc/heavy.img", &disk);
    // What games of 32 bits do most, in protected mode.
    let mut disk = include_bytes!("../../pc/tests/heavy.bin").to_vec();
    disk.resize(1 << 20, 0);
    write("games/pc/heavy32.img", &disk);
    let (_, song) = songs::all().pop().expect("songs");
    write("music/heavy.xm", &song);
}
