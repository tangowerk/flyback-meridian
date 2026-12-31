//! Both picture chips as the processor sees them: their registers, the three memories behind them, and the counters. The picture itself is made in draw.rs, always up to the dot
//! that the beam has reached before something changes: so a change in the middle of a line is seen from there on.

use alloc::{boxed::Box, vec, vec::Vec};

use crate::state::kept;
use crate::{HEIGHT, WIDTH};

/// What the registers say, as far as the picture needs it.
#[derive(Clone, Debug, Default)]
pub struct Regs {
    pub display: u8,
    pub objects: u8,
    pub mode: u8,
    pub mosaic: u8,
    pub maps: [u8; 4],
    pub tiles: [u8; 2],
    pub x: [u16; 4],
    pub y: [u16; 4],
    pub m7sel: u8,
    /// A B C D
    pub matrix: [i16; 4],
    /// Where the turned ground is, and around what it turns: 13 bits with a sign.
    pub m7x: i16,
    pub m7y: i16,
    pub centre: [i16; 2],
    /// Windows: for which layers, their edges, how both go together.
    pub windows: [u8; 3],
    pub edges: [u8; 4],
    pub logic: [u8; 2],
    /// Main and sub screen, and where windows count.
    pub screens: [u8; 2],
    pub masked: [u8; 2],
    pub math: [u8; 2],
    pub fixed: u16,
    pub setini: u8,
}
kept!(Regs { display objects mode mosaic maps tiles x y m7sel matrix m7x m7y centre windows edges logic screens masked math fixed setini });

impl Regs {
    pub fn blank(&self) -> bool {
        self.display & 0x80 != 0
    }

    pub fn height(&self) -> u16 {
        if self.setini & 4 != 0 { 239 } else { 224 }
    }

    /// Lines of half the height, in two pictures.
    pub fn interlaced(&self) -> bool {
        self.setini & 1 != 0
    }

    /// 512 dots in a line.
    pub fn wide(&self) -> bool {
        matches!(self.mode & 7, 5 | 6) || self.setini & 8 != 0
    }
}

pub type Vram = [u8; 0x1_0000];

#[derive(Clone)]
pub struct Ppu {
    pub regs: Regs,
    pub vram: Box<Vram>,
    pub oam: [u8; 544],
    pub cgram: [u16; 256],
    pub pal: bool,
    // The way into the memories.
    vmain: u8,
    vaddr: u16,
    ahead: u16,
    oam_set: u16,
    oam_at: u16,
    oam_low: u8,
    pub first_object: u8,
    cg_at: u16,
    cg_low: u8,
    old_x: u8,
    old_scroll: u8,
    old_m7: u8,
    /// What the last read of each chip gave.
    bus: [u8; 2],
    // Counters as somebody wanted them.
    latched: [u16; 2],
    second: [bool; 2],
    new_latch: bool,
    // Where the beam is.
    pub line: u16,
    pub drawn: u16,
    pub second_field: bool,
    /// Lines left in this row of blocks, and where it began.
    blocks_left: u8,
    pub block_line: u16,
    pub too_many: [bool; 2],
    /// 512 dots in each line, or 256 in its left half: `wide` tells. Colours as 0x00RRGGBB.
    pub frame: Vec<u32>,
    pub wide: [bool; HEIGHT],
    /// Which picture of two this one is, if they are interlaced, and how high it is.
    pub shown: (bool, bool, u16),
    pub(crate) work: Box<crate::draw::Work>,
    /// Somebody wants to see it.
    pub wanted: bool,
}
kept!(Ppu {
    regs vram oam cgram pal vmain vaddr ahead oam_set oam_at oam_low first_object cg_at cg_low old_x old_scroll old_m7 bus latched second new_latch line drawn second_field blocks_left
    block_line too_many; frame wide shown work wanted
});

/// 13 bits with a sign.
fn thirteen(n: u16) -> i16 {
    (n << 3) as i16 >> 3
}

impl Ppu {
    pub fn new(pal: bool) -> Ppu {
        Ppu {
            regs: Regs { display: 0x80, ..Regs::default() },
            vram: vec![0; 0x1_0000].into_boxed_slice().try_into().unwrap_or_else(|_| Box::new([0; 0x1_0000])),
            oam: [0; 544],
            cgram: [0; 256],
            pal,
            vmain: 0,
            vaddr: 0,
            ahead: 0,
            oam_set: 0,
            oam_at: 0,
            oam_low: 0,
            first_object: 0,
            cg_at: 0,
            cg_low: 0,
            old_x: 0,
            old_scroll: 0,
            old_m7: 0,
            bus: [0; 2],
            latched: [0; 2],
            second: [false; 2],
            new_latch: false,
            line: 0,
            drawn: 0,
            second_field: false,
            blocks_left: 0,
            block_line: 1,
            too_many: [false; 2],
            frame: vec![0; WIDTH * HEIGHT],
            wide: [false; HEIGHT],
            shown: (false, false, 224),
            work: Box::default(),
            wanted: true,
        }
    }

