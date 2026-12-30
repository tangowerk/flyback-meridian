//! The state that a game keeps by itself while it goes on: its machine only waits until there is a copy, which becomes a file bit by bit, beside
//! the pictures. Until that is whole the one before stays on the card. All others are made at once: somebody waits for them, or there are no more pictures.

use super::{Keep, Order};
use crate::{heap, time};
use alloc::{sync::Arc, vec::Vec};
use luneo_beam_saves::{Head, Packer};

/// Of the state, with each picture: less than 1 ms. All of the largest one takes some seconds.
const PIECE: usize = 128 << 10;
/// What the kernel wants to have left beside it.
const LEFT: usize = 16 << 20;

#[derive(Default)]
pub struct Later {
    packer: Option<Packer<Vec<u8>>>,
    /// Tests stop it here.
    #[cfg(feature = "test-keys")]
    pub stands: bool,
    /// How long the machine has waited for a state, in us.
    pub waited: u64,
    /// The longest it took beside a picture.
    pub longest: u64,
}

impl Later {
    /// False: there is no room for a copy.
    pub fn begin(&mut self, head: &Head, picture: &[u32], width: usize, state: &[u8]) -> bool {
        // An older one is of no use beside this one.
        (self.packer, self.longest) = (None, 0);
        // The copy, and a file as large, which moves once when it grows.
        let fits = heap::kernel_free() > 3 * state.len() + LEFT;
        if fits {
            self.packer = Some(Packer::new(head, picture, width, state.to_vec()));
        }
        fits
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
                let is_whole = self.packer.as_mut()?.step(PIECE);
                let file = if is_whole { self.packer.take().map(|p| Arc::new(p.finish())) } else { None };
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
