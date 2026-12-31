//! A 6522: two ports, two timers, a shift register, and the flags of what interrupts.

use luneo_beam_keep::kept;

/// Of IFR and IER.
pub const CA2: u8 = 1;
pub const CA1: u8 = 2;
pub const SHIFT: u8 = 4;
pub const CB2: u8 = 8;
pub const CB1: u8 = 0x10;
const T2: u8 = 0x20;
const T1: u8 = 0x40;

#[derive(Clone, Debug, Default)]
pub struct Via {
    pub ora: u8,
    pub orb: u8,
    pub ddra: u8,
    pub ddrb: u8,
    pub acr: u8,
    pub pcr: u8,
    pub ifr: u8,
    pub ier: u8,
    pub sr: u8,
    latch1: u16,
    latch2: u8,
    /// When the counters are at 0, and whether that is still to be told.
    end1: u64,
    on1: bool,
    end2: u64,
    on2: bool,
}

impl Via {
    /// What is on a port: the outputs, and what somebody else puts on the other lines.
    pub fn port_a(&self, input: u8) -> u8 {
        self.ora & self.ddra | input & !self.ddra
    }

    pub fn port_b(&self, input: u8) -> u8 {
        self.orb & self.ddrb | input & !self.ddrb
    }

    pub fn interrupts(&self) -> bool {
        self.ifr & self.ier & 0x7F != 0
    }

    pub fn look(&mut self, now: u64) {
        if self.on1 && now >= self.end1 {
            self.ifr |= T1;
            if self.acr & 0x40 != 0 {
                let period = self.latch1 as u64 + 2;
                self.end1 += ((now - self.end1) / period + 1) * period;
            } else {
                self.on1 = false;
            }
        }
        if self.on2 && now >= self.end2 {
            self.ifr |= T2;
            self.on2 = false;
        }
    }

    /// When something happens that interrupts.
    pub fn next(&self) -> u64 {
        let one = if self.on1 && self.ier & !self.ifr & T1 != 0 { self.end1 } else { u64::MAX };
        let two = if self.on2 && self.ier & !self.ifr & T2 != 0 { self.end2 } else { u64::MAX };
        one.min(two)
    }

    /// `a` and `b` are what the outside puts on the ports.
    pub fn read(&mut self, reg: u8, now: u64, a: u8, b: u8) -> u8 {
        self.look(now);
        match reg & 15 {
            0 => {
                // CB2 as an independent input keeps its flag.
                self.ifr &= !(CB1 | if self.pcr & 0xA0 == 0x20 { 0 } else { CB2 });
                self.port_b(b)
            }
            1 => {
                self.ifr &= !(CA1 | if self.pcr & 0x0A == 0x02 { 0 } else { CA2 });
                self.port_a(a)
            }
            2 => self.ddrb,
            3 => self.ddra,
            4 => {
                self.ifr &= !T1;
                self.end1.wrapping_sub(now) as u8
            }
            5 => (self.end1.wrapping_sub(now) >> 8) as u8,
            6 => self.latch1 as u8,
            7 => (self.latch1 >> 8) as u8,
            8 => {
                self.ifr &= !T2;
                self.end2.wrapping_sub(now) as u8
            }
            9 => (self.end2.wrapping_sub(now) >> 8) as u8,
            10 => {
                self.ifr &= !SHIFT;
                self.sr
            }
            11 => self.acr,
            12 => self.pcr,
            13 => self.ifr & 0x7F | (self.interrupts() as u8) << 7,
            14 => self.ier | 0x80,
            _ => self.port_a(a),
        }
    }

    pub fn write(&mut self, reg: u8, now: u64, v: u8) {
        self.look(now);
        match reg & 15 {
            0 => {
                self.ifr &= !(CB1 | if self.pcr & 0xA0 == 0x20 { 0 } else { CB2 });
                self.orb = v;
            }
            1 => {
                self.ifr &= !(CA1 | if self.pcr & 0x0A == 0x02 { 0 } else { CA2 });
                self.ora = v;
            }
            2 => self.ddrb = v,
            3 => self.ddra = v,
            4 | 6 => self.latch1 = self.latch1 & 0xFF00 | v as u16,
            5 => {
                self.latch1 = self.latch1 & 0xFF | (v as u16) << 8;
                self.ifr &= !T1;
                (self.end1, self.on1) = (now + self.latch1 as u64 + 1, true);
            }
            7 => {
                self.latch1 = self.latch1 & 0xFF | (v as u16) << 8;
                self.ifr &= !T1;
            }
            8 => self.latch2 = v,
            9 => {
                self.ifr &= !T2;
                (self.end2, self.on2) = (now + ((v as u64) << 8 | self.latch2 as u64) + 1, true);
            }
            10 => {
                self.ifr &= !SHIFT;
                self.sr = v;
            }
            11 => self.acr = v,
            12 => self.pcr = v,
            13 => self.ifr &= !v,
            14 if v & 0x80 != 0 => self.ier |= v & 0x7F,
            14 => self.ier &= !v,
            _ => self.ora = v,
        }
    }
}

kept!(Via { ora orb ddra ddrb acr pcr ifr ier sr latch1 latch2 end1 on1 end2 on2 });
