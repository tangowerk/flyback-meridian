//! The Z80: all instructions, also those that no manual has, with their clocks and the flags that nobody documents. It knows its surroundings only as
//! a [`Bus`], and an instruction is done at once. Its machine cycles come there in their order: a bus that counts 4 clocks for a [`Bus::fetch`] and for
//! a port, 3 for a byte and those of [`Bus::idle`] knows at each of them what time it is. For all others the clocks that are returned are enough.
//!
//! An instruction's number has the parts `x` (2 bits), `y` and `z` (3 bits each): nearly everything follows from them.
#![no_std]
#![forbid(unsafe_code)]

/// What the processor is connected to.
pub trait Bus {
    fn read(&mut self, at: u16) -> u8;
    fn write(&mut self, at: u16, value: u8);
    /// A port: all 16 lines are used, the lower 8 say which one.
    fn input(&mut self, port: u16) -> u8;
    fn output(&mut self, port: u16, value: u8);

    /// The first byte of an instruction, also behind a prefix.
    #[inline(always)]
    fn fetch(&mut self, at: u16) -> u8 {
        self.read(at)
    }

    /// Nothing is moved for so many clocks, and this is on the address lines.
    #[inline(always)]
    fn idle(&mut self, at: u16, clocks: u32) {
        let _ = (at, clocks);
    }

    /// It is halted, and fetches what is behind the HALT without doing it.
    #[inline(always)]
    fn halt(&mut self, at: u16) {
        let _ = at;
    }
}

/// Bits of the flags.
pub const C: u8 = 0x01;
pub const N: u8 = 0x02;
pub const P: u8 = 0x04;
/// Bit 3 and bit 5 of a result, which have no meaning.
pub const X: u8 = 0x08;
pub const H: u8 = 0x10;
pub const Y: u8 = 0x20;
pub const Z: u8 = 0x40;
pub const S: u8 = 0x80;

const XY: u8 = X | Y;

/// Sign, zero and the two without a meaning, and in the second half with the parity.
const SZ: [u8; 512] = {
    let (mut all, mut i) = ([0; 512], 0);
    while i < 256 {
        let v = i as u8;
        let flags = v & (S | XY) | if v == 0 { Z } else { 0 };
        all[i] = flags;
        all[i + 256] = flags | if v.count_ones().is_multiple_of(2) { P } else { 0 };
        i += 1;
    }
    all
};

fn sz(v: u8) -> u8 {
    SZ[v as usize]
}

fn szp(v: u8) -> u8 {
    SZ[v as usize + 256]
}

/// Which register stands for HL.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Index {
    Hl,
    Ix,
    Iy,
}

/// All that it holds between two instructions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Z80 {
    pub a: u8,
    pub f: u8,
    /// B, C, D, E, H, L.
    pub r: [u8; 6],
    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,
    pub i: u8,
    /// Counts instructions in its lower 7 bits.
    pub refresh: u8,
    /// AF, BC, DE, HL of the other set.
    pub other: [u16; 4],
    /// A register within that shows in two flags only.
    pub wz: u16,
    pub iff1: bool,
    pub iff2: bool,
    pub mode: u8,
    pub halted: bool,
    /// The last instruction was EI: an interrupt waits for one more.
    pub after_ei: bool,
    /// The flags, if the last instruction has set them, else 0: SCF and CCF know.
    pub q: u8,
}

const BC: usize = 0;
const DE: usize = 2;
const HL: usize = 4;

impl Z80 {
    pub fn new() -> Self {
        Self { a: 0xFF, f: 0xFF, sp: 0xFFFF, ..Self::default() }
    }

    /// The pin: the rest of the registers stay as they are.
    pub fn reset(&mut self) {
        (self.pc, self.i, self.refresh, self.iff1, self.iff2, self.mode, self.halted, self.after_ei) = (0, 0, 0, false, false, 0, false, false);
    }

