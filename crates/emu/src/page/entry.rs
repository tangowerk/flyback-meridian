//! A line to write on, with a keyboard or, for whoever only has a remote or a controller, with letters to choose from.

use alloc::string::String;

use super::{AMBER, GREY, LARGE, LEFT, Paint, RIGHT, TALL, WHITE, button::*};
use crate::input::{Keys, Layout, with_accent};

const LINES: [&str; 5] = ["abcdefghij", "klmnopqrst", "uvwxyzäöüß", "1234567890", ".-:/_?=&~%"];
const COLUMNS: u8 = 10;
/// Below the letters.
const WORDS: [&str; 3] = ["Space", "Delete", "Done"];
const DONE: (u8, u8) = (2, LINES.len() as u8);
const LONGEST: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub text: String,
    /// Column and row of the letter that OK takes.
    pub at: (u8, u8),
    /// The last letter came from a keyboard: then Enter ends it, and takes no letter from here.
    pub typed: bool,
    /// What is on the keys of the keyboard. `None`: nobody has asked yet, and it is taken for the usual one.
    pub layout: Option<Layout>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Nothing,
    /// Something is other than before.
    Changed,
    Done,
    /// Away from here, without it.
    Close,
}

impl Entry {
    fn add(&mut self, c: char) {
        if self.text.len() < LONGEST && !(c == ' ' && self.text.is_empty()) {
            self.text.push(c);
        }
    }

    /// `new`: the buttons; `down`: the keys of a keyboard; `held`: all that are.
    pub fn press(&mut self, new: u16, down: &Keys, held: &Keys) -> Typed {
        let mut typed = Typed::Nothing;
        let layout = self.layout.unwrap_or_default();
        // The one of the keypad is for addresses here.
        let letter = |u| if u == 0x63 { Some('.') } else { layout.letter(u, held) };
        for c in (0x04..=0x64).filter(|u| down.has(*u)).filter_map(letter) {
            match self.text.chars().last().and_then(|accent| with_accent(accent, c)) {
                Some(both) => {
                    self.text.pop();
                    self.add(both);
                }
                None => self.add(c),
            }
            typed = Typed::Changed;
            self.typed = true;
        }
        let has = |b: u16| new & b != 0;
        if has(END) {
            return Typed::Close;
        }
        if has(OK) && self.typed && !self.text.is_empty() {
            return Typed::Done;
        }
        if has(CLOSE) {
            // On a remote the way back is the same button.
            if self.text.pop().is_none() && !down.has(0x2A) {
                return Typed::Close;
            }
            return Typed::Changed;
        }
        let rows = LINES.len() as u8 + 1;
        let (mut x, mut y) = self.at;
        let columns = |y: u8| if y == DONE.1 { WORDS.len() as u8 } else { COLUMNS };
        let old = y;
        if has(UP) != has(DOWN) {
            y = (y + if has(UP) { rows - 1 } else { 1 }) % rows;
        }
        // To the word below, and back.
        x = match (columns(old), columns(y)) {
            (COLUMNS, 3) => (x / 3).min(2),
            (3, COLUMNS) => x * 4,
            _ => x,
        };
        if has(LEFT_) != has(RIGHT_) {
            x = (x + if has(LEFT_) { columns(y) - 1 } else { 1 }) % columns(y);
        }
        if (x, y) != self.at {
            (self.at, self.typed) = ((x, y), false);
            typed = Typed::Changed;
        }
        if has(OK) {
            typed = Typed::Changed;
            match self.at {
                DONE if !self.text.is_empty() => return Typed::Done,
                DONE => {}
                (0, 5) => self.add(' '),
                (_, 5) => _ = self.text.pop(),
                (x, y) => self.add(LINES[y as usize].chars().nth(x as usize).unwrap_or(' ')),
            }
        }
        typed
    }

