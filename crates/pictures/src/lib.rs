//! Pictures from files, for a machine with 32 MB for everything and 20 ms at a time: JPEG (also progressive), PNG, GIF, BMP and the
//! Amiga's IFF. A `Decoder` works in steps of about a millisecond on a PC and never holds a picture larger than is needed: a
//! photo comes out scaled down, a JPEG already in its cosines. `screen.rs` then lays a picture on a screen, whose pixels aren't square.
//!
//! Nothing here can panic, whatever is in a file: tests/damage.rs.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod bmp;
mod gif;
mod iff;
mod inflate;
mod jpeg;
mod png;
mod screen;
mod sink;

use alloc::{boxed::Box, sync::Arc, vec::Vec};

pub use screen::{Axis, Canvas, Levels, blend, dim};
use sink::Sink;

/// In words for a person.
pub type Fault = &'static str;

pub(crate) const DAMAGED: Fault = "the file is damaged";

/// Of a file, as soon as its first bytes are there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub kind: &'static str,
    /// As it is to be seen, that is after turning.
    pub width: usize,
    pub height: usize,
    /// Width and height of a pixel.
    pub pixel: (u8, u8),
    /// Pixels that are as somebody has set them: not a JPEG.
    pub exact: bool,
}

#[derive(Clone, Debug)]
pub struct Picture {
    pub head: Head,
    /// What there is of it, maybe less than the file has: every pixel stands for some.
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 3]>,
    /// Drawn or of an old machine: its pixels are to be seen as such.
    pub art: bool,
    /// The file ends too early, or has faults: the rest is black.
    pub damaged: bool,
}

/// How much of a picture is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// Enough to fill a TV set's screen.
    Screen,
    /// All there is room for, to go near.
    Fine,
}

/// The one with the most pixels; it is 4:3.
const SCREEN: (usize, usize) = (720, 576);
const LARGEST: usize = 65_535;
const MOST_PIXELS: usize = 500_000_000;

enum Kind {
    Jpeg(Box<jpeg::Jpeg>),
    Png(png::Png),
    Gif(gif::Gif),
    Bmp(bmp::Bmp),
    Iff(iff::Iff),
}

impl Kind {
    fn open(data: &[u8]) -> Result<Self, Fault> {
        Ok(match data {
            [0xFF, 0xD8, 0xFF, ..] => Kind::Jpeg(Box::new(jpeg::Jpeg::open(data)?)),
            [0x89, b'P', b'N', b'G', ..] => Kind::Png(png::Png::open(data)?),
            [b'G', b'I', b'F', b'8', ..] => Kind::Gif(gif::Gif::open(data)?),
            [b'B', b'M', ..] => Kind::Bmp(bmp::Bmp::open(data)?),
            [b'F', b'O', b'R', b'M', ..] => Kind::Iff(iff::Iff::open(data)?),
            [] => return Err("the file is empty"),
            _ => return Err("not a picture of a kind that is known here"),
        })
    }

    /// Before turning.
    fn head(&self) -> Head {
        let (kind, (width, height), pixel) = match self {
            Kind::Jpeg(j) => ("JPEG", j.size, (1, 1)),
            Kind::Png(p) => ("PNG", p.size, (1, 1)),
            Kind::Gif(g) => ("GIF", g.size, (1, 1)),
            Kind::Bmp(b) => ("BMP", b.size, (1, 1)),
            Kind::Iff(i) => ("IFF", i.size, i.pixel),
        };
        Head { kind, width, height, pixel, exact: !matches!(self, Kind::Jpeg(_)) }
    }

    /// 1 to 8, as cameras write it.
    fn turn(&self) -> u8 {
        if let Kind::Jpeg(j) = self { j.turn } else { 1 }
    }

    fn step(&mut self, data: &[u8], sink: &mut Sink) -> Result<bool, Fault> {
        match self {
            Kind::Jpeg(j) => j.step(data, sink),
            Kind::Png(p) => p.step(data, sink),
            Kind::Gif(g) => g.step(data, sink),
            Kind::Bmp(b) => b.step(data, sink),
            Kind::Iff(i) => i.step(data, sink),
        }
    }
}