    /// Bytes of [`Z80::to_bytes`].
    pub const SIZE: usize = 31;

    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let mut out = [0; Self::SIZE];
        let bits = [self.iff1, self.iff2, self.halted, self.after_ei].iter().rev().fold(0, |all, b| all << 1 | *b as u8);
        let bytes = [self.a, self.f, self.i, self.refresh, self.mode, self.q, bits].into_iter().chain(self.r);
        let words = [self.ix, self.iy, self.sp, self.pc, self.wz].into_iter().chain(self.other).flat_map(u16::to_le_bytes);
        out.iter_mut().zip(bytes.chain(words)).for_each(|(out, b)| *out = b);
        out
    }

    pub fn from_bytes(all: &[u8; Self::SIZE]) -> Self {
        let word = |i: usize| u16::from_le_bytes([all[13 + 2 * i], all[14 + 2 * i]]);
        let bit = |n: u8| all[6] >> n & 1 != 0;
        Self {
            a: all[0], f: all[1], i: all[2], refresh: all[3], mode: all[4], q: all[5], iff1: bit(0), iff2: bit(1), halted: bit(2), after_ei: bit(3), r: core::array::from_fn(|i| all[7 + i]),
            ix: word(0), iy: word(1), sp: word(2), pc: word(3), wz: word(4), other: core::array::from_fn(|i| word(5 + i)),
        }
    }

    pub fn pair(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.r[at], self.r[at + 1]])
    }

    pub fn set_pair(&mut self, at: usize, v: u16) {
        [self.r[at], self.r[at + 1]] = v.to_be_bytes();
    }

    fn turn(&mut self) {
        self.refresh = self.refresh & 0x80 | self.refresh.wrapping_add(1) & 0x7F;
    }

    /// On the address lines while memory is refreshed, and for as long as the instruction goes on thinking.
    fn ir(&self) -> u16 {
        // It has counted on already.
        u16::from_be_bytes([self.i, self.refresh & 0x80 | self.refresh.wrapping_sub(1) & 0x7F])
    }

    fn fetch(&mut self, bus: &mut impl Bus) -> u8 {
        self.turn();
        let v = bus.fetch(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn next(&mut self, bus: &mut impl Bus) -> u8 {
        let v = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn next_word(&mut self, bus: &mut impl Bus) -> u16 {
        let low = self.next(bus);
        u16::from_le_bytes([low, self.next(bus)])
    }

    fn word(&mut self, bus: &mut impl Bus, at: u16) -> u16 {
        let low = bus.read(at);
        u16::from_le_bytes([low, bus.read(at.wrapping_add(1))])
    }

    fn set_word(&mut self, bus: &mut impl Bus, at: u16, v: u16) {
        let [low, high] = v.to_le_bytes();
        bus.write(at, low);
        bus.write(at.wrapping_add(1), high);
    }

    fn push(&mut self, bus: &mut impl Bus, v: u16) {
        let [low, high] = v.to_le_bytes();
        self.sp = self.sp.wrapping_sub(1);
        bus.write(self.sp, high);
        self.sp = self.sp.wrapping_sub(1);
        bus.write(self.sp, low);
    }

    fn pop(&mut self, bus: &mut impl Bus) -> u16 {
        let v = self.word(bus, self.sp);
        self.sp = self.sp.wrapping_add(2);
        v
    }

    fn set_f(&mut self, f: u8) {
        (self.f, self.q) = (f, f);
    }

    fn index(&self, by: Index) -> u16 {
        match by {
            Index::Hl => self.pair(HL),
            Index::Ix => self.ix,
            Index::Iy => self.iy,
        }
    }

    fn set_index(&mut self, by: Index, v: u16) {
        match by {
            Index::Hl => self.set_pair(HL, v),
            Index::Ix => self.ix = v,
            Index::Iy => self.iy = v,
        }
    }

    /// Register `n` of an instruction, H and L being those of the index. Not 6, that is memory.
    fn reg(&self, n: u8, by: Index) -> u8 {
        match n {
            7 => self.a,
            4 => (self.index(by) >> 8) as u8,
            5 => self.index(by) as u8,
            n => self.r[n as usize & 3],
        }
    }

    fn set_reg(&mut self, n: u8, by: Index, v: u8) {
        match n {
            7 => self.a = v,
            4 => self.set_index(by, self.index(by) & 0xFF | (v as u16) << 8),
            5 => self.set_index(by, self.index(by) & 0xFF00 | v as u16),
            n => self.r[n as usize & 3] = v,
        }
    }

    /// Pair `p` with SP as the last one.
    fn rp(&self, p: u8, by: Index) -> u16 {
        match p {
            0 => self.pair(BC),
            1 => self.pair(DE),
            2 => self.index(by),
            _ => self.sp,
        }
    }

    fn set_rp(&mut self, p: u8, by: Index, v: u16) {
        match p {
            0 => self.set_pair(BC, v),
            1 => self.set_pair(DE, v),
            2 => self.set_index(by, v),
            _ => self.sp = v,
        }
    }

    /// Where `(HL)` is, or `(IX + d)`; the clocks that the latter costs besides.
    fn place(&mut self, bus: &mut impl Bus, by: Index) -> (u16, u32) {
        if by == Index::Hl {
            return (self.pair(HL), 0);
        }
        let at = self.place_within(bus, by);
        bus.idle(self.pc.wrapping_sub(1), 5);
        (at, 8)
    }

    /// Without the time to add.
    fn place_within(&mut self, bus: &mut impl Bus, by: Index) -> u16 {
        let d = self.next(bus) as i8;
        self.wz = self.index(by).wrapping_add(d as u16);
        self.wz
    }

    fn holds(&self, condition: u8) -> bool {
        let flag = [Z, C, P, S][condition as usize >> 1 & 3];
        (self.f & flag != 0) == (condition & 1 == 1)
    }

    fn add(&mut self, v: u8, carry: u8) {
        let sum = self.a as u16 + v as u16 + carry as u16;
        let r = sum as u8;
        let f = sz(r) | (self.a ^ v ^ r) & H | ((self.a ^ r) & (v ^ r) & 0x80) >> 5 | (sum >> 8) as u8;
        self.a = r;
        self.set_f(f);
    }

    /// What A less this is, and sets the flags for it.
    fn less(&mut self, v: u8, carry: u8) -> u8 {
        let sum = (self.a as u16).wrapping_sub(v as u16).wrapping_sub(carry as u16);
        let r = sum as u8;
        self.set_f(sz(r) | N | (self.a ^ v ^ r) & H | ((self.a ^ v) & (self.a ^ r) & 0x80) >> 5 | (sum >> 8) as u8 & C);
        r
    }

    /// ADD, ADC, SUB, SBC, AND, XOR, OR, CP.
    fn alu(&mut self, what: u8, v: u8) {
        match what {
            0 => self.add(v, 0),
            1 => self.add(v, self.f & C),
            2 => self.a = self.less(v, 0),
            3 => self.a = self.less(v, self.f & C),
            4 => {
                self.a &= v;
                self.set_f(szp(self.a) | H);
            }
            5 => {
                self.a ^= v;
                self.set_f(szp(self.a));
            }
            6 => {
                self.a |= v;
                self.set_f(szp(self.a));
            }
            _ => {
                self.less(v, 0);
                // These two are of what it was compared with.
                self.set_f(self.f & !XY | v & XY);
            }
        }
    }

    fn inc(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        self.set_f(self.f & C | sz(r) | if r & 15 == 0 { H } else { 0 } | if r == 0x80 { P } else { 0 });
        r
    }

    fn dec(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        self.set_f(self.f & C | N | sz(r) | if r & 15 == 15 { H } else { 0 } | if r == 0x7F { P } else { 0 });
        r
    }

    fn add_pair(&mut self, by: Index, v: u16) {
        let a = self.index(by);
        let sum = a as u32 + v as u32;
        self.wz = a.wrapping_add(1);
        self.set_index(by, sum as u16);
        let high = (sum >> 8) as u8;
        self.set_f(self.f & (S | Z | P) | high & XY | ((a ^ v ^ sum as u16) >> 8) as u8 & H | (sum >> 16) as u8);
    }

    fn adc_pair(&mut self, v: u16, subtract: bool) {
        let (a, c) = (self.pair(HL), (self.f & C) as u32);
        let sum = if subtract { (a as u32).wrapping_sub(v as u32).wrapping_sub(c) } else { a as u32 + v as u32 + c };
        let r = sum as u16;
        self.wz = a.wrapping_add(1);
        self.set_pair(HL, r);
        let over = if subtract { (a ^ v) & (a ^ r) } else { (a ^ r) & (v ^ r) };
        let high = (r >> 8) as u8;
        self.set_f(high & (S | XY) | if r == 0 { Z } else { 0 } | ((a ^ v ^ r) >> 8) as u8 & H | (over >> 13) as u8 & P | (sum >> 16) as u8 & C | if subtract { N } else { 0 });
    }

    /// RLC, RRC, RL, RR, SLA, SRA, SLL, SRL.
    fn rotate(&mut self, what: u8, v: u8) -> u8 {
        let c = self.f & C;
        let (r, out) = match what {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | c, v >> 7),
            3 => (v >> 1 | c << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => (v >> 1 | v & 0x80, v & 1),
            6 => (v << 1 | 1, v >> 7),
            _ => (v >> 1, v & 1),
        };
        self.set_f(szp(r) | out);
        r
    }

    /// It takes a clock more on the last byte of its address.
    fn call_far(&mut self, bus: &mut impl Bus, to: u16) {
        bus.idle(self.pc.wrapping_sub(1), 1);
        self.call(bus, to);
    }

    fn call(&mut self, bus: &mut impl Bus, to: u16) {
        self.push(bus, self.pc);
        (self.pc, self.wz) = (to, to);
    }

    fn jump_near(&mut self, d: u8) {
        self.pc = self.pc.wrapping_add(d as i8 as u16);
        self.wz = self.pc;
    }

    /// The same, and the time to add.
    fn jump_near_on(&mut self, bus: &mut impl Bus, d: u8) {
        bus.idle(self.pc.wrapping_sub(1), 5);
        self.jump_near(d);
    }

    fn daa(&mut self) {
        let (mut by, mut c) = (0, self.f & C);
        if self.f & H != 0 || self.a & 15 > 9 {
            by = 6;
        }
        if c != 0 || self.a > 0x99 {
            by |= 0x60;
            c = C;
        }
        let r = if self.f & N != 0 { self.a.wrapping_sub(by) } else { self.a.wrapping_add(by) };
        let f = szp(r) | self.f & N | c | (self.a ^ r) & H;
        self.a = r;
        self.set_f(f);
    }

    /// An interrupt that can be switched off, if it is taken: its clocks. `vector`: what is on the bus then.
    pub fn interrupt(&mut self, bus: &mut impl Bus, vector: u8) -> Option<u32> {
        if !self.iff1 || self.after_ei {
            return None;
        }
        (self.halted, self.iff1, self.iff2, self.q) = (false, false, false, 0);
        self.turn();
        // Nobody else has the bus while it asks who it was.
        bus.idle(0, 7);
        self.push(bus, self.pc);
        self.pc = match self.mode {
            2 => self.word(bus, u16::from_be_bytes([self.i, vector])),
            // In mode 0 it does what is on the bus: with nothing there that is RST 38, too.
            _ => 0x38,
        };
        self.wz = self.pc;
        Some(if self.mode == 2 { 19 } else { 13 })
    }

    /// The one that can't: its clocks.
    pub fn nmi(&mut self, bus: &mut impl Bus) -> u32 {
        (self.halted, self.iff1, self.after_ei, self.q) = (false, false, false, 0);
        self.turn();
        bus.idle(0, 5);
        self.push(bus, self.pc);
        (self.pc, self.wz) = (0x66, 0x66);
        11
    }

    /// One instruction, with all that stands before it: its clocks.
    pub fn step(&mut self, bus: &mut impl Bus) -> u32 {
        self.after_ei = false;
        if self.halted {
            self.turn();
            self.q = 0;
            bus.halt(self.pc);
            return 4;
        }
        let (mut by, mut clocks) = (Index::Hl, 0);
        let mut q = core::mem::take(&mut self.q);
        loop {
            let op = self.fetch(bus);
            match op {
                0xDD => by = Index::Ix,
                0xFD => by = Index::Iy,
                0xCB if by == Index::Hl => {
                    let op = self.fetch(bus);
                    return clocks + self.bits(bus, op);
                }
                0xCB => return clocks + self.bits_at(bus, by),
                0xED => {
                    let op = self.fetch(bus);
                    return clocks + self.more(bus, op);
                }
                _ => return clocks + self.plain(bus, op, by, q),
            }
            // A prefix is an instruction that sets no flags.
            (clocks, q) = (clocks + 4, 0);
        }
    }

    fn plain(&mut self, bus: &mut impl Bus, op: u8, by: Index, q: u8) -> u32 {
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        match (x, z) {
            (0, 0) => match y {
                0 => 4,
                1 => {
                    let af = u16::from_be_bytes([self.a, self.f]);
                    [self.a, self.f] = self.other[0].to_be_bytes();
                    self.other[0] = af;
                    4
                }
                2 => {
                    bus.idle(self.ir(), 1);
                    let d = self.next(bus);
                    self.r[0] = self.r[0].wrapping_sub(1);
                    if self.r[0] == 0 {
                        return 8;
                    }
                    self.jump_near_on(bus, d);
                    13
                }
                _ => {
                    let d = self.next(bus);
                    if y > 3 && !self.holds(y - 4) {
                        return 7;
                    }
                    self.jump_near_on(bus, d);
                    12
                }
            },
            (0, 1) if y & 1 == 0 => {
                let v = self.next_word(bus);
                self.set_rp(y >> 1, by, v);
                10
            }
            (0, 1) => {
                bus.idle(self.ir(), 7);
                self.add_pair(by, self.rp(y >> 1, by));
                11
            }
            (0, 2) => match y {
                0 | 2 => {
                    let at = self.pair(y as usize);
                    bus.write(at, self.a);
                    self.wz = u16::from_be_bytes([self.a, (at as u8).wrapping_add(1)]);
                    7
                }
                1 | 3 => {
                    let at = self.pair(y as usize - 1);
                    self.a = bus.read(at);
                    self.wz = at.wrapping_add(1);
                    7
                }
                4 => {
                    let at = self.next_word(bus);
                    self.set_word(bus, at, self.index(by));
                    self.wz = at.wrapping_add(1);
                    16
                }
                5 => {
                    let at = self.next_word(bus);
                    let v = self.word(bus, at);
                    self.set_index(by, v);
                    self.wz = at.wrapping_add(1);
                    16
                }
                6 => {
                    let at = self.next_word(bus);
                    bus.write(at, self.a);
                    self.wz = u16::from_be_bytes([self.a, (at as u8).wrapping_add(1)]);
                    13
                }
                _ => {
                    let at = self.next_word(bus);
                    self.a = bus.read(at);
                    self.wz = at.wrapping_add(1);
                    13
                }
            },
            (0, 3) => {
                bus.idle(self.ir(), 2);
                let v = self.rp(y >> 1, by);
                self.set_rp(y >> 1, by, if y & 1 == 0 { v.wrapping_add(1) } else { v.wrapping_sub(1) });
                6
            }
            (0, 4 | 5) => {
                let change = |z80: &mut Self, v| if z == 4 { z80.inc(v) } else { z80.dec(v) };
                if y == 6 {
                    let (at, more) = self.place(bus, by);
                    let v = bus.read(at);
                    bus.idle(at, 1);
                    let v = change(self, v);
                    bus.write(at, v);
                    return 11 + more;
                }
                let v = change(self, self.reg(y, by));
                self.set_reg(y, by, v);
                4
            }
            (0, 6) => {
                if y == 6 && by == Index::Hl {
                    let v = self.next(bus);
                    bus.write(self.pair(HL), v);
                    return 10;
                }
                if y == 6 {
                    let at = self.place_within(bus, by);
                    let v = self.next(bus);
                    // It adds while it reads.
                    bus.idle(self.pc.wrapping_sub(1), 2);
                    bus.write(at, v);
                    return 15;
                }
                let v = self.next(bus);
                self.set_reg(y, by, v);
                7
            }
            (0, _) => {
                match y {
                    0..4 => {
                        let kept = self.f & (S | Z | P);
                        self.a = self.rotate(y, self.a);
                        self.set_f(kept | self.f & C | self.a & XY);
                    }
                    4 => self.daa(),
                    5 => {
                        self.a = !self.a;
                        self.set_f(self.f & (S | Z | P | C) | H | N | self.a & XY);
                    }
                    _ => {
                        let c = self.f & C;
                        let carry = if y == 6 { C } else if c == 1 { H } else { C };
                        self.set_f(self.f & (S | Z | P) | carry | ((q ^ self.f) | self.a) & XY);
                    }
                }
                4
            }
            (1, _) if op == 0x76 => {
                self.halted = true;
                4
            }
            (1, 6) => {
                let (at, more) = self.place(bus, by);
                let v = bus.read(at);
                // H and L themselves here.
                self.set_reg(y, Index::Hl, v);
                7 + more
            }
            (1, _) if y == 6 => {
                let (at, more) = self.place(bus, by);
                bus.write(at, self.reg(z, Index::Hl));
                7 + more
            }
            (1, _) => {
                self.set_reg(y, by, self.reg(z, by));
                4
            }
            (2, 6) => {
                let (at, more) = self.place(bus, by);
                let v = bus.read(at);
                self.alu(y, v);
                7 + more
            }
            (2, _) => {
                self.alu(y, self.reg(z, by));
                4
            }
            (_, 0) => {
                bus.idle(self.ir(), 1);
                if !self.holds(y) {
                    return 5;
                }
                self.pc = self.pop(bus);
                self.wz = self.pc;
                11
            }
            (_, 1) if y & 1 == 0 => {
                let v = self.pop(bus);
                if y == 6 { [self.a, self.f] = v.to_be_bytes() } else { self.set_rp(y >> 1, by, v) }
                10
            }
            (_, 1) => match y >> 1 {
                0 => {
                    self.pc = self.pop(bus);
                    self.wz = self.pc;
                    10
                }
                1 => {
                    for (i, at) in [(1, BC), (2, DE), (3, HL)] {
                        let v = self.pair(at);
                        self.set_pair(at, self.other[i]);
                        self.other[i] = v;
                    }
                    4
                }
                2 => {
                    self.pc = self.index(by);
                    4
                }
                _ => {
                    bus.idle(self.ir(), 2);
                    self.sp = self.index(by);
                    6
                }
            },
            (_, 2) => {
                let to = self.next_word(bus);
                self.wz = to;
                if self.holds(y) {
                    self.pc = to;
                }
                10
            }
            (_, 3) => match y {
                0 => {
                    self.pc = self.next_word(bus);
                    self.wz = self.pc;
                    10
                }
                2 => {
                    let port = self.next(bus);
                    bus.output(u16::from_be_bytes([self.a, port]), self.a);
                    self.wz = u16::from_be_bytes([self.a, port.wrapping_add(1)]);
                    11
                }
                3 => {
                    let port = u16::from_be_bytes([self.a, self.next(bus)]);
                    self.a = bus.input(port);
                    self.wz = port.wrapping_add(1);
                    11
                }
                4 => {
                    let v = self.word(bus, self.sp);
                    let high = self.sp.wrapping_add(1);
                    bus.idle(high, 1);
                    let [low_part, high_part] = self.index(by).to_le_bytes();
                    bus.write(high, high_part);
                    bus.write(self.sp, low_part);
                    bus.idle(self.sp, 2);
                    self.set_index(by, v);
                    self.wz = v;
                    19
                }
                5 => {
                    // Always HL.
                    let v = self.pair(DE);
                    self.set_pair(DE, self.pair(HL));
                    self.set_pair(HL, v);
                    4
                }
                _ => {
                    (self.iff1, self.iff2, self.after_ei) = (y == 7, y == 7, y == 7);
                    4
                }
            },
            (_, 4) => {
                let to = self.next_word(bus);
                self.wz = to;
                if !self.holds(y) {
                    return 10;
                }
                self.call_far(bus, to);
                17
            }
            (_, 5) if y & 1 == 0 => {
                bus.idle(self.ir(), 1);
                let v = if y == 6 { u16::from_be_bytes([self.a, self.f]) } else { self.rp(y >> 1, by) };
                self.push(bus, v);
                11
            }
            (_, 5) => {
                let to = self.next_word(bus);
                self.call_far(bus, to);
                17
            }
            (_, 6) => {
                let v = self.next(bus);
                self.alu(y, v);
                7
            }
            _ => {
                bus.idle(self.ir(), 1);
                self.call(bus, y as u16 * 8);
                11
            }
        }
    }

    /// BIT, with the two flags that come from elsewhere.
    fn test(&mut self, bit: u8, v: u8, shows: u8) {
        let r = v & 1 << bit;
        self.set_f(self.f & C | H | szp(r) & !XY | shows & XY);
    }

    /// Behind CB.
    fn bits(&mut self, bus: &mut impl Bus, op: u8) -> u32 {
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        let at = self.pair(HL);
        let v = if z == 6 { bus.read(at) } else { self.reg(z, Index::Hl) };
        if z == 6 {
            bus.idle(at, 1);
        }
        let r = match x {
            0 => self.rotate(y, v),
            1 => {
                self.test(y, v, if z == 6 { (self.wz >> 8) as u8 } else { v });
                return if z == 6 { 12 } else { 8 };
            }
            2 => v & !(1 << y),
            _ => v | 1 << y,
        };
        if z == 6 {
            bus.write(at, r);
            return 15;
        }
        self.set_reg(z, Index::Hl, r);
        8
    }

    /// Behind DD CB or FD CB: always with memory, and the result goes to a register, too.
    fn bits_at(&mut self, bus: &mut impl Bus, by: Index) -> u32 {
        let at = self.place_within(bus, by);
        let op = self.next(bus);
        bus.idle(self.pc.wrapping_sub(1), 2);
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        let v = bus.read(at);
        bus.idle(at, 1);
        let r = match x {
            0 => self.rotate(y, v),
            1 => {
                self.test(y, v, (at >> 8) as u8);
                return 16;
            }
            2 => v & !(1 << y),
            _ => v | 1 << y,
        };
        bus.write(at, r);
        if z != 6 {
            self.set_reg(z, Index::Hl, r);
        }
        19
    }

    /// Behind ED.
    fn more(&mut self, bus: &mut impl Bus, op: u8) -> u32 {
        let (x, y, z) = (op >> 6, op >> 3 & 7, op & 7);
        match (x, z) {
            (1, 0) => {
                let port = self.pair(BC);
                let v = bus.input(port);
                self.wz = port.wrapping_add(1);
                if y != 6 {
                    self.set_reg(y, Index::Hl, v);
                }
                self.set_f(self.f & C | szp(v));
                12
            }
            (1, 1) => {
                let port = self.pair(BC);
                bus.output(port, if y == 6 { 0 } else { self.reg(y, Index::Hl) });
                self.wz = port.wrapping_add(1);
                12
            }
            (1, 2) => {
                bus.idle(self.ir(), 7);
                self.adc_pair(self.rp(y >> 1, Index::Hl), y & 1 == 0);
                15
            }
            (1, 3) => {
                let at = self.next_word(bus);
                if y & 1 == 0 {
                    self.set_word(bus, at, self.rp(y >> 1, Index::Hl));
                } else {
                    let v = self.word(bus, at);
                    self.set_rp(y >> 1, Index::Hl, v);
                }
                self.wz = at.wrapping_add(1);
                20
            }
            (1, 4) => {
                let v = core::mem::take(&mut self.a);
                self.a = self.less(v, 0);
                8
            }
            (1, 5) => {
                self.pc = self.pop(bus);
                self.wz = self.pc;
                self.iff1 = self.iff2;
                14
            }
            (1, 6) => {
                self.mode = [0, 0, 1, 2][y as usize & 3];
                8
            }
            (1, _) => {
                if y < 4 {
                    bus.idle(self.ir(), 1);
                }
                match y {
                    0 => self.i = self.a,
                    1 => self.refresh = self.a,
                    2 | 3 => {
                        self.a = if y == 2 { self.i } else { self.refresh };
                        self.set_f(self.f & C | sz(self.a) | if self.iff2 { P } else { 0 });
                    }
                    4 | 5 => {
                        let at = self.pair(HL);
                        let v = bus.read(at);
                        bus.idle(at, 4);
                        let (a, new) = if y == 4 { (self.a & 0xF0 | v & 15, self.a << 4 | v >> 4) } else { (self.a & 0xF0 | v >> 4, v << 4 | self.a & 15) };
                        bus.write(at, new);
                        self.a = a;
                        self.wz = at.wrapping_add(1);
                        self.set_f(self.f & C | szp(a));
                        return 18;
                    }
                    _ => return 8,
                }
                9
            }
            (2, 0..4) if y >= 4 => self.block(bus, y, z),
            // All others do nothing.
            _ => 8,
        }
    }

    /// LDI, CPI, INI, OUTI, downwards with bit 0 of `y`, again and again with bit 1.
    fn block(&mut self, bus: &mut impl Bus, y: u8, z: u8) -> u32 {
        let step = if y & 1 == 0 { 1 } else { 0xFFFF };
        let hl = self.pair(HL);
        // What is on the address lines when it goes back to do it again.
        let mut last = hl;
        let again = match z {
            0 => {
                let (v, de, left) = (bus.read(hl), self.pair(DE), self.pair(BC).wrapping_sub(1));
                bus.write(de, v);
                bus.idle(de, 2);
                last = de;
                self.set_pair(DE, de.wrapping_add(step));
                self.set_pair(BC, left);
                let n = v.wrapping_add(self.a);
                self.set_f(self.f & (S | Z | C) | n & X | n << 4 & Y | if left != 0 { P } else { 0 });
                left != 0
            }
            1 => {
                let (v, left) = (bus.read(hl), self.pair(BC).wrapping_sub(1));
                bus.idle(hl, 5);
                self.set_pair(BC, left);
                self.wz = self.wz.wrapping_add(step);
                let r = self.a.wrapping_sub(v);
                let half = (self.a ^ v ^ r) & H;
                let n = r.wrapping_sub(half >> 4);
                self.set_f(self.f & C | N | sz(r) & !XY | half | n & X | n << 4 & Y | if left != 0 { P } else { 0 });
                left != 0 && r != 0
            }
            _ => {
                bus.idle(self.ir(), 1);
                let bc = self.pair(BC);
                let (v, sum) = if z == 2 {
                    let v = bus.input(bc);
                    self.wz = bc.wrapping_add(step);
                    self.r[0] = self.r[0].wrapping_sub(1);
                    bus.write(hl, v);
                    (v, v as u16 + (bc as u8).wrapping_add(step as u8) as u16)
                } else {
                    let v = bus.read(hl);
                    self.r[0] = self.r[0].wrapping_sub(1);
                    let bc = self.pair(BC);
                    self.wz = bc.wrapping_add(step);
                    bus.output(bc, v);
                    last = bc;
                    (v, v as u16 + hl.wrapping_add(step) as u8 as u16)
                };
                let (b, carry) = (self.r[0], if sum > 255 { H | C } else { 0 });
                self.set_f(sz(b) | v >> 6 & N | carry | szp(sum as u8 & 7 ^ b) & P);
                b != 0
            }
        };
        self.set_pair(HL, hl.wrapping_add(step));
        if y < 6 || !again {
            return 16;
        }
        bus.idle(last, 5);
        // It is the same instruction once more, and the flags show where it is.
        self.pc = self.pc.wrapping_sub(2);
        let high = (self.pc >> 8) as u8;
        let mut f = self.f & !XY | high & XY;
        self.wz = self.pc.wrapping_add(1);
        if z >= 2 {
            let b = self.r[0];
            if f & C != 0 {
                let (n, half) = if f & N != 0 { (b.wrapping_sub(1), b & 15 == 0) } else { (b.wrapping_add(1), b & 15 == 15) };
                f = f & !H | if half { H } else { 0 };
                f ^= (szp(n & 7) ^ P) & P;
            } else {
                f ^= (szp(b & 7) ^ P) & P;
            }
        }
        self.set_f(f);
        21
    }
}
