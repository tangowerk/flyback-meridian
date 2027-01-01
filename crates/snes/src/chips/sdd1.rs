//! S-DD1: unpacks pictures while they are moved, and shows large ROMs a megabyte at a time. Written from fullsnes.

use alloc::boxed::Box;

use super::Partner;
use crate::cart::{Cart, Kind, Page};
use crate::state::kept;

/// By the state of a place: how long the runs are, and which state comes after a whole run and after one that was cut.
const SIZE: [u8; 33] = [0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 0, 1, 2, 3, 4, 5, 6, 7];
const WHOLE: [u8; 33] = [25, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 24, 26, 27, 28, 29, 30, 31, 32, 24];
const CUT: [u8; 33] = [25, 1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 1, 2, 4, 8, 12, 16, 18, 22];

#[derive(Clone)]
struct Unpacks {
    /// In the ROM.
    from: u32,
    input: u32,
    valid: i8,
    planes: u8,
    /// Which of the bits above a dot belong to its place, and which beside it.
    above: u16,
    beside: u16,
    runs: [u8; 8],
    before: [u16; 8],
    states: [u8; 32],
    likely: [u8; 32],
    plane: u8,
    line: u8,
    raw: u8,
}
kept!(Unpacks { from input valid planes above beside runs before states likely plane line raw });

impl Unpacks {
    fn nothing() -> Unpacks {
        Unpacks { from: 0, input: 0, valid: 0, planes: 0, above: 0, beside: 0, runs: [0; 8], before: [0; 8], states: [0; 32], likely: [0; 32], plane: 0, line: 0, raw: 0 }
    }

    fn new(from: u32, next: &impl Fn(u32) -> u8) -> Unpacks {
        let first = next(from);
        let (above, beside) = [(0x1C0, 1), (0x180, 1), (0xC0, 1), (0x180, 3)][first as usize >> 4 & 3];
        Unpacks {
            from: from.wrapping_add(2), input: ((first as u32) << 11 | (next(from.wrapping_add(1)) as u32) << 3) & 0xFFFF, valid: 5, planes: [2, 8, 4, 0][first as usize >> 6], above, beside,
            ..Unpacks::nothing()
        }
    }

    fn byte(&mut self, next: &impl Fn(u32) -> u8) -> u32 {
        let byte = next(self.from);
        self.from = self.from.wrapping_add(1);
        byte as u32
    }

    /// How many bits are as expected from here on; with 80 added the one behind them is, too.
    fn run(&mut self, size: u8, next: &impl Fn(u32) -> u8) -> u8 {
        if self.valid == 0 {
            self.input |= self.byte(next);
            self.valid = 8;
        }
        self.input = self.input << 1 & 0xFFFF;
        self.valid -= 1;
        if self.input & 0x8000 == 0 {
            return 0x80u8.wrapping_add(1 << size);
        }
        let code = (self.input >> 8) as u8 & 0x7F | 0x7F >> size;
        self.input = self.input << size & 0xFFFF;
        self.valid -= size as i8;
        if self.valid < 0 {
            self.input |= self.byte(next) << -self.valid;
            self.valid += 8;
        }
        // The code is the number turned round, bit by bit, and 0 is the longest.
        ((!code & 0x7F).reverse_bits() >> 1) + 1
    }

    fn bit(&mut self, plane: usize, next: &impl Fn(u32) -> u8) -> u8 {
        let before = self.before[plane];
        let place = (((plane as u16 & 1) << 4 | (before & self.above) >> 5 | before & self.beside) & 31) as usize;
        let state = self.states[place] as usize % 33;
        let size = SIZE[state];
        if self.runs[size as usize] & 0x7F == 0 {
            self.runs[size as usize] = self.run(size, next);
        }
        let mut bit = self.likely[place] & 1;
        let run = &mut self.runs[size as usize];
        *run = run.wrapping_sub(1);
        match *run {
            0 => {
                self.states[place] = CUT[state];
                bit ^= 1;
                if state < 2 {
                    self.likely[place] = bit;
                }
            }
            0x80 => self.states[place] = WHOLE[state],
            _ => {}
        }
        self.before[plane] = before << 1 | bit as u16;
        bit
    }

    fn next(&mut self, next: impl Fn(u32) -> u8) -> u8 {
        if self.planes == 0 {
            for plane in 0..8 {
                self.raw = self.raw >> 1 | self.bit(plane, &next) << 7;
            }
            return self.raw;
        }
        let plane = self.plane as usize & 7;
        if plane & 1 == 0 {
            for _ in 0..8 {
                self.bit(plane, &next);
                self.bit(plane + 1, &next);
            }
            self.plane += 1;
        } else {
            self.plane -= 1;
            self.line = (self.line + 1) & 7;
            if self.line == 0 {
                self.plane = (self.plane + 2) & (self.planes - 1);
            }
        }
        self.before[plane] as u8
    }
}

