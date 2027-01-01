//! The signal processor uPD77C25 that is in the chips DSP-1 to DSP-4, and its larger sister in ST010 and ST011: written from the tables in fullsnes. Its programs are the chips' makers', so
//! they aren't here: whoever has them gets the chips exactly as they were.
//!
//! An instruction is a cycle. The console sees two registers, one for data and one that says whether the chip waits for it.

use alloc::{boxed::Box, sync::Arc, vec::Vec};

use crate::state::kept;

/// What is in its ROMs.
pub struct Program {
    code: Vec<u32>,
    data: Vec<u16>,
    /// One of the larger chips.
    large: bool,
}

pub const SMALL: usize = 2048 * 3 + 1024 * 2;
pub const LARGE: usize = 16384 * 3 + 2048 * 2;

impl Program {
    pub fn is_large(&self) -> bool {
        self.large
    }

    /// Code first, then data. Old files have the upper byte of everything first; all programs begin by waiting for somebody, which tells.
    pub fn read(file: &[u8]) -> Option<Program> {
        let large = match file.len() {
            SMALL => false,
            LARGE => true,
            _ => return None,
        };
        let (code, data) = file.split_at(if large { 16384 * 3 } else { 2048 * 3 });
        let turned = code.as_chunks::<3>().0.iter().take(4).any(|c| c[0] == 0x97 && c[1] == 0xC0);
        let number = |bytes: &[u8]| if turned { bytes.iter().fold(0, |n, b| n << 8 | *b as u32) } else { bytes.iter().rev().fold(0, |n, b| n << 8 | *b as u32) };
        Some(Program { code: code.as_chunks::<3>().0.iter().map(|c| number(c)).collect(), data: data.as_chunks::<2>().0.iter().map(|d| number(d) as u16).collect(), large })
    }
}

/// Of an accumulator.
#[derive(Clone, Copy, Debug, Default)]
struct Flags {
    sign: bool,
    zero: bool,
    carry: bool,
    over: bool,
    /// Which way it went over the last time, and whether it did so an odd number of times.
    way: bool,
    odd: bool,
}
kept!(Flags { sign zero carry over way odd });

#[derive(Clone)]
pub struct Upd {
    program: Arc<Program>,
    /// Words, the lower byte first: in the large chips the console sees them so, and a battery keeps them.
    pub ram: Box<[u8; 4096]>,
    /// In its own cycles.
    time: u64,
    pc: u16,
    stack: [u16; 8],
    depth: u8,
    dp: u16,
    rp: u16,
    acc: [u16; 2],
    flags: [Flags; 2],
    k: u16,
    l: u16,
    tr: u16,
    trb: u16,
    sr: u16,
    dr: u16,
    /// Since somebody asked.
    pub written: bool,
}
kept!(Upd { ram time pc stack depth dp rp acc flags k l tr trb sr dr; program written });

const ASKS: u16 = 0x8000;
const SECOND: u16 = 0x1000;
const SHORT: u16 = 0x0400;

/// The jump as long as the console hasn't come.
const WAIT: u32 = 2 << 9 | 0x0BE;

impl Upd {
    pub fn new(program: Arc<Program>) -> Upd {
        Upd {
            program, ram: Box::new([0; 4096]), time: 0, pc: 0, stack: [0; 8], depth: 0, dp: 0, rp: 0x3FF, acc: [0; 2], flags: Default::default(), k: 0, l: 0, tr: 0, trb: 0, sr: 0, dr: 0, written: false,
        }
    }

    pub fn is_large(&self) -> bool {
        self.program.large
    }

    /// Up to a clock of the console.
    fn run(&mut self, now: u64) {
        // 8.192 MHz; the larger one has 11.
        let until = now * if self.program.large { 11_000 } else { 8_192 } / 21_477;
        // A state of a console that was switched on long after this one.
        if until > self.time + 4_000_000 {
            self.time = until - 4_000_000;
        }
        let program = self.program.clone();
        while self.time < until {
            let op = program.code[self.pc as usize % program.code.len()];
            // It waits for the console: nothing else can happen until that comes.
            if self.sr & ASKS != 0 && op >> 13 == WAIT && self.target(op) == self.pc {
                self.time = until;
                return;
            }
            self.time += 1;
            self.step(op, &program);
        }
    }

