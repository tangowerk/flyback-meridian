//! Exceptions by hand, as section 8 of the 68040's manual has them: what QEMU doesn't know, or does in another way.

mod machine;

use machine::*;

const HERE: u16 = CODE as u16;

/// Runs one instruction that ends in an exception: its number and frame.
fn after(code: &[u16], prepare: impl Fn(&mut Machine)) -> (u32, Vec<u16>, Machine) {
    let mut cpu = machine(code);
    prepare(&mut cpu);
    cpu.step();
    let n = exception(&cpu).unwrap_or_else(|| panic!("{code:04x?} goes on at {:x}", cpu.pc()));
    let size = match word(&cpu, cpu.a(7) + 6) >> 12 {
        0 | 1 => 4,
        7 => 30,
        _ => 6,
    };
    (n, frame(&cpu, size), cpu)
}

fn user(cpu: &mut Machine) {
    cpu.set_sr(0);
    cpu.set_a(7, 0x7000);
}

#[test]
fn short_frames() {
    // What was refused, or TRAP #n: the next instruction.
    for (code, n, pc) in [(0x4AFC, 4, 0), (0xA123, 10, 0), (0xF7FF, 11, 0), (0x4E43, 35, 2)] {
        let (vector, frame, cpu) = after(&[code], |c| c.set_sr(0x2705));
        assert_eq!((vector, frame), (n, vec![0x2705, 0, HERE + pc, 4 * n as u16]), "{code:x}");
        assert_eq!(cpu.a(7), STACK - 8);
    }
    // Not for the user: MOVE from SR, STOP, RTE, RESET, MOVEC, MOVE USP, CPUSHA, PFLUSHA, FSAVE, MOVES.
    for code in [0x40C0, 0x4E72, 0x4E73, 0x4E70, 0x4E7A, 0x4E60, 0xF4F8, 0xF518, 0xF310, 0x0E10] {
        let (vector, frame, cpu) = after(&[code, 0], user);
        assert_eq!((vector, frame), (8, vec![0, 0, HERE, 32]), "{code:x}");
        assert_eq!((cpu.a(7), cpu.sr()), (STACK - 8, 0x2000));
    }
}

#[test]
fn frames_with_an_address() {
    let zero = |c: &mut Machine| c.set_d(0, 0);
    let less = |c: &mut Machine| c.set_d(0, 0xFFFF_FFFF);
    let overflow = |c: &mut Machine| c.set_sr(0x2702);
    type Prepare<'a> = &'a dyn Fn(&mut Machine);
    let all: [(&[u16], u32, u16, Prepare); 7] = [
        (&[0x82C0], 5, 2, &zero),
        (&[0x4C40, 0x1001], 5, 4, &zero),
        (&[0x4180 | 0x3C, 5], 6, 4, &less),
        (&[0x4E76], 7, 2, &overflow),
        (&[0x50FC], 7, 2, &zero),
        (&[0x50FA, 0], 7, 4, &zero),
        (&[0x50FB, 0, 0], 7, 6, &zero),
    ];
    for (code, n, size, prepare) in all {
        let (vector, frame, cpu) = after(code, prepare);
        assert_eq!((vector, &frame[1..]), (n, &[0, HERE + size, 0x2000 | (4 * n as u16), 0, HERE][..]), "{code:x?}");
        assert_eq!(cpu.a(7), STACK - 12);
    }
}

#[test]
fn odd_addresses() {
    // JMP, BRA, a branch that isn't taken, DBF, RTS, which has taken the address from the stack, and JSR, which has put one there.
    let set_up = |c: &mut Machine| {
        c.set_a(0, 0x4001);
        set(c, STACK, 0x4001);
    };
    let short = |code: u16| (code, 0u16);
    for (code, second) in [short(0x4ED0), short(0x6003), short(0x6703), (0x51C8, 0x0FFF), short(0x4E75), short(0x4E90), (0xF280, 5)] {
        let (vector, frame, cpu) = after(&[code, second], set_up);
        assert_eq!((vector, frame[2], frame[3], frame[5] & 1), (3, HERE, 0x200C, 0), "{code:x}");
        let stack = match code {
            0x4E75 => STACK + 4,
            0x4E90 => STACK - 4,
            _ => STACK,
        };
        assert_eq!(cpu.a(7), stack - 12, "{code:x}");
    }
    // The handler itself.
    let (vector, frame, _) = after(&[0x4E40], |c| set(c, 4 * 32, 0x3001));
    assert_eq!((vector, frame[2], frame[5]), (3, HERE + 2, 0x3000));
}

