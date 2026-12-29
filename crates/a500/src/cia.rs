//! The 8520 with its two timers, the counter of lines or pictures, the interrupts and the serial register. One cycle of its clock
//! is five of the chips'. What happens a cycle or two later goes through a pipeline of bits, as Wolfgang Lorenz described the 6526.

/// Bits that move on by one place with every cycle, up to the end of their row.
mod after {
    pub const COUNT_A: u32 = 1;
    pub const COUNT_B: u32 = 1 << 4;
    pub const LOAD_A: u32 = 1 << 8;
    pub const LOAD_B: u32 = 1 << 11;
    pub const ONCE_A: u32 = 1 << 14;
    pub const ONCE_B: u32 = 1 << 15;
    pub const READ: u32 = 1 << 16;
    pub const CLEAR: u32 = 1 << 18;
    pub const FORGET: u32 = 1 << 20;
    pub const FLAG: u32 = 1 << 22;
    pub const PULL: u32 = 1 << 24;
    pub const RELEASE: u32 = 1 << 26;
    pub const TOD: u32 = 1 << 27;
    pub const SERIAL: u32 = 1 << 28;
    /// First places: nothing moves into them.
    pub const FIRST: u32 = COUNT_A | COUNT_B | LOAD_A | LOAD_B | ONCE_A | ONCE_B | READ | CLEAR | FORGET | FLAG | PULL | RELEASE | TOD | SERIAL | 1 << 31;
}
use after::*;

use crate::state::kept;

#[derive(Clone, Debug)]
pub struct Cia {
    /// When it has something to do next, in cycles of the chips.
    pub at: u64,
    /// Cycles done.
    done: u64,
    asleep: bool,
    soon: u32,
    feed: u32,
    counter: [u16; 2],
    latch: [u16; 2],
    control: [u8; 2],
    icr: u8,
    mask: u8,
    seen: u8,
    /// It holds the interrupt line down.
    pub pulls: bool,
    pub serial: u8,
    /// Data and direction of the ports.
    pub port: [u8; 2],
    pub out: [u8; 2],
    tod: u32,
    tod_before: u32,
    tod_since: u64,
    tod_latch: Option<u32>,
    tod_stopped: bool,
    alarm: u32,
    alarmed: bool,
    /// How long a new value of the counter takes to be seen.
    tod_late: u64,
    /// Bits left to be sent.
    bits: u8,
    clock: bool,
    waiting: bool,
}

impl Cia {
    pub fn new(tod_late: u64) -> Self {
        Self {
            at: 5,
            done: 0,
            asleep: false,
            soon: 0,
            feed: 0,
            counter: [0xFFFF; 2],
            latch: [0xFFFF; 2],
            control: [0; 2],
            icr: 0,
            mask: 0,
            seen: 0,
            pulls: false,
            serial: 0,
            port: [0; 2],
            out: [0; 2],
            tod: 0,
            tod_before: 0,
            tod_since: 0,
            tod_latch: None,
            tod_stopped: true,
            alarm: 0,
            alarmed: true,
            tod_late,
            bits: 0,
            clock: false,
            waiting: false,
        }
    }

    /// The RESET line.
    pub fn reset(&mut self, now: u64) {
        let late = self.tod_late;
        *self = Self { done: now / 5, at: (now / 5 + 1) * 5, ..Self::new(late) };
    }

    /// The level of the pins of a port, given what is connected to them.
    pub fn pins(&self, port: usize, outside: u8) -> u8 {
        self.port[port] & self.out[port] | outside & !self.out[port]
    }

    /// The serial line is an output: for the keyboard it is held down.
    pub fn sends(&self) -> bool {
        self.control[0] & 0x40 != 0
    }

