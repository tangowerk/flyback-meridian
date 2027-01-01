//! Both processors against what the documents say: how long each instruction takes, and arithmetic against an arithmetic of its own. Every cycle of every instruction was compared with
//! public tests, too: examples/singles.rs.

use luneo_beam_snes::cpu::{Bus, Cause, Cpu};
use luneo_beam_snes::spc::Spc;

struct Ram {
    bytes: Vec<u8>,
    cycles: u32,
}

impl Ram {
    fn new() -> Ram {
        Ram { bytes: vec![0; 1 << 24], cycles: 0 }
    }

    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.bytes[at..at + bytes.len()].copy_from_slice(bytes);
    }
}

impl Bus for Ram {
    fn read(&mut self, at: u32) -> u8 {
        self.cycles += 1;
        self.bytes[at as usize & 0xFF_FFFF]
    }

    fn write(&mut self, at: u32, value: u8) {
        self.cycles += 1;
        self.bytes[at as usize & 0xFF_FFFF] = value;
    }

    fn idle(&mut self) {
        self.cycles += 1;
    }
}

/// 65C816: cycles in the new mode with 8 bits for everything, D at the start of a page and no page crossed.
#[rustfmt::skip]
const MAIN: [u8; 256] = [
    8, 6, 8, 4, 5, 3, 5, 6, 3, 2, 2, 4, 6, 4, 6, 5,
    2, 5, 5, 7, 5, 4, 6, 6, 2, 4, 2, 2, 6, 4, 7, 5,
    6, 6, 8, 4, 3, 3, 5, 6, 4, 2, 2, 5, 4, 4, 6, 5,
    2, 5, 5, 7, 4, 4, 6, 6, 2, 4, 2, 2, 4, 4, 7, 5,
    7, 6, 2, 4, 7, 3, 5, 6, 3, 2, 2, 3, 3, 4, 6, 5,
    2, 5, 5, 7, 7, 4, 6, 6, 2, 4, 3, 2, 4, 4, 7, 5,
    6, 6, 6, 4, 3, 3, 5, 6, 4, 2, 2, 6, 5, 4, 6, 5,
    2, 5, 5, 7, 4, 4, 6, 6, 2, 4, 4, 2, 6, 4, 7, 5,
    2, 6, 4, 4, 3, 3, 3, 6, 2, 2, 2, 3, 4, 4, 4, 5,
    2, 6, 5, 7, 4, 4, 4, 6, 2, 5, 2, 2, 4, 5, 5, 5,
    2, 6, 2, 4, 3, 3, 3, 6, 2, 2, 2, 4, 4, 4, 4, 5,
    2, 5, 5, 7, 4, 4, 4, 6, 2, 4, 2, 2, 4, 4, 4, 5,
    2, 6, 3, 4, 3, 3, 5, 6, 2, 2, 2, 3, 4, 4, 6, 5,
    2, 5, 5, 7, 6, 4, 6, 6, 2, 4, 3, 3, 6, 4, 7, 5,
    2, 6, 3, 4, 3, 3, 5, 6, 2, 2, 2, 3, 4, 4, 6, 5,
    2, 5, 5, 7, 5, 4, 6, 6, 2, 4, 4, 2, 8, 4, 7, 5,
];

/// With 16 bits for the accumulator and memory: 1 more for what reads or writes, 2 for what does both.
fn wide_memory(op: u8) -> u32 {
    let (row, column) = (op >> 4, op & 15);
    match op {
        0x04 | 0x0C | 0x14 | 0x1C => 2,
        0x24 | 0x2C | 0x34 | 0x3C | 0x64 | 0x74 | 0x9C | 0x9E | 0x48 | 0x68 | 0x89 => 1,
        _ if matches!(column, 1 | 3 | 5 | 7 | 9 | 13 | 15) && (column != 9 || row & 1 != 0 || row != 8) || op & 0x1F == 0x12 => 1,
        _ if matches!(column, 6 | 14) && !(8..12).contains(&row) => 2,
        _ => 0,
    }
}

/// And for X and Y: also for an address with one of them, which then has no short way any more.
fn wide_index(op: u8) -> u32 {
    match op {
        0xA0 | 0xA2 | 0xA4 | 0xA6 | 0xAC | 0xAE | 0xB4 | 0xB6 | 0x84 | 0x86 | 0x8C | 0x8E | 0x94 | 0x96 | 0xC0 | 0xC4 | 0xCC | 0xE0 | 0xE4 | 0xEC | 0x5A | 0x7A | 0xDA | 0xFA => 1,
        0xBC | 0xBE => 2,
        0x3C => 1,
        0x91 | 0x99 | 0x9D => 0,
        _ if op & 0x10 != 0 && matches!(op & 15, 1 | 9 | 13) => 1,
        _ => 0,
    }
}

/// What has an address in the page of D: one more if that doesn't start with 00.
fn in_page(op: u8) -> bool {
    match op & 15 {
        1 | 5 | 6 | 7 => true,
        2 => op & 0x10 != 0,
        4 => !matches!(op, 0x44 | 0x54 | 0xF4),
        _ => false,
    }
}

