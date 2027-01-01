//! The picture of the VGA, line by line from its registers as they are when the beam comes by. Each line of the card once: where it shows
//! every line twice (320 by 200) the picture has half of them.

use alloc::{vec, vec::Vec};

use flyback_pc486::kept;

use crate::high::MEMORY;
use crate::vga::Vga;

pub const WIDTH: usize = 720;
pub const HEIGHT: usize = 512;

#[derive(Clone)]
pub struct Picture {
    /// The last one that is complete, 0x00RRGGBB, lines of its width; and the one the beam is in.
    pub pixels: Vec<u32>,
    pub width: usize,
    pub height: usize,
    next: Vec<u32>,
    pub wide: usize,
    pub high: usize,
    /// Lines of the card for one of the picture.
    pub step: u32,
    line: u32,
    /// Address of the line's beginning, and which line of a letter it is.
    start: u32,
    row: u32,
    second: bool,
    /// The start address is taken when a picture begins; the shift in pixels holds only above the split.
    split: bool,
    pub recolour: bool,
    colours: [u32; 256],
    /// Pictures so far: for what blinks.
    pub count: u32,
}

// The pictures themselves aren't kept: the next one comes soon.
kept!(Picture { width height wide high step line start row second split recolour count; pixels next colours });

impl Picture {
    pub fn give_back(&mut self) {
        (self.pixels, self.next) = Default::default();
    }

    pub fn new() -> Self {
        Self {
            pixels: vec![0; WIDTH * HEIGHT],
            width: 640,
            height: 400,
            next: vec![0; WIDTH * HEIGHT],
            wide: 0,
            high: 0,
            step: 1,
            line: 0,
            start: 0,
            row: 0,
            second: false,
            split: false,
            recolour: true,
            colours: [0; 256],
            count: 0,
        }
    }
}

/// The bits of a byte, the first pixel in the lowest byte.
const fn spread() -> [u64; 256] {
    let mut all = [0; 256];
    let mut i = 0;
    while i < 2048 {
        if (i / 8) & (0x80 >> (i % 8)) != 0 {
            all[i / 8] |= 1 << (8 * (i % 8));
        }
        i += 1;
    }
    all
}
static SPREAD: [u64; 256] = spread();

/// 0 to 63 as 0 to 255.
fn full(c: [u8; 3]) -> u32 {
    c.iter().fold(0, |all, &c| all << 8 | (c << 2 | c >> 4) as u32)
}

impl Vga {
    fn letters(&self) -> bool {
        self.gfx[6] & 1 == 0
    }

    fn many_colours(&self) -> bool {
        self.gfx[5] & 0x40 != 0
    }

    /// Pixels of one step of the address.
    fn dots(&self) -> usize {
        if self.many_colours() && !self.letters() {
            4
        } else if self.seq[1] & 1 != 0 || !self.letters() {
            8
        } else {
            9
        }
    }

    pub fn border(&self) -> u32 {
        self.picture.colours[self.attr[0x11] as usize]
    }

    pub fn begin_picture(&mut self) {
        let step = {
            let every = (self.crtc[9] as u32 & 31) + 1;
            let twice = 1 + (self.crtc[9] as u32 >> 7);
            if self.letters() { twice } else { every * twice }
        };
        let start = (self.crtc[0x0C] as u32) << 8 | self.crtc[0x0D] as u32;
        let columns = self.crtc[1] as usize + 1;
        // Lines that are shown thrice or more are rare and stay as they are; those of CGA have each its own address.
        let twice = step == 2 && !(self.crtc[0x17] & 1 == 0 && self.crtc[9] & 0x80 == 0);
        let p = &mut self.picture;
        core::mem::swap(&mut p.pixels, &mut p.next);
        (p.width, p.height) = (p.wide.max(8), p.high.max(8));
        p.step = if twice { 2 } else { 1 };
        (p.line, p.start, p.row, p.second, p.split) = (0, start, self.crtc[8] as u32 & 31, false, false);
        p.count = p.count.wrapping_add(1);
        p.recolour = true;
        if self.high.on() {
            (p.step, p.start) = (1, self.high.start());
            (p.wide, p.high) = self.high.size();
            return;
        }
        let (step, wide) = (p.step, (columns * self.dots()).min(WIDTH));
        let high = (self.seen().div_ceil(step) as usize).min(HEIGHT);
        (self.picture.wide, self.picture.high) = (wide, high);
    }

