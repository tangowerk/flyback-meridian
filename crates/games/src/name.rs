//! What is made of a file's name: letters the font has, a title, and which disk of a game it is.

/// Of a long name on a FAT card.
const LONGEST: usize = 255;
/// Of a file's number, `disk * SIDES + side`.
const SIDES: u16 = 32;

/// A name in ASCII.
#[derive(Clone, Copy)]
pub struct Name {
    bytes: [u8; LONGEST],
    len: usize,
}

impl Name {
    pub const EMPTY: Self = Self { bytes: [0; LONGEST], len: 0 };

    pub fn new(name: &str) -> Self {
        Self::from_chars(name.chars())
    }

    pub(crate) fn from_chars(chars: impl Iterator<Item = char>) -> Self {
        let mut name = Self::EMPTY;
        chars.for_each(|c| name.push(c));
        name
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.bytes()).unwrap_or("")
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    fn put(&mut self, byte: u8) {
        if let Some(place) = self.bytes.get_mut(self.len) {
            *place = byte;
            self.len += 1;
        }
    }

    /// What isn't in ASCII is written in it as well as possible; `?` for one or more letters nobody could read then.
    fn push(&mut self, c: char) {
        let text = match c {
            ' '..='~' => return self.put(c as u8),
            // A Mac writes the dots of an umlaut as a letter of their own.
            '\u{308}' if matches!(self.bytes().last(), Some(b'a' | b'o' | b'u' | b'A' | b'O' | b'U')) => "e",
            '\u{300}'..='\u{36F}' | '\u{200B}'..='\u{200F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' => "",
            'Ä' | 'Æ' => "Ae",
            'Ö' | 'Œ' => "Oe",
            'Ü' => "Ue",
            'ä' | 'æ' => "ae",
            'ö' | 'œ' => "oe",
            'ü' => "ue",
            'ß' => "ss",
            'À'..='Å' | 'Ā' | 'Ă' | 'Ą' => "A",
            'à'..='å' | 'ā' | 'ă' | 'ą' | 'ª' => "a",
            'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => "C",
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
            'Ð' | 'Ď' | 'Đ' => "D",
            'ð' | 'ď' | 'đ' => "d",
            'È'..='Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => "E",
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => "G",
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
            'Ì'..='Ï' | 'Ī' | 'Į' | 'İ' => "I",
            'ì'..='ï' | 'ī' | 'į' | 'ı' => "i",
            'Ĺ' | 'Ļ' | 'Ľ' | 'Ł' => "L",
            'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
            'Ñ' | 'Ń' | 'Ņ' | 'Ň' => "N",
            'ñ' | 'ń' | 'ņ' | 'ň' => "n",
            'Ò'..='Õ' | 'Ø' | 'Ō' | 'Ő' => "O",
            'ò'..='õ' | 'ø' | 'ō' | 'ő' | 'º' => "o",
            'Ŕ' | 'Ř' => "R",
            'ŕ' | 'ř' => "r",
            'Ś' | 'Ŝ' | 'Ş' | 'Š' | 'Ș' => "S",
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
            'Ţ' | 'Ť' | 'Ț' => "T",
            'ţ' | 'ť' | 'ț' => "t",
            'Ù'..='Û' | 'Ū' | 'Ů' | 'Ű' | 'Ų' => "U",
            'ù'..='û' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
            'Ý' | 'Ÿ' => "Y",
            'ý' | 'ÿ' => "y",
            'Ź' | 'Ż' | 'Ž' => "Z",
            'ź' | 'ż' | 'ž' => "z",
            'Þ' => "Th",
            'þ' => "th",
            '‘' | '’' | '´' | '′' => "'",
            '“' | '”' | '„' | '″' => "\"",
            '‐'..='―' | '−' => "-",
            '…' => "...",
            '×' => "x",
            '²' => "2",
            '³' => "3",
            '\u{A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{3000}' => " ",
            // The full width letters of Japanese keyboards
            '！'..='～' => return self.put((c as u32 - '！' as u32) as u8 + b'!'),
            _ if self.bytes().last() == Some(&b'?') => "",
            _ => "?",
        };
        text.bytes().for_each(|b| self.put(b));
    }

    /// The part before the last dot, and that behind it.
    pub(crate) fn split(&self) -> (&[u8], &[u8]) {
        match self.bytes().iter().rposition(|&b| b == b'.') {
            Some(dot @ 1..) => (&self.bytes()[..dot], &self.bytes()[dot + 1..]),
            _ => (self.bytes(), &[]),
        }
    }

