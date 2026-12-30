//! `date`: a time as text, and text as a time.

use crate::work::Res;
use alloc::{format, string::String};
use luneo_beam_home::{Zone, day};

const DAY: i64 = 86_400;
/// The end of the year 9999.
const LAST: i64 = 253_402_300_799;

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Days since 1970 (Howard Hinnant's days_from_civil). Months may be more than 12 or less than 1.
fn days(year: i64, month: i64, d: i64) -> i64 {
    let (year, month) = (year + (month - 1).div_euclid(12), (month - 1).rem_euclid(12) + 1);
    let y = year - (month <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The week as ISO 8601 counts it, and its year: the first one has the first Thursday.
fn week(time: u64) -> (i64, i64) {
    let today = time as i64 / DAY;
    let thursday = today - (today + 3).rem_euclid(7) + 3;
    let year = day((thursday * DAY).max(0) as u64).0 as i64;
    (year, (thursday - days(year, 1, 1)) / 7 + 1)
}

/// `%Y-%m-%d`
pub fn date(pattern: &str, now: u64, zone: Zone) -> Res<String> {
    let mut out = String::new();
    write(&mut out, pattern, now, zone)?;
    Ok(out)
}

fn write(out: &mut String, pattern: &str, now: u64, zone: Zone) -> Res<()> {
    let local = zone.local(now);
    let (year, month, d) = day(local);
    let (hour, minute, second) = (local / 3600 % 24, local / 60 % 60, local % 60);
    let weekday = ((local as i64 / DAY + 4) % 7) as usize;
    let of_year = local as i64 / DAY - days(year as i64, 1, 1);
    let twelve = (hour + 11) % 12 + 1;
    let mut rest = pattern.chars();
    while let Some(c) = rest.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut c = rest.next();
        // How a number is filled: %-d has nothing in front, %_d a blank.
        let fill = c.filter(|c| matches!(c, '-' | '_' | '0'));
        if fill.is_some() {
            c = rest.next();
        }
        let number = |n: u64, width: usize, usual: char| match fill.unwrap_or(usual) {
            '-' => format!("{n}"),
            '_' => format!("{n:width$}"),
            _ => format!("{n:0width$}"),
        };
        let whole = |out: &mut String, pattern: &str| write(out, pattern, now, zone);
        *out += &match c {
            Some('Y') => number(year, 1, '0'),
            Some('C') => number(year / 100, 2, '0'),
            Some('y') => number(year % 100, 2, '0'),
            Some('m') => number(month, 2, '0'),
            Some('d') => number(d, 2, '0'),
            Some('e') => number(d, 2, '_'),
            Some('j') => number(of_year as u64 + 1, 3, '0'),
            Some('H') => number(hour, 2, '0'),
            Some('k') => number(hour, 2, '_'),
            Some('I') => number(twelve, 2, '0'),
            Some('l') => number(twelve, 2, '_'),
            Some('M') => number(minute, 2, '0'),
            Some('S') => number(second, 2, '0'),
            Some('V') => number(week(local).1 as u64, 2, '0'),
            Some('G') => number(week(local).0 as u64, 1, '0'),
            Some('u') => format!("{}", if weekday == 0 { 7 } else { weekday }),
            Some('w') => format!("{weekday}"),
            Some('s') => format!("{now}"),
            // The clock knows whole seconds.
            Some('N') => "000000000".into(),
            Some('A') => DAYS[weekday].into(),
            Some('a') => DAYS[weekday][..3].into(),
            Some('B') => MONTHS[month as usize - 1].into(),
            Some('b' | 'h') => MONTHS[month as usize - 1][..3].into(),
            Some('p') => if hour < 12 { "AM" } else { "PM" }.into(),
            Some('P') => if hour < 12 { "am" } else { "pm" }.into(),
            Some('Z') => zone.name(now),
            Some('z') => {
                let minutes = zone.offset(now) / 60;
                format!("{}{:02}{:02}", if minutes < 0 { '-' } else { '+' }, minutes.abs() / 60, minutes.abs() % 60)
            }
            Some('n') => "\n".into(),
            Some('t') => "\t".into(),
            Some('%') => "%".into(),
            Some('F') => {
                whole(out, "%Y-%m-%d")?;
                continue;
            }
            Some('T' | 'X') => {
                whole(out, "%H:%M:%S")?;
                continue;
            }
            Some('R') => {
                whole(out, "%H:%M")?;
                continue;
            }
            Some('D' | 'x') => {
                whole(out, "%m/%d/%y")?;
                continue;
            }
            Some('c') => {
                whole(out, "%a %b %e %H:%M:%S %Y")?;
                continue;
            }
            c => return Err(format!("date: %{} isn't known", c.unwrap_or(' '))),
        };
    }
    Ok(())
}

/// Numbers with signs between them, as many as there are.
fn numbers<const N: usize>(text: &str, by: char) -> Option<([i64; N], usize)> {
    let (mut all, mut n) = ([0; N], 0);
    for part in text.split(by) {
        let fits = (1..=4).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
        *all.get_mut(n).filter(|_| fits)? = part.parse().ok()?;
        n += 1;
    }
    Some((all, n))
}

/// `18:30` or `18:30:05` as seconds.
fn clock(text: &str) -> Option<i64> {
    let ([h, m, s], n) = numbers::<3>(text, ':')?;
    (n > 1 && h < 24 && m < 60 && s < 60).then_some(h * 3600 + m * 60 + s)
}

/// `2026-12-31`
fn calendar(text: &str) -> Option<i64> {
    let ([y, m, d], n) = numbers::<3>(text, '-')?;
    let at = days(y, m, d);
    // The 30th of February is none.
    (n == 3 && y >= 1970 && (1..=12).contains(&m) && day((at * DAY) as u64) == (y as u64, m as u64, d as u64)).then_some(at)
}

/// Whether it can be said without a clock.
pub fn needs_clock(text: &str) -> bool {
    !text.trim_start().starts_with('@')
}

/// `@0`, `2026-12-31 18:00`, `yesterday`, `3 days ago`, `+2 weeks`, `next month`; several of them behind each other.
pub fn when(text: &str, now: u64, mut zone: Zone) -> Option<u64> {
    let text = text.trim().to_ascii_lowercase();
    let good = |t: i64| u64::try_from(t).ok().filter(|t| *t <= LAST as u64);
    if let Some(seconds) = text.strip_prefix('@') {
        return good(seconds.parse().ok()?);
    }
    if text.ends_with('z') || text.ends_with(" utc") {
        zone = Zone::Utc;
    }
    let local = zone.local(now) as i64;
    let (mut date, mut time) = (local / DAY, local % DAY);
    let (mut months, mut more, mut seconds) = (0i64, 0i64, 0i64);
    // 2026-12-31T18:00Z is two words, 3days, too.
    let words = text.split_whitespace().flat_map(|w| match w.split_once('t') {
        Some((day, clock)) if calendar(day).is_some() => [day, clock],
        _ => {
            let digits = w.trim_start_matches(['+', '-']).trim_start_matches(|c: char| c.is_ascii_digit());
            let at = w.len() - digits.len();
            if at > 0 && digits.starts_with(|c: char| c.is_ascii_lowercase()) { [&w[..at], digits] } else { [w, ""] }
        }
    });
    let mut words = words.filter(|w| !w.is_empty()).peekable();
    words.peek()?;
    while let Some(w) = words.next() {
        let n = match w {
            "now" | "today" | "utc" | "z" => continue,
            "yesterday" => {
                more -= 1;
                continue;
            }
            "tomorrow" => {
                more += 1;
                continue;
            }
            "midnight" => {
                time = 0;
                continue;
            }
            "noon" => {
                time = DAY / 2;
                continue;
            }
            "next" => 1,
            "last" => -1,
            w => {
                if let Some(at) = calendar(w) {
                    // A day alone begins at midnight.
                    (date, time) = (at, 0);
                    continue;
                }
                if let Some(at) = clock(w.trim_end_matches('z')) {
                    time = at;
                    continue;
                }
                // One of them alone is a unit: "day ago" isn't said, "week" is.
                w.parse::<i64>().ok().filter(|n| n.abs() <= 1_000_000_000)?
            }
        };
        let unit = words.next()?;
        let n = if words.next_if_eq(&"ago").is_some() { -n } else { n };
        match unit.trim_end_matches('s') {
            // It lost its own s.
            "ec" | "econd" | "sec" | "second" => seconds += n,
            "min" | "minute" => seconds += n * 60,
            "hour" => seconds += n * 3600,
            "day" => more += n,
            "week" => more += n * 7,
            "fortnight" => more += n * 14,
            "month" => months += n,
            "year" => months += n * 12,
            _ => return None,
        }
    }
    if months != 0 {
        let (y, m, d) = day((date * DAY) as u64);
        date = days(y as i64, m as i64 + months, d as i64);
    }
    let at = date.checked_add(more)?.checked_mul(DAY)? + time;
    good(zone.utc(good(at)?) as i64 + seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written() {
        assert_eq!(date("%Y%m%d-%H%M%S %s%%", 1_798_416_061, Zone::Utc).as_deref(), Ok("20261228-000101 1798416061%"));
        assert_eq!(date("%F %T %Z %z", 1_798_416_061, Zone::Fixed(-210)).as_deref(), Ok("2026-12-27 20:31:01 UTC-3:30 -0330"));
        assert_eq!(date("%A %a %B %b %j %V %G %u %w %I%p %-d %-m %_H.%e.%k|%y", 1_798_416_061, Zone::Utc).as_deref(), Ok("Monday Mon December Dec 362 53 2026 1 1 12AM 28 12  0.28. 0|26"));
        assert!(date("%Q", 0, Zone::Utc).is_err() && date("%", 0, Zone::Utc).is_err());
    }

    #[test]
    fn read() {
        let now = 1_798_416_061;
        let of = |text: &str| when(text, now, Zone::Utc).map(|t| date("%F %T", t, Zone::Utc).unwrap());
        for (text, means) in [
            ("@0", "1970-01-01 00:00:00"), ("now", "2026-12-28 00:01:01"), ("yesterday", "2026-12-27 00:01:01"), ("2026-02-28", "2026-02-28 00:00:00"), ("2026-02-28 18:30", "2026-02-28 18:30:00"),
            ("2026-02-28T18:30:05Z", "2026-02-28 18:30:05"), ("3 days ago", "2026-12-25 00:01:01"), ("+2 weeks", "2027-01-11 00:01:01"), ("-1 hour", "2026-12-27 23:01:01"), ("next month", "2027-01-28 00:01:01"),
            ("2027-01-31 +1 month", "2027-03-03 00:00:00"), ("1year", "2027-12-28 00:01:01"), ("tomorrow 08:00", "2026-12-29 08:00:00"), ("90 seconds", "2026-12-28 00:02:31"), ("2026-01-01 10 min ago", "2025-12-31 23:50:00"),
        ] {
            assert_eq!(of(text).as_deref(), Some(means), "{text}");
        }
        for text in ["", "soon", "2026-02-30", "2026-13-01", "25:00", "3", "3 moons", "@-5", "@x", "-999999999 years", "999999999 years", "99999999999 days", "1969-01-01", "+", "1-1", "é", "3é", "@999999999999999999"] {
            assert_eq!(of(text), None, "{text}");
        }
        assert_eq!(when("2026-07-01 12:00", now, Zone::Central), when("2026-07-01 10:00 utc", now, Zone::Central));
    }
}
