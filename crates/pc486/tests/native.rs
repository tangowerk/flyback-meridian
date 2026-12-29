//! Translated and interpreted, the same program has to do the same, to the last flag. Only on ARM, where the translated code can run:
//! `scripts/arm-test.sh` does that on other computers.
#![cfg(all(target_arch = "aarch64", target_os = "linux"))]

use luneo_beam_pc486::keep::Keeper;
use luneo_beam_pc486::{Bus, Cpu, Map, Planes, Zone};

const PAGES: u32 = 0x20;

/// Behind its memory is a device: what was written there last, and how often it was asked.
#[derive(Clone, Default, PartialEq, Debug)]
struct Board {
    last: u32,
    asked: u32,
    /// Changes the planes.
    way: u32,
}

const PLANES: [u32; 4] = [0, 0xFF, 0xFF00_00FF, !0];

impl Bus for Board {
    fn map(&self, page: u32) -> Map {
        match page {
            // Can't be written.
            0x1F => Map::Rom(page << 12),
            0..PAGES => Map::Ram(page << 12),
            _ => Map::Bus,
        }
    }
    fn read(&mut self, _: &mut [u8], at: u32, _: u8, now: &mut u64) -> u32 {
        *now += 3;
        self.asked += 1;
        self.last ^ at
    }
    fn write(&mut self, mem: &mut [u8], at: u32, size: u8, value: u32, now: &mut u64) {
        *now += [2, 2, 4][size as usize];
        if let Some(p) = self.planes().filter(|p| at.wrapping_sub(p.first).saturating_add(1 << size) <= p.len) {
            for (i, v) in value.to_le_bytes().into_iter().enumerate().take(1 << size) {
                let n = (at - 0x20000) as usize + i;
                let place = &mut mem[p.to as usize + 4 * n..][..4];
                (0..4).filter(|b| p.mask >> (8 * b) & 1 != 0).for_each(|b| place[b] = v);
            }
            return;
        }
        self.last = value ^ at.rotate_left(size as u32);
    }
    fn input(&mut self, _: u16, _: u8, _: &mut u64) -> u32 {
        self.asked
    }
    fn planes(&self) -> Option<Planes> {
        let mask = PLANES[(self.way & 3) as usize];
        (mask != 0).then_some(Planes { first: 0x20000, len: 0x1000, to: 0x1A000, mask, wait: 2 })
    }
    fn output(&mut self, _: &mut [u8], _: u16, _: u8, value: u32, _: &mut u64) -> bool {
        self.way = value;
        self.last = value;
        true
    }
    fn acknowledge(&mut self) -> u8 {
        0x20
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }

    fn number(&mut self) -> u32 {
        match self.below(5) {
            0 => self.below(4),
            1 => (self.below(4)).wrapping_neg(),
            2 => 1 << self.below(32),
            3 => (1 << self.below(32)) - 1,
            _ => self.next() << 3 ^ self.next(),
        }
    }
}

const CODE: u32 = 0x4000;
const HANDLERS: u32 = 0x2000;

/// The byte with the operands and what follows: a register or memory. Where the memory is: data, now and then the code itself, the end of a
/// page, what can't be written, the device.
fn operand(r: &mut Random, reg: u32, big: bool, out: &mut Vec<u8>) {
    if r.below(5) < 2 {
        return out.push((0xC0 | reg << 3 | r.below(8)) as u8);
    }
    let at = match r.below(40) {
        0 => CODE + r.below(300),
        1..4 => 0x9FF0 + r.below(20),
        4 => 0x1F000 + r.below(64),
        5 if big => 0x20000 + r.below(64),
        6 => CODE + 0x800 + r.below(64),
        _ => 0x8000 + r.below(64),
    };
    if big {
        match r.below(4) {
            // [EBX + n], [EBX + ESI * 2 + n]: these are small numbers most of the time.
            0 => out.push((0x80 | reg << 3 | 3) as u8),
            1 => out.extend([(0x80 | reg << 3 | 4) as u8, 0x73]),
            _ => out.push((reg << 3 | 5) as u8),
        }
        out.extend(at.to_le_bytes());
    } else {
        match r.below(4) {
            0 => out.push((0x80 | reg << 3 | r.below(8)) as u8),
            _ => out.push((reg << 3 | 6) as u8),
        }
        out.extend((at as u16).to_le_bytes());
    }
}

