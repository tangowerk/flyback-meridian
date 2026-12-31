//! The FPU by hand, as section 9 of the 68040's manual has it: what it leaves to software, with which exception and which frames. QEMU
//! calculates all of that instead.

mod machine;

use luneo_beam_m68040::float::Float;
use machine::*;

const HERE: u16 = CODE as u16;

fn number(f: f64) -> Float {
    Float::from_double(f.to_bits())
}

/// FSAVE -(A7) in the handler: the frame's long words, and the number of the exception.
fn state(cpu: &mut Machine) -> (Option<u32>, Vec<u32>) {
    let n = exception(cpu);
    let mut on = cpu.clone();
    let at = on.pc();
    words(&mut on, at, &[0xF327]);
    on.changed(at, 2);
    on.step();
    let first = long(&on, on.a(7));
    let count = match first >> 16 & 0xFF {
        0x30 => 13,
        0x60 => 25,
        _ => 1,
    };
    (n, (0..count).map(|i| long(&on, on.a(7) + 4 * i)).collect())
}

/// FPCR with these exceptions enabled.
fn with(cpu: &mut Machine, fpcr: u32) {
    cpu.fpu.fpcr = fpcr;
}

#[test]
fn functions_are_software() {
    // FSIN.X FP1,FP2; FMOVECR #0,FP2; FSIN.D (A0),FP2: format 2, the next instruction, and where the number is.
    for (code, address) in [(&[0xF200u16, 0x050E][..], 0u32), (&[0xF200, 0x5D00], 0), (&[0xF210, 0x550E], 0x4000)] {
        let mut cpu = machine(code);
        cpu.set_a(0, 0x4000);
        cpu.fpu.r[1] = number(1.5);
        cpu.fpu.r[2] = number(7.0);
        cpu.step();
        assert_eq!(frame(&cpu, 6), [0x2700, 0, HERE + 4, 0x202C, 0, address as u16], "{code:x?}");
        assert_eq!((exception(&cpu), cpu.fpu.r[2]), (Some(11), number(7.0)));
        assert_eq!(cpu.fpu.fpiar, CODE);
        let (_, state) = state(&mut cpu);
        assert_eq!((state.len(), state[0], state[4] >> 16), (13, 0x4130_0000, code[1] as u32), "{code:x?}");
        if address == 0 && code[1] == 0x050E {
            let [a, b, c] = number(1.5).to_words();
            assert_eq!(state[10..13], [a, b, c]);
        }
    }
    // An instruction that isn't one at all has the short frame of every other line F.
    let mut cpu = machine(&[0xF200, 0x007F]);
    cpu.step();
    assert_eq!((exception(&cpu), frame(&cpu, 4)), (Some(11), vec![0x2700, 0, HERE, 0x2C]));
}

#[test]
fn numbers_that_the_hardware_cant_take() {
    // FMOVE.S of a denormal, FMOVE.P: the next instruction of the FPU meets it, FNOP here. FMOVE.P to memory: at once.
    for code in [&[0xF210u16, 0x4400, 0x4E71, 0xF280, 0][..], &[0xF210, 0x4C00, 0x4E71, 0xF280, 0]] {
        let mut cpu = machine(code);
        cpu.set_a(0, 0x4000);
        set(&mut cpu, 0x4000, 0x0000_0123);
        steps(&mut cpu, 2);
        assert_eq!((cpu.pc(), cpu.fpu.waiting()), (CODE + 6, Some(55)));
        cpu.step();
        assert_eq!(frame(&cpu, 4), [0x2700, 0, HERE + 6, 4 * 55], "{code:x?}");
        let (n, state) = state(&mut cpu);
        assert_eq!((n, state.len(), state[0]), (Some(55), 25, 0x4160_0000));
        // E1 is set, E3 isn't.
        assert_eq!(state[18] >> 25 & 3, 2);
    }
    let mut cpu = machine(&[0xF210, 0x6C00]);
    cpu.set_a(0, 0x4000);
    cpu.step();
    assert_eq!(frame(&cpu, 6), [0x2700, 0, HERE + 4, 0x30DC, 0, 0x4000]);
    // Asked for all of it, the emulator calculates denormals itself.
    let mut cpu = machine(&[0xF210, 0x4400]);
    cpu.fpu.whole = true;
    cpu.set_a(0, 0x4000);
    set(&mut cpu, 0x4000, 0x0000_0123);
    cpu.step();
    assert_eq!((cpu.fpu.waiting(), cpu.fpu.r[0].to_single()), (None, 0x123));
}

