//! Letters to choose from, for whoever has only a controller: what is chosen goes to the line of the shell.

use crate::Button;
use crate::menu::boxed;
use crate::view::{ACCENT, DIM, LETTER, LIGHT, MARKED, Spot, View, WHITE};

const COLUMNS: usize = 10;
const SMALL: [&str; 5] = ["1234567890", "qwertyuiop", "asdfghjkl-", "zxcvbnm./:", "@_~*?\"'\\|&"];
const CAPITAL: [&str; 5] = ["!#$%()[]{}", "QWERTYUIOP", "ASDFGHJKL=", "ZXCVBNM,;+", "<>^`@_~*?'"];
/// Below them.
const KEYS: [&str; 4] = ["ABC", "Space", "Del", "Enter"];
const LETTERS: usize = SMALL.len() * COLUMNS;
/// Where the mark begins: in the middle.
pub(crate) const FIRST: usize = 2 * COLUMNS + 4;

pub(crate) enum Does {
    Nothing,
    Type(char),
    Shift,
    Leave,
}

fn letter(at: usize, capital: bool) -> Option<char> {
    let lines = if capital { &CAPITAL } else { &SMALL };
    lines.get(at / COLUMNS)?.as_bytes().get(at % COLUMNS).map(|b| *b as char)
}

/// Moves the mark, or says what was chosen.
pub(crate) fn press(row: &mut usize, button: Button, capital: bool) -> Does {
    let at = (*row).min(LETTERS + KEYS.len() - 1);
    let (line, column) = (at / COLUMNS, at % COLUMNS);
    let is_key = at >= LETTERS;
    // The keys at the bottom are wider.
    let wide = |column: usize| LETTERS + column * KEYS.len() / COLUMNS;
    let middle = |key: usize| (key * COLUMNS + COLUMNS / 2) / KEYS.len();
    *row = match button {
        Button::Left if is_key => LETTERS + (column + KEYS.len() - 1) % KEYS.len(),
        Button::Right if is_key => LETTERS + (column + 1) % KEYS.len(),
        Button::Left => line * COLUMNS + (column + COLUMNS - 1) % COLUMNS,
        Button::Right => line * COLUMNS + (column + 1) % COLUMNS,
        Button::Up if is_key => LETTERS - COLUMNS + middle(column),
        Button::Down if is_key => middle(column),
        Button::Up if line == 0 => wide(column),
        Button::Down if line == SMALL.len() - 1 => wide(column),
        Button::Up => at - COLUMNS,
        Button::Down => at + COLUMNS,
        Button::PageUp => return Does::Type('\x08'),
        Button::PageDown => return Does::Type(' '),
        Button::Back => return Does::Leave,
        // With a keyboard nobody needs this page, but its keys do what they say.
        Button::Letter(c) => return Does::Type(if capital { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() } as char),
        Button::Digit(n) => return Does::Type((b'0' + n % 10) as char),
        Button::Ok => {
            return match at.checked_sub(LETTERS) {
                Some(0) => Does::Shift,
                Some(1) => Does::Type(' '),
                Some(2) => Does::Type('\x08'),
                Some(_) => Does::Type('\n'),
                None => letter(at, capital).map_or(Does::Nothing, Does::Type),
            };
        }
        _ => at,
    };
    Does::Nothing
}

/// At the right, above the middle: the line it goes to stays in sight at the left.
pub(crate) fn view(v: &mut View, row: usize, capital: bool) {
    const CELL: (i32, i32) = (17, 14);
    let (w, h) = v.size();
    let (width, height) = (COLUMNS as i32 * CELL.0 + 12, 6 * CELL.1 + 42);
    let (x, y) = (w - width - w / 20, h / 9);
    boxed(v, (x, y, width, height), "Letters", format_args!(""));
    let left = x + 6;
    let cell = |v: &mut View, i: usize, (x, y, width): (i32, i32, i32), words: core::fmt::Arguments, long: usize| {
        let is_hot = v.spot(x, y, width, CELL.1, Spot::Row(i));
        if row == i {
            v.fill(x, y, width, CELL.1, MARKED);
            v.fill(x, y + CELL.1 - 2, width, 2, ACCENT);
        }
        v.text(x + (width - long as i32 * LETTER) / 2, y + 2, if row == i || is_hot { WHITE } else { LIGHT }, words);
    };
    let top = y + 20;
    for i in 0..LETTERS {
        if let Some(c) = letter(i, capital) {
            cell(v, i, (left + (i % COLUMNS) as i32 * CELL.0, top + (i / COLUMNS) as i32 * CELL.1, CELL.0), format_args!("{c}"), 1);
        }
    }
    let wide = COLUMNS as i32 * CELL.0 / KEYS.len() as i32;
    for (i, name) in KEYS.iter().enumerate() {
        cell(v, LETTERS + i, (left + i as i32 * wide, top + SMALL.len() as i32 * CELL.1, wide), format_args!("{name}"), name.len());
    }
    v.fill(left, y + height - 20, width - 12, 1, DIM);
    v.hints(x + 8, y + height - 15, "A type  B done");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_letter_can_be_reached_and_typed() {
        assert!(SMALL.iter().chain(&CAPITAL).all(|l| l.len() == COLUMNS && l.is_ascii()));
        let count = LETTERS + KEYS.len();
        for from in 0..count {
            for button in [Button::Up, Button::Down, Button::Left, Button::Right] {
                let mut row = from;
                press(&mut row, button, false);
                assert!(row < count && row != from, "{from} {button:?}");
            }
        }
        let (mut seen, mut wait) = (std::vec![false; count], std::vec![FIRST]);
        while let Some(at) = wait.pop() {
            if !core::mem::replace(&mut seen[at], true) {
                for button in [Button::Up, Button::Down, Button::Left, Button::Right] {
                    let mut row = at;
                    press(&mut row, button, false);
                    wait.push(row);
                }
            }
        }
        assert!(seen.iter().all(|s| *s));
        // All that can be typed in a line of the shell.
        let all: std::string::String = SMALL.iter().chain(&CAPITAL).copied().collect();
        assert!(('!'..='~').all(|c| all.contains(c)), "{:?}", ('!'..='~').filter(|c| !all.contains(*c)).collect::<std::vec::Vec<_>>());
        let mut row = 0;
        assert!(matches!(press(&mut row, Button::Ok, true), Does::Type('!')) && matches!(press(&mut row, Button::PageUp, true), Does::Type('\x08')));
        // Whatever number a page before has left.
        let mut row = 999;
        assert!(matches!(press(&mut row, Button::Ok, false), Does::Type('\n')));
    }
}
