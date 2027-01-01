//! Whose a program is. *Flyback's is only one that Flyback knows by its name and its SHA-256*: a kernel brings the sums of the apps that were built with it,
//! and notes those that a signed update has brought. All others are by others, whatever they are called: they see their own folder, and a person says
//! what else.
//!
//! The noted ones are there for the way back: an older kernel finds newer apps after a trial that failed, and has brought them itself.

use alloc::{format, string::String, vec::Vec};

/// Of the first `Head::size` bytes of a file.
pub type Sum = [u8; 32];

/// So many programs of one app are remembered: that of this kernel, the one before, and some of whoever tries things.
const LAST: usize = 4;
/// Of all.
const MOST: usize = 64;
/// Bytes of the file with them. More is another file.
pub const MOST_TEXT: usize = MOST * (8 + 1 + 64 + 1);

/// What a kernel brings, `RECORD` bytes each: the name, with zeros behind it, and the sum.
pub const RECORD: usize = 8 + 32;

/// Whether `table` has this program.
pub fn knows(table: &[u8], name: &str, sum: &Sum) -> bool {
    table.as_chunks::<RECORD>().0.iter().any(|r| r[8..] == *sum && r[..8].trim_ascii_end().split(|b| *b == 0).next().is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes())))
}

/// A line of the table.
pub fn record(name: &str, sum: &Sum) -> [u8; RECORD] {
    let mut out = [0; RECORD];
    out.iter_mut().zip(name.bytes().take(8)).for_each(|(o, b)| *o = b.to_ascii_uppercase());
    out[8..].copy_from_slice(sum);
    out
}

/// Those that signed updates have brought, the newest one last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Noted(Vec<(String, Sum)>);

impl Noted {
    /// Lines `NEOGEO 0123...`, the sum in hex. Whatever is no such line is left out.
    pub fn read(text: &[u8]) -> Self {
        let line = |l: &[u8]| {
            let (name, sum) = core::str::from_utf8(l).ok()?.trim().split_once(' ')?;
            let is_name = (1..=8).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric());
            is_name.then_some((name.to_ascii_uppercase(), sum_of(sum)?))
        };
        Self(text.split(|b| *b == b'\n').filter_map(line).take(MOST).collect())
    }

    pub fn text(&self) -> String {
        self.0.iter().map(|(name, sum)| format!("{name} {}\n", hex(sum))).collect()
    }

    pub fn has(&self, name: &str, sum: &Sum) -> bool {
        self.0.iter().any(|(n, s)| n.eq_ignore_ascii_case(name) && s == sum)
    }

    /// Those that came first make room.
    pub fn add(&mut self, name: &str, sum: &Sum) {
        self.0.retain(|(n, s)| !(n.eq_ignore_ascii_case(name) && s == sum));
        while self.0.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).count() >= LAST {
            let first = self.0.iter().position(|(n, _)| n.eq_ignore_ascii_case(name)).unwrap_or(0);
            self.0.remove(first);
        }
        if self.0.len() >= MOST {
            self.0.remove(0);
        }
        self.0.push((name.to_ascii_uppercase(), *sum));
    }
}

pub fn hex(sum: &Sum) -> String {
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sum_of(hex: &str) -> Option<Sum> {
    let digits: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    let mut sum = [0; 32];
    if digits.len() != 64 {
        return None;
    }
    sum.iter_mut().zip(digits.as_chunks::<2>().0).for_each(|(s, [a, b])| *s = a << 4 | b);
    Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn only_name_and_sum_together() {
        let table = [record("neogeo", &[1; 32]), record("RADIO", &[2; 32]), record("weather1", &[3; 32])].concat();
        for (name, sum, known) in [("NEOGEO", 1, true), ("neogeo", 1, true), ("neogeo", 2, false), ("radio", 2, true), ("radi", 2, false), ("weather1", 3, true), ("weather", 3, false), ("", 1, false), ("", 0, false)] {
            assert_eq!(knows(&table, name, &[sum; 32]), known, "{name} {sum}");
        }
        assert!(!knows(&[], "neogeo", &[0; 32]) && !knows(&[0; RECORD - 1], "", &[0; 32]));
    }

    #[test]
    fn the_last_ones_are_remembered() {
        let mut noted = Noted::default();
        (0..6).for_each(|i| noted.add("neogeo", &[i; 32]));
        noted.add("RADIO", &[9; 32]);
        // Again: it isn't the oldest one any more.
        noted.add("NeoGeo", &[2; 32]);
        noted.add("NEOGEO", &[7; 32]);
        let there: Vec<u8> = (0..10).filter(|i| noted.has("neogeo", &[*i; 32])).collect();
        assert_eq!((there, noted.has("radio", &[9; 32])), (vec![2, 4, 5, 7], true));
        assert_eq!(Noted::read(noted.text().as_bytes()), noted);
        for i in 0..200u8 {
            noted.add(&format!("a{i}"), &[i; 32]);
        }
        assert_eq!((noted.0.len(), noted.has("a199", &[199; 32]), noted.has("radio", &[9; 32])), (MOST, true, false));
        assert!(noted.text().len() <= MOST_TEXT);
    }

    #[test]
    fn what_is_no_line_is_none() {
        let good = hex(&[0xAB; 32]);
        let text = format!("neogeo {good}\nneogeo {}\nradio\n\n../x {good}\nlongername {good}\nradio {good}0\nradio {}é\n", &good[1..], &good[2..]);
        assert_eq!(Noted::read(text.as_bytes()).0, [("NEOGEO".into(), [0xAB; 32])]);
        assert_eq!(Noted::read(&[0xFF; 100]), Noted::default());
    }
}