#[test]
fn main_cycles() {
    let mut ram = Ram::new();
    for op in 0..=255u8 {
        for how in 0..8 {
            let (m, xb, off) = (how & 1 == 0, how & 2 == 0, how & 4 != 0);
            let mut cpu = Cpu { pc: 0x1000, s: 0x1F0, d: if off { 1 } else { 0 }, e: false, a: 0, x: 0, y: 0, db: 0, pb: 0, ..Cpu::default() };
            (cpu.m, cpu.xb) = (m, xb);
            ram.put(0x1000, &[op, 0x10, 0x20, 0]);
            ram.cycles = 0;
            cpu.step(&mut ram);
            let more = if m { 0 } else { wide_memory(op) } + if xb { 0 } else { wide_index(op) } + (off && in_page(op)) as u32;
            // Nothing is set: these branches are taken.
            let taken = matches!(op, 0x10 | 0x50 | 0x80 | 0x90 | 0xD0) as u32;
            assert_eq!(ram.cycles, MAIN[op as usize] as u32 + more + taken, "{op:02x}, m {m}, x {xb}, d {off}");
        }
    }
}

fn adds(cpu: &mut Cpu, ram: &mut Ram, op: u8, a: u16, b: u16) -> (u16, bool) {
    ram.put(0x1000, &[op, b as u8, (b >> 8) as u8]);
    (cpu.pc, cpu.a) = (0x1000, a);
    cpu.step(ram);
    (cpu.a, cpu.c)
}

#[test]
fn main_arithmetic() {
    let mut ram = Ram::new();
    let mut cpu = Cpu { s: 0x1F0, ..Cpu::default() };
    (cpu.e, cpu.m, cpu.dec) = (false, true, false);
    for a in 0..256u16 {
        for b in 0..256u16 {
            for carry in [false, true] {
                cpu.c = carry;
                let all = a + b + carry as u16;
                // The upper half of A stays what it is.
                assert_eq!(adds(&mut cpu, &mut ram, 0x69, 0x5500 | a, b), (0x5500 | all & 0xFF, all > 0xFF));
                let signed = a as u8 as i8 as i16 + b as u8 as i8 as i16 + carry as i16;
                assert_eq!((cpu.z, cpu.n, cpu.v), (all & 0xFF == 0, all & 0x80 != 0, !(-128..128).contains(&signed)));
                cpu.c = carry;
                let all = a as i16 - b as i16 - !carry as i16;
                assert_eq!(adds(&mut cpu, &mut ram, 0xE9, a, b), (all as u16 & 0xFF, all >= 0));
                let signed = a as u8 as i8 as i16 - b as u8 as i8 as i16 - !carry as i16;
                assert_eq!(cpu.v, !(-128..128).contains(&signed));
            }
        }
    }
    // Decimal, with four digits.
    (cpu.m, cpu.dec) = (false, true);
    let digits = |n: u32| (0..4).fold(0, |all, i| all | (n / 10u32.pow(i) % 10) << (i * 4)) as u16;
    for a in (0..10_000).step_by(37) {
        for b in (0..10_000).step_by(41) {
            for carry in [0, 1] {
                cpu.c = carry != 0;
                assert_eq!(adds(&mut cpu, &mut ram, 0x69, digits(a), digits(b)), (digits((a + b + carry) % 10_000), a + b + carry > 9999), "{a} + {b}");
                cpu.c = carry != 0;
                let less = b + 1 - carry;
                assert_eq!(adds(&mut cpu, &mut ram, 0xE9, digits(a), digits(b)), (digits((a + 10_000 - less) % 10_000), a >= less), "{a} - {b}");
            }
        }
    }
}

#[test]
fn main_interrupts() {
    let mut ram = Ram::new();
    ram.put(0xFFEA, &[0x00, 0x30]);
    ram.put(0xFFFA, &[0x00, 0x40]);
    let mut cpu = Cpu { pc: 0x1234, pb: 0x56, s: 0x1FF, ..Cpu::default() };
    (cpu.e, cpu.dec, cpu.c) = (false, true, true);
    cpu.interrupt(&mut ram, Cause::Nmi);
    assert_eq!((cpu.pc, cpu.pb, cpu.s, cpu.i, cpu.dec), (0x3000, 0, 0x1FB, true, false));
    assert_eq!(ram.bytes[0x1FC..0x200], [0x09, 0x34, 0x12, 0x56]);
    ram.put(0x3000, &[0x40]);
    cpu.step(&mut ram);
    assert_eq!((cpu.pc, cpu.pb, cpu.s, cpu.c, cpu.dec), (0x1234, 0x56, 0x1FF, true, true));
    // As the old processor: another place, and no bank on the stack.
    let mut old = Cpu { pc: 0x1234, s: 0x101, ..Cpu::default() };
    old.e = true;
    old.interrupt(&mut ram, Cause::Nmi);
    assert_eq!((old.pc, old.s), (0x4000, 0x1FE));
}

