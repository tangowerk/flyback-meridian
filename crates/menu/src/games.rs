//! The page with the games: a list that may have thousands, of which only what is on the screen is looked at.

use crate::Button;
use crate::view::{ACCENT, DIM, LETTER, LIGHT, LINE, MARKED, PANEL, View, WHITE, scale};
use luneo_beam_games::{GameId, Library, State, System};

/// Lower than in other lists, for more games.
const ROW: i32 = 12;
/// Of the lines below the list.
const TEXT: i32 = 10;
/// Wider than this nobody follows a line from the title to its end.
const WIDEST: i32 = 340;

/// Which game is marked. The list can grow while the page is open, so it is remembered by the game and not by its place.
#[derive(Clone, Copy, Default)]
pub(crate) struct List {
    mark: Option<GameId>,
    /// Rows above the mark.
    above: usize,
}

struct Layout {
    x: i32,
    y: i32,
    width: i32,
    rows: usize,
}

impl Layout {
    /// For a screen in large pixels.
    fn new((w, h): (i32, i32)) -> Self {
        let y = h / 12;
        let width = (w - 2 * (w / 15).max(12)).min(WIDEST);
        // Above the list the title, below it two lines about the marked game and one for the keys.
        let rows = (h - 2 * y - 24 - 3 * TEXT - 12) / ROW;
        Self { x: (w - width) / 2, y, width, rows: rows as usize }
    }
}

impl List {
    /// The place of the marked game, and the first one on the screen.
    fn places(&self, games: &Library, rows: usize) -> (usize, usize) {
        let place = self.mark.and_then(|id| games.place(id)).unwrap_or(0);
        let above = self.above.min(rows - 1).min(place);
        (place, (place - above).min(games.len().saturating_sub(rows)))
    }

    pub fn marked(&self, games: &Library) -> Option<GameId> {
        games.get(self.places(games, 1).0).map(|g| g.id)
    }

    /// Moves the mark. `held`: the key repeats, and stops at the ends.
    pub fn key(&mut self, button: Button, held: bool, size: (usize, usize), games: &Library) {
        let Some(last) = games.len().checked_sub(1) else { return };
        let (sx, sy) = scale(size);
        let rows = Layout::new(((size.0 / sx) as i32, (size.1 / sy) as i32)).rows;
        let (place, top) = self.places(games, rows);
        let to = match button {
            Button::Up if place == 0 && !held => last,
            Button::Down if place == last && !held => 0,
            Button::Up => place.saturating_sub(1),
            Button::Down => (place + 1).min(last),
            Button::Left | Button::PageUp => place.saturating_sub(rows),
            Button::Right | Button::PageDown => (place + rows).min(last),
            Button::Letter(letter) => {
                // Again: the next one with it.
                let is = |i: usize| games.get(i).is_some_and(|g| g.title.as_bytes()[..1].eq_ignore_ascii_case(&[letter]));
                if is(place) && is(place + 1) { place + 1 } else { games.letter(letter).min(last) }
            }
            _ => return,
        };
        let top = match button {
            Button::Up | Button::Down => top,
            _ => (top + to).saturating_sub(place),
        };
        self.above = to - top.clamp((to + 1).saturating_sub(rows), to);
        self.mark = games.get(to).map(|g| g.id);
    }

