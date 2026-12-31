//! Translated and interpreted, the same program has to do the same, to the last condition code. Only on ARM, where the translated code can run:
//! `scripts/arm-test.sh` does that on other computers.
#![cfg(all(target_arch = "aarch64", target_os = "linux"))]

use luneo_beam_keep::Keeper;
use luneo_beam_m68040::{After, Bus, Cpu, Map, Zone};

const BYTES: u32 = 0x40000;
/// A little before the end of a page.
const CODE: u32 = 0x4F40;
const HANDLERS: u32 = 0x2000;
const DATA: u32 = 0x8000;
const STACK: u32 = 0xC000;

/// Memory is there again and again up to 2 GB, so that hardly any address is wrong; its last page can't be written. Above that every eighth page is a
/// device, and at the one behind it nobody answers.
#[derive(Clone, Default, PartialEq, Debug)]
struct Board {
    last: u32,
    asked: u32,
    level: u8,
    /// Pages 6 and 7 have changed places.
    is_other: bool,
}

impl Bus for Board {
    fn map(&self, page: u32) -> Map {
        let page = if self.is_other && page >> 1 == 3 { page ^ 1 } else { page };
        let place = (page << 12) % BYTES;
        match page {
            0x80000.. if page & 7 < 2 => Map::Bus,
            _ if place == BYTES - 0x1000 => Map::Rom(place),
            _ => Map::Ram(place),
        }
    }

    fn read(&mut self, _: &mut [u8], at: u32, _: u8, now: &mut u64) -> Option<u32> {
        *now += 3;
        self.asked += 1;
        (at >> 12 & 7 == 0).then_some(self.last ^ at)
    }

    fn write(&mut self, _: &mut [u8], at: u32, size: u8, value: u32, now: &mut u64) -> Option<()> {
        *now += 2;
        self.asked += 1;
        self.last = value ^ at.rotate_left(size as u32);
        if self.asked % 16 == 3 {
            self.level = self.last as u8 & 7;
        }
        (at >> 12 & 7 == 0).then_some(())
    }

    fn after(&mut self) -> After {
        After { level: self.level, away: self.asked.is_multiple_of(7) }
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

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u32) as usize]
    }

    fn number(&mut self) -> u32 {
        match self.below(6) {
            0 => self.below(4),
            1 => self.below(4).wrapping_neg(),
            2 => 1 << self.below(32),
            3 => (1 << self.below(32)) - 1,
            _ => self.next() << 3 ^ self.next(),
        }
    }

    /// For an address register: data most of the time, the stack, the end of a page, what can't be written, a device, the program itself.
    fn address(&mut self) -> u32 {
        match self.below(24) {
            0..12 => DATA + self.below(0x400),
            12..15 => (DATA + self.below(0x400)) & !3,
            15 | 16 => 0x9FF0 + self.below(20),
            17 => BYTES - 0x800 + self.below(64),
            18 => 0x8000_0000 + self.below(256),
            19 => 0x8000_1000 + self.below(256),
            20 => CODE + self.below(300),
            21 => STACK - 2 * self.below(64),
            22 => BYTES * self.below(100) + DATA + self.below(64),
            _ => self.number(),
        }
    }
}

/// The long form of an index: which parts there are, and whether another address is read on the way.
fn full(r: &mut Random) -> Vec<u16> {
    let (base, outer) = (1 + r.below(3) as u16, r.below(4) as u16);
    let odd = r.below(20) == 0;
    let (no_base, no_index) = (r.below(8) == 0, r.below(3) == 0);
    let first = (r.next() as u16 & 0xFE00) | 0x100 | (no_base as u16) << 7 | (no_index as u16) << 6 | (odd as u16) << 3 | (base << 4) | (r.below(2) as u16) << 2 | outer;
    let mut words = vec![first];
    for (kind, far) in [(base, DATA), (outer, 0)] {
        match kind {
            2 => words.push((r.below(80) as i32 - 40) as u16),
            3 => {
                let n = far + r.below(0x400);
                words.extend([(n >> 16) as u16, n as u16]);
            }
            _ => {}
        }
    }
    words
}

