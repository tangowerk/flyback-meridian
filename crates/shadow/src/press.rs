//! From a sheet to a picture, on as many processors as there are.

use alloc::{boxed::Box, vec, vec::Vec};

use crate::look::Look;
use crate::sheet::{Sheet, WIDEST, Work};

/// Whoever does several things at the same time, and is back when all are done.
pub trait Hands {
    fn work(&self, jobs: &mut [&mut (dyn FnMut() + Send)]);
}

/// One after the other.
pub struct One;

impl Hands for One {
    fn work(&self, jobs: &mut [&mut (dyn FnMut() + Send)]) {
        jobs.iter_mut().for_each(|job| job());
    }
}

/// The picture is printed in bands: more of them than processors, as they aren't the same work.
const BANDS: usize = 12;

pub struct Press {
    width: usize,
    height: usize,
    /// Grey values: how much light, from 0 to 255.
    page: Vec<u8>,
    works: Vec<Work>,
    pub(crate) looks: crate::look::Room,
    /// Each line gets a quarter of its neighbours. A TV set shows every other line in a field, and an edge that lies between two of them would tremble.
    pub is_soft: bool,
}

impl Press {
    pub fn new(width: usize, height: usize) -> Self {
        assert!(width <= WIDEST && width.is_multiple_of(8) && height.is_multiple_of(8));
        Self { width, height, page: vec![0; width * height], works: (0..BANDS).map(|_| Work::default()).collect(), looks: Default::default(), is_soft: true }
    }

    pub fn page(&self) -> &[u8] {
        &self.page
    }

    /// The sheet as grey values.
    pub fn print(&mut self, sheet: &Sheet, hands: &dyn Hands) {
        // Whole cells of eight lines, as some looks want them.
        let rows = (self.height / 8).div_ceil(BANDS) * 8;
        let width = self.width;
        let mut jobs: Vec<Box<dyn FnMut() + Send + '_>> = Vec::with_capacity(BANDS);
        for (i, (band, work)) in self.page.chunks_mut(rows * width).zip(&mut self.works).enumerate() {
            jobs.push(Box::new(move || sheet.print(band, width, i * rows, work)));
        }
        run(jobs, hands);
    }

    /// The grey values as colours, 0x00RRGGBB.
    pub fn show(&mut self, look: &Look, out: &mut [u32], hands: &dyn Hands) {
        let (width, height) = (self.width, self.height);
        assert_eq!(out.len(), width * height);
        look.prepare(&self.page, width, &mut self.looks, hands);
        let (page, room, soft) = (&self.page[..], &self.looks, self.is_soft);
        let rows = (height / 8).div_ceil(BANDS) * 8;
        let mut jobs: Vec<Box<dyn FnMut() + Send + '_>> = Vec::with_capacity(BANDS);
        for (i, band) in out.chunks_mut(rows * width).enumerate() {
            jobs.push(Box::new(move || {
                let mut line = [0; WIDEST];
                for (y, out) in band.chunks_exact_mut(width).enumerate().map(|(y, out)| (y + i * rows, out)) {
                    let own = &page[y * width..][..width];
                    let line = &mut line[..width];
                    if soft {
                        let above = &page[y.saturating_sub(1) * width..][..width];
                        let below = &page[(y + 1).min(height - 1) * width..][..width];
                        for (((line, own), above), below) in line.iter_mut().zip(own).zip(above).zip(below) {
                            *line = ((*own as u16 * 2 + *above as u16 + *below as u16 + 2) >> 2) as u8;
                        }
                    } else {
                        line.copy_from_slice(own);
                    }
                    look.line(line, y, room, out);
                }
            }));
        }
        run(jobs, hands);
    }

    /// Shapes of one colour over a picture that is shown already: the lighter one is on the sheet, the more of it.
    pub fn stain(&mut self, sheet: &Sheet, colour: u32, out: &mut [u32], hands: &dyn Hands) {
        self.print(sheet, hands);
        for (out, share) in out.iter_mut().zip(&self.page).filter(|(_, v)| **v > 0) {
            *out = crate::look::colour(*out, colour, *share as f32 / 255.0);
        }
    }
}

pub(crate) fn run(mut jobs: Vec<Box<dyn FnMut() + Send + '_>>, hands: &dyn Hands) {
    let mut jobs: Vec<&mut (dyn FnMut() + Send)> = jobs.iter_mut().map(|j| &mut **j as _).collect();
    hands.work(&mut jobs);
}
