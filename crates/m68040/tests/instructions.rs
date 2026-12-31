//! Instructions by hand: those that QEMU doesn't have or does in another way than the manual, and what a decoder that looks ahead could
//! get wrong. Which first words are instructions at all is in tests/words.rs.

mod machine;

use machine::*;

/// The condition codes.
fn flags(cpu: &Machine) -> u16 {
    cpu.sr() & 31
}

const X: u16 = 16;
const N: u16 = 8;
const Z: u16 = 4;
const V: u16 = 2;
const C: u16 = 1;

/// Runs one with these condition codes before.
fn one(code: &[u16], codes: u16, prepare: impl Fn(&mut Machine)) -> Machine {
    let mut cpu = machine(code);
    cpu.set_sr(0x2700 | codes);
    prepare(&mut cpu);
    cpu.step();
    assert_eq!(exception(&cpu), None, "{code:04x?}");
    assert_eq!(cpu.pc(), CODE + 2 * code.len() as u32, "{code:04x?}");
    cpu
}

#[test]
fn digits_packed() {
    // PACK D0,D1,#; UNPK D0,D1,#.
    let cpu = one(&[0x8340, 0], 31, |c| {
        c.set_d(0, 0x3132);
        c.set_d(1, 0xFFFF_FFFF);
    });
    assert_eq!((cpu.d(1), flags(&cpu)), (0xFFFF_FF12, 31));
    let cpu = one(&[0x8380, 0x3030], 0, |c| c.set_d(0, 0x12));
    assert_eq!(cpu.d(1), 0x3132);
    // What is added comes before the digits are taken: $0908 + $0101 is $0A09.
    let cpu = one(&[0x8340, 0x0101], 0, |c| c.set_d(0, 0x0908));
    assert_eq!(cpu.d(1), 0xA9);
    // -(A0),-(A1): two bytes into one, and the other way.
    let places = |c: &mut Machine| {
        c.set_a(0, 0x4002);
        c.set_a(1, 0x5002);
        words(c, 0x4000, &[0x3435]);
    };
    let cpu = one(&[0x8348, 0], 0, places);
    assert_eq!((cpu.a(0), cpu.a(1), cpu.mem[0x5001]), (0x4000, 0x5001, 0x45));
    let cpu = one(&[0x8388, 0x3030], 0, places);
    assert_eq!((cpu.a(0), cpu.a(1), word(&cpu, 0x5000)), (0x4001, 0x5000, 0x3335));
}

#[test]
fn bytes_with_the_stack_pointer() {
    // MOVE.B, TAS, CAS.B, ADDX.B, SUBX.B, CMPM.B, CLR.B: it stays even.
    let all: [(&[u16], i32); 11] = [
        (&[0x101F], 2),
        (&[0x1F00], -2),
        (&[0x4ADF], 2),
        (&[0x4AE7], -2),
        (&[0x0ADF, 0], 2),
        (&[0xDF08], -2),
        (&[0xD10F], -2),
        (&[0x9F08], -2),
        (&[0xBF08], 2),
        (&[0xB10F], 2),
        (&[0x421F], 2),
    ];
    for (code, step) in all {
        let cpu = one(code, 0, |c| c.set_a(0, 0x4000));
        assert_eq!(cpu.a(7), STACK.wrapping_add_signed(step), "{code:x?}");
    }
}

#[test]
fn shifts_in_memory() {
    // ASL.W, LSL.W, ROL.W, ROXL.W and those to the right, of $C001 and of $4000: the result and the condition codes. X was set.
    let all = [
        (0xE1D0, 0x8002, X | N | C, 0x8000, N | V),
        (0xE3D0, 0x8002, X | N | C, 0x8000, N),
        (0xE7D0, 0x8003, X | N | C, 0x8000, X | N),
        (0xE5D0, 0x8003, X | N | C, 0x8001, N),
        (0xE0D0, 0xE000, X | N | C, 0x2000, 0),
        (0xE2D0, 0x6000, X | C, 0x2000, 0),
        (0xE6D0, 0xE000, X | N | C, 0x2000, X),
        (0xE4D0, 0xE000, X | N | C, 0xA000, N),
    ];
    for (code, first, codes, second, others) in all {
        for (from, to, codes) in [(0xC001, first, codes), (0x4000, second, others)] {
            let cpu = one(&[code], X, |c| {
                c.set_a(0, 0x4000);
                words(c, 0x4000, &[from]);
            });
            assert_eq!((word(&cpu, 0x4000), flags(&cpu)), (to, codes), "{code:x} {from:x}");
        }
    }
}

