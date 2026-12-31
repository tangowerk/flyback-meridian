//! The chip for the picture and its table of colours. The memory for the picture is plain, the processor writes into it as it likes.

use luneo_beam_keep::kept;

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

/// Of the picture: the monitor is one with 640 by 480 points.
pub const WIDTH: usize = 640;
pub const HEIGHT: usize = 480;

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

    /// A line as 0x00RRGGBB.
    pub fn line(&self, vram: &[u8], y: usize, out: &mut [u32; WIDTH]) {
        let base = ((self.regs[0] & 0xFFF) << 9 | (self.regs[1] & 0xF) << 5) as usize;
        let row = vram.get(base + y * (self.regs[2] as usize & 0xFFF) * 4..).unwrap_or(&[]);
        let colour = |i: u8| {
            let [r, g, b] = self.colours[i as usize];
            u32::from_be_bytes([0, r, g, b])
        };
        // What would lie behind the end of its memory is black.
        out.fill(0);
        let mut few = |bits: usize| {
            let colours: [u32; 16] = core::array::from_fn(|i| colour(i as u8));
            for (points, byte) in out.chunks_exact_mut(8 / bits).zip(row) {
                for (i, p) in points.iter_mut().enumerate() {
                    *p = colours[(*byte >> (8 - bits - i * bits)) as usize & ((1 << bits) - 1)];
                }
            }
        };
        match self.depth & 0x1C {
            0 => few(1),
            8 => few(2),
            0x10 => few(4),
            0x18 => out.iter_mut().zip(row).for_each(|(p, byte)| *p = colour(*byte)),
            0x14 => out.iter_mut().zip(row.as_chunks::<2>().0).for_each(|(p, two)| {
                let v = u16::from_be_bytes(*two) as u32;
                let c = |n: u32| (v >> n & 31) * 255 / 31;
                *p = c(10) << 16 | c(5) << 8 | c(0);
            }),
            _ => out.iter_mut().zip(row.as_chunks::<4>().0).for_each(|(p, four)| *p = u32::from_be_bytes(*four) & 0xFF_FFFF),
        }
    }

    /// How many bits a point has.
    pub fn bits(&self) -> u32 {
        match self.depth & 0x1C {
            0 => 1,
            8 => 2,
            0x10 => 4,
            0x18 => 8,
            0x14 => 16,
            _ => 32,
        }
    }
}

kept!(Video { regs colours index part depth flags next });

impl Video {
    pub fn is_possible(&self) -> bool {
        self.part < 3
    }
}
