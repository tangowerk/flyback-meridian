//! What the overlay tells of the machine in front, counted only as long as it is there.

use super::{Drawing, LINES, Play, Shot};
use crate::time;
use alloc::boxed::Box;
use luneo_beam_menu::{Count, Sum, Tally, Who};

#[derive(Default)]
pub struct Counts {
    made: Tally,
    fresh: Tally,
    took: u64,
    longest: u32,
    late: u32,
    /// Of the picture that is being drawn, and its next line.
    sum: Sum,
    line: usize,
    /// Of the last one that was drawn, with its size.
    last: Option<(Sum, (usize, usize))>,
}

impl Counts {
    pub fn made(&mut self, count: u32, took: u64) {
        self.made.add(count, time::micros());
        (self.took, self.longest) = (self.took + took, self.longest.max(took as u32));
    }

    pub fn late(&mut self, is_late: bool) {
        self.late = self.late.wrapping_add(is_late as u32);
    }

    /// Looks at so many lines more of the picture, right after they were drawn: they are in the cache then.
    fn read(&mut self, shot: &Shot, (width, height): (usize, usize), lines: usize) {
        let (pixels, last) = (shot.pixels(), (self.line + lines).min(height));
        // Line by line: how many there are in one turn is chance.
        for line in pixels.get(self.line * width..last * width).unwrap_or(&[]).chunks(width.max(1)) {
            self.sum.add(line);
        }
        self.line = last;
    }
}

impl Play {
    /// Whether somebody wants to know.
    pub fn count(&mut self, on: bool) {
        if on != self.counts.is_some() {
            self.counts = on.then(Box::default);
        }
    }

    /// Who has the TV set, and what was counted since the last look; `None`: none of the machines here.
    pub fn counted(&mut self, paused: bool) -> Option<(Who, Count)> {
        self.before?;
        let period = if self.pace.locked { self.pace.display } else { self.pace.machine };
        let id = self.opened().next().map_or(0, |o| o.id);
        let c = self.counts.as_mut()?;
        let who = if paused || self.frozen || period == 0 { Who::Still } else { Who::Program { id, wanted: (1_000_000_000_000 / period) as u32 } };
        Some((who, Count { made: c.made, fresh: c.fresh, took: c.took, longest: c.longest, late: c.late, ..Count::default() }))
    }

    /// The last look is over.
    pub fn counts_anew(&mut self) {
        if let Some(c) = &mut self.counts {
            c.longest = 0;
        }
    }

    /// In every turn in which something was drawn.
    pub(super) fn compare(&mut self) {
        let Some(c) = &mut self.counts else { return };
        let size = self.drawn.1;
        c.read(&self.drawn.0, size, LINES);
        if matches!(self.drawing, Drawing::None) {
            // It has fewer lines on the screen than of its own, or the graphics chip was faster.
            c.read(&self.drawn.0, size, size.1);
            let this = Some((core::mem::take(&mut c.sum), size));
            c.fresh.add((c.last.is_some() && c.last != this) as u32, time::micros());
            (c.last, c.line) = (this, 0);
        }
    }

    pub(super) fn compares_anew(&mut self) {
        if let Some(c) = &mut self.counts {
            (c.sum, c.line) = (Sum::default(), 0);
        }
    }
}
