//! The 6809 against its data sheet: the length of every instruction, and what each does to numbers and flags, said once more in another way.

use luneo_beam_vectrex::cpu::{Bus, Cpu, flag::*};

struct Flat {
    memory: Vec<u8>,
    cycles: u32,
    irq: bool,
    firq: bool,
}

impl Bus for Flat {
    fn read(&mut self, at: u16) -> u8 {
        self.cycles += 1;
        self.memory[at as usize]
    }

    fn write(&mut self, at: u16, v: u8) {
        self.cycles += 1;
        self.memory[at as usize] = v;
    }

    fn idle(&mut self) {
        self.cycles += 1;
    }

    fn irq(&mut self) -> bool {
        self.irq
    }

    fn firq(&mut self) -> bool {
        self.firq
    }
}

const CODE: u16 = 0x1000;

fn with(code: &[u8]) -> (Cpu, Flat) {
    let mut memory = vec![0x20; 0x1_0000];
    memory[CODE as usize..][..code.len()].copy_from_slice(code);
    for (i, to) in [0x3000u16, 0x3300, 0x3600, 0x3900, 0x3C00, 0x4000, 0x4300, 0x4600].into_iter().enumerate() {
        memory[0xFFF0 + 2 * i..][..2].copy_from_slice(&to.to_be_bytes());
    }
    let mut cpu = Cpu::default();
    (cpu.x, cpu.y, cpu.u, cpu.s, cpu.pc, cpu.dp, cpu.cc) = (0x5000, 0x5100, 0x5200, 0x5300, CODE, 0x54, I | F);
    (cpu, Flat { memory, cycles: 0, irq: false, firq: false })
}

fn cycles(code: &[u8], cc: u8) -> u32 {
    let (mut cpu, mut bus) = with(code);
    cpu.cc = cc;
    cpu.step(&mut bus);
    bus.cycles
}

