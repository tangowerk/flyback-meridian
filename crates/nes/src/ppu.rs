//! The picture unit, dot by dot: 341 of them in a line, three in a cycle of the processor (3.2 with PAL). It only runs when somebody could see
//! where it is ([`Ppu::next`]): then all that is missing is done in one go, whole tiles where nothing disturbs, single dots elsewhere.

use alloc::{vec, vec::Vec};

use crate::cart::Cart;
use crate::state::{Keep, Keeper};
use crate::{HEIGHT, WIDTH};

const DOTS: u16 = 341;
/// Lines with a picture.
const LINES: u16 = 240;
/// Pictures until a bit that nobody drives has become 0: about 600 ms.
const DECAY: u32 = 36;

// Bits of the control register.
const DOWN: u8 = 0x04;
const SPRITES_AT: u8 = 0x08;
const TILES_AT: u8 = 0x10;
const TALL: u8 = 0x20;
const NMI: u8 = 0x80;
// And of the mask.
const GREY: u8 = 0x01;
const TILES_LEFT: u8 = 0x02;
const SPRITES_LEFT: u8 = 0x04;
const TILES: u8 = 0x08;
const SPRITES: u8 = 0x10;

// Of a sprite's pixel in the line that is made ready, beside its colour.
const BEHIND: u8 = 0x20;
const ZERO: u8 = 0x40;

/// Eight pixels of a plane, a nibble each, the left one on top.
const SPREAD: [u32; 256] = {
    let mut all = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut bit = 0;
        while bit < 8 {
            all[i] |= ((i as u32 >> bit) & 1) << (4 * bit);
            bit += 1;
        }
        i += 1;
    }
    all
};

#[derive(Clone)]
pub struct Ppu {
    /// Up to here it has run, in master clocks, and how many of these a dot takes.
    pub time: u64,
    pub div: u32,
    /// The next dot.
    pub dot: u16,
    pub line: u16,
    /// The line in which the pause begins, and the last one, before the picture.
    pause: u16,
    last: u16,
    /// Every other picture is a dot shorter.
    skips: bool,
    odd: bool,
    /// Dots since it was switched on.
    dots: u64,
    /// Pictures that are complete.
    pub pictures: u32,

    pub ctrl: u8,
    pub mask: u8,
    vblank: bool,
    hit: bool,
    over: bool,
    /// The line to the processor.
    pub nmi: bool,
    /// The flag won't be set this time: it was read just before.
    missed: bool,
    /// The address in use, the one being set, the fine scroll, and which half comes next.
    pub v: u16,
    pub t: u16,
    pub x: u8,
    w: bool,
    /// Dots until `t` gets into `v`; 0: not.
    v_in: u8,
    /// Whether it draws and fetches, which follows the mask some dots later.
    on: bool,
    on_in: u8,
    buffer: u8,
    /// What was last on its data lines, and in which picture each bit was driven.
    open: u8,
    driven: [u32; 8],

    pub oam: [u8; 256],
    pub oam_addr: u8,
    second: [u8; 32],
    /// Sprites in `second`, and whether the first one is the first of all.
    found: u8,
    first: bool,
    /// The dot of this line in which there is one too many; 0: none.
    over_at: u16,
    pub palette: [u8; 32],

    /// Sixteen pixels, a nibble each, and the parts of the tile that is being fetched.
    bg: u64,
    tile: u8,
    attr: u8,
    low: u8,
    /// The sprites of the next line.
    row: [u8; WIDTH + 8],
    drawn: bool,

    // Not part of the machine.
    /// More than eight sprites in a line are drawn.
    pub all_sprites: bool,
    /// What the colours look like with the mask: 6 bits of colour, 3 of emphasis.
    shown: [u16; 32],
    /// The picture, in the same way.
    pub frame: Vec<u16>,
}