    fn wake(&mut self, now: u64) {
        if self.asleep {
            let passed = (now / 5 - self.done) as u16;
            if self.soon & COUNT_A << 3 != 0 {
                self.counter[0] = self.counter[0].wrapping_sub(passed);
            }
            if self.soon & COUNT_B << 3 != 0 {
                self.counter[1] = self.counter[1].wrapping_sub(passed);
            }
            self.done = now / 5;
            self.asleep = false;
        }
        self.at = (self.done + 1) * 5;
    }

    /// Does the cycle that is due at `now`. Whether the interrupt line goes down.
    pub fn run(&mut self, now: u64) -> bool {
        if self.asleep {
            self.wake(now - 5);
        }
        self.done = now / 5;
        let before = (self.soon, self.feed);
        let mut soon = self.soon;
        let mut over = [false; 2];
        for t in 0..2 {
            let (count, load, once, bit) = [(COUNT_A, LOAD_A, ONCE_A, 1), (COUNT_B, LOAD_B, ONCE_B, 2)][t];
            if soon & count << 3 != 0 {
                self.counter[t] = self.counter[t].wrapping_sub(1);
            }
            over[t] = self.counter[t] == 0 && soon & count << 2 != 0;
            if over[t] {
                self.seen &= !bit;
                if (soon | self.feed) & once != 0 {
                    self.control[t] &= !1;
                    soon &= !(count | count << 1 | count << 2);
                    self.feed &= !count;
                }
                if t == 0 && self.control[1] & 0x61 == 0x41 {
                    soon |= COUNT_B << 1;
                }
                soon |= load << 1;
            }
            if soon & load << 1 != 0 {
                self.counter[t] = self.latch[t];
                soon &= !(count << 2);
            }
        }
        if over[0] && self.control[0] & 0x40 != 0 {
            // Every second one is the end of a bit.
            if self.bits > 0 {
                self.clock = !self.clock;
                if !self.clock {
                    self.bits -= 1;
                    if self.bits == 0 {
                        soon |= SERIAL;
                    }
                }
            } else if core::mem::take(&mut self.waiting) {
                (self.bits, self.clock) = (8, true);
            }
        }
        self.icr |= over[0] as u8 | (over[1] as u8) << 1;
        if self.icr_wants(over[0] as u8 | (over[1] as u8) << 1) {
            let shift = (soon & READ == 0) as u32;
            soon |= PULL << shift | FLAG << shift;
        }
        for (bit, flag) in [(TOD, 4), (SERIAL << 2, 8)] {
            if soon & bit != 0 {
                self.icr |= flag;
                if self.mask & flag != 0 {
                    soon |= PULL | FLAG;
                }
            }
        }
        let mut fell = false;
        if soon & (CLEAR << 1 | FORGET << 1 | FLAG << 1 | PULL << 1 | RELEASE) != 0 {
            if soon & CLEAR << 1 != 0 {
                self.icr &= 0x7F;
            }
            if soon & FORGET << 1 != 0 {
                self.icr &= !self.seen;
            }
            if soon & FLAG << 1 != 0 {
                self.icr |= 0x80;
            }
            if soon & PULL << 1 != 0 {
                self.pulls = true;
                fell = true;
            }
            if soon & RELEASE != 0 {
                self.pulls = false;
            }
        }
        self.soon = soon << 1 & !FIRST | self.feed;
        self.at = now + 5;
        if before == (self.soon, self.feed) {
            // Nothing but counting until a timer is nearly over.
            let mut free = u16::MAX;
            for (t, count) in [COUNT_A, COUNT_B].into_iter().enumerate() {
                if self.soon & count << 3 != 0 {
                    free = free.min(self.counter[t].saturating_sub(1));
                }
            }
            if free > 1 {
                self.asleep = true;
                self.at = now + 5 * free as u64;
            }
        }
        fell
    }

    fn icr_wants(&self, flags: u8) -> bool {
        self.mask & flags != 0
    }

    /// Somebody wants to be interrupted by `flag`.
    pub fn hears_flag(&self) -> bool {
        self.mask & 0x10 != 0
    }