#[test]
fn stack_frames() {
    // LINK A7: the stack pointer goes down first, and that is what it puts there. UNLK A7.
    let cpu = one(&[0x4E57, 0xFFF0], 0, |_| ());
    assert_eq!((cpu.a(7), long(&cpu, STACK - 4)), (STACK - 4 - 16, STACK - 4));
    let cpu = one(&[0x4E5F], 0, |c| set(c, STACK, 0x6000));
    assert_eq!(cpu.a(7), 0x6000);
    // LINK.L A6 and UNLK A6.
    let mut cpu = one(&[0x480E, 0xFFFF, 0xF000], 0, |c| c.set_a(6, 0x1234));
    assert_eq!((cpu.a(6), cpu.a(7), long(&cpu, STACK - 4)), (STACK - 4, STACK - 4 - 0x1000, 0x1234));
    let next = cpu.pc();
    words(&mut cpu, next, &[0x4E5E]);
    cpu.step();
    assert_eq!((cpu.a(6), cpu.a(7)), (0x1234, STACK));
    // PEA (A7) and MOVE.L A7,-(A7): the value from before.
    for code in [0x4857, 0x2F0F] {
        assert_eq!(long(&one(&[code], 0, |_| ()), STACK - 4), STACK);
    }
}

#[test]
fn bit_fields() {
    // BFFFO D0{offset:8},D1: the offset is added as it is.
    let field = |offset: u32, ext: u16| {
        let cpu = one(&[0xEDC0, ext], 0, |c| {
            c.set_d(0, 0x00F0_0000);
            c.set_d(2, offset);
        });
        cpu.d(1)
    };
    assert_eq!(field(0, 0x1000), 8);
    assert_eq!(field(33, 0x1888), 33 + 7);
    assert_eq!(field(0xFFFF_FFE0, 0x1880), 0xFFFF_FFE8);
    // In memory, far before the address, over five bytes: BFEXTU (A0){D2:32},D1.
    let cpu = one(&[0xE9D0, 0x1880], 0, |c| {
        c.set_a(0, 0x4100);
        c.set_d(2, 0u32.wrapping_sub(0x800 - 4));
        words(c, 0x4000, &[0x0123, 0x4567, 0x8900]);
    });
    assert_eq!((cpu.d(1), flags(&cpu)), (0x1234_5678, 0));
    // BFINS D1,(A0){4:32}.
    let cpu = one(&[0xEFD0, 0x1100], 0, |c| {
        c.set_a(0, 0x4000);
        c.set_d(1, 0x89AB_CDEF);
        words(c, 0x4000, &[0xFFFF, 0xFFFF, 0xFFFF]);
    });
    assert_eq!((long(&cpu, 0x4000), word(&cpu, 0x4004), flags(&cpu)), (0xF89A_BCDE, 0xFFFF, N));
}

#[test]
fn large_numbers() {
    // DIVS.W #-1,D1 of the smallest number: too large, D1 stays.
    let cpu = one(&[0x83FC, 0xFFFF], 0, |c| c.set_d(1, 0x8000_0000));
    assert_eq!((cpu.d(1), flags(&cpu) & (V | C)), (0x8000_0000, V));
    // DIVS.L #-1,D2:D1 of 64 bits, then DIVSL.L of 32.
    let cpu = one(&[0x4C7C, 0x1C02, 0xFFFF, 0xFFFF], 0, |c| c.set_d(2, 0x8000_0000));
    assert_eq!((cpu.d(1), cpu.d(2), flags(&cpu) & (V | C)), (0, 0x8000_0000, V));
    let cpu = one(&[0x4C7C, 0x1802, 0xFFFF, 0xFFFF], 0, |c| c.set_d(1, 0x8000_0000));
    assert_eq!((cpu.d(1), flags(&cpu) & (V | C)), (0x8000_0000, V));
    // MULS.L, 64 bits.
    let cpu = one(&[0x4C3C, 0x1C02, 0xFFFF, 0xFFFE], 0, |c| c.set_d(1, 3));
    assert_eq!((cpu.d(2), cpu.d(1), flags(&cpu)), (0xFFFF_FFFF, 0xFFFF_FFFA, N));
}