/// An operand: six bits, and the words behind them. `modes`: how many there are to choose from.
fn operand(r: &mut Random, size: u32, modes: u32) -> (u16, Vec<u16>) {
    let reg = r.below(8) as u16;
    let mode = match r.below(10) {
        0..3 => 0,
        3 => 1,
        4 => 2,
        5 => 3,
        6 => 4,
        7 => 5,
        8 => 6,
        _ => 7,
    };
    let short = |r: &mut Random| (r.below(80) as i32 - 40) as u16;
    let brief = |r: &mut Random| (r.next() as u16 & 0xFE00) | (r.below(40) as i8 - 20) as u8 as u16;
    let long = |v: u32| vec![(v >> 16) as u16, v as u16];
    let more = match mode {
        5 => vec![short(r)],
        6 if r.below(3) == 0 => full(r),
        6 => vec![brief(r)],
        7 => {
            let kind = r.below(modes) as u16;
            let more = match kind {
                0 => vec![r.below(0x7000) as u16],
                1 => long(r.address()),
                2 => vec![short(r)],
                3 if r.below(3) == 0 => full(r),
                3 => vec![brief(r)],
                _ if size == 2 => long(r.number()),
                _ => vec![r.number() as u16],
            };
            return (0x38 | kind, more);
        }
        _ => vec![],
    };
    (mode << 3 | reg, more)
}

