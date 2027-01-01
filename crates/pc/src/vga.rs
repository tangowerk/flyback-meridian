//! The VGA: 256 KB in four planes, its registers, and where its beam is. The picture is drawn in `draw.rs`.
//!
//! The memory is kept as one number of 32 bits for each address, a byte for each plane. Only in the mode with 256 colours that every program
//! knows (13h, "chain 4") a program sees it as one row of 64 KB. That row has a place of its own, so that the processor can write to it as to
//! any memory; it is brought back to the planes when the mode ends. Larger pictures with 256 colours are another matter: `high.rs`.

use flyback_pc486::{Planes, kept};

use crate::draw::{HEIGHT, Picture, WIDTH};
use crate::high::High;

/// Of all four planes.
pub const SIZE: usize = 256 << 10;
const PLANE: usize = 64 << 10;

/// For each of 16 values the planes it means, whole bytes.
const fn planes() -> [u32; 16] {
    let mut all = [0; 16];
    let mut i = 0;
    while i < 64 {
        if (i / 4) >> (i % 4) & 1 != 0 {
            all[i / 4] |= 0xFF << (8 * (i % 4));
        }
        i += 1;
    }
    all
}
const PLANES: [u32; 16] = planes();

#[derive(Clone)]
pub struct Vga {
    pub misc: u8,
    pub seq: [u8; 8],
    seq_at: u8,
    pub gfx: [u8; 16],
    gfx_at: u8,
    pub crtc: [u8; 32],
    crtc_at: u8,
    pub attr: [u8; 32],
    attr_at: u8,
    attr_data: bool,
    pub dac: [[u8; 3]; 256],
    pub dac_mask: u8,
    dac_at: [u16; 2],
    dac_reads: bool,
    latch: u32,
    /// Where the planes are in the processor's memory, and the row of mode 13h.
    pub planes: usize,
    pub row: usize,
    /// A program sees the row, and may read and write it like any memory.
    pub chained: bool,
    pub plain: bool,
    /// Both may have changed: somebody has to call [`Vga::settle`].
    pub changed: bool,
    /// When the picture's end began, and how long one lasts.
    pub origin: u64,
    pub period: u64,
    /// How long a program waits for a byte that it writes or reads.
    pub waits: [u64; 2],
    pub picture: Picture,
    pub high: High,
    /// Its window is somewhere else, or there is none any more.
    moved: bool,
}

// Another machine has its memory in the same places and waits as long. Whether a state has `high` says its version.
kept!(Vga {
    misc seq seq_at gfx gfx_at crtc crtc_at attr attr_at attr_data dac dac_mask dac_at dac_reads latch chained plain changed origin period picture;
    planes row waits high moved
});

impl Vga {
    pub fn new(planes: usize, row: usize, period: u64, waits: [u64; 2]) -> Self {
        Self {
            misc: 0,
            seq: [0; 8],
            seq_at: 0,
            gfx: [0; 16],
            gfx_at: 0,
            crtc: [0; 32],
            crtc_at: 0,
            attr: [0; 32],
            attr_at: 0,
            attr_data: false,
            dac: [[0; 3]; 256],
            dac_mask: 0xFF,
            dac_at: [0; 2],
            dac_reads: false,
            latch: 0,
            planes,
            row,
            chained: false,
            plain: false,
            changed: false,
            origin: 0,
            period,
            waits,
            picture: Picture::new(),
            high: High::default(),
            moved: false,
        }
    }

    /// What counts places in the picture or divides by something is as it may be.
    pub fn is_possible(&self) -> bool {
        let p = &self.picture;
        self.period > 0 && self.dac_at.iter().all(|at| *at < 768) && p.wide <= WIDTH && p.high <= HEIGHT && p.width <= WIDTH && p.height <= HEIGHT && p.step > 0
    }

    // The memory as programs see it.

    /// Whether something of this card is at A0000h + `at`, and where in the planes.
    fn window(&self, at: u32) -> Option<u32> {
        match self.gfx[6] >> 2 & 3 {
            0 => Some(at & 0xFFFF),
            1 => (at < 0x1_0000).then_some(at),
            2 => (0x1_0000..0x1_8000).contains(&at).then_some(at & 0x7FFF),
            _ => (at >= 0x1_8000).then_some(at & 0x7FFF),
        }
    }