    pub fn paint(&self, p: &mut Paint, y: i32, label: &str) {
        p.text(LEFT, y, TALL, GREY, label);
        p.glass(LEFT - 8, y + 20, RIGHT - LEFT + 16, 24, 0, 150);
        // The end of a long one is where people write.
        let most = 25;
        let skip = self.text.chars().count().saturating_sub(most);
        let shown: String = self.text.chars().skip(skip).collect();
        p.text(LEFT, y + 24, LARGE, WHITE, &shown);
        p.bar(LEFT + LARGE.width(shown.chars().count()), y + 24, 6, 16, AMBER);
        const STEP: (i32, i32) = (62, 21);
        let top = y + 54;
        let chosen = (!self.typed).then_some(self.at);
        for (row, line) in (0..).zip(LINES) {
            for (column, c) in (0..).zip(line.chars()) {
                let on = chosen == Some((column, row));
                let at = (LEFT + column as i32 * STEP.0, top + row as i32 * STEP.1);
                if on {
                    p.bar(at.0, at.1 - 2, STEP.0 - 4, 19, AMBER);
                }
                p.text(at.0 + 17, at.1, LARGE, if on { 0x10_0800 } else { WHITE }, c.encode_utf8(&mut [0; 4]));
            }
        }
        for (column, word) in (0..).zip(WORDS) {
            let on = chosen == Some((column, DONE.1));
            let at = (LEFT + column as i32 * 208, top + DONE.1 as i32 * STEP.1);
            if on {
                p.bar(at.0, at.1 - 2, 200, 19, AMBER);
            }
            p.text(at.0 + 17, at.1, LARGE, if on { 0x10_0800 } else { WHITE }, word);
        }
    }
}

const LEFT_: u16 = super::button::LEFT;
const RIGHT_: u16 = super::button::RIGHT;

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(all: &[u8]) -> Keys {
        let mut keys = Keys::default();
        all.iter().for_each(|k| keys.set(*k, true));
        keys
    }

    #[test]
    fn with_a_keyboard() {
        let mut e = Entry::default();
        for all in [&[0xE1, 0x05][..], &[0x08], &[0x15], &[0x2C], &[0x1C], &[0x34]] {
            assert_eq!(e.press(0, &keys(&all[all.len() - 1..]), &keys(all)), Typed::Changed);
        }
        assert_eq!(e.text, "Ber zä");
        assert_eq!((e.press(CLOSE, &keys(&[0x2A]), &keys(&[0x2A])), &e.text[..]), (Typed::Changed, "Ber z"));
        assert_eq!(e.press(OK, &keys(&[0x28]), &keys(&[0x28])), Typed::Done);
        assert_eq!(e.press(END, &keys(&[0x29]), &keys(&[0x29])), Typed::Close);
        (0..300).for_each(|_| _ = e.press(0, &keys(&[4]), &keys(&[4])));
        assert_eq!(e.text.len(), LONGEST);
        // A Spanish one, with an accent and AltGr.
        let mut e = Entry { layout: Some(Layout::Spanish), ..Entry::default() };
        for all in [&[0xE1, 0x10][..], &[0x34], &[0x04], &[0x0F], &[0x33], &[0xE6, 0x1F], &[0x63]] {
            e.press(0, &keys(&all[all.len() - 1..]), &keys(all));
        }
        assert_eq!(e.text, "Málñ@.");
    }

    #[test]
    fn with_a_remote() {
        let (mut e, none) = (Entry::default(), Keys::default());
        let press = |e: &mut Entry, all: &[u16]| all.iter().map(|b| e.press(*b, &none, &none)).last();
        // On a remote OK takes the letter; there is nothing to be done yet.
        press(&mut e, &[OK, RIGHT_, OK, LEFT_, LEFT_, OK, DOWN, OK]);
        assert_eq!(e.text, "abjt");
        press(&mut e, &[UP, UP, OK]);
        assert_eq!(press(&mut e, &[OK]), Some(Typed::Done));
        assert_eq!(press(&mut e, &[LEFT_, OK, LEFT_, OK, UP]), Some(Typed::Changed));
        assert_eq!((&e.text[..], e.at), ("abj ", (0, 4)));
        assert_eq!(press(&mut e, &[CLOSE, CLOSE, CLOSE, CLOSE]), Some(Typed::Changed));
        assert_eq!(press(&mut e, &[CLOSE]), Some(Typed::Close));
    }
}