/// What the file says about itself. Cheap.
pub fn look(data: &[u8]) -> Result<Head, Fault> {
    let kind = Kind::open(data)?;
    check(kind.head()).map(|head| turned(head, kind.turn()))
}

fn check(head: Head) -> Result<Head, Fault> {
    if head.width == 0 || head.height == 0 {
        return Err(DAMAGED);
    }
    if head.width > LARGEST || head.height > LARGEST || head.width * head.height > MOST_PIXELS {
        return Err("the picture has too many pixels");
    }
    Ok(head)
}

fn turned(head: Head, turn: u8) -> Head {
    if turn > 4 { Head { width: head.height, height: head.width, pixel: (head.pixel.1, head.pixel.0), ..head } } else { head }
}

/// How many pixels of the file become one, so that there are still enough for the screen.
fn enough(head: &Head) -> usize {
    let wide = head.width * head.pixel.0 as usize * 3 >= head.height * head.pixel.1 as usize * 4;
    // It touches the edges at the sides, or above and below. A twentieth less is not to be seen.
    let by = if wide { head.width * 21 / 20 / SCREEN.0 } else { head.height * 21 / 20 / SCREEN.1 };
    by.max(1)
}

/// Reads one file.
pub struct Decoder {
    data: Arc<Vec<u8>>,
    kind: Kind,
    sink: Sink,
    head: Head,
    damaged: bool,
    /// The memory is there.
    ready: bool,
    done: bool,
    /// So many of `SQUARES` aren't it.
    tried: usize,
    square: Option<usize>,
}

/// Screens of old machines are often passed on with every pixel as a square of so many.
const SQUARES: [usize; 6] = [8, 6, 5, 4, 3, 2];

impl Decoder {
    /// `room`: bytes that it may take besides the file.
    pub fn new(data: Arc<Vec<u8>>, goal: Goal, room: usize) -> Result<Self, Fault> {
        let mut kind = Kind::open(&data)?;
        let head = check(kind.head())?;
        let least = if goal == Goal::Screen { enough(&head) } else { 1 };
        // What it takes gets smaller with every step.
        let by = (0..)
            .map(|i| if let Kind::Jpeg(_) = kind { (1 << i.min(3)) * (i.max(3) - 2) } else { i + 1 })
            .take_while(|by| *by <= LARGEST)
            .find(|&by| {
                let whole = head.width.div_ceil(by) * head.height.div_ceil(by) * 3 + if let Kind::Jpeg(j) = &kind { j.room(by.min(8)) } else { 0 };
                // The next one would be too small, or for a JPEG twice as small.
                let next = if matches!(kind, Kind::Jpeg(_)) { if by < 8 { by * 2 } else { by + 8 } } else { by + 1 };
                next > least && whole <= room
            })
            .ok_or("not enough memory for this picture")?;
        let mut size = (head.width, head.height);
        let mut left = by;
        if let Kind::Jpeg(j) = &mut kind {
            let shrink = by.min(8);
            j.prepare(shrink);
            size = (size.0.div_ceil(shrink), size.1.div_ceil(shrink));
            left = by / shrink;
        }
        let turn = kind.turn();
        Ok(Self { sink: Sink::new(size, left, turn), head: turned(head, turn), kind, data, damaged: false, ready: false, done: false, tried: 0, square: None })
    }

    pub fn head(&self) -> &Head {
        &self.head
    }

    /// Some of the work, always the same. True: it is done.
    pub fn step(&mut self) -> bool {
        if !self.ready {
            self.ready = self.sink.grow() && if let Kind::Jpeg(j) = &mut self.kind { j.grow() } else { true };
            return false;
        }
        if !self.done {
            match self.kind.step(&self.data, &mut self.sink) {
                Ok(done) => self.done = done,
                Err(_) => (self.done, self.damaged) = (true, true),
            }
            return self.done && !self.is_whole();
        }
        let Some(&by) = SQUARES.get(self.tried) else { return true };
        self.tried += 1;
        if squares(&self.sink.pixels, self.sink.turned(), by) {
            self.square = Some(by);
        }
        self.square.is_some() || self.tried == SQUARES.len()
    }

