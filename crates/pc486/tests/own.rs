//! What the other tests don't try: programs that change themselves, interrupts, single steps, pages that go away under a program.

use flyback_pc486::keep::Keeper;
use flyback_pc486::{Bus, Cpu, Map, PE, PG};

#[derive(Clone, Default)]
struct Board {
    out: Vec<u32>,
    asked: usize,
    /// Whether it says how long port 3DAh stays as it is, and how often that was asked.
    tells: bool,
    reads: usize,
}

impl Bus for Board {
    fn map(&self, page: u32) -> Map {
        if page < 0x20 { Map::Ram(page << 12) } else { Map::Bus }
    }
    fn read(&mut self, _: &mut [u8], _: u32, _: u8, _: &mut u64) -> u32 {
        !0
    }
    fn write(&mut self, _: &mut [u8], _: u32, _: u8, _: u32, _: &mut u64) {}
    fn input(&mut self, port: u16, _: u8, now: &mut u64) -> u32 {
        *now += 23;
        self.reads += 1;
        if port == 0x3DA { (*now / 1000 % 16) as u32 } else { !0 }
    }
    fn steady_for(&self, port: u16, now: u64) -> u64 {
        if self.tells && port == 0x3DA { 1000 - now % 1000 } else { 0 }
    }
    fn output(&mut self, _: &mut [u8], _: u16, _: u8, value: u32, _: &mut u64) -> bool {
        self.out.push(value);
        true
    }
    fn acknowledge(&mut self) -> u8 {
        self.asked += 1;
        0x20
    }
}

/// In real mode at 0:1000, the stack below it. Interrupt n goes to 0:2000 + 16 n.
fn machine(code: &[u8]) -> Cpu<Board> {
    let mut cpu = Cpu::new(Board::default(), flyback_pc486::memory(0x20 << 12));
    for n in 0..64 {
        cpu.mem[4 * n..][..2].copy_from_slice(&(0x2000 + 16 * n as u16).to_le_bytes());
    }
    (0..6).for_each(|i| cpu.set_real(i, 0));
    (cpu.eip, cpu.r[4]) = (0x1000, 0x1000);
    cpu.mem[0x1000..][..code.len()].copy_from_slice(code);
    cpu
}

fn run(cpu: &mut Cpu<Board>) {
    let until = cpu.count + 10_000;
    while !cpu.halted && !cpu.shut_down && cpu.count < until {
        cpu.run(until);
    }
}

#[test]
fn changes_the_next_instruction() {
    // MOV BYTE [1006],42h; MOV AL,0; HLT: the number of the second MOV, in the same block.
    let mut cpu = machine(&[0xC6, 0x06, 0x06, 0x10, 0x42, 0xB0, 0x00, 0xF4]);
    run(&mut cpu);
    assert_eq!((cpu.r[0] & 0xFF, cpu.eip), (0x42, 0x1008));
    // Once more, with everything already decoded.
    cpu.mem[0x1006] = 0;
    cpu.changed(0x1006, 1);
    (cpu.eip, cpu.halted, cpu.r[0]) = (0x1000, false, 0);
    run(&mut cpu);
    assert_eq!(cpu.r[0] & 0xFF, 0x42);
}

#[test]
fn changes_a_loop_that_runs() {
    // MOV CX,5; INC AX; INC BYTE [1003] (makes INC CX out of it, then INC DX ...); LOOP; HLT
    let mut cpu = machine(&[0xB9, 5, 0, 0x40, 0xFE, 0x06, 0x03, 0x10, 0xE2, 0xF9, 0xF4]);
    run(&mut cpu);
    // AX once, CX once (one more round), DX, BX, SP, BP.
    assert_eq!((cpu.r[0], cpu.r[2] & 0xFF, cpu.r[3], cpu.r[4], cpu.r[5]), (1, 0x33, 1, 0x1001, 1));
}

