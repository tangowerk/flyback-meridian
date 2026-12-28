//! The page with the saved states of the running game: when each was saved, and what it looked like.

use crate::menu::Panel;
use crate::view::{DIM, LINE, PANEL, View};
use alloc::sync::Arc;
use core::fmt;
use luneo_beam_saves::{OWN, THUMB, Thumb};

/// A state on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    /// Grows with every state of the game.
    pub number: u32,
    /// Seconds since 1970, 0: unknown.
    pub time: u64,
    pub picture: Option<Arc<Thumb>>,
}

/// First where one was before the last loading or reset, then those that a person saved.
pub type States = [Option<Saved>; 1 + OWN as usize];

/// How long ago, as a person would say it: there is no time zone to tell the hour in. Both in seconds since 1970, 0: unknown.
pub struct Age {
    pub now: u64,
    pub then: u64,
}

impl fmt::Display for Age {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        const MINUTE: u64 = 60;
        const HOUR: u64 = 60 * MINUTE;
        const DAY: u64 = 24 * HOUR;
        if self.then == 0 {
            return f.write_str("saved");
        }
        // A clock that isn't set yet, or was wrong once.
        let Some(age) = self.now.checked_sub(self.then).filter(|a| *a < 14 * DAY) else {
            let (y, m, d) = date(self.then / DAY);
            return write!(f, "{y}-{m:02}-{d:02}");
        };
        match age {
            ..MINUTE => f.write_str("just now"),
            MINUTE..HOUR => write!(f, "{} min ago", age / MINUTE),
            HOUR..DAY => write!(f, "{} h ago", age / HOUR),
            _ => write!(f, "{} day{} ago", age / DAY, if age < 2 * DAY { "" } else { "s" }),
        }
    }
}

/// Year, month and day, from the days since 1970 (Howard Hinnant's civil_from_days).
fn date(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (month <= 2) as u64, month, doy - (153 * mp + 2) / 5 + 1)
}

/// The row to begin with: for saving the first empty one or else the oldest, for loading the newest.
pub(crate) fn first_row(states: &States, save: bool) -> usize {
    let number = |i: &usize| states[*i].as_ref().map_or(0, |s| s.number);
    match save {
        true => (1..states.len()).min_by_key(number).unwrap_or(1) - 1,
        false => (1..states.len()).rev().max_by_key(number).filter(|i| states[*i].is_some()).map_or(0, |i| i - 1),
    }
}

/// The state that a row stands for. The one that only can be loaded is the last, so that a digit always means the same state.
pub(crate) fn state(row: usize) -> usize {
    (row + 1) % (1 + OWN as usize)
}

pub(crate) fn rows(save: bool) -> usize {
    OWN as usize + !save as usize
}

pub(crate) fn view(v: &mut View, states: &States, save: bool, row: usize, now: u64) {
    let (title, hint) = if save { ("SAVE STATE", "OK save  Back") } else { ("LOAD STATE", "OK load  Back") };
    let mut p = Panel::new(v, title, rows(save), hint);
    for i in 0..rows(save) {
        let n = state(i);
        let mut name = crate::Text::<12>::new();
        // Never fails: what doesn't fit is cut off.
        let _ = if n == 0 { fmt::write(&mut name, format_args!("Undo")) } else { fmt::write(&mut name, format_args!("{n}")) };
        let y = p.row(i, i == row, core::str::from_utf8(name.bytes()).unwrap_or(""));
        match &states[n] {
            Some(s) => p.value(y, format_args!("{}", Age { now, then: s.time })),
            None => p.faint(y, format_args!("empty")),
        }
    }
    let (x, y) = p.beside();
    let (w, h) = (THUMB.0 as i32, THUMB.1 as i32);
    // Narrow modes have no room for it.
    if x + w + 8 > v.size().0 {
        return;
    }
    v.fill(x, y, w + 4, h + 4, LINE);
    v.fill(x + 2, y + 2, w, h, PANEL | 0xFF00_0000);
    match states[state(row.min(rows(save) - 1))].as_ref().and_then(|s| s.picture.clone()) {
        Some(picture) => v.picture = Some((x + 2, y + 2, picture)),
        None => _ = v.text(x + 2 + (w - 80) / 2, y + h / 2 - 2, DIM, format_args!("no picture")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages() {
        let now = 1_798_471_502;
        let age = |then| format!("{}", Age { now, then });
        for (seconds, text) in [(0, "just now"), (59, "just now"), (60, "1 min ago"), (3599, "59 min ago"), (3600, "1 h ago"), (86_400, "1 day ago"), (3 * 86_400, "3 days ago")] {
            assert_eq!(age(now - seconds), text);
        }
        assert_eq!(age(0), "saved");
        assert_eq!(age(now - 40 * 86_400), "2026-11-18");
        // From the future: the clock isn't set.
        assert_eq!(format!("{}", Age { now: 0, then: now }), "2026-12-28");
        assert_eq!([0, 59, 11_016, 20_088].map(date), [(1970, 1, 1), (1970, 3, 1), (2000, 2, 29), (2024, 12, 31)]);
    }

    #[test]
    fn the_first_row() {
        let mut states = States::default();
        assert_eq!((first_row(&states, true), first_row(&states, false)), (0, 0));
        let saved = |number| Some(Saved { number, time: 0, picture: None });
        (states[0], states[1], states[3]) = (saved(9), saved(4), saved(12));
        assert_eq!((first_row(&states, true), first_row(&states, false)), (1, 2));
        (states[0], states[3]) = (saved(99), None);
        assert_eq!(first_row(&states, false), 0);
        states[1] = None;
        assert_eq!(first_row(&states, false), 0);
        (1..9).for_each(|i| states[i] = saved(20 - i as u32));
        assert_eq!((first_row(&states, true), first_row(&states, false)), (7, 0));
    }
}