#[test]
fn accesses() {
    // MOVE.B (A0),D0; MOVE.W; MOVE.L; writing; TAS; MOVE16: status words. Then for the user.
    let all: [(&[u16], u16); 8] = [
        (&[0x1010], 0x125),
        (&[0x3010], 0x145),
        (&[0x2010], 0x105),
        (&[0x1080], 0x25),
        (&[0x3080], 0x45),
        (&[0x2080], 5),
        (&[0x4A10], 0x125),
        (&[0x42A8, 0], 5),
    ];
    for (code, status) in all {
        for user_too in [false, true] {
            let (vector, frame, cpu) = after(code, |c| {
                c.set_a(0, NOTHING + 4);
                if user_too {
                    user(c);
                }
            });
            let status = if user_too { status & !4 } else { status };
            assert_eq!((vector, frame[1], frame[2], frame[3], frame[6]), (2, 0, HERE, 0x7008, status), "{code:x?}");
            // The effective address, the write-backs, of which none waits, and where it was.
            assert_eq!((frame[4], frame[5], &frame[7..10], frame[10], frame[11]), (0x30, 4, &[0; 3][..], 0x30, 4));
            assert_eq!((cpu.a(7), cpu.a(0)), (STACK - 60, NOTHING + 4));
        }
    }
    // An instruction where nothing is.
    let mut cpu = machine(&[0x4ED0]);
    cpu.set_a(0, NOTHING);
    steps(&mut cpu, 2);
    assert_eq!((exception(&cpu), frame(&cpu, 7)[6]), (Some(2), 0x106 | (0x40 * (frame(&cpu, 7)[6] >> 6 & 1))));
}

#[test]
fn an_access_is_done_again() {
    // MOVEM.L (A0)+,D0-D7: the last ones aren't there at first.
    let mut cpu = machine(&[0x4CD8, 0x00FF, 0x7001]);
    cpu.set_a(0, 0xF_FFF0);
    set(&mut cpu, 0xF_FFF0, 7);
    cpu.step();
    assert_eq!((exception(&cpu), cpu.a(0), cpu.d(0)), (Some(2), 0xF_FFF0, 0));
    // The handler gives it another place, then once more.
    set(&mut cpu, 0x4000 + 28, 9);
    cpu.set_a(0, 0x4000);
    cpu.step();
    assert_eq!((cpu.pc(), cpu.a(7)), (CODE, STACK));
    cpu.step();
    assert_eq!((cpu.a(0), cpu.d(7), cpu.pc()), (0x4020, 9, CODE + 4));
}

#[test]
fn the_end() {
    // No stack for the frame of an access: another access error, which has none either.
    let mut cpu = machine(&[0x2010]);
    cpu.set_a(0, NOTHING);
    cpu.set_a(7, NOTHING);
    cpu.step();
    assert!(cpu.is_halted());
    let count = cpu.count;
    cpu.run(count + 1000);
    assert!(cpu.is_halted() && cpu.count == count + 1000);
    cpu.reset();
    assert!(!cpu.is_halted() && cpu.pc() == CODE);
    // TRAP without a stack: an access error, once.
    let mut cpu = machine(&[0x4E40]);
    cpu.set_a(7, 0x10_0004);
    cpu.step();
    assert_eq!(exception(&cpu), None);
    assert!(cpu.is_halted());
}