/// One instruction, as a rule: some are none, or are followed by something that is meant for others.
fn instruction(r: &mut Random, len: u32) -> Vec<u16> {
    let (reg, size) = ((r.below(8) << 9) as u16, r.below(3));
    let s = (size << 6) as u16;
    let with = |r: &mut Random, first: u16, size: u32, modes: u32, between: &[u16]| {
        let (ea, more) = operand(r, size, modes);
        [&[first | ea][..], between, &more].concat()
    };
    let number = |r: &mut Random, size: u32| if size == 2 { let n = r.number(); vec![(n >> 16) as u16, n as u16] } else { vec![r.number() as u16] };
    match r.below(78) {
        0..12 => {
            // MOVE and MOVEA: the second operand has its halves the other way round.
            let (from, more) = operand(r, size, 5);
            let (to, last) = operand(r, size, 2);
            let line = [0x1000, 0x3000, 0x2000][size as usize];
            [&[line | (to & 7) << 9 | (to >> 3) << 6 | from][..], &more, &last].concat()
        }
        12..15 => vec![0x7000 | reg | r.next() as u16 & 0xFF],
        15..24 => {
            let line = r.one(&[0x8000, 0x9000, 0xB000, 0xC000, 0xD000]);
            with(r, line | reg | s, size, 5, &[])
        }
        24..28 => {
            let line = r.one(&[0x8100, 0x9100, 0xB100, 0xC100, 0xD100]);
            with(r, line | reg | s, size, 2, &[])
        }
        28..31 => {
            let (line, long) = (r.one(&[0x90C0, 0xB0C0, 0xD0C0]), r.below(2));
            with(r, line | reg | (long << 8) as u16, 1 + long, 5, &[])
        }
        31..34 => {
            let (high, between) = (r.one(&[0, 2, 4, 6, 0xA, 0xC]), number(r, size));
            with(r, high << 8 | s, size, 2, &between)
        }
        34..37 => {
            let up = r.below(2) as u16;
            with(r, 0x5000 | reg | up << 8 | s, size, 2, &[])
        }
        37..41 => vec![0xE000 | reg | (r.next() as u16 & 0x138) | s | r.below(8) as u16],
        41..46 => {
            // Bcc: mostly to somewhere in the program.
            let condition = (r.below(16) << 8) as u16;
            match r.below(4) {
                0 => vec![0x6000 | condition, ((r.below(len) as i32 - len as i32 / 2) & !1) as u16],
                _ => vec![0x6000 | condition | ((r.below(48) as i8 - 24) & !1) as u8 as u16],
            }
        }
        46 => vec![r.one(&[0x51C8, 0x51C8, 0x57C8, 0x54C8]) | r.below(8) as u16, (-(2 * r.below(20) as i32)) as u16],
        47 => {
            let condition = (r.below(16) << 8) as u16;
            with(r, 0x50C0 | condition, 0, 2, &[])
        }
        48 | 49 => {
            let line = r.one(&[0x4200, 0x4400, 0x4600, 0x4A00, 0x4A00]);
            with(r, line | s, size, 2, &[])
        }
        50 => with(r, 0x41C0 | reg, 2, 4, &[]),
        51 => {
            let first = r.one(&[0x4840, 0x4840, 0x4E80, 0x4EC0]);
            with(r, first, 2, 4, &[])
        }
        52 => vec![r.one(&[0x4880, 0x48C0, 0x49C0, 0x4840]) | r.below(8) as u16],
        53 => {
            let to = CODE + (r.below(len) & !1);
            vec![r.one(&[0x4EB9, 0x4EF9]), (to >> 16) as u16, to as u16]
        }
        54 => vec![r.one(&[0x4E75, 0x4E75, 0x4E74, 0x4E71]), 8],
        55 => vec![r.one(&[0x4E50, 0x4E58]) | r.below(8) as u16, r.below(32) as u16 & !1],
        56 | 57 => {
            let list = [r.next() as u16 & r.next() as u16];
            let first = r.one(&[0x4880, 0x48C0, 0x4C80, 0x4CC0]);
            with(r, first, 2, 2, &list)
        }
        58 => {
            let first = r.one(&[0xC0C0, 0xC1C0, 0x80C0, 0x81C0]) | reg;
            with(r, first, 1, 5, &[])
        }
        59 | 60 => {
            let kind = (r.below(4) << 6) as u16;
            if r.below(2) == 0 { with(r, 0x100 | reg | kind, 0, 4, &[]) } else { let n = [r.below(40) as u16]; with(r, 0x800 | kind, 0, 2, &n) }
        }
        61 => vec![r.one(&[0xC140, 0xC148, 0xC188]) | reg | r.below(8) as u16],
        // PFLUSHA, ADDX, a bit field, one that isn't there, A-line.
        62 => match r.below(6) {
            0 => vec![0xF518],
            1 => vec![0xD100 | reg | s | r.below(16) as u16],
            2 => vec![0xE8C0 | (r.below(8) << 8) as u16 | r.below(8) as u16, r.next() as u16 & 0x7FFF],
            3 => vec![0x4AFC],
            4 => vec![0xA000 | r.next() as u16 & 0xFFF],
            _ => vec![0xF200, 0x4000 | r.next() as u16 & 0x1FFF],
        },
        63 | 64 => vec![0xA000 | r.next() as u16 & 0xFFF],
        65 => vec![0xB108 | reg | s | r.below(8) as u16],
        66 => with(r, 0x40C0, 1, 2, &[]),
        // Bit fields, MULU.L and the like, DIVU.L, ADDX and SUBX, by one through X.
        69..72 => vec![0xE8C0 | (r.below(8) << 8) as u16 | r.below(8) as u16, r.next() as u16 & r.one(&[0x7FFF, 0x77DF, 0x77DF])],
        72 | 73 => {
            let (first, second) = (r.one(&[0x4C00, 0x4C40]), [r.next() as u16 & 0x7C07]);
            with(r, first, 2, 5, &second)
        }
        74 | 75 => vec![r.one(&[0xD100, 0x9100]) | reg | s | r.below(8) as u16],
        76 => vec![0xE210 | s | (r.below(2) << 8) as u16 | r.below(8) as u16],
        // Mostly the supervisor stays one, and mostly nothing is traced.
        67 | 68 => {
            let n = r.next() as u16 & 0x71F | r.one(&[0x2000, 0x2000, 0x2000, 0x2000, 0x3000, 0xA000, 0]);
            match r.below(4) {
                0 => vec![0x46FC, n],
                1 => vec![0x007C, n & 0x271F],
                2 => vec![0x027C, n | 0x2000],
                _ => {
                    let first = r.one(&[0x46C0, 0x46C0, 0x0A7C]);
                    if first == 0x0A7C { vec![first, n & 0x71F] } else { with(r, first, 1, 5, &[]) }
                }
            }
        }
        _ => vec![r.next() as u16],
    }
}