#[test]
fn compare_and_swap() {
    // CAS2.W with one register for both, and nothing as expected: the first operand stays there.
    let cpu = one(&[0x0CFC, 0x8000, 0x9000], 0, |c| {
        c.set_a(0, 0x4000);
        c.set_a(1, 0x4002);
        c.set_d(0, 0xAAAA_0007);
        words(c, 0x4000, &[1, 2]);
    });
    assert_eq!((cpu.d(0), long(&cpu, 0x4000), flags(&cpu) & Z), (0xAAAA_0001, 0x0001_0002, 0));
    // CAS2.L D0:D1,D2:D3,(A0):(A1): both are as they should be.
    let cpu = one(&[0x0EFC, 0x8080, 0x90C1], 0, |c| {
        c.set_a(0, 0x4000);
        c.set_a(1, 0x5000);
        (0..4).for_each(|i| c.set_d(i, i as u32 + 1));
        set(c, 0x4000, 1);
        set(c, 0x5000, 2);
    });
    assert_eq!((long(&cpu, 0x4000), long(&cpu, 0x5000), flags(&cpu)), (3, 4, Z));
}

#[test]
fn address_registers_as_numbers() {
    // CMP2.B (A0),D0 and A0: a byte of a data register, but all of an address register against limits with their signs. D0 is the last
    // of the first kind, D7 the last but not least.
    for (ext, value, codes) in [(0x0000u16, 0x1234_56F0u32, 0u16), (0x7000, 0x1234_56F0, 0), (0x8000, 0x4000, C), (0x9000, 0xFFFF_FFF0, 0), (0x9000, 0xF0, C)] {
        let cpu = one(&[0x00D0, ext], codes, |c| {
            words(c, 0x4000, &[0x807F]);
            if ext >> 15 == 0 { c.set_d(ext as usize >> 12, value) } else if ext != 0x8000 { c.set_a(ext as usize >> 12 & 7, value) }
            c.set_a(0, 0x4000);
        });
        assert_eq!(flags(&cpu) & C, codes, "{ext:x} {value:x}");
    }
    // MOVES.B (A0),D7 only changes a byte, and to A1 all of it, with the sign.
    let mut cpu = machine(&[0x0E10, 0x7000, 0x0E10, 0x9000, 0x0E10, 0x8000]);
    cpu.set_d(7, 0x1111_1111);
    cpu.set_a(0, 0x4000);
    words(&mut cpu, 0x4000, &[0x8000]);
    cpu.step();
    assert_eq!(cpu.d(7), 0x1111_1180);
    cpu.step();
    assert_eq!(cpu.a(1), 0xFFFF_FF80);
    cpu.step();
    assert_eq!(cpu.a(0), 0xFFFF_FF80);
}

