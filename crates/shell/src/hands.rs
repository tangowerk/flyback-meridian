//! From words and letters to what happens at the keys, and when.

use flyback_control::Step;
use crate::{Key, Keyboard, Layout};
use alloc::{collections::BTreeMap, format, string::String, vec, vec::Vec};
use flyback_usb::Buttons;

const SHIFT: u8 = 0xE1;
const ALT_GR: u8 = 0xE6;
const ENTER: u8 = 0x28;
const TAB: u8 = 0x2B;
const SPACE: u8 = 0x2C;
/// A modifier is there before the key it changes, and after it.
const BESIDE_MS: u16 = 20;

/// What the keys mean to whoever has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Board {
    Of(Layout),
    /// As it is switched on: letters are capitals, with shift they are signs.
    C64,
}

impl Board {
    pub fn from_name(name: &str) -> Option<Self> {
        if name == "c64" { Some(Self::C64) } else { Layout::from_code(name).map(Self::Of) }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Of(layout) => layout.code(),
            Self::C64 => "c64",
        }
    }
}

/// Keys that go down and up together, the last one between the others.
type Chord = Vec<u8>;

/// The chords for every letter that a board has: two if the first one is an accent.
fn letters(board: Board) -> BTreeMap<char, Vec<Chord>> {
    let mut all = BTreeMap::new();
    let layout = match board {
        Board::Of(layout) => layout,
        Board::C64 => return c64(),
    };
    let chords = || {
        let usages = (0x04..=0x27).chain(0x2C..=0x38).chain([0x64]);
        [None, Some(SHIFT), Some(ALT_GR)].into_iter().flat_map(move |with| usages.clone().map(move |u| with.into_iter().chain([u]).collect::<Chord>()))
    };
    let press = |keyboard: &mut Keyboard, chord: &Chord| {
        let keys = chord.iter().flat_map(|u| keyboard.change(*u, true)).collect::<Vec<_>>();
        chord.iter().rev().for_each(|u| _ = keyboard.change(*u, false));
        keys
    };
    let mut accents = Vec::new();
    for chord in chords() {
        match press(&mut Keyboard::new(layout), &chord)[..] {
            [Key::Char(c)] => _ = all.entry(c).or_insert(vec![chord]),
            [] => accents.push(chord),
            _ => {}
        }
    }
    for accent in accents {
        for chord in chords() {
            let mut keyboard = Keyboard::new(layout);
            press(&mut keyboard, &accent);
            if let [Key::Char(c)] = press(&mut keyboard, &chord)[..] {
                all.entry(c).or_insert(vec![accent.clone(), chord]);
            }
        }
    }
    all
}

fn c64() -> BTreeMap<char, Vec<Chord>> {
    let plain = [('+', 0x2D), ('-', 0x2E), ('@', 0x2F), ('*', 0x30), ('=', 0x31), (':', 0x33), (';', 0x34), ('_', 0x35), (',', 0x36), ('.', 0x37), ('/', 0x38), ('£', 0x49), ('^', 0x4D), (' ', SPACE)];
    let shifted = [('[', 0x33), (']', 0x34), ('<', 0x36), ('>', 0x37), ('?', 0x38)];
    let digits = "1234567890".chars().zip(0x1E..);
    let mut all: BTreeMap<_, _> = plain.into_iter().chain(digits).map(|(c, u)| (c, vec![vec![u]])).collect();
    all.extend(shifted.into_iter().chain("!\"#$%&'()".chars().zip(0x1E..)).map(|(c, u)| (c, vec![vec![SHIFT, u]])));
    for (i, c) in ('a'..='z').enumerate() {
        let chord = vec![vec![4 + i as u8]];
        all.extend([(c, chord.clone()), (c.to_ascii_uppercase(), chord)]);
    }
    all
}

/// A key by its name.
fn named(name: &str) -> Option<u8> {
    Some(match name {
        "enter" | "return" => ENTER,
        "escape" | "esc" | "runstop" => 0x29,
        "backspace" => 0x2A,
        "tab" => TAB,
        "space" => SPACE,
        "capslock" => 0x39,
        "insert" | "help" => 0x49,
        "home" => 0x4A,
        "pageup" | "restore" => 0x4B,
        "delete" | "del" => 0x4C,
        "end" => 0x4D,
        "pagedown" => 0x4E,
        "right" => 0x4F,
        "left" => 0x50,
        "down" => 0x51,
        "up" => 0x52,
        "menu" => 0x65,
        "ctrl" | "commodore" => 0xE0,
        "shift" => SHIFT,
        "alt" => 0xE2,
        "amiga" | "leftamiga" | "super" => 0xE3,
        "rightctrl" => 0xE4,
        "rightshift" => 0xE5,
        "altgr" | "rightalt" => ALT_GR,
        "rightamiga" => 0xE7,
        "kpenter" => 0x58,
        _ => {
            if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=12).contains(n)) {
                return Some(0x39 + n);
            }
            if let Some(n) = name.strip_prefix("kp").and_then(|n| n.parse::<u8>().ok()).filter(|n| *n < 10) {
                return Some(if n == 0 { 0x62 } else { 0x58 + n });
            }
            return u8::from_str_radix(name.strip_prefix("0x")?, 16).ok().filter(|u| *u >= 4);
        }
    })
}