impl Keep for Ppu {
    fn keep(&mut self, k: &mut Keeper) {
        let Self {
            time, div: _, dot, line, pause: _, last, skips: _, odd, dots, pictures, ctrl, mask, vblank, hit, over, nmi, missed, v, t, x, w, v_in, on, on_in, buffer, open, driven,
            oam, oam_addr, second, found, first, over_at, palette, bg, tile, attr, low, row, drawn, all_sprites: _, shown: _, frame: _,
        } = self;
        macro_rules! all { ($($f:ident)*) => { $($f.keep(k);)* } }
        all!(time dot line odd dots pictures ctrl mask vblank hit over nmi missed v t x w v_in on on_in buffer open driven oam_addr found first over_at bg tile attr low drawn);
        [&mut oam[..], second, palette, row].into_iter().for_each(|b| k.bytes(b));
        k.refuse_if(*dot >= DOTS || *line > *last || *x > 7 || *found > 8 || *v_in > 8 || *on_in > 8 || *time > 1 << 60);
        self.show();
    }
}

impl Ppu {
    pub fn new(div: u32, pause: u16, last: u16, skips: bool) -> Self {
        let mut new = Self {
            time: 0, div, dot: 0, line: 0, pause, last, skips, odd: false, dots: 0, pictures: 0, ctrl: 0, mask: 0, vblank: false, hit: false, over: false, nmi: false, missed: false,
            v: 0, t: 0, x: 0, w: false, v_in: 0, on: false, on_in: 0, buffer: 0, open: 0, driven: [0; 8], oam: [0; 256], oam_addr: 0, second: [0xFF; 32], found: 0, first: false, over_at: 0,
            palette: [0; 32], bg: 0, tile: 0, attr: 0, low: 0, row: [0; WIDTH + 8], drawn: false, all_sprites: false, shown: [0; 32], frame: vec![0x0F; WIDTH * HEIGHT],
        };
        // Black, until a program says something else.
        new.palette = [0x0F; 32];
        new.show();
        new
    }

    /// The button on the console.
    pub fn reset(&mut self) {
        (self.ctrl, self.mask, self.w, self.t, self.x, self.buffer, self.nmi) = (0, 0, false, 0, 0, 0, false);
        (self.on, self.on_in, self.v_in, self.odd) = (false, 0, 0, false);
        self.show();
    }

    /// From outside.
    pub fn set_background(&mut self, colour: u8) {
        (self.palette[0], self.palette[16]) = (colour & 0x3F, colour & 0x3F);
        self.show();
    }

    fn show(&mut self) {
        let (keep, more) = (if self.mask & GREY != 0 { 0x30 } else { 0x3F }, (self.mask as u16 >> 5) << 6);
        for (i, shown) in self.shown.iter_mut().enumerate() {
            let colour = self.palette[if i % 4 == 0 { 0 } else { i }];
            *shown = (colour & keep) as u16 | more;
        }
    }

    /// Whether it is in a line that is fetched, with drawing switched on.
    fn is_drawing(&self) -> bool {
        self.on && (self.line < LINES || self.line == self.last)
    }

    /// When it has to run again, in master clocks: something happens then that the processor may see without asking.
    pub fn next(&self, cart: &Cart) -> u64 {
        let at = self.line as u32 * DOTS as u32 + self.dot as u32;
        // After the dot in which the pause begins, and after the one in which it ends.
        let until = |line: u16| (line as u32 * DOTS as u32 + 2).wrapping_sub(at).cast_signed();
        let (begin, end) = (until(self.pause), until(self.last));
        let mut dots = if begin > 0 { begin } else if end > 0 { end } else { DOTS as i32 - self.dot as i32 };
        if cart.lines && self.is_drawing() {
            dots = dots.min(if self.dot <= 1 { 2 - self.dot as i32 } else { DOTS as i32 + 1 - self.dot as i32 });
        } else if cart.is_near() {
            dots = dots.min(self.until_rise(cart));
        } else if cart.quiet_lines() > 0 {
            dots = dots.min(cart.quiet_lines() as i32 * DOTS as i32);
        }
        self.time + dots.max(1) as u64 * self.div as u64
    }

