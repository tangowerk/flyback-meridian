//! From the usages of a USB keyboard to letters and keys, as the person's keyboard has them. Knows what is held, and repeats it.

use crate::Keys;
use alloc::{vec, vec::Vec};

/// What is printed on the keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    German,
    Us,
}

/// Of a remote or a game controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    PageUp,
    PageDown,
    /// X and Y of a controller, for the commander.
    Mark,
    More,
}

/// `word`: with Ctrl.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    /// With Ctrl, in lower case.
    Ctrl(char),
    Enter,
    Escape,
    Tab { back: bool },
    Backspace { word: bool },
    Delete { word: bool },
    Left { word: bool },
    Right { word: bool },
    Up { shift: bool },
    Down { shift: bool },
    Home,
    End,
    PageUp,
    PageDown,
    /// F2 is always there, the rest of these three only while another computer has the keys.
    Insert,
    F(u8),
    /// With the left Alt.
    Alt(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Usage(u8),
    Button(Button),
}

const FIRST_REPEAT: u64 = 400_000;
const REPEAT: u64 = 35_000;

const CTRL: u8 = 0x11;
const SHIFT: u8 = 0x22;
const LEFT_ALT: u8 = 0x04;
const RIGHT_ALT: u8 = 0x40;

#[derive(Clone, Debug, Default)]
pub struct Keyboard {
    pub layout: Layout,
    /// Another computer has the keys: all of them mean something.
    pub raw: bool,
    /// A bit for each of the usages from 0xE0 on.
    modifiers: u8,
    caps: bool,
    /// A dead key that waits for its letter.
    dead: Option<char>,
    repeat: Option<(Held, u64)>,
    now: u64,
}

impl Keyboard {
    pub fn new(layout: Layout) -> Self {
        Self { layout, ..Self::default() }
    }

    /// What a usage that went down or up means now.
    pub fn change(&mut self, usage: u8, down: bool) -> Vec<Key> {
        if let 0xE0..=0xE7 = usage {
            let bit = 1 << (usage - 0xE0);
            self.modifiers = self.modifiers & !bit | if down { bit } else { 0 };
            return vec![];
        }
        if !down {
            self.let_go(Held::Usage(usage));
            return vec![];
        }
        let keys = self.press(usage);
        self.repeat = None;
        if !matches!(keys[..], [] | [Key::Enter | Key::Escape | Key::Tab { .. } | Key::Ctrl(_) | Key::F(2)]) {
            self.hold(Held::Usage(usage));
        }
        keys
    }

    pub fn hold(&mut self, what: Held) {
        self.repeat = Some((what, self.now + FIRST_REPEAT));
    }

    pub fn let_go(&mut self, what: Held) {
        self.repeat.take_if(|(held, _)| *held == what);
    }

    pub fn is_shift(&self) -> bool {
        self.modifiers & SHIFT != 0
    }

    pub fn is_ctrl(&self) -> bool {
        self.modifiers & CTRL != 0
    }

    pub fn is_alt(&self) -> bool {
        self.modifiers & LEFT_ALT != 0
    }

    /// As if these were held, for a key from elsewhere; returns what really is.
    pub fn pretend(&mut self, shift: bool, ctrl: bool, alt: bool) -> u8 {
        core::mem::replace(&mut self.modifiers, if shift { SHIFT } else { 0 } | if ctrl { CTRL } else { 0 } | if alt { LEFT_ALT } else { 0 })
    }

    pub fn put_back(&mut self, modifiers: u8) {
        self.modifiers = modifiers;
    }

    /// Forgets what is held.
    pub fn release(&mut self) {
        (self.modifiers, self.repeat, self.dead) = (0, None, None);
    }

    /// Microseconds. What is due to be repeated: once at most, however late it is.
    pub fn time(&mut self, now: u64) -> Option<Held> {
        self.now = now;
        let (held, next) = self.repeat.as_mut()?;
        (now >= *next).then(|| {
            *next = now + REPEAT;
            *held
        })
    }

    pub fn press(&mut self, usage: u8) -> Vec<Key> {
        let shift = self.modifiers & SHIFT != 0;
        let german = self.layout == Layout::German;
        let ctrl = self.modifiers & CTRL != 0;
        // Ctrl and Alt together are AltGr, as people know it from other systems.
        let alt_gr = german && (self.modifiers & RIGHT_ALT != 0 || ctrl && self.modifiers & LEFT_ALT != 0);
        let word = ctrl;
        let key = match usage {
            0x28 | 0x58 => Key::Enter,
            0x29 => Key::Escape,
            0x2A => Key::Backspace { word },
            0x2B => Key::Tab { back: shift },
            0x39 => {
                self.caps = !self.caps;
                return vec![];
            }
            0x4A => Key::Home,
            0x4B => Key::PageUp,
            0x4C => Key::Delete { word },
            0x4D => Key::End,
            0x4E => Key::PageDown,
            0x4F => Key::Right { word },
            0x50 => Key::Left { word },
            0x51 => Key::Down { shift },
            0x52 => Key::Up { shift },
            0x49 if self.raw => Key::Insert,
            0x3B => Key::F(2),
            0x3A..=0x45 if self.raw => Key::F(usage - 0x39),
            _ => {
                let Some(c) = letter(self.layout, usage, shift, alt_gr) else { return vec![] };
                if ctrl && !alt_gr {
                    return vec![Key::Ctrl(low(c))];
                }
                if self.raw && self.is_alt() && !alt_gr {
                    return vec![Key::Alt(c)];
                }
                let c = if self.caps && c.is_alphabetic() && c != 'ß' && !alt_gr { other_case(c) } else { c };
                return self.compose(c, german && !alt_gr && matches!(usage, 0x2E | 0x35));
            }
        };
        self.dead = None;
        vec![key]
    }