    fn word(&self, at: u16) -> u16 {
        let at = self.place(at);
        u16::from_le_bytes([self.ram[at], self.ram[at + 1]])
    }

    fn place(&self, at: u16) -> usize {
        2 * (at & if self.program.large { 0x7FF } else { 0xFF }) as usize
    }

    fn target(&self, op: u32) -> u16 {
        let low = (op >> 2 & 0x7FF) as u16;
        if self.program.large { self.pc & 0x2000 | ((op & 3) as u16) << 11 | low } else { low }
    }

    fn set(&mut self, to: u32, value: u16, program: &Program) {
        match to & 15 {
            1 | 2 => self.acc[(to & 15) as usize - 1] = value,
            3 => self.tr = value,
            4 => self.dp = value & if program.large { 0x7FF } else { 0xFF },
            5 => self.rp = value & if program.large { 0x7FF } else { 0x3FF },
            6 => {
                self.dr = value;
                self.sr |= ASKS;
            }
            // Who asks, and for which half, it can't say itself.
            7 => self.sr = self.sr & 0x907C | value & !0x907C,
            10 => self.k = value,
            11 => (self.k, self.l) = (value, self.data(program)),
            12 => (self.k, self.l) = (self.word(self.dp | 0x40), value),
            13 => self.l = value,
            14 => self.trb = value,
            15 => {
                let at = self.place(self.dp);
                self.ram[at..at + 2].copy_from_slice(&value.to_le_bytes());
                self.written = true;
            }
            _ => {}
        }
    }

    fn data(&self, program: &Program) -> u16 {
        program.data[self.rp as usize % program.data.len()]
    }

    fn step(&mut self, op: u32, program: &Program) {
        let next = (self.pc + 1) & if program.large { 0x3FFF } else { 0x7FF };
        match op >> 22 & 3 {
            3 => self.set(op, (op >> 6) as u16, program),
            2 => return self.jump(op, next),
            returns => {
                let value = match op >> 4 & 15 {
                    0 => self.trb,
                    1 => self.acc[0],
                    2 => self.acc[1],
                    3 => self.tr,
                    4 => self.dp,
                    5 => self.rp,
                    6 => self.data(program),
                    7 => 0x8000 - self.flags[0].way as u16,
                    8 => {
                        self.sr |= ASKS;
                        self.dr
                    }
                    9 => self.dr,
                    10 => self.sr,
                    13 => self.k,
                    14 => self.l,
                    15 => self.word(self.dp),
                    _ => 0,
                };
                let product = (self.k as i16 as i32).wrapping_mul(self.l as i16 as i32).wrapping_mul(2) as u32;
                let p = match op >> 20 & 3 {
                    0 => self.word(self.dp),
                    1 => value,
                    2 => (product >> 16) as u16,
                    _ => product as u16,
                };
                self.compute(op >> 16 & 15, (op >> 15 & 1) as usize, p);
                self.set(op, value, program);
                // A pointer that was just set isn't moved as well.
                if op & 15 != 4 {
                    let low = match op >> 13 & 3 {
                        0 => self.dp,
                        1 => self.dp + 1,
                        2 => self.dp.wrapping_sub(1),
                        _ => 0,
                    } & 15;
                    self.dp = (self.dp & !15 | low) ^ ((op >> 9 & 15) as u16) << 4;
                }
                if op >> 8 & 1 != 0 && op & 15 != 5 {
                    self.rp = self.rp.wrapping_sub(1) & if program.large { 0x7FF } else { 0x3FF };
                }
                if returns == 1 {
                    self.depth = self.depth.wrapping_sub(1) & self.levels();
                    self.pc = self.stack[self.depth as usize & 7];
                    return;
                }
            }
        }
        self.pc = next;
    }

