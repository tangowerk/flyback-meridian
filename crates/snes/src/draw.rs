//! Makes the picture, a line or a part of one at a time. Each layer is first drawn for itself: for each dot a colour of the palette and how far in front it is, 0 if one can
//! look through. Then the one in front is taken, for the main and the sub screen. All in loops over bytes without a decision for a single dot: these the processor does by sixteen.

use crate::ppu::{Ppu, Regs, Vram};
use crate::{HEIGHT, WIDTH};

/// Dots of a line, with a tile more on both sides.
const SIZE: usize = 256 + 24;
const FIRST: usize = 8;

type Bytes = [u8; 256];

#[derive(Clone)]
struct Layer {
    pix: [u8; SIZE],
    /// How far in front, 0: nothing there.
    z: [u8; SIZE],
}

impl Layer {
    const EMPTY: Layer = Layer { pix: [0; SIZE], z: [0; SIZE] };

    fn seen(&self) -> (&Bytes, &Bytes) {
        (self.pix[FIRST..].first_chunk().unwrap_or(&[0; 256]), self.z[FIRST..].first_chunk().unwrap_or(&[0; 256]))
    }

    /// Eight dots at once.
    #[inline(always)]
    fn put(&mut self, x: usize, dots: u64, palette: u8, z: u8) {
        const ONES: u64 = 0x0101_0101_0101_0101;
        // 0x80 in each byte that isn't 0.
        let there = (((dots & (0x7F * ONES)) + 0x7F * ONES) | dots) & (0x80 * ONES);
        let mask = (there >> 7) * 0xFF;
        if let (Some(pix), Some(to)) = (self.pix.get_mut(x..x + 8), self.z.get_mut(x..x + 8)) {
            pix.copy_from_slice(&(dots | (palette as u64 * ONES) & mask).to_le_bytes());
            to.copy_from_slice(&((z as u64 * ONES) & mask).to_le_bytes());
        }
    }
}

/// One of both screens: of the layer in front the colour's number, how far in front it is, and its bit as in the registers; 0x20 is the background, 0x40 an object without
/// colour math.
#[derive(Clone)]
struct Screen {
    pix: Bytes,
    z: Bytes,
    who: Bytes,
}

impl Screen {
    const EMPTY: Screen = Screen { pix: [0; 256], z: [0; 256], who: [0x20; 256] };

    #[inline(always)]
    fn over(&mut self, pix: &Bytes, z: &Bytes, mask: Option<&Bytes>, who: u8) {
        let all = [0xFF; 256];
        let mask = mask.unwrap_or(&all);
        for x in 0..256 {
            let z = z[x] & mask[x];
            let front = if z > self.z[x] { 0xFF } else { 0 };
            self.pix[x] = pix[x] & front | self.pix[x] & !front;
            self.z[x] = z & front | self.z[x] & !front;
            self.who[x] = who & front | self.who[x] & !front;
        }
    }
}

/// Room for a line, and what is known about it already.
#[derive(Clone)]
pub struct Work {
    layers: [Layer; 4],
    /// The left halves of the dots in modes 5 and 6.
    halves: [Layer; 2],
    objects: Layer,
    direct: [u16; SIZE],
    screens: [Screen; 2],
    /// Parts of objects in this line: address of the row in words, x, attributes.
    parts: [(u16, i16, u8); 34],
    count: usize,
    objects_done: bool,
}

impl Default for Work {
    fn default() -> Self {
        Work { layers: [Layer::EMPTY; 4], halves: [Layer::EMPTY; 2], objects: Layer::EMPTY, direct: [0; SIZE], screens: [Screen::EMPTY; 2], parts: [(0, 0, 0); 34], count: 0, objects_done: false }
    }
}

/// The eight bits of a byte as eight bytes, the highest first.
static SPREAD: [u64; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut bit = 0;
        while bit < 8 {
            table[byte] |= ((byte >> (7 - bit) & 1) as u64) << (8 * bit);
            bit += 1;
        }
        byte += 1;
    }
    table
};

fn word(vram: &Vram, at: usize) -> u16 {
    let at = (at & 0x7FFF) * 2;
    u16::from_le_bytes([vram[at], vram[at | 1]])
}

