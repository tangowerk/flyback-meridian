//! Rectangles and letters, for apps that don't need more.

/// The font of Flyback's start screen: ASCII by Daniel Hepper (github.com/dhepper/font8x8, public domain), the rest and some corrections are ours.
/// Eight lines a letter, the left dot in the lowest bit.
static LETTERS: &[u8; (95 + MORE.len()) * 8] = include_bytes!("letters.bin");
/// Behind ASCII. The first one stands for all that isn't here.
const MORE: [char; 19] = ['\u{FFFD}', 'Ä', 'Ö', 'Ü', 'ä', 'ö', 'ü', 'ß', '€', '°', '§', '·', '…', '–', '→', '←', '↑', '↓', '✓'];

/// A picture to draw into. What lies outside of it isn't drawn.
///
/// ```
/// use flyback_app::Canvas;
///
/// let mut pixels = vec![0; 320 * 256];
/// let mut canvas = Canvas::new(&mut pixels, 320);
/// canvas.fill(0, 0, 320, 256, 0x10_1030);
/// canvas.text(16, 16, 2, 0xFF_C040, "Hello");
/// assert_eq!(Canvas::wide(2, "Hello"), 80);
/// ```
pub struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: usize,
}

impl<'a> Canvas<'a> {
    pub fn new(pixels: &'a mut [u32], width: usize) -> Self {
        Self { pixels, width: width.max(1) }
    }

    pub fn width(&self) -> i32 {
        self.width as i32
    }

    pub fn height(&self) -> i32 {
        (self.pixels.len() / self.width) as i32
    }

    /// A rectangle of one color, 0xRRGGBB.
    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        let range = |from: i32, len: i32, most: i32| from.clamp(0, most) as usize..from.saturating_add(len).clamp(from.clamp(0, most), most) as usize;
        let (xs, ys) = (range(x, width, self.width()), range(y, height, self.height()));
        self.pixels.chunks_exact_mut(self.width).take(ys.end).skip(ys.start).for_each(|line| line[xs.clone()].fill(color));
    }

    /// One line of text; each letter is 8 dots wide and high, and a dot `size` pixels. On a TV set that shows interlaced lines (more than 288 of them)
    /// a dot has to be two lines high at least, or it flickers.
    pub fn text(&mut self, x: i32, y: i32, size: i32, color: u32, text: &str) {
        for (i, c) in text.chars().enumerate() {
            let n = match c {
                ' '..='~' => c as usize - ' ' as usize,
                _ => 95 + MORE.iter().position(|m| *m == c).unwrap_or(0),
            };
            for (row, dots) in LETTERS[n * 8..][..8].iter().enumerate() {
                for column in (0..8).filter(|column| dots >> column & 1 != 0) {
                    self.fill(x + (i as i32 * 8 + column) * size, y + row as i32 * size, size, size, color);
                }
            }
        }
    }

    /// How wide `text` draws this.
    pub fn wide(size: i32, text: &str) -> i32 {
        text.chars().count() as i32 * 8 * size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{vec, vec::Vec};

    #[test]
    fn nothing_is_drawn_outside() {
        let mut pixels = vec![0; 10 * 4];
        let mut canvas = Canvas::new(&mut pixels, 10);
        canvas.fill(8, 3, 100, 100, 1);
        canvas.fill(-5, -5, 6, 6, 2);
        canvas.fill(3, 3, -2, 5, 3);
        canvas.fill(i32::MIN, 0, i32::MAX, 1, 4);
        canvas.fill(20, 9, 5, 5, 5);
        canvas.text(-3, -3, 3, 6, "");
        canvas.text(i32::MAX / 2, 0, 1, 7, "x");
        let drawn: Vec<_> = pixels.iter().enumerate().filter(|(_, p)| **p != 0).map(|(i, p)| (i, *p)).collect();
        assert_eq!(drawn, [(0, 2), (38, 1), (39, 1)]);
    }

    #[test]
    fn letters() {
        let mut pixels = vec![0; 32 * 8];
        Canvas::new(&mut pixels, 32).text(0, 0, 1, 1, "Iß✓☃");
        let dots = |n: usize| pixels.iter().enumerate().filter(|(i, p)| i % 32 / 8 == n && **p != 0).count();
        assert!((0..4).all(|n| (8..50).contains(&dots(n))), "{:?}", [dots(0), dots(1), dots(2), dots(3)]);
    }
}