    fn compose(&mut self, c: char, dead: bool) -> Vec<Key> {
        let dead = dead && matches!(c, '^' | '´' | '`');
        match self.dead.take() {
            None if dead => {
                self.dead = Some(c);
                vec![]
            }
            None => vec![Key::Char(c)],
            Some(d) if c == ' ' || c == d => vec![Key::Char(d)],
            Some(d) => match with_accent(d, c) {
                Some(c) => vec![Key::Char(c)],
                None if dead => {
                    self.dead = Some(c);
                    vec![Key::Char(d)]
                }
                None => vec![Key::Char(d), Key::Char(c)],
            },
        }
    }
}

fn low(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn other_case(c: char) -> char {
    if c.is_uppercase() { low(c) } else { c.to_uppercase().next().unwrap_or(c) }
}

fn with_accent(accent: char, c: char) -> Option<char> {
    const PLAIN: &str = "aeiouAEIOUyY";
    let all = match accent {
        '´' => "áéíóúÁÉÍÓÚýÝ",
        '`' => "àèìòùÀÈÌÒÙ",
        _ => "âêîôûÂÊÎÔÛ",
    };
    all.chars().nth(PLAIN.chars().position(|p| p == c)?)
}

fn letter(layout: Layout, usage: u8, shift: bool, alt_gr: bool) -> Option<char> {
    let german = layout == Layout::German;
    let pick = |first: u8, plain: &str, shifted: &str, third: &str| {
        let row = if alt_gr { third } else if shift { shifted } else { plain };
        // A space stands for: nothing there.
        row.chars().nth((usage - first) as usize).filter(|c| *c != ' ')
    };
    match usage {
        0x04..=0x1D => {
            let c = match char::from(b'a' + usage - 4) {
                'y' if german => 'z',
                'z' if german => 'y',
                c => c,
            };
            match (alt_gr, c) {
                (true, 'q') => Some('@'),
                (true, 'e') => Some('€'),
                (true, 'm') => Some('µ'),
                (true, _) => None,
                _ => Some(if shift { c.to_ascii_uppercase() } else { c }),
            }
        }
        0x1E..=0x27 if german => pick(0x1E, "1234567890", "!\"§$%&/()=", " ²³   {[]}"),
        0x1E..=0x27 => pick(0x1E, "1234567890", "!@#$%^&*()", ""),
        0x2C => Some(' '),
        0x2D..=0x38 if german => pick(0x2D, "ß´ü+##öä^,.-", "?`Ü*''ÖÄ°;:_", "\\  ~        "),
        0x2D..=0x38 => pick(0x2D, "-=[]\\\\;'`,./", "_+{}||:\"~<>?", ""),
        0x54..=0x57 => char::from_u32(b"/*-+"[(usage - 0x54) as usize] as u32),
        0x59..=0x61 => Some(char::from(b'1' + usage - 0x59)),
        0x62 => Some('0'),
        0x63 => Some(if german { ',' } else { '.' }),
        0x64 if german => pick(0x64, "<", ">", "|"),
        0x64 => pick(0x64, "\\", "|", ""),
        _ => None,
    }
}

/// What a person types, out of the keys that are held in each picture: `for key in self.typing.follow(&input.keys, flyback.micros())`.
/// Ask for [`crate::Wish::Layout`] at the start, and set what comes back.
#[derive(Clone, Debug)]
pub struct Typing {
    keyboard: Keyboard,
    held: Keys,
}

impl Default for Typing {
    fn default() -> Self {
        Self::new(Layout::default())
    }
}

impl Typing {
    pub fn new(layout: Layout) -> Self {
        Self { keyboard: Keyboard { raw: true, ..Keyboard::new(layout) }, held: Keys::default() }
    }

    pub fn set_layout(&mut self, layout: Layout) {
        self.keyboard.layout = layout;
    }

    /// `now`: microseconds of any clock that only goes on. Whoever leaves pictures out goes on with what is held then.
    pub fn follow(&mut self, held: &Keys, now: u64) -> Vec<Key> {
        let before = core::mem::replace(&mut self.held, *held);
        let repeated = self.keyboard.time(now);
        let changed = |usage: &u8| held.has(*usage) != before.has(*usage);
        // Shift goes down before the letter that came in the same picture.
        let mut out = Vec::new();
        for usage in (0xE0..=0xE7).chain(0..0xE0).filter(changed) {
            out.extend(self.keyboard.change(usage, held.has(usage)));
        }
        if let Some(Held::Usage(usage)) = repeated.filter(|r| matches!(r, Held::Usage(u) if held.has(*u))) {
            out.extend(self.keyboard.press(usage));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::String;

    const SHIFTED: u8 = 0xE1;
    const ALT_GR: u8 = 0xE6;

    fn typed(layout: Layout, keys: &[(Option<u8>, u8)]) -> String {
        let mut k = Keyboard::new(layout);
        let mut text = String::new();
        for &(with, usage) in keys {
            with.map(|m| k.change(m, true));
            for key in k.change(usage, true) {
                let Key::Char(c) = key else { panic!("{key:?}") };
                text.push(c);
            }
            k.change(usage, false);
            with.map(|m| k.change(m, false));
        }
        text
    }

    #[test]
    fn german() {
        let g = |keys: &[(Option<u8>, u8)]| typed(Layout::German, keys);
        assert_eq!(g(&[(None, 0x1C), (None, 0x1D), (Some(SHIFTED), 0x1D), (None, 0x34), (Some(SHIFTED), 0x33), (None, 0x2D)]), "zyYäÖß");
        let all = [0x24, 0x25, 0x26, 0x27, 0x64, 0x2D, 0x30, 0x14, 0x08].map(|u| (Some(ALT_GR), u));
        assert_eq!(g(&all), "{[]}|\\~@€");
        assert_eq!(g(&[(Some(SHIFTED), 0x24), (Some(SHIFTED), 0x27), (None, 0x64), (Some(SHIFTED), 0x64), (None, 0x38)]), "/=<>-");
        // Dead ones: with a letter, a space, themselves, and a letter that has no accent.
        assert_eq!(g(&[(None, 0x2E), (None, 0x08), (Some(SHIFTED), 0x2E), (Some(SHIFTED), 0x04), (None, 0x35), (None, 0x12)]), "éÀô");
        assert_eq!(g(&[(None, 0x35), (None, 0x2C), (None, 0x35), (None, 0x35), (None, 0x2E), (None, 0x1B)]), "^^´x");
    }

    #[test]
    fn american() {
        let u = |keys: &[(Option<u8>, u8)]| typed(Layout::Us, keys);
        assert_eq!(u(&[(None, 0x1C), (None, 0x35), (Some(SHIFTED), 0x35), (Some(SHIFTED), 0x31), (None, 0x38), (None, 0x2E)]), "y`~|/=");
        assert_eq!(u(&[(Some(SHIFTED), 0x1F), (Some(SHIFTED), 0x2F), (None, 0x30), (Some(ALT_GR), 0x14)]), "@{]q");
    }

    #[test]
    fn caps_and_ctrl() {
        assert_eq!(typed(Layout::German, &[(None, 0x39), (None, 4), (Some(SHIFTED), 4), (None, 0x34), (None, 0x1E)]), "AaÄ1");
        let mut k = Keyboard::default();
        k.change(0xE0, true);
        assert_eq!((k.change(6, true), k.change(0x50, true)), (vec![Key::Ctrl('c')], vec![Key::Left { word: true }]));
        k.change(0xE2, true);
        assert_eq!(k.change(0x14, true), [Key::Char('@')]);
        k.release();
        assert_eq!(k.change(6, true), [Key::Char('c')]);
    }

    #[test]
    fn follows_pictures() {
        let mut t = Typing::new(Layout::German);
        let keys = |all: &[u8]| {
            let mut keys = Keys::default();
            all.iter().for_each(|k| keys.set(*k, true));
            keys
        };
        assert_eq!(t.follow(&keys(&[0xE1, 0x1C]), 0), [Key::Char('Z')]);
        assert_eq!(t.follow(&keys(&[0xE1, 0x1C]), 20_000), []);
        assert_eq!(t.follow(&keys(&[0x1C, 0x04]), 40_000), [Key::Char('a')]);
        assert_eq!(t.follow(&keys(&[0x04]), 500_000), [Key::Char('a')]);
        assert_eq!(t.follow(&keys(&[]), 900_000), []);
        assert_eq!(t.follow(&keys(&[0xE0, 0x19, 0x3E]), 920_000), [Key::Ctrl('v'), Key::F(5)]);
        t.set_layout(Layout::Us);
        assert_eq!(t.follow(&keys(&[0x1D]), 940_000), [Key::Char('z')]);
    }

    #[test]
    fn repeats() {
        let mut k = Keyboard::default();
        k.time(1_000_000);
        k.change(4, true);
        assert_eq!(k.time(1_399_999), None);
        assert_eq!(k.time(1_400_000), Some(Held::Usage(4)));
        assert_eq!(k.time(1_400_001), None);
        assert_eq!(k.time(9_000_000), Some(Held::Usage(4)));
        assert_eq!(k.time(9_000_001), None);
        k.change(5, false);
        assert!(k.time(10_000_000).is_some());
        k.change(4, false);
        assert_eq!(k.time(11_000_000), None);
        k.change(0x28, true);
        assert_eq!(k.time(12_000_000), None);
    }
}