#[test]
fn a_program_that_changes_itself() {
    // With the pages of a user as with those of the system, and writes beside the code in both, again and again.
    for sr in [0u16, 0x2700] {
        // again: ADDQ.W #1,D1; MOVE.W D1,(A0); MOVE.W D1,$80(A0); BRA again; and (A0) is the ADDQ's neighbour, MOVEQ #n,D2 of it.
        let mut cpu = machine(&[0x7400, 0x5241, 0x3081, 0x3141, 0x0080, 0x60F4]);
        cpu.set_sr(sr);
        cpu.set_a(0, CODE);
        cpu.set_d(1, 0x7400);
        for i in 1..100 {
            steps(&mut cpu, 5);
            let until = cpu.count + 5;
            cpu.run(until);
            assert_eq!((cpu.pc(), cpu.d(1), cpu.d(2)), (CODE, 0x7400 + 2 * i, (2 * i - 1) as u8 as i8 as u32), "{sr:x} {i}");
        }
    }

    // MOVE.W #$7202,(A0) goes to the instruction after the next one, which was decoded together with it: it was MOVEQ #1,D1.
    let mut cpu = machine(&[0x41FA, 0x0008, 0x30BC, 0x7202, 0x7403, 0x7201, 0x60FE]);
    steps(&mut cpu, 1);
    assert_eq!(cpu.a(0), CODE + 10);
    cpu.run(cpu.count + 5);
    assert_eq!((cpu.d(1), cpu.d(2)), (2, 3));
    // A loop that writes its own body each time: moveq #7,d2; lea body,a0; again: move.w (a1)+,(a0); body: nop; dbf d2,again; stop.
    let mut cpu = machine(&[0x7407, 0x41FA, 0x0004, 0x3099, 0x4E71, 0x51CA, 0xFFFA, 0x4E72, 0x2700]);
    let codes: Vec<u16> = (1..9).map(|n: u16| 0x5080 | (n & 7) << 9).collect();
    cpu.set_a(1, 0x4000);
    words(&mut cpu, 0x4000, &codes);
    cpu.run(1000);
    assert!(cpu.is_stopped());
    assert_eq!(cpu.d(0), 36);
    // From outside, by a disk.
    let mut cpu = machine(&[0x7201, 0x60FC]);
    cpu.run(100);
    words(&mut cpu, CODE, &[0x7209]);
    cpu.changed(CODE, 2);
    cpu.run(200);
    assert_eq!(cpu.d(1), 9);
    // The second word of something that is no instruction because of it: MOVE.W D0,(A0) makes FMOVE FP0,FP0 of it.
    let mut cpu = machine(&[0x3080, 0x7403, 0xF200, 0x007F, 0x4E72, 0x2700]);
    cpu.set_a(0, CODE + 6);
    cpu.set_d(0, 0);
    cpu.run(10);
    assert!(cpu.is_stopped() && cpu.pc() == CODE + 12);
    // A copy of the processor, which has nothing decoded yet.
    let mut cpu = machine(&[0x7209, 0x60FC]);
    cpu.run(200);
    let mut copy = cpu.clone();
    words(&mut copy, CODE, &[0x720B]);
    copy.changed(CODE, 2);
    copy.run(300);
    cpu.run(300);
    assert_eq!((copy.d(1), cpu.d(1)), (11, 9));
}

#[test]
fn a_long_program() {
    // Instructions over all borders where a decoder may stop: ADDQ.L #1,D0 and ADDI.L #1,D0, thousands of them, in one go and in steps.
    let mut code = Vec::new();
    for i in 0..3000 {
        if i % 7 == 3 { code.extend([0x0680, 0, 1]) } else { code.push(0x5280) }
    }
    code.extend([0x4E72, 0x2700]);
    let mut fast = machine(&code);
    let mut slow = fast.clone();
    fast.run(3001);
    steps(&mut slow, 3001);
    assert!(fast.is_stopped() && slow.is_stopped());
    assert_eq!((fast.d(0), fast.pc(), fast.count), (3000, slow.pc(), slow.count));
    // As many as were asked for, or up to the end of a block.
    let mut cpu = machine(&code);
    let mut last = 0;
    while cpu.count < 3000 {
        cpu.run(cpu.count + 1);
        assert!(cpu.count > last && cpu.count <= last + 40 && cpu.d(0) as u64 == cpu.count.min(3000));
        last = cpu.count;
    }
}

#[test]
fn returns_with_codes() {
    // RTR: the codes, then the address above them. RTD #6. Neither touches the rest of the status register.
    let mut cpu = machine(&[0x4E77]);
    set(&mut cpu, STACK - 6, 0xFF1F_0000);
    set(&mut cpu, STACK - 4, 0x5678);
    cpu.set_a(7, STACK - 6);
    cpu.step();
    assert_eq!((cpu.pc(), cpu.a(7), cpu.sr()), (0x5678, STACK, 0x271F));
    let mut cpu = machine(&[0x4E74, 6]);
    set(&mut cpu, STACK - 4, 0x5678);
    cpu.set_a(7, STACK - 4);
    cpu.step();
    assert_eq!((cpu.pc(), cpu.a(7)), (0x5678, STACK + 6));
}

