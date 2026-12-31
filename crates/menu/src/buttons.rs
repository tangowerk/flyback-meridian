//! The pages for the buttons of the controllers: what each of them does in a game, or in all games of its system. A button is chosen by pressing
//! it, but for those that move the mark, and a key of the keyboard in the same way.

use crate::Button;
use crate::menu::Panel;
use crate::view::{ACCENT, DIM, LETTER, LIGHT, View, WHITE};
use luneo_beam_games::System;
use luneo_beam_games::buttons::{BUTTONS, Bind, Does, Function, Layout, RATES, SELECT, Title};

/// Lines of a column of the list, and columns.
const LINES: usize = BUTTONS.len() / 2;
/// Behind the buttons: for which games, and back to how it was.
pub(crate) const SCOPE: usize = BUTTONS.len();
pub(crate) const RESET: usize = SCOPE + 1;
/// What moves the mark, chooses and goes back: arrows, A and B. The others say which of them is meant.
const MOVES: u32 = 0x3F;
/// What it can do, below the line for autofire: columns, and lines in each.
const COLUMNS: usize = 3;
const DEEP: usize = 8;
const _: () = assert!(luneo_beam_games::FUNCTIONS + 2 <= COLUMNS * DEEP);

/// Where the mark is at first: on A, which can't be chosen by pressing it but for this.
pub(crate) const FIRST: usize = 4;

/// The one that was pressed to be changed.
pub(crate) fn meant(pressed: u32) -> Option<usize> {
    let bits = pressed & !MOVES;
    (bits != 0).then(|| bits.trailing_zeros() as usize).filter(|b| *b < BUTTONS.len())
}

/// Within lists that lie side by side, `lines` in each, with `more` lines before or behind them. Returns the new place.
fn beside(at: usize, count: usize, lines: usize, more: bool) -> usize {
    let columns = count.div_ceil(lines);
    let (column, line) = (at / lines, at % lines);
    let to = (column + if more { 1 } else { columns - 1 }) % columns * lines + line;
    to.min(count - 1)
}

/// Moves the mark on the page with all buttons.
pub(crate) fn step(row: usize, button: Button) -> usize {
    let is_button = row < SCOPE;
    match button {
        Button::Left | Button::Right if is_button => beside(row, SCOPE, LINES, button == Button::Right),
        Button::Down if is_button && row % LINES == LINES - 1 => SCOPE,
        Button::Down if row == RESET => 0,
        Button::Down => row + 1,
        Button::Up if row == SCOPE => LINES - 1,
        Button::Up if is_button && row.is_multiple_of(LINES) => RESET,
        Button::Up => row - 1,
        _ => row,
    }
}

/// All that there is to choose from: what the system has, nothing, and any key.
pub(crate) enum Choice {
    Function(&'static Function),
    Nothing,
    Key,
}

pub(crate) fn choice(system: System, i: usize) -> Option<Choice> {
    let functions = system.about().functions;
    match i.checked_sub(functions.len()) {
        None => Some(Choice::Function(&functions[i])),
        Some(0) => Some(Choice::Nothing),
        Some(1) => Some(Choice::Key),
        _ => None,
    }
}

/// Of the page for one button: row 0 is autofire, then come the choices.
pub(crate) fn row_of(system: System, does: Does) -> usize {
    let functions = system.about().functions;
    1 + functions.iter().position(|f| f.does == does).unwrap_or(functions.len() + (does != Does::Nothing) as usize)
}

pub(crate) fn step_choice(system: System, row: usize, button: Button) -> usize {
    let count = system.about().functions.len() + 2;
    match (button, row.checked_sub(1)) {
        (Button::Up, None) => count,
        (Button::Up, Some(i)) if i % DEEP == 0 => 0,
        (Button::Up, Some(_)) => row - 1,
        (Button::Down, Some(i)) if i % DEEP == DEEP - 1 || i == count - 1 => 0,
        (Button::Down, _) => row + 1,
        (Button::Left | Button::Right, Some(i)) => 1 + beside(i, count, DEEP, button == Button::Right),
        _ => row,
    }
}

pub(crate) fn next_rate(auto: u8, more: bool) -> u8 {
    let at = RATES.iter().rposition(|r| *r <= auto).unwrap_or(0);
    RATES[(at + if more { 1 } else { RATES.len() - 1 }) % RATES.len()]
}

/// The list is narrow in some modes.
fn label(button: usize) -> &'static str {
    if button == SELECT { "Sel." } else { BUTTONS[button].1 }
}

