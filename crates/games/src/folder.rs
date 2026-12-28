//! The entries of a folder as they are on a FAT card.

use crate::name::Name;

pub(crate) const ENTRY: usize = 32;
/// Of the letters of a long name in one entry.
const LETTERS: usize = 13;
/// Entries of the longest name.
const PARTS: usize = 20;

const HIDDEN: u8 = 0x02;
const SYSTEM: u8 = 0x04;
const LABEL: u8 = 0x08;
const FOLDER: u8 = 0x10;
const LONG: u8 = 0x0F;

pub(crate) struct Entry {
    pub name: Name,
    pub folder: bool,
    pub cluster: u32,
    pub size: u32,
}

/// A long name comes in parts before its file, the last part first.
pub(crate) struct Long {
    letters: [u16; LETTERS * PARTS],
    /// The part that has to come next; 0: all are there, if `parts` isn't 0.
    next: u8,
    parts: u8,
    sum: u8,
}

impl Long {
    pub const fn new() -> Self {
        Self { letters: [0; LETTERS * PARTS], next: 0, parts: 0, sum: 0 }
    }

    pub fn clear(&mut self) {
        (self.next, self.parts) = (0, 0);
    }

    fn part(&mut self, entry: &[u8; ENTRY]) {
        let number = entry[0] & 0x1F;
        if entry[0] & 0x40 != 0 && (1..=PARTS as u8).contains(&number) {
            (self.next, self.parts, self.sum) = (number, number, entry[13]);
        }
        if number == 0 || number != self.next || entry[13] != self.sum {
            return self.clear();
        }
        self.next -= 1;
        let places = (1..11).step_by(2).chain((14..26).step_by(2)).chain((28..32).step_by(2));
        for (letter, i) in self.letters[self.next as usize * LETTERS..].iter_mut().zip(places) {
            *letter = u16::from_le_bytes([entry[i], entry[i + 1]]);
        }
    }

    /// The name, if it belongs to the file with this short one.
    fn name(&self, short: &[u8]) -> Option<Name> {
        let sum = short.iter().fold(0u8, |sum, b| sum.rotate_right(1).wrapping_add(*b));
        if self.parts == 0 || self.next != 0 || sum != self.sum {
            return None;
        }
        let letters = &self.letters[..self.parts as usize * LETTERS];
        let end = letters.iter().position(|&l| l == 0).unwrap_or(letters.len());
        Some(Name::from_chars(char::decode_utf16(letters[..end].iter().copied()).map(|c| c.unwrap_or('\u{FFFD}'))))
    }

    /// Takes the next entry of the folder. `None`: nothing to show, `Err`: the folder's end.
    pub fn entry(&mut self, entry: &[u8; ENTRY], fat32: bool) -> Result<Option<Entry>, ()> {
        let kind = entry[11];
        if entry[0] == 0 {
            return Err(());
        }
        if entry[0] == 0xE5 {
            self.clear();
            return Ok(None);
        }
        if kind & 0x3F == LONG {
            self.part(entry);
            return Ok(None);
        }
        let name = self.name(&entry[..11]).unwrap_or_else(|| short_name(entry));
        self.clear();
        // Names with a dot first are "." and "..", and what a Mac leaves next to every file.
        if kind & (HIDDEN | SYSTEM | LABEL) != 0 || entry[0] == b'.' || name.bytes().first() == Some(&b'.') {
            return Ok(None);
        }
        Ok(Some(Entry { name, folder: kind & FOLDER != 0, cluster: cluster(entry, fat32), size: u32::from_le_bytes([entry[28], entry[29], entry[30], entry[31]]) }))
    }
}

pub(crate) fn cluster(entry: &[u8; ENTRY], fat32: bool) -> u32 {
    let high = if fat32 { u16::from_le_bytes([entry[20], entry[21]]) } else { 0 };
    (high as u32) << 16 | u16::from_le_bytes([entry[26], entry[27]]) as u32
}

pub(crate) fn is_folder(entry: &[u8; ENTRY]) -> bool {
    entry[11] & FOLDER != 0
}

/// Two bits say that name or extension is in small letters, which saves a long name.
fn short_name(entry: &[u8; ENTRY]) -> Name {
    let part = |from: usize, to: usize, small: u8| {
        let text = &entry[from..to];
        let len = text.iter().rposition(|&b| b != b' ').map_or(0, |i| i + 1);
        text[..len].iter().map(move |&b| {
            // Whatever the letters above ASCII are depends on the computer that wrote them.
            let c = if b.is_ascii() { b as char } else { '\u{FFFD}' };
            if entry[12] & small != 0 { c.to_ascii_lowercase() } else { c }
        })
    };
    let dot = (entry[8] != b' ').then_some('.');
    Name::from_chars(part(0, 8, 0x08).chain(dot).chain(part(8, 11, 0x10)))
}
