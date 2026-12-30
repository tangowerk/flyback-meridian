//! What lies over the picture, line by line, as 0xAARRGGBB: 0 lets the picture through.
//!
//! Laid out in large pixels, about 320x240 to 426x288 on every screen, so that no line of a letter is a single line of an
//! interlaced picture, which would flicker.

use crate::{Button, Image};
use alloc::{sync::Arc, vec::Vec};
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
    /// Around the item's place, so far to each side.
    Ring { across: i32, down: i32 },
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

/// Left, top, width and height.
pub(crate) type Rect = (i32, i32, i32, i32);

fn meet(a: Rect, b: Rect) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// Where the sign that somebody controls is on a page, and what the page has there without it: a video and whoever controls get that.
pub struct Cover {
    pub across: Range<usize>,
    lines: Range<usize>,
    under: Vec<u32>,
}

impl Cover {
    /// What is under it in line `y`; `None`: it isn't in this line.
    pub fn line(&self, y: usize) -> Option<&[u32]> {
        self.lines.contains(&y).then(|| self.under.get((y - self.lines.start) * self.across.len()..)?.get(..self.across.len()))?
    }
}

const ITEMS: usize = 224;
/// Of them for the sign.
const SIGN: usize = 3;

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
    /// The sign that somebody controls, and where it is in large pixels: it names them, so it is for the TV set and not for a video.
    sign: Vec<Item>,
    signed: Rect,
    /// Tip of the mouse pointer, in large pixels.
    pub(crate) pointer: Option<(i32, i32)>,
    /// Of what is under it the last one.
    pub(crate) under: Option<Spot>,
}

impl View {
    pub fn new(size: (usize, usize)) -> Self {
        let nothing = Item { x: 0, y: 0, colour: 0, kind: Kind::Fill { width: 0, height: 0 } };
        Self { size, scale: scale(size), image: None, look: None, picture: None, sign: Vec::new(), signed: (0, 0, 0, 0), pointer: None, under: None, items: [nothing; ITEMS], count: 0, text: Text::new() }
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
        self.image.is_none() && self.look.is_none() && self.count == 0 && self.sign.is_empty()
    }

    /// Whether nothing of what was put here so far is in this place, or (`ground`) only the ground of a page.
    pub(crate) fn is_free(&self, place: Rect, ground: bool) -> bool {
        let of = |i: &Item| match i.kind {
            Kind::Fill { width, height } => (i.x, i.y, width, height),
            Kind::Ring { across, down } => (i.x - across, i.y - down, 2 * across + 1, 2 * down + 1),
            Kind::Letters { len, .. } => (i.x, i.y, len as i32 * LETTER, LETTER),
        };
        let picture = self.picture.as_ref().map(|(x, y, _)| (*x, *y, THUMB.0 as i32, THUMB.1 as i32));
        !self.items[..self.count].iter().filter(|i| !ground || i.colour != PANEL).map(of).chain(picture).any(|r| meet(r, place))
    }

    /// The same for something else that is there, in pixels.
    pub(crate) fn is_beside(&self, place: Rect, other: Rect) -> bool {
        let (across, down) = (self.scale.0 as i32, self.scale.1 as i32);
        !meet((place.0 * across, place.1 * down, place.2 * across, place.3 * down), other)
    }

    /// What is put here from the item `from` on is the sign. It is in this place, and above everything else.
    pub(crate) fn sign(&mut self, place: Rect, from: usize) {
        self.sign.extend(&self.items[from.min(self.count)..self.count]);
        (self.signed, self.count) = (place, from.min(self.count));
    }

    /// Where the sign begins; there is always room for it.
    pub(crate) fn begin_sign(&mut self) -> usize {
        self.count = self.count.min(ITEMS - SIGN);
        self.count
    }

    /// For the sign of a new page, before any `draw_sign`.
    pub fn cover(&self) -> Option<Cover> {
        if self.sign.is_empty() {
            return None;
        }
        let (x, y, width, height) = self.signed;
        let range = |from: i32, len: i32, by: usize, most: usize| [from, from + len].map(|n| (n.max(0) as usize * by).min(most));
        let ([left, right], [top, bottom]) = (range(x, width, self.scale.0, self.size.0), range(y, height, self.scale.1, self.size.1));
        Some(Cover { across: left..right, lines: top..bottom, under: Vec::with_capacity((right - left) * (bottom - top)) })
    }

    /// Nothing was left out because there was no room for it, also not a sign and the pointer.
    #[cfg(test)]
    pub(crate) fn has_all_in_it(&self) -> bool {
        self.count + 20 + SIGN < ITEMS && self.text.len < 1500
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

    /// The line of a circle around this place, so far to each side: see `round`.
    pub fn ring(&mut self, (x, y): (i32, i32), (across, down): (i32, i32), colour: u32) {
        self.push(Item { x, y, colour, kind: Kind::Ring { across, down } });
    }

    /// How far to the side a circle goes that goes so far up: large pixels aren't square, the screen is 4:3 or 16:9.
    pub fn round(&self, down: i32) -> i32 {
        let (w, h) = self.size();
        let (across, high) = if self.size.0 * 9 == self.size.1 * 16 { (16, 9) } else { (4, 3) };
        (down * w * high + h * across / 2) / (h * across)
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
        self.put(&self.items[..self.count], y, line);
        let (row, scale) = ((y / self.scale.1) as i32, self.scale.0);
        if let Some((x, y, picture)) = &self.picture
            && let Some(from) = usize::try_from(row - y).ok().and_then(|row| picture.as_chunks::<{ THUMB.0 }>().0.get(row))
            && let Some(line) = line.get_mut(*x as usize * scale..)
        {
            line.chunks_mut(scale).zip(from).for_each(|(out, p)| out.fill(p | 0xFF00_0000));
        }
    }

    /// The sign, after everything else of line `y`. `cover` keeps what was there; its lines come one after the other.
    pub fn draw_sign(&self, y: usize, line: &mut [u32], cover: &mut Cover) {
        if cover.lines.contains(&y) {
            cover.under.extend(&line[cover.across.clone()]);
            self.put(&self.sign, y, line);
        }
    }

    fn put(&self, items: &[Item], y: usize, line: &mut [u32]) {
        let row = (y / self.scale.1) as i32;
        let scale = self.scale.0;
        for item in items {
            let row = row - item.y;
            match item.kind {
                Kind::Fill { width, height } if (0..height).contains(&row) => {
                    let end = |x: i32| (x.max(0) as usize * scale).min(line.len());
                    let (from, to) = (end(item.x), end(item.x + width));
                    for p in &mut line[from..to.max(from)] {
                        *p = over(item.colour, *p);
                    }
                }
                Kind::Ring { across, down } if (-down..=down).contains(&row) => {
                    // In the ellipse, but not in the one a pixel smaller.
                    let is_in = |x: i32, across: i32, down: i32| across > 0 && down > 0 && x * x * down * down + row * row * across * across <= across * across * down * down;
                    for x in (-across..=across).filter(|x| is_in(*x, across, down) && !is_in(*x, across - 1, down - 1)) {
                        if let Ok(x) = usize::try_from(item.x + x) && let Some(p) = line.get_mut(x * scale..(x + 1) * scale) {
                            p.fill(item.colour);
                        }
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