#[test]
fn back_from_frames() {
    // The format of each: which ones there are, and how long.
    for format in 0..16u16 {
        let mut cpu = machine(&[0x4E73]);
        let sp = STACK - 0x100;
        cpu.set_a(7, sp);
        words(&mut cpu, sp, &[0x0015, 0, 0x4000, format << 12 | 0x80]);
        let before = cpu.sr();
        cpu.step();
        let size = match format {
            0 => 8,
            2 | 3 => 12,
            7 => 60,
            // This one says that there is another frame on the next stack: it belongs to the same one here, and then to the user.
            1 => {
                assert_eq!(exception(&cpu), Some(14), "a frame for interrupts leads to the user");
                continue;
            }
            _ => {
                assert_eq!((exception(&cpu), frame(&cpu, 4)), (Some(14), vec![before, 0, HERE, 56]), "{format}");
                assert_eq!(cpu.a(7), sp - 8);
                continue;
            }
        };
        assert_eq!((cpu.pc(), cpu.sr()), (0x4000, 0x15), "{format}");
        cpu.set_sr(0x2000);
        assert_eq!(cpu.a(7), sp + size, "{format}");
    }
}

#[test]
fn interrupts() {
    let mut cpu = machine(&[0x4E71, 0x4E71, 0x4E71]);
    cpu.set_sr(0x2304);
    cpu.set_level(3);
    cpu.step();
    assert_eq!((cpu.pc(), exception(&cpu)), (CODE + 2, None));
    cpu.set_level(4);
    let count = cpu.count;
    cpu.run(count);
    assert_eq!((exception(&cpu), frame(&cpu, 4), cpu.sr()), (Some(28), vec![0x2304, 0, HERE + 2, 0x70], 0x2404));
    cpu.set_level(0);
    cpu.step();
    assert_eq!((cpu.pc(), cpu.sr()), (CODE + 2, 0x2304));
    // Level 7 can't be forbidden, but comes only once.
    cpu.set_sr(0x2700);
    cpu.set_level(7);
    cpu.run(cpu.count);
    assert_eq!(exception(&cpu), Some(31));
    cpu.step();
    cpu.step();
    assert_eq!(cpu.pc(), CODE + 4);
}

#[test]
fn an_interrupt_of_the_master() {
    // MOVEC D0,ISP first.
    let mut cpu = machine(&[0x4E7B, 0x0804, 0x4E71]);
    cpu.set_sr(0x3000);
    cpu.set_a(7, 0x7000);
    cpu.set_d(0, 0x6000);
    cpu.step();
    cpu.set_level(2);
    cpu.run(cpu.count);
    // Two frames: the one of the master is to go back, that for interrupts leads to it.
    assert_eq!((exception(&cpu), cpu.sr(), cpu.a(7)), (Some(26), 0x2200, 0x6000 - 8));
    assert_eq!(frame(&cpu, 4), [0x3000, 0, HERE + 4, 0x1068]);
    assert_eq!([word(&cpu, 0x6FF8), word(&cpu, 0x6FFC), word(&cpu, 0x6FFE)], [0x3000, HERE + 4, 0x68]);
    cpu.set_level(0);
    cpu.step();
    assert_eq!((cpu.pc(), cpu.sr(), cpu.a(7)), (CODE + 4, 0x3000, 0x7000));
}

#[test]
fn stop_waits() {
    let mut cpu = machine(&[0x4E72, 0x2200, 0x7001]);
    cpu.run(500);
    assert!(cpu.is_stopped() && cpu.count >= 500 && cpu.sr() == 0x2200);
    cpu.set_level(2);
    cpu.run(600);
    assert!(cpu.is_stopped());
    cpu.set_level(5);
    cpu.run(cpu.count);
    assert_eq!((cpu.is_stopped(), exception(&cpu), frame(&cpu, 3)[2]), (false, Some(29), HERE + 4));
}

