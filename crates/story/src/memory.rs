//! What is in a story file: bytes and words, texts, the dictionary, objects and their properties.

use crate::Fault;
use alloc::{string::String, vec::Vec};
use core::{cell::Cell, cmp::Ordering};

/// No story is larger: version 8 can't reach more.
pub const LARGEST: usize = 512 << 10;
/// Words of one text with its abbreviations, and the letters they become: longer ones are cut off.
const LONGEST: usize = 8 << 10;
const MOST_LETTERS: usize = LONGEST * 3;
/// Entries of a dictionary without an order, which has to be looked through.
const MOST_ENTRIES: usize = 1024;
/// So many properties has no object.
const MOST_PROPERTIES: usize = 256;
/// More objects than this don't fit in front of the part that nobody can change.
const MOST_OBJECTS: u16 = 5000;

pub const FLAGS1: u32 = 0x01;
const START: u32 = 0x06;
const DICTIONARY: u32 = 0x08;
const OBJECTS: u32 = 0x0A;
const GLOBALS: u32 = 0x0C;
const STATIC: u32 = 0x0E;
pub const FLAGS2: u32 = 0x10;
const ABBREVIATIONS: u32 = 0x18;
const LENGTH: u32 = 0x1A;
const CHECKSUM: u32 = 0x1C;
const ROUTINES: u32 = 0x28;
const STRINGS: u32 = 0x2A;
pub const TERMINATORS: u32 = 0x2E;
const ALPHABET: u32 = 0x34;
const EXTENSION: u32 = 0x36;

/// The letters 155 to 223, unless a story brings its own.
const LETTERS: &str = "äöüÄÖÜß»«ëïÿËÏáéíóúýÁÉÍÓÚÝàèìòùÀÈÌÒÙâêîôûÂÊÎÔÛåÅøØãñõÃÑÕæÆçÇþðÞÐ£œŒ¡¿";
const FIRST_LETTER: u16 = 155;
const LAST_LETTER: u16 = 251;
const ALPHABETS: &[u8; 78] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ \n0123456789.,!?_#'\"/\\-:()";
/// Of version 1, which has the end of a line elsewhere.
const FIRST_ALPHABET: &[u8; 26] = b" 0123456789.,!?_#'\"/\\<-:()";

/// Whether the beginning of a file looks like a story, whatever its name: its version. For files that are only called `.dat`.
pub fn story_of(head: &[u8]) -> Option<u8> {
    let word = |at: u32| u16::from_be_bytes([head[at as usize], head[at as usize + 1]]) as usize;
    let version = *head.first().filter(|_| head.len() >= 64)?;
    let places = [DICTIONARY, OBJECTS, GLOBALS, STATIC].iter().all(|&at| word(at) >= 64);
    // What can be changed comes first, then the dictionary, then what is run. A date has nothing but digits, or what stands for "none".
    let serial = head[0x12..0x18].iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, 0 | b'-'));
    ((1..=8).contains(&version) && places && word(GLOBALS) < word(STATIC) && serial).then_some(version)
}

/// Bytes at addresses that a story may have made up.
#[derive(Clone)]
pub struct Memory {
    /// The file as it was.
    file: Vec<u8>,
    /// The part that can be changed.
    changed: Vec<u8>,
    pub version: u8,
    globals: u32,
    objects: u32,
    abbreviations: u32,
    routines: u32,
    strings: u32,
    /// 0: the usual one.
    alphabet: u32,
    /// The table of the letters from 155 on, 0: the usual one.
    letters: u32,
    /// Steps of whatever goes through something: `effort`.
    steps: Cell<u32>,
}

impl Memory {
    pub fn new(file: Vec<u8>) -> Result<Self, Fault> {
        if file.len() > LARGEST {
            return Err(Fault::TooLarge);
        }
        let version = *file.first().filter(|_| file.len() >= 64).ok_or(Fault::NoStory)?;
        match version {
            1..=5 | 7 | 8 => (),
            6 => return Err(Fault::Version6),
            _ => return Err(Fault::NoStory),
        }
        let word = |at: u32| u16::from_be_bytes([file[at as usize], file[at as usize + 1]]) as u32;
        let end = word(STATIC) as usize;
        if !(64..=file.len()).contains(&end) || word(GLOBALS) as usize + 2 > end {
            return Err(Fault::NoStory);
        }
        let later = |at| if version >= 5 { word(at) } else { 0 };
        let mut memory = Self {
            changed: file[..end].to_vec(),
            version,
            globals: word(GLOBALS),
            objects: word(OBJECTS),
            abbreviations: word(ABBREVIATIONS),
            routines: if version == 7 { word(ROUTINES) * 8 } else { 0 },
            strings: if version == 7 { word(STRINGS) * 8 } else { 0 },
            alphabet: later(ALPHABET),
            letters: 0,
            steps: Cell::new(0),
            file,
        };
        memory.letters = memory.extension(3) as u32;
        Ok(memory)
    }

