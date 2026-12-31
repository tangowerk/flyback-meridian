//! The 6522: two ports, two timers and the shift register, cycle by cycle. In this machine timer 1 says how long the beam moves, the shift register
//! when it is on, and timer 2 how long a picture is.
//!
//! An access is at the end of its cycle: what is written there is at the pins in the next one.

use crate::state::kept;

/// Bits of the flags of what has happened.
const CA2: u8 = 1;
const CA1: u8 = 2;
const SHIFT: u8 = 4;
const CB1: u8 = 16;
const CB2: u8 = 8;
const T2: u8 = 32;
const T1: u8 = 64;
const ANY: u8 = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Via {
    /// What is written to the ports, and which bits of them are outputs.
    ora: u8,
    orb: u8,
    ddra: u8,
    ddrb: u8,
    acr: u8,
    pcr: u8,
    ifr: u8,
    ier: u8,
    t1: u16,
    t1_latch: u16,
    /// Loaded in the next cycle.
    t1_load: bool,
    /// Has still to say that it is over.
    t1_runs: bool,
    /// What it does to bit 7 of port B.
    t1_high: bool,
    t2: u16,
    t2_latch: u8,
    t2_load: bool,
    t2_runs: bool,
    shift: u8,
    /// Half clocks that are left to shift, and cycles to the next one.
    halves: u8,
    wait: u16,
    /// The last bit that came out.
    out: bool,
    /// CA2 and CB2 as a handshake has left them.
    ca2: bool,
    cb2: bool,
    /// How the lines were.
    ca1: bool,
    pb6: bool,
    /// Timer 2 was started this often: a game does that once for each of its pictures.
    pub starts: u32,
}
kept!(Via { ora orb ddra ddrb acr pcr ifr ier t1 t1_latch t1_load t1_runs t1_high t2 t2_latch t2_load t2_runs shift halves wait out ca2 cb2 ca1 pb6 starts });

impl Default for Via {
    fn default() -> Self {
        Self {
            ora: 0, orb: 0, ddra: 0, ddrb: 0, acr: 0, pcr: 0, ifr: 0, ier: 0, t1: 0xFFFF, t1_latch: 0xFFFF, t1_load: false, t1_runs: false, t1_high: true, t2: 0xFFFF, t2_latch: 0xFF, t2_load: false, t2_runs: false,
            shift: 0, halves: 0, wait: 0, out: true, ca2: true, cb2: true, ca1: true, pb6: true, starts: 0,
        }
    }
}

impl Via {
    /// A reset leaves timers and shift register as they are.
    pub fn reset(&mut self) {
        (self.ora, self.orb, self.ddra, self.ddrb, self.acr, self.pcr, self.ifr, self.ier) = (0, 0, 0, 0, 0, 0, 0, 0);
        (self.t1_runs, self.t2_runs, self.halves, self.ca2, self.cb2) = (false, false, 0, true, true);
    }

    /// Port A as others see it; bits that nobody drives are high.
    pub fn port_a(&self) -> u8 {
        self.ora | !self.ddra
    }

    pub fn is_a_out(&self, bit: u8) -> bool {
        self.ddra & bit != 0
    }

    pub fn port_b(&self) -> u8 {
        let b = self.orb | !self.ddrb;
        if self.acr & 0x80 == 0 { b } else { b & 0x7F | (self.t1_high as u8) << 7 }
    }

    pub fn ca2(&self) -> bool {
        match self.pcr >> 1 & 7 {
            4 | 5 => self.ca2,
            6 => false,
            _ => true,
        }
    }

    pub fn cb2(&self) -> bool {
        if self.acr & 0x10 != 0 {
            return self.out;
        }
        match self.pcr >> 5 {
            4 | 5 => self.cb2,
            6 => false,
            _ => true,
        }
    }

    pub fn irq(&self) -> bool {
        self.ifr & self.ier & 0x7F != 0
    }