    /// Dots until the cartridge may see the line A12 go up after a time in which it was down. Never too many.
    fn until_rise(&self, cart: &Cart) -> i32 {
        let end = DOTS as i32 - self.dot as i32;
        if !self.is_drawing() || self.v_in > 0 || self.on_in > 0 {
            return if self.is_drawing() || self.v_in > 0 || self.on_in > 0 { 1 } else { end };
        }
        let after = |dot: i32| dot + 1 - self.dot as i32;
        let (d, tall) = (self.dot as i32, self.ctrl & TALL != 0);
        // The fifth of the eight dots of a tile.
        let of_tile = after(d + (5 - d).rem_euclid(8));
        let long = cart.is_long_down(self.dots + of_tile as u64);
        match d {
            0..=256 if self.ctrl & TILES_AT != 0 && long => of_tile,
            0..=261 if tall || self.ctrl & SPRITES_AT != 0 => after(261),
            0..=320 if d > 261 && tall => of_tile,
            0..=325 if self.ctrl & TILES_AT != 0 => after(325),
            _ => end,
        }
    }

    // Registers.

    fn drive(&mut self, value: u8, bits: u8) {
        self.open = self.open & !bits | value & bits;
        (0..8).filter(|b| bits >> b & 1 != 0).for_each(|b| self.driven[b] = self.pictures);
    }

    pub fn read(&mut self, register: u16, cart: &mut Cart) -> u8 {
        match register & 7 {
            2 => {
                if self.line == self.pause && self.dot == 1 {
                    self.missed = true;
                }
                let status = (self.vblank as u8) << 7 | (self.hit as u8) << 6 | (self.over as u8) << 5;
                (self.vblank, self.nmi, self.w) = (false, false, false);
                self.drive(status, 0xE0);
            }
            4 => {
                let value = if self.is_drawing() { self.oam_in_line() } else { self.oam[self.oam_addr as usize] };
                self.drive(value, 0xFF);
            }
            7 => {
                let at = self.v & 0x3FFF;
                if at >= 0x3F00 {
                    let keep = if self.mask & GREY != 0 { 0x30 } else { 0x3F };
                    self.drive(self.palette[colour_at(at)] & keep, 0x3F);
                    self.buffer = cart.ppu_read(at & 0x2FFF);
                } else {
                    self.drive(self.buffer, 0xFF);
                    self.buffer = cart.ppu_read(at);
                }
                self.go_on(cart);
            }
            _ => {}
        }
        self.open
    }

    pub fn write(&mut self, register: u16, value: u8, cart: &mut Cart) {
        self.drive(value, 0xFF);
        match register & 7 {
            0 => {
                self.ctrl = value;
                self.t = self.t & !0x0C00 | (value as u16 & 3) << 10;
                self.nmi = self.vblank && value & NMI != 0;
                cart.sprites_are(value & TALL != 0);
            }
            1 => {
                self.mask = value;
                let on = value & (TILES | SPRITES) != 0;
                self.on_in = if on != self.on { 1 } else { 0 };
                self.show();
            }
            3 => self.oam_addr = value,
            4 => {
                if self.is_drawing() {
                    self.oam_addr = self.oam_addr.wrapping_add(4) & 0xFC;
                } else {
                    // Three bits of a sprite's third byte aren't there.
                    self.oam[self.oam_addr as usize] = if self.oam_addr & 3 == 2 { value & 0xE3 } else { value };
                    self.oam_addr = self.oam_addr.wrapping_add(1);
                }
            }
            5 => {
                if !self.w {
                    self.x = value & 7;
                    self.t = self.t & !0x001F | value as u16 >> 3;
                } else {
                    self.t = self.t & !0x73E0 | (value as u16 & 7) << 12 | (value as u16 & 0xF8) << 2;
                }
                self.w = !self.w;
            }
            6 => {
                if !self.w {
                    self.t = self.t & 0x00FF | (value as u16 & 0x3F) << 8;
                } else {
                    self.t = self.t & 0xFF00 | value as u16;
                    self.v_in = 3;
                }
                self.w = !self.w;
            }
            7 => {
                let at = self.v & 0x3FFF;
                if at >= 0x3F00 {
                    self.palette[colour_at(at)] = value & 0x3F;
                    if at & 3 == 0 {
                        // Seen in both places.
                        self.palette[colour_at(at) | 0x10] = value & 0x3F;
                    }
                    self.show();
                } else {
                    cart.ppu_write(at, value);
                }
                self.go_on(cart);
            }
            _ => {}
        }
    }

