//! The self test after the start: what it found, in words, and laid out for 40 or 80 columns. What there is to be told the kernel finds out.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod card;
mod table;

pub use card::card_name;
pub use table::{Link, Marks, Row, section};

use alloc::{format, string::String};

/// Narrower than this a device has two lines, one for its name and one for all else.
const WIDE: usize = 60;

fn len(text: &str) -> usize {
    text.chars().count()
}

/// With `between` before it if something is there already; nothing for nothing.
fn add(all: &mut String, between: &str, text: &str) {
    if !text.is_empty() {
        if !all.is_empty() {
            all.push_str(between);
        }
        all.push_str(text);
    }
}

/// A new line that begins with so many spaces.
fn next(text: &mut String, indent: usize) {
    text.push('\n');
    for _ in 0..indent {
        text.push(' ');
    }
}

/// One line if that is possible, without commas if need be, else several that are parted at a comma, or between two words of what is too long.
pub fn fit(text: &str, width: usize) -> String {
    let mut all = String::new();
    flow(&mut all, text, width, 0);
    all
}

/// The same behind the spaces with which the last line of `all` begins, as all others do.
fn flow(all: &mut String, text: &str, width: usize, indent: usize) {
    let commas = text.bytes().filter(|b| *b == b',').count();
    if indent + len(text) <= width {
        return all.push_str(text);
    }
    if indent + len(text) - commas <= width {
        return text.split(',').for_each(|part| all.push_str(part));
    }
    for part in text.split_inclusive(',') {
        put(all, part.trim_ascii(), width, indent);
    }
}

/// The columns of the last line.
fn column(all: &str) -> usize {
    all.chars().rev().take_while(|c| *c != '\n').count()
}

/// Something that belongs together, on the same line if there is room, else on the next one.
fn put(all: &mut String, part: &str, width: usize, indent: usize) {
    let at = column(all);
    if at > indent {
        if at + 1 + len(part) <= width {
            all.push(' ');
            return all.push_str(part);
        }
        next(all, indent);
    }
    if indent + len(part) <= width { all.push_str(part) } else { words(all, part, width, indent) }
}

/// Parted between any two words; one that is longer than a line is cut.
fn words(all: &mut String, text: &str, width: usize, indent: usize) {
    for word in text.split_ascii_whitespace() {
        let mut at = column(all);
        if at > indent {
            if at + 1 + len(word) <= width {
                all.push(' ');
            } else {
                next(all, indent);
            }
            at = column(all);
        }
        all.push_str(&table::cut(word, width.saturating_sub(at)));
    }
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

/// `fault`: what is wrong with its cores, or empty.
pub fn processor(mhz: u32, celsius: u32, fault: &str) -> String {
    let mut text = format!("4x Cortex-A72, {mhz} MHz, {celsius} \u{b0}C");
    add(&mut text, ", ", fault);
    text
}

/// Version and MHz of the graphics chip, if it answers: QEMU has none, which is no fault.
pub fn graphics(chip: Option<([u32; 2], u32)>) -> String {
    match chip {
        Some(([major, minor], mhz)) => format!("{}V3D {major}.{minor}, {mhz} MHz", if major == 4 { "VideoCore VI, " } else { "" }),
        None => "no answer".into(),
    }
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

    pub fn text(&self) -> String {
        let Self { size, free, tested, errors } = *self;
        let mut text = format!("{size} MB, {free} MB free, ");
        text += &match errors {
            0 if tested == 0 => "not tested".into(),
            0 if tested < free => format!("{tested} MB tested OK"),
            0 => "test OK".into(),
            _ => format!("{errors} errors in {tested} MB"),
        };
        text
    }
}

/// What the keyboard, mouse or remote is for people.
pub fn functions(keyboard: bool, mouse: bool, us: bool) -> &'static str {
    match (keyboard, mouse, us) {
        (true, false, false) => "keyboard (German)",
        (true, false, true) => "keyboard (US)",
        (true, true, false) => "keyboard (German), mouse",
        (true, true, true) => "keyboard (US), mouse",
        (false, true, _) => "mouse",
        (false, false, _) => "remote",
    }
}

