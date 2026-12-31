//! Instructions of 64 bit ARM, one function for each kind. `Size` says whether it works with 32 or 64 bits.

use alloc::vec::Vec;

/// 0 to 30.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reg(pub u8);

/// Always zero; in addresses and additions of small numbers the stack pointer.
pub const ZR: Reg = Reg(31);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    W,
    X,
}
use Size::X;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Cond {
    Eq,
    Ne,
    Hs,
    Lo,
    Mi,
    Pl,
    Vs,
    Vc,
    Hi,
    Ls,
    Ge,
    Lt,
    Gt,
    Le,
}

impl Cond {
    pub fn opposite(self) -> Self {
        use Cond::*;
        [Ne, Eq, Lo, Hs, Pl, Mi, Vc, Vs, Ls, Hi, Lt, Ge, Le, Gt][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    Lsl(u8),
    Lsr(u8),
    Asr(u8),
}

/// A place in the code, perhaps one that comes later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label(usize);

#[derive(Default)]
pub struct Asm {
    words: Vec<u32>,
    labels: Vec<Option<usize>>,
    /// Instructions that want to go to a label that has no place yet.
    waiting: Vec<(usize, Label)>,
}

const fn n(r: Reg) -> u32 {
    r.0 as u32 & 31
}

fn sf(size: Size) -> u32 {
    ((size == X) as u32) << 31
}

impl Asm {
    /// Empty again; its memory is kept.
    pub fn clear(&mut self) {
        self.words.clear();
        self.labels.clear();
        self.waiting.clear();
    }

    pub fn words(&self) -> &[u32] {
        debug_assert!(self.waiting.is_empty(), "a label without a place");
        &self.words
    }

    /// Words so far.
    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn word(&mut self, word: u32) {
        self.words.push(word);
    }

    /// Data of eight bytes.
    pub fn data(&mut self, value: u64) {
        self.word(value as u32);
        self.word((value >> 32) as u32);
    }

    // Labels.

    pub fn label(&mut self) -> Label {
        self.labels.push(None);
        Label(self.labels.len() - 1)
    }

    /// It is here.
    pub fn place(&mut self, label: Label) {
        let here = self.words.len();
        self.labels[label.0] = Some(here);
        let mut waiting = core::mem::take(&mut self.waiting);
        waiting.retain(|(at, wanted)| {
            if *wanted == label {
                self.aim(*at, here);
            }
            *wanted != label
        });
        self.waiting = waiting;
    }

    /// In words from the beginning.
    pub fn place_of(&self, label: Label) -> Option<usize> {
        self.labels[label.0]
    }

    fn aim(&mut self, at: usize, to: usize) {
        let by = to as i64 - at as i64;
        let word = &mut self.words[at];
        // How far each kind reaches, and where the number stands.
        let (bits, shift) = match *word >> 24 & 0x7F {
            0x14..=0x17 => (26, 0),
            0x36 | 0x37 => (14, 5),
            _ => (19, 5),
        };
        assert!((-(1 << (bits - 1))..1 << (bits - 1)).contains(&by), "too far");
        *word |= (by as u32 & ((1 << bits) - 1)) << shift;
    }

    fn to(&mut self, word: u32, label: Label) {
        self.word(word);
        let at = self.words.len() - 1;
        match self.labels[label.0] {
            Some(to) => self.aim(at, to),
            None => self.waiting.push((at, label)),
        }
    }

    // Jumps.

    pub fn b(&mut self, to: Label) {
        self.to(0x1400_0000, to);
    }

    pub fn b_if(&mut self, cond: Cond, to: Label) {
        self.to(0x5400_0000 | cond as u32, to);
    }

    pub fn cbz(&mut self, size: Size, r: Reg, to: Label) {
        self.to(sf(size) | 0x3400_0000 | n(r), to);
    }

    pub fn cbnz(&mut self, size: Size, r: Reg, to: Label) {
        self.to(sf(size) | 0x3500_0000 | n(r), to);
    }

    /// If this bit is 0. Reaches 32 KB.
    pub fn tbz(&mut self, r: Reg, bit: u8, to: Label) {
        self.to(0x3600_0000 | (bit as u32 >> 5) << 31 | (bit as u32 & 31) << 19 | n(r), to);
    }

    pub fn tbnz(&mut self, r: Reg, bit: u8, to: Label) {
        self.to(0x3700_0000 | (bit as u32 >> 5) << 31 | (bit as u32 & 31) << 19 | n(r), to);
    }

    /// To other code: this one will be at `at`, that one is at `to`. Reaches 128 MB.
    pub fn b_far(&mut self, at: usize, to: usize) {
        let by = (to as i64 - at as i64) / 4 - self.words.len() as i64;
        assert!((-(1 << 25)..1 << 25).contains(&by), "too far");
        self.word(0x1400_0000 | by as u32 & 0x03FF_FFFF);
    }

    /// The same, and register 30 is where it comes back to.
    pub fn bl_far(&mut self, at: usize, to: usize) {
        self.b_far(at, to);
        if let Some(word) = self.words.last_mut() {
            *word |= 1 << 31;
        }
    }

    pub fn br(&mut self, r: Reg) {
        self.word(0xD61F_0000 | n(r) << 5);
    }

    pub fn blr(&mut self, r: Reg) {
        self.word(0xD63F_0000 | n(r) << 5);
    }

    pub fn ret(&mut self) {
        self.word(0xD65F_03C0);
    }

    // Numbers.

    /// Any number, in one to four instructions.
    pub fn mov_num(&mut self, size: Size, d: Reg, value: u64) {
        let (parts, value) = if size == X { (4, value) } else { (2, value & 0xFFFF_FFFF) };
        let part = |i: u32| (value >> (16 * i)) as u32 & 0xFFFF;
        let ones = (0..parts).filter(|i| part(*i) == 0xFFFF).count();
        let zeros = (0..parts).filter(|i| part(*i) == 0).count();
        // From all ones (MOVN) or from zero (MOVZ), whatever leaves less to do.
        let (rest, first, flip) = if ones > zeros { (0xFFFF, 0x1280_0000, 0xFFFF) } else { (0, 0x5280_0000, 0) };
        let mut begun = false;
        for i in (0..parts).filter(|i| part(*i) != rest) {
            let (op, v) = if begun { (0x7280_0000, part(i)) } else { (first, part(i) ^ flip) };
            self.word(sf(size) | op | i << 21 | v << 5 | n(d));
            begun = true;
        }
        if !begun {
            self.word(sf(size) | first | n(d));
        }
    }

    pub fn mov(&mut self, size: Size, d: Reg, a: Reg) {
        self.word(sf(size) | 0x2A00_03E0 | n(a) << 16 | n(d));
    }

    // Three registers, the last one shifted.

    fn three(&mut self, op: u32, size: Size, d: Reg, a: Reg, b: Reg, shift: Shift) {
        let (kind, by) = match shift {
            Shift::Lsl(by) => (0, by),
            Shift::Lsr(by) => (1, by),
            Shift::Asr(by) => (2, by),
        };
        self.word(sf(size) | op | kind << 22 | n(b) << 16 | (by as u32 & 63) << 10 | n(a) << 5 | n(d));
    }

    pub fn add(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.add_by(size, d, a, b, Shift::Lsl(0));
    }

    pub fn add_by(&mut self, size: Size, d: Reg, a: Reg, b: Reg, shift: Shift) {
        self.three(0x0B00_0000, size, d, a, b, shift);
    }

    pub fn sub(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.three(0x4B00_0000, size, d, a, b, Shift::Lsl(0));
    }

    pub fn adds_by(&mut self, size: Size, d: Reg, a: Reg, b: Reg, shift: Shift) {
        self.three(0x2B00_0000, size, d, a, b, shift);
    }

    pub fn subs_by(&mut self, size: Size, d: Reg, a: Reg, b: Reg, shift: Shift) {
        self.three(0x6B00_0000, size, d, a, b, shift);
    }

    /// a + b + C.
    pub fn adcs(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.three(0x3A00_0000, size, d, a, b, Shift::Lsl(0));
    }

    /// a - b, and one less if C isn't set.
    pub fn sbcs(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.three(0x7A00_0000, size, d, a, b, Shift::Lsl(0));
    }

    pub fn cmp(&mut self, size: Size, a: Reg, b: Reg) {
        self.subs_by(size, ZR, a, b, Shift::Lsl(0));
    }

    pub fn and(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.and_by(size, d, a, b, Shift::Lsl(0));
    }

    pub fn and_by(&mut self, size: Size, d: Reg, a: Reg, b: Reg, shift: Shift) {
        self.three(0x0A00_0000, size, d, a, b, shift);
    }

    pub fn orr(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.orr_by(size, d, a, b, Shift::Lsl(0));
    }

    pub fn orr_by(&mut self, size: Size, d: Reg, a: Reg, b: Reg, shift: Shift) {
        self.three(0x2A00_0000, size, d, a, b, shift);
    }

    pub fn eor(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.eor_by(size, d, a, b, Shift::Lsl(0));
    }

    pub fn eor_by(&mut self, size: Size, d: Reg, a: Reg, b: Reg, shift: Shift) {
        self.three(0x4A00_0000, size, d, a, b, shift);
    }

    /// a and not b.
    pub fn bic(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.three(0x0A20_0000, size, d, a, b, Shift::Lsl(0));
    }

    /// Not b.
    pub fn mvn(&mut self, size: Size, d: Reg, b: Reg) {
        self.three(0x2A20_0000, size, d, ZR, b, Shift::Lsl(0));
    }

    /// a + b, the lower 32 bits of b.
    pub fn add_long(&mut self, d: Reg, a: Reg, b: Reg) {
        self.word(0x8B20_4000 | n(b) << 16 | n(a) << 5 | n(d));
    }

    /// a + the lowest 16 bits of b with their sign, times 1, 2, 4 or 8 (`by` 0 to 3).
    pub fn add_half(&mut self, d: Reg, a: Reg, b: Reg, by: u8) {
        self.word(0x0B20_A000 | n(b) << 16 | (by as u32 & 3) << 10 | n(a) << 5 | n(d));
    }

    // With a number.

    /// 0 to 4095. `d` and `a` may be the stack pointer.
    pub fn add_num(&mut self, size: Size, d: Reg, a: Reg, value: u32) {
        self.small(0x1100_0000, size, d, a, value);
    }

    pub fn sub_num(&mut self, size: Size, d: Reg, a: Reg, value: u32) {
        self.small(0x5100_0000, size, d, a, value);
    }

    pub fn cmp_num(&mut self, size: Size, a: Reg, value: u32) {
        self.small(0x7100_0000, size, ZR, a, value);
    }

    /// The same as `add_num` and `sub_num`, and sets the flags. `a` may be the stack pointer, `d` is always zero then.
    pub fn adds_num(&mut self, size: Size, d: Reg, a: Reg, value: u32) {
        self.small(0x3100_0000, size, d, a, value);
    }

    pub fn subs_num(&mut self, size: Size, d: Reg, a: Reg, value: u32) {
        self.small(0x7100_0000, size, d, a, value);
    }

    fn small(&mut self, op: u32, size: Size, d: Reg, a: Reg, value: u32) {
        assert!(value < 0x1000);
        self.word(sf(size) | op | value << 10 | n(a) << 5 | n(d));
    }

    /// d = a + any number, of 32 bits; `free` may be overwritten.
    pub fn add_any(&mut self, d: Reg, a: Reg, value: u32, free: Reg) {
        const TWELVE_UP: u32 = 1 << 22;
        let minus = value.wrapping_neg();
        match (value, minus) {
            (0, _) if d == a => {}
            (0, _) => self.mov(Size::W, d, a),
            (0..0x1000, _) => self.add_num(Size::W, d, a, value),
            (_, 0..0x1000) => self.sub_num(Size::W, d, a, minus),
            _ if value & 0xFFF == 0 && value >> 24 == 0 => self.small(0x1100_0000 | TWELVE_UP, Size::W, d, a, value >> 12),
            _ => {
                self.mov_num(Size::W, free, value as u64);
                self.add(Size::W, d, a, free);
            }
        }
    }

    /// AND with a number that is `len` ones from bit `from` on, of 32 bits.
    pub fn and_ones(&mut self, d: Reg, a: Reg, from: u8, len: u8) {
        self.ones(0x1200_0000, d, a, from, len);
    }

    pub fn eor_ones(&mut self, d: Reg, a: Reg, from: u8, len: u8) {
        self.ones(0x5200_0000, d, a, from, len);
    }

    pub fn orr_ones(&mut self, d: Reg, a: Reg, from: u8, len: u8) {
        self.ones(0x3200_0000, d, a, from, len);
    }

    fn ones(&mut self, op: u32, d: Reg, a: Reg, from: u8, len: u8) {
        assert!((1..32).contains(&len) && from < 32);
        self.word(op | ((32 - from as u32) % 32) << 16 | (len as u32 - 1) << 10 | n(a) << 5 | n(d));
    }

    // Bits.

    /// `len` bits from bit `from` on.
    pub fn ubfx(&mut self, size: Size, d: Reg, a: Reg, from: u8, len: u8) {
        self.field(0x5300_0000, size, d, a, from, from + len - 1);
    }

    /// The same with their sign.
    pub fn sbfx(&mut self, size: Size, d: Reg, a: Reg, from: u8, len: u8) {
        self.field(0x1300_0000, size, d, a, from, from + len - 1);
    }

    /// The lowest `len` bits of a into d, from bit `to` on; the rest of d stays.
    pub fn bfi(&mut self, size: Size, d: Reg, a: Reg, to: u8, len: u8) {
        let bits = if size == X { 64 } else { 32 };
        self.field(0x3300_0000, size, d, a, (bits - to) % bits, len - 1);
    }

    /// `len` bits of a from bit `from` on into the lowest ones of d; the rest of d stays.
    pub fn bfxil(&mut self, size: Size, d: Reg, a: Reg, from: u8, len: u8) {
        self.field(0x3300_0000, size, d, a, from, from + len - 1);
    }

    fn field(&mut self, op: u32, size: Size, d: Reg, a: Reg, r: u8, s: u8) {
        self.word(sf(size) | op | ((size == X) as u32) << 22 | (r as u32) << 16 | (s as u32) << 10 | n(a) << 5 | n(d));
    }

    pub fn lsl_num(&mut self, size: Size, d: Reg, a: Reg, by: u8) {
        let bits = if size == X { 64 } else { 32 };
        self.field(0x5300_0000, size, d, a, (bits - by) % bits, bits - 1 - by);
    }

    pub fn lsr_num(&mut self, size: Size, d: Reg, a: Reg, by: u8) {
        self.field(0x5300_0000, size, d, a, by, if size == X { 63 } else { 31 });
    }

    pub fn asr_num(&mut self, size: Size, d: Reg, a: Reg, by: u8) {
        self.field(0x1300_0000, size, d, a, by, if size == X { 63 } else { 31 });
    }

    /// The bits of a (high) and b (low) in a row, from bit `from` of b on.
    pub fn extr(&mut self, size: Size, d: Reg, a: Reg, b: Reg, from: u8) {
        self.word(sf(size) | 0x1380_0000 | ((size == X) as u32) << 22 | n(b) << 16 | (from as u32) << 10 | n(a) << 5 | n(d));
    }

    fn two(&mut self, op: u32, size: Size, d: Reg, a: Reg, b: Reg) {
        self.word(sf(size) | 0x1AC0_0000 | op << 10 | n(b) << 16 | n(a) << 5 | n(d));
    }

    pub fn lsl(&mut self, size: Size, d: Reg, a: Reg, by: Reg) {
        self.two(8, size, d, a, by);
    }

    pub fn lsr(&mut self, size: Size, d: Reg, a: Reg, by: Reg) {
        self.two(9, size, d, a, by);
    }

    pub fn asr(&mut self, size: Size, d: Reg, a: Reg, by: Reg) {
        self.two(10, size, d, a, by);
    }

    pub fn ror(&mut self, size: Size, d: Reg, a: Reg, by: Reg) {
        self.two(11, size, d, a, by);
    }

    pub fn mul(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.word(sf(size) | 0x1B00_7C00 | n(b) << 16 | n(a) << 5 | n(d));
    }

    /// c - a * b.
    pub fn msub(&mut self, size: Size, d: Reg, a: Reg, b: Reg, c: Reg) {
        self.word(sf(size) | 0x1B00_8000 | n(b) << 16 | n(c) << 10 | n(a) << 5 | n(d));
    }

    /// Something divided by 0 is 0, and the smallest number by -1 is itself.
    pub fn sdiv(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.two(3, size, d, a, b);
    }

    pub fn udiv(&mut self, size: Size, d: Reg, a: Reg, b: Reg) {
        self.two(2, size, d, a, b);
    }

    /// How many bits at the top are 0.
    pub fn clz(&mut self, size: Size, d: Reg, a: Reg) {
        self.word(sf(size) | 0x5AC0_1000 | n(a) << 5 | n(d));
    }

    /// 32 bits by 32 bits, all 64 of the result, with signs.
    pub fn smull(&mut self, d: Reg, a: Reg, b: Reg) {
        self.word(0x9B20_7C00 | n(b) << 16 | n(a) << 5 | n(d));
    }

    pub fn umull(&mut self, d: Reg, a: Reg, b: Reg) {
        self.word(0x9BA0_7C00 | n(b) << 16 | n(a) << 5 | n(d));
    }

    /// The bytes the other way round: for machines that have the high one first.
    pub fn rev(&mut self, size: Size, d: Reg, a: Reg) {
        self.word(sf(size) | 0x5AC0_0800 | ((size == X) as u32) << 10 | n(a) << 5 | n(d));
    }

    /// The same in each half of 32 bits.
    pub fn rev16(&mut self, d: Reg, a: Reg) {
        self.word(0x5AC0_0400 | n(a) << 5 | n(d));
    }

    // Conditions.

    /// 1 if so, else 0.
    pub fn cset(&mut self, d: Reg, cond: Cond) {
        self.word(0x1A9F_07E0 | (cond.opposite() as u32) << 12 | n(d));
    }

    pub fn csel(&mut self, size: Size, d: Reg, yes: Reg, no: Reg, cond: Cond) {
        self.word(sf(size) | 0x1A80_0000 | n(no) << 16 | (cond as u32) << 12 | n(yes) << 5 | n(d));
    }

    /// N, Z, C and V in bits 31 to 28.
    pub fn flags_to(&mut self, d: Reg) {
        self.word(0xD53B_4200 | n(d));
    }

    pub fn flags_from(&mut self, a: Reg) {
        self.word(0xD51B_4200 | n(a));
    }

    // Memory. `bytes`: 0 to 3 for 1, 2, 4 and 8.

    /// `at`: a multiple of the size, below 4096 times of it.
    pub fn ldr(&mut self, bytes: u8, d: Reg, base: Reg, at: usize) {
        self.access(0x3940_0000, bytes, d, base, at);
    }

    pub fn str(&mut self, bytes: u8, d: Reg, base: Reg, at: usize) {
        self.access(0x3900_0000, bytes, d, base, at);
    }

    fn access(&mut self, op: u32, bytes: u8, d: Reg, base: Reg, at: usize) {
        let slot = at >> bytes;
        assert!(slot << bytes == at && slot < 0x1000, "no such place: {at}");
        self.word(op | (bytes as u32) << 30 | (slot as u32) << 10 | n(base) << 5 | n(d));
    }

    /// At base + the 32 bits of `index`.
    pub fn ldr_at(&mut self, bytes: u8, d: Reg, base: Reg, index: Reg) {
        self.word(0x3860_4800 | (bytes as u32) << 30 | n(index) << 16 | n(base) << 5 | n(d));
    }

    pub fn str_at(&mut self, bytes: u8, d: Reg, base: Reg, index: Reg) {
        self.word(0x3820_4800 | (bytes as u32) << 30 | n(index) << 16 | n(base) << 5 | n(d));
    }

    /// Of 1 or 2 bytes, with their sign to 32 bits.
    pub fn ldrs_at(&mut self, bytes: u8, d: Reg, base: Reg, index: Reg) {
        self.word(0x38E0_4800 | (bytes as u32) << 30 | n(index) << 16 | n(base) << 5 | n(d));
    }

    fn pair(&mut self, op: u32, size: Size, a: Reg, b: Reg, base: Reg, at: isize) {
        let shift = if size == X { 3 } else { 2 };
        let slot = at >> shift;
        assert!(slot << shift == at && (-64..64).contains(&slot), "no such place: {at}");
        self.word(sf(size) | op | (slot as u32 & 0x7F) << 15 | n(b) << 10 | n(base) << 5 | n(a));
    }

    pub fn ldp(&mut self, size: Size, a: Reg, b: Reg, base: Reg, at: isize) {
        self.pair(0x2940_0000, size, a, b, base, at);
    }

    pub fn stp(&mut self, size: Size, a: Reg, b: Reg, base: Reg, at: isize) {
        self.pair(0x2900_0000, size, a, b, base, at);
    }

    /// Data at a label.
    pub fn ldr_data(&mut self, size: Size, d: Reg, from: Label) {
        self.to(0x1800_0000 | ((size == X) as u32) << 30 | n(d), from);
    }

    /// The address of a label.
    pub fn adr(&mut self, d: Reg, of: Label) {
        // Its number counts bytes; `aim` counts words and leaves the two low bits 0, which stand elsewhere.
        self.to(0x1000_0000 | n(d), of);
    }
}