    fn levels(&self) -> u8 {
        if self.program.large { 7 } else { 3 }
    }

    fn compute(&mut self, what: u32, which: usize, p: u16) {
        let (q, carried) = (self.acc[which], self.flags[1 - which].carry);
        let flags = &mut self.flags[which];
        let (result, carry) = match what {
            0 => return,
            1 => (q | p, false),
            2 => (q & p, false),
            3 => (q ^ p, false),
            4..=9 => {
                let p = if what >= 8 { 1 } else { p };
                let more = carried && matches!(what, 6 | 7);
                let (result, carry) = if what & 1 == 0 {
                    let all = q as i32 - p as i32 - more as i32;
                    (all as u16, all < 0)
                } else {
                    let all = q as u32 + p as u32 + more as u32;
                    (all as u16, all > 0xFFFF)
                };
                flags.over = if what & 1 == 0 { (q ^ p) & (q ^ result) } else { !(q ^ p) & (q ^ result) } & 0x8000 != 0;
                (flags.sign, flags.zero, flags.carry) = (result & 0x8000 != 0, result == 0, carry);
                if flags.over {
                    (flags.way, flags.odd) = (flags.sign, !flags.odd);
                }
                self.acc[which] = result;
                return;
            }
            10 => (!q, false),
            11 => ((q as i16 >> 1) as u16, q & 1 != 0),
            12 => (q << 1 | carried as u16, q & 0x8000 != 0),
            13 => (q << 2 | 3, false),
            14 => (q << 4 | 15, false),
            _ => (q.rotate_left(8), false),
        };
        let sign = result & 0x8000 != 0;
        *flags = Flags { sign, zero: result == 0, carry, over: false, way: sign, odd: false };
        self.acc[which] = result;
    }

    fn jump(&mut self, op: u32, next: u16) {
        let (kind, to) = (op >> 13 & 0x1FF, self.target(op));
        let [a, b] = &self.flags;
        // Of each pair the first one is for a flag that isn't set. The serial lines are quiet.
        let is = match kind {
            0x100 | 0x101 | 0x140 | 0x141 => {
                if kind & 0x40 != 0 {
                    self.stack[self.depth as usize & 7] = next;
                    self.depth = (self.depth + 1) & self.levels();
                }
                self.pc = if self.program.large { to & 0x1FFF | ((kind & 1) as u16) << 13 } else { to };
                return;
            }
            0x080 | 0x082 => a.carry,
            0x084 | 0x086 => b.carry,
            0x088 | 0x08A => a.zero,
            0x08C | 0x08E => b.zero,
            0x090 | 0x092 => a.over,
            0x094 | 0x096 => b.over,
            0x098 | 0x09A => a.odd,
            0x09C | 0x09E => b.odd,
            0x0A0 | 0x0A2 => a.sign,
            0x0A4 | 0x0A6 => b.sign,
            0x0A8 | 0x0AA => a.way,
            0x0AC | 0x0AE => b.way,
            0x0B0..=0x0B3 => {
                let low = if kind & 2 == 0 { 0 } else { 15 };
                self.pc = if (self.dp & 15 == low) == (kind & 1 == 0) { to } else { next };
                return;
            }
            0x0BC | 0x0BE => self.sr & ASKS != 0,
            _ => false,
        };
        self.pc = if is == (kind & 2 != 0) { to } else { next };
    }

    pub fn status(&mut self, now: u64) -> u8 {
        self.run(now);
        (self.sr >> 8) as u8
    }

    /// The console takes or brings a byte: of a word the lower one first.
    fn taken(&mut self) -> bool {
        let second = self.sr & SECOND != 0;
        if self.sr & SHORT != 0 || second {
            self.sr &= !(ASKS | SECOND);
        } else {
            self.sr |= SECOND;
        }
        second && self.sr & SHORT == 0
    }

    pub fn read(&mut self, now: u64) -> u8 {
        self.run(now);
        let upper = self.taken();
        self.dr.to_le_bytes()[upper as usize]
    }

