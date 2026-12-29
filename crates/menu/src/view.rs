//! What lies over the picture, line by line, as 0xAARRGGBB: 0 lets the picture through.
//!
//! Laid out in large pixels, about 320x240 to 426x288 on every screen, so that no line of a letter is a single line of an
//! interlaced picture, which would flicker.

use crate::{Button, Image};
use alloc::sync::Arc;
use core::fmt;
use core::ops::Range;
use luneo_beam_gpu::Look;
use luneo_beam_saves::{THUMB, Thumb};

pub(crate) static FONT: &[u8; 95 * 8] = include_bytes!("../../intro/src/font8x8.bin");
pub const LETTER: i32 = 8;

pub const ACCENT: u32 = 0xFFE6_8E0D;
pub const WHITE: u32 = 0xFFFF_FFFF;
pub const LIGHT: u32 = 0xFFC8_C3B9;
pub const DIM: u32 = 0xFF8C_8273;
pub const PANEL: u32 = 0xD60A_0E16;
pub const MARKED: u32 = 0xF046_2D0A;
/// A row that the pointer is on.
pub const HOVER: u32 = 0xE628_1E12;
pub const LINE: u32 = 0xFF6E_5028;

/// Text of limited length: what doesn't fit is cut off.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Text<const N: usize> {
    data: [u8; N],
    len: usize,
}

impl<const N: usize> Text<N> {
    pub const fn new() -> Self {
        Self { data: [0; N], len: 0 }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }
}

impl<const N: usize> Default for Text<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> fmt::Write for Text<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let n = s.len().min(N - self.len);
        self.data[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Fill { width: i32, height: i32 },
    /// Place in the view's text.
    Letters { start: usize, len: usize },
}

#[derive(Clone, Copy)]
struct Item {
    x: i32,
    y: i32,
    colour: u32,
    kind: Kind,
}

const ITEMS: usize = 128;

/// What a click does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    /// OK on this row; in a long list it counts from the first one that is there.
    Row(usize),
    /// Less or more of what this row has.
    Side(usize, bool),
    Key(Button),
}

pub struct View {
    size: (usize, usize),
    scale: (usize, usize),
    /// Below everything else, and its frame number for what moves.
    pub image: Option<(Image, u32)>,
    /// The demo picture with this effect is below everything else: whoever draws has to put it there first.
    pub look: Option<Look>,
    /// A small picture above everything else, and its place in large pixels.
    pub picture: Option<(i32, i32, Arc<Thumb>)>,
    items: [Item; ITEMS],
    count: usize,
    text: Text<1536>,
    /// Names somebody, so it is for the TV set and not for a video: left, top, width and height in large pixels.
    pub(crate) private: Option<[i32; 4]>,
    /// Tip of the mouse pointer, in large pixels.
    pub(crate) pointer: Option<(i32, i32)>,
    /// Of what is under it the last one.
    pub(crate) under: Option<Spot>,
}

impl View {
    pub fn new(size: (usize, usize)) -> Self {
        let nothing = Item { x: 0, y: 0, colour: 0, kind: Kind::Fill { width: 0, height: 0 } };
        Self { size, scale: scale(size), image: None, look: None, picture: None, private: None, pointer: None, under: None, items: [nothing; ITEMS], count: 0, text: Text::new() }
    }

    /// Whether it was made for a screen of this size.
    pub fn fits(&self, size: (usize, usize)) -> bool {
        self.size == size
    }

    /// In large pixels.
    pub fn size(&self) -> (i32, i32) {
        ((self.size.0 / self.scale.0) as i32, (self.size.1 / self.scale.1) as i32)
    }

    pub fn is_empty(&self) -> bool {
        self.image.is_none() && self.look.is_none() && self.count == 0
    }

    /// What isn't for a video, as pixels and lines.
    pub fn private(&self) -> Option<(Range<usize>, Range<usize>)> {
        let [x, y, width, height] = self.private?;
        let range = |from: i32, len: i32, by: usize, most: usize| [from, from + len].map(|n| (n.max(0) as usize * by).min(most));
        let ([left, right], [top, bottom]) = (range(x, width, self.scale.0, self.size.0), range(y, height, self.scale.1, self.size.1));
        Some((left..right, top..bottom))
    }

