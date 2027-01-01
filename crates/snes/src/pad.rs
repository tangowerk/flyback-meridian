//! What is plugged in at the front: controllers, or a mouse. Both say their buttons one after the other.

use crate::state::{Keep, Keeper};

/// Buttons in the order in which a controller says them, the first one highest.
pub mod buttons {
    pub const B: u16 = 0x8000;
    pub const Y: u16 = 0x4000;
    pub const SELECT: u16 = 0x2000;
    pub const START: u16 = 0x1000;
    pub const UP: u16 = 0x0800;
    pub const DOWN: u16 = 0x0400;
    pub const LEFT: u16 = 0x0200;
    pub const RIGHT: u16 = 0x0100;
    pub const A: u16 = 0x0080;
    pub const X: u16 = 0x0040;
    pub const L: u16 = 0x0020;
    pub const R: u16 = 0x0010;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    None,
    Pad(u16),
    /// How far it was moved, and its two buttons.
    Mouse { x: i16, y: i16, left: bool, right: bool },
}

impl Default for Device {
    fn default() -> Self {
        Device::Pad(0)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Port {
    pub device: Device,
    shift: u32,
    strobe: bool,
    /// Of the mouse: 0 to 2.
    speed: u8,
    /// What it was moved and hasn't said yet.
    moved: [i16; 2],
}

impl Keep for Port {
    fn keep(&mut self, k: &mut Keeper) {
        // Who is plugged in is no part of a state.
        let Self { device: _, shift, strobe, speed, moved } = self;
        shift.keep(k);
        strobe.keep(k);
        speed.keep(k);
        k.refuse_if(*speed > 2);
        moved.keep(k);
    }
}

impl Port {
    /// What it is from this picture on.
    pub fn set(&mut self, device: Device) {
        self.device = device;
        if let Device::Mouse { x, y, .. } = device {
            self.moved = [self.moved[0].saturating_add(x), self.moved[1].saturating_add(y)];
        }
    }

    fn take(&mut self) {
        self.shift = match self.device {
            Device::None => 0,
            // After its sixteen it says 1.
            Device::Pad(held) => (held as u32) << 16 | 0xFFFF,
            Device::Mouse { left, right, .. } => {
                let mut way = |n: usize| {
                    let far = core::mem::take(&mut self.moved[n]) as i32 * [2, 3, 4][self.speed as usize % 3] / 2;
                    (far.unsigned_abs().min(127) as u8 | if far < 0 { 0x80 } else { 0 }) as u32
                };
                let (down, across) = (way(1), way(0));
                (right as u32) << 23 | (left as u32) << 22 | (self.speed as u32) << 20 | 1 << 16 | down << 8 | across
            }
        };
    }

    pub fn strobe(&mut self, on: bool) {
        if self.strobe && !on {
            self.take();
        }
        self.strobe = on;
    }

    /// The next bit.
    pub fn read(&mut self) -> u8 {
        if self.strobe {
            if matches!(self.device, Device::Mouse { .. }) {
                self.speed = (self.speed + 1) % 3;
            }
            self.take_first();
            return (self.shift >> 31) as u8;
        }
        let bit = (self.shift >> 31) as u8;
        self.shift = self.shift << 1 | !matches!(self.device, Device::None) as u32;
        bit
    }

    /// While it is asked it always says its first button.
    fn take_first(&mut self) {
        if let Device::Pad(held) = self.device {
            self.shift = (held as u32) << 16 | 0xFFFF;
        } else {
            self.shift = 0;
        }
    }

    /// The sixteen that the console reads by itself.
    pub fn sixteen(&mut self) -> u16 {
        self.strobe = false;
        self.take();
        (0..16).fold(0, |all, _| all << 1 | self.read() as u16)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Ports(pub [Port; 2]);

impl Keep for Ports {
    fn keep(&mut self, k: &mut Keeper) {
        self.0.iter_mut().for_each(|p| p.keep(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_says_its_buttons() {
        let mut port = Port::default();
        port.set(Device::Pad(buttons::B | buttons::START | buttons::R));
        port.strobe(true);
        assert_eq!((port.read(), port.read()), (1, 1));
        port.strobe(false);
        let said: Vec<u8> = (0..18).map(|_| port.read()).collect();
        assert_eq!(said, [1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 1]);
        assert_eq!(port.sixteen(), buttons::B | buttons::START | buttons::R);
        port.set(Device::None);
        assert_eq!((port.sixteen(), port.read()), (0, 0));
    }

    #[test]
    fn a_mouse_says_how_far() {
        let mut port = Port::default();
        port.set(Device::Mouse { x: -3, y: 200, left: true, right: false });
        assert_eq!(port.sixteen(), 0x0041);
        assert_eq!((0..16).fold(0u16, |all, _| all << 1 | port.read() as u16), 0x7F83);
        // Asked while it is held it gets faster.
        port.strobe(true);
        port.read();
        port.strobe(false);
        assert_eq!(port.sixteen(), 0x0051);
        assert_eq!((0..16).fold(0u16, |all, _| all << 1 | port.read() as u16), 0);
    }

    use alloc::vec::Vec;
}