    pub fn draw_to(&mut self, mem: &[u8], to: u32) {
        while self.picture.line < to {
            let line = self.picture.line;
            if line.is_multiple_of(self.picture.step) {
                self.draw_line(mem, (line / self.picture.step) as usize);
            }
            self.next_line(line);
            self.picture.line += 1;
        }
    }

    fn next_line(&mut self, line: u32) {
        if self.high.on() {
            self.picture.start = self.picture.start.wrapping_add(self.high.pitch());
            return;
        }
        let compare = self.crtc[0x18] as u32 | self.overflow(4, 8) | (self.crtc[9] as u32 >> 6 & 1) << 9;
        let high = self.crtc[9] as u32 & 31;
        let twice = self.crtc[9] & 0x80 != 0;
        let far = (self.crtc[0x13] as u32) << 1;
        let p = &mut self.picture;
        if line == compare {
            (p.start, p.row, p.second, p.split) = (0, 0, false, true);
        } else if twice && !p.second {
            p.second = true;
        } else {
            p.second = false;
            if p.row >= high {
                p.row = 0;
                p.start = p.start.wrapping_add(far);
            } else {
                p.row += 1;
            }
        }
    }

    /// Of the four planes, 16 colours: by the attribute registers. 256: as they are.
    fn mix(&mut self) {
        self.picture.recolour = false;
        for (i, c) in self.picture.colours.iter_mut().enumerate() {
            let dac = self.dac[i & self.dac_mask as usize];
            *c = if self.high.fine() { dac.iter().fold(0, |all, &c| all << 8 | c as u32) } else { full(dac) };
        }
    }

    fn sixteen(&self) -> [u32; 16] {
        core::array::from_fn(|i| {
            let i = i & self.attr[0x12] as usize;
            let low = self.attr[i] & 63;
            let select = self.attr[0x14];
            let c = if self.attr[0x10] & 0x80 != 0 { low & 15 | (select & 15) << 4 } else { low | (select & 12) << 4 };
            self.picture.colours[c as usize]
        })
    }

    /// Where the address of a step is in the planes.
    #[inline(always)]
    fn address(&self, at: u32) -> u32 {
        let mut a = if self.crtc[0x14] & 0x40 != 0 {
            at << 2 | at >> 14 & 3
        } else if self.crtc[0x17] & 0x40 != 0 {
            at
        } else {
            at << 1 | at >> (if self.crtc[0x17] & 0x20 != 0 { 15 } else { 13 }) & 1
        };
        // The lines of CGA and Hercules lie in two or four parts.
        if self.crtc[0x17] & 1 == 0 {
            a = a & !0x2000 | (self.picture.row & 1) << 13;
        }
        if self.crtc[0x17] & 2 == 0 {
            a = a & !0x4000 | (self.picture.row >> 1 & 1) << 14;
        }
        a & 0xFFFF
    }

    fn draw_line(&mut self, mem: &[u8], y: usize) {
        if self.picture.recolour {
            self.mix();
        }
        let wide = self.picture.wide;
        if y >= self.picture.high || wide == 0 {
            return;
        }
        if self.high.on() {
            return self.draw_high(mem, y);
        }
        let mut line = [0u32; WIDTH + 32];
        if self.attr_on() {
            let still = self.picture.split && self.attr[0x10] & 0x20 != 0;
            let shift = if still { 0 } else { self.attr[0x13] as usize & 15 };
            let begin = self.picture.start.wrapping_add(if still { 0 } else { self.crtc[8] as u32 >> 5 & 3 });
            let dots = self.dots();
            let steps = wide / dots + 1;
            let shift = if self.letters() {
                match dots {
                    9 => (shift + 1) % 9,
                    _ => shift & 7,
                }
            } else if self.many_colours() {
                shift >> 1 & 3
            } else {
                shift & 7
            };
            if self.letters() {
                self.text(mem, begin, steps, dots, &mut line);
            } else if self.many_colours() {
                for (i, out) in line.as_chunks_mut::<4>().0.iter_mut().take(steps).enumerate() {
                    let cell = self.shown(mem, self.address(begin.wrapping_add(i as u32)));
                    *out = cell.to_le_bytes().map(|b| self.picture.colours[b as usize]);
                }
            } else {
                self.planar(mem, begin, steps, &mut line);
            }
            line.copy_within(shift..shift + wide, 0);
        } else {
            line[..wide].fill(self.picture.colours[self.attr[0x11] as usize]);
        }
        self.picture.next[y * wide..][..wide].copy_from_slice(&line[..wide]);
    }