/// Of one by radio that isn't here.
pub const AWAY: &str = "paired, not connected";

/// A keyboard or mouse by radio, with maker and product if they are known. Never what it calls itself: many have the name of their owner in it, and everybody sees this.
pub fn by_radio(keyboard: bool, mouse: bool, (vendor, product): (u16, u16), here: bool, us: bool) -> Row {
    let mut name = String::from(if keyboard { "Keyboard" } else { "Mouse" });
    if vendor != 0 {
        name += &format!(" {vendor:04x}:{product:04x}");
    }
    let (words, short) = match here {
        true => (functions(keyboard, mouse, us), if keyboard { "keyboard" } else { "mouse" }),
        false => (AWAY, "paired"),
    };
    Row::hand(Link::Bluetooth, name, words.into(), short)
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
        assert_eq!(fit(&processor(1500, 47, ""), 31), "4x Cortex-A72, 1500 MHz, 47 \u{b0}C");
        let bad = processor(1500, 47, "core 1 doesn't answer");
        assert_eq!(fit(&bad, 71), "4x Cortex-A72, 1500 MHz, 47 \u{b0}C, core 1 doesn't answer");
        assert!(fit(&bad, 29).lines().all(|l| l.chars().count() <= 29));
    }

    #[test]
    fn chips() {
        let text = graphics(Some(([4, 2], 500)));
        assert_eq!((fit(&text, 31), text), ("VideoCore VI, V3D 4.2, 500 MHz".into(), "VideoCore VI, V3D 4.2, 500 MHz".into()));
        assert_eq!(graphics(None), "no answer");
    }

    #[test]
    fn memory() {
        let m = Memory { size: 4096, free: 3456, tested: 3456, errors: 0 };
        let text = |m: Memory| m.text();
        assert_eq!(text(m), "4096 MB, 3456 MB free, test OK");
        assert_eq!(fit(&m.text(), 31), text(m));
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
    fn keyboards_by_radio() {
        assert_eq!(by_radio(true, false, (0x4C, 0x321), true, false).log(), "Bluetooth | Keyboard 004c:0321 | keyboard (German)");
        assert_eq!(by_radio(true, true, (0x4C, 0x321), true, true).log(), "Bluetooth | Keyboard 004c:0321 | keyboard (US), mouse");
        assert_eq!(by_radio(true, false, (0x4C, 0x321), false, false).log(), "Bluetooth | Keyboard 004c:0321 | paired, not connected");
        assert_eq!(by_radio(true, false, (0, 0), false, false).log(), "Bluetooth | Keyboard | paired, not connected");
        assert_eq!(by_radio(false, true, (1, 2), true, false).log(), "Bluetooth | Mouse 0001:0002 | mouse");
        // On a television in 40 columns, and with others.
        for (width, most) in [(71, 9), (31, 9), (31, 3), (71, 3)] {
            let mut rows = [(); 3].map(|()| by_radio(true, false, (0x4C, 0x321), false, false));
            let all = section(&mut rows, width, most);
            assert!(all.len() == 3 && all.iter().all(|(text, good)| *good && text.contains("Keyboard") && text.lines().all(|l| len(l) <= width)), "{all:?}");
        }
    }

    #[test]
    fn gives_up_commas_first() {
        let pieces = "SD PAL, SCART, 720x576i, 50.00 Hz";
        assert_eq!(fit(pieces, 71), "SD PAL, SCART, 720x576i, 50.00 Hz");
        assert_eq!(fit(pieces, 31), "SD PAL SCART 720x576i 50.00 Hz");
        assert_eq!(fit(pieces, 25), "SD PAL, SCART, 720x576i,\n50.00 Hz");
        assert_eq!(fit("198.51.100.100 (static), 1000 Mbit/s", 31), "198.51.100.100 (static),\n1000 Mbit/s");
        assert_eq!(fit("one that is too long, two", 12), "one that is\ntoo long,\ntwo");
    }
}