    /// The next address, after an access to the memory.
    fn go_on(&mut self, cart: &mut Cart) {
        if self.is_drawing() {
            self.across();
            self.down();
        } else {
            self.v = self.v.wrapping_add(if self.ctrl & DOWN != 0 { 32 } else { 1 }) & 0x7FFF;
            cart.a12(self.v & 0x1000 != 0, self.dots);
        }
    }

    fn across(&mut self) {
        if self.v & 0x1F == 0x1F { self.v ^= 0x041F } else { self.v += 1 }
    }

    fn down(&mut self) {
        if self.v & 0x7000 != 0x7000 {
            self.v += 0x1000;
            return;
        }
        self.v &= 0x0FFF;
        match self.v & 0x03E0 {
            0x03A0 => self.v ^= 0x0BA0,
            0x03E0 => self.v &= !0x03E0,
            _ => self.v += 0x20,
        }
    }

    // Time.

    pub fn run(&mut self, to: u64, cart: &mut Cart) {
        if to < self.time + self.div as u64 {
            return;
        }
        let mut n = (to - self.time) as u32 / self.div;
        self.time += n as u64 * self.div as u64;
        while n > 0 {
            let done = self.some(n, cart);
            self.dots += done as u64;
            n -= done;
        }
    }

    /// Up to `n` dots of one line; how many.
    fn some(&mut self, n: u32, cart: &mut Cart) -> u32 {
        let quiet = self.v_in == 0 && self.on_in == 0;
        if quiet && self.line >= LINES && self.line < self.last {
            // Nothing is fetched or drawn.
            if self.line == LINES && self.dot == 0 && cart.lines {
                cart.line(None);
            }
            let to = if self.line == self.pause && self.dot < 2 { 2 } else { DOTS };
            let done = n.min((to - self.dot) as u32) as u16;
            self.dot += done;
            if self.line == self.pause && self.dot == 2 && done > 0 && to == 2 {
                self.begin_pause();
            }
            self.wrap();
            return done as u32;
        }
        if quiet && n >= 8 && self.dot & 7 == 1 && self.dot != 337 {
            if self.on {
                if self.dot < 257 || self.dot > 320 { self.eight(cart) } else { self.sprite((self.dot as usize - 257) / 8, cart) }
                self.dot += 8;
                return 8;
            }
            if self.dot < 257 && self.line < LINES {
                let from = self.line as usize * WIDTH + self.dot as usize - 1;
                let colour = self.backdrop();
                self.frame[from..from + 8].fill(colour);
                self.dot += 8;
                return 8;
            }
        }
        if quiet && !self.on && self.dot >= 257 {
            let done = n.min((DOTS - self.dot) as u32);
            self.dot += done as u16;
            self.wrap();
            return done;
        }
        self.one(cart);
        1
    }

    fn begin_pause(&mut self) {
        self.pictures = self.pictures.wrapping_add(1);
        if !self.missed {
            self.vblank = true;
            self.nmi = self.ctrl & NMI != 0;
        }
        self.missed = false;
        for bit in 0..8 {
            if self.pictures.wrapping_sub(self.driven[bit]) > DECAY {
                self.open &= !(1 << bit);
            }
        }
    }

    fn wrap(&mut self) {
        if self.dot >= DOTS {
            self.dot = 0;
            self.line += 1;
            if self.line > self.last {
                self.line = 0;
                self.odd = !self.odd;
            }
        }
    }

    /// What is shown where nothing is drawn: the first colour, or the one that the address is at.
    fn backdrop(&self) -> u16 {
        if self.v & 0x3F00 != 0x3F00 || self.on {
            return self.shown[0];
        }
        let keep = if self.mask & GREY != 0 { 0x30 } else { 0x3F };
        (self.palette[colour_at(self.v)] & keep) as u16 | (self.mask as u16 >> 5) << 6
    }

