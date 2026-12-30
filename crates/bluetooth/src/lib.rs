//! Bluetooth for controllers and keyboards: what is said to the chip (HCI over a serial line, "H4"), how it is started, and what is around.
//! Devices speak one of two languages: the newer Low Energy (link.rs, pairing.rs, attributes.rs) or the older one, here called classic (classic.rs, channels.rs,
//! sdp.rs).
//!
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

mod attributes;
mod channels;
mod classic;
mod curve;
mod desk;
mod link;
mod packet;
mod pairing;
mod radio;
mod scan;
mod sdp;
mod secret;
mod serve;
mod start;
mod typed;

pub use attributes::{Input, Use};
pub use desk::{Desk, Found, News, Wish};
pub use link::Peer;
pub use pairing::{Bond, Proof};
pub use packet::{Packet, Packets};
pub use radio::{Error, Radio, Wire};
pub use scan::Kind;
#[cfg(feature = "count")]
pub use scan::{Around, scan};
pub use serve::run;
pub use start::{About, own_address, start};