/// Eight dots of a tile, whose row begins at this word; `pairs` of planes.
#[inline(always)]
fn row(vram: &Vram, at: usize, pairs: usize, turned: bool) -> u64 {
    let mut dots = 0;
    for pair in 0..pairs {
        let [low, high] = word(vram, at + 8 * pair).to_le_bytes();
        dots |= (SPREAD[low as usize] | SPREAD[high as usize] << 1) << (2 * pair);
    }
    if turned { dots.swap_bytes() } else { dots }
}

/// Of sixteen dots the even and the odd ones.
fn apart(a: u64, b: u64) -> [u64; 2] {
    let (a, b) = (a.to_le_bytes(), b.to_le_bytes());
    [0, 1].map(|odd| u64::from_le_bytes([a[odd], a[2 + odd], a[4 + odd], a[6 + odd], b[odd], b[2 + odd], b[4 + odd], b[6 + odd]]))
}

/// Pairs of planes of the layers in each mode, 0: there is none.
const PAIRS: [[u8; 4]; 8] = [[1, 1, 1, 1], [2, 2, 1, 0], [2, 2, 0, 0], [4, 2, 0, 0], [4, 1, 0, 0], [2, 1, 0, 0], [2, 0, 0, 0], [0, 0, 0, 0]];
/// How far in front the tiles are, without and with their priority. The same numbers for all modes, objects among them.
const FRONT: [[[u8; 2]; 4]; 3] = [[[9, 12], [8, 11], [3, 6], [2, 5]], [[9, 12], [8, 11], [3, 6], [0, 0]], [[6, 12], [3, 9], [0, 0], [0, 0]]];
const OBJECTS: [u8; 4] = [4, 7, 10, 13];

impl Ppu {
    /// Which objects are in this line, as the chip finds out in the line before.
    pub(crate) fn find_objects(&mut self) {
        let work = &mut *self.work;
        (work.count, work.objects_done) = (0, false);
        if self.regs.blank() {
            return;
        }
        let sizes = [[(8, 8), (16, 16)], [(8, 8), (32, 32)], [(8, 8), (64, 64)], [(16, 16), (32, 32)], [(16, 16), (64, 64)], [(32, 32), (64, 64)], [(16, 32), (32, 64)], [(16, 32), (32, 32)]];
        let sizes: [(i32, i32); 2] = sizes[self.regs.objects as usize >> 5];
        let halved = self.regs.setini & 2 != 0;
        let y = self.line as i32 - 1;
        let mut found = [(0u8, 0i16, 0u8, 0u8); 32];
        let mut count = 0;
        // All at once, as most aren't in it: which of the 128 could be, by the larger of both sizes.
        let most = (sizes[0].1.max(sizes[1].1) / if halved { 2 } else { 1 }) as u8;
        let mut near = [0u8; 128];
        for (near, object) in near.iter_mut().zip(self.oam.as_chunks::<4>().0) {
            *near = ((y as u8).wrapping_sub(object[1]) < most) as u8;
        }
        for i in 0..128 {
            let n = (self.first_object as usize + i) & 127;
            if near[n] == 0 {
                continue;
            }
            let [x, top, tile, attributes] = [0, 1, 2, 3].map(|b| self.oam[4 * n + b]);
            let more = self.oam[512 + n / 4] >> (2 * (n % 4));
            let (width, height) = sizes[more as usize >> 1 & 1];
            let mut in_it = (y - top as i32) & 0xFF;
            if in_it >= if halved { height / 2 } else { height } {
                continue;
            }
            let x = (x as i32 | (more as i32 & 1) << 8) << 23 >> 23;
            // One that begins at -256 counts as if it was in the picture.
            if x <= -width && x != -256 {
                continue;
            }
            if count == 32 {
                self.too_many[0] = true;
                break;
            }
            if halved {
                in_it = 2 * in_it + self.second_field as i32;
            }
            if attributes & 0x80 != 0 {
                // High ones are turned as two squares.
                in_it = if in_it < width { width - 1 - in_it } else { 3 * width - 1 - in_it };
            }
            found[count] = (tile, x as i16, attributes, in_it as u8 | if more & 2 != 0 { 0x80 } else { 0 });
            count += 1;
        }
        let base = (self.regs.objects as usize & 7) << 13;
        let gap = ((self.regs.objects as usize >> 3 & 3) + 1) << 12;
        // The last ones first: if there are too many parts, the first objects are missing.
        for &(tile, x, attributes, in_it) in found[..count].iter().rev() {
            let width = sizes[(in_it >> 7) as usize].0;
            let in_it = in_it as usize & 0x3F;
            let columns = width as usize / 8;
            for column in 0..columns {
                let left = x as i32 + 8 * column as i32;
                if x != -256 && !(-7..256).contains(&left) {
                    continue;
                }
                if work.count == 34 {
                    self.too_many[1] = true;
                    return;
                }
                let column = if attributes & 0x40 != 0 { columns - 1 - column } else { column };
                let tile = (tile as usize & 0xF0).wrapping_add(in_it / 8 * 16) & 0xF0 | (tile as usize + column) & 0xF;
                let at = base + if attributes & 1 != 0 { gap } else { 0 } + tile * 16 + in_it % 8;
                work.parts[work.count] = ((at & 0x7FFF) as u16, left as i16, attributes);
                work.count += 1;
            }
        }
    }

