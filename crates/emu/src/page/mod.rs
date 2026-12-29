//! A page as the weather and the radio paint it: all of the 288 lines of a TV set, each of them in every picture, so that nothing flickers. Painted
//! only when something on it has changed.

mod entry;
mod keys;

use alloc::{sync::Arc, vec, vec::Vec};

use luneo_beam_term::font::{self, DOTS};

pub use entry::{Entry, Typed};
pub use keys::{Taps, button};

pub const MODE: &str = "288p50";
pub const WIDTH: usize = 720;
pub const HEIGHT: usize = 288;
pub const CLOCK: u32 = 13_500_000;
pub const TICKS: u32 = 864 * 312;
/// Of a picture.
pub const MICROS: u32 = (TICKS as u64 * 1_000_000 / CLOCK as u64) as u32;

/// Away from what a TV set hides.
pub const LEFT: i32 = 48;
pub const RIGHT: i32 = WIDTH as i32 - 48;

/// So many pixels are as wide as a line is high.
pub const WIDE: f32 = 1.875;

pub const WHITE: u32 = 0xF4_F4F0;
pub const GREY: u32 = 0xA8_B0C0;
pub const AMBER: u32 = 0xFF_B030;
pub const BLUE: u32 = 0x68_B8FF;

/// Pixels and lines of a dot.
#[derive(Clone, Copy)]
pub struct Size(pub i32, pub i32);

pub const SMALL: Size = Size(2, 1);
/// As wide, and twice as high.
pub const TALL: Size = Size(2, 2);
pub const LARGE: Size = Size(3, 2);
pub const HUGE: Size = Size(4, 3);

impl Size {
    pub const fn width(self, letters: usize) -> i32 {
        letters as i32 * DOTS as i32 * self.0
    }
}

/// `part` of 256 of `b` over `a`.
pub fn mix(a: u32, b: u32, part: u32) -> u32 {
    let one = |mask: u32| ((a & mask) as u64 * (256 - part) as u64 + (b & mask) as u64 * part as u64) >> 8;
    (one(0xFF_00FF) as u32 & 0xFF_00FF) | (one(0x00_FF00) as u32 & 0x00_FF00)
}

#[derive(Clone)]
pub struct Page {
    pixels: Arc<Vec<u32>>,
    letters: Arc<Vec<[u8; DOTS]>>,
}

impl Default for Page {
    fn default() -> Self {
        Self { pixels: Arc::new(vec![0; WIDTH * HEIGHT]), letters: Arc::new(font::wide().to_vec()) }
    }
}

impl Page {
    pub fn line(&self, y: usize, out: &mut [u32]) {
        out[..WIDTH].copy_from_slice(&self.pixels[y * WIDTH..][..WIDTH]);
    }

    /// To be painted anew. One that a copy still shows stays as it is.
    pub fn paint(&mut self) -> Paint<'_> {
        if Arc::get_mut(&mut self.pixels).is_none() {
            self.pixels = Arc::new(vec![0; WIDTH * HEIGHT]);
        }
        let pixels: &mut Vec<u32> = Arc::make_mut(&mut self.pixels);
        Paint { pixels, letters: &self.letters }
    }
}

pub struct Paint<'a> {
    pixels: &'a mut [u32],
    letters: &'a [[u8; DOTS]],
}

/// A shape: how far inside it a place is, in lines. Below 0: outside.
type Inside<'a> = &'a dyn Fn(f32, f32) -> f32;