/// A block runs as one right up to the end of its segment, and not a byte beyond it.
#[test]
fn up_to_the_end_of_a_segment() {
    // INC AX; INC BX; INC CX; INC DX; JMP back to the first, which ends at `end`. Some run before, to be sure that it is known then.
    let code = [0x40, 0x43, 0x41, 0x42, 0xEB, 0xFA];
    let at = |end: u32| {
        let mut cpu = machine(&[]);
        let eip = end - code.len() as u32;
        cpu.set_real(1, 0x900);
        cpu.mem[0x9000 + eip as usize..][..6].copy_from_slice(&code);
        cpu.eip = eip;
        cpu.mem[0x2000 + 16 * 13..][..1].copy_from_slice(&[0xF4]);
        cpu.run(100);
        let count = cpu.count;
        cpu.run(count + 1);
        (cpu.count - count, [0, 3, 1, 2].map(|i| cpu.r[i]), cpu.eip - eip)
    };
    let far = at(0x8000);
    assert_eq!((far.0, far.2), (5, 0));
    for end in [0x1_0000, 0xFFFF, 0xFFF0, 0xFF80] {
        assert_eq!(at(end), far, "{end:x}");
    }
    // The last of them goes over the end: three run, and it is an exception 13 that finds it.
    let mut cpu = machine(&[]);
    cpu.set_real(1, 0x900);
    cpu.mem[0x1_8FFC..][..5].copy_from_slice(&[0x40, 0x43, 0x41, 0xB8, 1]);
    cpu.mem[0x2000 + 16 * 13] = 0xF4;
    cpu.eip = 0xFFFC;
    cpu.run(100);
    let eip = u16::from_le_bytes([cpu.mem[0xFFA], cpu.mem[0xFFB]]);
    assert_eq!((cpu.halted, [0, 3, 1].map(|i| cpu.r[i]), cpu.eip, eip), (true, [1; 3], 0x20D1, 0xFFFF));
}

#[test]
fn interrupts_wait_for_the_instruction_after_sti() {
    // STI; INC AX; INC BX; HLT. The handler notes AX in CX: MOV CX,AX; IRET.
    let mut cpu = machine(&[0xFB, 0x40, 0x43, 0xF4]);
    cpu.mem[0x2200..][..3].copy_from_slice(&[0x89, 0xC1, 0xCF]);
    cpu.intr = true;
    run(&mut cpu);
    assert_eq!((cpu.r[0], cpu.r[1], cpu.r[3], cpu.bus.asked), (1, 1, 1, 1));
    // HLT wakes up for one, too, and the program goes on behind it.
    cpu.mem[0x1004..][..2].copy_from_slice(&[0x43, 0xF4]);
    cpu.intr = true;
    cpu.run(cpu.count + 100);
    assert_eq!((cpu.r[3], cpu.bus.asked, cpu.eip), (2, 2, 0x1006));
}

#[test]
fn long_strings_can_be_interrupted() {
    // STI; CLD; MOV CX,8000h; MOV DI,8000h; REP STOSB; HLT. The handler notes CX in DX.
    let mut cpu = machine(&[0xFB, 0xFC, 0xB9, 0, 0x80, 0xBF, 0, 0x80, 0xF3, 0xAA, 0xF4]);
    cpu.mem[0x2200..][..3].copy_from_slice(&[0x89, 0xCA, 0xCF]);
    cpu.r[0] = 0x77;
    cpu.run(6000);
    assert!(cpu.count < 11_000 && !cpu.halted);
    cpu.intr = true;
    cpu.run(100_000);
    assert!(cpu.r[2] & 0xFFFF > 0x4000 && cpu.halted, "{:x}", cpu.r[2]);
    assert!(cpu.mem[0x8000..0x1_0000].iter().all(|&b| b == 0x77) && cpu.mem[0x1_0000] == 0);
}

#[test]
fn single_steps() {
    // PUSHF; POP AX; OR AH,1; PUSH AX; POPF; then stepped: NOP; OUT 1,AL; INT 30h; NOP; HLT.
    let mut cpu = machine(&[0x9C, 0x58, 0x80, 0xCC, 0x01, 0x50, 0x9D, 0x90, 0xE6, 1, 0xCD, 0x30, 0x90, 0xF4]);
    // INT 1: INC BX; IRET. INT 30h: INC DX; IRET.
    cpu.mem[0x2010..][..2].copy_from_slice(&[0x43, 0xCF]);
    cpu.mem[0x2300..][..2].copy_from_slice(&[0x42, 0xCF]);
    cpu.r[2] = 0;
    cpu.run(24);
    // After NOP, OUT, the second NOP: not after INT, whose handler runs without. HLT is ended by its own step.
    while cpu.eip != 0x100D && cpu.count < 100 {
        cpu.run(cpu.count + 1);
    }
    assert_eq!((cpu.r[3], cpu.r[2]), (3, 1));
}