#[test]
fn enabled_exceptions() {
    // FADD, FMUL, FDIV and so on, FPn with FP1: which bits, which vector. The register only changes if it was just not exact.
    let inf = f64::INFINITY;
    let all = [
        (0x0422u16, 1.0, 1e-9 / 3.0, 0x200, 49, true),
        (0x0420, 1.0, 0.0, 0x400, 50, false),
        (0x0422, inf, -inf, 0x2000, 52, false),
        (0x0423, 0.0, inf, 0x2000, 52, false),
        (0x0404, 0.0, -1.0, 0x2000, 52, false),
    ];
    for (op, d, s, bit, vector, is_written) in all {
        for enabled in [false, true] {
            let mut cpu = machine(&[0xF200, op, 0xF280, 0]);
            with(&mut cpu, if enabled { bit } else { 0 });
            (cpu.fpu.r[0], cpu.fpu.r[1]) = (number(d), number(s));
            steps(&mut cpu, 2);
            assert_eq!(cpu.fpu.fpsr & 0xFF00, bit, "{op:x}");
            assert_eq!(exception(&cpu), enabled.then_some(vector), "{op:x}");
            if enabled {
                assert_eq!(cpu.fpu.r[0] == number(d), !is_written, "{op:x}");
                assert_eq!(frame(&cpu, 4)[1..], [0, HERE + 4, 4 * vector as u16]);
                assert_eq!(state(&mut cpu).1.len(), if vector == 49 { 25 } else { 13 }, "{op:x}");
            }
        }
    }
}

#[test]
fn too_large_and_too_small() {
    // Always an exception, whatever FPCR says, as software has to make the result. FSMUL.X FP1,FP0, and FMOVE.S FP0,(A0).
    for (a, bit, vector) in [(1e30, 0x1000, 53), (1e-30, 0x800, 51)] {
        let mut cpu = machine(&[0xF200, 0x0463, 0xF280, 0]);
        (cpu.fpu.r[0], cpu.fpu.r[1]) = (number(a), number(a));
        steps(&mut cpu, 2);
        assert_eq!((exception(&cpu), cpu.fpu.fpsr & 0x1800, cpu.fpu.r[0]), (Some(vector), bit, number(a)));
        let (_, state) = state(&mut cpu);
        // E3, as the last stage found it.
        assert_eq!((state.len(), state[18] >> 25 & 3), (25, 1));
        let mut cpu = machine(&[0xF210, 0x6400]);
        cpu.set_a(0, 0x4000);
        cpu.fpu.r[0] = number(if vector == 53 { 1e300 } else { 1e-300 });
        cpu.step();
        assert_eq!(frame(&cpu, 6), [0x2700, 0, HERE + 4, 0x3000 | (4 * vector as u16), 0, 0x4000]);
    }
}

