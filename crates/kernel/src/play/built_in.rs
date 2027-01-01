//! What a guest without a file finds around it: the made-up system of crates/emu/src/probe.rs, which only kernels for tests have in themselves. All
//! others are apps, and have the same in their program (crates/apps).

use crate::{cores, heap, time};
use alloc::vec::Vec;
use flyback_emu::{self as emu, desk::{Desk, Host}};

/// As a guest: the one in its room.
pub fn desk() -> &'static mut Desk {
    heap::own_root(|| Desk::new(emu::built_in)).expect("not a guest")
}

/// As a guest: lets the probe damage its answer.
pub fn spoil(answer: &mut Vec<u8>) {
    desk().spoil(answer);
}

pub struct Here;

impl Host for Here {
    fn canvas(&self, side: usize, pixels: usize) -> Option<&'static mut [u32]> {
        heap::canvas(side, pixels)
    }

    fn micros(&self) -> u64 {
        time::micros()
    }

    fn used(&self) -> usize {
        heap::used()
    }

    fn free(&self) -> usize {
        heap::free()
    }

    fn crew(&self) -> &dyn emu::Crew {
        &cores::Helpers
    }

    fn zone(&self) -> Option<emu::Zone> {
        heap::zone()
    }
}