    /// The other side of a drive's index or a printer.
    pub fn flag(&mut self, now: u64) {
        self.wake(now);
        self.icr |= 0x10;
        if self.mask & 0x10 != 0 {
            self.soon |= PULL | FLAG;
        }
    }

    /// A byte came in over the serial line.
    pub fn receive(&mut self, now: u64, byte: u8) {
        self.wake(now);
        self.serial = byte;
        self.soon |= SERIAL;
    }

    /// The counter goes on by one.
    pub fn count(&mut self, now: u64) {
        if !self.tod_stopped {
            (self.tod_before, self.tod_since) = (self.tod, now);
            self.tod = (self.tod + 1) & 0xFF_FFFF;
            // The carry into the upper half comes later: for a moment it looks like a smaller number.
            if self.tod & 0xFFF == 0 {
                let whole = core::mem::replace(&mut self.tod, self.tod_before & !0xFFF);
                self.compare(now);
                self.tod = whole;
            }
            self.compare(now);
        }
    }

    fn compare(&mut self, now: u64) {
        let same = self.tod == self.alarm;
        if same && !self.alarmed {
            self.wake(now);
            self.soon |= TOD;
        }
        self.alarmed = same;
    }

    pub fn read(&mut self, now: u64, reg: u8) -> u8 {
        self.wake(now);
        let r = reg as usize;
        match reg {
            0 | 1 => self.pins(r, 0xFF),
            2 | 3 => self.out[r - 2],
            4..=7 => (self.counter[(r - 4) / 2] >> (8 * (r & 1))) as u8,
            8..=10 => {
                let seen = if now > self.tod_since + self.tod_late { self.tod } else { self.tod_before };
                if reg == 10 && self.control[1] & 0x80 == 0 && self.tod_latch.is_none() {
                    self.tod_latch = Some(seen);
                }
                let value = self.tod_latch.unwrap_or(seen);
                if reg == 8 {
                    self.tod_latch = None;
                }
                (value >> (8 * (r - 8))) as u8
            }
            12 => self.serial,
            13 => {
                if self.soon & PULL << 1 != 0 && self.icr & 0x1F != 0 {
                    self.icr |= 0x80;
                }
                if self.pulls {
                    self.soon |= RELEASE;
                }
                self.soon &= !(PULL | PULL << 1);
                self.soon |= CLEAR | FORGET | READ;
                self.seen = self.icr;
                self.icr
            }
            14 => self.control[0] & !0x90,
            15 => self.control[1] & !0x10,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, now: u64, reg: u8, value: u8) {
        self.wake(now);
        let r = reg as usize;
        match reg {
            0 | 1 => self.port[r] = value,
            2 | 3 => self.out[r - 2] = value,
            4..=7 => {
                let t = (r - 4) / 2;
                let (count, load) = [(COUNT_A, LOAD_A), (COUNT_B, LOAD_B)][t];
                let put = |old: u16| if r & 1 == 0 { old & 0xFF00 | value as u16 } else { old & 0xFF | (value as u16) << 8 };
                self.latch[t] = put(self.latch[t]);
                if self.soon & load << 2 != 0 {
                    self.counter[t] = put(self.counter[t]);
                }
                if r & 1 != 0 {
                    if self.control[t] & 1 == 0 {
                        self.soon |= load;
                    }
                    if self.control[t] & 8 != 0 {
                        // The upper half starts a timer that runs once.
                        if self.control[t] & [0x20, 0x60][t] == 0 {
                            self.soon |= count | count << 1 | load;
                            self.feed |= count;
                        }
                        self.control[t] |= 1;
                    }
                }
            }
            8..=10 => {
                let shift = 8 * (r - 8);
                let put = |old: u32| old & !(0xFF << shift) | (value as u32) << shift;
                if self.control[1] & 0x80 != 0 {
                    self.alarm = put(self.alarm);
                } else {
                    self.tod = put(self.tod);
                    self.tod_before = self.tod;
                    match reg {
                        8 => self.tod_stopped = false,
                        10 => self.tod_stopped = true,
                        _ => {}
                    }
                }
                self.compare(now);
            }
            12 => {
                self.serial = value;
                self.waiting = self.control[0] & 0x40 != 0;
            }
            13 => {
                if value & 0x80 != 0 {
                    self.mask |= value & 0x1F;
                } else {
                    self.mask &= !(value & 0x1F);
                }
                if self.mask & self.icr & 0x1F != 0 && !self.pulls && self.soon & READ << 1 == 0 {
                    self.soon |= PULL << 1 | FLAG << 1;
                }
            }
            14 | 15 => {
                let t = r - 14;
                let (count, load, once) = [(COUNT_A, LOAD_A, ONCE_A), (COUNT_B, LOAD_B, ONCE_B)][t];
                let set = |on: bool, bits: u32, all: &mut u32| if on { *all |= bits } else { *all &= !bits };
                let runs = value & 1 != 0 && value & [0x20, 0x60][t] == 0;
                set(runs, count | count << 1, &mut self.soon);
                set(runs, count, &mut self.feed);
                set(value & 8 != 0, once, &mut self.feed);
                if value & 0x10 != 0 {
                    self.soon |= load;
                }
                if t == 0 && (value ^ self.control[0]) & 0x40 != 0 {
                    (self.bits, self.clock, self.waiting) = (0, false, false);
                }
                self.control[t] = value;
            }
            _ => {}
        }
    }
}

kept!(Cia { at done asleep soon feed counter latch control icr mask seen pulls serial port out tod tod_before tod_since tod_latch tod_stopped alarm alarmed tod_late bits clock waiting });

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs it up to `to` and says when the line went down.
    fn run(cia: &mut Cia, to: u64) -> Option<u64> {
        let mut fell = None;
        while cia.at <= to {
            let at = cia.at;
            if cia.run(at) {
                fell.get_or_insert(at);
            }
        }
        fell
    }