#[derive(Clone)]
pub struct Sdd1 {
    /// Which channels it unpacks for: always, and the next time.
    allowed: u8,
    once: u8,
    other: [u8; 2],
    banks: [u8; 4],
    unpacks: Unpacks,
    remap: bool,
}
kept!(Sdd1 { allowed once other banks unpacks; remap });

impl Sdd1 {
    pub fn new() -> Sdd1 {
        Sdd1 { allowed: 0, once: 0, other: [0; 2], banks: [0, 1, 2, 3], unpacks: Unpacks::nothing(), remap: false }
    }

    fn place(&self, at: u32) -> usize {
        (self.banks[at as usize >> 20 & 3] as usize & 15) << 20 | at as usize & 0xF_FFFF
    }
}

impl Partner for Sdd1 {
    fn copy(&self) -> Box<dyn Partner> {
        Box::new(self.clone())
    }

    fn reset(&mut self, _: &Cart) {
        *self = Sdd1 { remap: true, ..Sdd1::new() };
    }

    fn is_sound(&self) -> bool {
        matches!(self.unpacks.planes, 0 | 2 | 4 | 8) && (0..=8).contains(&self.unpacks.valid) && self.unpacks.plane < 8
    }

    fn wants_map(&mut self) -> bool {
        core::mem::take(&mut self.remap)
    }

    fn page(&self, cart: &Cart, number: usize) -> Page {
        if number >> 3 & 0xFF < 0xC0 { cart.page(number) } else { Page { at: cart.mirrored(self.place((number as u32) << 13)) as u32, kind: Kind::Rom, clocks: 8 } }
    }

    fn read(&mut self, at: u16, _: &Cart) -> Option<u8> {
        Some(match at {
            0x4800 => self.allowed,
            0x4801 => self.once,
            0x4802 | 0x4803 => self.other[at as usize & 1],
            0x4804..=0x4807 => self.banks[at as usize & 3],
            _ => return None,
        })
    }

    fn write(&mut self, at: u16, value: u8, _: &mut Cart) {
        match at {
            0x4800 => self.allowed = value,
            0x4801 => self.once = value,
            0x4802 | 0x4803 => self.other[at as usize & 1] = value,
            0x4804..=0x4807 => {
                self.banks[at as usize & 3] = value;
                self.remap = true;
            }
            _ => {}
        }
    }

    fn moves(&mut self, channel: usize, at: u32, cart: &Cart) -> bool {
        let is = self.allowed & self.once & 1 << channel != 0 && at >= 0xC0_0000;
        if is {
            self.once &= !(1 << channel);
            self.unpacks = Unpacks::new(self.place(at) as u32, &|at| rom(cart, at));
        }
        is
    }

    fn moved(&mut self, cart: &Cart) -> u8 {
        self.unpacks.next(|at| rom(cart, at))
    }
}

fn rom(cart: &Cart, at: u32) -> u8 {
    cart.rom.get(cart.mirrored(at as usize & 0xFF_FFFF)).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn codes_are_numbers_turned_round() {
        // Some of the table in the document: 7F is the shortest, and a code of fewer bits has ones behind it.
        for (code, run) in [(0u8, 128), (1, 64), (2, 96), (0x40, 127), (0x7E, 65), (0x7F, 1), (0x3F, 2), (0x5F, 3), (0x1F, 4)] {
            let data = [0xC0, 0, 0, 0];
            let mut unpacks = Unpacks { valid: 8, input: 0x4000 | (code as u32) << 7, ..Unpacks::new(0, &|at| data[at as usize & 3]) };
            assert_eq!(unpacks.run(7, &|_| 0), run, "{code:x}");
        }
    }

    #[test]
    fn unpacks_nothing_and_nonsense() {
        // Nothing but zeros is zeros: each run is whole.
        for kind in [0u8, 0x40, 0x80, 0xC0] {
            let data = |at| if at == 0 { kind } else { 0 };
            let mut unpacks = Unpacks::new(0, &data);
            assert!((0..4096).all(|_| unpacks.next(data) == 0));
            assert!(unpacks.from < 40);
        }
        let mut seed = 1u32;
        for _ in 0..200 {
            let data: Vec<u8> = (0..64).map(|_| { seed = seed.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F); (seed >> 24) as u8 }).collect();
            let mut unpacks = Unpacks::new(0, &|at| data[at as usize & 63]);
            (0..2000).for_each(|_| _ = unpacks.next(|at| data[at as usize & 63]));
        }
    }
}