#[test]
fn conditions_without_an_order() {
    // FCMP with a NAN, then FBGT: false, and BSUN. If that is enabled, the branch itself is refused, and may be done again.
    for enabled in [false, true] {
        let mut cpu = machine(&[0xF200, 0x0438, 0xF292, 0x0010, 0x7001]);
        with(&mut cpu, if enabled { 0x8000 } else { 0 });
        (cpu.fpu.r[0], cpu.fpu.r[1]) = (number(1.0), Float::NOTHING);
        steps(&mut cpu, 2);
        assert_eq!(cpu.fpu.fpsr & 0x0100_8080, 0x0100_8080);
        assert_eq!((exception(&cpu), cpu.pc()), if enabled { (Some(48), HANDLERS + 16 * 48) } else { (None, CODE + 8) });
        if enabled {
            assert_eq!(frame(&cpu, 4)[2..], [HERE + 4, 4 * 48]);
        }
    }
    // FBNE doesn't mind.
    let mut cpu = machine(&[0xF200, 0x0438, 0xF28E, 0x0010]);
    with(&mut cpu, 0x8000);
    (cpu.fpu.r[0], cpu.fpu.r[1]) = (number(1.0), Float::NOTHING);
    steps(&mut cpu, 2);
    assert_eq!((cpu.pc(), cpu.fpu.fpsr & 0x8000), (CODE + 6 + 0x10, 0));
}

#[test]
fn loops_of_the_fpu() {
    // FDBF D0: as DBF. FDBEQ, which is true: goes on, D0 stays.
    for (condition, count, to, left) in [(0u16, 0x1_0002u32, 0u32, 0x1_0001u32), (0, 0x1_0000, 6, 0x1_FFFF), (1, 5, 6, 5)] {
        let mut cpu = machine(&[0xF248, condition, 0xFFFC]);
        cpu.fpu.fpsr = 0x0400_0000;
        cpu.set_d(0, count);
        cpu.step();
        assert_eq!((cpu.pc(), cpu.d(0)), (CODE + to, left), "{condition} {count:x}");
    }
    // FTRAPcc with a word: behind it, with the address of the instruction.
    let mut cpu = machine(&[0xF27A, 0x000F, 0x1234]);
    cpu.step();
    assert_eq!(frame(&cpu, 6), [0x2700, 0, HERE + 6, 0x201C, 0, HERE]);
}

#[test]
fn states_that_come_back() {
    // Nothing was calculated: FSAVE says so. Then an idle one, and FRESTORE of nothing is a reset.
    let mut cpu = machine(&[]);
    assert_eq!(state(&mut cpu).1, [0]);
    cpu.fpu.r[3] = number(2.0);
    words(&mut cpu, CODE, &[0xF200, 0x0C00]);
    cpu.step();
    assert_eq!(state(&mut cpu).1, [0x4100_0000]);
    let mut cpu = machine(&[0xF200, 0x0C00, 0xF350]);
    cpu.set_a(0, 0x4000);
    cpu.fpu.r[3] = number(2.0);
    steps(&mut cpu, 2);
    assert!(cpu.fpu.r[0].is_nan() && cpu.fpu.fpcr == 0);
    // A handler that saves, corrects and restores: FSAVE -(A7), BCLR E3, FRESTORE (A7)+, RTE.
    let mut cpu = machine(&[0xF200, 0x0463, 0xF280, 0, 0x7007]);
    (cpu.fpu.r[0], cpu.fpu.r[1]) = (number(1e30), number(1e30));
    words(&mut cpu, HANDLERS + 16 * 53, &[0xF327, 0x08AF, 1, 72, 0xF35F, 0x4E73]);
    steps(&mut cpu, 8);
    assert_eq!((cpu.d(0), cpu.fpu.waiting(), cpu.a(7)), (7, None, STACK));
    // A state of another processor.
    let mut cpu = machine(&[0xF350]);
    cpu.set_a(0, 0x4000);
    set(&mut cpu, 0x4000, 0x1F18_0000);
    cpu.step();
    assert_eq!((exception(&cpu), frame(&cpu, 4)[2..].to_vec()), (Some(14), vec![HERE, 56]));
}