    /// A byte is a pixel. At the end of the memory it goes on at its beginning.
    fn draw_high(&mut self, mem: &[u8], y: usize) {
        let p = &mut self.picture;
        let out = &mut p.next[y * p.wide..][..p.wide];
        let from = p.start as usize % MEMORY;
        let first = out.len().min(MEMORY - from);
        let (row, rest) = (&mem[self.planes + from..][..first], &mem[self.planes..][..out.len() - first]);
        out.iter_mut().zip(row.iter().chain(rest)).for_each(|(o, b)| *o = p.colours[*b as usize]);
    }

    fn planar(&self, mem: &[u8], begin: u32, steps: usize, line: &mut [u32]) {
        let colours = self.sixteen();
        let pairs = self.gfx[5] & 0x20 != 0;
        for (i, out) in line.as_chunks_mut::<8>().0.iter_mut().take(steps).enumerate() {
            let cell = self.shown(mem, self.address(begin.wrapping_add(i as u32))).to_le_bytes();
            let bits = if pairs {
                // CGA with 4 colours: two bits after each other are a pixel, first those of the even planes.
                let two = |low: u8, high: u8| {
                    let v = (low as u32) | (high as u32) << 8;
                    (0..8).fold(0u64, |all, x| all | ((v >> (if x < 4 { 6 - 2 * x } else { 22 - 2 * x }) & 3) as u64) << (8 * x))
                };
                two(cell[0], cell[1]) | two(cell[2], cell[3]) << 2
            } else {
                cell.iter().enumerate().fold(0, |all, (p, &b)| all | SPREAD[b as usize] << p)
            };
            *out = bits.to_le_bytes().map(|c| colours[(c & 15) as usize]);
        }
    }

    fn text(&self, mem: &[u8], begin: u32, steps: usize, dots: usize, line: &mut [u32]) {
        let colours = self.sixteen();
        let row = self.picture.row;
        let blinks = self.attr[0x10] & 8 != 0;
        let dark = self.picture.count >> 5 & 1 != 0;
        let font = |bits: u8| ((bits & 3) as u32) << 14 | (bits as u32 >> 2 & 1) << 13;
        // Two sets of letters: for those with and without the third bit of their colour.
        let s = self.seq[3];
        let fonts = [font(s & 3 | s >> 2 & 4), font(s >> 2 & 3 | s >> 3 & 4)];
        let cursor = {
            let at = (self.crtc[0x0E] as u32) << 8 | self.crtc[0x0F] as u32;
            let (from, to) = (self.crtc[0x0A] & 31, self.crtc[0x0B] & 31);
            let on = self.crtc[0x0A] & 0x20 == 0 && self.picture.count >> 4 & 1 == 0 && (from as u32..=to as u32).contains(&row);
            on.then_some(at)
        };
        for (i, out) in line.chunks_exact_mut(dots).take(steps).enumerate() {
            let at = begin.wrapping_add(i as u32);
            let [letter, look, ..] = self.shown(mem, self.address(at)).to_le_bytes();
            let mut bits = self.shown(mem, fonts[(look >> 3 & 1) as usize] + letter as u32 * 32 + row).to_le_bytes()[2];
            let (mut front, mut back) = (look & 15, look >> 4);
            if blinks {
                back &= 7;
                if look & 0x80 != 0 && dark {
                    front = back;
                }
            }
            if self.attr[0x10] & 2 != 0 && look & 7 == 1 && row == self.crtc[0x14] as u32 & 31 {
                bits = 0xFF;
            }
            if cursor == Some(at) {
                bits = 0xFF;
            }
            let (front, back) = (colours[front as usize], colours[back as usize]);
            for (x, p) in out.iter_mut().take(8).enumerate() {
                *p = if bits & 0x80 >> x != 0 { front } else { back };
            }
            if let Some(p) = out.get_mut(8) {
                // Lines and boxes go on through the gap between two letters.
                let on = bits & 1 != 0 && (cursor == Some(at) || self.attr[0x10] & 4 != 0 && (0xC0..0xE0).contains(&letter));
                *p = if on { front } else { back };
            }
        }
    }
}