pub(crate) fn view(v: &mut View, system: System, layout: &Layout, all: bool, row: usize) {
    // Two letters more for the rate, where there is room.
    let is_wide = v.size().0 >= 312;
    let mut p = Panel::wide(v, luneo_beam_home::Sheet::Buttons.title(), LINES + 2, "A choose  B back", if is_wide { 34 } else { 27 });
    for button in 0..BUTTONS.len() {
        let Bind { does, auto } = layout.get(system, all, button);
        let is_marked = row == button;
        let (x, y, width) = p.cell(button, (button / LINES, 2), button % LINES, is_marked);
        p.v.text(x, y, if is_marked { WHITE } else { DIM }, format_args!("{}", label(button)));
        let what = x + 5 * LETTER + if is_wide { LETTER } else { 2 };
        let end = p.v.text(what, y, if does == Does::Nothing { DIM } else { LIGHT }, format_args!("{}", Title(system, does)));
        match auto {
            0 => {}
            _ if is_wide => _ = p.v.text_right(x + width, y, ACCENT, format_args!("{auto}")),
            _ => p.v.fill(what, y + 9, end - what, 1, ACCENT),
        }
    }
    // What the numbers and lines are.
    if let Some(auto) = (0..BUTTONS.len()).map(|b| layout.get(system, all, b).auto).find(|a| *a > 0) {
        match is_wide {
            true => p.note("Or press a button", format_args!("{auto} = autofire")),
            false => p.note("", format_args!("_ = autofire")),
        }
    }
    // Rows behind them, although only half as many lines are above.
    p.first = SCOPE - LINES;
    let y = p.row(LINES, row == SCOPE, "For");
    match all {
        true => p.choice(SCOPE, y, format_args!("all {} games", system.name())),
        false => p.choice(SCOPE, y, format_args!("this game")),
    }
    p.row(LINES + 1, row == RESET, if all { "All as delivered" } else { "All as in other games" });
}

pub(crate) fn view_one(v: &mut View, system: System, layout: &Layout, (all, button): (bool, usize), row: usize) {
    let mut title = crate::Text::<40>::new();
    // Never fails: what doesn't fit is cut off.
    let _ = core::fmt::write(&mut title, format_args!("Button {}", BUTTONS[button].1));
    let Bind { does, auto } = layout.get(system, all, button);
    let mut p = Panel::wide(v, core::str::from_utf8(title.bytes()).unwrap_or(""), DEEP + 1, "A choose  B back", 27);
    p.note(if all { "In all games" } else { "In this game" }, format_args!(""));
    let y = p.row(0, row == 0, "Autofire");
    match auto {
        0 => p.choice(0, y, format_args!("off")),
        _ => p.choice(0, y, format_args!("every {auto} pictures")),
    }
    let now = row_of(system, does);
    for i in (0..).take_while(|i| choice(system, *i).is_some()) {
        let (x, y, _) = p.cell(1 + i, (i / DEEP, COLUMNS), 1 + i % DEEP, row == 1 + i);
        let colour = if now == 1 + i { ACCENT } else if row == 1 + i { WHITE } else { LIGHT };
        _ = match choice(system, i) {
            Some(Choice::Function(f)) => p.v.text(x, y, colour, format_args!("{}", f.title)),
            Some(Choice::Key) if now == 1 + i => p.v.text(x, y, colour, format_args!("{}", Title(system, does))),
            Some(Choice::Key) => p.v.text(x, y, colour, format_args!("Key ...")),
            _ => p.v.text(x, y, colour, format_args!("Nothing")),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_goes_everywhere() {
        // Down through a column, over the two rows, and to the other one by its side.
        let mut row = 0;
        for want in [1, 2, 3, 4, 5, 6, 7, SCOPE, RESET, 0] {
            row = step(row, Button::Down);
            assert_eq!(row, want);
        }
        for want in [RESET, SCOPE, 7, 6] {
            row = step(row, Button::Up);
            assert_eq!(row, want);
        }
        assert_eq!([(6, Button::Right), (14, Button::Right), (14, Button::Left), (8, Button::Up), (15, Button::Down), (SCOPE, Button::Left)].map(|(r, b)| step(r, b)), [14, 6, 6, RESET, SCOPE, SCOPE]);
        for &system in System::ALL.iter().filter(|s| !s.about().functions.is_empty()) {
            let count = system.about().functions.len() + 2;
            assert!(choice(system, count).is_none() && matches!(choice(system, count - 1), Some(Choice::Key)));
            for button in [Button::Up, Button::Down, Button::Left, Button::Right] {
                assert!((0..=count).all(|r| step_choice(system, r, button) <= count));
            }
            // Each can be reached.
            let mut seen = [false; 32];
            let mut wait = std::vec![0];
            while let Some(r) = wait.pop() {
                if !core::mem::replace(&mut seen[r], true) {
                    wait.extend([Button::Up, Button::Down, Button::Left, Button::Right].map(|b| step_choice(system, r, b)));
                }
            }
            assert_eq!(seen.iter().filter(|s| **s).count(), 1 + count, "{}", system.name());
        }
    }

    #[test]
    fn buttons_and_rates() {
        assert_eq!([0, 0x10, 0x3F, 0x40, 0x1010, 0x8000, 0x1_0000].map(meant), [None, None, None, Some(6), Some(12), Some(15), None]);
        assert_eq!([0, 2, 3, 5, 10].map(|r| next_rate(r, true)), [2, 3, 5, 10, 0]);
        assert_eq!([0, 2, 3, 5, 10].map(|r| next_rate(r, false)), [10, 0, 2, 3, 5]);
        // One that a person wrote into the file.
        assert_eq!((next_rate(7, true), next_rate(60, true)), (10, 0));
    }
}