/// One instruction, or a few that belong together.
fn instruction(r: &mut Random, big: bool) -> Vec<u8> {
    let mut o = Vec::new();
    // The other size of operands.
    let other = r.below(5) == 0;
    let long = big != other;
    if other {
        o.push(0x66);
    }
    let wide = r.below(3).min(1);
    let number = |r: &mut Random, size: u32, o: &mut Vec<u8>| {
        let n = r.number().to_le_bytes();
        o.extend(&n[..if size == 0 { 1 } else if long { 4 } else { 2 }]);
    };
    let reg = r.below(8);
    match r.below(50) {
        0..4 => {
            o.push((r.below(8) << 3 | r.below(2) << 1 | wide) as u8);
            operand(r, reg, big, &mut o);
        }
        4 => {
            o.push((r.below(8) << 3 | 4 | wide) as u8);
            number(r, wide, &mut o);
        }
        5 | 6 => {
            o.push(0x80 | wide as u8);
            operand(r, reg, big, &mut o);
            number(r, wide, &mut o);
        }
        7 => {
            o.push(0x83);
            operand(r, reg, big, &mut o);
            o.push(r.number() as u8);
        }
        8 | 9 => o.push((0x40 | r.below(16)) as u8),
        10..12 => {
            o.push(0xFE | wide as u8);
            let what = r.below(2);
            operand(r, what, big, &mut o);
        }
        12..16 => {
            o.push((0x88 | r.below(4)) as u8);
            operand(r, reg, big, &mut o);
        }
        16 => {
            o.push(0xC6 | wide as u8);
            operand(r, 0, big, &mut o);
            number(r, wide, &mut o);
        }
        17 => {
            o.push((0xB0 | wide << 3 | reg) as u8);
            number(r, wide, &mut o);
        }
        18 => {
            o.push(0x84 | wide as u8);
            operand(r, reg, big, &mut o);
        }
        19 => {
            o.push(0xF6 | wide as u8);
            let what = r.below(6);
            operand(r, what, big, &mut o);
            if what < 2 {
                number(r, wide, &mut o);
            }
        }
        20 | 21 => {
            o.push([0xC0, 0xD0, 0xD2][r.below(3) as usize] | wide as u8);
            let by_number = o[o.len() - 1] & 0xFE == 0xC0;
            operand(r, reg, big, &mut o);
            if by_number {
                o.push(r.next() as u8);
            }
        }
        22 => {
            o.extend([0x0F, [0xA4, 0xAC][r.below(2) as usize]]);
            operand(r, reg, big, &mut o);
            o.push(r.next() as u8);
        }
        23 => {
            o.extend([0x0F, [0xB6, 0xB7, 0xBE, 0xBF][r.below(4) as usize]]);
            operand(r, reg, big, &mut o);
        }
        24 => {
            o.extend([0x0F, (0x90 | r.below(16)) as u8]);
            operand(r, 0, big, &mut o);
        }
        25 => {
            o.extend([0x0F, 0xAF]);
            operand(r, reg, big, &mut o);
        }
        26 => {
            let short = r.below(2);
            o.push(0x69 | (short << 1) as u8);
            operand(r, reg, big, &mut o);
            if short == 1 { o.push(r.number() as u8) } else { number(r, 1, &mut o) }
        }
        27 => {
            // LEA of memory only.
            let mut rest = vec![0xC0];
            while rest[0] >= 0xC0 {
                rest.clear();
                operand(r, reg, big, &mut rest);
            }
            o.push(0x8D);
            o.extend(rest);
        }
        // PUSH and POP together, so that the stack stays where it is.
        28 => {
            let size = o.clone();
            o.push((0x50 | r.below(8)) as u8);
            o.extend(size);
            o.push((0x58 | [0, 1, 2, 3, 5, 6, 7][r.below(7) as usize]) as u8);
        }
        29 => {
            let size = o.clone();
            o.extend([0x6A, r.next() as u8]);
            o.extend(size);
            o.push(0x58);
        }
        30 => o.push([0x90, 0x98, 0x99, 0xF8, 0xF9, 0xF5, 0x9F, 0x9E, 0x27, 0x97, 0x93][r.below(11) as usize]),
        31 => {
            o.push(0x86 | wide as u8);
            operand(r, reg, big, &mut o);
        }
        // Over some bytes, whatever they are.
        32 => o.extend([(0x70 | r.below(16)) as u8, r.below(12) as u8]),
        // PUSH and POP in memory.
        33 | 34 => {
            let size = o.clone();
            for (code, reg) in [(0xFF, 6), (0x8F, 0)] {
                o.push(code);
                operand(r, reg, big, &mut o);
                if code == 0xFF {
                    o.extend(&size);
                }
            }
        }
        // From a segment register, and back to one: ES, DS, FS, GS.
        35 | 36 => {
            let size = o.clone();
            let from = [0x06, 0x0E, 0x16, 0x1E, 0xA0, 0xA8][r.below(6) as usize];
            let to = [0x07, 0x1F, 0xA1, 0xA9][r.below(4) as usize];
            if from >= 0xA0 {
                o.push(0x0F);
            }
            o.push(from);
            o.extend(size);
            if to >= 0xA0 {
                o.push(0x0F);
            }
            o.push(to);
        }
        37 => {
            o.push(0x8C);
            let what = r.below(6);
            operand(r, what, big, &mut o);
        }
        // To one: a small number, that later addresses stay in memory; and back again.
        38 => {
            let what = [0, 3, 4, 5][r.below(4) as usize];
            o.clear();
            if big {
                o.push(0x66);
            }
            o.extend([0xB8 | reg as u8, if big { 0x10 } else { r.below(4) as u8 }, 0, 0x8E, (0xC0 | what << 3 | reg) as u8]);
        }
        39 => {
            let code = [&[0xC4][..], &[0xC5], &[0x0F, 0xB4], &[0x0F, 0xB5]][r.below(4) as usize];
            let mut rest = vec![0xC0];
            while rest[0] >= 0xC0 {
                rest.clear();
                operand(r, reg, big, &mut rest);
            }
            o.extend(code);
            o.extend(rest);
        }
        // ENTER and LEAVE.
        40 => {
            let size = o.clone();
            o.extend([0xC8, r.below(32) as u8, 0, (r.below(8) == 0) as u8]);
            o.extend(size);
            o.push(0xC9);
        }
        41 => o.extend([[0xE2, 0xE3, 0xE1][r.below(3) as usize], r.below(12) as u8]),
        // MOV CL, and something by CL.
        42 => {
            o.splice(0..0, [0xB1, r.below(40) as u8]);
            o.push(0xD2 | wide as u8);
            operand(r, reg, big, &mut o);
        }
        // Strings, once or a few times, with addresses in the data.
        43..46 => {
            o.clear();
            for index in [0xBE, 0xBF] {
                let at = (0x8000 + r.below(64) + if r.below(12) == 0 { 0x2000 - 32 } else { 0 }).to_le_bytes();
                o.push(index);
                o.extend(&at[..if big { 4 } else { 2 }]);
            }
            if other {
                o.push(0x66);
            }
            if r.below(4) == 0 {
                o.splice(0..0, [0xB9, 5, 0, 0, 0].into_iter().take(if big { 5 } else { 3 }));
                o.push(0xF3);
            }
            o.push([0xA4, 0xAA, 0xAC, 0xA6, 0xAE][r.below(5) as usize] | wide as u8);
        }
        46 => o.push([0xFC, 0xFD, 0xFA, 0xD7, 0xEC, 0xEE, 0xEE][r.below(7) as usize]),
        // A far call to a far return behind it, which nobody jumps over: CALL FAR 0:x, or 8:x; JMP; RETF.
        47 if !big => {
            o.clear();
            o.extend([0x0E, 0xE8, 2, 0, 0xEB, 1, 0xCB]);
        }
        // Writes that go to the device most of the time.
        48 | 49 if big => {
            o.push(0x88 | wide as u8);
            o.push((reg << 3 | 5) as u8);
            o.extend((0x20000 + r.below(0x1004)).to_le_bytes());
        }
        // Keeps the registers for addresses small: AND EBX,3Fh or AND ESI,3Fh.
        _ => {
            o.clear();
            o.extend([0x83, [0xE3, 0xE6][r.below(2) as usize], 0x3F]);
        }
    }
    o
}

