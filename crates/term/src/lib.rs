//! The screen of Flyback: draws a `Transcript` in amber, one colour in four brightnesses; only the
//! screens of other computers keep their own.
//!
//! A `Screen` lays the visible part out as a list of rectangles and letters. Every line of the picture has a key made of
//! what lies on it. Whoever keeps the keys of the lines on a page only draws those that differ, whatever the change was: a typed
//! letter, the pointer, scrolling. Plain computation, so that it runs on a PC too; crates/kernel/src/home.rs shows it.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod cells;
pub mod font;
mod foot;
mod frame;
mod geometry;
mod pointer;
mod layout;
pub mod sample;
mod screen;
mod strip;

pub use cells::Faces;
/// The wide letters, for others that write over a picture.
pub use font::{DOTS, index as letter, wide as letters};
pub use foot::{Row as StatusRow, SONG_BAR, arrange as status_row};
pub use frame::Hit;
pub use geometry::Geometry;
pub use pointer::{Image, image as pointer};
pub use screen::Screen;
pub use strip::{MENU, Row as BarRow, Strip, arrange as bar_row, depth, menu_place};

use flyback_home::Ink;

/// Nearly black, as a tube that is switched on.
pub const GROUND: u32 = 0x0A_0602;

/// Below what the pointer is on, if a click does something with it: darker than `Ink::Shade`, which the focus has.
pub const HOVER: u32 = 0x22_1505;

pub const fn colour(ink: Ink) -> u32 {
    match ink {
        Ink::Shade => 0x3A_2408,
        Ink::Dim => 0xA8_6410,
        Ink::Normal => 0xFF_A820,
        Ink::Bright => 0xFF_E0A0,
    }
}