    /// A word of the table that newer stories have behind the header, 0 if there is none.
    fn extension(&self, n: u32) -> u16 {
        let table = if self.version >= 5 { self.word(EXTENSION).unwrap_or(0) as u32 } else { 0 };
        if table == 0 || self.word(table).unwrap_or(0) < n as u16 { 0 } else { self.word(table + n * 2).unwrap_or(0) }
    }

    /// Writes a word there, if the story has it.
    pub fn set_extension(&mut self, n: u32, value: u16) {
        let table = if self.version >= 5 { self.word(EXTENSION).unwrap_or(0) as u32 } else { 0 };
        if table != 0 && self.word(table).unwrap_or(0) >= n as u16 {
            let _ = self.set_word(table + n * 2, value);
        }
    }

    /// How long it took since the last call, about: a story pays for it like for instructions.
    pub fn effort(&self) -> u32 {
        self.steps.take() / 4
    }

    fn spend(&self, steps: usize) {
        self.steps.set(self.steps.get().saturating_add(steps as u32));
    }

    pub fn size(&self) -> usize {
        self.file.len()
    }

    /// The part that can be changed, as it is now and as it was.
    pub fn changed(&self) -> (&[u8], &[u8]) {
        (&self.changed, &self.file[..self.changed.len()])
    }

    /// Takes a part that was changed in a state. `false`: it isn't of this story.
    pub fn set_changed(&mut self, new: &[u8]) -> bool {
        let fits = new.len() == self.changed.len();
        if fits {
            self.changed.copy_from_slice(new);
        }
        fits
    }

    pub fn begin_anew(&mut self) {
        let end = self.changed.len();
        self.changed.copy_from_slice(&self.file[..end]);
    }

    #[inline]
    pub fn byte(&self, at: u32) -> Result<u8, Fault> {
        let place = at as usize;
        self.changed.get(place).or_else(|| self.file.get(place)).copied().ok_or(Fault::Address(at))
    }

    #[inline]
    pub fn word(&self, at: u32) -> Result<u16, Fault> {
        Ok(u16::from_be_bytes([self.byte(at)?, self.byte(at + 1)?]))
    }

    pub fn set_byte(&mut self, at: u32, value: u8) -> Result<(), Fault> {
        *self.changed.get_mut(at as usize).ok_or(Fault::ReadOnly(at))? = value;
        Ok(())
    }

    pub fn set_word(&mut self, at: u32, value: u16) -> Result<(), Fault> {
        let [high, low] = value.to_be_bytes();
        self.set_byte(at, high)?;
        self.set_byte(at + 1, low)
    }

    pub fn global(&self, n: u8) -> Result<u16, Fault> {
        self.word(self.globals + n as u32 * 2)
    }

    pub fn set_global(&mut self, n: u8, value: u16) -> Result<(), Fault> {
        self.set_word(self.globals + n as u32 * 2, value)
    }

    /// Where the story begins.
    pub fn start(&self) -> u32 {
        self.word(START).unwrap_or(0).into()
    }

    fn unpacked(&self, packed: u16, offset: u32) -> u32 {
        let packed = packed as u32;
        match self.version {
            1..=3 => packed * 2,
            8 => packed * 8,
            _ => packed * 4 + offset,
        }
    }

    pub fn routine(&self, packed: u16) -> u32 {
        self.unpacked(packed, self.routines)
    }

    pub fn string(&self, packed: u16) -> u32 {
        self.unpacked(packed, self.strings)
    }

    /// Release, date and sum: they tell one story from another.
    pub fn identity(&self) -> [u8; 10] {
        core::array::from_fn(|i| self.file[match i {
            0 | 1 => i + 2,
            2..=7 => i + 0x10,
            _ => i + CHECKSUM as usize - 8,
        }])
    }

