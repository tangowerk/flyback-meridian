//! Says what comes from keyboards.

use crate::println;
use luneo_beam_usb::{Key, Pad};

#[derive(Default)]
pub struct Keys;

impl Keys {
    pub fn new() -> Self {
        Self
    }
}

impl Keys {
    pub fn push(&self, key: Key, down: bool) {
        println!("key: {key:?} {down}");
    }

    pub fn move_mouse(&self, x: i16, y: i16, wheel: i16) {
        println!("mouse: {x} {y} {wheel}");
    }

    pub fn set_device(&self, device: Option<((u16, u16), &str)>) {
        println!("keys from: {device:?}");
    }

    pub fn plug_pad(&self) -> Option<usize> {
        None
    }

    pub fn unplug_pad(&self, _: usize) {}

    pub fn update_pad(&self, _: usize, _: Pad) {}
}