#[test]
fn main_moves_blocks() {
    let mut ram = Ram::new();
    ram.put(0x12_0000, &[1, 2, 3, 4]);
    // To bank 34 from bank 12.
    ram.put(0x1000, &[0x54, 0x34, 0x12]);
    let mut cpu = Cpu { pc: 0x1000, a: 3, x: 0, y: 0xFFFE, ..Cpu::default() };
    (cpu.e, cpu.m, cpu.xb) = (false, false, false);
    (0..4).for_each(|_| cpu.step(&mut ram));
    assert_eq!((cpu.pc, cpu.a, cpu.x, cpu.y, cpu.db), (0x1003, 0xFFFF, 4, 2, 0x34));
    assert_eq!((ram.bytes[0x34_FFFF], ram.bytes[0x34_0000], ram.bytes[0x35_0000], ram.cycles), (2, 3, 0, 28));
}

/// SPC700: cycles, branches that aren't taken.
#[rustfmt::skip]
const SOUND: [u8; 256] = [
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 5, 4, 5, 4, 6, 8,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 6, 5, 2, 2, 4, 6,
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 5, 4, 5, 4, 5, 4,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 6, 5, 2, 2, 3, 8,
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 4, 4, 5, 4, 6, 6,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 4, 5, 2, 2, 4, 3,
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 4, 4, 5, 4, 5, 5,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 5, 5, 2, 2, 3, 6,
    2, 8, 4, 5, 3, 4, 3, 6, 2, 6, 5, 4, 5, 2, 4, 5,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 5, 5, 2, 2, 12, 5,
    3, 8, 4, 5, 3, 4, 3, 6, 2, 6, 4, 4, 5, 2, 4, 4,
    2, 8, 4, 5, 4, 5, 5, 6, 5, 5, 5, 5, 2, 2, 3, 4,
    3, 8, 4, 5, 4, 5, 4, 7, 2, 5, 6, 4, 5, 2, 4, 9,
    2, 8, 4, 5, 5, 6, 6, 7, 4, 5, 5, 5, 2, 2, 6, 3,
    2, 8, 4, 5, 3, 4, 3, 6, 2, 4, 5, 3, 4, 3, 4, 3,
    2, 8, 4, 5, 4, 5, 5, 6, 3, 4, 5, 4, 2, 2, 4, 3,
];

#[test]
fn sound_cycles() {
    let mut ram = Ram::new();
    for op in (0..=255u8).filter(|op| !matches!(op, 0xEF | 0xFF)) {
        let mut spc = Spc { pc: 0x1000, sp: 0xE0, ..Spc::default() };
        ram.bytes[..0x2000].fill(0);
        ram.put(0x1000, &[op, 0x10, 0x20]);
        ram.cycles = 0;
        spc.step(&mut ram);
        // BPL, BVC, BCC and BNE are taken, a bit that isn't set, and what counts down from 0.
        let taken = matches!(op, 0x10 | 0x50 | 0x90 | 0xD0 | 0x6E | 0xFE) || op & 0x1F == 0x13;
        assert_eq!(ram.cycles, SOUND[op as usize] as u32 + if taken { 2 } else { 0 }, "{op:02x}");
    }
}

#[test]
fn sound_arithmetic() {
    let mut ram = Ram::new();
    let mut run = |spc: &mut Spc, op: &[u8]| {
        ram.put(0x1000, op);
        spc.pc = 0x1000;
        spc.step(&mut ram);
    };
    for a in 0..256u16 {
        for b in 0..256u16 {
            let mut spc = Spc { a: a as u8, y: b as u8, ..Spc::default() };
            run(&mut spc, &[0xCF]);
            // The flags are of Y alone.
            assert_eq!((spc.a, spc.y, spc.z), ((a * b) as u8, ((a * b) >> 8) as u8, a * b < 256));
            let mut spc = Spc { a: a as u8, ..Spc::default() };
            run(&mut spc, &[0x88, b as u8]);
            assert_eq!((spc.a, spc.c, spc.h), ((a + b) as u8, a + b > 255, (a & 15) + (b & 15) > 15));
            let all = a << 8 | b;
            for x in [1, 3, 0x40, 0x81, 0xFF] {
                if (a as u8) < x {
                    let mut spc = Spc { y: a as u8, a: b as u8, x, ..Spc::default() };
                    run(&mut spc, &[0x9E]);
                    assert_eq!((spc.a, spc.y, spc.v), ((all / x as u16) as u8, (all % x as u16) as u8, false));
                }
            }
        }
    }
    // Decimal: what is right after adding.
    for a in 0..100u8 {
        for b in 0..100u8 {
            let packed = |n: u8| ((n / 10) << 4) | (n % 10);
            let mut spc = Spc { a: packed(a), ..Spc::default() };
            run(&mut spc, &[0x88, packed(b)]);
            run(&mut spc, &[0xDF]);
            assert_eq!((spc.a, spc.c), (packed((a + b) % 100), a + b > 99), "{a} + {b}");
        }
    }
}
