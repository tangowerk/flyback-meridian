//! Wi-Fi with the chip of the Pi 4 (CYW43455): how it is started with its maker's firmware, what is around, and how to join a network. The chip does the
//! radio's work and WPA2's handshake itself; to us it is a card on an SDIO bus that takes commands and frames.
//!
//! Without the bus (`Slot`) and without a clock of its own, so that it runs on the PC, too. Nothing here waits: whatever takes time is `async` and is polled
//! once per turn of the main loop. No number that comes from the chip or from the air is believed.
//!
//! The order of the steps follows embassy's cyw43 (MIT OR Apache-2.0) and Linux's brcmfmac (ISC), where the names of registers and variables are from.
//!
//! Names of networks belong to other people, and passwords to nobody else at all: they stay inside, and nothing here can print them.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod board;
mod bus;
mod desk;
mod frame;
mod found;
#[cfg(feature = "host")]
pub mod router;
mod serve;
mod start;
mod talk;

pub use board::pack;
pub use bus::{Answer, Data, Error, Fault, Order, Slot};
pub use desk::{Desk, Known, News, Wish};
pub use found::{Found, Lock};
pub use serve::run;
pub use start::{About, Files};
