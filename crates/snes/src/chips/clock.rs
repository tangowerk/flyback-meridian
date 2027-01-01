//! The time of the day in a cartridge, and S-RTC, the chip that says it digit by digit. Written from fullsnes.
//!
//! The time is that of whoever runs the console: [`Clock::tell`]. What a game sets is kept as the difference to it, so nothing stands still while the console is off.

use alloc::boxed::Box;

use super::Partner;
use crate::cart::Cart;
use crate::state::kept;

const SECOND: u64 = 21_477_272;
const DAY: u64 = 86_400;
/// The year 3000: nobody counts further.
const MOST: u64 = 32_503_680_000;

#[derive(Clone)]
pub struct Clock {
    /// Seconds since 1970, and when that was in clocks of the console.
    told: u64,
    since: u64,
    now: u64,
    ahead: i64,
    /// Days of the week that it is ahead of the calendar.
    week: u8,
    /// It was stopped, at this time.
    stands: bool,
    at: u64,
}
kept!(Clock { told since now ahead week stands at });

/// Year, month, day, day of the week (0 is Sunday), hour, minute and second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub week: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

fn year_has(year: u64) -> u64 {
    365 + (year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))) as u64
}

fn month_has(year: u64, month: u64) -> u64 {
    match month {
        2 => year_has(year) - 337,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Clock {
    /// Somewhere in the nineties until somebody knows better.
    pub fn new() -> Clock {
        Clock { told: 820_454_400, since: 0, now: 0, ahead: 0, week: 0, stands: false, at: 0 }
    }

    /// Seconds since 1970, by the clock on the wall.
    pub fn tell(&mut self, seconds: u64) {
        (self.told, self.since) = (seconds.min(MOST), self.now);
    }

    /// By the calendar, whatever was set.
    pub fn set_week(&mut self) {
        self.week = 0;
    }

    pub fn run(&mut self, now: u64) {
        self.now = now;
    }

    fn wall(&self) -> u64 {
        self.told.min(MOST) + self.now.saturating_sub(self.since) / SECOND
    }

    fn seconds(&self) -> u64 {
        if self.stands { self.at } else { self.wall().saturating_add_signed(self.ahead) }.min(2 * MOST)
    }

    pub fn stop(&mut self, is: bool) {
        let now = self.seconds();
        (self.stands, self.at) = (is, now);
        self.ahead = now as i64 - self.wall() as i64;
    }

    pub fn date(&self) -> Date {
        let all = self.seconds();
        let (mut days, rest) = (all / DAY, all % DAY);
        let week = ((days + 4 + self.week as u64) % 7) as u8;
        let (mut year, mut month) = (1970, 1);
        while days >= year_has(year) {
            days -= year_has(year);
            year += 1;
        }
        while days >= month_has(year, month) {
            days -= month_has(year, month);
            month += 1;
        }
        Date { year: year as u16, month: month as u8, day: days as u8 + 1, week, hour: (rest / 3600) as u8, minute: (rest / 60 % 60) as u8, second: (rest % 60) as u8 }
    }

    /// What can't be is brought to the nearest that can.
    pub fn set(&mut self, d: Date) {
        let (year, month) = (d.year.clamp(1970, 2999) as u64, d.month.clamp(1, 12) as u64);
        let days = (1970..year).map(year_has).sum::<u64>() + (1..month).map(|m| month_has(year, m)).sum::<u64>() + (d.day as u64).clamp(1, month_has(year, month)) - 1;
        let all = days * DAY + d.hour.min(23) as u64 * 3600 + d.minute.min(59) as u64 * 60 + d.second.min(59) as u64;
        (self.at, self.ahead) = (all, all as i64 - self.wall() as i64);
        self.week = 0;
        self.week = (d.week % 7 + 7 - self.date().week) % 7;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Talks {
    Nothing,
    /// The next one says what is wanted.
    Asked,
    Sets,
    Says,
}

#[derive(Clone)]
pub struct Srtc {
    clock: Clock,
    /// One of [`Talks`], and which digit is next.
    talks: u8,
    place: u8,
    digits: [u8; 13],
}
kept!(Srtc { clock talks place digits });

impl Srtc {
    pub fn new() -> Srtc {
        Srtc { clock: Clock::new(), talks: 0, place: 0, digits: [0; 13] }
    }
}

impl Partner for Srtc {
    fn copy(&self) -> Box<dyn Partner> {
        Box::new(self.clone())
    }

    fn reset(&mut self, _: &Cart) {
        (self.talks, self.place) = (0, 0);
    }

    fn is_sound(&self) -> bool {
        self.place <= 13
    }

    fn run(&mut self, until: u64, _: &mut Cart) {
        self.clock.run(until);
    }

    fn clock(&mut self) -> Option<&mut Clock> {
        Some(&mut self.clock)
    }

    /// In front of each time there is an F, which says that it is whole.
    fn read(&mut self, at: u16, _: &Cart) -> Option<u8> {
        if at != 0x2800 {
            return None;
        }
        if self.talks != Talks::Says as u8 {
            return Some(0);
        }
        if let Some(digit) = self.digits.get(self.place as usize) {
            self.place += 1;
            return Some(*digit);
        }
        let d = self.clock.date();
        let century = d.year / 100;
        self.digits = [
            d.second % 10, d.second / 10, d.minute % 10, d.minute / 10, d.hour % 10, d.hour / 10, d.day % 10, d.day / 10, d.month, (d.year % 10) as u8, (d.year / 10 % 10) as u8, century.saturating_sub(10) as u8 & 15, d.week,
        ];
        self.place = 0;
        Some(15)
    }

    fn write(&mut self, at: u16, value: u8, _: &mut Cart) {
        if at != 0x2801 {
            return;
        }
        let value = value & 15;
        match value {
            13 => (self.talks, self.place) = (Talks::Says as u8, 13),
            14 => self.talks = Talks::Asked as u8,
            _ if self.talks == Talks::Asked as u8 => (self.talks, self.place) = (if value == 0 { Talks::Sets } else { Talks::Nothing } as u8, 0),
            _ if self.talks == Talks::Sets as u8 && self.place < 12 => {
                self.digits[self.place as usize] = value;
                self.place += 1;
                if self.place == 12 {
                    let d = self.digits;
                    let two = |n: usize| d[n + 1] * 10 + d[n];
                    self.clock.set(Date { year: (d[11] as u16 + 10) * 100 + two(9) as u16, month: d[8], day: two(6), week: 0, hour: two(4), minute: two(2), second: two(0) });
                    self.clock.set_week();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cart::tests::with_header;

    #[test]
    fn knows_the_calendar() {
        let mut clock = Clock::new();
        clock.tell(951_827_696);
        let leap = Date { year: 2000, month: 2, day: 29, week: 2, hour: 12, minute: 34, second: 56 };
        assert_eq!(clock.date(), leap);
        clock.run(SECOND * (DAY + 4));
        assert_eq!(clock.date(), Date { month: 3, day: 1, week: 3, minute: 35, second: 0, ..leap });
        let set = Date { year: 1996, month: 12, day: 31, week: 2, hour: 23, minute: 59, second: 59 };
        clock.set(set);
        assert_eq!(clock.date(), set);
        clock.stop(true);
        clock.tell(clock.wall() + 99);
        assert_eq!(clock.date(), set);
        clock.stop(false);
        assert_eq!(clock.date(), set);
        // It goes on by what is set when somebody else says what time it is.
        clock.tell(clock.wall() + 1);
        assert_eq!(clock.date(), Date { year: 1997, month: 1, day: 1, week: 3, hour: 0, minute: 0, second: 0 });
        clock.set(Date { year: 9999, month: 99, day: 99, week: 99, hour: 99, minute: 99, second: 99 });
        assert_eq!((clock.date().day, clock.date().hour), (31, 23));
    }

    #[test]
    fn says_what_was_set() {
        let mut cart = Cart::new(&with_header(0x8_0000, 0x7FC0, 0x20, 0x55, 3)).unwrap();
        let mut chip = Srtc::new();
        let time = [6, 5, 4, 3, 2, 1, 9, 2, 2, 6, 9, 9];
        for value in [14, 4, 13, 14, 0].into_iter().chain(time).chain([13]) {
            chip.write(0x2801, value, &mut cart);
        }
        for _ in 0..3 {
            assert_eq!(chip.read(0x2800, &cart), Some(15));
            let said = [0; 13].map(|_| chip.read(0x2800, &cart).unwrap());
            // 29 February 1996, a Thursday.
            assert_eq!((&said[..12], said[12]), (&time[..], 4));
        }
    }
}