    /// Pixel for pixel what the file has, and not too much for a screen of an old machine.
    fn is_whole(&self) -> bool {
        self.sink.any && self.head.exact && self.sink.turned() == (self.head.width, self.head.height) && self.sink.pixels.len() <= 1440 * 1152
    }

    /// Once it is done.
    pub fn finish(self) -> Result<Picture, Fault> {
        let damaged = self.damaged || match &self.kind {
            Kind::Jpeg(j) => j.damaged,
            Kind::Bmp(b) => b.cut,
            _ => false,
        };
        if !self.sink.any {
            return Err(DAMAGED);
        }
        let (whole, (width, height)) = (self.is_whole(), self.sink.turned());
        let mut picture = Picture { head: self.head, width, height, pixels: self.sink.pixels, art: false, damaged };
        if whole {
            if let Some(by) = self.square {
                picture.shrink(by);
            }
            picture.art = picture.is_art();
        }
        Ok(picture)
    }
}

/// Whether every pixel is a square of `by`.
fn squares(pixels: &[[u8; 3]], (w, h): (usize, usize), by: usize) -> bool {
    w.is_multiple_of(by) && h.is_multiple_of(by) && w / by >= 128 && h / by >= 96
        && pixels.chunks_exact(w * by).all(|rows| {
            let first = &rows[..w];
            first.chunks_exact(by).all(|p| p.iter().all(|q| *q == p[0])) && rows.chunks_exact(w).all(|row| row == first)
        })
}

impl Picture {
    /// One pixel of each square is enough.
    fn shrink(&mut self, by: usize) {
        let (w, h) = (self.width, self.height);
        // One colour alone says nothing.
        if self.pixels.iter().all(|p| *p == self.pixels[0]) {
            return;
        }
        self.pixels = self.pixels.chunks_exact(w * by).flat_map(|rows| rows[..w].iter().step_by(by).copied()).collect();
        (self.width, self.height) = (w / by, h / by);
        (self.head.width, self.head.height) = (self.width, self.height);
    }

    fn is_art(&mut self) -> bool {
        let (w, h) = (self.width, self.height);
        if w > 768 || h > 576 {
            return false;
        }
        // Without a word about them, pixels of such a picture weren't square.
        if self.head.pixel == (1, 1) {
            self.head.pixel = match (w, h) {
                (560..=768, 180..=288) => (1, 2),
                (140..=192, 180..=288) => (2, 1),
                _ => (1, 1),
            };
        }
        (w <= 400 && h <= 300) || self.few_colours()
    }

    /// 256 at most, as with a palette.
    fn few_colours(&self) -> bool {
        let mut table = [u32::MAX; 1024];
        let (mut count, mut last) = (0, u32::MAX);
        for &[r, g, b] in &self.pixels {
            let c = u32::from_be_bytes([0, r, g, b]);
            if c == last {
                continue;
            }
            last = c;
            let mut at = (c.wrapping_mul(0x9E37_79B1) >> 22) as usize;
            while table[at] != c {
                if table[at] == u32::MAX {
                    table[at] = c;
                    count += 1;
                    if count > 256 {
                        return false;
                    }
                    break;
                }
                at = (at + 1) % 1024;
            }
        }
        true
    }
}

/// Numbers in a file: 0 behind its end.
pub(crate) fn be16(data: &[u8], at: usize) -> usize {
    data.get(at..).and_then(|d| d.first_chunk()).map_or(0, |b| u16::from_be_bytes(*b) as usize)
}

pub(crate) fn be32(data: &[u8], at: usize) -> usize {
    be16(data, at) << 16 | be16(data, at.saturating_add(2))
}

pub(crate) fn le16(data: &[u8], at: usize) -> usize {
    be16(data, at).swap_bytes() >> (usize::BITS - 16)
}

pub(crate) fn le32(data: &[u8], at: usize) -> usize {
    le16(data, at) | le16(data, at.saturating_add(2)) << 16
}
