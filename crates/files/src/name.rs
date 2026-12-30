//! Names: long ones as people write them, and the short ones that every FAT card has for old systems.

use alloc::{string::String, vec::Vec};
use luneo_beam_home::Fault;

pub type Short = [u8; 11];
/// UTF-16 units of a long name.
const LONGEST: usize = 255;
/// Of a long name in one entry.
pub(crate) const LETTERS: usize = 13;
/// Name and extension of a short name are in small letters.
const SMALL: [u8; 2] = [0x08, 0x10];

/// Above ASCII, as most systems write them (code page 437; the letters of 850 are at the same places).
const ABOVE: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{A0}";

/// Upper and lower case are the same.
pub(crate) fn same(a: &str, b: &str) -> bool {
    a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

/// The parts of a path.
pub(crate) fn parts(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|p| !p.is_empty())
}

/// The folder of a path, and the name in it. `None` for the root folder.
pub(crate) fn split(path: &str) -> Option<(&str, &str)> {
    let path = path.trim_end_matches('/');
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    (!name.is_empty()).then_some((folder, name))
}

/// A new name, as it gets onto the card.
pub(crate) struct New {
    /// Without a tail of its own if there is no long one.
    short: Short,
    /// Letters of the short name before a tail.
    stem: usize,
    /// Which parts of the short name are in small letters.
    pub small: u8,
    pub long: Vec<u16>,
}

/// Whether a file or folder can have this name.
pub fn is_name(name: &str) -> bool {
    New::of(name).is_ok()
}

fn plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'()-@^_`{}~".contains(c)
}

impl New {
    pub fn of(name: &str) -> Result<Self, Fault> {
        let long: Vec<u16> = name.encode_utf16().collect();
        let bad = |c: char| c < ' ' || c == '\u{7F}' || "\"*/:<>?\\|".contains(c);
        // Other systems cut off a dot or a space at the end.
        if name.is_empty() || long.len() > LONGEST || name.chars().any(bad) || name.ends_with(['.', ' ']) {
            return Err(Fault::BadName);
        }
        let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
        let one_case = |t: &str| !(t.contains(|c: char| c.is_ascii_lowercase()) && t.contains(|c: char| c.is_ascii_uppercase()));
        let fits = (1..=8).contains(&stem.len()) && ending.len() <= 3 && [stem, ending].iter().all(|t| one_case(t) && t.chars().all(plain));
        let mut short = *b"           ";
        let mut put = |from: usize, text: &str, most: usize| {
            let letters = text.chars().filter(|c| !matches!(c, ' ' | '.')).map(|c| if plain(c) { c.to_ascii_uppercase() as u8 } else { b'_' });
            short[from..from + most].iter_mut().zip(letters).map(|(to, c)| *to = c).count()
        };
        let len = put(0, stem, 8);
        put(8, ending, 3);
        if len == 0 {
            // ".profile"
            short[0] = b'_';
        }
        let small = [stem, ending].iter().zip(SMALL).filter(|(t, _)| t.contains(|c: char| c.is_ascii_lowercase())).fold(0, |all, (_, bit)| all | bit);
        Ok(if fits { Self { short, stem: len, small, long: Vec::new() } } else { Self { short, stem: len.max(1), small: 0, long } })
    }

    /// Entries it needs in a folder.
    pub fn entries(&self) -> usize {
        self.long.len().div_ceil(LETTERS) + 1
    }

    /// The short name, with a tail that makes it one that isn't `taken`.
    pub fn short(&self, taken: impl Fn(&Short) -> bool) -> Short {
        if self.long.is_empty() {
            return self.short;
        }
        for n in 1..1_000_000u32 {
            let mut short = self.short;
            let digits = n.ilog10() as usize + 1;
            let at = self.stem.min(7 - digits);
            short[at..8].fill(b' ');
            short[at] = b'~';
            (0..digits).for_each(|i| short[at + digits - i] = b'0' + (n / 10u32.pow(i as u32) % 10) as u8);
            if !taken(&short) {
                return short;
            }
        }
        // There are never that many in a folder.
        self.short
    }
}

/// A sum that ties a long name to its short one.
pub(crate) fn sum(short: &Short) -> u8 {
    short.iter().fold(0u8, |sum, b| sum.rotate_right(1).wrapping_add(*b))
}

/// The short name as text.
pub(crate) fn text(short: &Short, small: u8) -> String {
    let mut out = String::new();
    for (part, bit) in [&short[..8], &short[8..]].into_iter().zip(SMALL) {
        let len = part.iter().rposition(|b| *b != b' ').map_or(0, |i| i + 1);
        if bit == SMALL[1] && len > 0 {
            out.push('.');
        }
        for (i, b) in part[..len].iter().enumerate() {
            // Another number for this letter, as it would mean that the entry is free.
            let b = if *b == 0x05 && i == 0 && bit == SMALL[0] { 0xE5 } else { *b };
            let c = if b.is_ascii() { b as char } else { ABOVE.chars().nth(b as usize - 128).unwrap_or('_') };
            if small & bit != 0 { out.extend(c.to_lowercase()) } else { out.push(c) }
        }
    }
    out
}

/// Files in the root folder that the Pi starts from, or that say how.
pub(crate) fn is_vital(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let (stem, ending) = name.rsplit_once('.').unwrap_or((&name, ""));
    matches!(ending, "elf" | "dat" | "dtb" | "cfg") || ending == "img" && stem.starts_with("kernel") || matches!(&name[..], "config.txt" | "tryboot.txt" | "cmdline.txt" | "bootcode.bin" | "update.pub")
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn short_names() {
        let new = |name: &str| {
            let new = New::of(name).unwrap();
            let short = new.short(|_| false);
            (core::str::from_utf8(&short).unwrap().to_string(), new.small, new.entries())
        };
        let is = |name: &str, small, entries| (name.to_string(), small, entries);
        assert_eq!(new("CONFIG.TXT"), is("CONFIG  TXT", 0, 1));
        assert_eq!(new("config.TXT"), is("CONFIG  TXT", 8, 1));
        assert_eq!(new("a"), is("A          ", 8, 1));
        assert_eq!(new("Config.txt"), is("CONFIG~1TXT", 0, 2));
        assert_eq!(new("Müllers Mühle.d64"), is("M_LLER~1D64", 0, 3));
        assert_eq!(new("a.b.c"), is("AB~1    C  ", 0, 2));
        assert_eq!(new(".x"), is("_~1     X  ", 0, 2));
        assert_eq!(new("1234567890123"), is("123456~1   ", 0, 2));
        assert_eq!(new("12345678901234"), is("123456~1   ", 0, 3));
        assert_eq!(&New::of("Long name").unwrap().short(|s| s[7] != b' ' && s[5] != b'~'), b"LONGN~10   ");
        for bad in ["", "a/b", "a:", "x.", "x ", "..", ".", "a\n", &"x".repeat(256)] {
            assert!(New::of(bad).is_err(), "{bad}");
        }
        assert_eq!((text(b"\x05B      TXT", 0), text(b"\x9AB      TXT", 0x18)), ("σB.TXT".into(), "üb.txt".into()));
        assert_eq!(ABOVE.chars().count(), 128);
    }

    #[test]
    fn the_pis_own_files() {
        for name in ["Config.txt", "KERNEL8.IMG", "kernel7.img", "start4.elf", "fixup4.dat", "bcm2711-rpi-4-b.dtb", "BEAM-A.CFG", "update.pub"] {
            assert!(is_vital(name), "{name}");
        }
        assert!(!is_vital("notes.txt") && !is_vital("disk.img") && !is_vital("elf"));
    }
}