impl Paint<'_> {
    pub fn sky(&mut self, top: u32, bottom: u32) {
        for (y, line) in self.pixels.as_chunks_mut::<WIDTH>().0.iter_mut().enumerate() {
            line.fill(mix(top, bottom, y as u32 * 256 / HEIGHT as u32));
        }
    }

    fn rows(&mut self, x: i32, y: i32, width: i32, height: i32) -> impl Iterator<Item = &mut [u32]> {
        let (from, to) = (x.clamp(0, WIDTH as i32) as usize, (x + width).clamp(0, WIDTH as i32) as usize);
        let lines = y.clamp(0, HEIGHT as i32) as usize..(y + height).clamp(0, HEIGHT as i32) as usize;
        self.pixels[lines.start * WIDTH..lines.end.max(lines.start) * WIDTH].as_chunks_mut::<WIDTH>().0.iter_mut().map(move |l| &mut l[from..to.max(from)])
    }

    /// `part` of 256 of a colour over what is there.
    pub fn glass(&mut self, x: i32, y: i32, width: i32, height: i32, colour: u32, part: u32) {
        self.rows(x, y, width, height).flatten().for_each(|p| *p = mix(*p, colour, part));
    }

    pub fn bar(&mut self, x: i32, y: i32, width: i32, height: i32, colour: u32) {
        self.rows(x, y, width, height).for_each(|l| l.fill(colour));
    }

    pub fn text(&mut self, x: i32, y: i32, size: Size, colour: u32, text: &str) {
        let letters = self.letters;
        for (i, c) in (0..).zip(text.chars()) {
            let at = x + size.width(i);
            if at >= WIDTH as i32 {
                break;
            }
            let letter = letters[font::index(plain(c)) as usize];
            for (row, bits) in (0..).zip(letter) {
                for bit in (0..DOTS as i32).filter(|b| bits >> b & 1 != 0) {
                    self.bar(at + bit * size.0, y + row * size.1, size.0, size.1, colour);
                }
            }
        }
    }

    pub fn right(&mut self, x: i32, y: i32, size: Size, colour: u32, text: &str) {
        self.text(x - size.width(text.chars().count()), y, size, colour, text);
    }

    pub fn centre(&mut self, x: i32, y: i32, size: Size, colour: u32, text: &str) {
        self.text(x - size.width(text.chars().count()) / 2, y, size, colour, text);
    }

    /// At most so many letters; what is cut off ends in dots.
    pub fn short(&mut self, x: i32, y: i32, size: Size, colour: u32, text: &str, most: usize) {
        self.text(x, y, size, colour, &cut(text, most));
    }

    /// Smooth, within these places in lines from the upper left corner.
    fn shape(&mut self, (left, top, right, bottom): (f32, f32, f32, f32), colour: impl Fn(f32) -> u32, inside: Inside) {
        let columns = ((left - 1.0) * WIDE).max(0.0) as usize..(((right + 1.0) * WIDE).max(0.0) as usize + 1).min(WIDTH);
        for y in (top - 1.0).max(0.0) as usize..((bottom + 1.0).max(0.0) as usize + 1).min(HEIGHT) {
            let colour = colour(((y as f32 - top) / (bottom - top)).clamp(0.0, 1.0));
            for x in columns.clone() {
                let part = (inside((x as f32 + 0.5) / WIDE, y as f32 + 0.5) * 1.3 + 0.5).clamp(0.0, 1.0);
                if part > 0.0 {
                    let p = &mut self.pixels[y * WIDTH + x];
                    *p = mix(*p, colour, (part * 256.0) as u32);
                }
            }
        }
    }

    pub fn disc(&mut self, x: f32, y: f32, r: f32, colour: u32) {
        self.shape((x - r, y - r, x + r, y + r), |_| colour, &|px, py| round(px - x, py - y, r));
    }

    /// Without what another disc of the same size covers.
    pub fn crescent(&mut self, x: f32, y: f32, r: f32, colour: u32) {
        self.shape((x - r, y - r, x + r, y + r), |_| colour, &|px, py| round(px - x, py - y, r).min(-round(px - x - r * 0.55, py - y + r * 0.35, r * 0.9)));
    }

    /// A light around something.
    pub fn glow(&mut self, x: f32, y: f32, r: f32, colour: u32, most: u32) {
        let (left, right) = (((x - r) * WIDE).max(0.0) as usize, (((x + r) * WIDE).max(0.0) as usize).min(WIDTH));
        for py in (y - r).max(0.0) as usize..((y + r).max(0.0) as usize).min(HEIGHT) {
            for px in left..right {
                let (dx, dy) = (px as f32 / WIDE - x, py as f32 - y);
                let near = (1.0 - (dx * dx + dy * dy) / (r * r)).max(0.0);
                let p = &mut self.pixels[py * WIDTH + px];
                *p = mix(*p, colour, (near * near * most as f32) as u32);
            }
        }
    }

    /// A line with round ends through these places, `r` to each side.
    pub fn stroke(&mut self, places: &[(f32, f32)], r: f32, colour: u32) {
        let edge = |pick: fn(&(f32, f32)) -> f32, most: bool| places.iter().map(pick).fold(if most { -1e9 } else { 1e9 }, |a: f32, b| if most { a.max(b) } else { a.min(b) });
        let area = (edge(|p| p.0, false) - r, edge(|p| p.1, false) - r, edge(|p| p.0, true) + r, edge(|p| p.1, true) + r);
        self.shape(area, |_| colour, &|x, y| {
            let far = places.windows(2).map(|w| far(x, y, w[0], w[1])).fold(1e9, f32::min);
            (r * r - far) / (2.0 * r)
        });
    }

    /// Brighter at the top. `size`: from its middle to its sides.
    pub fn cloud(&mut self, x: f32, y: f32, size: f32, top: u32, bottom: u32) {
        let discs = [(-0.52, 0.12, 0.36), (-0.08, -0.16, 0.5), (0.46, 0.06, 0.4)];
        let base = 0.48;
        let area = (x - size, y - 0.7 * size, x + size, y + base * size);
        self.shape(area, |at| mix(top, bottom, (at * 256.0) as u32), &|px, py| {
            if py > y + base * size {
                return -1.0;
            }
            let discs = discs.iter().map(|(dx, dy, r)| round(px - x - dx * size, py - y - dy * size, r * size)).fold(-1e9, f32::max);
            // Between them and the flat ground.
            let r = 0.24 * size;
            let ground = (r * r - far(px, py, (x - 0.64 * size, y + base * size - r), (x + 0.62 * size, y + base * size - r))) / (2.0 * r);
            discs.max(ground)
        });
    }

    /// Digits, `-`, `:` and `°` drawn with a round pen, `height` lines high. Returns where the next one would begin, in pixels.
    pub fn digits(&mut self, x: i32, y: i32, height: i32, colour: u32, text: &str) -> i32 {
        let unit = height as f32 / 17.8;
        let pen = 0.9 * unit;
        let mut at = x as f32 / WIDE;
        for c in text.chars() {
            let to = |(gx, gy): (f32, f32)| (at + pen + gx * unit, y as f32 + pen + gy * unit);
            match c {
                ':' => [4.6, 11.4].into_iter().for_each(|gy| {
                    let (x, y) = to((0.5, gy));
                    self.disc(x, y, pen * 1.25, colour);
                }),
                '°' => {
                    let ring: Vec<_> = arc(1.8, 1.8, 1.8, 1.8, 0, 16).map(to).collect();
                    self.stroke(&ring, pen * 0.75, colour);
                }
                _ => {
                    for part in strokes(c) {
                        let places: Vec<_> = part.into_iter().map(to).collect();
                        self.stroke(&places, pen, colour);
                    }
                }
            }
            at += digit_width(c) * unit;
        }
        (at * WIDE) as i32
    }

    /// What `digits` would need in pixels, without the gap behind it.
    pub fn digits_width(height: i32, text: &str) -> i32 {
        ((text.chars().map(digit_width).sum::<f32>() - 2.2) * height as f32 / 17.8 * WIDE) as i32
    }
}

