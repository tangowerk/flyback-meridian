//! How full a device says its battery is, in one of its reports. Where that is stands in its description; the numbers of the usages are from the HID
//! usage tables and from those for power devices.

use crate::hid::{CONSTANT, Field, Main, VARIABLE, walk};
use alloc::{format, string::String};

/// "Battery strength": as much of its range.
const STRENGTH: u32 = 6 << 16 | 0x20;
/// "Absolute state of charge": percent, whatever range it has.
const CHARGE: u32 = 0x85 << 16 | 0x65;

const MICROSOFT: u16 = 0x045E;
/// By cable and by radio.
const APPLE: [u16; 2] = [0x05AC, 0x004C];
/// Of Apple's keyboards: flags, then percent. For those whose description doesn't say so.
const APPLES: Field = Field { id: 0x90, size: 8, bit: 8, min: 0, max: 100 };

#[derive(Clone, Copy, Debug)]
enum How {
    Percent,
    Range,
    /// Xbox controllers with older firmware, as xpadneo's docs/reports/xb1s_battery_event.md has it.
    Xbox,
}

#[derive(Clone, Copy, Debug)]
pub struct Battery {
    field: Field,
    how: How,
    /// Its reports begin with their number.
    ids: bool,
}

impl Battery {
    pub fn described(descriptor: &[u8], (vendor, _): (u16, u16)) -> Option<Self> {
        let mut found = None;
        let (ids, _) = walk(descriptor, |main| {
            let Main::Input { global, usages, start, flags } = main else { return };
            if flags & CONSTANT != 0 || flags & VARIABLE == 0 || found.is_some() {
                return;
            }
            found = (0..global.count.min(32)).find_map(|n| {
                let how = match usages.get(n)? {
                    CHARGE => How::Percent,
                    STRENGTH if vendor == MICROSOFT => How::Xbox,
                    STRENGTH => How::Range,
                    _ => return None,
                };
                Some((global.field(start, n)?, how))
            });
        });
        let apples = || (ids && APPLE.contains(&vendor)).then_some((APPLES, How::Percent));
        found.or_else(apples).map(|(field, how)| Self { field, how, ids })
    }

    /// `None`: the report is about something else. In it `None`: the battery isn't in use, or what it says makes no sense.
    pub fn report(&self, data: &[u8]) -> Option<Option<String>> {
        let (id, data) = if self.ids { data.split_first().map(|(id, rest)| (*id, rest))? } else { (0, data) };
        let value = self.field.read(id, data)?;
        Some(match self.how {
            How::Percent => percent(value.into()),
            How::Range => {
                let (min, range) = (i64::from(self.field.min), i64::from(self.field.max) - i64::from(self.field.min));
                if range > 0 { percent(((i64::from(value) - min) * 100 + range / 2) / range) } else { None }
            }
            How::Xbox => {
                const ON: i32 = 0x80;
                const CHARGING: i32 = 0x10;
                let level = ["almost empty", "low", "medium", "full"][value as usize & 3];
                // Without a source of its own it is fed by the cable.
                (value & ON != 0 && value >> 2 & 3 != 0).then(|| format!("{level}{}", if value & CHARGING != 0 { ", charging" } else { "" }))
            }
        })
    }
}

/// Whether somebody should look for a cable, of what `Battery::report` and `percent` say.
pub fn is_low(said: &str) -> bool {
    const LOW: u8 = 10;
    said == "almost empty" || said.strip_suffix(" %").and_then(|n| n.parse().ok()).is_some_and(|n: u8| n <= LOW)
}

/// In words; `None`: more than all.
pub fn percent(value: i64) -> Option<String> {
    (0..=100).contains(&value).then(|| format!("{value} %"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYS: &[u8] = &[0x05, 1, 0x09, 6, 0xA1, 1, 0x85, 1, 0x05, 7, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0xC0];

    fn with(more: &[u8]) -> alloc::vec::Vec<u8> {
        [KEYS, more].concat()
    }

    fn says(b: &Battery, data: &[u8]) -> Option<Option<String>> {
        b.report(data)
    }

    #[test]
    fn percent_behind_flags() {
        // Three flags, five bits of nothing, then the charge, whose range is all of the byte.
        let more = [0x05, 0x84, 0x09, 5, 0xA1, 1, 0x85, 0x90, 0x05, 0x85, 0x09, 0x44, 0x09, 0x45, 0x09, 0x46, 0x25, 1, 0x75, 1, 0x95, 3, 0x81, 2, 0x95, 5, 0x81, 1, 0x09, 0x65, 0x26, 0xFF, 0, 0x75, 8, 0x95, 1, 0x81, 2, 0xC0];
        let b = Battery::described(&with(&more), (1, 2)).unwrap();
        assert_eq!(says(&b, &[0x90, 7, 80]), Some(Some("80 %".into())));
        assert_eq!((says(&b, &[0x90, 0, 0]), says(&b, &[0x90, 0, 100]), says(&b, &[0x90, 0, 101])), (Some(Some("0 %".into())), Some(Some("100 %".into())), Some(None)));
        // Another report, one that is cut off, and none.
        assert!([&[1u8, 7, 80][..], &[0x90, 7], &[0x90], &[]].iter().all(|d| says(&b, d).is_none()));
    }

    #[test]
    fn as_much_of_its_range() {
        let more = [0x05, 6, 0x09, 0x20, 0xA1, 1, 0x85, 4, 0x09, 0x20, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 1, 0x81, 2, 0xC0];
        let b = Battery::described(&with(&more), (0x2DC8, 1)).unwrap();
        assert_eq!([0, 128, 255].map(|v| says(&b, &[4, v]).flatten().unwrap()), ["0 %", "50 %", "100 %"]);
        // The same of Microsoft are flags.
        let b = Battery::described(&with(&more), (MICROSOFT, 0x02E0)).unwrap();
        let xbox = |v| says(&b, &[4, v]).unwrap();
        assert_eq!([0x84, 0x85, 0x8A, 0x8B, 0x9A].map(|v| xbox(v).unwrap()), ["almost empty", "low", "medium", "full", "medium, charging"]);
        // By cable, and one that is just going.
        assert_eq!((xbox(0x80), xbox(0x07)), (None, None));
    }

    #[test]
    fn low_ones_are_told_apart() {
        assert!(["almost empty", "10 %", "0 %"].into_iter().all(is_low));
        assert!(!["almost empty, charging", "low", "11 %", "100 %", ""].into_iter().any(is_low));
    }

    #[test]
    fn apples_that_dont_say_it() {
        let b = Battery::described(KEYS, (0x4C, 0x0321)).unwrap();
        assert_eq!((says(&b, &[0x90, 4, 65]), says(&b, &[1, 0, 0])), (Some(Some("65 %".into())), None));
        assert!(Battery::described(KEYS, (0x46D, 1)).is_none() && Battery::described(&[], (0x4C, 0x0321)).is_none());
    }

    #[test]
    fn nothing_is_too_strange() {
        let mut value = 7u32;
        let mut next = || {
            value = value.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (value >> 24) as u8
        };
        for round in 0..20_000 {
            let mut d = with(&[0x05, 6, 0x09, 0x20, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 1, 0x81, 2]);
            for _ in 0..3 {
                let at = next() as usize % d.len();
                d[at] = next();
            }
            if let Some(b) = Battery::described(&d, (if round % 2 == 0 { MICROSOFT } else { 1 }, 1)) {
                let data: [u8; 12] = core::array::from_fn(|_| next());
                (0..12).for_each(|n| _ = b.report(&data[..n]));
            }
        }
    }
}
