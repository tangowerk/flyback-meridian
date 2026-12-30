//! The clock with the calendar (uPD4990A), which is told and asked bit by bit. It counts the machine's own time.

use luneo_beam_ym2610::kept;

/// Seconds, minutes, hours, day of the month, month, year since 1900.
#[derive(Clone)]
pub struct Clock {
    pub time: [u8; 6],
    /// Of the processor, until the second is over.
    left: u32,
    /// 48 bits of time on their way, and the four of an order behind them.
    bits: u64,
    order: u8,
    shifts: bool,
    pins: u8,
    /// Clocks for one of its regular pulses.
    pulse: u32,
    count: u32,
}

kept!(Clock { time left bits order shifts pins pulse count });

const SECOND: u32 = 12_000_000;

impl Default for Clock {
    fn default() -> Self {
        Self { time: [0, 0, 12, 1, 1, 96], left: SECOND, bits: 0, order: 0, shifts: false, pins: 0, pulse: SECOND / 64, count: 0 }
    }
}

fn days(month: u8, year: u8) -> u8 {
    match month {
        2 => 28 + year.is_multiple_of(4) as u8,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn two(v: u8) -> u64 {
    (v / 10 * 16 + v % 10) as u64
}

fn number(v: u64) -> u8 {
    (v as u8 >> 4 & 15) * 10 + (v as u8 & 15)
}

impl Clock {
    pub fn pass(&mut self, clocks: u32) {
        self.count = self.count.wrapping_add(clocks);
        if self.left > clocks {
            self.left -= clocks;
            return;
        }
        self.left += SECOND - clocks;
        let last = days(self.time[4], self.time[5]);
        for (v, (first, last)) in self.time.iter_mut().zip([(0, 59), (0, 59), (0, 23), (1, last), (1, 12), (0, 199)]) {
            if *v < last {
                *v += 1;
                return;
            }
            *v = first;
        }
    }

    fn weekday(&self) -> u64 {
        let [.., day, month, year] = self.time;
        let before: u32 = (1..month).map(|m| days(m, year) as u32).sum();
        let year = year as u32;
        // The first day of 1900 was a Monday, and it wasn't a leap year.
        ((year * 365 + year.saturating_sub(1) / 4 + before + day as u32) % 7) as u64
    }

    /// Bit 0: data, 1: clock, 2: here is an order.
    pub fn write(&mut self, v: u8) {
        let up = v & !self.pins;
        self.pins = v;
        if up & 2 != 0 {
            self.order = self.order >> 1 | (v & 1) << 3;
            if self.shifts {
                self.bits = self.bits >> 1 | (v as u64 & 1) << 47;
            }
        }
        if up & 4 != 0 {
            self.shifts = self.order == 1;
            match self.order {
                2 => {
                    let b = |at: u32| number(self.bits >> at);
                    let new = [b(0), b(8), b(16), b(24), (self.bits >> 36) as u8 & 15, b(40)];
                    self.time = [new[0].min(59), new[1].min(59), new[2].min(23), new[3].clamp(1, 31), new[4].clamp(1, 12), new[5]];
                }
                3 => {
                    let [s, m, h, day, month, year] = self.time;
                    self.bits = two(s) | two(m) << 8 | two(h) << 16 | two(day) << 24 | self.weekday() << 32 | (month as u64) << 36 | two(year % 100) << 40;
                }
                n @ 4..=7 => self.pulse = SECOND / [64, 256, 2048, 4096][n as usize - 4],
                n @ 8..=11 => self.pulse = SECOND * [1, 10, 30, 60][n as usize - 8],
                _ => {}
            }
        }
    }

    /// Bit 0: its pulse, bit 1: data.
    pub fn read(&self) -> u8 {
        let pulse = self.count % self.pulse >= self.pulse / 2;
        let data = if self.shifts { self.bits & 1 != 0 } else { self.left > SECOND / 2 };
        pulse as u8 | (data as u8) << 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(clock: &mut Clock, n: u8) {
        for i in 0..4 {
            clock.write(n >> i & 1);
            clock.write(n >> i & 1 | 2);
        }
        clock.write(0);
        clock.write(4);
        clock.write(0);
    }

    #[test]
    fn a_time_is_set_and_read() {
        let mut clock = Clock { time: [58, 59, 23, 28, 2, 96], ..Clock::default() };
        (0..20).for_each(|_| clock.pass(SECOND / 10));
        assert_eq!(clock.time, [0, 0, 0, 29, 2, 96]);
        // A Thursday.
        assert_eq!(clock.weekday(), 4);
        order(&mut clock, 3);
        order(&mut clock, 1);
        let mut read = 0u64;
        for i in 0..48 {
            read |= (clock.read() as u64 >> 1) << i;
            clock.write(0);
            clock.write(2);
        }
        assert_eq!(read, 0x9624_2900_0000);
        let mut other = Clock::default();
        order(&mut other, 1);
        for i in 0..48 {
            let bit = (0x9912_3123_5958u64 >> i) as u8 & 1;
            other.write(bit);
            other.write(bit | 2);
        }
        // The order comes on the same line: its four bits push the time on.
        assert_eq!(other.bits, 0x9912_3123_5958);
    }

    #[test]
    fn pulses() {
        let mut clock = Clock::default();
        order(&mut clock, 4);
        let ups = (0..6400).filter(|_| {
            let before = clock.read() & 1;
            clock.pass(SECOND / 6400);
            before == 0 && clock.read() & 1 == 1
        });
        assert_eq!(ups.count(), 64);
    }
}