    /// Any dot of any line.
    fn one(&mut self, cart: &mut Cart) {
        let d = self.dot;
        if self.line == self.pause && d == 1 {
            self.dot = 2;
            self.begin_pause();
            return self.late(cart);
        }
        let (seen, before) = (self.line < LINES, self.line == self.last);
        if before && d == 1 {
            (self.vblank, self.hit, self.over, self.nmi) = (false, false, false, false);
        }
        if self.on && (seen || before) {
            if d == 1 && cart.lines {
                cart.line(if before { None } else { Some(self.line) });
            }
            match d {
                1..=256 | 321..=336 => {
                    if d == 65 && seen {
                        self.evaluate();
                    }
                    if seen && d <= 256 {
                        self.pixel(d as usize - 1);
                    }
                    self.bg <<= 4;
                    self.fetch((d - 1) & 7, cart);
                    if d == 256 {
                        self.down();
                    }
                }
                257..=320 => {
                    if d == 257 {
                        self.begin_sprites();
                    }
                    self.oam_addr = 0;
                    self.sprite_dot((d as usize - 257) / 8, (d - 1) & 7, cart);
                    if before && (280..=304).contains(&d) {
                        self.v = self.v & !0x7BE0 | self.t & 0x7BE0;
                    }
                }
                337 | 339
                    if cart.watches => {
                        cart.a12(false, self.dots);
                    }
                _ => {}
            }
            if self.over_at != 0 && d >= self.over_at {
                (self.over, self.over_at) = (true, 0);
            }
            if before && d == 339 && self.odd && self.skips {
                self.dot += 1;
            }
        } else if seen && (1..=256).contains(&d) {
            self.frame[self.line as usize * WIDTH + d as usize - 1] = self.backdrop();
        }
        self.dot += 1;
        self.wrap();
        self.late(cart);
    }

    /// What was written some dots ago and arrives now.
    fn late(&mut self, cart: &mut Cart) {
        if self.v_in > 0 {
            self.v_in -= 1;
            if self.v_in == 0 {
                self.v = self.t;
                if !self.is_drawing() {
                    cart.a12(self.v & 0x1000 != 0, self.dots);
                }
            }
        }
        if self.on_in > 0 {
            self.on_in -= 1;
            if self.on_in == 0 {
                self.on = self.mask & (TILES | SPRITES) != 0;
                if !self.on {
                    // Its address is on the bus again.
                    cart.a12(self.v & 0x1000 != 0, self.dots);
                }
            }
        }
    }

    // Tiles.

    fn pattern(&self) -> u16 {
        (self.ctrl as u16 & TILES_AT as u16) << 8 | (self.tile as u16) << 4 | self.v >> 12
    }

    fn fetch_attr(&mut self, cart: &mut Cart) {
        let v = self.v;
        let byte = cart.attributes(0x23C0 | v & 0x0C00 | v >> 4 & 0x38 | v >> 2 & 7);
        self.attr = byte >> (v >> 4 & 4 | v & 2) & 3;
    }

    fn take(&mut self, high: u8) {
        self.bg |= (SPREAD[self.low as usize] | SPREAD[high as usize] << 1 | (self.attr as u32 * 0x4444_4444)) as u64;
    }

    /// One of the eight dots for a tile.
    fn fetch(&mut self, phase: u16, cart: &mut Cart) {
        match phase {
            0 if cart.watches => cart.a12(false, self.dots),
            1 => self.tile = cart.tile(self.v),
            3 => self.fetch_attr(cart),
            4 if cart.watches => cart.a12(self.ctrl & TILES_AT != 0, self.dots),
            5 => self.low = cart.pattern(self.pattern()),
            7 => {
                let high = cart.pattern(self.pattern() | 8);
                self.take(high);
                if cart.latches {
                    cart.fetched(self.pattern() | 8);
                }
                self.across();
            }
            _ => {}
        }
    }