    /// Adds text with underscores as spaces, and never two spaces in a row or one at the start.
    fn add_words(&mut self, text: &[u8]) {
        for &b in text {
            let b = if b == b'_' { b' ' } else { b };
            if b != b' ' || !matches!(self.bytes().last(), None | Some(b' ')) {
                self.put(b);
            }
        }
    }

    fn trim(&mut self) {
        while matches!(self.bytes().last(), Some(b' ' | b'-' | b',' | b'.')) {
            self.len -= 1;
        }
    }
}

/// A readable title of a file's name without its extension. With `disks` a mark like "(Disk 1 of 2)" or "_s1" is taken
/// out and gives the number, by which the disks of a game are in order; 0: no mark. The title is empty if the mark was all.
pub(crate) fn title(stem: &[u8], disks: bool) -> (Name, u16) {
    let mut all = Name::EMPTY;
    all.add_words(stem);
    if let Some((from, to, number)) = disks.then(|| find_mark(all.bytes())).flatten() {
        let mut title = Name::EMPTY;
        title.add_words(&all.bytes()[..from]);
        title.trim();
        if to < all.len && title.len > 0 {
            title.put(b' ');
        }
        title.add_words(&all.bytes()[to..]);
        title.trim();
        return (title, number);
    }
    // Not the dots at the end: they belong to names like "To be continued...".
    while all.bytes().last() == Some(&b' ') {
        all.len -= 1;
    }
    (all, 0)
}

/// Where a mark is, and its number.
fn find_mark(text: &[u8]) -> Option<(usize, usize, u16)> {
    for (from, close) in text.iter().enumerate().filter_map(|(i, b)| Some((i, match b { b'(' => b')', b'[' => b']', _ => return None }))) {
        if let Some(len) = text[from..].iter().position(|&b| b == close)
            && let Some(number) = mark(&text[from + 1..from + len])
        {
            return Some((from, from + len + 1, number));
        }
    }
    // Without brackets only at the end, as a word of its own.
    let starts = (0..text.len()).filter(|&i| i == 0 || matches!(text[i - 1], b' ' | b'-' | b'.'));
    starts.filter(|&i| text[i].is_ascii_alphabetic()).find_map(|i| Some((i, text.len(), mark(&text[i..])?)))
}

/// Reads "disk 1 of 2", "side b", "disk 2 side a", "d1", "s2" or "1 of 2", if that is all there is.
fn mark(mut text: &[u8]) -> Option<u16> {
    let (mut disk, mut side) = (0, 0);
    while !text.is_empty() {
        let word = text.iter().position(|b| !b.is_ascii_alphabetic()).unwrap_or(text.len());
        let is = |text: &[u8], names: &[&str]| names.iter().find(|n| text.len() >= n.len() && text[..n.len()].eq_ignore_ascii_case(n.as_bytes())).map(|n| n.len());
        let long = is(text, &["disk", "disc", "side"]).filter(|&n| word == n || word == n + 1);
        let short = is(text, &["d", "s"]).filter(|&n| word == n && text.get(1).is_some_and(u8::is_ascii_digit));
        let named = long.or(short);
        let is_side = named.is_some() && text[0].eq_ignore_ascii_case(&b's');
        text = skip_spaces(&text[named.unwrap_or(0)..]);
        let (value, rest) = value(text, named.is_some())?;
        text = rest;
        // "Disk 1a"
        if !is_side && let [letter @ (b'a'..=b'h' | b'A'..=b'H'), rest @ ..] = text && !rest.first().is_some_and(u8::is_ascii_alphanumeric) {
            (side, text) = (letter.to_ascii_lowercase() as u16 - b'a' as u16 + 1, rest);
        }
        let after = skip_spaces(text);
        let count = match after {
            [b'/', rest @ ..] => Some(rest),
            _ => is(after, &["of"]).map(|n| skip_spaces(&after[n..])),
        };
        match count {
            Some(count) => text = value_of_count(count)?,
            None if named.is_none() => return None,
            None => {}
        }
        *(if is_side { &mut side } else { &mut disk }) = value;
        while let [b' ' | b'-' | b',', rest @ ..] = text {
            text = rest;
        }
    }
    (disk + side > 0).then_some(disk * SIDES + side)
}

fn value_of_count(text: &[u8]) -> Option<&[u8]> {
    value(text, true).map(|(_, rest)| rest)
}

fn skip_spaces(text: &[u8]) -> &[u8] {
    &text[text.iter().position(|&b| b != b' ').unwrap_or(text.len())..]
}

