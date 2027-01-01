//! Larger pictures than those of a VGA, as VESA's BIOS offers them: 640 by 480 with 256 colours, a byte for each pixel, one after the other. The BIOS
//! (`bios/vgabios.bin`) tells the card what it wants by two ports of 16 bits, the way that Bochs and QEMU have it, too.
//!
//! Programs see the memory through a window of 64 KB at A0000h or all of it at E0000000h, in both cases as plain memory. Its beginning is that of
//! the four planes: byte n of a row is in plane n % 4, so that the two are the same there.

use flyback_pc486::kept;

use crate::vga;

/// All memory of the card. What is behind the planes only these pictures use.
pub const MEMORY: usize = 1 << 20;
/// Where all of it is for the processor.
const LINEAR: u32 = 0xE000_0000 >> 12;
const PAGES: u32 = (MEMORY >> 12) as u32;
/// Pixels of a line and lines at most: what a TV set shows.
const MOST: [u16; 2] = [640, 480];

const ID: usize = 0;
const WIDE: usize = 1;
const LINES: usize = 2;
const BITS: usize = 3;
const MODE: usize = 4;
const BANK: usize = 5;
/// Of a line in memory, seen or not.
const PITCH: usize = 6;
const HELD: usize = 7;
const LEFT: usize = 8;
const TOP: usize = 9;

/// Bits of `MODE`.
const ON: u16 = 1;
const ASKS: u16 = 2;
const FINE: u16 = 0x20;
const KEEPS: u16 = 0x80;

#[derive(Clone, Default)]
pub struct High {
    at: u16,
    r: [u16; 10],
    /// It was on since the machine is: only then there is anything in the memory behind the planes.
    pub used: bool,
}

kept!(High { at r used });

impl High {
    pub fn on(&self) -> bool {
        self.r[MODE] & ON != 0
    }

    /// Colours have 8 bits instead of 6.
    pub fn fine(&self) -> bool {
        self.r[MODE] & FINE != 0
    }

    pub fn size(&self) -> (usize, usize) {
        (self.r[WIDE] as usize, self.r[LINES] as usize)
    }

    pub fn lines(&self) -> u32 {
        self.r[LINES] as u32
    }

    /// What is written next only moves the window.
    pub fn is_window(&self) -> bool {
        self.at as usize == BANK
    }

    /// Where the picture begins in memory, and how far it is from line to line.
    pub fn start(&self) -> u32 {
        self.r[TOP] as u32 * self.pitch() + self.r[LEFT] as u32
    }

    pub fn pitch(&self) -> u32 {
        self.r[PITCH] as u32
    }

    /// The place in its memory of this page (4 KB) of the processor's addresses.
    pub fn page(&self, page: u32) -> Option<u32> {
        if !self.on() {
            return None;
        }
        let n = match page {
            0xA0..0xB0 => self.r[BANK] as u32 * 16 + page - 0xA0,
            LINEAR.. => page - LINEAR,
            _ => return None,
        };
        (n < PAGES).then_some(n << 12)
    }

    /// Ports 1CEh and 1CFh.
    pub fn input(&self, port: u16) -> u16 {
        if port & 1 == 0 {
            return self.at;
        }
        match self.at as usize {
            at @ WIDE..=LINES if self.r[MODE] & ASKS != 0 => MOST[at - WIDE],
            BITS if self.r[MODE] & ASKS != 0 => 8,
            at if at < self.r.len() => self.r[at],
            10 => (MEMORY >> 16) as u16,
            _ => 0,
        }
    }

    /// How many bytes of the memory are to be empty now, and whether programs may see something else than before.
    pub fn output(&mut self, port: u16, v: u16) -> (usize, bool) {
        if port & 1 == 0 {
            self.at = v;
            return (0, false);
        }
        let at = self.at as usize;
        match at {
            ID if (0xB0C0..=0xB0C5).contains(&v) => self.r[ID] = v,
            WIDE | LINES if v > 0 => self.r[at] = v.min(MOST[at - WIDE]),
            BITS if v == 8 => self.r[BITS] = v,
            MODE => {
                let begins = v & ON != 0 && !self.on();
                self.r[MODE] = v;
                if begins {
                    (self.r[PITCH], self.r[LEFT], self.r[TOP]) = (0, 0, 0);
                    self.used = true;
                }
                self.fit();
                let (wide, high) = self.size();
                return (if begins && v & KEEPS == 0 { wide * high } else { 0 }, true);
            }
            BANK if (v as usize) < MEMORY >> 16 => {
                self.r[BANK] = v;
                return (0, true);
            }
            PITCH | LEFT | TOP => self.r[at] = v,
            _ => {}
        }
        self.fit();
        (0, false)
    }

    /// All numbers as they can be.
    pub fn fit(&mut self) {
        for (at, most) in [(WIDE, MOST[0]), (LINES, MOST[1])] {
            self.r[at] = self.r[at].clamp(8, most);
        }
        self.r[WIDE] &= !7;
        self.r[PITCH] = self.r[PITCH].clamp(self.r[WIDE], 4096);
        self.r[BANK] = self.r[BANK].min((MEMORY >> 16) as u16 - 1);
        self.r[HELD] = (MEMORY / self.r[PITCH] as usize) as u16;
    }
}

const _: () = assert!(vga::SIZE <= MEMORY && MEMORY.is_power_of_two());
