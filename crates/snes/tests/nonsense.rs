//! Cartridges full of nonsense, one for each chip that there is, and states that are damaged: nothing may panic, and a state has to go on as its machine did.

use luneo_beam_snes::Snes;
use luneo_beam_snes::pad::Device;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}

/// Mode, chip, and the byte in front of the header.
const KINDS: [(u8, u8, u8); 15] =
    [(0x20, 2, 0), (0x21, 2, 0), (0x25, 2, 0), (0x20, 5, 0), (0x30, 3, 0), (0x21, 5, 0), (0x20, 0x15, 0), (0x20, 0x25, 0), (0x23, 0x35, 0), (0x22, 0x45, 0), (0x25, 0x55, 0), (0x3A, 0xF9, 0), (0x20, 0xF6, 1), (0x20, 0xF3, 0x10), (0x20, 0xE3, 0)];

fn cartridge(random: &mut Random, (mode, chip, sub): (u8, u8, u8)) -> Vec<u8> {
    let size = [0x8_0000, 0x10_0000, 0x18_0000][random.next() as usize % 3];
    // Much of it goes to registers, those of the chips, too.
    let mut rom: Vec<u8> = Vec::with_capacity(size + 8);
    while rom.len() < size {
        let (n, port) = (random.next(), random.next());
        let port = [0x2100 + port % 0x84, 0x4200 + port % 0x10, 0x4300 + port % 0x80, 0x2200 + port % 0x110, 0x3000 + port % 0x40, 0x4800 + port % 0x43, 0x7F40 + port % 0xC0, 0x6000 + port % 0x2000][port as usize >> 20 & 7] as u16;
        match n % 4 {
            0 => rom.extend([0xA9, (n >> 8) as u8, 0x8D, port as u8, (port >> 8) as u8]),
            1 => rom.extend([0xAD, port as u8, (port >> 8) as u8]),
            2 => rom.extend([0xA2, (n >> 8) as u8, 0x9D, port as u8, (port >> 8) as u8]),
            _ => rom.extend((n >> 8).to_le_bytes()),
        }
    }
    rom.truncate(size);
    let at = if mode & 15 == 0 || mode & 15 == 2 || mode & 15 == 3 { 0x7FC0 } else { 0xFFC0 };
    rom[at - 1] = sub;
    rom[at..at + 21].copy_from_slice(b"A GAME OF OUR OWN    ");
    rom[at + 0x15..at + 0x1A].copy_from_slice(&[mode, chip, 9, 1 + random.next() as u8 % 7, random.next() as u8 % 3]);
    rom[at + 0x1C..at + 0x20].copy_from_slice(&[0xCB, 0xED, 0x34, 0x12]);
    rom[at + 0x3C..at + 0x3E].copy_from_slice(&[0x00, 0x80]);
    rom[at & !0x7FFF] = 0x78;
    rom
}

#[test]
fn nothing_panics() {
    let (rounds, seed) = (std::env::var("ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(4), std::env::var("SEED").ok().and_then(|n| n.parse().ok()).unwrap_or(1));
    let mut random = Random(0x9E37_79B9_7F4A_7C15 ^ seed);
    for round in 0..rounds {
        for kind in KINDS {
            let rom = cartridge(&mut random, kind);
            let Ok(mut snes) = Snes::new(&rom, None) else {
                assert_eq!(kind.1, 0xE3);
                continue;
            };
            // For those that want a program.
            for size in [8192, 53248] {
                snes.set_program(&(0..size).map(|_| random.next() as u8).collect::<Vec<_>>());
            }
            let run = |snes: &mut Snes, pictures: u32| {
                let mut sound = Vec::new();
                for n in 0..pictures {
                    snes.hold([Device::Pad(n as u16 * 0x1357), Device::Pad(0)]);
                    snes.run_picture(&mut sound);
                }
                sound
            };
            for _ in 0..6 {
                run(&mut snes, 3);
                // The processor stops soon: on from somewhere else.
                snes.cpu.stopped = false;
                (snes.cpu.pb, snes.cpu.pc) = (random.next() as u8, random.next() as u16 | 0x8000);
            }
            let state = snes.save();
            let mut other = snes.restored(&state).expect("its own state");
            assert!(other.save() == state, "{round} {kind:x?}");
            assert!(run(&mut snes, 2) == run(&mut other, 2), "{round} {kind:x?}");
            assert!(snes.save() == other.save(), "{round} {kind:x?}");
            for _ in 0..12 {
                let mut bad = state.clone();
                for _ in 0..1 + random.next() % 40 {
                    // The large memories are at the end or in the middle: as often in the first part, where the rest is.
                    let most = if random.next() & 1 == 0 { bad.len() } else { 4096.min(bad.len()) };
                    let at = random.next() as usize % most;
                    bad[at] = random.next() as u8;
                }
                if random.next().is_multiple_of(8) {
                    bad.truncate(random.next() as usize % bad.len());
                }
                if let Some(mut snes) = snes.restored(&bad) {
                    run(&mut snes, 2);
                }
            }
        }
    }
}