    /// Whether the file is as it was made.
    pub fn is_whole(&self) -> bool {
        let word = |at: u32| u16::from_be_bytes([self.file[at as usize], self.file[at as usize + 1]]);
        let length = word(LENGTH) as usize * match self.version { 1..=3 => 2, 4 | 5 => 4, _ => 8 };
        let sum = |all: &[u8]| all.iter().fold(0u16, |sum, b| sum.wrapping_add(*b as u16));
        self.file.get(64..length).is_some_and(|all| sum(all) == word(CHECKSUM))
    }

    // Texts.

    /// The letters of the text at `at`, as the story's own codes, and where it ends.
    pub fn text(&self, at: u32, out: &mut Vec<u16>) -> Result<u32, Fault> {
        Decoder { memory: self, lock: 0, shift: None, wide: None, short: None, inside: false, left: LONGEST }.words(at, out)
    }

    fn letter(&self, alphabet: u8, z: u8) -> Result<u8, Fault> {
        let place = alphabet as u32 * 26 + z as u32 - 6;
        if alphabet == 2 && z == 7 && self.version >= 2 {
            return Ok(b'\r');
        }
        if self.version == 1 && alphabet == 2 {
            return Ok(FIRST_ALPHABET[z as usize - 6]);
        }
        if self.alphabet != 0 { self.byte(self.alphabet + place) } else { Ok(ALPHABETS[place as usize]) }
    }

    /// The letter with this code. `None`: it has none.
    pub fn unicode(&self, code: u16) -> Option<char> {
        match code {
            13 => Some('\n'),
            32..=126 => Some(code as u8 as char),
            FIRST_LETTER..=LAST_LETTER => {
                let n = (code - FIRST_LETTER) as u32;
                if self.letters == 0 {
                    return LETTERS.chars().nth(n as usize);
                }
                let count = self.byte(self.letters).unwrap_or(0) as u32;
                (n < count).then(|| self.word(self.letters + 1 + n * 2).ok()).flatten().and_then(|c| char::from_u32(c.into())).filter(|c| !c.is_control())
            }
            _ => None,
        }
    }

    /// The code of a letter that somebody typed.
    pub fn code(&self, letter: char) -> Option<u16> {
        match letter {
            '\n' => Some(13),
            ' '..='~' => Some(letter as u16),
            _ => {
                self.spend(2000);
                (FIRST_LETTER..=LAST_LETTER).find(|c| self.unicode(*c) == Some(letter))
            }
        }
    }

    /// A letter as small as the dictionary has it.
    pub fn small(&self, code: u8) -> u8 {
        match code {
            b'A'..=b'Z' => code + 32,
            0..=154 => code,
            _ => self.unicode(code.into()).and_then(|c| c.to_lowercase().next()).and_then(|c| self.code(c)).map_or(code, |c| c as u8),
        }
    }

    /// A word as the dictionary has it: 4 bytes of it up to version 3, then 6.
    pub fn encoded(&self, word: &[u8]) -> Result<[u8; 6], Fault> {
        let most = if self.version <= 3 { 6 } else { 9 };
        self.spend(200);
        let mut codes = [5u8; 9];
        let mut n = 0;
        let mut add = |z: u8| {
            if n < most {
                codes[n] = z;
            }
            n += 1;
        };
        for &c in word.iter().take(most) {
            let mut found = None;
            for alphabet in 0..3 {
                // The first of the last one says that a code follows.
                for z in if alphabet == 2 { 7 } else { 6 }..32 {
                    if found.is_none() && self.letter(alphabet, z)? == c {
                        found = Some((alphabet, z));
                    }
                }
            }
            if c == b' ' {
                add(0);
                continue;
            }
            let shift = |alphabet: u8| if self.version <= 2 { alphabet + 1 } else { alphabet + 3 };
            match found {
                Some((0, z)) => add(z),
                Some((alphabet, z)) => [shift(alphabet), z].into_iter().for_each(&mut add),
                None => [shift(2), 6, c >> 5, c & 0x1F].into_iter().for_each(&mut add),
            }
        }
        let mut out = [0; 6];
        for i in 0..most / 3 {
            let three = &codes[i * 3..i * 3 + 3];
            let end = if i == most / 3 - 1 { 0x8000 } else { 0 };
            let word = end | (three[0] as u16) << 10 | (three[1] as u16) << 5 | three[2] as u16;
            out[i * 2..i * 2 + 2].copy_from_slice(&word.to_be_bytes());
        }
        Ok(out)
    }