/// The table at the end of the data sheet.
#[test]
fn lengths() {
    let mut wrong = Vec::new();
    let mut check = |code: &[u8], wanted: u32| {
        let is = cycles(code, I | F);
        if is != wanted {
            wrong.push(format!("{code:02x?} takes {is}, not {wanted}"));
        }
    };
    // One operand in memory: direct, indexed, extended; TST and JMP are others.
    for op in [0, 3, 4, 6, 7, 8, 9, 10, 12, 13, 15] {
        check(&[op, 0], 6);
        check(&[0x60 | op, 0x84], 6);
        check(&[0x70 | op, 0x50, 0], 7);
        check(&[0x40 | op], 2);
        check(&[0x50 | op], 2);
    }
    check(&[0x0E, 0], 3);
    check(&[0x6E, 0x84], 3);
    check(&[0x7E, 0x50, 0], 4);
    // An accumulator and a byte.
    for op in [0, 1, 2, 4, 5, 6, 8, 9, 10, 11] {
        for second in [0, 0x40] {
            check(&[0x80 | second | op, 0], 2);
            check(&[0x90 | second | op, 0], 4);
            check(&[0xA0 | second | op, 0x84], 4);
            check(&[0xB0 | second | op, 0x50, 0], 5);
        }
    }
    for second in [0, 0x40] {
        check(&[0x97 | second, 0], 4);
        check(&[0xA7 | second, 0x84], 4);
        check(&[0xB7 | second, 0x50, 0], 5);
        // SUBD, ADDD
        check(&[0x83 | second, 0, 0], 4);
        check(&[0x93 | second, 0], 6);
        check(&[0xA3 | second, 0x84], 6);
        check(&[0xB3 | second, 0x50, 0], 7);
        // LDX, LDU, and their stores
        for (op, now) in [(0x8E, 3), (0x9E, 5), (0xAE, 5), (0xBE, 6), (0x9F, 5), (0xAF, 5), (0xBF, 6)] {
            check(&[op | second, 0x84, 0], now);
            check(&[0x10, op | second, 0x84, 0], now + 1);
        }
    }
    for (op, now) in [(0x8C, 4), (0x9C, 6), (0xAC, 6), (0xBC, 7)] {
        check(&[op, 0x84, 0], now);
        check(&[0x10, op, 0x84, 0], now + 1);
        check(&[0x11, op, 0x84, 0], now + 1);
        check(&[0x10, op - 9, 0x84, 0], now + 1);
        check(&[0x11, op - 9, 0x84, 0], now + 1);
    }
    for (op, now) in [(0xCC, 3), (0xDC, 5), (0xEC, 5), (0xFC, 6), (0xDD, 5), (0xED, 5), (0xFD, 6), (0x9D, 7), (0xAD, 7), (0xBD, 8), (0x8D, 7)] {
        check(&[op, 0x84, 0], now);
    }
    for (code, now) in [
        (&[0x12][..], 2), (&[0x16, 0, 0], 5), (&[0x17, 0, 0], 9), (&[0x19], 2), (&[0x1A, 0], 3), (&[0x1C, 0xFF], 3), (&[0x1D], 2), (&[0x1E, 0x12], 8), (&[0x1F, 0x12], 6), (&[0x30, 0x84], 4), (&[0x33, 0x84], 4), (&[0x39], 5), (&[0x3A], 3),
        (&[0x3D], 11), (&[0x3F], 19), (&[0x10, 0x3F], 20), (&[0x11, 0x3F], 20),
    ] {
        check(code, now);
    }
    // 5 cycles and one for each byte.
    for op in 0x34..0x38 {
        for which in 0..=255u8 {
            let bytes: u32 = (0..8).map(|i| (which >> i & 1) as u32 * if i < 4 { 1 } else { 2 }).sum();
            check(&[op, which], 5 + bytes);
        }
    }
    // What an address costs more, for LDA with 4.
    for (post, more, indirect) in [(0x80, 2, None), (0x81, 3, Some(6)), (0x82, 2, None), (0x83, 3, Some(6)), (0x84, 0, Some(3)), (0x85, 1, Some(4)), (0x86, 1, Some(4)), (0x88, 1, Some(4)), (0x89, 4, Some(7)), (0x8B, 4, Some(7)), (0x8C, 1, Some(4)), (0x8D, 5, Some(8)), (0x1F, 1, None)] {
        for register in [0, 0x20, 0x40, 0x60] {
            check(&[0xA6, post | register, 0, 0], 4 + more);
            if let Some(more) = indirect {
                check(&[0xA6, post | register | 0x10, 0, 0], 4 + more);
            }
        }
    }
    check(&[0xA6, 0x9F, 0x50, 0], 9);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// All branches with all flags: which are taken, and a cycle more for a long one that is.
#[test]
fn branches() {
    for cc in 0..16u8 {
        let (c, v, z, n) = (cc & 1 != 0, cc & 2 != 0, cc & 4 != 0, cc & 8 != 0);
        let taken = [true, false, !c && !z, c || z, !c, c, !z, z, !v, v, !n, n, n == v, n != v, n == v && !z, n != v || z];
        for (i, taken) in taken.into_iter().enumerate() {
            let (mut cpu, mut bus) = with(&[0x20 + i as u8, 0x10]);
            cpu.cc = cc | I | F;
            cpu.step(&mut bus);
            assert_eq!((cpu.pc, bus.cycles), (CODE + if taken { 0x12 } else { 2 }, 3), "{i} with {cc:x}");
            let (mut cpu, mut bus) = with(&[0x10, 0x20 + i as u8, 0xFF, 0x00]);
            cpu.cc = cc | I | F;
            cpu.step(&mut bus);
            if i > 0 {
                assert_eq!((cpu.pc, bus.cycles), if taken { (CODE + 4 - 0x100, 6) } else { (CODE + 4, 5) }, "long {i} with {cc:x}");
            }
        }
    }
}

/// The flags of a sum or a difference that is `wide` as a number without a sign and `signed` with one.
fn flags(wide: i32, signed: i32) -> u8 {
    let v = wide as u8;
    (if !(0..256).contains(&wide) { C } else { 0 }) | (if !(-128..128).contains(&signed) { V } else { 0 }) | (if v == 0 { Z } else { 0 }) | (if v > 127 { N } else { 0 })
}

#[test]
fn sums_and_differences() {
    let (mut cpu, mut bus) = with(&[]);
    let mut run = |op: u8, a: u8, b: u8, carry: u8| {
        (cpu.pc, cpu.a, cpu.cc) = (CODE, a, I | F | carry);
        bus.memory[CODE as usize..][..2].copy_from_slice(&[op, b]);
        cpu.step(&mut bus);
        (cpu.a, cpu.cc & !(I | F))
    };
    for a in 0..=255u8 {
        for b in 0..=255u8 {
            for c in 0..2u8 {
                let (ua, ub, uc) = (a as i32, b as i32, c as i32);
                let (sa, sb) = (a as i8 as i32, b as i8 as i32);
                let half = |c: u8| if (a & 15) + (b & 15) + c > 15 { H } else { 0 };
                assert_eq!(run(0x89, a, b, c), ((ua + ub + uc) as u8, flags(ua + ub + uc, sa + sb + uc) | half(c)), "{a} + {b} + {c}");
                assert_eq!(run(0x8B, a, b, c), ((ua + ub) as u8, flags(ua + ub, sa + sb) | half(0)), "{a} + {b}");
                assert_eq!(run(0x82, a, b, c), ((ua - ub - uc) as u8, flags(ua - ub - uc, sa - sb - uc)), "{a} - {b} - {c}");
                assert_eq!(run(0x80, a, b, c), ((ua - ub) as u8, flags(ua - ub, sa - sb)), "{a} - {b}");
                assert_eq!(run(0x81, a, b, c), (a, flags(ua - ub, sa - sb)), "{a} ? {b}");
                assert_eq!(run(0x84, a, b, c), (a & b, flags((a & b) as i32, 0) | c));
                assert_eq!(run(0x88, a, b, c), (a ^ b, flags((a ^ b) as i32, 0) | c));
                assert_eq!(run(0x8A, a, b, c), (a | b, flags((a | b) as i32, 0) | c));
                assert_eq!(run(0x85, a, b, c), (a, flags((a & b) as i32, 0) | c));
            }
        }
    }
}

#[test]
fn one_operand() {
    let (mut cpu, mut bus) = with(&[]);
    for v in 0..=255u8 {
        for c in 0..2u8 {
            let mut run = |op: u8| {
                (cpu.pc, cpu.a, cpu.cc) = (CODE, v, I | F | c);
                bus.memory[CODE as usize] = 0x40 | op;
                cpu.step(&mut bus);
                (cpu.a, cpu.cc & !(I | F))
            };
            let (u, s) = (v as i32, v as i8 as i32);
            let nz = |v: u8| flags(v as i32, 0);
            let low = v & 1;
            assert_eq!(run(0), (v.wrapping_neg(), flags(-u, -s)), "NEG {v}");
            assert_eq!(run(3), (!v, nz(!v) | C));
            assert_eq!(run(4), (v / 2, nz(v / 2) | low));
            let ror = v / 2 + 128 * c;
            assert_eq!(run(6), (ror, nz(ror) | low));
            let asr = (s >> 1) as u8;
            assert_eq!(run(7), (asr, nz(asr) | low));
            assert_eq!(run(8), ((2 * u) as u8, flags(2 * u, 2 * s)));
            assert_eq!(run(9), ((2 * u) as u8 | c, flags(2 * u + c as i32, 2 * s + c as i32)));
            // These two leave the carry alone.
            assert_eq!(run(10), (v.wrapping_sub(1), flags(u - 1, s - 1) & !C | c));
            assert_eq!(run(12), (v.wrapping_add(1), flags(u + 1, s + 1) & !C | c));
            assert_eq!(run(13), (v, nz(v) | c));
            assert_eq!(run(15), (0, Z));
        }
    }
}

/// Two numbers of two digits, added as people do.
#[test]
fn decimal() {
    for a in 0..100u8 {
        for b in 0..100u8 {
            let digits = |v: u8| v / 10 * 16 + v % 10;
            let (mut cpu, mut bus) = with(&[0x86, digits(a), 0x8B, digits(b), 0x19]);
            (0..3).for_each(|_| cpu.step(&mut bus));
            assert_eq!((cpu.a, cpu.cc & C != 0), (digits((a + b) % 100), a + b > 99), "{a} + {b}");
        }
    }
}

#[test]
fn wide_ones() {
    let numbers = [0u16, 1, 0x7F, 0x80, 0xFF, 0x100, 0x7FFF, 0x8000, 0x8001, 0xFFFF, 0x1234, 0xEDCC];
    for a in numbers {
        for b in numbers {
            let [h, l] = b.to_be_bytes();
            let run = |code: &[u8]| {
                let (mut cpu, mut bus) = with(code);
                cpu.set_d(a);
                (cpu.x, cpu.y) = (a, a);
                cpu.step(&mut bus);
                (cpu.d(), cpu.x, cpu.cc & 15)
            };
            let flags = |wide: i32, signed: i32| {
                let v = wide as u16;
                (if !(0..0x1_0000).contains(&wide) { C } else { 0 }) | (if !(-0x8000..0x8000).contains(&signed) { V } else { 0 }) | (if v == 0 { Z } else { 0 }) | (if v > 0x7FFF { N } else { 0 })
            };
            let (ua, ub, sa, sb) = (a as i32, b as i32, a as i16 as i32, b as i16 as i32);
            assert_eq!(run(&[0xC3, h, l]), (a.wrapping_add(b), a, flags(ua + ub, sa + sb)));
            assert_eq!(run(&[0x83, h, l]), (a.wrapping_sub(b), a, flags(ua - ub, sa - sb)));
            for compare in [&[0x8C, h, l][..], &[0x10, 0x8C, h, l], &[0x10, 0x83, h, l]] {
                assert_eq!(run(compare), (a, a, flags(ua - ub, sa - sb)), "{compare:x?}");
            }
            let product = (a >> 8) * (a & 0xFF);
            assert_eq!(run(&[0x3D]), (product, a, (if product == 0 { Z } else { 0 }) | (product >> 7 & 1) as u8));
        }
    }
}

/// The way to the stack and back, in the order of the data sheet, and both kinds of interrupts.
#[test]
fn stacks_and_interrupts() {
    let (mut cpu, mut bus) = with(&[0x34, 0xFF, 0x12, 0x12]);
    (cpu.a, cpu.b) = (0xA1, 0xB2);
    let before = cpu.clone();
    cpu.step(&mut bus);
    assert_eq!(cpu.s, 0x5300 - 12);
    assert_eq!(bus.memory[cpu.s as usize..][..12], [before.cc, 0xA1, 0xB2, 0x54, 0x50, 0, 0x51, 0, 0x52, 0, 0x10, 0x02]);

    let (mut cpu, mut bus) = with(&[0x12, 0x12]);
    (bus.irq, cpu.a) = (true, 0x77);
    // Masked: nothing.
    cpu.step(&mut bus);
    assert_eq!(cpu.pc, CODE + 1);
    cpu.cc = C;
    let start = bus.cycles;
    cpu.step(&mut bus);
    assert_eq!((cpu.pc, cpu.s, bus.cycles - start), (0x3C00, 0x5300 - 12, 19));
    assert_eq!((bus.memory[cpu.s as usize], cpu.cc), (C | E, C | E | I));
    bus.irq = false;
    bus.memory[0x3C00..0x3C02].copy_from_slice(&[0x4F, 0x3B]);
    (0..2).for_each(|_| cpu.step(&mut bus));
    assert_eq!((cpu.pc, cpu.a, cpu.s, cpu.cc), (CODE + 1, 0x77, 0x5300, C | E));

    // The fast one only keeps the flags and the way back.
    (bus.firq, bus.irq) = (true, true);
    let start = bus.cycles;
    cpu.step(&mut bus);
    assert_eq!((cpu.pc, cpu.s, bus.cycles - start, cpu.cc), (0x3900, 0x5300 - 3, 10, C | I | F));
    bus.memory[0x3900] = 0x3B;
    (bus.firq, bus.irq) = (false, false);
    let start = bus.cycles;
    cpu.step(&mut bus);
    assert_eq!((cpu.pc, cpu.s, bus.cycles - start), (CODE + 1, 0x5300, 6));
}

#[test]
fn waiting() {
    // CWAI has everything on the stack before; SYNC goes on without the interrupt if that is masked.
    let (mut cpu, mut bus) = with(&[0x3C, !I, 0x12]);
    (0..50).for_each(|_| cpu.step(&mut bus));
    assert!(cpu.waits() && cpu.s == 0x5300 - 12);
    bus.irq = true;
    cpu.step(&mut bus);
    assert_eq!((cpu.pc, cpu.s, cpu.waits()), (0x3C00, 0x5300 - 12, false));
    let (mut cpu, mut bus) = with(&[0x13, 0x4C]);
    cpu.a = 0;
    (0..50).for_each(|_| cpu.step(&mut bus));
    assert!(cpu.waits() && cpu.a == 0);
    bus.irq = true;
    cpu.step(&mut bus);
    assert_eq!((cpu.a, cpu.waits()), (1, false));
}

/// However many there are: each costs a cycle, the first one counts, no interrupt comes before their instruction, and no step has no end.
#[test]
fn many_prefixes() {
    for n in [1, 2, 15, 16, 17, 18, 32, 33, 34, 5000] {
        // CMPY and CMPS with a number, whatever the later ones say.
        for (first, later) in [(0x10, 0x11), (0x11, 0x10)] {
            let mut code = vec![later; n];
            code[0] = first;
            code.extend([0x8C, 0x51, 0x00]);
            let (mut cpu, mut bus) = with(&code);
            cpu.cc = 0;
            cpu.step(&mut bus);
            assert!(bus.cycles <= 40, "{n}: a step of {} cycles", bus.cycles);
            (bus.irq, bus.firq) = (true, true);
            while cpu.pc < CODE + code.len() as u16 {
                let before = bus.cycles;
                cpu.step(&mut bus);
                assert!(bus.cycles - before <= 40, "{n}: a step of {} cycles", bus.cycles - before);
            }
            assert_eq!((cpu.pc, bus.cycles), (CODE + code.len() as u16, n as u32 + 4), "{n} of {first:x}");
            assert_eq!(cpu.cc & Z != 0, first == 0x10, "{n} of {first:x}: another register");
            cpu.step(&mut bus);
            assert_eq!(cpu.pc, 0x3900, "{n}: and then the interrupt");
        }
    }
    // Nothing else anywhere.
    let (mut cpu, mut bus) = with(&[]);
    bus.memory.fill(0x10);
    (0..10_000).for_each(|_| cpu.step(&mut bus));
}

#[test]
fn registers_change_places() {
    for (post, wanted) in [(0x12, (0x5000, 0x5000)), (0x21, (0x5100, 0x5100))] {
        let (mut cpu, mut bus) = with(&[0x1F, post]);
        cpu.step(&mut bus);
        assert_eq!((cpu.x, cpu.y), wanted);
    }
    let (mut cpu, mut bus) = with(&[0x1E, 0x12, 0x1E, 0x89, 0x1F, 0x8B]);
    (cpu.a, cpu.b) = (1, 2);
    (0..3).for_each(|_| cpu.step(&mut bus));
    assert_eq!((cpu.x, cpu.y, cpu.a, cpu.b, cpu.dp), (0x5100, 0x5000, 2, 1, 2));
}

/// Any bytes as a program: it always comes to the next instruction, and never without a cycle.
#[test]
fn chance() {
    let mut seed = 99u64;
    for _ in 0..200 {
        let (mut cpu, mut bus) = with(&[]);
        bus.memory.iter_mut().for_each(|b| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            *b = (seed >> 40) as u8;
        });
        cpu.reset(&mut bus);
        for i in 0..3000 {
            (bus.irq, bus.firq) = (i % 50 < 3, i % 77 < 3);
            let before = bus.cycles;
            cpu.step(&mut bus);
            assert!(bus.cycles > before);
        }
    }
}
