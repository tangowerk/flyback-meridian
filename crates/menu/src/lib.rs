//! What a remote at the receiver operates: menu, settings and test images. Plain computation, so that it runs on the PC
//! too (examples/render.rs). The kernel carries out what `Action` says and puts the lines on the screen.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod button;
mod buttons;
mod change;
mod column;
mod files;
mod games;
mod geometry;
mod icons;
mod knobs;
mod letters;
mod lines;
mod image;
mod menu;
mod overlay;
mod settings;
mod states;
mod tone;
mod pace;
pub mod part;
pub mod filing;
mod pull;
mod watch;
pub mod view;

pub use button::Button;
pub use change::words as mode_words;
pub use column::{hit, place};
pub use knobs::{KNOBS, Knob, NAMES as KNOB_NAMES, Place as KnobPlace};
pub use files::{Folder, Item};
pub use geometry::{numbers, percent, shape_numbers};
pub use image::Image;
pub use menu::{Action, Clock, Facts, Menu, Running, Share, Sign, Usb, Around, Device, Line, Opened, Near, Helper};
pub use overlay::{Chip, Count, Meter, Sum, Tally, Who};
pub use settings::{BAUD_STANDARD, FILE_LEN, MODEM_SOUNDS, letters_a_second, PART, SOUND_OUTS, Settings, SoundOut, laced, made_for};
pub use states::{Age, Saved, States};
pub use tone::{Player, Tone};
pub use pace::{Along, Pace, Push};
pub use pull::{Pull, Room};
pub use view::{Cover, Text, View, mix};
