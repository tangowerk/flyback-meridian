//! Flyback itself: what its parts know of each other. The shell (`crates/shell`) asks a `World` for files,
//! guests and settings and keeps a `Transcript`; the screen (`crates/term`) draws one and says what lies where; the kernel is the
//! `World`. Only plain data and traits here: every part can be tested on a PC without the others.
#![no_std]
extern crate alloc;

mod address;
mod air;
pub mod bar;
mod cells;
pub mod dns;
mod door;
mod geometry;
mod gift;
mod marked;
mod net;
mod pass;
pub mod places;
pub mod stan;
mod status;
mod transcript;
mod visits;
pub mod wifi;
mod world;
pub use flyback_app::Layout;
pub use flyback_process as process;
mod zone;

pub use address::*;
pub use air::*;
pub use bar::{Bar, BarSpot, Menus, Section, Sheet, Wish};
pub use cells::*;
pub use door::*;
pub use geometry::*;
pub use gift::*;
pub use flyback_synth::{Event, Tick, Voice};
pub use marked::*;
pub use net::*;
pub use pass::*;
pub use stan::Stan;
pub use status::*;
pub use transcript::*;
pub use visits::*;
pub use wifi::{Tune, Wave, Wifi};
pub use world::*;
pub use zone::*;
