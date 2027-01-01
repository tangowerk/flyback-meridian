//! The chip with the 128 bytes of memory, two ports and the timer.

use crate::state::kept;

#[derive(Clone)]
pub struct Riot {
    pub ram: [u8; 128],
    /// What the program sends, and on which pins it does.
    pub out: [u8; 2],
    pub sends: [u8; 2],
    /// What is at the pins from outside: the controllers, the switches.
    pub pins: [u8; 2],
    pub timer: u8,
    /// Cycles from one count to the next, and until the next one.
    every: u16,
    left: u16,
    /// It has gone through 0: it counts every cycle until somebody looks.
    is_through: bool,
    /// Just now: then a look changes nothing.
    now: bool,
    /// The uppermost pin of port A had the edge that is waited for, and which that is.
    edge: bool,
    is_rising: bool,
    was: bool,
}
kept!(Riot { ram out sends pins timer every left is_through now edge is_rising was });

impl Default for Riot {
    fn default() -> Self {
        // What is in memory when it is switched on is chance. Programs that forget to clear it find the same each time.
        Self { ram: core::array::from_fn(|i| (i as u8).wrapping_mul(0x6D) ^ 0x5A), out: [0; 2], sends: [0; 2], pins: [0xFF; 2], timer: 0x7B, every: 1024, left: 400, is_through: false, now: false, edge: false, is_rising: false, was: true }
    }
}

impl Riot {
    #[inline(always)]
    pub fn tick(&mut self) {
        self.now = false;
        if self.is_through {
            self.timer = self.timer.wrapping_sub(1);
            self.left = if self.left <= 1 { self.every } else { self.left - 1 };
            return;
        }
        self.left -= 1;
        if self.left == 0 {
            self.left = self.every;
            self.timer = self.timer.wrapping_sub(1);
            (self.is_through, self.now) = (self.timer == 0xFF, self.timer == 0xFF);
        }
    }

    /// What is at the pins: a pin that is sent to is as it is sent, unless somebody outside pulls it down.
    pub fn port(&self, port: usize) -> u8 {
        (self.out[port] | !self.sends[port]) & if port == 0 { self.pins[0] } else { self.pins[1] | self.sends[1] }
    }

    fn look_for_edge(&mut self) {
        let is = self.port(0) & 0x80 != 0;
        self.edge |= is != self.was && is == self.is_rising;
        self.was = is;
    }

    pub fn read(&mut self, at: u16) -> u8 {
        match at & 7 {
            0 => self.port(0),
            1 => self.sends[0],
            2 => self.port(1),
            3 => self.sends[1],
            4 | 6 => {
                if !self.now {
                    self.is_through = false;
                }
                self.timer
            }
            _ => {
                let flags = (self.is_through as u8) << 7 | (self.edge as u8) << 6;
                self.edge = false;
                flags
            }
        }
    }

    pub fn write(&mut self, at: u16, value: u8) {
        match at & 0x17 {
            0x14..=0x17 => {
                self.every = [1, 8, 64, 1024][at as usize & 3];
                // The first count comes with the next cycle.
                (self.timer, self.left, self.is_through) = (value, 1, false);
            }
            n if n & 4 != 0 => self.is_rising = at & 1 != 0,
            n => {
                let port = (n >> 1 & 1) as usize;
                if n & 1 == 0 { self.out[port] = value } else { self.sends[port] = value }
                self.look_for_edge();
            }
        }
    }

    pub fn hold(&mut self, pins: [u8; 2]) {
        self.pins = pins;
        self.look_for_edge();
    }

    pub fn check(&self) -> bool {
        matches!(self.every, 1 | 8 | 64 | 1024) && (1..=1024).contains(&self.left)
    }
}
