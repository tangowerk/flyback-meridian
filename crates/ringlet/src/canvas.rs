//! Light on black: whatever is drawn is added, as on a tube.

use alloc::{vec, vec::Vec};

use crate::math::PX;

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 240;

/// github.com/dhepper/font8x8, public domain.
static FONT: &[u8; 95 * 8] = include_bytes!("../../intro/src/font8x8.bin");

pub const WHITE: u32 = 0xFF_FFFF;

/// `n` of 256 of a colour.
pub fn part(colour: u32, n: i32) -> u32 {
    let n = n.clamp(0, 256) as u32;
    (((colour & 0xFF_00FF) * n) >> 8 & 0xFF_00FF) | (((colour & 0x00_FF00) * n) >> 8 & 0x00_FF00)
}

/// Each colour up to full and no further.
#[inline(always)]
pub fn plus(a: u32, b: u32) -> u32 {
    let low = (a & 0x7F_7F7F) + (b & 0x7F_7F7F);
    let high = (a ^ b) & 0x80_8080;
    let over = ((a & b) | (high & low)) & 0x80_8080;
    (low ^ high) | (over << 1).wrapping_sub(over >> 7)
}

/// The brighter one of each colour.
#[inline(always)]
fn most(a: u32, b: u32) -> u32 {
    let one = |mask: u32| (a & mask).max(b & mask);
    one(0xFF_0000) | one(0xFF00) | one(0xFF)
}

pub fn mix(a: u32, b: u32, n: i32) -> u32 {
    part(a, 256 - n) + part(b, n)
}

/// Colours in a circle, 256 to a turn; 0 is red.
pub fn hue(h: i32) -> u32 {
    let one = |from: i32| {
        let d = ((h + from) & 255) - 128;
        ((d.abs() - 43) * 6).clamp(0, 255) as u32
    };
    one(0) << 16 | one(171) << 8 | one(85)
}

/// Square roots for places in 1/16 of a pixel: of 32 * i.
static ROOT: [u8; 1801] = {
    let mut t = [0; 1801];
    let mut i = 0;
    while i < t.len() {
        t[i] = (i as u32 * 32 + 16).isqrt() as u8;
        i += 1;
    }
    t
};

/// How far away in 1/16 of a pixel, up to 15 pixels.
#[inline(always)]
pub fn far(x: i32, y: i32) -> i32 {
    ROOT[((x * x + y * y) as usize >> 5).min(1800)] as i32
}

/// By the distance to a line in half pixels / 4: a hot core, and light around it.
pub type Ramp = [u32; 64];

/// `wide`: of the core in 1/16 of a pixel. `strength`: 256 is full.
pub fn ramp(colour: u32, wide: i32, reach: i32, strength: i32) -> Ramp {
    core::array::from_fn(|i| {
        let d = i as i32 * 2;
        let edge = ((reach - d).max(0) * 256 / reach.max(1)).min(256);
        let light = edge * edge / 256 * 150 / 256 + (256 - (d - wide).max(0) * 16).clamp(0, 256) * 106 / 256;
        let hot = (256 - (d - wide / 2).max(0) * 24).clamp(0, 256);
        plus(part(colour, light * strength / 256), part(WHITE, hot * strength / 256 * 150 / 256))
    })
}

#[derive(Clone, Debug)]
pub struct Canvas {
    pub pixels: Vec<u32>,
    /// All is moved by this, in parts of a pixel.
    pub shift: (i32, i32),
}

impl Canvas {
    pub fn new() -> Self {
        Self { pixels: vec![0; WIDTH * HEIGHT], shift: (0, 0) }
    }

    /// Calls `each` with the pixels at most `reach` pixels away, and how far they are in 1/16 of a pixel.
    #[inline(always)]
    fn around(&mut self, x: i32, y: i32, reach: i32, mut each: impl FnMut(&mut u32, i32, i32)) {
        let (x, y) = ((x + self.shift.0) / (PX / 16), (y + self.shift.1) / (PX / 16));
        let range = |at: i32, size: usize| ((at >> 4) - reach).clamp(0, size as i32)..((at >> 4) + reach + 1).clamp(0, size as i32);
        let across = range(x, WIDTH);
        for py in range(y, HEIGHT) {
            let line = &mut self.pixels[py as usize * WIDTH..][across.start as usize..across.end as usize];
            for (p, px) in line.iter_mut().zip(across.start..) {
                each(p, px * 16 + 8 - x, py * 16 + 8 - y);
            }
        }
    }

    /// A soft light.
    pub fn glow(&mut self, x: i32, y: i32, radius: i32, colour: u32) {
        let all = (radius * radius * 256) as u32;
        let by = (256u32 << 20) / all.max(1);
        self.around(x, y, radius, |p, dx, dy| {
            let d = (dx * dx + dy * dy) as u32;
            if d < all {
                let left = 256 - ((d * by) >> 20) as i32;
                *p = plus(*p, part(colour, (left * left) >> 8));
            }
        });
    }