    /// Where the dictionary has this word, 0: nowhere.
    pub fn find(&self, dictionary: u32, word: &[u8]) -> Result<u16, Fault> {
        let first = dictionary + 1 + self.byte(dictionary)? as u32;
        let length = self.byte(first)? as u32;
        let count = self.word(first + 1)? as i16;
        let (first, encoded) = (first + 3, self.encoded(word)?);
        let bytes = if self.version <= 3 { 4 } else { 6 };
        let compare = |n: u32| -> Result<Ordering, Fault> {
            for (i, b) in encoded[..bytes].iter().enumerate() {
                match self.byte(first + n * length + i as u32)?.cmp(b) {
                    Ordering::Equal => (),
                    other => return Ok(other),
                }
            }
            Ok(Ordering::Equal)
        };
        if count < 0 {
            for n in 0..(count.unsigned_abs() as usize).min(MOST_ENTRIES) as u32 {
                self.spend(1);
                if compare(n)?.is_eq() {
                    return Ok((first + n * length) as u16);
                }
            }
            return Ok(0);
        }
        let (mut low, mut high) = (0, count as u32);
        while low < high {
            let middle = (low + high) / 2;
            match compare(middle)? {
                Ordering::Equal => return Ok((first + middle * length) as u16),
                Ordering::Less => low = middle + 1,
                Ordering::Greater => high = middle,
            }
        }
        Ok(0)
    }

    pub fn dictionary(&self) -> u32 {
        self.word(DICTIONARY).unwrap_or(0).into()
    }

    /// Takes a line apart into words for the table at `parsed`. `keeps`: words that aren't known leave what is there.
    pub fn tokenise(&mut self, text: &[u8], first: u32, parsed: u32, dictionary: u32, keeps: bool) -> Result<(), Fault> {
        let most = self.byte(parsed)? as usize;
        let separators = self.byte(dictionary)? as u32;
        self.spend(text.len() * separators as usize);
        let mut words: Vec<(usize, usize)> = Vec::new();
        let mut begun = None;
        for (i, &c) in text.iter().chain(b" ").enumerate() {
            let mut separates = false;
            for n in 0..separators {
                separates |= self.byte(dictionary + 1 + n)? == c;
            }
            if separates || c == b' ' {
                words.extend(begun.take().map(|b| (b, i)));
                if separates && i < text.len() {
                    words.push((i, i + 1));
                }
            } else if begun.is_none() {
                begun = Some(i);
            }
        }
        words.truncate(most);
        self.set_byte(parsed + 1, words.len() as u8)?;
        for (n, (from, to)) in words.into_iter().enumerate() {
            let entry = self.find(dictionary, &text[from..to])?;
            let at = parsed + 2 + n as u32 * 4;
            if entry != 0 || !keeps {
                self.set_word(at, entry)?;
                self.set_byte(at + 2, (to - from) as u8)?;
                self.set_byte(at + 3, (first as usize + from) as u8)?;
            }
        }
        Ok(())
    }

    // Objects.

    fn object(&self, n: u16) -> u32 {
        let n = n as u32;
        if self.version <= 3 { self.objects + 31 * 2 + (n - 1) * 9 } else { self.objects + 63 * 2 + (n - 1) * 14 }
    }

    /// Parent, sibling or child: 0 to 2. The object 0 has none: many stories ask.
    pub fn relative(&self, object: u16, which: u32) -> Result<u16, Fault> {
        match object {
            0 => Ok(0),
            _ if self.version <= 3 => self.byte(self.object(object) + 4 + which).map(u16::from),
            _ => self.word(self.object(object) + 6 + which * 2),
        }
    }

    fn set_relative(&mut self, object: u16, which: u32, value: u16) -> Result<(), Fault> {
        match object {
            0 => Ok(()),
            _ if self.version <= 3 => self.set_byte(self.object(object) + 4 + which, value as u8),
            _ => self.set_word(self.object(object) + 6 + which * 2, value),
        }
    }

