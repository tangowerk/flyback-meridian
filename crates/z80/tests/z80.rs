//! What it does was compared with 1.6 million published cases (`examples/vectors.rs`), which are too many for here: a sum over cases made here
//! says whether it still does the same. And interrupts, which those cases don't have.

use flyback_z80::{Bus, Z80};

struct Memory(Vec<u8>, u64);

impl Bus for Memory {
    fn read(&mut self, at: u16) -> u8 {
        self.0[at as usize]
    }
    fn write(&mut self, at: u16, value: u8) {
        self.0[at as usize] = value;
        self.note(at as u64 | (value as u64) << 16);
    }
    fn input(&mut self, port: u16) -> u8 {
        self.note(port as u64 | 1 << 24);
        (port >> 3) as u8 ^ port as u8
    }
    fn output(&mut self, port: u16, value: u8) {
        self.note(port as u64 | (value as u64) << 16 | 1 << 25);
    }
}

impl Memory {
    fn note(&mut self, v: u64) {
        self.1 = (self.1 ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
    }
}

#[test]
fn every_instruction_as_it_was_compared() {
    let mut seed = 1u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 24) as u16
    };
    let mut memory = Memory((0..1 << 16).map(|_| random() as u8).collect(), 0);
    let prefixes: [&[u8]; 7] = [&[], &[0xCB], &[0xED], &[0xDD], &[0xFD], &[0xDD, 0xCB, 0x85], &[0xFD, 0xCB, 0x12]];
    for prefix in prefixes {
        for op in 0..=255u8 {
            for _ in 0..40 {
                let mut z80 = Z80 {
                    a: random() as u8, f: random() as u8, r: [0; 6].map(|_| random() as u8), ix: random(), iy: random(), sp: random(), pc: random(), i: random() as u8, refresh: random() as u8,
                    other: [0; 4].map(|_| random()), wz: random(), iff1: random() & 1 == 0, iff2: random() & 1 == 0, mode: 1, halted: false, after_ei: false, q: 0,
                };
                z80.q = if random() & 1 == 0 { z80.f } else { 0 };
                prefix.iter().chain([&op]).enumerate().for_each(|(i, b)| memory.0[z80.pc.wrapping_add(i as u16) as usize] = *b);
                assert_eq!(Z80::from_bytes(&z80.to_bytes()), z80);
                let clocks = z80.step(&mut memory);
                let words = [z80.ix, z80.iy, z80.sp, z80.pc, z80.wz, clocks as u16, z80.pair(0), z80.pair(2), z80.pair(4)];
                words.into_iter().chain(z80.other).for_each(|w| memory.note(w.into()));
                [z80.a, z80.f, z80.i, z80.refresh, z80.q, z80.mode, z80.iff1 as u8 | (z80.iff2 as u8) << 1 | (z80.halted as u8) << 2].into_iter().for_each(|b| memory.note(b.into()));
            }
        }
    }
    assert_eq!(memory.1, 15_897_321_989_114_979_369);
}

#[test]
fn interrupts() {
    let mut memory = Memory(vec![0; 1 << 16], 0);
    // IM 2; LD A, 12h; LD I, A; EI; NOP; HALT
    memory.0[..9].copy_from_slice(&[0xED, 0x5E, 0x3E, 0x12, 0xED, 0x47, 0xFB, 0x00, 0x76]);
    (memory.0[0x12FE], memory.0[0x12FF]) = (0x34, 0x56);
    let mut z80 = Z80 { sp: 0x8000, ..Z80::new() };
    assert_eq!(z80.interrupt(&mut memory, 0xFE), None);
    (0..4).for_each(|_| _ = z80.step(&mut memory));
    // One more instruction first.
    assert_eq!((z80.pc, z80.interrupt(&mut memory, 0xFE)), (7, None));
    (0..3).for_each(|_| _ = z80.step(&mut memory));
    assert!(z80.halted && z80.pc == 9);
    assert_eq!(z80.interrupt(&mut memory, 0xFE), Some(19));
    assert_eq!((z80.pc, z80.sp, &memory.0[0x7FFE..0x8000], z80.halted, z80.iff1), (0x5634, 0x7FFE, &[9, 0][..], false, false));
    z80.mode = 1;
    assert_eq!(z80.interrupt(&mut memory, 0), None);
    z80.iff2 = true;
    assert_eq!((z80.nmi(&mut memory), z80.pc, z80.iff1, z80.iff2), (11, 0x66, false, true));
    // RETN
    (memory.0[0x66], memory.0[0x67]) = (0xED, 0x45);
    z80.step(&mut memory);
    assert_eq!((z80.pc, z80.iff1, z80.interrupt(&mut memory, 0), z80.pc), (0x5634, true, Some(13), 0x38));
}

/// A bus that only counts.
struct Clock(Vec<u8>, u32);

impl Bus for Clock {
    fn read(&mut self, at: u16) -> u8 {
        self.1 += 3;
        self.0[at as usize]
    }
    fn write(&mut self, at: u16, value: u8) {
        self.1 += 3;
        self.0[at as usize] = value;
    }
    fn input(&mut self, _: u16) -> u8 {
        self.1 += 4;
        0xFF
    }
    fn output(&mut self, _: u16, _: u8) {
        self.1 += 4;
    }
    fn fetch(&mut self, at: u16) -> u8 {
        self.1 += 4;
        self.0[at as usize]
    }
    fn idle(&mut self, _: u16, clocks: u32) {
        self.1 += clocks;
    }
    fn halt(&mut self, _: u16) {
        self.1 += 4;
    }
}

/// Which address is on the lines in each clock is compared by `examples/vectors.rs`.
#[test]
fn the_bus_hears_of_every_clock() {
    let mut bus = Clock((0..1u32 << 16).map(|i| (i.wrapping_mul(0x9E37_79B1) >> 13) as u8).collect(), 0);
    let mut z80 = Z80 { mode: 2, ..Z80::new() };
    for i in 0..200_000u32 {
        let clocks = match i % 64 {
            0 => z80.interrupt(&mut bus, 0xFF).unwrap_or(0),
            32 => z80.nmi(&mut bus),
            _ => z80.step(&mut bus),
        };
        assert_eq!(std::mem::take(&mut bus.1), clocks, "{i}: {z80:X?}");
        bus.0[i as usize * 7 % (1 << 16)] = (i >> 3) as u8;
    }
}