#[test]
fn registers_in_memory() {
    // FMOVEM.L FPCR/FPSR/FPIAR,-(A0) and back with (A0)+: in this order, upwards.
    let mut cpu = machine(&[0xF220, 0xBC00, 0xF218, 0x9C00]);
    cpu.set_a(0, 0x4000);
    (cpu.fpu.fpcr, cpu.fpu.fpsr, cpu.fpu.fpiar) = (0x10, 0x0F00_0000, 0x1234);
    cpu.step();
    assert_eq!((cpu.a(0), long(&cpu, 0x3FF4), long(&cpu, 0x3FF8), long(&cpu, 0x3FFC)), (0x3FF4, 0x10, 0x0F00_0000, 0x1234));
    set(&mut cpu, 0x3FFC, 0x77);
    cpu.step();
    assert_eq!((cpu.a(0), cpu.fpu.fpiar), (0x4000, 0x77));
    // FMOVEM.X FP0/FP7,-(A0): FP0 is the lowest. FMOVE.L FPSR,D1.
    let mut cpu = machine(&[0xF220, 0xE081, 0xF201, 0xA800]);
    cpu.set_a(0, 0x4000);
    (cpu.fpu.r[0], cpu.fpu.r[7]) = (number(1.0), number(-2.0));
    cpu.step();
    assert_eq!((cpu.a(0), long(&cpu, 0x4000 - 24), long(&cpu, 0x4000 - 12)), (0x4000 - 24, 0x3FFF_0000, 0xC000_0000));
    cpu.fpu.fpsr = 0x0400_0008;
    cpu.step();
    assert_eq!(cpu.d(1), 0x0400_0008);
}

#[test]
fn integers_out_of_range() {
    // FMOVE.W FP0,(A0), whatever FPCR says. The smallest number of all is one too many for the hardware, though it would fit.
    for (f, bad) in [(32767.0, false), (32768.0, true), (-32767.0, false), (-32768.0, true), (f64::NAN, true)] {
        let mut cpu = machine(&[0xF210, 0x7000]);
        cpu.set_a(0, 0x4000);
        cpu.fpu.r[0] = number(f);
        cpu.step();
        assert_eq!((exception(&cpu), cpu.fpu.fpsr & 0x2000), if bad { (Some(52), 0x2000) } else { (None, 0) }, "{f}");
        assert!(!bad || frame(&cpu, 6) == [0x2700, 0, HERE + 4, 0x30D0, 0, 0x4000]);
        // As the software would have it.
        let mut cpu = machine(&[0xF210, 0x7000]);
        cpu.fpu.whole = true;
        cpu.set_a(0, 0x4000);
        cpu.fpu.r[0] = number(f);
        cpu.step();
        assert_eq!((exception(&cpu), cpu.fpu.fpsr & 0x2000 != 0), (None, bad && f != -32768.0), "{f}");
    }
}

#[test]
fn only_some_conditions_mind_what_isnt_a_number() {
    // FBcc.W with BSUN enabled, after something that isn't a number: 16 to 31 trap, 0 to 15 don't, and don't say so either.
    for condition in 0..32u16 {
        let mut cpu = machine(&[0xF280 | condition, 0x10]);
        with(&mut cpu, 0x8000);
        cpu.fpu.fpsr = 0x0100_0000;
        cpu.step();
        let minds = condition >= 16;
        assert_eq!(exception(&cpu), minds.then_some(48), "{condition}");
        assert_eq!(cpu.fpu.fpsr & 0x8080, if minds { 0x8080 } else { 0 }, "{condition}");
    }
}

#[test]
fn an_fpu_that_was_used_isnt_empty() {
    // FSAVE after a reset has the frame of nothing, after one that changed something that of nothing special. FNOP doesn't.
    for (code, first) in [(&[][..], 0u32), (&[0xF200, 0x9000], 0x4100_0000), (&[0xF210, 0xF001], 0x4100_0000), (&[0xF210, 0xD001], 0x4100_0000), (&[0xF280, 0], 0)] {
        let mut all = code.to_vec();
        all.push(0xF327);
        let mut cpu = machine(&all);
        cpu.set_a(0, 0x4000);
        steps(&mut cpu, 1 + !code.is_empty() as usize);
        assert_eq!(long(&cpu, cpu.a(7)), first, "{code:x?}");
    }
}
