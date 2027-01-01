//! The picture: both planes column by column, and what of them and the sprites is seen.

use super::{HEIGHT, LEFT, Lace, Vdp, WIDTH};

/// Eight dots as eight bytes, the leftmost first, with palette and priority of an entry, whose bit 11 turns them round.
#[inline(always)]
pub(crate) fn spread(dots: u32, what: u16) -> u64 {
    let mut x = dots.swap_bytes() as u64;
    x = (x | x << 16) & 0x0000_FFFF_0000_FFFF;
    x = (x | x << 8) & 0x00FF_00FF_00FF_00FF;
    x = x >> 4 & 0x000F_000F_000F_000F | (x & 0x000F_000F_000F_000F) << 8;
    if what & 0x800 != 0 {
        x = x.swap_bytes();
    }
    x | ((what as u64 >> 13) * 0x1010_1010_1010_1010)
}

/// All bits of each byte whose dot isn't transparent.
#[inline(always)]
pub(crate) fn opaque(dots: u64) -> u64 {
    let any = ((dots & 0x0F0F_0F0F_0F0F_0F0F) + 0x0F0F_0F0F_0F0F_0F0F) >> 4 & 0x0101_0101_0101_0101;
    any * 0xFF
}

/// What is in front of what: sprites before plane A before plane B, and those with priority before all others. Here as a number for each dot, 0 for a transparent one.
#[inline(always)]
fn rank(dot: u8, base: u8) -> u8 {
    if dot & 15 != 0 { base + 3 * (dot >> 6 & 1) } else { 0 }
}

/// Which colour each dot has. Written so that the compiler does sixteen at once.
fn mix(a: &[u8], b: &[u8], s: &[u8], back: u8, out: &mut [u8]) {
    for (((out, a), b), s) in out.iter_mut().zip(a).zip(b).zip(s) {
        let (ra, rb, rs) = (rank(*a, 2), rank(*b, 1), rank(*s, 3));
        let (mut v, mut r) = (back, 0);
        if rb > r { (v, r) = (*b, rb) }
        if ra > r { (v, r) = (*a, ra) }
        if rs > r { v = *s }
        *out = v & 0x3F;
    }
}

/// The same with shadow and highlight: 64 more for a dark colour, 128 for a bright one.
fn mix_shaded(a: &[u8], b: &[u8], s: &[u8], back: u8, out: &mut [u8]) {
    for (((out, a), b), s) in out.iter_mut().zip(a).zip(b).zip(s) {
        let (a, b, s) = (*a, *b, *s);
        let (ra, rb, rs) = (rank(a, 2), rank(b, 1), rank(s, 3));
        let (mut v, mut r) = (back, 0);
        if rb > r { (v, r) = (b, rb) }
        if ra > r { (v, r) = (a, ra) }
        let (top, low, colour) = (rs > r, (a | b) & 0x40 == 0, s & 0x3F);
        // Where no plane has priority it is dark, also where both are transparent.
        let mut shade = if low { 0x40 } else { 0 };
        if top {
            // Two colours aren't seen themselves, they make what is behind them brighter or dark. And the same number in the other palettes is never dark.
            if colour == 0x3E {
                shade = if low { 0 } else { 0x80 };
            } else if colour == 0x3F {
                shade = 0x40;
            } else {
                v = s;
                if s & 0x40 != 0 || s & 15 == 14 { shade = 0 }
            }
        }
        *out = v & 0x3F | shade;
    }
}

impl Vdp {
    /// The line of the frame that is under way, if it has one.
    #[inline]
    pub(crate) fn seen(&self) -> Option<usize> {
        // PAL: 32 lines above 224, 24 above 240. NTSC has room for 8.
        let rows = if self.pal { HEIGHT } else { 240 };
        let above = (rows - self.height() as usize) / 2;
        let line = self.line as usize + above;
        let lines = self.lines() as usize;
        let row = if line >= lines { line - lines } else { line };
        (row < rows).then_some(row)
    }