/// A number up to 31, or a letter that counts, and what comes after it.
fn value(text: &[u8], letters: bool) -> Option<(u16, &[u8])> {
    let digits = text.iter().take_while(|b| b.is_ascii_digit()).count();
    match (digits, text) {
        (1..=2, _) => Some((text[..digits].iter().fold(0, |n, d| n * 10 + (d - b'0') as u16), &text[digits..])).filter(|(n, _)| (1..SIDES).contains(n)),
        (0, [letter @ (b'a'..=b'h' | b'A'..=b'H'), rest @ ..]) if letters && !rest.first().is_some_and(u8::is_ascii_alphanumeric) => {
            Some((letter.to_ascii_lowercase() as u16 - b'a' as u16 + 1, rest))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{string::{String, ToString}, vec::Vec};

    fn of(name: &str) -> (String, u16) {
        let name = Name::new(name);
        let (title, number) = title(name.split().0, true);
        (title.as_str().to_string(), number)
    }

    #[test]
    fn letters_the_font_does_not_have() {
        for (name, want) in [
            ("Müde Bären.d64", "Muede Baeren.d64"), ("Mu\u{308}de.prg", "Muede.prg"), ("Café e\u{301}té", "Cafe ete"), ("Łódź – Größe", "Lodz - Groesse"),
            ("日本語 1", "? 1"), ("🎮Fun🎮", "?Fun?"), ("It’s “it”…", "It's \"it\"..."), ("ＡＢ１", "AB1"), ("a\tb\u{7f}", "a?b?"),
        ] {
            assert_eq!(Name::new(name).as_str(), want);
        }
        assert_eq!(Name::new(&"ß".repeat(300)).as_str().len(), LONGEST);
    }

    #[test]
    fn disks_are_known_by_their_marks() {
        let side = |disk: u16, side: u16| disk * SIDES + side;
        for (name, title, number) in [
            ("Blue_Rock.d64", "Blue Rock", 0), ("  Blue   Rock .d64", "Blue Rock", 0), ("Blue Rock (Disk 1 of 2).d64", "Blue Rock", side(1, 0)),
            ("Blue Rock (Disk 2 of 2)(Demo)[a].d64", "Blue Rock (Demo)[a]", side(2, 0)), ("Blue_Rock_s1.d64", "Blue Rock", 1), ("Blue Rock_D2.d64", "Blue Rock", side(2, 0)),
            ("Blue Rock (1999)(Disk 1 Side B).d64", "Blue Rock (1999)", side(1, 2)), ("Blue Rock [Side A].d64", "Blue Rock", 1), ("Blue Rock - Disk 1.d64", "Blue Rock", side(1, 0)),
            ("blue-rock-side2.d64", "blue-rock", 2), ("Blue Rock disk1 sideb.d64", "Blue Rock", side(1, 2)), ("Blue Rock (Disk 1a).d64", "Blue Rock", side(1, 1)),
            ("Blue Rock (1 of 3).d64", "Blue Rock", side(1, 0)), ("Blue Rock (Disc 1-2).d64", "Blue Rock (Disc 1-2)", 0), ("Blue Rock (Disk 1/2).d64", "Blue Rock", side(1, 0)),
            ("Disk 1.d64", "", side(1, 0)), ("s2.d64", "", 2), ("Side B.d64", "", 2),
            // Not disks of anything
            ("Blue Rock 2.d64", "Blue Rock 2", 0), ("The B Side.d64", "The B Side", 0), ("Disk Mag 12.d64", "Disk Mag 12", 0), ("Seaside.d64", "Seaside", 0),
            ("Class 3D.d64", "Class 3D", 0), ("Side by Side.d64", "Side by Side", 0), ("Discover 1.d64", "Discover 1", 0), ("Wait....d64", "Wait...", 0),
            ("(1 2).d64", "(1 2)", 0), ("(Disk.d64", "(Disk", 0), ("Rock (Disk 0).d64", "Rock (Disk 0)", 0), (".d64", ".d64", 0), ("()[].d64", "()[]", 0),
        ] {
            assert_eq!(of(name), (title.to_string(), number), "{name}");
        }
    }

    #[test]
    fn any_bytes_are_a_name() {
        let parts = ["disk", "side", "d", "s", " ", "_", "(", ")", "[", "]", "1", "99", "of", "/", "a", "-", ".", "ä", "x", "0"];
        let mut seed = 7u32;
        for _ in 0..200_000 {
            let text: String = (0..seed % 9).map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                parts[(seed >> 9) as usize % parts.len()]
            }).collect::<Vec<_>>().concat();
            seed = seed.wrapping_add(0x9E37_79B9);
            let (title, _) = of(&text);
            assert!(!title.starts_with(' ') && !title.ends_with(' ') && !title.contains("  "), "{text:?}: {title:?}");
        }
    }
}