    #[test]
    fn a_timer_is_exact_asleep_or_not() {
        for (latch, asked) in [(100u16, false), (100, true), (3, true), (40_000, false)] {
            let mut cia = Cia::new(0);
            cia.write(1, 13, 0x81);
            cia.write(1, 4, latch as u8);
            cia.write(1, 5, (latch >> 8) as u8);
            run(&mut cia, 50);
            cia.write(51, 14, 0x11);
            if asked {
                // Looking at it changes nothing.
                (11..14).for_each(|i| {
                    run(&mut cia, 5 * i);
                    cia.read(5 * i + 1, 4);
                });
            }
            let fell = run(&mut cia, 400_000).unwrap();
            assert_eq!(fell, 50 + 5 * (latch as u64 + 3), "{latch} {asked}");
        }
    }

    #[test]
    fn reading_the_flags_clears_them() {
        let mut cia = Cia::new(0);
        cia.write(1, 13, 0x82);
        cia.write(1, 6, 20);
        cia.write(1, 7, 0);
        cia.write(1, 15, 0x19);
        assert!(run(&mut cia, 1000).is_some() && cia.pulls);
        assert_eq!(cia.read(1001, 13), 0x82);
        run(&mut cia, 1050);
        assert!(!cia.pulls);
        assert_eq!(cia.read(1051, 13), 0);
        // It ran once.
        assert_eq!(cia.read(1051, 15) & 1, 0);
    }

    #[test]
    fn the_counter_can_be_read_in_three_parts() {
        let mut cia = Cia::new(0);
        [(10, 0x12), (9, 0x34), (8, 0xFF)].into_iter().for_each(|(r, v)| cia.write(1, r, v));
        assert_eq!(cia.read(2, 10), 0x12);
        cia.count(3);
        assert_eq!((cia.read(9, 9), cia.read(9, 8)), (0x34, 0xFF));
        assert_eq!((cia.read(9, 9), cia.read(9, 8)), (0x35, 0));
    }
}