#[test]
fn traces() {
    // Every instruction, with the address of the one that was done.
    let (n, frame, cpu) = after(&[0x7001, 0x7002], |c| c.set_sr(0xA700));
    assert_eq!((n, frame, cpu.d(0), cpu.sr()), (9, vec![0xA700, 0, HERE + 2, 0x2024, 0, HERE], 1, 0x2700));
    // Only what goes elsewhere: not MOVEQ and a branch that isn't taken, but BRA, and also what makes the processor fetch anew.
    let mut cpu = machine(&[0x7001, 0x6702, 0x6002, 0, 0x7003]);
    cpu.set_sr(0x6700);
    steps(&mut cpu, 3);
    assert_eq!((exception(&cpu), machine::frame(&cpu, 6)), (Some(9), vec![0x6700, 0, HERE + 8, 0x2024, 0, HERE + 4]));
    for code in [&[0x46FCu16, 0x6700][..], &[0xF4F8], &[0xF518], &[0xF248, 15, 4], &[0xF327], &[0xF227, 0xE001], &[0x4E7A, 0x0801], &[0x4E71]] {
        assert_eq!(after(code, |c| c.set_sr(0x6700)).0, 9, "{code:x?}");
    }
    // Moves between registers of the FPU don't.
    let mut cpu = machine(&[0xF200, 0x0080]);
    cpu.set_sr(0x6700);
    cpu.step();
    assert_eq!(exception(&cpu), None);
    // One that is refused isn't traced; one that traps is, afterwards: the handler's frame then has the trace's address below it.
    let (n, frame, _) = after(&[0x4AFC], |c| c.set_sr(0xA700));
    assert_eq!((n, frame[0]), (4, 0xA700));
}

#[test]
fn special_registers() {
    // MOVEC to and from each: which bits stay.
    let all = [
        (0x000, 7),
        (0x001, 7),
        (0x002, 0x8000_8000),
        (0x003, 0xC000u32 & 0x4000),
        (0x004, 0xFFFF_6364),
        (0x007, 0xFFFF_6364),
        (0x800, !0),
        (0x801, !0),
        (0x803, !0),
        (0x805, !0),
        (0x806, 0xFFFF_FE00),
        (0x807, 0xFFFF_FE00),
    ];
    for (n, bits) in all {
        let mut cpu = machine(&[0x4E7B, n, 0x4E7A, 0x1000 | n]);
        // Without the bits that switch the MMU on.
        let v = if matches!(n, 3..=7) { !0x8000 } else { !0 };
        cpu.set_d(0, v);
        steps(&mut cpu, 2);
        assert_eq!((cpu.d(1), cpu.pc()), (bits, CODE + 8), "{n:x}");
    }
    // Those of a 68020 and a 68030 aren't there.
    for n in [0x802, 0x808, 0x008, 0xFFF] {
        assert_eq!(after(&[0x4E7A, n], |_| ()).0, 4, "{n:x}");
    }
    // Vectors are where VBR says.
    let mut cpu = machine(&[0x4E7B, 0x0801, 0x4E40]);
    cpu.set_d(0, 0x5000);
    set(&mut cpu, 0x5080, 0x6000);
    steps(&mut cpu, 2);
    assert_eq!(cpu.pc(), 0x6000);
}

#[test]
fn devices() {
    // MOVE.L from an odd place and to one: a device only sees what fits. CLR writes without reading.
    let mut cpu = machine(&[0x2028, 1, 0x2140, 2, 0x4290, 0x4E70]);
    cpu.set_a(0, DEVICE);
    steps(&mut cpu, 4);
    let seen = [(1, 0, None), (2, 1, None), (4, 0, None), (2, 1, Some(0xA1A1)), (4, 1, Some(0xB2A1)), (0, 2, Some(0))];
    assert_eq!(cpu.bus.seen.iter().map(|(at, size, v)| (at - DEVICE, *size, *v)).collect::<Vec<_>>(), seen);
    assert_eq!(cpu.bus.resets, 1);
    // An interrupt that a device asks for comes right after the access, in the middle of a block.
    let mut cpu = machine(&[0x46FC, 0x2000, 0x2010, 0x7001, 0x7002]);
    cpu.set_a(0, DEVICE);
    cpu.bus.level = 4;
    cpu.run(2);
    assert_eq!((exception(&cpu), word(&cpu, cpu.a(7) + 4)), (Some(28), HERE + 6));
}
