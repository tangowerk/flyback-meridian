//! Real floppy disks, by a device that hears and writes the bare flux (Greaseweazle).
//!
//! Nothing here knows a machine. At the bottom is the device: commands, motor, head, and the times between two changes of the magnetic field (`gw`, `drive`).
//! Above it is what all disks have in common: turns, the cells in them (`flux`), sectors with their sums (`mfm`, `gcr`), how each kind of disk is laid out
//! (`format`), and files (`scp`, `g64`, and plain sectors). `sim` is a made-up device that answers the same protocol, for tests without any hardware.
//!
//! A kind of disk says how many cells a *turn* has, not how long a cell takes: so the same disk can be read and written by drives of 300 and of 360 turns a
//! minute, and everything that is written has the length that this drive's turn really has.
#![no_std]
extern crate alloc;

pub mod drive;
pub mod flux;
pub mod format;
pub mod g64;
pub mod gcr;
pub mod gw;
pub mod mfm;
pub mod scp;
pub mod sim;

pub use drive::{Drive, Kind, Place, Written};
pub use flux::{Bits, Reading, Turn};
pub use format::{Code, FORMATS, Format, Sector, Sectors};
pub use gw::{Device, Fault, Info, Port};