    /// The line that a controller or a light pen pulls.
    pub fn set_ca1(&mut self, high: bool) {
        if high != self.ca1 && high == (self.pcr & 1 != 0) {
            self.ifr |= CA1;
            if self.pcr >> 1 & 7 == 4 {
                self.ca2 = true;
            }
        }
        self.ca1 = high;
    }

    /// For so many cycles nothing happens at the pins, and no flag changes.
    #[inline]
    pub fn quiet(&self) -> u32 {
        let is_busy = self.t1_load || self.t2_load || self.halves > 0 || self.acr & 0x1C == 0x10 || self.acr & 0x20 != 0 || self.pcr >> 1 & 7 == 5 || self.pcr >> 5 == 5 || self.t1 == 0xFFFF;
        if is_busy { 0 } else { self.t1.min(self.t2) as u32 }
    }

    /// So many of these pass.
    #[inline]
    pub fn skip(&mut self, cycles: u32) {
        (self.t1, self.t2) = (self.t1.wrapping_sub(cycles as u16), self.t2.wrapping_sub(cycles as u16));
        self.pb6 = self.port_b() & 0x40 != 0;
    }

    /// Whether anybody would hear of a flag.
    #[inline]
    pub fn may_call(&self) -> bool {
        self.ier & 0x7F != 0
    }

    /// One cycle passes.
    #[inline]
    pub fn tick(&mut self) {
        if self.t1_load {
            (self.t1, self.t1_load) = (self.t1_latch, false);
        } else if self.t1 == 0xFFFF {
            self.t1 = self.t1_latch;
        } else {
            self.t1 = self.t1.wrapping_sub(1);
            if self.t1 == 0xFFFF && self.t1_runs {
                self.ifr |= T1;
                if self.acr & 0x40 != 0 {
                    self.t1_high = !self.t1_high;
                } else {
                    (self.t1_high, self.t1_runs) = (true, false);
                }
            }
        }
        if self.t2_load {
            self.t2_load = false;
        } else if self.acr & 0x20 == 0 || self.pb6 && self.port_b() & 0x40 == 0 {
            // It counts cycles, or how often the line falls.
            self.t2 = self.t2.wrapping_sub(1);
            if self.t2 == 0xFFFF && self.t2_runs {
                self.ifr |= T2;
                self.t2_runs = false;
            }
        }
        self.pb6 = self.port_b() & 0x40 != 0;
        if self.halves > 0 || self.acr & 0x1C == 0x10 {
            self.shifts();
        }
        if self.pcr >> 1 & 7 == 5 {
            self.ca2 = true;
        }
        if self.pcr >> 5 == 5 {
            self.cb2 = true;
        }
    }

    fn shifts(&mut self) {
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let mode = self.acr >> 2 & 7;
        self.wait = match mode {
            2 | 6 => 0,
            1 | 4 | 5 => self.t2_latch as u16 + 1,
            // Off, or by a clock from outside, which there is none of.
            _ => return,
        };
        // The clock falls: a bit goes out. It rises: a bit comes in.
        let falls = self.halves.is_multiple_of(2);
        if falls && mode >= 4 {
            self.out = self.shift & 0x80 != 0;
            self.shift = self.shift.rotate_left(1);
        }
        if !falls && mode < 4 {
            self.shift = self.shift << 1 | 1;
        }
        if mode == 4 {
            // It never ends.
            self.halves ^= 1;
            return;
        }
        self.halves -= 1;
        if self.halves == 0 {
            self.ifr |= SHIFT;
        }
    }

    fn begin_shift(&mut self) {
        self.ifr &= !SHIFT;
        (self.halves, self.wait) = (16, 1);
    }