    /// The button was pressed: the memories stay.
    pub fn reset(&mut self) {
        self.regs = Regs { display: 0x80, ..Regs::default() };
        (self.vmain, self.line, self.drawn, self.second_field) = (0, 0, 0, false);
    }

    pub fn in_picture(&self) -> bool {
        self.line >= 1 && self.line <= self.regs.height()
    }

    /// Draws up to where the beam is so many clocks after the line began.
    #[inline]
    pub fn sync(&mut self, clocks: u32) {
        let x = (clocks.saturating_sub(88) / 4).min(256) as u16;
        if x > self.drawn && self.in_picture() {
            if self.wanted {
                self.draw(self.drawn as usize, x as usize);
            }
            self.drawn = x;
        }
    }

    /// The beam goes back to the left.
    pub fn begin_line(&mut self, line: u16) {
        self.sync(u32::MAX);
        (self.line, self.drawn) = (line, 0);
        if line == 0 {
            self.too_many = [false; 2];
            self.blocks_left = 0;
        } else if self.in_picture() {
            if self.blocks_left == 0 {
                (self.block_line, self.blocks_left) = (line, (self.regs.mosaic >> 4) + 1);
            }
            self.blocks_left -= 1;
            self.find_objects();
        }
    }

    /// The last line is drawn.
    pub fn end_picture(&mut self) {
        self.shown = (self.regs.interlaced(), self.second_field, self.regs.height());
        // Lines that aren't there are black.
        let (above, all) = if self.shown.2 == 224 { (8, 232) } else { (0, 239) };
        for y in (0..above).chain(all..HEIGHT) {
            self.wide[y] = false;
            self.frame[y * WIDTH..][..WIDTH].fill(0);
        }
    }

    /// The address that was set last comes back, unless the picture is off.
    pub fn oam_reset(&mut self) {
        if !self.regs.blank() {
            self.set_oam();
        }
    }

    fn set_oam(&mut self) {
        self.oam_at = (self.oam_set & 0x1FF) << 1;
        self.first_object = if self.oam_set & 0x8000 != 0 { (self.oam_set >> 1) as u8 & 0x7F } else { 0 };
    }

    fn oam_place(&self) -> usize {
        let at = self.oam_at as usize & 0x3FF;
        if at < 512 { at } else { 512 | at & 31 }
    }

    /// Whether the picture chips leave the memory alone.
    fn free(&self) -> bool {
        self.regs.blank() || !self.in_picture()
    }

    fn vram_place(&self) -> usize {
        let a = self.vaddr;
        let a = match self.vmain >> 2 & 3 {
            0 => a,
            1 => a & 0xFF00 | (a & 0x1F) << 3 | a >> 5 & 7,
            2 => a & 0xFE00 | (a & 0x3F) << 3 | a >> 6 & 7,
            _ => a & 0xFC00 | (a & 0x7F) << 3 | a >> 7 & 7,
        };
        (a as usize & 0x7FFF) * 2
    }

    fn fetch_ahead(&mut self) {
        let at = self.vram_place();
        self.ahead = if self.free() { u16::from_le_bytes([self.vram[at], self.vram[at + 1]]) } else { 0 };
    }

    fn next_word(&mut self, high: bool) {
        if (self.vmain & 0x80 != 0) == high {
            self.vaddr = self.vaddr.wrapping_add([1, 32, 128, 128][self.vmain as usize & 3]);
        }
    }

    /// Somebody looks at the counters: `dot` and the line.
    pub fn latch(&mut self, dot: u16) {
        (self.latched, self.new_latch) = ([dot, self.line], true);
    }

    fn product(&self) -> i32 {
        self.regs.matrix[0] as i32 * (self.regs.matrix[1] >> 8) as i32
    }

    /// `open` is what is still on the console's bus.
    pub fn read(&mut self, at: u8, open: u8) -> u8 {
        let second = match at {
            0x34..=0x36 => {
                self.bus[0] = (self.product() >> (8 * (at - 0x34))) as u8;
                false
            }
            0x38 => {
                self.bus[0] = self.oam[self.oam_place()];
                self.oam_at = self.oam_at.wrapping_add(1) & 0x3FF;
                false
            }
            0x39 | 0x3A => {
                let high = at == 0x3A;
                self.bus[0] = self.ahead.to_le_bytes()[high as usize];
                if (self.vmain & 0x80 != 0) == high {
                    self.fetch_ahead();
                    self.next_word(high);
                }
                false
            }
            0x3B => {
                let colour = self.cgram[(self.cg_at >> 1) as usize & 255];
                self.bus[1] = if self.cg_at & 1 == 0 { colour as u8 } else { (colour >> 8) as u8 & 0x7F | self.bus[1] & 0x80 };
                self.cg_at = self.cg_at.wrapping_add(1) & 0x1FF;
                true
            }
            0x3C | 0x3D => {
                let n = at as usize - 0x3C;
                self.bus[1] = if self.second[n] { (self.latched[n] >> 8) as u8 & 1 | self.bus[1] & 0xFE } else { self.latched[n] as u8 };
                self.second[n] = !self.second[n];
                true
            }
            0x3E => {
                self.bus[0] = (self.too_many[1] as u8) << 7 | (self.too_many[0] as u8) << 6 | self.bus[0] & 0x10 | 1;
                false
            }
            0x3F => {
                self.bus[1] = (self.second_field as u8) << 7 | (self.new_latch as u8) << 6 | self.bus[1] & 0x20 | (self.pal as u8) << 4 | 3;
                (self.second, self.new_latch) = ([false; 2], false);
                true
            }
            // Written only: what one of the chips has read last, or nothing.
            0x04..=0x06 | 0x08..=0x0A | 0x14..=0x16 | 0x18..=0x1A | 0x24..=0x26 | 0x28..=0x2A => false,
            _ => return open,
        };
        self.bus[second as usize]
    }

