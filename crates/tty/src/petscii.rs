//! The C64: one byte is one letter, a colour or a way of the cursor.

use crate::{Held, Key, Said, screen::Screen};
use alloc::{vec, vec::Vec};

/// Light grey, as terminal programs have it.
pub const INK: u8 = 15;
/// The codes of the colours, in the order of the C64.
const COLOURS: [u8; 16] = [144, 5, 28, 159, 156, 30, 31, 158, 129, 149, 150, 151, 152, 153, 154, 155];

#[derive(Default)]
pub struct Petscii {
    reversed: bool,
    /// Whether the other side may change the set of letters.
    fixed: bool,
}

/// `None`: it isn't a letter.
fn screen_code(byte: u8) -> Option<u8> {
    Some(match byte {
        0x20..=0x3F => byte,
        0x40..=0x5F => byte - 0x40,
        0x60..=0x7F => byte - 0x20,
        0xA0..=0xBF => byte - 0x40,
        0xC0..=0xFE => byte - 0x80,
        0xFF => 0x5E,
        _ => return None,
    })
}

impl Petscii {
    pub fn byte(&mut self, byte: u8, s: &mut Screen, said: &mut Said) {
        if let Some(code) = screen_code(byte) {
            let code = code as u32 | (self.reversed as u32) << 7 | (s.small as u32) << 8;
            let (row, column) = (s.row, s.column);
            let blank = s.blank;
            if let Some(cell) = s.cell(row, column) {
                *cell = blank;
                cell.letter = char::from_u32(code).unwrap_or(' ');
            }
            return right(s);
        }
        if let Some(ink) = COLOURS.iter().position(|c| *c == byte) {
            s.blank.ink = ink as u8;
            return;
        }
        match byte {
            7 => said.bell = true,
            8 => self.fixed = true,
            9 => self.fixed = false,
            13 | 141 => {
                self.reversed = false;
                s.column = 0;
                s.feed();
            }
            14 | 142 if !self.fixed => {
                // All that is on the screen changes with it.
                s.small = byte == 14;
                self.set(s);
            }
            17 => s.feed(),
            18 | 146 => self.reversed = byte == 18,
            19 => s.go(0, 0),
            20 => {
                left(s);
                s.shift(s.row, s.column, 1, false);
                self.set(s);
            }
            29 => right(s),
            145 => s.row = s.row.saturating_sub(1),
            147 => {
                s.erase_rows(0..s.rows());
                s.go(0, 0);
                self.set(s);
            }
            148 => {
                s.shift(s.row, s.column, 1, true);
                self.set(s);
            }
            157 => left(s),
            _ => (),
        }
    }

    /// Every letter is of the set that is on.
    fn set(&self, s: &mut Screen) {
        let set = (s.small as u32) << 8;
        for row in 0..s.rows() {
            for column in 0..s.columns() {
                if let Some(cell) = s.cell(row, column) {
                    cell.letter = char::from_u32(cell.letter as u32 & 0xFF | set).unwrap_or(' ');
                }
            }
        }
        s.blank.letter = char::from_u32(32 | set).unwrap_or(' ');
    }
}

fn right(s: &mut Screen) {
    s.column += 1;
    if s.column == s.columns() {
        s.column = 0;
        s.feed();
    }
}

fn left(s: &mut Screen) {
    if s.column > 0 {
        s.column -= 1;
    } else if s.row > 0 {
        (s.row, s.column) = (s.row - 1, s.columns() - 1);
    }
}

pub fn key(key: Key, held: Held) -> Vec<u8> {
    let byte = match key {
        // Ctrl and Alt with a number: the colours, as with Ctrl and the Commodore key there.
        Key::Char(c @ '1'..='8') if held.ctrl || held.alt => COLOURS[c as usize - '1' as usize + if held.ctrl { 0 } else { 8 }],
        Key::Char('9') if held.ctrl => 18,
        Key::Char('0') if held.ctrl => 146,
        Key::Char(c) if held.ctrl && c.is_ascii_alphabetic() => c.to_ascii_uppercase() as u8 & 0x1F,
        Key::Char(c @ 'a'..='z') => c as u8 - 0x20,
        Key::Char(c @ 'A'..='Z') => c as u8 + 0x80,
        Key::Char(c @ (' '..='@' | '[' | ']' | '^')) => c as u8,
        Key::Char('£' | '\\') => 0x5C,
        Key::Char('_') => 0xA4,
        Key::Char('|') => 0xDD,
        Key::Char('π' | '~') => 0xFF,
        Key::Char(_) => return Vec::new(),
        Key::Enter => if held.shift { 141 } else { 13 },
        Key::Backspace | Key::Delete => 20,
        Key::Insert => 148,
        Key::Home => if held.shift { 147 } else { 19 },
        Key::End => 147,
        Key::Up | Key::PageUp => 145,
        Key::Down | Key::PageDown => 17,
        Key::Left => 157,
        Key::Right => 29,
        // The arrow to the left stands where others have Escape.
        Key::Escape => 0x5F,
        Key::Tab => 9,
        Key::F(n @ 1..=8) => 133 + (n - 1) / 2 + if n % 2 == 0 { 4 } else { 0 },
        Key::F(_) => return Vec::new(),
    };
    vec![byte]
}