    /// `a` and `b`: what the lines of the ports are that aren't outputs.
    pub fn read(&mut self, at: u8, a: u8, b: u8) -> u8 {
        match at & 15 {
            0 => {
                self.ifr &= !(CB1 | if self.pcr >> 5 & 5 == 1 { 0 } else { CB2 });
                let v = self.orb & self.ddrb | b & !self.ddrb;
                if self.acr & 0x80 == 0 { v } else { v & 0x7F | (self.t1_high as u8) << 7 }
            }
            1 | 15 => {
                if at & 15 == 1 {
                    self.handshake();
                }
                (self.ora | !self.ddra) & a
            }
            2 => self.ddrb,
            3 => self.ddra,
            4 => {
                self.ifr &= !T1;
                self.t1 as u8
            }
            5 => (self.t1 >> 8) as u8,
            6 => self.t1_latch as u8,
            7 => (self.t1_latch >> 8) as u8,
            8 => {
                self.ifr &= !T2;
                self.t2 as u8
            }
            9 => (self.t2 >> 8) as u8,
            10 => {
                let v = self.shift;
                self.begin_shift();
                v
            }
            11 => self.acr,
            12 => self.pcr,
            13 => self.ifr | if self.irq() { ANY } else { 0 },
            _ => self.ier | 0x80,
        }
    }

    fn handshake(&mut self) {
        self.ifr &= !(CA1 | if self.pcr >> 1 & 5 == 1 { 0 } else { CA2 });
        if matches!(self.pcr >> 1 & 7, 4 | 5) {
            self.ca2 = false;
        }
    }

    pub fn write(&mut self, at: u8, v: u8) {
        match at & 15 {
            0 => {
                self.orb = v;
                self.ifr &= !(CB1 | if self.pcr >> 5 & 5 == 1 { 0 } else { CB2 });
                if matches!(self.pcr >> 5, 4 | 5) {
                    self.cb2 = false;
                }
            }
            1 | 15 => {
                self.ora = v;
                if at & 15 == 1 {
                    self.handshake();
                }
            }
            2 => self.ddrb = v,
            3 => self.ddra = v,
            4 | 6 => self.t1_latch = self.t1_latch & 0xFF00 | v as u16,
            5 => {
                self.t1_latch = self.t1_latch & 0xFF | (v as u16) << 8;
                self.ifr &= !T1;
                (self.t1_load, self.t1_runs, self.t1_high) = (true, true, false);
            }
            7 => {
                self.t1_latch = self.t1_latch & 0xFF | (v as u16) << 8;
                self.ifr &= !T1;
            }
            8 => self.t2_latch = v,
            9 => {
                self.t2 = u16::from_le_bytes([self.t2_latch, v]);
                self.ifr &= !T2;
                (self.t2_load, self.t2_runs) = (true, true);
                self.starts = self.starts.wrapping_add(1);
            }
            10 => {
                self.shift = v;
                self.begin_shift();
            }
            11 => self.acr = v,
            12 => self.pcr = v,
            13 => self.ifr &= !(v & 0x7F),
            _ if v & 0x80 != 0 => self.ier |= v & 0x7F,
            _ => self.ier &= !v,
        }
    }