    fn draw_objects(&mut self) {
        let work = &mut *self.work;
        if core::mem::replace(&mut work.objects_done, true) {
            return;
        }
        work.objects = Layer::EMPTY;
        // In the order in which they were found: the first object comes last, over all others, even if it is further behind.
        for &(at, x, attributes) in &work.parts[..work.count.min(34)] {
            if !(-7..256).contains(&x) {
                continue;
            }
            let dots = row(&self.vram, at as usize, 2, attributes & 0x40 != 0).to_le_bytes();
            let (palette, z) = (0x80 | (attributes & 0xE) << 3, OBJECTS[attributes as usize >> 4 & 3]);
            let left = (x + FIRST as i16) as usize;
            for (i, dot) in dots.iter().enumerate().filter(|(_, dot)| **dot != 0) {
                (work.objects.pix[left + i], work.objects.z[left + i]) = (palette | dot, z);
            }
        }
    }

    /// One of the grounds made of tiles.
    fn draw_tiles(&mut self, n: usize) {
        let (regs, vram, work) = (&self.regs, &self.vram, &mut *self.work);
        let mode = regs.mode as usize & 7;
        let pairs = PAIRS[mode][n] as usize;
        let halves = mode >= 5;
        let mosaic = regs.mosaic >> n & 1 != 0;
        let mut line = if mosaic { self.block_line } else { self.line };
        if halves && regs.interlaced() {
            line = line * 2 + self.second_field as u16;
        }
        let mut front = FRONT[mode.min(2)][n];
        if mode == 1 && n == 2 && regs.mode & 8 != 0 {
            front[1] = 14;
        }
        let large = regs.mode >> (4 + n) & 1 != 0;
        let (map, screens) = ((regs.maps[n] as usize & 0xFC) << 8, regs.maps[n] & 3);
        let tiles = (regs.tiles[n / 2] as usize >> (4 * (n % 2)) & 15) << 12;
        let (scroll_x, scroll_y) = (regs.x[n], regs.y[n]);
        // Tiles with places of their own: the third ground says where.
        let own = matches!(mode, 2 | 4 | 6);
        let (of_x, of_y) = (regs.x[2] as usize, regs.y[2] as usize);
        let of_map = (regs.maps[2] as usize & 0xFC) << 8;
        let of_large = regs.mode >> 6 & 1;
        let place = |x: usize, y: usize| {
            let (x, y) = (x >> (3 + of_large), y >> (3 + of_large));
            word(vram, of_map + (y & 31) * 32 + (x & 31) + if regs.maps[2] & 1 != 0 { (x & 32) << 5 } else { 0 } + if regs.maps[2] & 2 != 0 { (y & 32) << if regs.maps[2] & 1 != 0 { 6 } else { 5 } } else { 0 })
        };
        let direct = regs.math[0] & 1 != 0 && pairs == 4;
        let to = &mut work.layers[n];
        for column in 0..33 {
            let (mut x, mut y) = (scroll_x as usize + 8 * column, scroll_y as usize + line as usize);
            if own && column > 0 {
                let at = (of_x & !7) + 8 * (column - 1);
                let bit = 0x2000 << n;
                let (mut across, mut down) = (place(at, of_y), 0);
                if mode == 4 {
                    if across & 0x8000 != 0 {
                        (across, down) = (0, across);
                    }
                } else {
                    down = place(at, of_y + 8);
                }
                if across & bit != 0 {
                    x = (across as usize & 0x3F8) + 8 * column + (scroll_x as usize & 7);
                }
                if down & bit != 0 {
                    y = (down as usize & 0x3FF) + line as usize;
                }
            }
            let (tx, second) = if halves || !large { (x >> 3, 0) } else { (x >> 4, x >> 3 & 1) };
            let (ty, below) = if large { (y >> 4, y >> 3 & 1) } else { (y >> 3, 0) };
            let mut at = map + (ty & 31) * 32 + (tx & 31);
            if screens & 1 != 0 {
                at += (tx & 32) << 5;
            }
            if screens & 2 != 0 {
                at += (ty & 32) << if screens & 1 != 0 { 6 } else { 5 };
            }
            let entry = word(vram, at);
            let (across, down) = (entry & 0x4000 != 0, entry & 0x8000 != 0);
            let in_it = if down { !y & 7 } else { y & 7 };
            let tile = (entry as usize & 0x3FF) + 16 * (below ^ (down && large) as usize);
            let fetch = |tile: usize| row(vram, tiles + (tile & 0x3FF) * 8 * pairs + in_it, pairs, across);
            let colours = (entry >> 10 & 7) as u8;
            let palette = match pairs {
                1 => colours * 4 + if mode == 0 { 32 * n as u8 } else { 0 },
                2 => colours * 16,
                _ => 0,
            };
            let z = front[(entry >> 13 & 1) as usize];
            let left = FIRST + 8 * column - (scroll_x as usize & 7);
            if halves {
                let (a, b) = (fetch(tile), fetch(tile + 1));
                let [even, odd] = if across { apart(b, a) } else { apart(a, b) };
                to.put(left, odd, palette, z);
                work.halves[n & 1].put(left, even, palette, z);
            } else {
                let dots = fetch(tile + (second ^ (across && large) as usize));
                to.put(left, dots, palette, z);
                if direct {
                    for (i, dot) in dots.to_le_bytes().into_iter().enumerate() {
                        work.direct[left + i] = direct_colour(dot, colours);
                    }
                }
            }
        }
        let size = (regs.mosaic >> 4) as usize + 1;
        if mosaic && halves {
            // Of each block the first half dot.
            let half = &mut work.halves[n & 1];
            for x in 0..256 {
                let from = FIRST + x - x % size;
                (half.pix[FIRST + x], half.z[FIRST + x]) = (half.pix[from], half.z[from]);
                (to.pix[FIRST + x], to.z[FIRST + x]) = (half.pix[from], half.z[from]);
            }
        } else if mosaic && size > 1 {
            for x in 0..256 {
                let from = FIRST + x - x % size;
                (to.pix[FIRST + x], to.z[FIRST + x]) = (to.pix[from], to.z[from]);
                if direct {
                    work.direct[FIRST + x] = work.direct[from];
                }
            }
        }
    }

