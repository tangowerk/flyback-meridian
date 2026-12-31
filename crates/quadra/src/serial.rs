//! The chip for the two serial ports (8530). Nothing is plugged in: what is sent goes nowhere, or back into the chip when it is told to
//! talk to itself.

use luneo_beam_keep::kept;
use alloc::collections::VecDeque;

use crate::TICKS;

/// The clock of the ports, in Hz, and the chip's own.
const CLOCK: u64 = 3_672_000;
const OWN: u64 = 10 * TICKS;

/// Of RR3, for the second port; those of the first one are 3 bits higher.
const OUTSIDE: u8 = 1;
const SENT: u8 = 2;
const CAME: u8 = 4;

#[derive(Clone, Debug, Default)]
struct Port {
    w: [u8; 16],
    /// What interrupts.
    pending: u8,
    came: VecDeque<u8>,
    /// Came too late for the queue.
    lost: bool,
    waiting: Option<u8>,
    /// The byte that is on the line, and when it has gone.
    going: Option<(u8, u64)>,
    /// When the generator for the speed is at 0, and whether that was seen.
    zero: u64,
    was_zero: bool,
}

impl Port {
    fn reset(&mut self) {
        let w = &mut self.w;
        (w[1], w[3], w[5]) = (w[1] & 0x24, w[3] & !1, w[5] & 0x61);
        (w[4], w[15]) = (w[4] | 4, 0xF8);
        (w[14], w[10]) = (w[14] & 0xC0 | 0x20, 0);
        self.pending = 0;
        self.came.clear();
        (self.waiting, self.going, self.lost, self.was_zero) = (None, None, false, false);
    }

    fn divisor(&self) -> u64 {
        ((self.w[13] as u64) << 8 | self.w[12] as u64) + 2
    }

    /// What the generator counts.
    fn clock(&self) -> u64 {
        if self.w[14] & 2 != 0 { OWN } else { CLOCK }
    }

    /// Ticks until the generator is at 0 again: twice for each bit.
    fn period(&self) -> u64 {
        (self.divisor() * TICKS / self.clock()).max(1)
    }

    /// Ticks for one byte.
    fn byte(&self) -> u64 {
        let factor = [1, 16, 32, 64][self.w[4] as usize >> 6];
        let (clocks, clock) = if self.w[11] >> 3 & 3 == 2 { (2 * self.divisor() * factor, self.clock()) } else { (factor.max(16), CLOCK) };
        (10 * clocks * TICKS / clock).max(1)
    }

    fn counts(&self) -> bool {
        self.w[14] & 1 != 0
    }

    fn begin(&mut self, now: u64) {
        if self.going.is_none()
            && self.w[5] & 8 != 0
            && let Some(v) = self.waiting.take()
        {
            self.going = Some((v, now + self.byte()));
            if self.w[1] & 2 != 0 {
                self.pending |= SENT;
            }
        }
    }

    fn look(&mut self, now: u64) {
        while let Some((v, at)) = self.going
            && now >= at
        {
            self.going = None;
            if self.w[14] & 0x10 != 0 && self.w[3] & 1 != 0 {
                if self.came.len() < 3 { self.came.push_back(v) } else { self.lost = true }
                if self.w[1] >> 3 & 3 != 0 {
                    self.pending |= CAME;
                }
            }
            self.begin(at);
        }
        if self.counts() && now >= self.zero {
            self.zero = now + self.period();
            self.was_zero = true;
            if self.w[15] & 2 != 0 && self.w[1] & 1 != 0 {
                self.pending |= OUTSIDE;
            }
        }
    }

    fn next(&self) -> u64 {
        let going = self.going.map_or(u64::MAX, |(_, at)| at);
        if self.counts() && self.w[15] & 2 != 0 && self.w[1] & 1 != 0 { going.min(self.zero) } else { going }
    }

    fn status(&self) -> u8 {
        // Ready for a byte, nothing at the line, the sender has run dry. A synchronous receiver still looks for the beginning of a frame: to
        // LocalTalk that says that nobody else is sending.
        let looks = (self.w[4] & 0xC == 0) as u8;
        looks << 4 | (!self.came.is_empty()) as u8 | (self.was_zero as u8) << 1 | (self.waiting.is_none() as u8) << 2 | 0x40
    }
}