    pub fn view(&self, v: &mut View, games: &Library) {
        let Layout { x, y, width, rows } = Layout::new(v.size());
        let bottom = 24 + rows as i32 * ROW;
        v.fill(x, y, width, bottom + 3 * TEXT + 12, PANEL);
        v.text(x + 12, y + 7, ACCENT, format_args!("GAMES"));
        v.fill(x + 12, y + 18, width - 24, 1, LINE);
        let foot = y + bottom + 5;
        let hint = foot + 2 * TEXT + 5;
        let (place, top) = self.places(games, rows);
        let Some(marked) = games.get(place) else {
            let mut at = y + 28;
            let mut write = |lines: &[&str]| {
                for line in lines {
                    v.text(x + 12, at, WHITE, format_args!("{line}"));
                    at += TEXT;
                }
            };
            match games.state() {
                State::New | State::Reading => write(&["Reading the card..."]),
                State::Failed => write(&["The SD card can't be", "read. It needs a FAT", "file system in its", "first partition."]),
                State::Ready => {
                    write(&["No games yet. Put them", "on the SD card, in", ""]);
                    for system in System::ALL {
                        v.text(x + 12, at, ACCENT, format_args!("  games/{}", system.folder()));
                        let mut end = x + 12 + 14 * LETTER;
                        for ending in system.endings() {
                            end = v.text(end, at, DIM, format_args!("{}", ending.name)) + LETTER;
                        }
                        at += TEXT;
                    }
                    v.text(x + 12, at + TEXT, WHITE, format_args!("Folders in it are fine."));
                }
            }
            v.text(x + 12, hint, DIM, format_args!("0 read again  Back"));
            return;
        };
        let end = v.text(x + 12, y + 7, ACCENT, format_args!("GAMES")) + LETTER;
        v.text(end, y + 7, LIGHT, format_args!("{}", marked.system.name()));
        v.text_right(x + width - 12, y + 7, LIGHT, format_args!("{}/{}", place + 1, games.len()));
        for (i, game) in (top..top + rows).map_while(|i| Some((i, games.get(i)?))) {
            let (y, marked) = (y + 24 + (i - top) as i32 * ROW, i == place);
            if marked {
                v.fill(x + 6, y, width - 18, ROW, MARKED);
                v.fill(x + 6, y, 3, ROW, ACCENT);
            }
            let letters = (width - 12 - 20) / LETTER;
            let value = if game.disks > 1 { 6 + game.disks.ilog10() as i32 + 1 } else { 3 };
            let (title, dots) = cut(game.title, (letters - value - 1) as usize);
            v.text(x + 12, y + 2, if marked { WHITE } else { LIGHT }, format_args!("{title}{dots}"));
            match game.disks {
                1 => v.text_right(x + width - 20, y + 2, DIM, format_args!("{}", game.kind.name())),
                n => v.text_right(x + width - 20, y + 2, ACCENT, format_args!("{n} disks")),
            }
        }
        if games.len() > rows {
            // Where this part of the list is.
            let track = rows as i32 * ROW;
            let height = (track * rows as i32 / games.len() as i32).max(8);
            let at = ((track - height) as usize * top / (games.len() - rows)) as i32;
            v.fill(x + width - 9, y + 24, 3, track, LINE & 0x60FF_FFFF);
            v.fill(x + width - 9, y + 24 + at, 3, height, ACCENT);
        }
        // The whole title, as a long one is cut off in the list, and the folder if there is room.
        let letters = ((width - 24) / LETTER) as usize;
        v.fill(x + 12, foot - 4, width - 24, 1, LINE);
        let (first, rest) = wrap(marked.title, letters);
        v.text(x + 12, foot, WHITE, format_args!("{first}"));
        if rest.is_empty() {
            let (folder, dots) = cut(marked.folder, letters - 3);
            if !folder.is_empty() {
                v.text(x + 12, foot + TEXT, DIM, format_args!("in {folder}{dots}"));
            }
        } else {
            let (rest, dots) = cut(rest, letters);
            v.text(x + 12, foot + TEXT, WHITE, format_args!("{rest}{dots}"));
        }
        match (games.state(), games.damaged()) {
            (State::Reading, _) => _ = v.text(x + 12, hint, ACCENT, format_args!("Reading the card...")),
            (_, 1..) => _ = v.text(x + 12, hint, ACCENT, format_args!("Card damaged, some missing")),
            _ if games.is_full() => _ = v.text(x + 12, hint, ACCENT, format_args!("Too many, some left out")),
            _ => _ = v.text(x + 12, hint, DIM, format_args!("OK play  0 read again")),
        }
    }
}

/// What fits, and dots if that isn't all.
fn cut(text: &str, letters: usize) -> (&str, &str) {
    match text.get(..letters.saturating_sub(2)) {
        Some(start) if text.len() > letters => (start.trim_end(), ".."),
        _ => (text, ""),
    }
}

/// Breaks at a space, if there is one in the second half of the line.
fn wrap(text: &str, letters: usize) -> (&str, &str) {
    if text.len() <= letters {
        return (text, "");
    }
    let at = text.get(..=letters).and_then(|t| t.rfind(' ')).filter(|&i| i > letters / 2).unwrap_or(letters);
    let (first, rest) = text.split_at_checked(at).unwrap_or((text, ""));
    (first, rest.trim_start())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Lives as long as the test program: it is too large for the stack.
    pub fn library<'a>(names: impl Iterator<Item = &'a str>) -> &'static Library {
        let l = std::thread::Builder::new().stack_size(64 << 20).spawn(|| Box::leak(Box::new(Library::new()))).unwrap().join().unwrap();
        l.fill(names);
        l
    }

    #[test]
    fn the_mark_moves_by_rows_pages_and_letters() {
        let names: Vec<_> = (0..260).map(|i| format!("{}{:02}.prg", (b'a' + (i / 10) as u8) as char, i % 10)).collect();
        let (games, size) = (library(names.iter().map(String::as_str)), (720, 480));
        let rows = Layout::new((360, 240)).rows;
        let mut l = List::default();
        let mut go = |button, held| {
            l.key(button, held, size, games);
            let (place, top) = l.places(games, rows);
            assert!((top..top + rows).contains(&place) && top + rows <= 260, "{top} {place}");
            (place, top)
        };
        use Button::*;
        assert_eq!(go(Up, true), (0, 0));
        assert_eq!(go(Up, false), (259, 260 - rows));
        assert_eq!(go(Down, true), (259, 260 - rows));
        assert_eq!(go(Up, false), (258, 260 - rows));
        assert_eq!((go(Down, false).0, go(Down, false)), (259, (0, 0)));
        (0..rows).for_each(|_| _ = go(Down, false));
        assert_eq!(go(Up, false), (rows - 1, 1));
        assert_eq!(go(Right, false), (2 * rows - 1, rows + 1));
        assert_eq!(go(PageUp, false), (rows - 1, 1));
        assert_eq!(go(Left, false), (0, 0));
        assert_eq!((go(Letter(b'C'), false).0, go(Letter(b'C'), false).0, go(Letter(b'z'), false).0), (20, 21, 250));
        (0..9).for_each(|_| _ = go(Letter(b'z'), false));
        assert_eq!(go(Letter(b'z'), false).0, 250);
        let mut l = List::default();
        l.key(Down, false, size, library([].into_iter()));
        assert_eq!(l.marked(library([].into_iter())), None);
    }

    #[test]
    fn long_titles() {
        assert_eq!(cut("abcdef", 6), ("abcdef", ""));
        assert_eq!(cut("abc defg", 6), ("abc", ".."));
        assert_eq!(wrap("one two three", 8), ("one two", "three"));
        assert_eq!(wrap("one twothreefour", 8), ("one twot", "hreefour"));
    }
}
