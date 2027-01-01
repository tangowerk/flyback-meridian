//! What is plugged in: the controller with three buttons, and that with six, which tells of the other ones when it is asked several times in a row.

use flyback_ym2610::kept;

/// Bits of what is held.
pub mod buttons {
    pub const UP: u16 = 1;
    pub const DOWN: u16 = 2;
    pub const LEFT: u16 = 4;
    pub const RIGHT: u16 = 8;
    pub const B: u16 = 0x10;
    pub const C: u16 = 0x20;
    pub const A: u16 = 0x40;
    pub const START: u16 = 0x80;
    pub const Z: u16 = 0x100;
    pub const Y: u16 = 0x200;
    pub const X: u16 = 0x400;
    pub const MODE: u16 = 0x800;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    #[default]
    Nothing,
    Three(u16),
    Six(u16),
}

/// The wire that asks, and the clocks (1.5 ms) after which the controller forgets how often it was asked.
const ASK: u8 = 0x40;
const FORGETS: u64 = 80_000;

#[derive(Clone, Default)]
pub struct Port {
    pub device: Device,
    out: u8,
    /// Which wires the console drives.
    way: u8,
    /// How often the wire went down, and when it changed last.
    asked: u8,
    at: u64,
}

kept!(Port { out way asked at ; device });

impl Port {
    /// As after switching on, with the same thing plugged in.
    pub fn reset(&mut self) {
        *self = Self { device: self.device, ..Self::default() };
    }

    fn asks(&self) -> bool {
        // Nobody drives it: it is up.
        self.way & ASK != 0 && self.out & ASK == 0
    }

    fn change(&mut self, now: u64, f: impl FnOnce(&mut Self)) {
        let before = self.asks();
        f(self);
        if self.asks() != before {
            if now.saturating_sub(self.at) > FORGETS {
                self.asked = 0;
            }
            if self.asks() {
                self.asked = self.asked.saturating_add(1);
            }
            self.at = now;
        }
    }

    pub fn write(&mut self, now: u64, v: u8) {
        self.change(now, |p| p.out = v);
    }

    pub fn set_way(&mut self, now: u64, v: u8) {
        self.change(now, |p| p.way = v);
    }

    pub fn way(&self) -> u8 {
        self.way
    }

    pub fn read(&self, now: u64) -> u8 {
        let asked = if now.saturating_sub(self.at) > FORGETS { self.asks() as u8 } else { self.asked };
        let (held, six) = match self.device {
            Device::Nothing => return self.out & (self.way | 0x80) | 0x7F & !self.way,
            Device::Three(held) => (held, false),
            Device::Six(held) => (held, true),
        };
        let low = if self.asks() {
            let cross = match asked {
                3 if six => 0xF,
                4 if six => 0,
                _ => held as u8 & 3 | 0xC,
            };
            (held >> 2) as u8 & 0x30 | cross
        } else if six && asked == 3 {
            held as u8 & 0x30 | (held >> 8) as u8 & 15
        } else {
            held as u8 & 0x3F
        };
        let pins = !low & 0x3F | if self.asks() { 0 } else { ASK };
        self.out & (self.way | 0x80) | pins & !self.way
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_buttons_come_with_the_third_question() {
        let mut port = Port { device: Device::Six(buttons::X | buttons::A | buttons::UP), ..Port::default() };
        port.write(0, 0x40);
        port.set_way(0, 0x40);
        let mut ask = |from: u64| -> alloc::vec::Vec<u8> {
            (0..8).map(|i| {
                port.write(from + 100 * i, if i & 1 == 0 { 0x40 } else { 0 });
                port.read(from + 100 * i + 10)
            }).collect()
        };
        for from in [1000, 200_000] {
            assert_eq!(ask(from), [0x7E, 0x22, 0x7E, 0x22, 0x7E, 0x20, 0x7B, 0x2F], "from {from}");
        }
        port.device = Device::Three(buttons::START | buttons::C);
        port.write(900_000, 0x40);
        assert_eq!(port.read(900_001), 0x5F);
        port.write(900_002, 0);
        assert_eq!(port.read(900_003), 0x13);
    }

    #[test]
    fn an_empty_port_gives_back_its_eighth_bit() {
        let mut port = Port::default();
        for v in [0x80, 0] {
            port.write(0, v);
            assert_eq!(port.read(10), v | 0x7F);
        }
    }
}
