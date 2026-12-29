//! Where a file lies on the card, for writing it past the file system.

use alloc::vec::Vec;

/// Blocks one after the other on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub start: u32,
    pub count: u32,
}

/// Where a file's blocks are, in their order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room(pub Vec<Run>);

impl Room {
    pub fn blocks(&self) -> usize {
        self.0.iter().map(|r| r.count as usize).sum()
    }

    /// The part of the file from block `at` that lies in one piece: its place, and how many.
    pub fn at(&self, mut at: usize) -> Option<Run> {
        for run in &self.0 {
            if at < run.count as usize {
                return Some(Run { start: run.start + at as u32, count: run.count - at as u32 });
            }
            at -= run.count as usize;
        }
        None
    }
}