    /// What `line` gives is the distance to the lines of a figure.
    #[inline(always)]
    pub fn figure(&mut self, x: i32, y: i32, reach: i32, ramp: &Ramp, line: impl Fn(i32, i32) -> i32) {
        self.around(x, y, reach, |p, dx, dy| {
            if let Some(&light) = ramp.get(line(dx, dy) as usize / 2) {
                *p = plus(*p, light);
            }
        });
    }

    /// A place of a line that is drawn point by point: they don't add up.
    pub fn dot(&mut self, x: i32, y: i32, reach: i32, ramp: &Ramp) {
        self.around(x, y, reach, |p, dx, dy| {
            if let Some(&light) = ramp.get(far(dx, dy) as usize / 2) {
                *p = most(*p, light);
            }
        });
    }

    /// From one such place to the next, without the first: no gaps, however far it is.
    pub fn line(&mut self, from: (i32, i32), to: (i32, i32), reach: i32, ramp: &Ramp) {
        let (x, y) = (to.0 - from.0, to.1 - from.1);
        let steps = (x.abs().max(y.abs()) / PX + 1).min(64);
        (1..=steps).for_each(|i| self.dot(from.0 + x * i / steps, from.1 + y * i / steps, reach, ramp));
    }

    /// In whole pixels, cut at the edges.
    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, colour: u32) {
        let end = |v: i32, most: usize| v.clamp(0, most as i32) as usize;
        for line in end(y, HEIGHT)..end(y + height, HEIGHT) {
            let (from, to) = (end(x, WIDTH), end(x + width, WIDTH));
            self.pixels[line * WIDTH..][from..to.max(from)].iter_mut().for_each(|p| *p = plus(*p, colour));
        }
    }

    /// Letters on top of everything, with a dark edge: they are read on bright things, too.
    pub fn sign(&mut self, text: &str, x: i32, y: i32, size: i32, top: u32, bottom: u32) {
        for (dx, dy) in [(-1, -1), (1, -1), (-1, 1), (1, 1), (-2, 0), (2, 0), (0, 0)] {
            self.letters(text, x + dx, y + dy, size, |_, p| *p = 0);
        }
        self.text(text, x, y, size, top, bottom);
    }

    /// `size`: 1 is 8 pixels wide and 16 high, 2 is 16 and 16 with smooth edges, 3 is 16 x 32. The colour goes from `top` to `bottom`.
    pub fn text(&mut self, text: &str, x: i32, y: i32, size: i32, top: u32, bottom: u32) {
        self.letters(text, x, y, size, |down, p| *p = plus(*p, mix(top, bottom, down)));
    }

    /// `each` gets how far down in the letter a pixel is, of 256, and the pixel.
    fn letters(&mut self, text: &str, x: i32, y: i32, size: i32, each: impl Fn(i32, &mut u32)) {
        let (wide, high) = [(1, 2), (2, 2), (2, 4)][(size.clamp(1, 3) - 1) as usize];
        for (i, c) in text.bytes().enumerate() {
            // Its 0 has a stroke, which looks like damage at this size.
            let c = if c == b'0' { b'O' } else { c };
            let letter = &FONT[(c.wrapping_sub(b' ') as usize).min(94) * 8..][..8];
            let set = |x: i32, y: i32| (0..8).contains(&x) && (0..8).contains(&y) && letter[y as usize] >> x & 1 != 0;
            let left = x + i as i32 * 8 * wide;
            for py in 0..8 * high {
                let row = (y + py) as usize;
                if row >= HEIGHT {
                    continue;
                }
                for px in 0..8 * wide {
                    let (cx, cy) = (px / wide, py / high);
                    // Corners are filled or taken where two neighbours agree: half steps instead of blocks.
                    let on = if wide == 2 {
                        let (sx, sy) = (if px % 2 == 0 { -1 } else { 1 }, if py % high < high / 2 { -1 } else { 1 });
                        let (a, b) = (set(cx + sx, cy), set(cx, cy + sy));
                        if a == b && set(cx - sx, cy) != a && set(cx, cy - sy) != a { a } else { set(cx, cy) }
                    } else {
                        set(cx, cy)
                    };
                    let at = left + px;
                    if on && (0..WIDTH as i32).contains(&at) {
                        each(py * 256 / (8 * high), &mut self.pixels[row * WIDTH + at as usize]);
                    }
                }
            }
        }
    }

    /// Around `x`.
    pub fn centred(&mut self, text: &str, x: i32, y: i32, size: i32, top: u32, bottom: u32) {
        self.text(text, x - text.len() as i32 * if size == 1 { 4 } else { 8 }, y, size, top, bottom);
    }
}

impl Default for Canvas {
    fn default() -> Self {
        Self::new()
    }
}