#[test]
fn pages_change_under_a_program() {
    let mut cpu = machine(&[]);
    let long = |cpu: &mut Cpu<Board>, at: usize, v: u32| cpu.mem[at..at + 4].copy_from_slice(&v.to_le_bytes());
    // Tables at 10000h: 5000h is first 6000h, then 7000h.
    long(&mut cpu, 0x1_0000, 0x1_1003);
    (0..256).for_each(|i| long(&mut cpu, 0x1_1000 + 4 * i, (i as u32) << 12 | 3));
    long(&mut cpu, 0x1_1000 + 4 * 5, 0x6003);
    cpu.mem[0x6000..][..3].copy_from_slice(&[0xB0, 0x66, 0xC3]);
    cpu.mem[0x7000..][..3].copy_from_slice(&[0xB0, 0x77, 0xC3]);
    // CALL 5000h; MOV BL,AL; MOV DWORD [11014h],7003h; MOV EAX,CR3; MOV CR3,EAX; CALL 5000h; HLT, with 16 bits in protected mode.
    let code = [
        0xE8, 0xFD, 0x3F, 0x88, 0xC3, 0x67, 0x66, 0xC7, 0x05, 0x14, 0x10, 0x01, 0x00, 0x03, 0x70, 0, 0, 0x0F, 0x20, 0xD8, 0x0F, 0x22, 0xD8, 0xE8, 0xE6, 0x3F, 0xF4,
    ];
    cpu.mem[0x1000..][..code.len()].copy_from_slice(&code);
    // GDT: one segment of data with 4 GB, so that the table can be reached: LGDT, PE, MOV DS.
    let start = [0x0F, 0x01, 0x16, 0x40, 0x30, 0x66, 0xB8, 0, 0, 1, 0, 0x0F, 0x22, 0xD8, 0x66, 0xB8, 1, 0, 0, 0x80, 0x0F, 0x22, 0xC0, 0xB8, 8, 0, 0x8E, 0xD8, 0x90, 0x90, 0xE9, 0xDF, 0xDF];
    cpu.mem[0x3000..][..start.len()].copy_from_slice(&start);
    cpu.mem[0x3040..][..6].copy_from_slice(&[15, 0, 0x50, 0x30, 0, 0]);
    cpu.mem[0x3058..][..8].copy_from_slice(&0x00CF_9300_0000_FFFFu64.to_le_bytes());
    cpu.eip = 0x3000;
    run(&mut cpu);
    assert!(cpu.halted && cpu.cr0 & (PE | PG) == PE | PG, "stopped at {:x}", cpu.eip);
    assert_eq!((cpu.r[3] & 0xFF, cpu.r[0] & 0xFF), (0x66, 0x77));
}

/// Goes on in a machine that has just been switched on: nothing is decoded there, and no page is known.
fn moved(cpu: &mut Cpu<Board>) -> Cpu<Board> {
    let mut k = Keeper::writer(Vec::new());
    cpu.keep_state(&mut k);
    let mut new = Cpu::new(Board { out: cpu.bus.out.clone(), asked: cpu.bus.asked, ..Board::default() }, cpu.mem.clone());
    let state = k.written();
    new.keep_state(&mut Keeper::reader(&state));
    new
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n) as usize
    }
}

/// Programs that write into their own loops, copy, wait and are interrupted: the same whether the processor remembers everything or nothing.
/// `ROUNDS=20000` for a long run.
#[test]
fn what_is_remembered_changes_nothing() {
    let rounds = std::env::var("ROUNDS").map_or(600, |r| r.parse().unwrap());
    let looked: usize = std::thread::scope(|s| (0..4).map(|n| s.spawn(move || compare((n..rounds).step_by(4)))).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).sum());
    assert!(looked > rounds as usize * 20, "{looked}");
}