    pub fn write(&mut self, at: u8, value: u8) {
        let regs = &mut self.regs;
        match at {
            0x00 => {
                let was = regs.blank();
                regs.display = value;
                // In the first line without a picture this counts as its end.
                if was && !regs.blank() && self.line == self.regs.height() + 1 {
                    self.set_oam();
                }
            }
            0x01 => regs.objects = value,
            0x02 => {
                self.oam_set = self.oam_set & 0xFF00 | value as u16;
                self.set_oam();
            }
            0x03 => {
                self.oam_set = self.oam_set & 0xFF | (value as u16) << 8;
                self.set_oam();
            }
            0x04 => {
                let at = self.oam_place();
                if at >= 512 {
                    self.oam[at] = value;
                } else if at & 1 != 0 {
                    (self.oam[at - 1], self.oam[at]) = (self.oam_low, value);
                }
                if at & 1 == 0 {
                    self.oam_low = value;
                }
                self.oam_at = self.oam_at.wrapping_add(1) & 0x3FF;
            }
            0x05 => regs.mode = value,
            0x06 => regs.mosaic = value,
            0x07..=0x0A => regs.maps[at as usize - 7] = value,
            0x0B | 0x0C => regs.tiles[at as usize - 0x0B] = value,
            0x0D..=0x14 => {
                let n = (at as usize - 0x0D) / 2;
                if at & 1 != 0 {
                    regs.x[n] = ((value as u16) << 8 | (self.old_scroll & !7) as u16 | (self.old_x & 7) as u16) & 0x3FF;
                    self.old_x = value;
                } else {
                    regs.y[n] = ((value as u16) << 8 | self.old_scroll as u16) & 0x3FF;
                }
                self.old_scroll = value;
                // The first two are also those of the turned ground, which remembers for itself.
                if n == 0 {
                    let both = thirteen((value as u16) << 8 | self.old_m7 as u16);
                    self.old_m7 = value;
                    if at & 1 != 0 { regs.m7x = both } else { regs.m7y = both }
                }
            }
            0x15 => self.vmain = value,
            0x16 | 0x17 => {
                self.vaddr = if at == 0x16 { self.vaddr & 0xFF00 | value as u16 } else { self.vaddr & 0xFF | (value as u16) << 8 };
                self.fetch_ahead();
            }
            0x18 | 0x19 => {
                let high = at == 0x19;
                if self.free() {
                    let at = self.vram_place() + high as usize;
                    self.vram[at] = value;
                }
                self.next_word(high);
            }
            0x1A => regs.m7sel = value,
            0x1B..=0x20 => {
                let both = (value as u16) << 8 | self.old_m7 as u16;
                self.old_m7 = value;
                match at {
                    0x1F | 0x20 => regs.centre[at as usize - 0x1F] = thirteen(both),
                    _ => regs.matrix[at as usize - 0x1B] = both as i16,
                }
            }
            0x21 => self.cg_at = (value as u16) << 1,
            0x22 => {
                if self.cg_at & 1 == 0 {
                    self.cg_low = value;
                } else {
                    self.cgram[(self.cg_at >> 1) as usize & 255] = u16::from_le_bytes([self.cg_low, value & 0x7F]);
                }
                self.cg_at = self.cg_at.wrapping_add(1) & 0x1FF;
            }
            0x23..=0x25 => regs.windows[at as usize - 0x23] = value,
            0x26..=0x29 => regs.edges[at as usize - 0x26] = value,
            0x2A | 0x2B => regs.logic[at as usize - 0x2A] = value,
            0x2C | 0x2D => regs.screens[at as usize - 0x2C] = value & 0x1F,
            0x2E | 0x2F => regs.masked[at as usize - 0x2E] = value & 0x1F,
            0x30 | 0x31 => regs.math[at as usize - 0x30] = value,
            0x32 => {
                let new = (value & 31) as u16;
                for n in 0..3 {
                    if value >> (5 + n) & 1 != 0 {
                        regs.fixed = regs.fixed & !(31 << (5 * n)) | new << (5 * n);
                    }
                }
            }
            0x33 => regs.setini = value,
            _ => {}
        }
    }

    /// Nothing in a state may lead outside.
    pub fn is_sound(&self) -> bool {
        self.line < 320 && self.drawn <= 256 && self.oam_at < 0x400 && self.first_object < 128 && self.cg_at < 0x200 && self.blocks_left <= 16 && self.block_line < 320
    }
}