/// Switched to 32 bits if `big`, about to run at CODE. Whatever goes wrong begins again there.
fn machine(code: &[u8], big: bool) -> Cpu<Board> {
    let mut cpu = Cpu::new(Board::default(), luneo_beam_pc486::memory((PAGES as usize) << 12));
    (0..6).for_each(|i| cpu.set_real(i, 0));
    cpu.mem[CODE as usize..][..code.len()].copy_from_slice(code);
    let mut put = |at: u32, bytes: &[u8]| cpu.mem[at as usize..][..bytes.len()].copy_from_slice(bytes);
    for n in 0..64 {
        let at = HANDLERS + 16 * n;
        if big {
            // A gate to the handler: MOV ESP,7000h; JMP CODE.
            let [a, b, ..] = at.to_le_bytes();
            put(0x400 + 8 * n, &[a, b, 8, 0, 0, 0x8E, 0, 0]);
            put(at, &[0xBC, 0, 0x70, 0, 0, 0xE9]);
            put(at + 6, &(CODE.wrapping_sub(at + 10)).to_le_bytes());
        } else {
            put(4 * n, &(at as u16).to_le_bytes());
            put(at, &[0xBC, 0, 0x70, 0xE9]);
            put(at + 4, &(CODE as u16).wrapping_sub(at as u16 + 6).to_le_bytes());
        }
    }
    (cpu.eip, cpu.r[4]) = (CODE, 0x7000);
    if big {
        // Nothing, code and data of 4 GB; one of 64 KB in place of ES, where some things aren't.
        put(0x1008, &[0xFF, 0xFF, 0, 0, 0, 0x9B, 0xCF, 0, 0xFF, 0xFF, 0, 0, 0, 0x93, 0xCF, 0]);
        put(0x1100, &[0x17, 0, 0, 0x10, 0, 0, 0xFF, 1, 0, 4, 0, 0]);
        // LGDT [1100h]; LIDT [1106h]; MOV EAX,CR0; OR AL,1; MOV CR0,EAX; JMP 8:1220h.
        put(0x1200, &[0x0F, 0x01, 0x16, 0x00, 0x11, 0x0F, 0x01, 0x1E, 0x06, 0x11, 0x0F, 0x20, 0xC0, 0x0C, 1, 0x0F, 0x22, 0xC0, 0xEA, 0x20, 0x12, 8, 0]);
        // MOV AX,10h; MOV DS,AX; ES; SS; MOV ESP,7000h; JMP CODE.
        put(0x1220, &[0x66, 0xB8, 0x10, 0, 0x8E, 0xD8, 0x8E, 0xC0, 0x8E, 0xD0, 0xBC, 0, 0x70, 0, 0, 0xE9]);
        put(0x1230, &CODE.wrapping_sub(0x1234).to_le_bytes());
        cpu.eip = 0x1200;
        while cpu.eip != CODE {
            cpu.run(cpu.count + 1);
            assert!(!cpu.shut_down);
        }
    }
    cpu
}

