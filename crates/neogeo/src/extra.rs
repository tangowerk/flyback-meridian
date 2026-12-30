//! What a few cartridges have besides their ROMs.

use alloc::vec;
use alloc::vec::Vec;

use crate::cart::Cart;
use luneo_beam_ym2610::kept;
use luneo_beam_ym2610::state::{Keep, Keeper};

/// The game's number in the head of its program says which.
#[derive(Clone)]
pub enum Extra {
    None,
    /// Memory where others have more program.
    Memory(Vec<u16>),
    Chip(Chip),
    /// Flash memory with the program: whether it tells its maker and its kind now.
    Maker(bool),
}

impl Extra {
    pub fn of(cart: &Cart) -> Self {
        match cart.program.get(0x84) {
            _ if cart.is_asked => Extra::Maker(false),
            Some(0x3E7) if cart.program.len() <= 1 << 19 => Extra::Memory(vec![0; 0x1000]),
            Some(0x250) => Extra::Chip(Chip::new()),
            _ => Extra::None,
        }
    }

    pub fn read(&self, at: u32) -> Option<u16> {
        match self {
            Extra::Memory(memory) if at >> 16 == 0x20 => Some(memory[at as usize >> 1 & 0xFFF]),
            // More buttons, none of them pressed.
            Extra::Memory(_) if at >> 19 == 0x28 >> 3 => Some(0xFFFF),
            Extra::Chip(chip) if at & 0xF_FFFE == 0xF_FFE8 => Some(chip.answer as u16),
            Extra::Maker(true) if at < 0x104 => [Some(0xC2), Some(0xFD)][at as usize >> 1 & 1].filter(|_| at >= 0x100),
            _ => None,
        }
    }

    pub fn write(&mut self, at: u32, v: u16, lanes: u16, program: &[u16]) {
        match self {
            Extra::Memory(memory) if at >> 16 == 0x20 => {
                let word = &mut memory[at as usize >> 1 & 0xFFF];
                *word = *word & !lanes | v & lanes;
            }
            Extra::Chip(chip) if at & 0xF_FFF0 == 0xF_FFE0 => chip.write(at as usize >> 1 & 7, v & 1 != 0, program),
            // Two words before it say that an order comes. There is no other kind of write here.
            Extra::Maker(tells) if at & 0xF_FFFE == 0x0_AAAA => *tells = v as u8 == 0x90,
            _ => {}
        }
    }
}

impl Keep for Extra {
    /// Nothing for most, so their states are as they were before there was this.
    fn keep(&mut self, k: &mut Keeper) {
        match self {
            Extra::None => {}
            Extra::Memory(memory) => memory.keep(k),
            Extra::Chip(chip) => chip.keep(k),
            Extra::Maker(tells) => tells.keep(k),
        }
    }
}

/// Takes 2048 bits one after another, and after a pulse it gives others, which the program compares with a table of its own. In that table the
/// right ones come behind those that it gave: so nothing has to be known about how the chip makes them.
#[derive(Clone)]
pub struct Chip {
    /// The last bits it was given, the newest one last.
    taken: Vec<u8>,
    /// Its four lines: a bit, the clock for what it takes, the one for what it gives, the pulse.
    lines: [bool; 4],
    /// The next bit to give, counted from the start of the program. 0: it knows no answer.
    next: u32,
    answer: bool,
}

kept!(Chip { taken lines next answer });

impl Chip {
    fn new() -> Self {
        Self { taken: vec![0; 256], lines: [false; 4], next: 0, answer: false }
    }

    fn write(&mut self, line: usize, is: bool, program: &[u16]) {
        let Some(old) = self.lines.get_mut(line) else { return };
        let rises = is && !*old;
        *old = is;
        match line {
            1 if rises => {
                let mut last = self.lines[0] as u8;
                self.taken.iter_mut().rev().for_each(|b| (*b, last) = (*b << 1 | last, *b >> 7));
            }
            2 if rises && self.next != 0 => {
                let at = self.next as usize;
                self.answer = program.get(at >> 4).is_some_and(|w| w >> (!at & 15) & 1 != 0);
                self.next += 1;
            }
            3 if rises => {
                let taken: Vec<u16> = self.taken.as_chunks::<2>().0.iter().map(|b| u16::from_be_bytes(*b)).collect();
                let found = program.windows(taken.len()).position(|w| w[0] == taken[0] && *w == *taken);
                self.next = found.map_or(0, |i| (i + taken.len()) as u32 * 16);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chip_answers_from_the_program() {
        let mut cart = Cart { program: (0..0x1000u32).map(|i| ((i * 40503) >> 3) as u16 ^ (i * i) as u16).collect(), ..Cart::default() };
        cart.program[0x84] = 0x250;
        let mut extra = Extra::of(&cart);
        let bit = |i: usize| cart.program[i / 16] >> (15 - i % 16) & 1;
        let set = |extra: &mut Extra, line: u32, v: u16| extra.write(0x2F_FFE0 + 2 * line, v, 0xFFFF, &cart.program);
        for start in [0x300 * 16, 0x700 * 16] {
            for i in start..start + 2048 + 1024 {
                set(&mut extra, 0, if i < start + 2048 { bit(i) } else { 0 });
                for line in [1, 2] {
                    set(&mut extra, line, 0xFFFF);
                    set(&mut extra, line, 0);
                }
                if i >= start + 2048 {
                    assert_eq!(extra.read(0x2F_FFE8), Some(bit(i)));
                }
                if i == start + 2047 {
                    set(&mut extra, 3, 0xFFFF);
                    set(&mut extra, 3, 0);
                }
            }
        }
        let mut k = Keeper::Out(Vec::new());
        extra.keep(&mut k);
        assert!(matches!(k, Keeper::Out(out) if out.len() == 256 + 4 + 4 + 1));
    }

    #[test]
    fn memory_only_where_it_belongs() {
        let mut cart = Cart { program: vec![0; 0x1000], ..Cart::default() };
        assert!(matches!(Extra::of(&cart), Extra::None));
        cart.program[0x84] = 0x3E7;
        let mut extra = Extra::of(&cart);
        extra.write(0x20_0010, 0x1234, 0xFF00, &[]);
        assert_eq!([0x20_0010, 0x20_2010, 0x28_0000, 0x2C_0000, 0x30_0000].map(|at| extra.read(at)), [Some(0x1200), Some(0x1200), Some(0xFFFF), Some(0xFFFF), None]);
    }

    #[test]
    fn flash_tells_its_maker_when_asked() {
        let cart = Cart { is_asked: true, ..Cart::default() };
        let mut extra = Extra::of(&cart);
        let mut order = |v| {
            [(0x20_AAAA, 0xAA), (0x20_5554, 0x55), (0x20_AAAA, v)].iter().for_each(|(at, v)| extra.write(*at, *v, 0xFFFF, &[]));
            [0x20, 0x100, 0x102, 0x104].map(|at| extra.read(at))
        };
        assert_eq!(order(0x90), [None, Some(0xC2), Some(0xFD), None]);
        assert_eq!(order(0xF0), [None; 4]);
    }
}