/// Steps, and for each thing in them where it ends.
#[derive(Default)]
pub struct Script {
    pub steps: Vec<Step>,
    pub ends: Vec<usize>,
}

/// How a chord is pressed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// Milliseconds held, and then until the next one.
    Tap(u16, u16),
    Down,
    Up,
}

impl Script {
    fn chord(&mut self, chord: &[u8], how: How) {
        let Some((last, with)) = chord.split_last() else { return };
        let mut add = |usage, down, ms| {
            self.steps.push(Step::Key(usage, down));
            if ms > 0 {
                self.steps.push(Step::Rest(ms));
            }
        };
        if how != How::Up {
            with.iter().for_each(|u| add(*u, true, BESIDE_MS));
            add(*last, true, if let How::Tap(held, _) = how { held } else { 0 });
        }
        if how != How::Down {
            let after = if let How::Tap(_, after) = how { after } else { 0 };
            add(*last, false, if with.is_empty() { after } else { BESIDE_MS });
            for (i, u) in with.iter().rev().enumerate() {
                add(*u, false, if i + 1 == with.len() { after } else { 0 });
            }
        }
    }

    /// Words like `ctrl+c`, `F1`, `Return`.
    pub fn press(keys: &[String], board: Board, how: How) -> Result<Self, String> {
        let (mut script, letters) = (Self::default(), letters(board));
        for key in keys {
            // The key + itself
            let parts = match key.strip_suffix("++") {
                Some(before) => before.split('+').chain(["+"]).collect(),
                None if key == "+" => vec!["+"],
                None => key.split('+').collect::<Vec<_>>(),
            };
            let mut chord = Vec::new();
            for part in parts {
                let mut chars = part.chars();
                let one = if let (Some(c), None) = (chars.next(), chars.next()) { letters.get(&c) } else { None };
                match (one.map(|c| &c[..]), named(&part.to_lowercase().replace([' ', '_', '-'], ""))) {
                    (Some([one]), _) => chord.extend(one),
                    (_, Some(usage)) => chord.push(usage),
                    _ => return Err(format!("there is no key {part:?}")),
                }
            }
            script.chord(&chord, how);
            script.ends.push(script.steps.len());
        }
        Ok(script)
    }

    pub fn text(text: &str, board: Board, (held, after): (u16, u16)) -> Result<Self, String> {
        let (mut script, letters) = (Self::default(), letters(board));
        for c in text.replace("\r\n", "\n").chars() {
            let (enter, tab) = ([vec![ENTER]], [vec![TAB]]);
            let chords = match c {
                '\n' => &enter[..],
                '\t' => &tab[..],
                c => letters.get(&c).ok_or_else(|| format!("no key of the keyboard \"{}\" gives {c:?}", board.name()))?,
            };
            chords.iter().for_each(|chord| script.chord(chord, How::Tap(held, after)));
            script.ends.push(script.steps.len());
        }
        Ok(script)
    }

    /// The way of a mouse, straight, `speed` steps every 20 ms.
    pub fn way(&mut self, x: i32, y: i32, speed: u32) {
        let count = x.unsigned_abs().max(y.unsigned_abs()).div_ceil(speed) as i32;
        for i in 1..=count {
            let part = |all: i32| (all * i / count - all * (i - 1) / count) as i8;
            self.steps.extend([Step::Mouse(part(x), part(y), 0), Step::Rest(20)]);
        }
    }

    /// Parts that take no longer than Flyback allows for one question.
    pub fn parts(&self) -> Vec<&[Step]> {
        const MOST_MS: u32 = 20_000;
        const MOST: usize = 2000;
        let (mut all, mut from, mut ms) = (Vec::new(), 0, 0);
        for (i, step) in self.steps.iter().enumerate() {
            let rest = if let Step::Rest(ms) = step { *ms as u32 } else { 0 };
            if ms + rest > MOST_MS || i - from >= MOST {
                all.push(&self.steps[from..i]);
                (from, ms) = (i, 0);
            }
            ms += rest;
        }
        all.push(&self.steps[from..]);
        all
    }
}

