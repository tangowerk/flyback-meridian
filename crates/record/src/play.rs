//! Pictures of the events again.

use crate::{Event, Field, Nonsense, Shape, pack::Unpacker};
use alloc::vec::Vec;

/// One that is whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    pub at: u64,
    pub time_us: u64,
    pub seq: u32,
    pub field: Field,
}

#[derive(Default)]
pub struct Player {
    shape: Shape,
    /// As the screen would have it: interlaced both fields, each as it was shown last.
    pixels: Vec<u32>,
    /// The one that is coming, how many of its lines are there, and what they need.
    coming: Option<(Shown, usize, Unpacker)>,
}

impl Player {
    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// 0xRRGGBB, line by line.
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// Sound is nothing to it. Returns a picture as soon as it is whole.
    pub fn play(&mut self, event: &Event) -> Result<Option<Shown>, Nonsense> {
        let (width, height) = (self.shape.width as usize, self.shape.height as usize);
        match event {
            Event::Mode { shape, .. } => {
                (self.shape, self.coming) = (*shape, None);
                self.pixels.clear();
                self.pixels.resize(shape.width as usize * shape.height as usize, 0);
            }
            Event::Picture { at, time_us, seq, field } => {
                if self.coming.is_some() || self.pixels.is_empty() || (*field != Field::All) != self.shape.interlaced {
                    return Err(Nonsense);
                }
                self.coming = Some((Shown { at: *at, time_us: *time_us, seq: *seq, field: *field }, 0, Unpacker::default()));
            }
            Event::Lines { lines, data } => {
                let (shown, done, unpacker) = self.coming.as_mut().ok_or(Nonsense)?;
                let (first, step) = shown.field.lines();
                let (from, count) = (first + *done * step, *lines as usize);
                if count == 0 || from + (count - 1) * step >= height {
                    return Err(Nonsense);
                }
                let rows = self.pixels[from * width..].chunks_mut(width).step_by(step).take(count);
                if !unpacker.unpack(data, Counted { rows: rows.flatten(), left: count * width }) {
                    return Err(Nonsense);
                }
                *done += count;
            }
            Event::Done(whole) => {
                let (shown, done, _) = self.coming.take().ok_or(Nonsense)?;
                let (first, step) = shown.field.lines();
                if !whole {
                    return Ok(None);
                }
                if done != (height - first).div_ceil(step) {
                    return Err(Nonsense);
                }
                return Ok(Some(shown));
            }
            Event::Sound { .. } | Event::Silence { .. } | Event::End(_) => {}
        }
        Ok(None)
    }
}

/// `Flatten` doesn't know how many there are.
struct Counted<I> {
    rows: I,
    left: usize,
}

impl<I: Iterator> Iterator for Counted<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<I::Item> {
        self.left = self.left.saturating_sub(1);
        self.rows.next()
    }

    fn nth(&mut self, n: usize) -> Option<I::Item> {
        self.left = self.left.saturating_sub(n + 1);
        self.rows.nth(n)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl<I: Iterator> ExactSizeIterator for Counted<I> {}
