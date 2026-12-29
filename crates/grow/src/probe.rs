//! Finds cards that are smaller than they say, before anything of value goes there. Behind their real end these forget what is written, or
//! write it over something at the beginning, where the old partition is.
//!
//! So nothing is written before it is known what was there. What such a card gives at a place behind its end is what it has at the beginning: written back
//! to the same place it repairs what was hit. And the places are chosen so that this isn't needed for the usual ones, which leave out the
//! upper bits of the number: one bit is set in each number that the old partition's have not.

use crate::{BLOCK, Disk, Error, Progress, Reason, Result, table::Place, whole};
use alloc::{vec, vec::Vec};

/// Spread over the card, beside those that find each size a card may really have.
const SPREAD: u64 = 32;

/// Whether the old partition is there again where a smaller card would have it. Only reads.
pub fn repeats<D: Disk>(disk: &mut D, old: Place, blocks: u64) -> Result<(), D::Error> {
    let first = whole(disk, old.from)?;
    for size in (0..32).map(|n| 1u64 << n).filter(|size| *size > old.end() && size + (old.from as u64) < blocks) {
        if whole(disk, size as u32 + old.from)? == first {
            return Err(Reason::Smaller.into());
        }
    }
    Ok(())
}

pub struct Probes {
    places: Vec<u32>,
    seed: u32,
}

impl Probes {
    pub fn new(old: Place, blocks: u64, seed: u32) -> Self {
        let blocks = blocks.min(u32::MAX as u64);
        // No number below it has this bit and is one of the old partition.
        let bit = old.end().next_power_of_two();
        let low = bit + 4099;
        // A card of 2^n blocks has all of these that are larger in the same place as the first one.
        let sizes = (0..32).map(|n| 1u64 << n).filter(|size| *size > bit).map(|size| size + low);
        let spread = (0..SPREAD).map(|i| (bit + (blocks.saturating_sub(bit)) * i / SPREAD + 77 * i) | bit);
        // The very last one that has the bit.
        let last = if (blocks - 1) & bit != 0 { blocks - 1 } else { ((blocks - 1) & !(2 * bit - 1)).wrapping_sub(1) };
        let mut places: Vec<u32> = [low, last].into_iter().chain(sizes).chain(spread).filter(|at| *at < blocks && *at >= bit).map(|at| at as u32).collect();
        // The one that others would hit is written before them.
        places.sort_unstable();
        places.dedup();
        Self { places, seed }
    }

    /// Every block is another one, every time.
    fn pattern(&self, at: u32) -> [u8; BLOCK] {
        let mut x = at.wrapping_mul(0x9E37_79B1) ^ self.seed ^ 0x5BD1_E995;
        let mut block = [0; BLOCK];
        for word in block.as_chunks_mut().0 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *word = x.wrapping_add(at).to_le_bytes();
        }
        block
    }

    /// Writes all, and looks whether they are there. If not, everything is again as it was.
    pub fn write<D: Disk>(&self, disk: &mut D, tell: &mut dyn FnMut(Progress)) -> Result<(), D::Error> {
        let mut before = vec![[0; BLOCK]; self.places.len()];
        for (at, block) in self.places.iter().zip(&mut before) {
            disk.read(*at, block).map_err(Error::Disk)?;
        }
        tell(Progress::default());
        let mut done = Ok(());
        for at in &self.places {
            done = disk.write(*at, &self.pattern(*at)).map_err(Error::Disk);
            tell(Progress::default());
            if done.is_err() {
                break;
            }
        }
        let done = done.and_then(|()| disk.settle().map_err(Error::Disk)).and_then(|()| self.check(disk, 0, tell));
        if done.is_err() {
            for (at, block) in self.places.iter().zip(&before) {
                // As far as it takes them.
                let _ = disk.write(*at, block);
                tell(Progress::default());
            }
            let _ = disk.settle();
        }
        done
    }

    /// Whether those from block `from` on are still there.
    pub fn check<D: Disk>(&self, disk: &mut D, from: u32, tell: &mut dyn FnMut(Progress)) -> Result<(), D::Error> {
        for at in self.places.iter().filter(|at| **at >= from) {
            let mut block = [0; BLOCK];
            disk.read(*at, &mut block).map_err(Error::Disk)?;
            if block != self.pattern(*at) {
                return Err(Reason::Smaller.into());
            }
        }
        if from == 0 {
            tell(Progress::default());
        }
        Ok(())
    }
}
