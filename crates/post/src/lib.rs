//! The self test after the start: what it found, in words, and laid out for 40 or 80 columns. What there is to be told the kernel finds out.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod card;
mod table;

pub use card::card_name;
pub use table::{Link, Row, section};

use alloc::{format, string::{String, ToString}, vec, vec::Vec};

/// Narrower than this a device has two lines, one for its name and one for all else.
const WIDE: usize = 60;

/// One line if that is possible, without commas if need be, else several that are parted between two pieces, or two words of one that is too long.
pub fn fit(pieces: &[String], width: usize) -> String {
    let line = pieces.join(", ");
    if line.chars().count() <= width {
        return line;
    }
    let tight = pieces.join(" ");
    if tight.chars().count() <= width {
        return tight;
    }
    let mut lines: Vec<String> = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        let piece = if i + 1 < pieces.len() { format!("{piece},") } else { piece.clone() };
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + piece.chars().count() <= width => *line += &format!(" {piece}"),
            _ => lines.extend(table::wrap(&piece, width)),
        }
    }
    lines.join("\n")
}

/// As it stands on the package: 1000 to the next unit.
pub fn size(bytes: u64) -> String {
    let (unit, name) = match bytes {
        999_500_000_000.. => (1_000_000_000_000, "TB"),
        999_500_000.. => (1_000_000_000, "GB"),
        _ => (1_000_000, "MB"),
    };
    let tenths = (bytes / (unit / 100) + 5) / 10;
    if tenths < 100 && !tenths.is_multiple_of(10) { format!("{}.{} {name}", tenths / 10, tenths % 10) } else { format!("{} {name}", bytes.saturating_add(unit / 2) / unit) }
}

/// `fault`: what is wrong with its cores.
pub fn processor(mhz: u32, celsius: u32, fault: Option<&str>) -> Vec<String> {
    let mut pieces = vec!["4x Cortex-A72".to_string(), format!("{mhz} MHz"), format!("{celsius} \u{b0}C")];
    pieces.extend(fault.map(String::from));
    pieces
}

/// Megabytes that are free, tested and not left out, and words that were wrong.
#[derive(Clone, Copy, Debug)]
pub struct Memory {
    pub size: usize,
    pub free: usize,
    pub tested: usize,
    pub errors: usize,
}

impl Memory {
    pub fn is_good(&self) -> bool {
        self.errors == 0
    }

    pub fn pieces(&self) -> Vec<String> {
        let Self { size, free, tested, errors } = *self;
        vec![format!("{size} MB"), format!("{free} MB free"), match errors {
            0 if tested == 0 => "not tested".to_string(),
            0 if tested < free => format!("{tested} MB tested OK"),
            0 => "test OK".to_string(),
            _ => format!("{errors} errors in {tested} MB"),
        }]
    }
}

/// What the keyboard, mouse or remote is for people.
pub fn functions(keyboard: bool, mouse: bool, us: bool) -> String {
    let mut all = Vec::new();
    if keyboard {
        all.push(if us { "keyboard (US)" } else { "keyboard (German)" });
    }
    if mouse {
        all.push("mouse");
    }
    if all.is_empty() { "remote".into() } else { all.join(", ") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        for (bytes, text) in [
            (0, "0 MB"), (4_000_000, "4 MB"), (64_550_000, "65 MB"), (999_400_000, "999 MB"), (999_600_000, "1 GB"), (7_800_000_000, "7.8 GB"), (9_970_000_000, "10 GB"),
            (63_864_569_856, "64 GB"), (256_060_514_304, "256 GB"), (1_000_204_886_016, "1 TB"), (2_000_398_934_016, "2 TB"), (1_234_000_000_000, "1.2 TB"), (999_600_000_000, "1 TB"),
        ] {
            assert_eq!(size(bytes), text);
        }
        size(u64::MAX);
    }

    #[test]
    fn processors() {
        assert_eq!(fit(&processor(1500, 47, None), 31), "4x Cortex-A72, 1500 MHz, 47 \u{b0}C");
        let bad = processor(1500, 47, Some("core 1 doesn't answer"));
        assert_eq!(fit(&bad, 71), "4x Cortex-A72, 1500 MHz, 47 \u{b0}C, core 1 doesn't answer");
        assert!(fit(&bad, 29).lines().all(|l| l.chars().count() <= 29));
    }

    #[test]
    fn memory() {
        let m = Memory { size: 4096, free: 3456, tested: 3456, errors: 0 };
        let text = |m: Memory| m.pieces().join(", ");
        assert_eq!(text(m), "4096 MB, 3456 MB free, test OK");
        assert_eq!(fit(&m.pieces(), 31), text(m));
        assert_eq!(text(Memory { tested: 1200, ..m }), "4096 MB, 3456 MB free, 1200 MB tested OK");
        assert_eq!(text(Memory { tested: 0, ..m }), "4096 MB, 3456 MB free, not tested");
        let bad = Memory { errors: 12, ..m };
        assert_eq!(text(bad), "4096 MB, 3456 MB free, 12 errors in 3456 MB");
        assert!(m.is_good() && !bad.is_good());
    }

    #[test]
    fn says_what_a_device_does() {
        assert_eq!(functions(true, true, false), "keyboard (German), mouse");
        assert_eq!(functions(true, false, true), "keyboard (US)");
        assert_eq!(functions(false, true, false), "mouse");
        assert_eq!(functions(false, false, false), "remote");
    }

    #[test]
    fn gives_up_commas_first() {
        let pieces = ["SD PAL", "SCART", "720x576i", "50.00 Hz"].map(String::from);
        assert_eq!(fit(&pieces, 71), "SD PAL, SCART, 720x576i, 50.00 Hz");
        assert_eq!(fit(&pieces, 31), "SD PAL SCART 720x576i 50.00 Hz");
        assert_eq!(fit(&pieces, 25), "SD PAL, SCART, 720x576i,\n50.00 Hz");
        assert_eq!(fit(&["192.168.100.100 (DHCP)", "1000 Mbit/s"].map(String::from), 31), "192.168.100.100 (DHCP),\n1000 Mbit/s");
        assert_eq!(fit(&["one that is too long".into(), "two".into()], 12), "one that is\ntoo long,\ntwo");
    }
}
