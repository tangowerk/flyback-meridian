//! Memory full of anything: nothing may panic, and blocks of instructions must do the same as one instruction after the other, whatever a
//! program does to itself, to its tables and to its vectors.

mod cases;
mod machine;

use cases::Random;
use luneo_beam_m68040::Cpu;
use machine::*;

/// How many programs: more with the variable of this name, for a long search.
const COUNT: &str = "DAMAGE";
const TABLES: u32 = 0xF_F000;

/// Mostly instructions that calculate and store near A0 to A6, some that jump, and some of anything.
fn wild(seed: u32) -> Machine {
    let mut r = Random::new(seed);
    let mut cpu = Cpu::new(Board::default(), vec![0; 1 << 20]);
    let tables = seed.is_multiple_of(3);
    for at in (0..0x1_0000).step_by(2) {
        let w = match r.below(12) {
            0..=2 => r.next() as u16,
            3 => 0x6000 | ((r.below(16) << 8) | (r.below(128) * 2)) as u16,
            4 => 0x51C8 | r.below(8) as u16,
            5 => 0xF200 | r.below(64) as u16,
            6 => r.below(0x80) as u16 * 2,
            7 => 0x4E70 | r.below(16) as u16,
            _ => (r.below(14) << 12 | r.below(0x1000)) as u16,
        };
        words(&mut cpu, at, &[w]);
    }
    set(&mut cpu, 0, 0x9000);
    set(&mut cpu, 4, 0x1000);
    for n in 2..64 {
        // Handlers are anywhere, now and then at an odd address or where nothing is.
        let at = if r.below(30) == 0 { r.next() } else { 0x1000 + r.below(0x3000) * 2 };
        set(&mut cpu, 4 * n, at);
    }
    if tables {
        // Root, pointers and pages in ROM, mostly right. Not in RAM: a program that changes them without PFLUSH gets the new ones sooner or
        // later, and that is allowed to be different.
        for i in 0..0x400 {
            let to = match i {
                0..128 => TABLES + 0x202,
                128..256 => TABLES + 0x402 + (i & 3) * 0x100,
                _ => (i & 31) << 12 | if r.below(4) == 0 { r.below(0x400) << 2 } else { 1 },
            };
            set(&mut cpu, TABLES + 4 * i, if r.below(100) == 0 { r.next() & !3 } else { to });
        }
    }
    cpu.reset();
    if tables {
        words(&mut cpu, 0x1000, &[0x4E7B, 0x0807, 0x4E7B, 0x0806, 0x4E7B, 0x1003]);
        cpu.set_d(0, TABLES);
        cpu.set_d(1, if r.below(4) == 0 { 0xC000 } else { 0x8000 });
        steps(&mut cpu, 3);
    }
    cpu.fpu.whole = r.below(2) == 0;
    for i in 0..8 {
        cpu.set_d(i, r.number());
        cpu.fpu.r[i] = r.float();
        cpu.set_a(i, if r.below(8) == 0 { r.next() } else { r.below(0x1_0000) });
    }
    cpu.set_a(7, 0x9000);
    cpu
}

/// Everything that a program can see.
fn sight(cpu: &Machine) -> (Vec<u32>, u32, u16, u64, bool, bool) {
    let fpu = cpu.fpu.r.iter().flat_map(|f| f.to_words());
    let registers = (0..8).flat_map(|i| [cpu.d(i), cpu.a(i)]).chain(fpu).chain([cpu.fpu.fpcr, cpu.fpu.fpsr, cpu.fpu.fpiar, cpu.vbr]);
    (registers.collect(), cpu.pc(), cpu.sr(), cpu.count, cpu.is_halted(), cpu.is_stopped())
}

/// The level that somebody asks for in this round.
fn level(seed: u32, round: u64) -> u8 {
    (seed.wrapping_mul(round as u32) >> 3) as u8 & 7
}

/// The block after which both are different for the first time: what was done one by one, and the words there.
fn story(seed: u32) -> String {
    let mut fast = wild(seed);
    let mut slow = fast.clone();
    for round in 1..40 {
        let until = fast.count + 50 * round;
        while fast.count < until && !fast.is_halted() && !fast.is_stopped() {
            let mut path = String::new();
            fast.run(fast.count + 1);
            while slow.count < fast.count && !slow.is_halted() && !slow.is_stopped() {
                let (pc, sr) = (slow.pc(), slow.sr());
                let code: Vec<_> = (0..6).map(|i| slow.mem.get(pc as usize + 2 * i..).and_then(|m| m.first_chunk()).map_or(0, |b| u16::from_be_bytes(*b))).collect();
                slow.step();
                path += &format!("{pc:x} {sr:x}: {code:04x?} a7 {:x}\n", slow.a(7));
            }
            if sight(&fast) != sight(&slow) {
                return format!("{path}blocks {:x?}\nsteps  {:x?}", sight(&fast), sight(&slow));
            }
        }
        [&mut fast, &mut slow].into_iter().for_each(|c| c.set_level(level(seed, round)));
    }
    "not found again".into()
}

fn try_all(part: u32) {
    let mut done = 0;
    let count = std::env::var(COUNT).map_or(480, |n| n.parse().unwrap());
    for seed in (part..count).step_by(4) {
        let mut fast = wild(seed);
        let mut slow = fast.clone();
        for round in 1..40 {
            let before = fast.count;
            fast.run(before + 50 * round);
            while slow.count < fast.count && !slow.is_halted() && !slow.is_stopped() {
                slow.step();
            }
            if fast.is_halted() || fast.is_stopped() {
                // The clock goes on without instructions.
                assert_eq!((fast.pc(), fast.sr()), (slow.pc(), slow.sr()), "{seed} at {before}");
                break;
            }
            assert!(sight(&fast) == sight(&slow), "{seed} after {before}\n{}", story(seed));
            // Somebody wants something now and then, at the same time in both.
            [&mut fast, &mut slow].into_iter().for_each(|c| c.set_level(level(seed, round)));
        }
        assert!(fast.mem == slow.mem, "{seed}: not the same memory");
        // With tables, those that lead to nowhere are asked twice when a block ends at such an address.
        assert!(seed % 3 == 0 || fast.bus.seen == slow.bus.seen, "{seed}: devices were asked for something else");
        done += fast.count;
    }
    assert!(done > 50_000, "only {done} instructions");
}

#[test]
fn anything_0() {
    try_all(0);
}

#[test]
fn anything_1() {
    try_all(1);
}

#[test]
fn anything_2() {
    try_all(2);
}

#[test]
fn anything_3() {
    try_all(3);
}