fn state(cpu: &mut Cpu<Board>) -> Vec<u8> {
    let mut k = Keeper::writer(Vec::new());
    cpu.keep_state(&mut k);
    k.written()
}

fn compare(round: u64) -> usize {
    if std::env::var("TRACE").is_ok() { eprintln!("round {round}"); }
    let mut r = Random(round);
    let big = r.below(2) == 0;
    let mut code = Vec::new();
    for _ in 0..4 + r.below(30) {
        code.extend(instruction(&mut r, big));
    }
    // A call to a RET, now and then through a register; and back to the beginning.
    if big {
        code.extend([0xE8, 1, 0, 0, 0, 0x90, 0x83, 0xC4, 4]);
        code.push(0xE9);
        code.extend((code.len() as u32 + 4).wrapping_neg().to_le_bytes());
    } else {
        code.extend([0xE8, 1, 0, 0x90, 0x83, 0xC4, 2]);
        code.push(0xE9);
        code.extend((code.len() as u16 + 2).wrapping_neg().to_le_bytes());
    }
    let (mut one, mut other) = (machine(&code, big), machine(&code, big));
    one.translate_into(Zone::of_linux(1 << 20));
    let mut steps = 0;
    for _ in 0..40 {
        let until = one.count + 1 + r.below(3000) as u64;
        one.intr = r.below(6) == 0;
        other.intr = one.intr;
        one.run(until);
        other.run(until);
        // `state` lets both forget their blocks, so it isn't asked each time.
        let same = (one.count, one.eip, one.r, one.eflags(), &one.bus) == (other.count, other.eip, other.r, other.eflags(), &other.bus) && one.mem == other.mem;
        assert!(same, "{round}, 32 bits: {big}\n{:x?}\n{:x?}\n{:x?}\n{:?}, {:?}, {}\ncode {code:02x?}",
            (one.count, one.eip, &one.r[..8], one.eflags()), (other.count, other.eip, &other.r[..8], other.eflags()), one.mem.iter().zip(&other.mem).enumerate().filter(|(_, (a, b))| a != b).take(4).collect::<Vec<_>>(), one.bus, other.bus, one.mem == other.mem);
        if one.halted || one.shut_down {
            break;
        }
        steps += 1;
    }
    let words = one.translated();
    assert!(state(&mut one) == state(&mut other), "{round}: something inside");
    // Some stop at once, or do nothing but fail.
    if words > 100 { steps } else { 0 }
}

/// `ROUNDS=20000` for a long run, `FROM=n` for a single one with `ROUNDS=1`.
#[test]
fn the_same_as_the_interpreter() {
    let number = |name: &str, usual| std::env::var(name).map_or(usual, |r| r.parse().unwrap());
    let (from, rounds) = (number("FROM", 0), number("ROUNDS", 400));
    let steps: usize = std::thread::scope(|s| {
        let threads: Vec<_> = (0..rounds.min(4)).map(|n| s.spawn(move || (from + n..from + rounds).step_by(4).map(compare).sum::<usize>())).collect();
        threads.into_iter().map(|t| t.join().unwrap()).sum()
    });
    assert!(rounds < 100 || steps > rounds as usize * 20, "{steps}");
}