    /// The ground of mode 7, turned and stretched. `second`: the same once more, with a priority in its highest bit.
    fn draw_turned(&mut self, second: bool) {
        let (regs, vram, work) = (&self.regs, &self.vram, &mut *self.work);
        // The first ground's bit also decides over the lines of the second one.
        let line = if regs.mosaic & 1 != 0 { self.block_line } else { self.line } as i32;
        let blocks = if regs.mosaic >> second as u8 & 1 != 0 { (regs.mosaic >> 4) as usize + 1 } else { 1 };
        let y = if regs.m7sel & 2 != 0 { line ^ 0xFF } else { line };
        let [a, b, c, d] = regs.matrix.map(i32::from);
        let [cx, cy] = regs.centre.map(i32::from);
        let clip = |n: i32| if n < 0 { n | !0x3FF } else { n & 0x3FF };
        let (ox, oy) = (clip(regs.m7x as i32 - cx), clip(regs.m7y as i32 - cy));
        let mut at_x = ((a * ox) & !63) + ((b * oy) & !63) + ((b * y) & !63) + (cx << 8);
        let mut at_y = ((c * ox) & !63) + ((d * oy) & !63) + ((d * y) & !63) + (cy << 8);
        let (mut step_x, mut step_y) = (a, c);
        if regs.m7sel & 1 != 0 {
            (at_x, at_y) = (at_x + 255 * a, at_y + 255 * c);
            (step_x, step_y) = (-a, -c);
        }
        let outside = regs.m7sel >> 6;
        let direct = regs.math[0] & 1 != 0 && !second;
        let layer = &mut work.layers[second as usize];
        for x in 0..256 {
            let (px, py) = ((at_x >> 8) as usize, (at_y >> 8) as usize);
            at_x = at_x.wrapping_add(step_x);
            at_y = at_y.wrapping_add(step_y);
            let is_out = (px | py) & !0x3FF != 0;
            let dot = if is_out && outside == 2 {
                0
            } else {
                let tile = if is_out && outside == 3 { 0 } else { vram[(py >> 3 & 127) << 8 | (px >> 3 & 127) << 1] as usize };
                vram[tile << 7 | (py & 7) << 4 | (px & 7) << 1 | 1]
            };
            let (pix, z) = if second { (dot & 0x7F, if dot & 0x80 != 0 { 9 } else { 3 }) } else { (dot, 6) };
            (layer.pix[FIRST + x], layer.z[FIRST + x]) = (pix, if pix != 0 { z } else { 0 });
            if direct {
                work.direct[FIRST + x] = direct_colour(dot, 0);
            }
        }
        if blocks > 1 {
            for x in 0..256 {
                let from = FIRST + x - x % blocks;
                (layer.pix[FIRST + x], layer.z[FIRST + x]) = (layer.pix[from], layer.z[from]);
                if direct {
                    work.direct[FIRST + x] = work.direct[from];
                }
            }
        }
    }