    /// For people: name and value of each register, without touching it.
    pub fn registers(&self) -> [(&'static str, u16); 14] {
        [
            ("port-a", self.ora as u16), ("port-b", self.orb as u16), ("direction-a", self.ddra as u16), ("direction-b", self.ddrb as u16), ("timer1", self.t1), ("timer1-latch", self.t1_latch), ("timer2", self.t2), ("timer2-latch", self.t2_latch as u16),
            ("shift", self.shift as u16), ("auxiliary", self.acr as u16), ("peripheral", self.pcr as u16), ("flags", self.ifr as u16), ("enabled", self.ier as u16), ("starts", self.starts as u16),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn ticks_until(via: &mut Via, is: impl Fn(&Via) -> bool) -> u32 {
        (1..100_000).find(|_| {
            via.tick();
            is(via)
        }).unwrap()
    }

    /// The data sheet: N + 1.5 cycles after the write the line goes back, and the flag comes with it.
    #[test]
    fn timer_1_makes_one_pulse() {
        for n in [0u16, 1, 5, 0x7F, 0x1234] {
            let mut via = Via::default();
            via.write(11, 0x80);
            via.write(2, 0x80);
            via.write(4, n as u8);
            via.write(5, (n >> 8) as u8);
            assert_eq!(via.port_b() & 0x80, 0);
            assert_eq!(ticks_until(&mut via, |v| v.port_b() & 0x80 != 0), n as u32 + 2, "{n}");
            assert_eq!(via.read(13, 0, 0), 0x40);
            via.read(4, 0, 0);
            assert_eq!(via.read(13, 0, 0), 0);
            // Only once.
            (0..200_000).for_each(|_| via.tick());
            assert_eq!(via.read(13, 0, 0), 0);
        }
    }

    #[test]
    fn timer_1_goes_on_by_itself() {
        let mut via = Via::default();
        via.write(11, 0xC0);
        via.write(6, 10);
        via.write(5, 0);
        assert_eq!(ticks_until(&mut via, |v| v.t1_high), 12);
        assert_eq!(ticks_until(&mut via, |v| !v.t1_high), 12);
        assert_eq!(ticks_until(&mut via, |v| v.t1_high), 12);
    }

    #[test]
    fn timer_2_says_it_once_and_counts_on() {
        let mut via = Via::default();
        via.write(14, 0xA0);
        via.write(8, 0x30);
        via.write(9, 0x75);
        assert_eq!(ticks_until(&mut via, |v| v.irq()), 30002);
        via.read(8, 0, 0);
        assert!(!via.irq());
        (0..70_000).for_each(|_| via.tick());
        assert!(!via.irq());
    }

    /// By the second timer: half a bit lasts for its number and 2 more cycles.
    #[test]
    fn bits_go_out_slowly() {
        for n in [0u8, 3, 100] {
            let mut via = Via::default();
            via.write(11, 0x14);
            via.write(8, n);
            via.write(10, 0b0101_0101);
            ticks_until(&mut via, |v| !v.cb2());
            for i in 0..7 {
                assert_eq!(ticks_until(&mut via, |v| v.cb2() == (i % 2 == 0)), 2 * (n as u32 + 2), "{n}");
            }
        }
    }

    /// 8 bits, the highest one first, each for 2 cycles, and the last one stays.
    #[test]
    fn bits_go_out() {
        let mut via = Via::default();
        via.write(11, 0x18);
        via.write(10, 0b1010_0110);
        let bits: Vec<bool> = (0..24).map(|_| {
            via.tick();
            via.cb2()
        }).collect();
        let wanted: Vec<bool> = [1, 0, 1, 0, 0, 1, 1, 0].iter().flat_map(|b| [*b == 1; 2]).collect();
        assert_eq!(bits[1..17], wanted);
        assert!(bits[17..].iter().all(|b| !b));
        assert_eq!(via.read(13, 0, 0), SHIFT);
        assert_eq!(via.read(10, 0, 0), 0b1010_0110);
    }

    #[test]
    fn lines_by_hand() {
        let mut via = Via::default();
        for (v, ca2, cb2) in [(0xCC, false, false), (0xCE, true, false), (0xEE, true, true), (0xEC, false, true)] {
            via.write(12, v);
            assert_eq!((via.ca2(), via.cb2()), (ca2, cb2), "{v:x}");
        }
        // The rising or the falling edge, as it was told.
        via.write(12, 1);
        via.set_ca1(false);
        assert_eq!(via.read(13, 0, 0), 0);
        via.set_ca1(true);
        assert_eq!(via.read(13, 0, 0), CA1);
        via.read(1, 0xFF, 0);
        assert_eq!(via.read(13, 0, 0), 0);
    }

    #[test]
    fn ports_have_two_directions() {
        let mut via = Via::default();
        via.write(2, 0x9F);
        via.write(0, 0x05);
        assert_eq!(via.read(0, 0, 0xFF), 0x65);
        assert_eq!(via.read(0, 0, 0xDF), 0x45);
        assert_eq!(via.port_b(), 0x65);
        via.write(3, 0xF0);
        via.write(1, 0x55);
        assert_eq!(via.read(1, 0xF3, 0), 0x53);
    }
}