    /// All of them, with the pixels.
    fn eight(&mut self, cart: &mut Cart) {
        let d = self.dot as usize;
        if d == 1 {
            if cart.lines {
                cart.line(if self.line == self.last { None } else { Some(self.line) });
            }
            if self.line == self.last {
                (self.vblank, self.hit, self.over, self.nmi) = (false, false, false, false);
            }
        }
        if d <= 256 && self.line < LINES {
            if d == 65 {
                self.evaluate();
            }
            self.pixels(d - 1);
            if self.over_at != 0 && d + 7 >= self.over_at as usize {
                (self.over, self.over_at) = (true, 0);
            }
        }
        self.bg <<= 32;
        if cart.watches {
            cart.a12(false, self.dots);
            cart.a12(self.ctrl & TILES_AT != 0, self.dots + 4);
        }
        self.tile = cart.tile(self.v);
        self.fetch_attr(cart);
        let at = self.pattern();
        let (low, high) = cart.planes(at);
        self.low = low;
        self.take(high);
        if cart.latches {
            cart.fetched(at | 8);
        }
        self.across();
        if d == 249 {
            self.down();
        }
    }

    // Pixels.

    /// Which colour of the 32, and whether the first sprite is on a tile here.
    #[inline(always)]
    fn mix(tile: u8, sprite: u8) -> (u8, bool) {
        let clear = tile & 3 == 0;
        if sprite != 0 && (clear || sprite & BEHIND == 0) {
            (sprite & 0x1F, sprite & ZERO != 0 && !clear)
        } else {
            (tile, sprite & ZERO != 0 && !clear)
        }
    }

    fn pixel(&mut self, x: usize) {
        let mut tile = (self.bg >> (60 - 4 * self.x as u32)) as u8 & 15;
        let mut sprite = self.row[x];
        if self.mask & TILES == 0 || x < 8 && self.mask & TILES_LEFT == 0 {
            tile = 0;
        }
        if self.mask & SPRITES == 0 || x < 8 && self.mask & SPRITES_LEFT == 0 {
            sprite = 0;
        }
        let (colour, hit) = Self::mix(tile, sprite);
        self.hit |= hit && x != 255;
        self.frame[self.line as usize * WIDTH + x] = self.shown[colour as usize];
    }

    fn pixels(&mut self, x: usize) {
        let mut tiles = (self.bg << (4 * self.x as u32) >> 32) as u32;
        if self.mask & TILES == 0 || x == 0 && self.mask & TILES_LEFT == 0 {
            tiles = 0;
        }
        let from = self.line as usize * WIDTH + x;
        let Some(out) = self.frame.get_mut(from..from + 8).and_then(|o| o.first_chunk_mut::<8>()) else { return };
        let sprites = if self.drawn { *self.row[x..x + 8].first_chunk::<8>().unwrap_or(&[0; 8]) } else { [0; 8] };
        if u64::from_ne_bytes(sprites) == 0 || self.mask & SPRITES == 0 || x == 0 && self.mask & SPRITES_LEFT == 0 {
            for (i, out) in out.iter_mut().enumerate() {
                *out = self.shown[(tiles >> (28 - 4 * i)) as usize & 15];
            }
            return;
        }
        for (i, out) in out.iter_mut().enumerate() {
            let (colour, hit) = Self::mix((tiles >> (28 - 4 * i)) as u8 & 15, sprites[i]);
            self.hit |= hit && x + i != 255;
            *out = self.shown[colour as usize & 31];
        }
    }

    // Sprites.

    fn tall(&self) -> u16 {
        if self.ctrl & TALL != 0 { 16 } else { 8 }
    }

