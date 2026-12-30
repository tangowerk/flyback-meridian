//! The three counters of the 8254. Nothing counts here: what a counter shows follows from the time, which comes in its own ticks.

use luneo_beam_pc486::keep::{Keep, Keeper};
use luneo_beam_pc486::kept;

/// Ticks a second.
pub const RATE: u32 = 1_193_182;
const NEVER: u64 = !0;

#[derive(Clone)]
struct Counter {
    mode: u8,
    /// Which bytes are read and written: 1 the lower one, 2 the upper one, 3 both.
    bytes: u8,
    upper_next: [bool; 2],
    low: u8,
    /// How far it counts, 1 to 65536, and since when. 0: nothing was written yet.
    from: u32,
    start: u64,
    /// Written while it runs in circles: from the next round on.
    next: Option<u32>,
    held: Option<u16>,
    status: Option<u8>,
    gate: bool,
    decimal: bool,
    /// When its output rises the next time; and that it has.
    rise: u64,
    rose: bool,
}

kept!(Counter { mode bytes upper_next low from start next held status gate decimal rise rose });

impl Default for Counter {
    fn default() -> Self {
        Self { mode: 3, bytes: 3, upper_next: [false; 2], low: 0, from: 0, start: 0, next: None, held: None, status: None, gate: true, decimal: false, rise: NEVER, rose: false }
    }
}

impl Counter {
    fn in_circles(&self) -> bool {
        matches!(self.mode, 2 | 3)
    }

    /// Up to now.
    fn settle(&mut self, now: u64) {
        while self.rise <= now {
            self.rose = true;
            if !self.in_circles() {
                self.rise = NEVER;
                return;
            }
            self.start = self.rise;
            match self.next.take() {
                Some(from) => self.from = from,
                None => self.start += (now - self.start) / self.from as u64 * self.from as u64,
            }
            self.rise = self.start + self.from as u64;
        }
    }

    fn begin(&mut self, from: u32, now: u64) {
        (self.from, self.start, self.next) = (from, now, None);
        self.rise = if self.gate || !self.in_circles() { now + from as u64 } else { NEVER };
    }

    fn value(&self, now: u64) -> u16 {
        if self.from == 0 {
            return 0;
        }
        let gone = now - self.start;
        let from = self.from as u64;
        let v = match self.mode {
            _ if !self.gate => from,
            2 => from - gone % from,
            // Two at once, down to 0 in each half.
            3 => (from - gone * 2 % from) & !1,
            _ => from.wrapping_sub(gone),
        } as u16;
        if self.decimal { (0..4).fold(0, |all, i| all | (v / 10u16.pow(i) % 10) << (4 * i)) } else { v }
    }

    fn output(&self, now: u64) -> bool {
        let gone = now - self.start;
        match self.mode {
            _ if self.from == 0 => self.mode != 0,
            0 | 1 => gone >= self.from as u64,
            2 => !self.gate || gone % self.from as u64 != self.from as u64 - 1,
            3 => !self.gate || gone % (self.from as u64) < (self.from as u64).div_ceil(2),
            _ => gone != self.from as u64,
        }
    }

    fn write(&mut self, v: u8, now: u64) {
        let value = match self.bytes {
            1 => v as u16,
            2 => (v as u16) << 8,
            _ => {
                self.upper_next[1] = !self.upper_next[1];
                if self.upper_next[1] {
                    self.low = v;
                    if self.mode == 0 {
                        (self.from, self.rise) = (0, NEVER);
                    }
                    return;
                }
                (v as u16) << 8 | self.low as u16
            }
        };
        let from = match self.decimal {
            true => (0..4).map(|i| (value >> (4 * i) & 15) as u32 * 10u32.pow(i)).sum::<u32>().wrapping_sub(1) % 10_000 + 1,
            false => (value as u32).wrapping_sub(1) % 0x1_0000 + 1,
        };
        if self.in_circles() && self.from != 0 && self.gate {
            self.next = Some(from);
        } else {
            self.begin(from, now);
        }
    }

    fn read(&mut self, now: u64) -> u8 {
        if let Some(status) = self.status.take() {
            return status;
        }
        let v = self.held.unwrap_or_else(|| self.value(now));
        let upper = match self.bytes {
            3 => {
                self.upper_next[0] = !self.upper_next[0];
                !self.upper_next[0]
            }
            b => b == 2,
        };
        if self.bytes != 3 || upper {
            self.held = None;
        }
        (if upper { v >> 8 } else { v }) as u8
    }
}

/// What an output does as long as nobody writes to its counter, in ticks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wave {
    Still(bool),
    /// Up in the first half of each round.
    Square { since: u64, length: u32 },
    /// Down until then.
    Rise(u64),
}

impl Wave {
    /// Its kind, a time and a length.
    pub fn numbers(self) -> (u8, u64, u32) {
        match self {
            Wave::Still(up) => (up as u8, 0, 0),
            Wave::Square { since, length } => (2, since, length),
            Wave::Rise(at) => (3, at, 0),
        }
    }
}

impl Keep for Wave {
    fn keep(&mut self, k: &mut Keeper) {
        let (mut kind, mut at, mut length) = self.numbers();
        kind.keep(k);
        at.keep(k);
        length.keep(k);
        *self = match kind {
            2 => Wave::Square { since: at, length },
            3 => Wave::Rise(at),
            _ => Wave::Still(kind == 1),
        };
    }
}

