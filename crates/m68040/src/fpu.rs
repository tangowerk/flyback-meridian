//! What the FPU holds between two instructions: its registers, an exception that waits for the next one, and what FSAVE makes of it.
//!
//! Much of what a 68881 can do a 68040 leaves to software: sines and the like, decimal numbers, denormals, and results that are too large
//! or too small. It says with an exception that there is something to be done, and in the frame of FSAVE with what.

use crate::float::{self, Exact, Float, Mode, Precision};

#[derive(Clone)]
pub struct Fpu {
    pub r: [Float; 8],
    pub fpcr: u32,
    pub fpsr: u32,
    pub fpiar: u32,
    /// Everything that a real 68040 leaves to software, except for functions and decimal numbers, is calculated here instead. Off after the
    /// start: then the software is asked for, as on the real one.
    pub whole: bool,
    /// Nothing was calculated since the start.
    pub(crate) empty: bool,
    /// The vector of the exception that the next instruction will meet, or 0.
    pub(crate) waits: u8,
    pub(crate) frame: Option<Frame>,
}

/// The state that FSAVE writes if there is anything to be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    /// The large one, else that of an instruction which the hardware doesn't have.
    pub busy: bool,
    /// The second word of the instruction, as the first stage and the last one have it.
    pub command: [u16; 2],
    /// Of the source and of the destination.
    pub tags: [u8; 2],
    /// The first stage has found something, or the last one; the instruction wrote to memory.
    pub e1: bool,
    pub e3: bool,
    pub out: bool,
    pub source: Float,
    pub destination: Float,
    /// The result before or after it was rounded.
    pub result: Exact,
    pub pc: u32,
}

/// Kinds of numbers in a frame.
pub(crate) const PLAIN: u8 = 0;
pub(crate) const DENORMAL: u8 = 4;
pub(crate) const SHORT_DENORMAL: u8 = 5;

pub(crate) fn tag(f: Float) -> u8 {
    if f.is_nan() {
        3
    } else if f.is_infinite() {
        2
    } else if f.is_unusual() {
        DENORMAL
    } else if f.is_zero() {
        1
    } else {
        PLAIN
    }
}

const VERSION: u32 = 0x41;
const SMALL: u32 = 0x30;
const LARGE: u32 = 0x60;

impl Frame {
    pub const NONE: Self = Self {
        busy: false,
        command: [0; 2],
        tags: [0; 2],
        e1: false,
        e3: false,
        out: false,
        source: Float::ZERO,
        destination: Float::ZERO,
        result: Exact { sign: false, exp: 0, man: 0 },
        pc: 0,
    };

    /// FSQRT is another number in there.
    fn first(ext: u16) -> u16 {
        if ext & 0x7F == 4 { ext | 1 } else { ext }
    }

    /// The last stage has its bits in another order.
    fn last(ext: u16) -> u16 {
        let c = Self::first(ext);
        c & 0x3C3 | (c & 0x38) >> 1 | (c & 4) << 3
    }

    pub fn new(ext: u16, pc: u32) -> Self {
        Self { command: [Self::first(ext), Self::last(ext)], pc, ..Self::NONE }
    }

    /// As long words, and how many of them.
    pub fn words(&self) -> ([u32; 25], usize) {
        let mut all = [0; 25];
        // The large one has more at its beginning.
        let from = if self.busy { 12 } else { 0 };
        let man = self.result.man;
        let exp = self.result.exp as u32;
        if self.busy {
            all[2] = self.pc << 24;
            all[6] = (self.result.sign as u32) << 31 | (exp & 0x7FFF) << 16;
            all[7] = (man >> 96) as u32;
            all[8] = (man >> 64) as u32;
            all[10] = self.pc;
        }
        all[from + 1] = (self.command[1] as u32) << 16;
        // Two bits more, and whether there is anything after them.
        all[from + 3] = (self.tags[0] as u32) << 29 | ((man >> 62 & 3) as u32) << 24 | ((man << 66 != 0) as u32) << 23;
        all[from + 4] = (self.command[0] as u32) << 16;
        all[from + 5] = (self.tags[1] as u32) << 29 | (exp >> 15 & 1) << 20;
        all[from + 6] = (self.e1 as u32) << 26 | (self.e3 as u32) << 25 | (self.out as u32) << 20;
        all[from + 7..][..3].copy_from_slice(&self.destination.to_words());
        all[from + 10..][..3].copy_from_slice(&self.source.to_words());
        all[0] = VERSION << 24 | if self.busy { LARGE } else { SMALL } << 16;
        (all, if self.busy { 25 } else { 13 })
    }

    /// Back from there.
    pub fn from_words(all: &[u32; 25], busy: bool) -> Self {
        let from = if busy { 12 } else { 0 };
        let three = |at: usize| Float::from_words([all[at], all[at + 1], all[at + 2]]);
        let (tags, flags) = (all[from + 3], all[from + 6]);
        let man = (all[7] as u128) << 96 | (all[8] as u128) << 64 | (tags as u128 >> 24 & 3) << 62 | (tags >> 23 & 1) as u128;
        let exp = all[6] >> 16 & 0x7FFF | (all[from + 5] >> 20 & 1) << 15;
        Self {
            busy,
            command: [(all[from + 4] >> 16) as u16, (all[from + 1] >> 16) as u16],
            tags: [(tags >> 29) as u8, (all[from + 5] >> 29) as u8],
            e1: flags >> 26 & 1 != 0,
            e3: flags >> 25 & 1 != 0,
            out: flags >> 20 & 1 != 0,
            source: three(from + 10),
            destination: three(from + 7),
            result: if busy { Exact { sign: all[6] >> 31 != 0, exp: exp as i16 as i32, man } } else { Self::NONE.result },
            pc: if busy { all[10] } else { 0 },
        }
    }