    pub fn is_plain(&self, page: u32) -> bool {
        self.plain && page < 0xB0
    }

    fn odd_even(&self) -> bool {
        self.seq[4] & 4 == 0
    }

    fn load(&self, mem: &[u8], at: u32) -> u32 {
        let at = self.planes + 4 * (at as usize & (PLANE - 1));
        mem.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_byte(&mut self, mem: &[u8], at: u32) -> u8 {
        let Some(at) = self.window(at) else { return 0xFF };
        if self.chained {
            return mem.get(self.row + at as usize).copied().unwrap_or(0xFF);
        }
        let (place, plane) = if self.odd_even() { (at & !1, self.gfx[4] & 2 | at as u8 & 1) } else { (at, self.gfx[4] & 3) };
        self.latch = self.load(mem, place);
        if self.gfx[5] & 8 == 0 {
            return self.latch.to_le_bytes()[plane as usize];
        }
        // Where all planes that count have the wanted colour.
        let other = (self.latch ^ PLANES[(self.gfx[2] & 15) as usize]) & PLANES[(self.gfx[7] & 15) as usize];
        !other.to_le_bytes().into_iter().fold(0, |all, b| all | b)
    }

    #[inline(always)]
    fn write_byte(&mut self, mem: &mut [u8], at: u32, v: u8) {
        let Some(at) = self.window(at) else { return };
        let mut mask = self.seq[2] & 15;
        if self.chained {
            if mask & 1 << (at & 3) != 0
                && let Some(b) = mem.get_mut(self.row + at as usize)
            {
                *b = v;
            }
            return;
        }
        let place = if self.odd_even() {
            mask &= 5 << (at & 1);
            at & !1
        } else {
            at
        };
        let place = self.planes + 4 * (place as usize & (PLANE - 1));
        let Some(cell) = mem.get_mut(place..place + 4) else { return };
        let all = |v: u8| v as u32 * 0x0101_0101;
        let mut bits = all(self.gfx[8]);
        let value = match self.gfx[5] & 3 {
            1 => {
                bits = !0;
                self.latch
            }
            2 => PLANES[(v & 15) as usize],
            mode => {
                let v = v.rotate_right(self.gfx[3] as u32 & 7);
                let set = PLANES[(self.gfx[0] & 15) as usize];
                if mode == 3 {
                    bits &= all(v);
                    set
                } else {
                    let by = PLANES[(self.gfx[1] & 15) as usize];
                    all(v) & !by | set & by
                }
            }
        };
        let value = match self.gfx[3] >> 3 & 3 {
            _ if self.gfx[5] & 3 == 1 => value,
            0 => value,
            1 => value & self.latch,
            2 => value | self.latch,
            _ => value ^ self.latch,
        };
        let value = value & bits | self.latch & !bits;
        let planes = PLANES[mask as usize];
        let old = u32::from_le_bytes([cell[0], cell[1], cell[2], cell[3]]);
        cell.copy_from_slice(&(old & !planes | value & planes).to_le_bytes());
    }

    /// If a byte simply goes to some of the planes, as games write their pictures.
    pub fn as_planes(&self) -> Option<Planes> {
        let simple = !self.chained && !self.changed && !self.odd_even() && self.gfx[5] & 3 == 0 && self.gfx[3] & 0x1F == 0 && self.gfx[1] & 15 == 0 && self.gfx[8] == 0xFF;
        // Where the window is no larger than the planes.
        let window = matches!(self.gfx[6] >> 2 & 3, 0 | 1);
        (simple && window).then(|| Planes { first: 0xA_0000, len: PLANE as u32, to: self.planes as u32, mask: PLANES[(self.seq[2] & 15) as usize], wait: self.waits[0] as u32 })
    }

    pub fn read(&mut self, mem: &[u8], at: u32, size: u8, now: &mut u64) -> u32 {
        *now += self.waits[1] << size.saturating_sub(1);
        (0..1 << size).fold(0, |v, i| v | (self.read_byte(mem, at + i) as u32) << (8 * i))
    }

    pub fn write(&mut self, mem: &mut [u8], at: u32, size: u8, v: u32, now: &mut u64) {
        *now += self.waits[0] << size.saturating_sub(1);
        for i in 0..1 << size {
            self.write_byte(mem, at + i, (v >> (8 * i)) as u8);
        }
    }

    /// After `changed`: whether the memory looks different to programs now.
    pub fn settle(&mut self, mem: &mut [u8]) -> bool {
        self.changed = false;
        let chained = self.seq[4] & 8 != 0 && !self.high.on();
        if chained != self.chained {
            // Byte n of the row is in plane n % 4, at address n without its last two bits.
            for n in (0..PLANE).step_by(4) {
                let (row, cell) = (self.row + n, self.planes + 4 * n);
                if chained { mem.copy_within(cell..cell + 4, row) } else { mem.copy_within(row..row + 4, cell) }
            }
            self.chained = chained;
        }
        let plain = chained && self.seq[2] & 15 == 15 && self.gfx[6] >> 2 & 3 <= 1;
        (core::mem::replace(&mut self.plain, plain) != plain) | core::mem::take(&mut self.moved)
    }

    /// Four bytes as the picture gets them.
    #[inline(always)]
    pub fn shown(&self, mem: &[u8], at: u32) -> u32 {
        let at = at as usize & (PLANE - 1);
        let at = if self.chained && at & 3 == 0 { self.row + at } else { self.planes + 4 * at };
        mem.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    // The beam.

    /// Lines of a whole picture, and those that are seen.
    pub fn lines(&self) -> u32 {
        if self.high.on() {
            return self.high.lines() * 35 / 32;
        }
        (self.crtc[6] as u32 | self.overflow(0, 8) | self.overflow(5, 9)) + 2
    }

    pub fn overflow(&self, bit: u32, to: u32) -> u32 {
        (self.crtc[7] as u32 >> bit & 1) << to
    }

    pub fn seen(&self) -> u32 {
        if self.high.on() {
            return self.high.lines();
        }
        ((self.crtc[0x12] as u32 | self.overflow(1, 8) | self.overflow(6, 9)) + 1).min(self.lines())
    }

    /// Where the picture's end begins, which programs wait for.
    fn end(&self) -> u32 {
        if self.high.on() {
            return self.high.lines() * 49 / 48;
        }
        (self.crtc[0x10] as u32 | self.overflow(2, 8) | self.overflow(7, 9)).clamp(self.seen(), self.lines().max(self.seen() + 1) - 1)
    }

    /// The beam's line, and how far it is in it, of 256.
    fn beam(&self, now: u64) -> (u32, u32) {
        let lines = self.lines() as u64;
        let far = now.saturating_sub(self.origin).min(self.period - 1) * lines * 256 / self.period;
        ((self.end() + (far >> 8) as u32) % lines as u32, far as u32 & 0xFF)
    }

    /// Lines of this picture that the beam has left behind.
    pub fn passed(&self, now: u64) -> u32 {
        let (line, _) = self.beam(now);
        if line >= self.end() || now < self.origin { 0 } else { line.min(self.seen()) }
    }

    fn status(&mut self, now: u64) -> u8 {
        self.attr_data = false;
        let (line, part) = self.beam(now);
        let wide = self.crtc[0] as u32 + 5;
        let dark = line >= self.seen() || part * wide >= (self.crtc[1] as u32 + 1) * 256;
        let end = line.wrapping_sub(self.end());
        let long = (self.crtc[0x11] as u32).wrapping_sub(self.end()) & 15;
        dark as u8 | ((end < long.max(1)) as u8) << 3
    }

    /// How long its status stays as it is: at least up to the end of the beam's line, or to where the line gets dark.
    pub fn steady_for(&self, port: u16, now: u64) -> u64 {
        if !self.is_mine(port) || now < self.origin || now >= self.origin + self.period {
            return 0;
        }
        let steps = self.lines() as u64 * 256;
        let far = (now - self.origin) * steps / self.period;
        let dark = ((self.crtc[1] as u64 + 1) * 256).div_ceil(self.crtc[0] as u64 + 5);
        let next = (far & !0xFF) + if far & 0xFF < dark { dark.min(256) } else { 256 };
        self.origin + (next * self.period).div_ceil(steps) - now
    }

    // The ports.

    /// Those of a monochrome screen are elsewhere.
    fn is_mine(&self, port: u16) -> bool {
        match port & 0xF0 {
            0xB0 => self.misc & 1 == 0,
            0xD0 => self.misc & 1 != 0,
            _ => true,
        }
    }

    pub fn input(&mut self, port: u16, now: u64) -> u8 {
        if !self.is_mine(port) {
            return 0xFF;
        }
        match port {
            0x3C0 => self.attr_at,
            0x3C1 => self.attr[(self.attr_at & 31) as usize],
            0x3C2 => 0x10,
            0x3C3 => 1,
            0x3C4 => self.seq_at,
            0x3C5 => self.seq[(self.seq_at & 7) as usize],
            0x3C6 => self.dac_mask,
            0x3C7 => if self.dac_reads { 3 } else { 0 },
            0x3C8 => (self.dac_at[0] / 3) as u8,
            0x3C9 => {
                let at = self.dac_at[1] as usize;
                self.dac_at[1] = (at as u16 + 1) % 768;
                self.dac[at / 3][at % 3]
            }
            0x3CA => 0,
            0x3CC => self.misc,
            0x3CE => self.gfx_at,
            0x3CF => self.gfx[(self.gfx_at & 15) as usize],
            0x3B4 | 0x3D4 => self.crtc_at,
            0x3B5 | 0x3D5 => self.crtc[(self.crtc_at & 31) as usize],
            0x3BA | 0x3DA => self.status(now),
            _ => 0xFF,
        }
    }

    /// Whether this will change the picture from the beam's place on: what is above it has to be drawn first.
    pub fn is_seen(&self, port: u16, v: u8) -> bool {
        match port {
            0x3C0 => self.attr_data || (self.attr_at ^ v) & 0x20 != 0,
            0x3C5 => self.seq_at & 7 != 2 && self.seq[(self.seq_at & 7) as usize] != v,
            0x3CF => matches!(self.gfx_at & 15, 5 | 6) && self.gfx[(self.gfx_at & 15) as usize] != v,
            0x3B5 | 0x3D5 => !matches!(self.crtc_at & 31, 0x0C..=0x0F) && self.crtc[(self.crtc_at & 31) as usize] != v,
            0x3C6 | 0x3C9 => true,
            _ => false,
        }
    }

    pub fn output(&mut self, port: u16, v: u8) {
        if !self.is_mine(port) {
            return;
        }
        match port {
            0x3C0 => {
                self.attr_data = !self.attr_data;
                if self.attr_data {
                    self.attr_at = v & 0x3F;
                } else {
                    let at = (self.attr_at & 31) as usize;
                    // The colours can be changed only while the picture doesn't use them.
                    if at >= 16 || self.attr_at & 0x20 == 0 {
                        self.attr[at] = v;
                    }
                }
            }
            0x3C2 => self.misc = v,
            0x3C4 => self.seq_at = v,
            0x3C5 => {
                let at = (self.seq_at & 7) as usize;
                self.seq[at] = v;
                self.changed |= matches!(at, 2 | 4) && (self.chained || self.seq[4] & 8 != 0);
            }
            0x3C6 => self.dac_mask = v,
            0x3C7 => (self.dac_at[1], self.dac_reads) = (v as u16 * 3, true),
            0x3C8 => (self.dac_at[0], self.dac_reads) = (v as u16 * 3, false),
            0x3C9 => {
                let at = self.dac_at[0] as usize;
                self.dac_at[0] = (at as u16 + 1) % 768;
                self.dac[at / 3][at % 3] = if self.high.fine() { v } else { v & 63 };
                self.picture.recolour = true;
            }
            0x3CE => self.gfx_at = v,
            0x3CF => {
                let at = (self.gfx_at & 15) as usize;
                self.gfx[at] = v;
                self.changed |= at == 6;
            }
            0x3B4 | 0x3D4 => self.crtc_at = v,
            0x3B5 | 0x3D5 => {
                let at = (self.crtc_at & 31) as usize;
                if at < 8 && self.crtc[0x11] & 0x80 != 0 {
                    // Protected, but for one bit of the line at which the picture is split.
                    if at == 7 {
                        self.crtc[7] = self.crtc[7] & !0x10 | v & 0x10;
                    }
                } else {
                    self.crtc[at] = v;
                }
            }
            _ => {}
        }
    }

    /// Ports 1CEh and 1CFh. True: somebody has to look at the memory.
    pub fn output_high(&mut self, mem: &mut [u8], port: u16, v: u16, now: u64) -> bool {
        if port & 1 != 0 && !self.high.is_window() {
            self.catch_up(mem, now);
        }
        let (empty, moved) = self.high.output(port, v);
        if empty > 0 {
            // The row of mode 13h goes back first, or it would come over what is empty now.
            self.settle(mem);
            mem[self.planes..][..empty].fill(0);
        }
        self.picture.recolour |= moved;
        self.moved |= moved;
        self.changed |= moved;
        moved
    }

    pub fn attr_on(&self) -> bool {
        self.attr_at & 0x20 != 0 && self.seq[1] & 0x20 == 0
    }

    /// Draws all that the beam has passed.
    pub fn catch_up(&mut self, mem: &[u8], now: u64) {
        let passed = self.passed(now);
        self.draw_to(mem, passed);
    }

    /// The end of the picture has come: it is complete, and the next one begins.
    pub fn finish(&mut self, mem: &[u8]) {
        let seen = self.seen();
        self.draw_to(mem, seen);
        self.origin += self.period;
        self.begin_picture();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};

    fn vga() -> (Vga, Vec<u8>) {
        let mut v = Vga::new(0x1_0000, 0, 1000, [0, 0]);
        // One window of 64 KB, no pairs of planes, all bits.
        (v.seq[4], v.seq[2], v.gfx[6], v.gfx[8]) = (6, 15, 5, 0xFF);
        (v, vec![0; 0x1_0000 + SIZE])
    }

    #[test]
    fn four_planes() {
        let (mut v, mut mem) = vga();
        v.seq[2] = 0b0101;
        v.write(&mut mem, 5, 1, 0x3412, &mut 0);
        assert_eq!((v.shown(&mem, 5), v.shown(&mem, 6)), (0x0012_0012, 0x0034_0034));
        // From the latches, as fast scrolling does it.
        (v.seq[2], v.gfx[5]) = (15, 1);
        v.read(&mem, 5, 0, &mut 0);
        v.write(&mut mem, 9, 0, 0xFF, &mut 0);
        assert_eq!(v.shown(&mem, 9), 0x0012_0012);
        // A pixel of colour 9 with write mode 2, the rest stays.
        (v.gfx[5], v.gfx[8]) = (2, 0x80);
        v.write(&mut mem, 9, 0, 9, &mut 0);
        assert_eq!(v.shown(&mem, 9), 0x8012_0092);
        // Which pixels have colour 9?
        (v.gfx[5], v.gfx[2], v.gfx[7]) = (8, 9, 15);
        assert_eq!(v.read(&mem, 9, 0, &mut 0), 0x80);
        // Only planes that count.
        v.gfx[7] = 0;
        assert_eq!(v.read(&mem, 9, 0, &mut 0), 0xFF);
    }

    #[test]
    fn text_goes_to_pairs_of_planes() {
        let (mut v, mut mem) = vga();
        (v.seq[4], v.seq[2], v.gfx[6]) = (2, 3, 0x0E);
        v.write(&mut mem, 0x1_8002, 1, 0x0741, &mut 0);
        assert_eq!(v.shown(&mem, 2), 0x0741);
        assert_eq!(v.read(&mem, 0x1_8003, 0, &mut 0), 7);
        assert_eq!(v.read(&mem, 2, 0, &mut 0), 0xFF);
    }

    #[test]
    fn the_row_and_the_planes_are_the_same_memory() {
        let (mut v, mut mem) = vga();
        v.seq[2] = 4;
        v.write(&mut mem, 8, 0, 7, &mut 0);
        v.write(&mut mem, 9, 0, 6, &mut 0);
        (v.seq[4], v.seq[2]) = (0x0E, 15);
        assert!(v.settle(&mut mem) && v.is_plain(0xA0) && mem[10] == 7);
        mem[11] = 5;
        assert_eq!(v.shown(&mem, 8), 0x0507_0000);
        v.seq[4] = 6;
        assert!(v.settle(&mut mem) && !v.plain);
        assert_eq!((v.shown(&mem, 8), v.shown(&mem, 9)), (0x0507_0000, 0x0006_0000));
    }
}