fn compare(rounds: impl Iterator<Item = u64>) -> usize {
    let mut looked = 0;
    for round in rounds {
        let mut r = Random(round);
        // A loop out of these; what they write to is in the loop itself, mostly numbers or the beginning of an instruction.
        let mut code = vec![0xFC, 0xB9, 0x40, 0x00];
        for _ in 0..12 + r.below(20) {
            let place = 0x1004 + r.below(120) as u16;
            let [low, high] = place.to_le_bytes();
            let value = [0x90, 0xC3, 0x40, 0x8A, 0xB8, 0x05, 0xEB, 0x00, 0x43, 0xE9, 0xE8][r.below(11)];
            code.extend(match r.below(12) {
                // MOV [place],value; the same with AL; ADD AX,n; MOV BX,n; INC BYTE [place + 2].
                0 | 1 => vec![0xC6, 0x06, low, high, value],
                2 => vec![0xA2, low, high],
                3 => vec![0x05, value, 0],
                4 => vec![0xBB, value, 1],
                5 => vec![0xFE, 0x06, low, high],
                // MOV SI,..; MOV DI,..; PUSH CX; MOV CX,n; REP MOVSB; POP CX.
                6 => vec![0xBE, value, 0x10, 0xBF, 0, 0x40, 0x51, 0xB9, 0, 3, 0xF3, 0xA4, 0x59],
                // CALL place: often something with a RET.
                7 => vec![0x50, 0xE8, value & 7, 0, 0x58],
                8 => vec![0x74, value & 3],
                // Waits for a number that never comes, some time.
                9 => vec![0x51, 0xB9, 9, 0, 0xA1, 0, 0x50, 0x3B, 0x06, 2, 0x50, 0xE2, 0xF7, 0x59],
                10 => vec![0xFB],
                _ => vec![0x89, 0xC2, 0x01, 0xD0],
            });
        }
        let back = -(code.len() as i32 + 3 - 4);
        code.extend([0xE9, back as u8, (back >> 8) as u8]);
        let mut one = machine(&code);
        // Every exception and interrupt goes on at the loop's beginning.
        (0..64).for_each(|n| one.mem[0x2000 + 16 * n..][..5].copy_from_slice(&[0xBC, 0, 0x10, 0xE9, (0x1004 - (0x2005 + 16 * n as i32)) as u8]));
        (0..64).for_each(|n| one.mem[0x2005 + 16 * n] = ((0x1004 - (0x2006 + 16 * n as i32)) >> 8) as u8);
        (0..64).for_each(|n| one.mem[0x2004 + 16 * n] = (0x1004 - (0x2006 + 16 * n as i32)) as u8);
        let mut other = moved(&mut one);
        for _ in 0..60 {
            let until = one.count + 1 + r.below(700) as u64;
            other = moved(&mut other);
            one.intr = r.below(4) == 0;
            other.intr = one.intr;
            one.run(until);
            other.run(until);
            one.wake();
            other.wake();
            assert_eq!((one.count, one.eip, one.r, one.eflags(), one.halted), (other.count, other.eip, other.r, other.eflags(), other.halted), "{round}: {code:x?}");
            assert!(one.mem == other.mem, "{round}");
            if one.halted || one.shut_down {
                break;
            }
            looked += 1;
        }
    }
    looked
}

/// Waiting takes the time it takes, and ends when something has changed.
#[test]
fn waiting_is_only_counted() {
    // L: INC WORD [5000h]; DEC WORD [5000h]; PUSH AX; POP AX; CMP BYTE [6000h],0; JE L; HLT.
    let code = [0xFF, 0x06, 0, 0x50, 0xFF, 0x0E, 0, 0x50, 0x50, 0x58, 0x80, 0x3E, 0, 0x60, 0, 0x74, 0xEF, 0xF4];
    let mut cpu = machine(&code);
    cpu.run(1_000_000_000_000);
    // Six instructions a round.
    assert!(!cpu.halted && cpu.count >= 1_000_000_000_000 && cpu.count < 1_000_000_000_006 && cpu.count.is_multiple_of(6), "{}", cpu.count);
    cpu.mem[0x6000] = 1;
    cpu.changed(0x6000, 1);
    cpu.run(cpu.count + 100);
    assert!(cpu.halted);
}

/// The same with a round that is longer than what is looked at in one go, and longer than most calls: the processor sleeps then. Beside it one
/// that never may, because somebody writes into its memory all the time.
#[test]
fn a_long_way_round_is_only_counted() {
    // L: MOV CX,300; M: INC WORD [5000h]; PUSH CX; POP AX; DEC WORD [5000h]; LOOP M; CMP BYTE [6000h],0; JE L; INC BX; MOV BYTE [6000h],0; JMP L.
    let code = [
        0xB9, 0x2C, 1, 0xFF, 0x06, 0, 0x50, 0x51, 0x58, 0xFF, 0x0E, 0, 0x50, 0xE2, 0xF4, 0x80, 0x3E, 0, 0x60, 0, 0x74, 0xEA, 0x43, 0xC6, 0x06, 0, 0x60, 0, 0xEB, 0xE2,
    ];
    // Nobody could run so many.
    let mut cpu = machine(&code);
    (0..1000).for_each(|n| cpu.run(1_000_000_000 * (n + 1)));
    assert!(cpu.count >= 1_000_000_000_000 && cpu.count < 1_000_000_000_006, "{}", cpu.count);

    // This one counts its rounds in memory, INC WORD [5002h] before the CMP: it does something, though all registers are the same again.
    let mut counts = code.to_vec();
    counts.splice(15..15, [0xFF, 0x06, 2, 0x50]);
    (counts[25], counts[33]) = (counts[25] - 4, counts[33] - 4);
    assert!(sleeps(&code) > 3000 && sleeps(&counts) == 0);
}

