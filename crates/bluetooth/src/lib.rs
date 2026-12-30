//! Bluetooth for controllers and keyboards: what is said to the chip (HCI over a serial line, "H4"), how it is started, and what is around.
//! Without the wire and without a clock of its own, so that it runs on the PC, too. Nothing here waits: whatever takes time is `async` and is
//! polled once per turn of the main loop.
//!
//! Numbers of commands and events are those of the Bluetooth Core Specification, volume 4, part E; the chip's own ones (0xFCxx) are as Linux
//! uses them (drivers/bluetooth/btbcm.c).
//!
//! Addresses and names of what is around belong to other people: they stay inside, and nothing here can print them.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod packet;
mod radio;
mod scan;
mod start;

pub use packet::{Packet, Packets};
pub use radio::{Error, Radio, Wire};
pub use scan::{Around, Kind, scan};
pub use start::{About, own_address, start};
