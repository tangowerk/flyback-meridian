//! The clock with its battery (MC146818) and the 128 bytes of memory in it, in which a PC notes what is built in.

use luneo_beam_pc486::kept;

/// A date and a time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Date {
    /// Days since 1 March of the year 0, the way in which leap days come last.
    fn days(&self) -> u32 {
        let (y, m) = if self.month < 3 { (self.year as u32 - 1, self.month as u32 + 9) } else { (self.year as u32, self.month as u32 - 3) };
        365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + self.day as u32 - 1
    }

    pub fn plus(self, seconds: u64) -> Self {
        let all = self.days() as u64 * 86400 + self.hour as u64 * 3600 + self.minute as u64 * 60 + self.second as u64 + seconds;
        let (days, rest) = ((all / 86400) as u32, (all % 86400) as u32);
        let (era, day) = (days / 146_097, days % 146_097);
        let y = (day - day / 1460 + day / 36524 - day / 146_096) / 365;
        let of_year = day - (365 * y + y / 4 - y / 100);
        let m = (5 * of_year + 2) / 153;
        let month = if m < 10 { m + 3 } else { m - 9 };
        Self {
            year: (era * 400 + y + (month < 3) as u32) as u16,
            month: month as u8,
            day: (of_year - (153 * m + 2) / 5 + 1) as u8,
            hour: (rest / 3600) as u8,
            minute: (rest / 60 % 60) as u8,
            second: (rest % 60) as u8,
        }
    }

    /// 1 is Sunday.
    fn weekday(&self) -> u8 {
        ((self.days() + 3) % 7 + 1) as u8
    }
}

const UPDATE: u8 = 0x10;
const ALARM: u8 = 0x20;
const PERIODIC: u8 = 0x40;

/// Where a program notes how the BIOS is to go on after a reset; 0: from the beginning.
pub const SHUTDOWN: usize = 0x0F;

/// Its time comes in 1/32768 seconds.
pub const RATE: u32 = 32768;

#[derive(Clone)]
pub struct Clock {
    at: u8,
    pub memory: [u8; 128],
    start: Date,
    /// What has happened since the register was read.
    flags: u8,
    seen: u64,
}

kept!(Date { year month day hour minute second });
kept!(Clock { at memory start flags seen });

impl Clock {
    pub fn new(start: Date) -> Self {
        let mut memory = [0; 128];
        (memory[0x0A], memory[0x0B], memory[0x0D]) = (0x26, 2, 0x80);
        Self { at: 0, memory, start, flags: 0, seen: 0 }
    }

    fn period(&self) -> Option<u64> {
        match self.memory[0x0A] & 15 {
            0 => None,
            r @ 1..=2 => Some(1 << (r + 6)),
            r => Some(1 << (r - 1)),
        }
    }

    pub fn select(&mut self, v: u8) {
        self.at = v & 0x7F;
    }

    pub fn write(&mut self, v: u8, now: u64) {
        self.has_asked(now);
        match self.at {
            // The time is that of the one who runs the machine: nobody sets it.
            0 | 2 | 4 | 6..=9 | 0x32 | 0x0C | 0x0D => {}
            at => self.memory[at as usize] = v,
        }
    }

    pub fn read(&mut self, now: u64) -> u8 {
        self.has_asked(now);
        let date = self.start.plus(now / RATE as u64);
        let b = self.memory[0x0B];
        let hour = if b & 2 == 0 { (date.hour + 11) % 12 + 1 } else { date.hour };
        let v = match self.at {
            0 => date.second,
            2 => date.minute,
            4 => hour,
            6 => date.weekday(),
            7 => date.day,
            8 => date.month,
            9 => (date.year % 100) as u8,
            0x32 => (date.year / 100) as u8,
            // Changing just now: 2 ms before each second.
            0x0A => return self.memory[0x0A] & 0x7F | ((now % RATE as u64 >= RATE as u64 - 65) as u8) << 7,
            0x0C => return core::mem::take(&mut self.flags),
            at => return self.memory[at as usize],
        };
        let v = if b & 4 == 0 { ((v / 10) << 4) | (v % 10) } else { v };
        if self.at == 4 && b & 2 == 0 && date.hour >= 12 { v | 0x80 } else { v }
    }

    /// Whether its line is up.
    pub fn has_asked(&mut self, now: u64) -> bool {
        let before = core::mem::replace(&mut self.seen, now);
        let passed = |period: u64| before / period != now / period;
        if self.period().is_some_and(passed) {
            self.flags |= PERIODIC;
        }
        if passed(RATE as u64) {
            self.flags |= UPDATE;
            let date = self.start.plus(now / RATE as u64);
            let is = |at: usize, v: u8| {
                let wanted = self.memory[at];
                wanted >= 0xC0 || wanted == if self.memory[0x0B] & 4 == 0 { ((v / 10) << 4) | (v % 10) } else { v }
            };
            if is(1, date.second) && is(3, date.minute) && is(5, date.hour) {
                self.flags |= ALARM;
            }
        }
        let asks = self.flags & self.memory[0x0B] & 0x70 != 0;
        self.flags = self.flags & 0x7F | (asks as u8) << 7;
        asks
    }

    /// When it may ask the next time.
    pub fn next(&self) -> u64 {
        let after = |period: u64| (self.seen / period + 1) * period;
        let b = self.memory[0x0B];
        let periodic = self.period().filter(|_| b & PERIODIC != 0).map_or(!0, after);
        periodic.min(if b & (ALARM | UPDATE) != 0 { after(RATE as u64) } else { !0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        let d = |year, month, day, hour| Date { year, month, day, hour, minute: 0, second: 0 };
        let start = d(1995, 12, 31, 23);
        assert_eq!(start.weekday(), 1);
        assert_eq!(start.plus(3600), d(1996, 1, 1, 0));
        assert_eq!(start.plus(3600 + 59 * 86400), d(1996, 2, 29, 0));
        assert_eq!(start.plus(3600 + 60 * 86400), d(1996, 3, 1, 0));
        assert_eq!(d(1999, 12, 31, 0).plus(60 * 86400), d(2000, 2, 29, 0));
        assert_eq!(d(2000, 1, 1, 0).weekday(), 7);
    }

    #[test]
    fn rings() {
        let mut c = Clock::new(Date { year: 1994, month: 5, day: 1, hour: 13, minute: 59, second: 58 });
        c.select(0x0B);
        c.write(0x42, 0);
        assert_eq!(c.next(), 32);
        assert!(!c.has_asked(31) && c.has_asked(32));
        c.select(0x0C);
        assert_eq!((c.read(33), c.read(34)), (0xC0, 0));
        c.select(4);
        assert_eq!((c.read(RATE as u64), c.read(2 * RATE as u64)), (0x13, 0x14));
    }
}