    /// Out of whatever it is in, with all that is in it.
    pub fn remove(&mut self, object: u16) -> Result<(), Fault> {
        let parent = self.relative(object, PARENT)?;
        if parent == 0 {
            return Ok(());
        }
        let next = self.relative(object, SIBLING)?;
        let mut before = self.relative(parent, CHILD)?;
        if before == object {
            self.set_relative(parent, CHILD, next)?;
        } else {
            let mut left = MOST_OBJECTS;
            loop {
                let after = self.relative(before, SIBLING)?;
                if after == object {
                    self.set_relative(before, SIBLING, next)?;
                    break;
                }
                // It isn't where it says: nothing to be taken out.
                if after == 0 {
                    break;
                }
                left = left.checked_sub(1).ok_or(Fault::Circle(self.object(object)))?;
                before = after;
                self.spend(1);
            }
        }
        self.set_relative(object, PARENT, 0)?;
        self.set_relative(object, SIBLING, 0)
    }

    pub fn insert(&mut self, object: u16, into: u16) -> Result<(), Fault> {
        if object == 0 || into == 0 {
            return Ok(());
        }
        self.remove(object)?;
        let child = self.relative(into, CHILD)?;
        self.set_relative(object, SIBLING, child)?;
        self.set_relative(object, PARENT, into)?;
        self.set_relative(into, CHILD, object)
    }

    fn attribute(&self, object: u16, n: u16) -> Option<(u32, u8)> {
        let most = if self.version <= 3 { 32 } else { 48 };
        (object != 0 && n < most).then(|| (self.object(object) + n as u32 / 8, 0x80 >> (n % 8)))
    }

    pub fn has(&self, object: u16, attribute: u16) -> Result<bool, Fault> {
        self.attribute(object, attribute).map_or(Ok(false), |(at, bit)| Ok(self.byte(at)? & bit != 0))
    }

    pub fn set_attribute(&mut self, object: u16, attribute: u16, on: bool) -> Result<(), Fault> {
        let Some((at, bit)) = self.attribute(object, attribute) else { return Ok(()) };
        let now = self.byte(at)?;
        self.set_byte(at, if on { now | bit } else { now & !bit })
    }

    fn properties(&self, object: u16) -> Result<u32, Fault> {
        self.word(self.object(object) + if self.version <= 3 { 7 } else { 12 }).map(u32::from)
    }

    /// The short name of an object.
    pub fn name(&self, object: u16, out: &mut Vec<u16>) -> Result<(), Fault> {
        if object != 0 {
            let at = self.properties(object)?;
            if self.byte(at)? > 0 {
                self.text(at + 1, out)?;
            }
        }
        Ok(())
    }

    /// Number, place and length of the property whose first byte is here. Number 0: the end.
    fn property_at(&self, at: u32) -> Result<(u16, u32, u16), Fault> {
        let size = self.byte(at)?;
        if self.version <= 3 {
            return Ok(((size & 0x1F).into(), at + 1, (size >> 5) as u16 + 1));
        }
        let number = (size & 0x3F).into();
        if size & 0x80 == 0 {
            return Ok((number, at + 1, (size >> 6) as u16 + 1));
        }
        let length = (self.byte(at + 1)? & 0x3F) as u16;
        Ok((number, at + 2, if length == 0 { 64 } else { length }))
    }

    fn first_property(&self, object: u16) -> Result<u32, Fault> {
        let at = self.properties(object)?;
        Ok(at + 1 + self.byte(at)? as u32 * 2)
    }

    /// Place and length.
    pub fn property(&self, object: u16, number: u16) -> Result<Option<(u32, u16)>, Fault> {
        if object == 0 {
            return Ok(None);
        }
        let mut at = self.first_property(object)?;
        for _ in 0..MOST_PROPERTIES {
            let (n, data, length) = self.property_at(at)?;
            if n == number && n != 0 {
                return Ok(Some((data, length)));
            }
            // They are in order, the largest first.
            if n < number || n == 0 {
                return Ok(None);
            }
            at = data + length as u32;
            self.spend(1);
        }
        Err(Fault::Circle(at))
    }