    pub fn write(&mut self, value: u8, now: u64) {
        self.run(now);
        let [low, high] = self.dr.to_le_bytes();
        self.dr = u16::from_le_bytes(if self.taken() { [low, value] } else { [value, high] });
    }

    pub fn reset(&mut self) {
        (self.pc, self.flags, self.sr, self.rp, self.depth) = (0, Default::default(), 0, 0x3FF, 0);
    }

    /// The memory of a large one.
    pub fn memory(&mut self, at: u32, now: u64) -> u8 {
        self.run(now);
        self.ram[at as usize & 0xFFF]
    }

    pub fn put(&mut self, at: u32, value: u8, now: u64) {
        self.run(now);
        self.ram[at as usize & 0xFFF] = value;
        self.written = true;
    }

    pub fn is_sound(&self) -> bool {
        self.depth <= self.levels() && self.time < 1 << 50 && self.pc < 0x4000
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn program(code: &[u32], turned: bool) -> Program {
        let mut file = vec![0; SMALL];
        for (i, op) in code.iter().enumerate() {
            let [a, b, c, _] = op.to_le_bytes();
            file[i * 3..][..3].copy_from_slice(&if turned { [c, b, a] } else { [a, b, c] });
        }
        for i in 0..1024 {
            let word = (i as u16 * 3).to_le_bytes();
            file[2048 * 3 + i * 2..][..2].copy_from_slice(&if turned { [word[1], word[0]] } else { word });
        }
        Program::read(&file).unwrap()
    }

    const fn wait(at: u32) -> u32 {
        2 << 22 | 0x0BE << 13 | at << 2
    }

    /// Takes two words and answers with the upper half of their product, doubled, and a word of its data.
    fn multiplies(turned: bool) -> Upd {
        let code = [
            wait(0),
            9 << 4 | 10,                      // K = DR
            8 << 4,                           // asks
            wait(3),
            9 << 4 | 13,                      // L = DR
            1 << 20 | 2 << 16 | 7 << 4,       // A AND 8000, whatever it is
            3 << 20 | 3 << 16 | 1 << 15,      // B = B XOR N, here it is 0
            2 << 20 | 3 << 16,                // A = A XOR M
            1 << 4 | 6,                       // DR = A, asks
            wait(9),
            3 << 22 | 5 << 6 | 5,             // RP = 5
            6 << 4 | 6,                       // DR = data
            wait(12),
            2 << 22 | 0x100 << 13,
        ];
        Upd::new(Arc::new(program(&code, turned)))
    }

    #[test]
    fn multiplies_what_it_is_brought() {
        for turned in [false, true] {
            let mut upd = multiplies(turned);
            let mut now = 1000;
            // It asks as soon as its first instruction has looked at the status, and that says so from the start.
            upd.sr |= ASKS;
            let mut next = || {
                now += 400;
                now
            };
            for byte in [0x00, 0x40, 0x00, 0xE0] {
                assert_ne!(upd.status(next()) & 0x80, 0);
                upd.write(byte, next());
            }
            let answer = u16::from_le_bytes([upd.read(next()), upd.read(next())]) as i16;
            assert_eq!(answer, ((0x4000i32 * -0x2000 * 2) >> 16) as i16);
            assert_eq!(u16::from_le_bytes([upd.read(next()), upd.read(next())]), 15);
        }
    }

    #[test]
    fn nonsense_does_no_harm() {
        let mut x = 0x2545_F491u32;
        let mut random = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for size in [SMALL, LARGE] {
            for _ in 0..30 {
                let file: Vec<u8> = (0..size).map(|_| random() as u8).collect();
                let mut upd = Upd::new(Arc::new(Program::read(&file).unwrap()));
                for now in 1..2000u64 {
                    match random() % 4 {
                        0 => upd.write(random() as u8, now * 50),
                        1 => _ = upd.read(now * 50),
                        2 => upd.put(random(), random() as u8, now * 50),
                        _ => _ = upd.status(now * 50),
                    }
                }
                assert!(upd.is_sound());
            }
        }
        assert!(Program::read(&[0; 8191]).is_none());
    }
}
