//! Cartridges full of nonsense, much of it aimed at the chips, and states that are damaged: nothing may panic, and a state has to go on as its machine did.
//! `ROUNDS=100 SEED=7 cargo test --release -p flyback-megadrive --test nonsense` tries more.

use flyback_megadrive::MegaDrive;
use flyback_megadrive::pad::Device;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}

/// What is said of the memory that is kept: none, a battery's in both lanes or one, an EEPROM, and nonsense.
const KEPT: [&[u8]; 5] = [b"            ", &[b'R', b'A', 0xE0, 0x20, 0, 0x20, 0, 0, 0, 0x20, 0xFF, 0xFF], &[b'R', b'A', 0xF8, 0x20, 0, 0x20, 0, 1, 0, 0x20, 0x3F, 0xFF], &[b'R', b'A', 0xE8, 0x40, 0, 0x20, 0, 1, 0, 0x20, 0, 1], &[b'R', b'A', 0xFF, 0xFF, 0, 0x3F, 0xFF, 0xFF, 0, 0x20, 0, 0]];

fn cartridge(random: &mut Random, kind: usize) -> Vec<u8> {
    let size = [0x4000, 0x2_0000, 0x18_0000, 0x22_0000, 0x50_0000][random.next() as usize % 5];
    let mut rom: Vec<u8> = Vec::with_capacity(size + 16);
    while rom.len() < size {
        let (n, port) = (random.next(), random.next());
        let port = [0xC0_0000 + port % 0x20, 0xC0_0004, 0xA1_0000 + port % 0x20, 0xA1_1100 + port % 2 * 0x100, 0xA1_30F0 + port % 16, 0xA0_0000 + port % 0x8000, 0x20_0000 + port % 0x1_0000, 0xFF_0000 + port % 0x1_0000][port as usize >> 20 & 7];
        let [v, w] = [(n >> 8) as u16, random.next() as u16];
        // To the picture's chip: a register, or an order for its memory with or without a transfer.
        let v = if port & !0xF == 0xC0_0000 && n & 0x10 != 0 { 0x8000 | v & 0x1FFF } else { v };
        let words: &[u16] = match n % 8 {
            0..=2 => &[0x33FC, v, (port >> 16) as u16, port as u16 & !1],
            3 => &[0x23FC, v, w, (port >> 16) as u16, port as u16 & !1],
            4 => &[0x13FC, v & 0xFF, (port >> 16) as u16, port as u16],
            5 => &[0x3039, (port >> 16) as u16, port as u16 & !1],
            // move.w #v,sr with interrupts
            6 => &[0x46FC, 0x2000 | v & 0x700],
            _ => &[v, w],
        };
        rom.extend(words.iter().flat_map(|w| w.to_be_bytes()));
    }
    rom.truncate(size);
    for vector in rom[..0x100].as_chunks_mut::<4>().0 {
        *vector = ((random.next() % size as u32) & !1).to_be_bytes();
    }
    rom[..4].copy_from_slice(&0x00FF_FE00u32.to_be_bytes());
    rom[0x100..0x200].fill(b' ');
    rom[0x100..0x104].copy_from_slice(b"SEGA");
    rom[0x1B0..0x1BC].copy_from_slice(KEPT[kind]);
    rom[0x1F0] = b"JUE"[random.next() as usize % 3];
    rom
}

#[test]
fn nothing_panics() {
    let number = |name: &str, usual| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(usual);
    let mut random = Random(0x9E37_79B9_7F4A_7C15 ^ number("SEED", 1));
    for round in 0..number("ROUNDS", 4) {
        for kind in 0..KEPT.len() {
            let rom = cartridge(&mut random, kind);
            let mut machine = MegaDrive::new(&rom, None).unwrap_or_else(|e| panic!("{round} {kind}: {e}"));
            let run = |machine: &mut MegaDrive, pictures: u32| {
                let mut sound = Vec::new();
                for n in 0..pictures {
                    machine.hold([Device::Six((n as u16 * 0x357) & 0xFFF), Device::Three(0x55)]);
                    machine.run_picture(&mut sound);
                }
                let colours = (0..machine.region().height()).fold(0u32, |all, y| machine.line(y).0.iter().fold(all, |all, c| all.rotate_left(5) ^ c));
                (sound, colours)
            };
            for _ in 0..6 {
                run(&mut machine, 3);
                // The processor stops soon: on from somewhere else.
                (machine.cpu.stopped, machine.cpu.halted, machine.cpu.pc) = (false, false, random.next() & 0xFF_FFFE);
            }
            let state = machine.save();
            let mut other = machine.restored(&state).expect("its own state");
            assert!(other.save() == state, "{round} {kind}");
            assert!(run(&mut machine, 2) == run(&mut other, 2), "{round} {kind}");
            assert!(machine.save() == other.save(), "{round} {kind}");
            for _ in 0..12 {
                let mut bad = state.clone();
                for _ in 0..1 + random.next() % 40 {
                    let most = if random.next() & 1 == 0 { bad.len() } else { 4096.min(bad.len()) };
                    let at = random.next() as usize % most;
                    bad[at] = random.next() as u8;
                }
                // The chip with the picture, the sound and what lies behind the memories are at the end.
                if random.next() & 1 == 0 {
                    let at = bad.len() - 1 - random.next() as usize % 4096.min(bad.len());
                    bad[at] = random.next() as u8;
                }
                if random.next().is_multiple_of(8) {
                    bad.truncate(random.next() as usize % bad.len());
                }
                if let Some(mut machine) = machine.restored(&bad) {
                    run(&mut machine, 2);
                }
            }
        }
    }
}
