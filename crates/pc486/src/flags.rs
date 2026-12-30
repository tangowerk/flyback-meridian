//! Flags are worked out when somebody asks. An instruction only leaves its result, which most of the time nobody looks at.

pub const CF: u32 = 1;
pub const PF: u32 = 4;
pub const AF: u32 = 0x10;
pub const ZF: u32 = 0x40;
pub const SF: u32 = 0x80;
pub const TF: u32 = 0x100;
pub const IF: u32 = 0x200;
pub const DF: u32 = 0x400;
pub const OF: u32 = 0x800;
pub const IOPL: u32 = 0x3000;
pub const NT: u32 = 0x4000;
pub const RF: u32 = 0x1_0000;
pub const VM: u32 = 0x2_0000;
pub const AC: u32 = 0x4_0000;
const ALWAYS: u32 = 2;
/// All that isn't worked out.
const KEPT: u32 = TF | IF | DF | IOPL | NT | RF | VM | AC;
pub const ALL: u32 = CF | PF | AF | ZF | SF | OF | KEPT;

#[derive(Clone, Default, PartialEq)]
#[repr(C)]
pub struct Flags {
    /// With the sign of its size in bit 31: zero, sign, parity.
    pub result: u32,
    /// Sign (bit 31) and parity (bit 0) the other way round: set by hand they may be what no result has.
    pub twist: u32,
    /// 0 or 1.
    pub carry: u32,
    /// Bit 31.
    pub overflow: u32,
    /// Bit 4.
    pub adjust: u32,
    pub kept: u32,
}

impl Flags {
    pub fn zero(&self) -> bool {
        self.result == 0
    }

    pub fn sign(&self) -> bool {
        (self.result ^ self.twist) >> 31 != 0
    }

    pub fn parity(&self) -> bool {
        ((self.result as u8).count_ones() + self.twist) & 1 == 0
    }

    pub fn over(&self) -> bool {
        self.overflow >> 31 != 0
    }

    /// Of Jcc and SETcc.
    #[inline(always)]
    pub fn condition(&self, c: u8) -> bool {
        let yes = match c >> 1 {
            0 => self.over(),
            1 => self.carry != 0,
            2 => self.zero(),
            3 => self.carry != 0 || self.zero(),
            4 => self.sign(),
            5 => self.parity(),
            6 => self.sign() != self.over(),
            _ => self.zero() || self.sign() != self.over(),
        };
        yes != (c & 1 != 0)
    }

    pub fn get(&self) -> u32 {
        let bit = |yes: bool, flag: u32| if yes { flag } else { 0 };
        self.kept | ALWAYS | self.carry | bit(self.parity(), PF) | self.adjust & AF | bit(self.zero(), ZF) | bit(self.sign(), SF) | bit(self.over(), OF)
    }

    pub fn set(&mut self, value: u32) {
        self.kept = value & KEPT;
        self.set_arithmetic(value);
    }

    /// The six that calculations leave.
    pub fn set_arithmetic(&mut self, value: u32) {
        self.carry = value & CF;
        self.adjust = value & AF;
        self.overflow = value << 20 & 1 << 31;
        self.result = (value & ZF == 0) as u32;
        self.twist = 0;
        self.twist = ((self.sign() != (value & SF != 0)) as u32 * (1 << 31)) | (self.parity() != (value & PF != 0)) as u32;
    }

    pub fn has(&self, flag: u32) -> bool {
        self.kept & flag != 0
    }

    pub fn put(&mut self, flag: u32, on: bool) {
        self.kept = if on { self.kept | flag } else { self.kept & !flag };
    }

    pub fn interrupts(&self) -> bool {
        self.has(IF)
    }

    pub fn trap(&self) -> bool {
        self.has(TF)
    }

    pub fn vm(&self) -> bool {
        self.has(VM)
    }

    pub fn iopl(&self) -> u8 {
        (self.kept >> 12 & 3) as u8
    }

    /// Of a result alone; carry, overflow and adjust are gone.
    #[inline(always)]
    pub fn logic(&mut self, result: u32) {
        (self.result, self.twist, self.carry, self.overflow, self.adjust) = (result, 0, 0, 0, 0);
    }

    #[inline(always)]
    pub fn all(&mut self, result: u32, carry: u32, overflow: u32, adjust: u32) {
        (self.result, self.twist, self.carry, self.overflow, self.adjust) = (result, 0, carry, overflow, adjust);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_combination_can_be_set() {
        let mut f = Flags::default();
        for i in 0..64u32 {
            let value = [CF, PF, AF, ZF, SF, OF].iter().enumerate().map(|(n, flag)| (i >> n & 1) * flag).sum::<u32>() | IF;
            f.set(value);
            assert_eq!(f.get(), value | 2);
        }
    }
}
