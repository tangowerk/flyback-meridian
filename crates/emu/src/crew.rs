//! More than one processor for one machine, and the graphics chip.

use core::ops::Range;

/// A piece of work for one processor.
pub type Job<'a> = &'a mut (dyn FnMut() + Send);

/// Processors that help with a picture. What comes out must never depend on how many there are, or on who is faster: a machine splits
/// its work so that no piece needs what another one makes, e.g. it draws the picture before while it computes this one.
pub trait Crew {
    /// How many jobs run at the same time, 1 if nobody helps.
    fn hands(&self) -> usize;

    /// Does all of them and returns when the last one is done. The first is done by whoever calls. The jobs themselves have no crew.
    fn work(&self, jobs: &mut [Job]);

    /// The graphics chip, for an app that said it needs it (`About::draws`). `None`: there is none.
    fn chip(&self) -> Option<&dyn Chip> {
        None
    }
}

/// What the graphics chip does in one go: a list that sorts triangles into tiles, and one that draws those. Addresses as the chip sees them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Draw {
    /// From the first byte of the list to behind its last one.
    pub bin: [u32; 2],
    pub render: [u32; 2],
    /// Memory for the lists of the tiles, and more if that isn't enough: address and size.
    pub lists: [u32; 2],
    pub more: [u32; 2],
    /// Memory for the state of the tiles.
    pub state: u32,
}

/// The graphics chip of the device, for an app that makes its programs and lists itself. It only sees the memory of the app, at the lowest 32 bits of
/// the addresses that the app knows. Whatever else a list wants to read or write ends the app, and so does one that isn't done in time.
pub trait Chip: Sync {
    /// Does one after the other and returns when the last one is done. At most [`DRAWS`].
    fn draw(&self, jobs: &[Draw]);

    /// The chip sees what was written at these addresses, and whoever reads there sees what the chip has written.
    fn share(&self, memory: Range<usize>);

    /// A clock.
    fn micros(&self) -> u64;
}

pub const DRAWS: usize = 16;

/// Nobody helps: one after the other.
pub struct Alone;

impl Crew for Alone {
    fn hands(&self) -> usize {
        1
    }

    fn work(&self, jobs: &mut [Job]) {
        jobs.iter_mut().for_each(|job| job());
    }
}