    /// Looks for the sprites of the next line: those that are in this one with their number, as it is one less.
    fn evaluate(&mut self) {
        let tall = self.tall();
        let (line, oam) = (self.line, &self.oam);
        let is_in = |y: u8| line.wrapping_sub(y as u16) < tall;
        self.over_at = 0;
        if self.oam_addr == 0 && (0..64).filter(|n| is_in(oam[n * 4])).count() < 8 {
            // The simple case: there is room for all, and nothing goes wrong.
            let mut found = 0;
            for n in (0..64).filter(|n| is_in(oam[n * 4])) {
                self.second[found * 4..found * 4 + 4].copy_from_slice(&oam[n * 4..n * 4 + 4]);
                found += 1;
            }
            self.second[found * 4..].fill(0xFF);
            (self.found, self.first) = (found as u8, is_in(oam[0]));
            return;
        }
        let mut look = Look::new(self.oam_addr);
        self.second = [0xFF; 32];
        for dot in 65..=256 {
            look.dot(dot, oam, &mut self.second, is_in);
        }
        (self.found, self.first, self.over_at) = ((look.to / 4) as u8, look.first, look.over_at);
    }

    /// What is read from the sprites' memory while it is in use.
    fn oam_in_line(&mut self) -> u8 {
        match self.dot {
            0..=64 => 0xFF,
            65..=256 => {
                let (tall, line) = (self.tall(), self.line);
                let (mut look, mut second) = (Look::new(self.oam_addr), [0xFF; 32]);
                (65..self.dot).for_each(|dot| look.dot(dot, &self.oam, &mut second, |y| line.wrapping_sub(y as u16) < tall));
                look.byte
            }
            257..=320 => {
                let (n, phase) = ((self.dot as usize - 257) / 8, (self.dot as usize - 257) % 8);
                self.second[n * 4 + phase.min(3)]
            }
            _ => self.second[0],
        }
    }

    fn begin_sprites(&mut self) {
        if self.drawn {
            self.row = [0; WIDTH + 8];
            self.drawn = false;
        }
        if self.line == self.last {
            self.found = 0;
        }
        self.v = self.v & !0x041F | self.t & 0x041F;
    }

    /// Where the pattern of a sprite is for the next line.
    fn sprite_at(&self, [y, tile, attr, _]: [u8; 4]) -> u16 {
        let tall = self.tall();
        let mut row = self.line.wrapping_sub(y as u16) & (tall - 1);
        if attr & 0x80 != 0 {
            row = tall - 1 - row;
        }
        if tall == 16 {
            (tile as u16 & 1) << 12 | (tile as u16 & 0xFE) << 4 | (row & 8) << 1 | row & 7
        } else {
            (self.ctrl as u16 & SPRITES_AT as u16) << 9 | (tile as u16) << 4 | row
        }
    }

    fn found(&self, n: usize) -> [u8; 4] {
        if n < self.found as usize { [0, 1, 2, 3].map(|i| self.second[(n * 4 + i) & 31]) } else { [self.line as u8, 0xFF, 0xFF, 0xFF] }
    }

    fn sprite_dot(&mut self, n: usize, phase: u16, cart: &mut Cart) {
        let sprite = self.found(n);
        let at = self.sprite_at(sprite);
        match phase {
            0 if cart.watches => cart.a12(false, self.dots),
            4 if cart.watches => cart.a12(at & 0x1000 != 0, self.dots),
            5 => self.low = cart.sprite_pattern(at),
            7 => {
                let high = cart.sprite_pattern(at | 8);
                if cart.latches {
                    cart.fetched(at | 8);
                }
                if n < self.found as usize {
                    self.draw(sprite, self.low, high, n == 0 && self.first);
                }
                if n == 7 && self.all_sprites {
                    self.draw_more(cart);
                }
            }
            _ => {}
        }
    }

    /// The eight dots of one.
    fn sprite(&mut self, n: usize, cart: &mut Cart) {
        if n == 0 {
            self.begin_sprites();
        }
        self.oam_addr = 0;
        if n < self.found as usize || cart.watches || cart.latches {
            let sprite = self.found(n);
            let at = self.sprite_at(sprite);
            if cart.watches {
                cart.a12(false, self.dots);
                cart.a12(at & 0x1000 != 0, self.dots + 4);
            }
            let (low, high) = cart.sprite_planes(at);
            if cart.latches {
                cart.fetched(at | 8);
            }
            if n < self.found as usize {
                self.draw(sprite, low, high, n == 0 && self.first);
            }
        }
        if n == 7 && self.all_sprites {
            self.draw_more(cart);
        }
        if self.line == self.last && (273..=297).contains(&self.dot) {
            self.v = self.v & !0x7BE0 | self.t & 0x7BE0;
        }
    }