    /// The slot for how far this line is scrolled.
    pub(crate) fn begin(&mut self) {
        (self.fetched, self.shown) = (21, -(LEFT as i16));
        if let Some(row) = self.seen() {
            self.wides[row] = self.wide;
        }
        let Some(row) = self.row(self.line).filter(|r| *r >= 0) else { return };
        self.fetched = 0;
        // Programs write the next line's value while a line is under way: this one keeps its own.
        self.down = [self.vsram[0], self.vsram[1]];
        if self.is_on() {
            let row = match self.regs[11] & 3 {
                0 => 0,
                1 => row as usize & 7,
                2 => row as usize & 0xF8,
                _ => row as usize,
            };
            let at = ((self.regs[13] as usize & 0x3F) << 10) + 4 * row;
            self.scroll = [self.word(at), self.word(at + 2)];
        }
    }

    /// Fetches the columns whose time has come before this slot.
    #[inline]
    pub(crate) fn fetch(&mut self, slot: u16) {
        let columns = self.kind().columns as u8 + 1;
        let to = ((slot + 2) / 8).min(columns as u16) as u8;
        if self.fetched < to {
            self.fetch_to(to);
        }
    }

    #[inline(never)]
    fn fetch_to(&mut self, to: u8) {
        let from = core::mem::replace(&mut self.fetched, to);
        if !self.is_on() {
            self.planes.iter_mut().for_each(|p| p[16 * from as usize..16 * to as usize + 16].fill(0));
            return;
        }
        let (columns, line) = (self.kind().columns, self.line as usize);
        // Cells across and down. There are only so many entries: what would need more goes round earlier.
        let wide = [32, 64, 32, 128][self.regs[16] as usize & 3];
        let tall = match (self.regs[16] & 3, self.regs[16] >> 4 & 3) {
            (2, _) => 1,
            (3, _) | (_, 0) => 32,
            (1, _) | (0, 1 | 2) => 64,
            _ => 128,
        };
        let pages = [(self.regs[2] as usize & 0x38) << 10, (self.regs[4] as usize & 7) << 13];
        // The window: from an edge to a column, and all across from an edge to a line.
        let (across, down) = (self.regs[17], self.regs[18]);
        let middle = (across as usize & 31).min(columns);
        let window = if (line >> 3 >= down as usize & 31) == (down & 0x80 != 0) {
            0..columns
        } else if across & 0x80 != 0 {
            middle..columns
        } else {
            0..middle
        };
        for column in from as usize..to as usize {
            // The first one is to the left of the picture, as far as it is scrolled in.
            self.plane(1, column, column, (pages[1], wide, tall));
            let inside = column > 0 && window.contains(&(column - 1));
            if !inside {
                self.plane(0, column, column, (pages[0], wide, tall));
                continue;
            }
            // To the right of a window the plane has no column that it could be scrolled in from: the next one is there instead.
            if !window.contains(&column) {
                self.plane(0, column, column + 1, (pages[0], wide, tall));
            }
            self.window(column - 1);
        }
    }

    /// One row of an entry: its dots.
    #[inline(always)]
    fn tile(&self, entry: u16, row: usize, double: bool) -> u64 {
        let down = entry & 0x1000 != 0;
        let at = if double { (entry as usize & 0x3FF) << 6 | (if down { row ^ 15 } else { row }) << 2 } else { (entry as usize & 0x7FF) << 5 | (if down { row ^ 7 } else { row }) << 2 };
        spread(self.dots(at), entry)
    }