    /// The dots of the current line from `from` up to `to`.
    #[inline(never)]
    pub(crate) fn draw(&mut self, from: usize, to: usize) {
        let y = self.line as usize - 1 + if self.regs.height() == 224 { 8 } else { 0 };
        if y >= HEIGHT || from >= to {
            return;
        }
        let bright = self.regs.display & 15;
        if self.regs.blank() || bright == 0 {
            if from == 0 {
                self.wide[y] = false;
            }
            let double = 1 + self.wide[y] as usize;
            self.frame[y * WIDTH..][from * double..to * double].fill(0);
            return;
        }
        let shown = self.regs.screens[0] | self.regs.screens[1];
        let mode = self.regs.mode as usize & 7;
        for (n, pairs) in PAIRS[mode].iter().enumerate() {
            if shown >> n & 1 != 0 && *pairs != 0 {
                self.draw_tiles(n);
            }
        }
        let extra = mode == 7 && self.regs.setini & 0x40 != 0;
        if mode == 7 {
            if shown & 1 != 0 {
                self.draw_turned(false);
            }
            if shown & 2 != 0 && extra {
                self.draw_turned(true);
            }
        }
        if shown & 0x10 != 0 {
            self.draw_objects();
        }
        let regs = &self.regs;
        let work = &mut *self.work;
        let windows = Windows::new(regs);
        for (s, screen) in work.screens.iter_mut().enumerate() {
            *screen = Screen::EMPTY;
            for n in 0..5 {
                let there = n == 4 || PAIRS[mode][n] != 0 || mode == 7 && (n == 0 || n == 1 && extra);
                if regs.screens[s] >> n & 1 == 0 || !there {
                    continue;
                }
                let layer = match n {
                    4 => &work.objects,
                    // The sub screen has the left halves.
                    0 | 1 if mode == 5 || mode == 6 => if s == 1 { &work.halves[n] } else { &work.layers[n] },
                    _ => &work.layers[n],
                };
                let mask = if regs.masked[s] >> n & 1 != 0 { windows.outside(regs, n) } else { None };
                let (pix, z) = layer.seen();
                screen.over(pix, z, mask.as_ref(), 1 << n);
            }
        }
        let direct = (regs.math[0] & 1 != 0 && matches!(mode, 3 | 4 | 7)).then(|| work.direct[FIRST..].first_chunk::<256>()).flatten();
        let colours = |screen: &Screen, back: u16| {
            let mut out = [0u16; 256];
            for x in 0..256 {
                out[x] = if screen.z[x] == 0 { back } else { self.cgram[screen.pix[x] as usize] };
            }
            if let Some(direct) = direct {
                (0..256).filter(|x| screen.who[*x] == 1).for_each(|x| out[x] = direct[x]);
            }
            out
        };
        let mut main = colours(&work.screens[0], self.cgram[0]);
        let wide = regs.wide();
        let math = Math::new(regs, &windows, &work.screens);
        let mut half = [0; 256];
        if wide {
            // Both screens are shown, side by side in each dot.
            half = colours(&work.screens[1], self.cgram[0]);
        }
        if let Some(math) = math {
            let sub = if regs.math[0] & 2 != 0 { colours(&work.screens[1], regs.fixed) } else { [regs.fixed; 256] };
            if wide {
                // The left halves are mixed with the main dot before them.
                let mut before = [if regs.math[0] & 2 != 0 { main[0] } else { regs.fixed }; 256];
                if regs.math[0] & 2 != 0 {
                    before[1..].copy_from_slice(&main[..255]);
                }
                math.mix(&mut half, &before);
            }
            math.mix(&mut main, &sub);
        }
        if from == 0 {
            self.wide[y] = wide;
        } else if self.wide[y] != wide {
            // It changes in the middle of the line: then the whole line is drawn in halves.
            if wide {
                let line = &mut self.frame[y * WIDTH..][..WIDTH];
                (0..from).rev().for_each(|x| (line[2 * x], line[2 * x + 1]) = (line[x], line[x]));
                self.wide[y] = true;
            } else {
                half = main;
            }
        }
        let line: &mut [u32] = &mut self.frame[y * WIDTH..][..WIDTH];
        // 31 at the greatest brightness becomes 255.
        let scale = (2106 * (bright as u32 + 1)) >> 4;
        let rgb = |c: u16| {
            let part = |shift: u32| ((c as u32 >> shift & 31) * scale) >> 8;
            part(0) << 16 | part(5) << 8 | part(10)
        };
        if self.wide[y] {
            for x in from..to {
                (line[2 * x], line[2 * x + 1]) = (rgb(half[x]), rgb(main[x]));
            }
        } else {
            line[from..to].iter_mut().zip(&main[from..to]).for_each(|(out, c)| *out = rgb(*c));
        }
    }