#[derive(Clone, Debug, Default)]
pub struct Serial {
    /// B, the printer's, then A, the modem's.
    ports: [Port; 2],
    /// Which register is meant next.
    at: u8,
}

impl Serial {
    pub fn look(&mut self, now: u64) {
        self.ports.iter_mut().for_each(|p| p.look(now));
    }

    pub fn next(&self) -> u64 {
        self.ports[0].next().min(self.ports[1].next())
    }

    pub fn interrupts(&self) -> bool {
        self.ports[0].w[9] & 8 != 0 && self.pending() != 0
    }

    fn pending(&self) -> u8 {
        self.ports[1].pending << 3 | self.ports[0].pending
    }

    fn vector(&self) -> u8 {
        let pending = self.pending();
        let which = match pending {
            _ if pending & 0x20 != 0 => 6,
            _ if pending & 0x10 != 0 => 4,
            _ if pending & 8 != 0 => 5,
            _ if pending & 4 != 0 => 2,
            _ if pending & 2 != 0 => 0,
            _ if pending & 1 != 0 => 1,
            _ => 3,
        };
        let w = self.ports[0].w;
        if w[9] & 0x10 != 0 { w[2] & 0x8F | ((which & 1) << 2 | which & 2 | which >> 2) << 4 } else { w[2] & 0xF1 | which << 1 }
    }

    /// `which`: bit 0 is the port, bit 1 its data.
    pub fn read(&mut self, which: u8, now: u64) -> u8 {
        self.look(now);
        let reg = if which & 2 != 0 { 8 } else { core::mem::take(&mut self.at) };
        let (pending, vector) = (self.pending(), self.vector());
        let i = (which & 1) as usize;
        let p = &mut self.ports[i];
        match reg {
            0 | 4 => p.status(),
            1 | 5 => (p.going.is_none() && p.waiting.is_none()) as u8 | 6 | (p.lost as u8) << 5,
            2 | 6 => if i == 1 { p.w[2] } else { vector },
            3 | 7 => if i == 1 { pending } else { 0 },
            8 => {
                let v = p.came.pop_front().unwrap_or(0);
                if p.came.is_empty() {
                    p.pending &= !CAME;
                }
                v
            }
            9 | 13 => p.w[13],
            12 => p.w[12],
            15 | 11 => p.w[15] & 0xFA,
            _ => 0,
        }
    }

    pub fn write(&mut self, which: u8, v: u8, now: u64) {
        self.look(now);
        let i = (which & 1) as usize;
        if which & 2 != 0 {
            return self.send(i, v, now);
        }
        let reg = core::mem::take(&mut self.at);
        match reg {
            0 => {
                self.at = v & 7 | if v >> 3 & 7 == 1 { 8 } else { 0 };
                let p = &mut self.ports[i];
                match v >> 3 & 7 {
                    2 => {
                        p.pending &= !OUTSIDE;
                        p.was_zero = false;
                    }
                    5 => p.pending &= !SENT,
                    6 => p.lost = false,
                    // The interrupt that was served last is over: nothing is kept about that here.
                    _ => {}
                }
            }
            // Both ports have these together.
            2 => self.ports.iter_mut().for_each(|p| p.w[2] = v),
            9 => {
                self.ports.iter_mut().for_each(|p| p.w[9] = v & 0x3F);
                match v >> 6 {
                    1 => self.ports[0].reset(),
                    2 => self.ports[1].reset(),
                    3 => self.ports.iter_mut().for_each(Port::reset),
                    _ => {}
                }
            }
            8 => self.send(i, v, now),
            _ => {
                let p = &mut self.ports[i];
                let counted = p.counts();
                p.w[reg as usize] = v;
                if p.counts() && !counted {
                    p.zero = now + p.period();
                }
                p.begin(now);
            }
        }
    }

    fn send(&mut self, i: usize, v: u8, now: u64) {
        let p = &mut self.ports[i];
        p.waiting = Some(v);
        p.pending &= !SENT;
        p.begin(now);
    }
}

kept!(Port { w pending came lost waiting going zero was_zero });
kept!(Serial { ports at });

impl Serial {
    pub fn is_possible(&self) -> bool {
        self.at < 16 && self.ports.iter().all(|p| p.came.len() <= 3)
    }
}