    /// The property behind this one, or the first one for 0.
    pub fn next_property(&self, object: u16, number: u16) -> Result<u16, Fault> {
        if object == 0 {
            return Ok(0);
        }
        let at = match number {
            0 => self.first_property(object)?,
            _ => match self.property(object, number)? {
                Some((data, length)) => data + length as u32,
                None => return Ok(0),
            },
        };
        self.property_at(at).map(|p| p.0)
    }

    /// The length of the property whose data is at `data`: it stands in front of it.
    pub fn length_of(&self, data: u16) -> Result<u16, Fault> {
        if data == 0 {
            return Ok(0);
        }
        let size = self.byte(data as u32 - 1)?;
        Ok(match self.version {
            1..=3 => (size >> 5) as u16 + 1,
            _ if size & 0x80 == 0 => (size >> 6) as u16 + 1,
            _ if size & 0x3F == 0 => 64,
            _ => (size & 0x3F).into(),
        })
    }

    pub fn value(&self, object: u16, number: u16) -> Result<u16, Fault> {
        match self.property(object, number)? {
            Some((data, 1)) => self.byte(data).map(u16::from),
            Some((data, _)) => self.word(data),
            None if number == 0 => Ok(0),
            None => self.word(self.objects + (number as u32 - 1) * 2),
        }
    }

    pub fn set_value(&mut self, object: u16, number: u16, value: u16) -> Result<(), Fault> {
        match self.property(object, number)? {
            Some((data, 1)) => self.set_byte(data, value as u8),
            Some((data, _)) => self.set_word(data, value),
            None => Ok(()),
        }
    }

    /// The codes as a text, for tests and names.
    pub fn string_of(&self, codes: &[u16]) -> String {
        codes.iter().filter_map(|c| self.unicode(*c)).collect()
    }
}

pub const PARENT: u32 = 0;
pub const SIBLING: u32 = 1;
pub const CHILD: u32 = 2;

/// Takes the packed letters apart: three in a word, some of them with a meaning for those that follow.
struct Decoder<'a> {
    memory: &'a Memory,
    /// The alphabet that holds until another one is locked: only up to version 2.
    lock: u8,
    /// For the next letter alone.
    shift: Option<u8>,
    /// A letter by its code, in two halves: how many there are, and the first one.
    wide: Option<Option<u8>>,
    /// The next one says which abbreviation.
    short: Option<u8>,
    /// Of an abbreviation, which has none in it.
    inside: bool,
    /// Words that it may still have.
    left: usize,
}

impl Decoder<'_> {
    fn words(&mut self, mut at: u32, out: &mut Vec<u16>) -> Result<u32, Fault> {
        while self.left > 0 {
            self.left -= 1;
            self.memory.spend(4);
            let word = self.memory.word(at)?;
            at += 2;
            for shift in [10, 5, 0] {
                self.letter((word >> shift & 0x1F) as u8, out)?;
            }
            if word & 0x8000 != 0 || out.len() > MOST_LETTERS {
                break;
            }
        }
        Ok(at)
    }

    fn letter(&mut self, z: u8, out: &mut Vec<u16>) -> Result<(), Fault> {
        let version = self.memory.version;
        if let Some(first) = self.wide.take() {
            match first {
                None => self.wide = Some(Some(z)),
                Some(high) => out.push((high as u16) << 5 | z as u16),
            }
            return Ok(());
        }
        if let Some(group) = self.short.take() {
            let entry = self.memory.abbreviations + ((group as u32 - 1) * 32 + z as u32) * 2;
            let at = self.memory.word(entry)? as u32 * 2;
            let mut one = Decoder { memory: self.memory, lock: 0, shift: None, wide: None, short: None, inside: true, left: self.left };
            one.words(at, out)?;
            self.left = one.left;
            return Ok(());
        }
        let alphabet = self.shift.take().unwrap_or(self.lock);
        match z {
            0 => out.push(b' '.into()),
            1 if version == 1 => out.push(13),
            1..=3 if version >= 3 || z == 1 => self.short = (!self.inside).then_some(z),
            2 | 3 => self.shift = Some((self.lock + z - 1) % 3),
            4 | 5 if version <= 2 => self.lock = (self.lock + z - 3) % 3,
            4 | 5 => self.shift = Some(z - 3),
            6 if alphabet == 2 => self.wide = Some(None),
            _ => out.push(self.memory.letter(alphabet, z)?.into()),
        }
        Ok(())
    }
}