/// How often it was asleep.
fn sleeps(code: &[u8]) -> u32 {
    let (mut one, mut other) = (machine(code), machine(code));
    // The interrupt: INC DX; IRET. A key: MOV BYTE [6000h],1 from outside.
    for cpu in [&mut one, &mut other] {
        (0..256).for_each(|n| cpu.mem[4 * n..][..4].copy_from_slice(&[0, 0x30, 0, 0]));
        cpu.mem[0x3000..0x3002].copy_from_slice(&[0x42, 0xCF]);
        cpu.set_eflags(0x202);
    }
    let mut slept = 0;
    for n in 1..6000u64 {
        for cpu in [&mut one, &mut other] {
            cpu.intr = n % 97 == 0;
            if n % 331 == 0 {
                cpu.wake();
                cpu.mem[0x6000] = 1;
                cpu.changed(0x6000, 1);
            }
            cpu.run(n * 1237 + n % 7);
        }
        other.changed(0x7000, 1);
        assert_eq!(one.count, other.count, "{n}");
        slept += (one.r != other.r) as u32;
        if n % 13 == 0 {
            // Whoever looks wakes it, but only the copy.
            let mut seen = one.clone();
            seen.wake();
            assert_eq!((seen.count, seen.eip, seen.r, seen.eflags()), (other.count, other.eip, other.r, other.eflags()), "{n}");
            assert!(seen.mem == other.mem, "{n}");
        }
    }
    assert_eq!(one.r[3], 18);
    slept
}

/// Whoever asks a port until a bit changes gets there at the same time, whether each question is asked or not.
#[test]
fn asking_a_port_is_only_counted() {
    // L: MOV DX,3DAh; IN AL,DX; TEST AL,8; JZ L; M: IN AL,DX; TEST AL,8; JNZ M; INC BX; JMP L.
    let code = [0xBA, 0xDA, 3, 0xEC, 0xA8, 8, 0x74, 0xF8, 0xEC, 0xA8, 8, 0x75, 0xFB, 0x43, 0xEB, 0xF0];
    let (mut one, mut other) = (machine(&code), machine(&code));
    one.bus.tells = true;
    for n in 1..400u64 {
        // Sometimes the time is over in the middle of it.
        let until = n * 1237 + n % 7;
        one.run(until);
        other.run(until);
        assert_eq!((one.count, one.eip, one.r, one.eflags()), (other.count, other.eip, other.r, other.eflags()), "{n}");
    }
    assert!(one.r[3] > 20 && one.bus.reads * 5 < other.bus.reads, "{} {} {}", one.r[3], one.bus.reads, other.bus.reads);
}

/// An exception whose handler has no code either: time goes on all the same.
#[test]
fn exceptions_without_end_take_time() {
    // JMP FFFFh, where an instruction of two bytes goes over the segment's end; the handler of that exception is there again.
    let mut cpu = machine(&[0xE9, 0xFC, 0xEF]);
    cpu.mem[0xFFFF] = 0;
    cpu.mem[13 * 4..][..4].copy_from_slice(&[0xFF, 0xFF, 0, 0]);
    cpu.run(5000);
    assert!(cpu.count >= 5000 && cpu.count < 5100, "{}", cpu.count);
}

/// A program says that it has nothing to do, as graphical systems on top of DOS do all the time: then nothing runs for a while, but no interrupt waits
/// for that, and any other function of the same interrupt is nothing special.
#[test]
fn naps_when_there_is_nothing_to_do() {
    // STI; loop: MOV AX,1689h; INT 2Fh; INC BX; JMP loop. The handlers: IRET, and INC DX; IRET.
    let rounds = |vector: u8, ax: u8, ask: bool| {
        let mut cpu = machine(&[0xFB, 0xB8, ax, 0x16, 0xCD, vector, 0x43, 0xEB, 0xF8]);
        cpu.mem[0x2000 + 16 * vector as usize] = 0xCF;
        cpu.mem[0x2200..][..2].copy_from_slice(&[0x42, 0xCF]);
        cpu.r[2] = 0;
        while cpu.count < 1_000_000 {
            cpu.intr = ask && cpu.bus.asked < 100;
            cpu.run(cpu.count + 5000);
        }
        (cpu.r[3], cpu.r[2])
    };
    let (idle, asked) = (rounds(0x2F, 0x89, false), rounds(0x2F, 0x89, true));
    assert!((10..20).contains(&idle.0) && idle.1 == 0, "{idle:?}");
    // Each request ended a nap.
    assert!(asked.0 >= 100 && asked.1 == 100, "{asked:?}");
    assert!(rounds(0x2F, 0x80, false).0 > 10_000);
    // The one of DOS.
    assert_eq!(rounds(0x28, 0, false), idle);
}