/// Of a game controller.
pub fn button(name: &str) -> Option<Buttons> {
    Some(match &name.to_lowercase()[..] {
        "up" => Buttons::UP,
        "down" => Buttons::DOWN,
        "left" => Buttons::LEFT,
        "right" => Buttons::RIGHT,
        "fire" | "a" => Buttons::A,
        "b" => Buttons::B,
        "x" => Buttons::X,
        "y" => Buttons::Y,
        "l" => Buttons::LEFT_SHOULDER,
        "r" => Buttons::RIGHT_SHOULDER,
        "start" => Buttons::START,
        "select" => Buttons::BACK,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{string::ToString, panic};

    fn downs(script: &Script) -> Vec<u8> {
        script.steps.iter().filter_map(|s| if let Step::Key(u, true) = s { Some(*u) } else { None }).collect()
    }

    /// What the shell reads when these keys are pressed.
    fn read(script: &Script, layout: Layout) -> String {
        let mut keyboard = Keyboard::new(layout);
        let keys = script.steps.iter().flat_map(|s| if let Step::Key(u, down) = s { keyboard.change(*u, *down) } else { vec![] });
        keys.map(|k| match k {
            Key::Char(c) => c,
            Key::Enter => '\n',
            Key::Tab { .. } => '\t',
            k => panic!("{k:?}"),
        }).collect()
    }

    #[test]
    fn text_arrives_as_it_is() {
        let ascii: String = (' '..='~').chain(['\n', '\t']).collect();
        for (layout, more) in [(Layout::German, "äöüÄÖÜß§€µéàÂ°´"), (Layout::Us, ""), (Layout::British, "£€¬"), (Layout::French, "éèçàùêëÏ°£µ§€"), (Layout::Italian, "àèéìòùç£§°€"), (Layout::Spanish, "ñÑçáéíóúüÁ¿¡ºª·€")] {
            let text = format!("{ascii}{more}");
            let script = Script::text(&text, Board::Of(layout), (40, 40)).unwrap();
            assert_eq!(read(&script, layout), text);
            assert_eq!((script.ends.len(), script.ends.last()), (text.chars().count(), Some(&script.steps.len())));
        }
        assert!(Script::text("ä", Board::Of(Layout::Us), (1, 1)).is_err());
        assert_eq!(downs(&Script::text("Lo\"$\",8\n", Board::C64, (1, 1)).unwrap()), [0x0F, 0x12, 0xE1, 0x1F, 0xE1, 0x21, 0xE1, 0x1F, 0x36, 0x25, 0x28]);
    }

    #[test]
    fn keys_have_names() {
        let press = |keys: &[&str], board| Script::press(&keys.iter().map(|k| k.to_string()).collect::<Vec<_>>(), board, How::Tap(80, 60)).map(|s| downs(&s));
        assert_eq!(press(&["ctrl+z", "F12", "Page Up", "a"], Board::Of(Layout::German)), Ok(vec![0xE0, 0x1C, 0x45, 0x4B, 4]));
        assert_eq!(press(&["ctrl+z", "kp0", "kp9", "0x64", "+", "ctrl++"], Board::Of(Layout::Us)), Ok(vec![0xE0, 0x1D, 0x62, 0x61, 0x64, 0xE1, 0x2E, 0xE0, 0xE1, 0x2E]));
        assert!(press(&["nothing"], Board::Of(Layout::Us)).is_err() && press(&["F13"], Board::Of(Layout::Us)).is_err() && press(&[""], Board::Of(Layout::Us)).is_err());
        let held = Script::press(&["alt+tab".into()], Board::Of(Layout::Us), How::Tap(80, 60)).unwrap().steps;
        let key = Step::Key;
        assert_eq!(held, [key(0xE2, true), Step::Rest(20), key(0x2B, true), Step::Rest(80), key(0x2B, false), Step::Rest(20), key(0xE2, false), Step::Rest(60)]);
        assert_eq!(Script::press(&["up".into()], Board::Of(Layout::Us), How::Down).unwrap().steps, [key(0x52, true)]);
    }

    #[test]
    fn a_mouse_gets_where_it_should() {
        for (x, y) in [(100, -37), (0, 5), (-2000, -1), (0, 0), (3, 3)] {
            let mut script = Script::default();
            script.way(x, y, 8);
            let sum = script.steps.iter().fold((0, 0), |s, step| if let Step::Mouse(x, y, _) = step { (s.0 + *x as i32, s.1 + *y as i32) } else { s });
            assert_eq!(sum, (x, y));
        }
    }

    #[test]
    fn long_ones_are_divided() {
        let script = Script::text(&"x".repeat(5000), Board::Of(Layout::Us), (40, 40)).unwrap();
        let parts = script.parts();
        assert_eq!(parts.concat(), script.steps);
        for part in parts {
            let ms: u32 = part.iter().map(|s| if let Step::Rest(ms) = s { *ms as u32 } else { 0 }).sum();
            assert!(ms <= 20_000 && flyback_control::Ask::Act(part.to_vec()).write().len() < flyback_control::LONGEST);
        }
        assert_eq!(Script::default().parts(), [&[][..]]);
    }
}
