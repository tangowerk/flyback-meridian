//! The chip for the picture and its table of colours. The memory for the picture is plain, the processor writes into it as it likes.

use luneo_beam_keep::kept;
use alloc::vec::Vec;

/// Ticks between two pictures of the 13 inch colour monitor: 66.67 Hz.
const PICTURE: u64 = 11_750;
/// The three lines that say which monitor it is: 640 x 480, 13 inch.
const MONITOR: u32 = 6;

#[derive(Clone, Debug)]
pub struct Video {
    regs: [u32; 256],
    colours: [[u8; 3]; 256],
    /// Of the table: where it is written next, and which of the three.
    index: u8,
    part: u8,
    depth: u8,
    pub flags: u8,
    pub next: u64,
}

impl Default for Video {
    fn default() -> Self {
        Self { regs: [0; 256], colours: [[0; 3]; 256], index: 0, part: 0, depth: 0, flags: 0, next: PICTURE }
    }
}

impl Video {
    pub fn read(&mut self, at: u32) -> u32 {
        match at {
            0x1C => {
                // The machine pulls some of the lines down, and sees which others go with them. This monitor only has fixed ones.
                // It reads as the opposite.
                !MONITOR & 7
            }
            0x108 => self.flags as u32,
            0x200 => self.index as u32,
            0x210 => {
                let v = self.colours[self.index as usize][self.part as usize];
                self.step();
                v as u32
            }
            _ => self.regs[(at as usize / 4) & 255],
        }
    }

    fn step(&mut self) {
        self.part += 1;
        if self.part == 3 {
            (self.part, self.index) = (0, self.index.wrapping_add(1));
        }
    }

    pub fn write(&mut self, at: u32, v: u32) {
        self.regs[(at as usize / 4) & 255] = v;
        match at {
            0x10C => self.flags &= !4,
            0x110 => self.flags &= !2,
            0x114 => self.flags &= !1,
            0x200 => (self.index, self.part) = (v as u8, 0),
            0x210 => {
                self.colours[self.index as usize][self.part as usize] = v as u8;
                self.step();
            }
            0x220 => self.depth = v as u8,
            _ => {}
        }
    }

    pub fn look(&mut self, now: u64) {
        if now >= self.next {
            self.next += ((now - self.next) / PICTURE + 1) * PICTURE;
            // The end of the picture, and the two lines that programs may choose: all at the same time here.
            self.flags |= 7;
        }
    }

    pub fn interrupts(&self) -> bool {
        self.flags as u32 & self.regs[0x104 / 4] & 7 != 0
    }

    pub fn picture(&self, vram: &[u8]) -> (usize, usize, Vec<u32>) {
        let (w, h) = (640, 480);
        let base = ((self.regs[0] & 0xFFF) << 9 | (self.regs[1] & 0xF) << 5) as usize;
        let stride = (self.regs[2] as usize & 0xFFF) * 4;
        let bits = match self.depth & 0x1C {
            0 => 1,
            8 => 2,
            0x10 => 4,
            0x18 => 8,
            0x14 => 16,
            _ => 32,
        };
        let byte = |at: usize| vram.get(at).copied().unwrap_or(0) as u32;
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            let row = base + y * stride;
            for x in 0..w {
                out.push(match bits {
                    16 => {
                        let v = byte(row + 2 * x) << 8 | byte(row + 2 * x + 1);
                        let c = |n: u32| (v >> n & 31) * 255 / 31;
                        c(10) << 16 | c(5) << 8 | c(0)
                    }
                    32 => byte(row + 4 * x + 1) << 16 | byte(row + 4 * x + 2) << 8 | byte(row + 4 * x + 3),
                    _ => {
                        let v = byte(row + x * bits / 8) >> (8 - bits - x * bits % 8) & ((1 << bits) - 1);
                        let [r, g, b] = self.colours[v as usize].map(u32::from);
                        r << 16 | g << 8 | b
                    }
                });
            }
        }
        (w, h, out)
    }
}

kept!(Video { regs colours index part depth flags next });

impl Video {
    pub fn is_possible(&self) -> bool {
        self.part < 3
    }
}