fn machine(code: &[u16]) -> Cpu<Board> {
    let mut cpu = Cpu::new(Board::default(), vec![0; BYTES as usize]);
    let mut put = |at: u32, words: &[u16]| words.iter().enumerate().for_each(|(i, w)| cpu.mem[at as usize + 2 * i..][..2].copy_from_slice(&w.to_be_bytes()));
    let long = |v: u32| [(v >> 16) as u16, v as u16];
    put(0, &long(STACK));
    put(4, &long(CODE));
    for n in 2..256 {
        put(4 * n, &long(HANDLERS));
    }
    // A-line: goes on behind it. ADDQ.L #2,(2,A7); RTE.
    put(4 * 10, &long(HANDLERS + 0x100));
    put(HANDLERS + 0x100, &[0x54AF, 2, 0x4E73]);
    // Every other exception: ADDQ.L #1,$1000.W; LEA STACK,A7; begins again at the front.
    put(HANDLERS, &[&[0x52B8, 0x1000, 0x4FF9][..], &long(STACK), &[0x4EF9], &long(CODE)].concat());
    put(CODE, code);
    let mut r = Random(1);
    (DATA..DATA + 0x2000).for_each(|at| cpu.mem[at as usize] = r.number() as u8);
    cpu.reset();
    cpu
}

fn state(cpu: &mut Cpu<Board>) -> Vec<u8> {
    let mut k = Keeper::writer(Vec::new());
    cpu.keep_state(&mut k);
    k.written()
}

fn registers(c: &Cpu<Board>) -> (u64, u32, u16, [[u32; 8]; 2]) {
    (c.count, c.pc(), c.sr(), [core::array::from_fn(|n| c.d(n)), core::array::from_fn(|n| c.a(n))])
}

fn same(one: &Cpu<Board>, other: &Cpu<Board>, what: &str) {
    let changed = || one.mem.iter().zip(&other.mem).enumerate().filter(|(_, (a, b))| a != b).take(4).collect::<Vec<_>>();
    assert!((registers(one), &one.bus) == (registers(other), &other.bus) && one.mem == other.mem, "{what}\n{:x?}\n{:x?}\n{:x?}\n{:x?} {:x?}", registers(one), registers(other), changed(), one.bus, other.bus);
}

