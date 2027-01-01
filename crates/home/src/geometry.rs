//! Where a mode's picture is on the tube and how large, and what the sender of a PC's picture does to it there: as numbers with names, for whoever types them.

use alloc::vec::Vec;

/// Steps to the right and down, and tenths of a percent.
pub const PLACE: [&str; 4] = ["x", "y", "width", "height"];
/// Pixels that stay black at each side, then the bends.
pub const SHAPE: [&str; 8] = ["left", "right", "top", "bottom", "pincushion", "trapezoid", "slant", "bow"];
/// What the second one is for, where there is nothing that has it.
pub const FOR_PC: &str = "Only the picture of a PC has that: black at its sides, and bends that make them straight";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub mode: &'static str,
    /// The picture has this mode now.
    pub is_on: bool,
    /// As `PLACE` or `SHAPE` names them. Empty: this mode has none.
    pub values: Vec<i16>,
}