    /// For tests and tools: a line of 512 dots.
    pub fn line(&self, y: usize, out: &mut [u32]) {
        let Some(line) = self.frame.get(y * WIDTH..(y + 1) * WIDTH) else { return out.fill(0) };
        if self.wide[y] {
            out.iter_mut().zip(line).for_each(|(out, dot)| *out = *dot);
        } else {
            out.as_chunks_mut::<2>().0.iter_mut().zip(line).for_each(|(out, dot)| *out = [*dot; 2]);
        }
    }
}

/// Of a layer with 256 colours the colour itself: BBGGGRRR, with a bit more for each from the tile.
fn direct_colour(dot: u8, more: u8) -> u16 {
    let (dot, more) = (dot as u16, more as u16);
    (dot & 7) << 2 | (more & 1) << 1 | (dot & 0x38) << 4 | (more & 2) << 5 | (dot & 0xC0) << 7 | (more & 4) << 10
}

/// Both windows: 0xFF where a dot is in it.
struct Windows([Bytes; 2]);

impl Windows {
    fn new(regs: &Regs) -> Windows {
        let one = |left: u8, right: u8| {
            let mut out = [0; 256];
            if left <= right {
                out[left as usize..=right as usize].fill(0xFF);
            }
            out
        };
        let [a, b, c, d] = regs.edges;
        Windows([one(a, b), one(c, d)])
    }