/// How many words of code there were, and links.
fn compare(round: u64) -> (usize, usize) {
    if std::env::var("TRACE").is_ok() {
        eprintln!("round {round}");
    }
    let mut r = Random(round);
    let count = 4 + r.below(40);
    let mut code: Vec<u16> = Vec::new();
    for _ in 0..count {
        code.extend(instruction(&mut r, count * 5));
    }
    code.extend([0x4EF9, 0, CODE as u16]);
    let (mut one, mut other) = (machine(&code), machine(&code));
    one.translate_into(Zone::of_linux(1 << 18));
    one.translate_after(r.one(&[1, 1, 3, 24]));
    let show = || code.iter().map(|w| format!("{w:04x}")).collect::<Vec<_>>().join(" ");
    let mut made = (0, 0);
    for piece in 0..60 {
        if r.below(3) == 0 {
            let (d, a): ([u32; 8], [u32; 8]) = (core::array::from_fn(|_| r.number()), core::array::from_fn(|_| r.address()));
            let sr = r.one(&[0x2700, 0x2700, 0x2000, 0, 0x700]) | r.below(32) as u16;
            let pc = CODE + 2 * r.below(code.len() as u32 / 2);
            for c in [&mut one, &mut other] {
                c.set_sr(sr);
                (0..8).for_each(|n| c.set_d(n, d[n]));
                (0..7).for_each(|n| c.set_a(n, a[n]));
                c.set_a(7, STACK - 0x400);
                c.set_pc(pc);
            }
        }
        let until = one.count + 1 + r.below(r.0 as u32 % 1000 + 1) as u64;
        let level = if r.below(8) == 0 { r.below(8) as u8 } else { 0 };
        for c in [&mut one, &mut other] {
            c.bus.level = level;
            c.set_level(level);
            c.run(until);
        }
        same(&one, &other, &format!("round {round}, piece {piece} up to {until}\ncode {}", show()));
        let now = one.translated();
        made = (now.0.max(made.0), now.1.max(made.1));
        if one.is_halted() {
            break;
        }
    }
    let (a, b) = (state(&mut one), state(&mut other));
    let wrong: Vec<_> = a.iter().zip(&b).enumerate().filter(|(_, (a, b))| a != b).take(8).collect();
    assert!(a == b, "{round}: something inside, {wrong:x?} of {:x}\ncode {}", a.len(), show());
    made
}

/// `ROUNDS=20000` for a long run, `FROM=n` for a single one with `ROUNDS=1`.
#[test]
fn the_same_as_the_interpreter() {
    let number = |name: &str, usual| std::env::var(name).map_or(usual, |r| r.parse().unwrap());
    let (from, rounds) = (number("FROM", 0), number("ROUNDS", 600));
    let (words, links) = std::thread::scope(|s| {
        let threads: Vec<_> = (0..rounds.min(4)).map(|n| s.spawn(move || (from + n..from + rounds).step_by(4).map(compare).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1)))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    });
    println!("{words} words, {links} links");
    assert!(rounds < 100 || words > rounds as usize * 1000 && links > rounds as usize * 10, "{words} words, {links} links");
}

/// One instruction, and then a jump back to it.
fn both(code: &[u16]) -> [Cpu<Board>; 2] {
    let code = [code, &[0x4EF9, 0, CODE as u16]].concat();
    let mut two = [machine(&code), machine(&code)];
    two[0].translate_into(Zone::of_linux(1 << 16));
    two[0].translate_after(1);
    two
}

