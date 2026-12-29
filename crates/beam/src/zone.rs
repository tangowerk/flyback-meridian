//! Time zones: the device counts in UTC, people read the time where they are.

use alloc::{format, string::String};
use core::fmt;

const HOUR: i64 = 3600;
const DAY: u64 = 86_400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    #[default]
    Utc,
    /// CET, and CEST in summer.
    Central,
    /// GMT, and BST in summer.
    Uk,
    /// Minutes east of Greenwich, the whole year.
    Fixed(i16),
}

impl Zone {
    /// Those with a name, and what it stands for.
    pub const NAMED: [(&'static str, Self, &'static str); 3] = [("cet", Self::Central, "Central Europe"), ("uk", Self::Uk, "United Kingdom"), ("utc", Self::Utc, "UTC")];

    /// As it is typed, and written to the settings: `cet`, `uk`, `utc`, `+5:30`, `-3`, `utc+2`.
    pub fn parse(text: &str) -> Option<Self> {
        if let Some((_, zone, _)) = Self::NAMED.iter().find(|n| n.0.eq_ignore_ascii_case(text)) {
            return Some(*zone);
        }
        let text = text.get(..3).filter(|t| t.eq_ignore_ascii_case("utc")).map_or(text, |_| &text[3..]);
        let sign = match text.as_bytes().first()? {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        let digits = |t: &str| Some(t).filter(|t| (1..=2).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit())).and_then(|t| t.parse::<i16>().ok());
        let (hours, minutes) = match text[1..].split_once(':') {
            Some((h, m)) => (digits(h)?, digits(m).filter(|n| m.len() == 2 && *n < 60)?),
            None => (digits(&text[1..])?, 0),
        };
        let all = sign * (hours * 60 + minutes);
        // The first and the last there are.
        (-12 * 60..=14 * 60).contains(&all).then_some(if all == 0 { Self::Utc } else { Self::Fixed(all) })
    }

    /// Seconds to add, and what the time is called then.
    fn at(self, time: u64) -> (i64, String) {
        match (self, is_summer(time)) {
            (Self::Utc, _) => (0, "UTC".into()),
            (Self::Central, false) => (HOUR, "CET".into()),
            (Self::Central, true) => (2 * HOUR, "CEST".into()),
            (Self::Uk, false) => (0, "GMT".into()),
            (Self::Uk, true) => (HOUR, "BST".into()),
            (Self::Fixed(m), _) => (m as i64 * 60, format!("UTC{self}")),
        }
    }

    /// Seconds east of Greenwich at this time.
    pub fn offset(self, time: u64) -> i64 {
        self.at(time).0
    }

    /// `CEST`
    pub fn name(self, time: u64) -> String {
        self.at(time).1
    }

    /// What a clock there shows, to be taken apart like seconds since 1970. 0 stays 0: unknown.
    pub fn local(self, time: u64) -> u64 {
        if time == 0 { 0 } else { time.saturating_add_signed(self.offset(time)) }
    }

    /// The way back. An hour that comes twice in autumn counts as the second one.
    pub fn utc(self, local: u64) -> u64 {
        let near = local.saturating_add_signed(-self.offset(local));
        if local == 0 { 0 } else { local.saturating_add_signed(-self.offset(near)) }
    }
}

/// As `parse` takes it.
impl fmt::Display for Zone {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Self::Fixed(m) = self {
            write!(f, "{}{}", if *m < 0 { '-' } else { '+' }, m.unsigned_abs() / 60)?;
            return if m % 60 == 0 { Ok(()) } else { write!(f, ":{:02}", m.unsigned_abs() % 60) };
        }
        f.write_str(Self::NAMED.iter().find(|n| n.1 == *self).map_or("utc", |n| n.0))
    }
}

/// Year, month and day (Howard Hinnant's civil_from_days).
pub fn day(time: u64) -> (u64, u64, u64) {
    let z = time / DAY + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (month <= 2) as u64, month, doy - (153 * mp + 2) / 5 + 1)
}

/// In all of Europe from the last Sunday of March to that of October, at one o'clock UTC.
fn is_summer(time: u64) -> bool {
    let (_, month, d) = day(time);
    // 1970 began with a Thursday.
    let weekday = (time / DAY + 4) % 7;
    // The last Sunday is over, or it is today and past one.
    let turned = if weekday == 0 && d > 24 { time % DAY >= HOUR as u64 } else { d + 7 - weekday > 31 };
    match month {
        3 => turned,
        10 => !turned,
        m => (4..10).contains(&m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn summer_begins_and_ends() {
        // 2026-03-29, 2026-10-25, 2027-03-28 and 2027-10-31, at 01:00 UTC.
        for (at, begins) in [(1_774_746_000, true), (1_792_890_000, false), (1_806_195_600, true), (1_824_944_400, false)] {
            assert_eq!((is_summer(at - 1), is_summer(at)), (!begins, begins), "{at}");
        }
        // Every hour of thirty years: twice a year, on a Sunday at one.
        let mut turns = 0;
        for hour in (1_767_225_600..1_767_225_600 + 30 * 365 * DAY).step_by(3600) {
            if is_summer(hour) != is_summer(hour - 3600) {
                let ((_, month, d), weekday) = (day(hour), (hour / DAY + 4) % 7);
                assert!(weekday == 0 && d > 24 && hour % DAY == 3600 && (month == 3 || month == 10), "{hour}");
                turns += 1;
            }
        }
        assert_eq!(turns, 60);
    }

    #[test]
    fn there_and_back() {
        // Two years by quarters of an hour: only the hour before the clocks go back is taken for the one after it.
        for zone in [Zone::Utc, Zone::Central, Zone::Uk, Zone::Fixed(330), Zone::Fixed(-570)] {
            let quarters = (1_767_225_600..1_767_225_600 + 730 * DAY).step_by(900);
            let other: Vec<_> = quarters.filter(|t| zone.utc(zone.local(*t)) != *t).collect();
            assert_eq!(other.len(), if matches!(zone, Zone::Central | Zone::Uk) { 8 } else { 0 }, "{zone}");
            assert!(other.iter().all(|t| is_summer(*t) && !is_summer(t + 3600) && zone.local(zone.utc(zone.local(*t))) == zone.local(*t)));
        }
        assert_eq!(Zone::Central.utc(0), 0);
    }

    #[test]
    fn names() {
        for text in ["cet", "uk", "utc", "+5:30", "-3", "+14", "-12", "-0:30"] {
            assert_eq!(format!("{}", Zone::parse(text).unwrap()), text);
        }
        assert_eq!(["UTC+2", "+02:00", "Cet", "+0"].map(Zone::parse), [Some(Zone::Fixed(120)), Some(Zone::Fixed(120)), Some(Zone::Central), Some(Zone::Utc)]);
        for text in ["", "+", "+15", "-13", "5", "+5:3", "+5:60", "+1:-1", "mars", "utc5", "ä+1", "+99999"] {
            assert_eq!(Zone::parse(text), None, "{text}");
        }
        assert_eq!((Zone::Central.name(1_782_000_000), Zone::Fixed(-150).name(1)), ("CEST".into(), "UTC-2:30".into()));
        assert_eq!((Zone::Central.local(1_782_000_000), Zone::Fixed(-60).local(1000), Zone::Uk.local(0)), (1_782_007_200, 0, 0));
    }
}