    /// 0xFF where layer n (4: objects, 5: colours) isn't in its window; nothing if it has none.
    fn outside(&self, regs: &Regs, n: usize) -> Option<Bytes> {
        let how = regs.windows[n / 2] >> (4 * (n % 2));
        let logic = regs.logic[n / 4] >> (2 * (n % 4)) & 3;
        let turned = [if how & 1 != 0 { 0xFF } else { 0 }, if how & 4 != 0 { 0xFF } else { 0 }];
        let mut out = [0xFF; 256];
        let [one, two] = &self.0;
        match (how & 2 != 0, how & 8 != 0) {
            (false, false) => return None,
            (true, false) => out.iter_mut().zip(one).for_each(|(out, a)| *out = !(a ^ turned[0])),
            (false, true) => out.iter_mut().zip(two).for_each(|(out, b)| *out = !(b ^ turned[1])),
            (true, true) => {
                for x in 0..256 {
                    let (a, b) = (one[x] ^ turned[0], two[x] ^ turned[1]);
                    out[x] = !match logic { 0 => a | b, 1 => a & b, 2 => a ^ b, _ => !(a ^ b) };
                }
            }
        }
        Some(out)
    }
}

/// Where colours are put together, and how: 0xFFFF for yes.
struct Math {
    black: [u16; 256],
    there: [u16; 256],
    halved: [u16; 256],
    minus: bool,
}

impl Math {
    /// `None`: all colours stay as they are.
    fn new(regs: &Regs, windows: &Windows, screens: &[Screen; 2]) -> Option<Math> {
        let [how, which] = regs.math;
        let (black, never) = (how >> 6, how >> 4 & 3);
        if black == 0 && (never == 3 || which & 0x3F == 0) {
            return None;
        }
        let outside = windows.outside(regs, 5).unwrap_or([0xFF; 256]);
        // For each code: whether it is everywhere, and whether it is turned.
        let region = |code: u8| -> (u8, u8) {
            match code {
                0 => (0, 0),
                1 => (0xFF, 0),
                2 => (0xFF, 0xFF),
                _ => (0, 0xFF),
            }
        };
        let full = |is: bool| if is { 0xFFu8 } else { 0 };
        let wide = |mask: u8| mask as i8 as i16 as u16;
        let ((black, black_turned), (never, never_turned)) = (region(black), region(never));
        let (main, sub) = (&screens[0], &screens[1]);
        let (halves, always) = (full(which & 0x40 != 0), full(how & 2 == 0));
        let mut math = Math { black: [0; 256], there: [0; 256], halved: [0; 256], minus: which & 0x80 != 0 };
        for x in 0..256 {
            let is_black = outside[x] & black ^ black_turned;
            // Of the objects only those with the last four palettes.
            let plain = full(main.who[x] == 0x10) & full(main.pix[x] < 0xC0);
            let there = !(outside[x] & never ^ never_turned) & !plain & full(main.who[x] & which != 0);
            let halved = halves & !is_black & (always | full(sub.z[x] != 0));
            (math.black[x], math.there[x], math.halved[x]) = (wide(is_black), wide(there), wide(halved));
        }
        Some(math)
    }

    fn mix(&self, main: &mut [u16; 256], with: &[u16; 256]) {
        for x in 0..256 {
            let (a, b) = (main[x] & !self.black[x], with[x]);
            let mut new = 0;
            for shift in [0, 5, 10] {
                let (a, b) = (a >> shift & 31, b >> shift & 31);
                let all = if self.minus { a.saturating_sub(b) } else { a + b };
                let half = all >> 1;
                let all = if all > 31 { 31 } else { all };
                new |= (half & self.halved[x] | all & !self.halved[x]) << shift;
            }
            main[x] = new & self.there[x] | a & !self.there[x];
        }
    }
}