    fn push(&mut self, item: Item) {
        if let Some(place) = self.items.get_mut(self.count) {
            *place = item;
            self.count += 1;
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, colour: u32) {
        self.push(Item { x, y, colour, kind: Kind::Fill { width, height } });
    }

    /// Returns where the text ends.
    pub fn text(&mut self, x: i32, y: i32, colour: u32, text: fmt::Arguments) -> i32 {
        let start = self.text.len;
        let _ = fmt::write(&mut self.text, text);
        let len = self.text.len - start;
        self.push(Item { x, y, colour, kind: Kind::Letters { start, len } });
        x + len as i32 * LETTER
    }

    /// A place for the mouse. Returns whether the pointer is there.
    pub(crate) fn spot(&mut self, x: i32, y: i32, width: i32, height: i32, spot: Spot) -> bool {
        let is = self.pointer.is_some_and(|(px, py)| (x..x + width).contains(&px) && (y..y + height).contains(&py));
        if is {
            self.under = Some(spot);
        }
        is
    }

    /// The value of a row, up to `x`, that a click makes less or more. The arrows are there while the pointer is on the row.
    pub(crate) fn choice(&mut self, (x, y): (i32, i32), row: usize, is_hot: bool, text: fmt::Arguments) {
        let start = self.text_right(x, y, ACCENT, text);
        if is_hot {
            let (left, middle) = (start - LETTER - 4, (start + x) / 2);
            let less = self.spot(left - 2, y - 3, middle - left + 2, 14, Spot::Side(row, false));
            let more = self.spot(middle, y - 3, x + LETTER + 2 - middle, 14, Spot::Side(row, true));
            self.text(left, y, if less { WHITE } else { DIM }, format_args!("<"));
            self.text(x + 1, y, if more { WHITE } else { DIM }, format_args!(">"));
        }
    }

    /// Above everything else.
    pub(crate) fn draw_pointer(&mut self) {
        let Some((x, y)) = self.pointer else { return };
        const WIDTHS: [i32; 9] = [1, 2, 3, 4, 5, 6, 7, 4, 2];
        self.fill(x - 1, y - 1, 2, 1, 0xFF00_0000);
        for (i, width) in WIDTHS.into_iter().enumerate() {
            self.fill(x - 1, y + i as i32, width + 2, 1, 0xFF00_0000);
        }
        for (i, width) in WIDTHS.into_iter().enumerate() {
            self.fill(x, y + i as i32, width, 1, WHITE);
        }
    }

    /// Ends at `x`. Returns where it begins.
    pub fn text_right(&mut self, x: i32, y: i32, colour: u32, text: fmt::Arguments) -> i32 {
        let from = self.text(x, y, colour, text) - x;
        if let Some(item) = self.items[..self.count].last_mut() {
            item.x -= from;
        }
        x - from
    }

    /// Draws line `y`. With a `look` the picture is already in `line`.
    pub fn draw(&self, y: usize, line: &mut [u32]) {
        match self.image {
            Some((image, frame)) => image.draw(self.size, y, frame, line),
            None if self.look.is_some() => {}
            None => line.fill(0),
        }
        let row = (y / self.scale.1) as i32;
        let scale = self.scale.0;
        for item in &self.items[..self.count] {
            let row = row - item.y;
            match item.kind {
                Kind::Fill { width, height } if (0..height).contains(&row) => {
                    let end = |x: i32| (x.max(0) as usize * scale).min(line.len());
                    let (from, to) = (end(item.x), end(item.x + width));
                    for p in &mut line[from..to.max(from)] {
                        *p = over(item.colour, *p);
                    }
                }
                Kind::Letters { start, len } if (0..LETTER).contains(&row) => {
                    for (i, &c) in self.text.data[start..start + len].iter().enumerate() {
                        let letter = (c.wrapping_sub(b' ') as usize).min(94);
                        let bits = FONT[letter * 8 + row as usize];
                        for bit in (0..LETTER).filter(|bit| bits >> bit & 1 != 0) {
                            let x = item.x + i as i32 * LETTER + bit;
                            if x >= 0 && let Some(p) = line.get_mut(x as usize * scale..(x as usize + 1) * scale) {
                                p.fill(item.colour);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some((x, y, picture)) = &self.picture
            && let Some(from) = usize::try_from(row - y).ok().and_then(|row| picture.as_chunks::<{ THUMB.0 }>().0.get(row))
            && let Some(line) = line.get_mut(*x as usize * scale..)
        {
            line.chunks_mut(scale).zip(from).for_each(|(out, p)| out.fill(p | 0xFF00_0000));
        }
    }
}

/// Pixels in a large one.
pub(crate) fn scale((width, height): (usize, usize)) -> (usize, usize) {
    (if width >= 640 { (width / 320).min(3) } else { 1 }, (height / 240).max(1))
}

/// A half transparent colour over a pixel; over nothing it stays half transparent.
fn over(colour: u32, below: u32) -> u32 {
    let alpha = colour >> 24;
    if alpha == 255 || below >> 24 == 0 {
        return colour;
    }
    mix(colour, below) | 0xFF00_0000
}

/// The colours of both by the alpha of the upper one, without an alpha.
pub fn mix(colour: u32, below: u32) -> u32 {
    let alpha = colour >> 24;
    let part = |shift: u32| (((colour >> shift & 255) * alpha + (below >> shift & 255) * (255 - alpha)) / 255) << shift;
    part(0) | part(8) | part(16)
}