#[test]
fn products_that_fit() {
    // MULS.L D1,D0 and MULU.L, 32 bits of it: V if there was more.
    let all = [
        (0x0800u16, 0x4000_0000u32, 2u32, V | N),
        (0x0800, 0x4000_0000, 1, 0),
        (0x0800, 0xC000_0000, 1, N),
        (0x0800, 0xC000_0000, 2, N),
        (0x0800, 0xC000_0000, 0xFFFF_FFFE, V | N),
        (0x0800, 0x8000_0000, 2, V | Z),
        (0x0000, 0x4000_0000, 2, N),
        (0x0000, 0x8000_0000, 2, V | Z),
        (0x0000, 0xFFFF_FFFF, 1, N),
    ];
    for (ext, a, b, codes) in all {
        let cpu = one(&[0x4C01, ext], codes, |c| {
            c.set_d(0, a);
            c.set_d(1, b);
        });
        assert_eq!((cpu.d(0), flags(&cpu)), (a.wrapping_mul(b), codes), "{a:x} * {b:x}");
    }
}

#[test]
fn between_two_limits() {
    // CMP2.W (A0),D1: C outside, Z at a limit. The upper limit may be below the lower one: then it goes the other way round.
    let all = [(10u16, 20u16, 10u32, Z), (10, 20, 20, Z), (10, 20, 15, 0), (10, 20, 9, C), (10, 20, 21, C), (0xFFF0, 5, 0, 0), (0xFFF0, 5, 0xFFEF, C), (20, 10, 15, C), (20, 10, 20, Z), (20, 10, 10, Z), (20, 10, 21, 0), (20, 10, 9, 0)];
    for (low, high, v, codes) in all {
        let cpu = one(&[0x02D0, 0x1000], codes, |c| {
            words(c, 0x4000, &[low, high]);
            c.set_a(0, 0x4000);
            c.set_d(1, v);
        });
        assert_eq!(flags(&cpu) & (Z | C), codes, "{low:x} {v:x} {high:x}");
    }
}

#[test]
fn physical_places_over_the_end_of_a_page() {
    // MOVES.L D1,(A0), then MOVES.L (A0),D2, with function code 0.
    let mut cpu = machine(&[0x0E90, 0x1800, 0x0E90, 0x2000]);
    cpu.set_a(0, 0x4FFD);
    cpu.set_d(1, 0x1234_5678);
    steps(&mut cpu, 2);
    assert_eq!((cpu.d(2), long(&cpu, 0x4FFD), long(&cpu, 0x4FF9) as u8), (0x1234_5678, 0x1234_5678, 0));
}

#[test]
fn a_write_that_reaches_into_code() {
    // MOVEQ #1,D0 and RTS where 128 bytes begin. MOVE.L D1,(A0) from 1 to 3 bytes before makes MOVEQ #2,D0 of it, or MOVEQ #1,D1.
    for at in [0x2080u32, 0x2100, 0x3000] {
        for (before, value, expected) in [(1, 0x0070_024E, (2, 0x0070_024E)), (2, 0x7002, (2, 0x7002)), (3, 0x72, (1, 1))] {
            let mut cpu = machine(&[0x4EB9, 0, at as u16, 0x2081, 0x4EB9, 0, at as u16]);
            words(&mut cpu, at, &[0x7001, 0x4E75]);
            steps(&mut cpu, 3);
            assert_eq!(cpu.d(0), 1);
            cpu.set_a(0, at - before);
            cpu.set_d(1, value);
            steps(&mut cpu, 3);
            assert_eq!((cpu.d(0), cpu.d(1)), expected, "{before} {at:x}");
        }
    }
}

/// A state is read, and with it comes other memory, without a word to the processor: what it has decoded before is of no use.
#[test]
fn a_state_with_another_program() {
    use luneo_beam_keep::Keeper;
    // ADDQ.L #1,D0; BRA back; and the same with SUBQ.
    let programs = [[0x5280, 0x60FC], [0x5380, 0x60FC]];
    let mut cpu = machine(&programs[0]);
    let mut k = Keeper::writer(Vec::new());
    cpu.keep_state(&mut k);
    let state = k.written();
    cpu.run(100);
    assert_eq!(cpu.d(0), 50);
    words(&mut cpu, CODE, &programs[1]);
    cpu.keep_state(&mut Keeper::reader(&state));
    let until = cpu.count + 100;
    cpu.run(until);
    assert_eq!(cpu.d(0), (-50i32) as u32);
}