    /// Two cells of a plane to the place of this column; `what`: which column would be there.
    #[inline(always)]
    fn plane(&mut self, n: usize, place: usize, what: usize, (page, wide, tall): (usize, usize, usize)) {
        let scroll = self.scroll[n] as usize;
        let double = self.lace() == Lace::Double;
        let down = if self.regs[11] & 4 == 0 {
            self.down[n]
        } else if place > 0 {
            self.vsram[(2 * (place - 1) + n) % 40]
        } else if self.wide {
            // The column beside the picture has no entry: both lines are read at once.
            self.vsram[38] & self.vsram[39]
        } else {
            0
        } as usize;
        let line = self.line as usize;
        let (row, shift) = if double { (2 * line + self.second as usize + down, 4) } else { (line + down, 3) };
        let cell = (row >> shift) & (tall - 1);
        // From the left edge of the picture, in columns.
        let across = (2 * (what + 63) - 2 * (scroll >> 4 & 63)) & (wide - 1);
        let at = page + 2 * (cell * wide + across);
        let (one, two) = (self.word(at), self.word(at + 2));
        let row = row & ((1 << shift) - 1);
        let dots = [self.tile(one, row, double), self.tile(two, row, double)];
        let to = 16 * place + (scroll & 15);
        if let Some(line) = self.planes[n].get_mut(to..to + 16) {
            line[..8].copy_from_slice(&dots[0].to_le_bytes());
            line[8..].copy_from_slice(&dots[1].to_le_bytes());
        }
    }

    fn window(&mut self, column: usize) {
        let double = self.lace() == Lace::Double;
        let (row, shift) = if double { (2 * self.line as usize + self.second as usize, 4) } else { (self.line as usize, 3) };
        let (page, wide) = if self.wide { ((self.regs[3] as usize & 0x3C) << 10, 64) } else { ((self.regs[3] as usize & 0x3E) << 10, 32) };
        let at = page + 2 * ((row >> shift) * wide + 2 * column);
        let (one, two) = (self.word(at), self.word(at + 2));
        let row = row & ((1 << shift) - 1);
        let dots = [self.tile(one, row, double), self.tile(two, row, double)];
        let to = 16 * column + 16;
        if let Some(line) = self.planes[0].get_mut(to..to + 16) {
            line[..8].copy_from_slice(&dots[0].to_le_bytes());
            line[8..].copy_from_slice(&dots[1].to_le_bytes());
        }
    }

    /// Makes the dots up to this one, which isn't among them.
    pub(crate) fn show(&mut self, to: i32) {
        let to = to.clamp(-(LEFT as i32), (WIDTH - LEFT) as i32) as i16;
        if to <= self.shown {
            return;
        }
        let from = core::mem::replace(&mut self.shown, to) as i32;
        let to = to as i32;
        let back = self.regs[7] & 0x3F;
        let width = 16 * self.kind().columns as i32;
        let is_line = self.row(self.line).is_some_and(|r| r >= 0);
        if is_line && to > 0 {
            // All of it is there by now.
            self.fetch(210);
        }
        let Some(row) = self.seen() else {
            if is_line && to >= width {
                self.sprites.line.fill(0);
            }
            return;
        };
        let (left, right) = (from.max(0), to.min(width));
        let mut dots = [back; WIDTH];
        if is_line && self.is_on() && self.regs[1] & 4 != 0 && left < right {
            let (left, right) = (left as usize, right as usize);
            let [a, b] = self.planes.each_ref().map(|p| &p[16 + left..16 + right]);
            let (s, out) = (&self.sprites.line[128 + left..128 + right], &mut dots[LEFT + left..LEFT + right]);
            if self.regs[12] & 8 != 0 { mix_shaded(a, b, s, back, out) } else { mix(a, b, s, back, out) }
            if self.regs[0] & 0x20 != 0 && left < 8 {
                dots[LEFT + left..LEFT + right.min(8)].fill(back);
            }
        }
        if is_line && to >= width && from < width {
            self.sprites.line.fill(0);
        }
        let range = (from + LEFT as i32) as usize..(to + LEFT as i32) as usize;
        let out = &mut self.frame[row * WIDTH..][range.clone()];
        for (out, dot) in out.iter_mut().zip(&dots[range]) {
            *out = self.colours[*dot as usize % 192];
        }
    }

    /// One dot that is none of the picture.
    pub(crate) fn show_dot(&mut self, dot: i32, colour: u32) {
        let Some(row) = self.seen() else { return };
        if dot == self.shown as i32 && dot < (WIDTH - LEFT) as i32 {
            self.frame[row * WIDTH + (dot + LEFT as i32) as usize] = colour;
            self.shown += 1;
        }
    }
}
