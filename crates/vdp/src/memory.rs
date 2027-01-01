//! Its three memories: the large one, the colours, and how far columns are scrolled.

use alloc::boxed::Box;
use alloc::vec;

use super::{CRAM, VRAM, VSRAM, Vdp, Word};

pub(crate) fn empty() -> Box<[u8; 0x1_0000]> {
    // By way of a slice: it would be too large for the stack.
    vec![0; 0x1_0000].into_boxed_slice().try_into().unwrap_or_else(|_| unreachable!("as long as it is"))
}

/// What the chip's three converters give for the eight values of a colour, dark, normal and bright: they all take one of these, which were measured.
const LEVELS: [u32; 15] = [0, 29, 52, 70, 87, 101, 116, 130, 144, 158, 172, 187, 206, 228, 255];

/// The bits of a colour and of a column that there are.
const COLOUR: u16 = 0xEEE;
const SCROLL: u16 = 0x7FF;

impl Vdp {
    pub(crate) fn set_colours(&mut self, i: usize) {
        let c = self.cram[i];
        let parts = [c >> 1 & 7, c >> 5 & 7, c >> 9 & 7];
        for (shade, (by, more)) in [(2, 0), (1, 0), (1, 7)].into_iter().enumerate() {
            let level = |v: u16| LEVELS[(v * by + more) as usize % 15];
            self.colours[i + 64 * shade] = level(parts[0]) << 16 | level(parts[1]) << 8 | level(parts[2]);
        }
    }

    #[inline]
    pub(crate) fn put_byte(&mut self, at: usize, v: u8) {
        let at = at & 0xFFFF;
        if self.fetched < 21 && self.vram[at] != v {
            self.fetch(self.here());
        }
        self.vram[at] = v;
        self.cache(at, v);
    }

    pub(crate) fn put(&mut self, word: Word) {
        let Word { to, at, data } = word;
        match to {
            VRAM if self.regs[1] & 0x80 != 0 => {
                // As if there were 128 KB: of each word only the lower half has a chip here, and the lines of the address lie otherwise.
                let at = (at >> 1 & 1 ^ 1) | (at & 0x400) >> 9 | at & 0x3FC | (at & 0x1_F800) >> 1;
                self.put_byte(at as usize, data as u8);
            }
            VRAM => {
                // An odd address turns the word round.
                let [high, low] = if at & 1 == 0 { data } else { data.swap_bytes() }.to_be_bytes();
                let at = at as usize & 0xFFFE;
                self.put_byte(at, high);
                self.put_byte(at | 1, low);
            }
            CRAM => self.put_colour(at as usize >> 1 & 63, data),
            VSRAM => {
                if let Some(old) = self.vsram.get(at as usize >> 1 & 63).copied()
                    && old != data & SCROLL
                {
                    self.fetch(self.here());
                    self.vsram[at as usize >> 1 & 63] = data & SCROLL;
                }
            }
            _ => {}
        }
    }

    fn put_colour(&mut self, i: usize, data: u16) {
        let data = data & COLOUR;
        let dot = self.kind().dot(self.here());
        if (-(super::LEFT as i32)..(super::WIDTH - super::LEFT) as i32).contains(&dot) && self.seen().is_some() {
            self.fetch(self.here());
            self.show(dot);
            self.cram[i] = data;
            self.set_colours(i);
            // Who writes a colour drives the lines that it is read from: for a moment it is seen, whatever should be there.
            if self.dots {
                self.show_dot(dot, self.colours[i]);
            }
        } else if self.cram[i] != data {
            self.cram[i] = data;
            self.set_colours(i);
        }
    }

    /// The word that somebody wants to read. Bits that aren't there are those of a word in the queue.
    pub(crate) fn get(&self) -> u16 {
        let other = self.queue[self.first as usize & 3].data;
        let at = self.at as usize;
        match self.code & 15 {
            0 => u16::from_be_bytes([self.vram[at & 0xFFFE], self.vram[at & 0xFFFE | 1]]),
            8 => self.cram[at >> 1 & 63] | other & !COLOUR,
            4 => self.vsram.get(at >> 1 & 63).copied().unwrap_or(self.vsram[0]) | other & !SCROLL,
            // One byte, which no manual knows.
            12 => other & 0xFF00 | self.vram[at & 0xFFFF ^ 1] as u16,
            _ => other,
        }
    }

    #[inline]
    pub(crate) fn word(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.vram[at & 0xFFFE], self.vram[at & 0xFFFE | 1]])
    }

    /// Eight dots, the leftmost in the highest bits.
    #[inline]
    pub(crate) fn dots(&self, at: usize) -> u32 {
        let at = at & 0xFFFC;
        u32::from_be_bytes([self.vram[at], self.vram[at | 1], self.vram[at | 2], self.vram[at | 3]])
    }

    pub fn vram(&self) -> &[u8; 0x1_0000] {
        &self.vram
    }

    pub fn poke(&mut self, at: usize, v: u8) {
        self.put_byte(at, v);
    }

    pub fn cram(&self) -> &[u16; 64] {
        &self.cram
    }

    pub fn set_cram(&mut self, i: usize, v: u16) {
        self.cram[i & 63] = v & COLOUR;
        self.set_colours(i & 63);
    }
}