    /// Those that the machine leaves out.
    fn draw_more(&mut self, cart: &mut Cart) {
        if self.found < 8 {
            return;
        }
        let (tall, line) = (self.tall(), self.line);
        let mut left = 8;
        for n in 0..64 {
            let sprite = [0, 1, 2, 3].map(|i| self.oam[n * 4 + i]);
            if line.wrapping_sub(sprite[0] as u16) >= tall {
                continue;
            }
            if left > 0 {
                left -= 1;
                continue;
            }
            let (low, high) = cart.sprite_planes(self.sprite_at(sprite));
            self.draw(sprite, low, high, false);
        }
    }

    fn draw(&mut self, [_, _, attr, x]: [u8; 4], low: u8, high: u8, zero: bool) {
        if low | high == 0 {
            return;
        }
        self.drawn = true;
        let mut pixels = SPREAD[low as usize] | SPREAD[high as usize] << 1;
        if attr & 0x40 != 0 {
            // Eight nibbles the other way round.
            pixels = pixels.swap_bytes();
            pixels = pixels >> 4 & 0x0F0F_0F0F | (pixels & 0x0F0F_0F0F) << 4;
        }
        let more = 0x10 | (attr & 3) << 2 | if attr & 0x20 != 0 { BEHIND } else { 0 } | if zero { ZERO } else { 0 };
        for (i, to) in self.row[x as usize..x as usize + 8].iter_mut().enumerate() {
            let pixel = (pixels >> (28 - 4 * i)) as u8 & 3;
            // The first one counts, even if it is behind the tiles.
            if pixel != 0 && *to == 0 {
                *to = pixel | more;
            }
        }
    }
}

/// The search for the sprites of a line as the chip does it, with its faults: two dots for each byte.
struct Look {
    n: u8,
    m: u8,
    /// Bytes in the second memory.
    to: usize,
    byte: u8,
    copying: bool,
    done: bool,
    /// Bytes that are still read after the one too many.
    rest: u8,
    first: bool,
    over_at: u16,
}

impl Look {
    fn new(from: u8) -> Self {
        Self { n: from >> 2, m: from & 3, to: 0, byte: 0xFF, copying: false, done: false, rest: 0, first: false, over_at: 0 }
    }

    fn next(&mut self) {
        self.n = (self.n + 1) & 63;
        self.done |= self.n == 0;
    }

    fn dot(&mut self, dot: u16, oam: &[u8; 256], second: &mut [u8; 32], is_in: impl Fn(u8) -> bool) {
        if dot & 1 != 0 {
            self.byte = oam[(self.n * 4 + self.m) as usize];
            return;
        }
        if self.done {
            self.next();
            self.byte = second[self.to & 31];
            return;
        }
        if !self.copying && self.rest == 0 && is_in(self.byte) {
            self.copying = true;
            self.first |= dot == 66;
        }
        if self.to < 32 {
            second[self.to] = self.byte;
            if self.copying {
                self.m += 1;
                self.to += 1;
                if self.m > 3 {
                    self.m = 0;
                    self.next();
                }
                if self.to & 3 == 0 {
                    self.copying = false;
                }
            } else {
                self.m = 0;
                self.next();
            }
            return;
        }
        if self.copying || self.rest > 0 {
            if self.rest == 0 {
                self.over_at = dot;
                self.rest = 3;
                self.copying = false;
            } else {
                self.rest -= 1;
                self.done |= self.rest == 0;
            }
            self.m += 1;
            if self.m > 3 {
                self.m = 0;
                self.next();
            }
        } else {
            // It should look at the next one's line, but goes on to its next byte as well.
            self.m = (self.m + 1) & 3;
            self.next();
        }
    }
}

/// The place of a colour in its memory: some are there twice.
fn colour_at(address: u16) -> usize {
    let at = address as usize & 0x1F;
    if at & 3 == 0 { at & 0x0F } else { at }
}