/// Numbers at the ends of what there is, in every pair, for whatever calculates: D0 and D1, and X and Z as they may be before.
#[test]
fn numbers_at_the_ends() {
    const ENDS: [u32; 18] = [0, 1, 2, 7, 8, 31, 32, 33, 0x7F, 0x80, 0xFF, 0x7FFF, 0x8000, 0xFFFF, 0x1_0000, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF];
    let mut codes: Vec<Vec<u16>> = vec![vec![0x80C1], vec![0x81C1], vec![0xC0C1], vec![0xC1C1]];
    // DIVU.L, DIVS.L, MULU.L, MULS.L: short and long, the second register another one or the same.
    codes.extend([0x4C41, 0x4C01].iter().flat_map(|c| [0, 2, 0x400, 0x402, 0x800, 0x802, 0xC00, 0xC02].map(|n| vec![*c, n])));
    for size in 0..3 {
        // OR, SUB, CMP, AND, ADD, SUBX, ADDX; NEG, NOT; by D1 and by one: all that shift, but for ROXL and ROXR by D1.
        codes.extend([0x8001, 0x9001, 0xB001, 0xC001, 0xD001, 0x9101, 0xD101, 0x4400, 0x4600].iter().map(|c| vec![c | size << 6]));
        codes.extend((0..16).map(|n| vec![0xE200 | (n & 1) << 8 | (n >> 1 & 3) << 3 | (n >> 3) << 5 | size << 6]));
        codes.extend((0..8).map(|n| vec![0xE000 | (n & 1) << 8 | (n >> 1) << 3 | size << 6]));
    }
    // Bit fields in D0, by numbers and by D1 and D2.
    codes.extend((0..8).flat_map(|n| [0x3000, 0x3105, 0x3788, 0x3860, 0x3065, 0x3841].map(|e| vec![0xE8C0 | n << 8, e])));
    for code in codes {
        let mut two = both(&code);
        for (i, (x, y)) in ENDS.iter().flat_map(|x| ENDS.map(|y| (*x, y))).enumerate() {
            for (sr, high) in [(0x2700, 0), (0x271F, y), (0x2710, u32::MAX), (0x2704, x >> 1)] {
                for c in &mut two {
                    [x, y, high, 0x1234_5678].iter().enumerate().for_each(|(n, v)| c.set_d(n, *v));
                    c.set_sr(sr);
                    c.set_pc(CODE);
                    let until = c.count + 1;
                    c.run(until);
                }
                assert!(registers(&two[0]) == registers(&two[1]), "{code:x?} {i}: {x:x} {y:x} {high:x} sr {sr:x}\n{:x?}\n{:x?}", registers(&two[0]), registers(&two[1]));
            }
        }
        assert!(two[0].translated().0 > 0);
    }
}

/// The frame of an exception may be written over the address of its handler, which is read afterwards.
#[test]
fn a_frame_over_the_handlers() {
    let mut two = both(&[0xA123]);
    for sp in (0x20..0x40).step_by(2).chain([0x1000, 0x8002]) {
        for c in &mut two {
            c.mem[0x28..0x2C].copy_from_slice(&(HANDLERS + 0x100).to_be_bytes());
            c.set_sr(0x2715);
            c.set_a(7, sp);
            c.set_pc(CODE);
            let until = c.count + 1;
            c.run(until);
        }
        same(&two[0], &two[1], &format!("a7 {sp:x}"));
    }
}

/// Code that never leaves by itself comes back when its time is over, and at once for an interrupt that is allowed only now.
#[test]
fn comes_back_in_time() {
    // BRA to itself.
    let mut two = both(&[0x60FE]);
    for until in [1, 2, 100, 101, 100_000] {
        two.iter_mut().for_each(|c| c.run(until));
        same(&two[0], &two[1], &until.to_string());
        assert_eq!(two[0].count, until);
    }
    // ADDQ.L #1,D0; MOVE #$2000,SR; ADDQ.L #1,D1, again and again: with level 3 D1 never counts.
    let mut two = both(&[0x5280, 0x46FC, 0x2000, 0x5281, 0x60F6]);
    for (level, i) in [0, 3, 0, 3].into_iter().zip(1..) {
        for c in &mut two {
            c.bus.level = level;
            c.set_level(level);
            c.run(i * 1000);
        }
        same(&two[0], &two[1], &format!("level {level}"));
    }
}

/// At the same address there is other code, and whoever jumped there finds it.
#[test]
fn pages_change_places() {
    // JSR $6000.L; there ADDQ.L #1,D0; RTS, and in the next page the same with D1.
    let mut two = both(&[0x4EB9, 0, 0x6000]);
    for c in &mut two {
        c.mem[0x6000..0x6004].copy_from_slice(&[0x52, 0x80, 0x4E, 0x75]);
        c.mem[0x7000..0x7004].copy_from_slice(&[0x52, 0x81, 0x4E, 0x75]);
    }
    for i in 1..7 {
        for c in &mut two {
            c.bus.is_other = i & 1 == 0;
            c.remap();
            c.run(i * 400);
        }
        same(&two[0], &two[1], &format!("{i}"));
        assert_eq!([two[0].d(0), two[0].d(1)], [i.div_ceil(2), i / 2].map(|n| n as u32 * 100));
    }
}
