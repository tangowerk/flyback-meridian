//! The state that a game keeps by itself while it goes on: its machine only waits until there is a copy, which becomes a file bit by bit, beside
//! the pictures. Until that is whole the one before stays on the card. All others are made at once: somebody waits for them, or there are no more pictures.

use super::{Keep, Order};
use crate::{heap, time};
use alloc::{sync::Arc, vec::Vec};
use luneo_beam_emu::state::Sealing;
use luneo_beam_saves::{Head, Packer};

/// Of the state, with each picture: less than 1 ms. All of the largest one takes some seconds.
const PIECE: usize = 128 << 10;
/// The sum of the state is quicker than packing it.
const SUMMED: usize = 1 << 20;
/// What the kernel wants to have left beside it.
const LEFT: usize = 16 << 20;

/// Whether the file can grow once more. The kernel must never run out of memory.
fn has_room<S>(packer: &Packer<S>) -> bool
where
    S: AsRef<[u8]>,
{
    heap::kernel_free() > packer.grows_to(SUMMED) + LEFT / 2
}

/// The file at once. Nothing in it: there is no state, as the machine has too much in its memory, or no room for the file.
pub fn packed(head: &Head, picture: &[u32], width: usize, state: &[u8]) -> Vec<u8> {
    let mut packer = Packer::new(head, picture, width, state);
    while !state.is_empty() && has_room(&packer) {
        if packer.step(SUMMED) {
            // As it is, if packing was of no use: then what is packed goes first.
            return if heap::kernel_free() + packer.room() > state.len() + LEFT / 2 { packer.finish() } else { Vec::new() };
        }
    }
    Vec::new()
}

#[derive(Default)]
pub struct Later {
    packer: Option<Packer<Vec<u8>>>,
    /// It has no sum yet.
    sealing: Option<Sealing>,
    /// There was no memory for a copy: from now on they are made at once.
    pub no_room: bool,
    /// So another one is wanted.
    pub again: bool,
    /// Tests stop it here.
    #[cfg(feature = "test-keys")]
    pub stands: bool,
    /// How long the machine has waited for a state, in us.
    pub waited: u64,
    /// The longest it took beside a picture.
    pub longest: u64,
}

impl Later {
    /// `state`: maybe without its sum.
    pub fn begin(&mut self, head: &Head, picture: &[u32], width: usize, state: &[u8]) {
        // An older one is of no use beside this one.
        (self.packer, self.longest) = (None, 0);
        // The copy, and what the file is thought to need: about half of it, and that once more when it grows.
        if state.is_empty() {
            // Its memory is too full for one.
        } else if heap::kernel_free() > 2 * state.len() + LEFT {
            (self.packer, self.sealing) = (Some(Packer::new(head, picture, width, state.to_vec())), Some(Sealing::default()));
        } else {
            (self.no_room, self.again) = (true, true);
        }
    }

    /// Core 1 has done this. Returns a file that is whole now; `can`: whether anybody could take it.
    pub fn after(&mut self, order: &Order, can: bool) -> Option<Arc<Vec<u8>>> {
        match order {
            // Of another machine, or older than the one that was made at once.
            Order::Load(..) | Order::Keep(Keep::Auto, _, false) => self.packer = None,
            #[cfg(feature = "test-keys")]
            Order::Picture | Order::Run(_) if self.stands => {}
            Order::Picture | Order::Run(_) if can => {
                let start = time::micros();
                let packer = self.packer.as_mut()?;
                if !has_room(packer) {
                    (self.packer, self.no_room, self.again) = (None, true, true);
                    return None;
                }
                let mut file = None;
                if let Some(sealing) = &mut self.sealing {
                    if sealing.step(packer.state(), SUMMED) {
                        self.sealing = None;
                    }
                } else if packer.step(PIECE) {
                    file = self.packer.take().map(|p| Arc::new(p.finish()));
                }
                self.longest = self.longest.max(time::micros() - start);
                return file;
            }
            _ => {}
        }
        None
    }

    #[cfg(feature = "test-keys")]
    pub fn is_packing(&self) -> bool {
        self.packer.is_some()
    }

    /// There won't be more pictures. True: a state is lost by that.
    pub fn stop(&mut self) -> bool {
        self.packer.take().is_some()
    }
}