    /// Something that the hardware can't take: a decimal number, or a denormal.
    fn is_odd(&self) -> bool {
        let (class, format) = (self.command[0] >> 13, self.command[0] >> 10 & 7);
        class == 2 && format == 3 || class == 3 && format & 3 == 3 || self.tags.iter().any(|t| *t >= DENORMAL)
    }
}

impl Default for Fpu {
    fn default() -> Self {
        Self { r: [Float::NOTHING; 8], fpcr: 0, fpsr: 0, fpiar: 0, whole: false, empty: true, waits: 0, frame: None }
    }
}

/// By priority: which vector belongs to a bit of FPSR.
const VECTORS: [(u32, u8); 7] =
    [(float::BSUN, 48), (float::SNAN, 54), (float::OPERR, 52), (float::OVFL, 53), (float::UNFL, 51), (float::DZ, 50), (float::INEX1 | float::INEX2, 49)];
/// A kind of number that the hardware can't take.
pub(crate) const ODD: u8 = 55;

/// The vector of the first of these bits that is set, or 0.
pub(crate) fn vector(bits: u32) -> u8 {
    VECTORS.iter().find(|(b, _)| bits & b != 0).map_or(0, |(_, v)| *v)
}

impl Fpu {
    pub(crate) fn reset(&mut self) {
        *self = Self { whole: self.whole, ..Self::default() };
    }

    /// The vector of the exception that the next instruction of the FPU will meet.
    pub fn waiting(&self) -> Option<u8> {
        (self.waits != 0).then_some(self.waits)
    }

    pub(crate) fn mode(&self) -> Mode {
        [Mode::Near, Mode::Zero, Mode::Down, Mode::Up][(self.fpcr >> 4 & 3) as usize]
    }

    pub(crate) fn precision(&self) -> Precision {
        match self.fpcr >> 6 & 3 {
            1 => Precision::Single,
            2 => Precision::Double,
            _ => Precision::Extended,
        }
    }

    /// Rounds to the next, and nothing that is wrong becomes an exception: nearly always.
    #[inline(always)]
    pub(crate) fn is_usual(&self) -> bool {
        self.fpcr & 0xFF30 == 0
    }

    /// As `report`, if only digits can have been lost, and the condition codes.
    #[inline(always)]
    pub(crate) fn note(&mut self, codes: u32, lost: bool) {
        self.fpsr = self.fpsr & 0x00FF_00FF | codes | if lost { float::INEX2 | 8 } else { 0 };
    }

    /// The exceptions of an instruction, instead of those of the one before, and those that add up.
    pub(crate) fn report(&mut self, bits: u32) {
        let when = |these: u32, bit: u32| if bits & these != 0 { bit } else { 0 };
        let all = when(float::BSUN | float::SNAN | float::OPERR, 0x80)
            | when(float::OVFL, 0x40)
            | when(if bits & float::INEX2 != 0 { float::UNFL } else { 0 }, 0x20)
            | when(float::DZ, 0x10)
            | when(float::INEX1 | float::INEX2 | float::OVFL, 8);
        self.fpsr = self.fpsr & !0xFF00 | bits | all;
    }

    /// What FSAVE writes, and how many long words.
    pub(crate) fn state(&self) -> ([u32; 25], usize) {
        if let Some(f) = &self.frame {
            return f.words();
        }
        let mut all = [0; 25];
        all[0] = if self.empty { 0 } else { VERSION << 24 };
        (all, 1)
    }

    /// How many long words such a frame has, by its first one; nothing if it isn't one of this processor.
    pub(crate) fn size(first: u32) -> Option<usize> {
        match (first >> 24, first >> 16 & 0xFF) {
            (0, _) | (VERSION, 0) => Some(1),
            (VERSION, SMALL) => Some(13),
            (VERSION, LARGE) => Some(25),
            _ => None,
        }
    }

    /// FRESTORE.
    pub(crate) fn restore(&mut self, all: &[u32; 25]) {
        if all[0] >> 24 == 0 {
            return self.reset();
        }
        (self.empty, self.waits, self.frame) = (false, 0, None);
        let busy = match all[0] >> 16 & 0xFF {
            SMALL => false,
            LARGE => true,
            _ => return,
        };
        let frame = Frame::from_words(all, busy);
        if frame.e1 || frame.e3 {
            // Which exception it was isn't in there: the registers have to tell.
            let bits = self.fpsr & 0xFF00;
            self.waits = match vector(bits & self.fpcr) {
                0 if frame.is_odd() => ODD,
                0 => vector(bits & (float::OVFL | float::UNFL)),
                v => v,
            };
        }
        self.frame = Some(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_come_back_as_they_were() {
        let result = Exact { sign: true, exp: -5, man: 0x8000_0000_0000_0001_C000_0000_0000_0001 };
        let (source, destination) = (Float::from_int(-3), Float::NOTHING);
        let mut frame = Frame { tags: [5, 1], e1: true, e3: true, out: true, source, destination, result, busy: true, ..Frame::new(0x4CA2, 0x1234_5678) };
        let (words, long) = frame.words();
        assert_eq!((long, words[0], words[13] >> 16, words[16] >> 16), (25, 0x4160_0000, 0x092, 0x4CA2));
        assert_eq!(Frame::from_words(&words, true), frame);
        (frame.busy, frame.pc, frame.result) = (false, 0, Frame::NONE.result);
        let (words, long) = frame.words();
        assert_eq!((long, words[0]), (13, 0x4130_0000));
        assert_eq!(Frame::from_words(&words, false), frame);
        // As the manual says of FSQRT.
        assert_eq!(Frame::new(4, 0).command, [5, 0x21]);
    }
}