#[derive(Clone, Default)]
pub struct Timer {
    counters: [Counter; 3],
}

kept!(Timer { counters });

impl Timer {
    /// Ports 40h to 43h.
    pub fn write(&mut self, port: u16, v: u8, now: u64) {
        let i = (port & 3) as usize;
        if i < 3 {
            self.counters[i].settle(now);
            return self.counters[i].write(v, now);
        }
        let hold = |c: &mut Counter| {
            c.settle(now);
            if c.held.is_none() {
                c.held = Some(c.value(now));
            }
        };
        if v >> 6 == 3 {
            for (i, c) in self.counters.iter_mut().enumerate().filter(|(i, _)| v & 2 << i != 0) {
                let _ = i;
                if v & 0x20 == 0 {
                    hold(c);
                }
                if v & 0x10 == 0 {
                    c.status = Some((c.output(now) as u8) << 7 | ((c.from == 0) as u8) << 6 | c.bytes << 4 | c.mode << 1 | c.decimal as u8);
                }
            }
            return;
        }
        let c = &mut self.counters[(v >> 6) as usize];
        if v & 0x30 == 0 {
            return hold(c);
        }
        c.settle(now);
        let was_down = c.from != 0 && !c.output(now) || c.from == 0 && c.mode == 0;
        let mode = v >> 1 & 7;
        *c = Counter { mode: if mode > 5 { mode & 3 } else { mode }, bytes: v >> 4 & 3, decimal: v & 1 != 0, gate: c.gate, start: now, rose: c.rose, ..Counter::default() };
        // Only a counter of mode 0 waits with its output down.
        c.rose |= was_down && c.mode != 0;
    }

    pub fn read(&mut self, port: u16, now: u64) -> u8 {
        match self.counters.get_mut((port & 3) as usize) {
            Some(c) => {
                c.settle(now);
                c.read(now)
            }
            None => 0xFF,
        }
    }

    /// The third one counts only while its gate is open (port 61h).
    pub fn set_gate(&mut self, open: bool, now: u64) {
        let c = &mut self.counters[2];
        c.settle(now);
        if open != c.gate {
            c.gate = open;
            if open && c.from != 0 && c.mode != 0 && c.mode != 4 {
                c.begin(c.next.unwrap_or(c.from), now);
            } else if !open && c.in_circles() {
                c.rise = NEVER;
            }
        }
    }

    pub fn output(&mut self, i: usize, now: u64) -> bool {
        self.counters[i].settle(now);
        self.counters[i].output(now)
    }

    /// What the speaker hears of the third one.
    pub fn wave(&mut self, now: u64) -> Wave {
        let c = &mut self.counters[2];
        c.settle(now);
        match c.mode {
            _ if c.from == 0 => Wave::Still(c.mode != 0),
            // Another number holds from the next round on.
            3 if c.gate => c.next.map_or(Wave::Square { since: c.start, length: c.from }, |length| Wave::Square { since: c.rise, length }),
            2 | 3 => Wave::Still(true),
            _ if c.start + c.from as u64 > now => Wave::Rise(c.start + c.from as u64),
            _ => Wave::Still(true),
        }
    }

    /// Whether the first one's output has risen since the last time.
    pub fn has_risen(&mut self, now: u64) -> bool {
        self.counters[0].settle(now);
        core::mem::take(&mut self.counters[0].rose)
    }

    /// When it does again.
    pub fn next(&self) -> u64 {
        self.counters[0].rise
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(t: &mut Timer, now: u64) -> u16 {
        t.write(0x43, 0, now);
        t.read(0x40, now) as u16 | (t.read(0x40, now) as u16) << 8
    }

    #[test]
    fn round_and_round() {
        let mut t = Timer::default();
        t.write(0x43, 0x34, 0);
        t.write(0x40, 0xE8, 0);
        t.write(0x40, 3, 0);
        assert_eq!((count(&mut t, 0), count(&mut t, 1), count(&mut t, 999), count(&mut t, 1000)), (1000, 999, 1, 1000));
        assert!(t.has_risen(1000) && !t.has_risen(1999) && t.has_risen(2000));
        // Another number holds from the next round on.
        t.write(0x40, 10, 2500);
        t.write(0x40, 0, 2500);
        assert_eq!(t.next(), 3000);
        assert!(t.has_risen(3000));
        assert_eq!(t.next(), 3010);
        // Long asleep.
        assert!(t.has_risen(1_000_004) && t.next() == 1_000_010);
    }

    #[test]
    fn once() {
        let mut t = Timer::default();
        t.write(0x43, 0x30, 5);
        assert!(!t.output(0, 5));
        t.write(0x40, 100, 5);
        t.write(0x40, 0, 5);
        assert!(!t.has_risen(104) && t.has_risen(105) && !t.has_risen(1_000_000));
        assert_eq!(count(&mut t, 106), 0xFFFF);
        // 0 is the longest.
        t.write(0x43, 0x36, 1000);
        t.write(0x40, 0, 1000);
        t.write(0x40, 0, 1000);
        assert_eq!(t.next(), 1000 + 65536);
    }
}