fn digit_width(c: char) -> f32 {
    match c {
        ':' => 5.0,
        '1' => 11.0,
        '-' => 11.0,
        '°' => 6.8,
        _ => 14.0,
    }
}

/// How far within a disc.
fn round(x: f32, y: f32, r: f32) -> f32 {
    (r * r - x * x - y * y) / (2.0 * r)
}

/// From a place to a line between two others, squared.
fn far(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = dx * dx + dy * dy;
    let at = if long > 0.0 { (((x - a.0) * dx + (y - a.1) * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
    let (dx, dy) = (x - a.0 - at * dx, y - a.1 - at * dy);
    dx * dx + dy * dy
}

/// In sixteenths of a turn: 0 is to the right, 4 below.
fn arc(x: f32, y: f32, rx: f32, ry: f32, from: i32, to: i32) -> impl Iterator<Item = (f32, f32)> {
    const COS: [f32; 5] = [1.0, 0.923_88, core::f32::consts::FRAC_1_SQRT_2, 0.382_683, 0.0];
    let cos = |n: i32| match n.rem_euclid(16) {
        n @ 0..=4 => COS[n as usize],
        n @ 5..=8 => -COS[8 - n as usize],
        n @ 9..=12 => -COS[n as usize - 8],
        n => COS[16 - n as usize],
    };
    let step = if to < from { -1 } else { 1 };
    (0..=(to - from).abs()).map(move |i| from + i * step).map(move |n| (x + rx * cos(n), y + ry * cos(n - 4)))
}

/// In a box of 10 to 16.
fn strokes(c: char) -> Vec<Vec<(f32, f32)>> {
    let six = || arc(5.0, 5.0, 5.0, 5.0, 14, 8).chain([(0.0, 11.0)]).chain(arc(5.0, 11.0, 5.0, 5.0, 8, 24));
    match c {
        '0' => vec![arc(5.0, 5.0, 5.0, 5.0, 8, 16).chain(arc(5.0, 11.0, 5.0, 5.0, 0, 8)).chain([(0.0, 5.0)]).collect()],
        '1' => vec![vec![(1.0, 3.5), (5.0, 0.0), (5.0, 16.0)]],
        '2' => vec![arc(5.0, 5.0, 5.0, 5.0, 8, 17).chain([(8.6, 8.4), (0.0, 16.0), (10.0, 16.0)]).collect()],
        '3' => vec![arc(5.0, 3.9, 4.4, 3.9, 9, 20).collect(), arc(5.0, 11.9, 5.0, 4.1, 12, 23).collect()],
        '4' => vec![vec![(7.6, 16.0), (7.6, 0.0), (0.0, 11.2), (10.0, 11.2)]],
        '5' => vec![[(9.0, 0.0), (1.2, 0.0), (0.6, 7.2)].into_iter().chain(arc(5.0, 10.8, 5.0, 5.2, 11, 23)).collect()],
        '6' => vec![six().collect()],
        '7' => vec![vec![(0.0, 0.0), (10.0, 0.0), (3.6, 16.0)]],
        '8' => vec![arc(5.0, 3.9, 4.4, 3.9, 0, 16).collect(), arc(5.0, 11.9, 5.0, 4.1, 0, 16).collect()],
        '9' => vec![six().map(|(x, y)| (10.0 - x, 16.0 - y)).collect()],
        '-' => vec![vec![(1.0, 8.6), (7.5, 8.6)]],
        _ => Vec::new(),
    }
}

pub fn cut(text: &str, most: usize) -> alloc::string::String {
    if text.chars().count() <= most {
        return text.into();
    }
    text.chars().take(most.saturating_sub(1)).chain(['…']).collect()
}

/// Lines of at most so many letters.
pub fn wrap(text: &str, most: usize) -> Vec<alloc::string::String> {
    let mut lines: Vec<alloc::string::String> = Vec::new();
    for word in text.split(' ') {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= most => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(cut(word, most)),
        }
    }
    lines
}

/// The letter without its accent, where there is only that one.
pub fn plain(c: char) -> char {
    const ALL: [(char, &str); 32] = [
        ('A', "ÀÁÂÃÅĀĂĄ"), ('a', "àáâãåāăą"), ('C', "ÇĆČ"), ('c', "çćč"), ('D', "ĎĐ"), ('d', "ďđ"), ('E', "ÈÉÊËĒĖĘĚ"), ('e', "èéêëēėęě"), ('G', "ĞĢ"), ('g', "ğģ"), ('I', "ÌÍÎÏĪİ"), ('i', "ìíîïīı"), ('L', "ŁĽĻ"), ('l', "łľļ"),
        ('N', "ÑŃŇŅ"), ('n', "ñńňņ"), ('O', "ÒÓÔÕØŌŐ"), ('o', "òóôõøōő"), ('R', "Ř"), ('r', "ř"), ('S', "ŚŠŞȘ"), ('s', "śšşș"), ('T', "ŤŢȚ"), ('t', "ťţț"), ('U', "ÙÚÛŪŮŰ"), ('u', "ùúûūůű"), ('Y', "ÝŸ"), ('y', "ýÿ"),
        ('Z', "ŹŻŽ"), ('z', "źżž"), ('\'', "’‘´`"), ('-', "—−"),
    ];
    if c.is_ascii() { c } else { ALL.iter().find(|(_, all)| all.contains(c)).map_or(c, |p| p.0) }
}
