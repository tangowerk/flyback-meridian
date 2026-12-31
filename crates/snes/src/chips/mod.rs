//! Processors in cartridges.

use crate::cart::Chip;
use crate::state::kept;

#[derive(Clone, Default)]
pub struct Chips {}
kept!(Chips {});

impl Chips {
    pub fn new(_chip: Chip) -> Chips {
        Chips {}
    }

    pub fn read(&mut self, _at: u32, _now: u64) -> u8 {
        0
    }

    pub fn write(&mut self, _at: u32, _value: u8, _now: u64) {}
}
