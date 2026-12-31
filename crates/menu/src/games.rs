//! The page with the games: a list that may have thousands, of which only what is on the screen is looked at. Other long lists
//! are shown by it, too: `Rows`.

use crate::Button;
use crate::icons;
use crate::menu::lines;
use crate::column::{ASIDE, Form, ROWS, Rail};
use crate::view::{ACCENT, DARK, DIM, LETTER, LIGHT, Spot, Text, View, WHITE};
use alloc::borrow::Cow;
use luneo_beam_games::{GameId, Library, State, System};

/// Of the lines that say why a list is empty.
const TEXT: i32 = 10;

/// What such a page shows.
pub(crate) trait Rows {
    /// Names one of them, also when it is at another place.
    type Id: Copy;

    fn len(&self) -> usize;
    fn id(&self, i: usize) -> Option<Self::Id>;
    fn place(&self, id: Self::Id) -> Option<usize>;

    /// Marked as long as nobody has moved the mark.
    fn begin(&self) -> usize {
        0
    }

    /// Where this letter leads from there.
    fn letter(&self, letter: u8, from: usize) -> usize;
    fn row(&self, i: usize) -> Option<Row<'_>>;
    /// Over the list, with the mark on this one.
    fn head(&self, i: usize) -> (&'static str, &'static str);
    /// Why the list is empty.
    fn nothing(&self, v: &mut View, x: i32, y: i32);
    /// The last line: what the buttons do, or (true) something to know.
    fn hint(&self) -> (bool, &'static str);
}

pub(crate) struct Row<'a> {
    /// In ASCII.
    pub title: Cow<'a, str>,
    pub value: Text<12>,
    /// The value is more than its kind.
    pub strong: bool,
    pub folder: Cow<'a, str>,
    /// What it is for.
    pub system: &'static str,
    /// It is read, not played: a book stands for that.
    pub is_text: bool,
}

/// Which one is marked. The list can grow while the page is open, so it is remembered by the game and not by its place.
#[derive(Clone, Copy)]
pub(crate) struct List<Id> {
    mark: Option<Id>,
    /// Rows above the mark.
    above: usize,
}

impl<Id> Default for List<Id> {
    fn default() -> Self {
        Self { mark: None, above: 0 }
    }
}

impl<Id: Copy> List<Id> {
    /// The place of the marked one, and the first one on the screen.
    fn places(&self, games: &impl Rows<Id = Id>, rows: usize) -> (usize, usize) {
        let (place, above) = self.mark.and_then(|id| games.place(id)).map_or((games.begin(), rows / 2), |place| (place, self.above));
        let above = above.min(rows - 1).min(place);
        (place, (place - above).min(games.len().saturating_sub(rows)))
    }

    pub fn marked(&self, games: &impl Rows<Id = Id>) -> Option<usize> {
        Some(self.places(games, 1).0).filter(|i| *i < games.len())
    }

    /// Marks the one in this row of the screen, from 0.
    pub fn choose(&mut self, row: usize, games: &impl Rows<Id = Id>) -> Option<usize> {
        let place = self.places(games, ROWS).1 + row;
        self.mark = Some(games.id(place).filter(|_| row < ROWS)?);
        self.above = row;
        Some(place)
    }

    /// Moves the mark. `held`: the key repeats, and stops at the ends.
    pub fn key(&mut self, button: Button, held: bool, games: &impl Rows<Id = Id>) {
        let Some(last) = games.len().checked_sub(1) else { return };
        let rows = ROWS;
        let (place, top) = self.places(games, rows);
        let to = match button {
            Button::Up if place == 0 && !held => last,
            Button::Down if place == last && !held => 0,
            Button::Up => place.saturating_sub(1),
            Button::Down => (place + 1).min(last),
            Button::Left | Button::PageUp => place.saturating_sub(rows),
            Button::Right | Button::PageDown => (place + rows).min(last),
            Button::Letter(letter) => games.letter(letter, place).min(last),
            _ => return,
        };
        let top = match button {
            Button::Up | Button::Down => top,
            _ => (top + to).saturating_sub(place),
        };
        self.above = to - top.clamp((to + 1).saturating_sub(rows), to);
        self.mark = games.id(to);
    }

    pub fn view(&self, v: &mut View, games: &impl Rows<Id = Id>) {
        // Why it is empty takes longer lines.
        let f = Form::new(v, (games.len() == 0).then_some(300));
        let (place, top) = self.places(games, ROWS);
        let (name, of) = games.head(place);
        f.draw(v, v.rail.unwrap_or(Rail { section: luneo_beam_home::Section::Apps, program: false, has_keys: false, is_live: false }), name, DARK);
        let (is_news, keys) = games.hint();
        if is_news {
            v.text(f.text(), f.hint + 2, ACCENT, format_args!("{keys}"));
        } else {
            v.hints(f.text(), f.hint, keys);
        }
        let Some(marked) = games.row(place) else { return games.nothing(v, f.text(), f.rows) };
        f.below(v, of, format_args!("{}/{}", place + 1, games.len()));
        let (left, width) = f.across();
        for (i, row) in (top..top + ROWS).map_while(|i| Some((i, games.row(i)?))) {
            let (y, is_marked) = (f.rows + (i - top) as i32 * f.row, i == place);
            let is_hot = v.spot(left, y, width, f.row, Spot::Row(i - top));
            f.mark(v, (left, y, width), f.row, is_marked, is_hot);
            let y = y + (f.row - LETTER) / 2;
            let value = row.value.as_str();
            // What it is is told at the side, where there is room; only what has to be known here is in the list, too.
            let value = if f.aside.is_none() || row.strong && row.title.len() + value.len() < f.letters() { value } else { "" };
            let taken = if row.is_text { 2 } else if value.is_empty() { 0 } else { value.len() + 1 };
            let (title, dots) = cut(&row.title, f.letters() - taken);
            v.text(f.text(), y, if is_marked { WHITE } else { LIGHT }, format_args!("{title}{dots}"));
            if row.is_text {
                v.icon(f.right() - 10, y - 1, if is_marked { ACCENT } else { DIM }, &icons::BOOK);
            } else {
                v.text_right(f.right(), y, if row.strong { ACCENT } else { DIM }, format_args!("{value}"));
            }
        }
        f.track(v, top, ROWS, games.len());
        let Some(x) = f.aside else { return };
        let mut y = f.rows + 1;
        for (i, line) in lines(&marked.title, ASIDE).take(9).enumerate() {
            v.text(x, y, WHITE, format_args!("{}", if i == 8 { "..." } else { line }));
            y += TEXT;
        }
        for (words, colour) in [(marked.value.as_str(), LIGHT), (marked.system, LIGHT), (&marked.folder, DIM)] {
            if !words.is_empty() {
                let (words, dots) = cut(words, ASIDE);
                v.text(x, y + 6, colour, format_args!("{words}{dots}"));
                y += TEXT + 2;
            }
        }
    }
}

impl Rows for Library {
    type Id = GameId;

    fn len(&self) -> usize {
        self.len()
    }

    fn id(&self, i: usize) -> Option<GameId> {
        self.get(i).map(|g| g.id)
    }

    fn place(&self, id: GameId) -> Option<usize> {
        self.place(id)
    }

    fn letter(&self, letter: u8, from: usize) -> usize {
        // Again: the next one with it.
        let is = |i: usize| self.get(i).is_some_and(|g| g.title.as_bytes()[..1].eq_ignore_ascii_case(&[letter]));
        if is(from) && is(from + 1) { from + 1 } else { self.letter(letter) }
    }

    fn row(&self, i: usize) -> Option<Row<'_>> {
        let game = self.get(i)?;
        let mut value = Text::new();
        // Never fails: what doesn't fit is cut off.
        let _ = match game.disks {
            1 => core::fmt::write(&mut value, format_args!("{}", game.kind.name())),
            n => core::fmt::write(&mut value, format_args!("{n} disks")),
        };
        Some(Row { title: game.title.into(), value, strong: game.disks > 1, folder: game.folder.into(), system: game.system.name(), is_text: game.system.is_text() })
    }

    fn head(&self, i: usize) -> (&'static str, &'static str) {
        (luneo_beam_home::Sheet::Games.title(), self.get(i).map_or("", |g| g.system.name()))
    }

    fn nothing(&self, v: &mut View, x: i32, mut y: i32) {
        let mut write = |lines: &[&str]| {
            for line in lines {
                v.text(x, y, WHITE, format_args!("{line}"));
                y += TEXT;
            }
        };
        match self.shown() {
            State::New | State::Reading => write(&["Reading the card..."]),
            State::Failed => write(&["The SD card can't be", "read. It needs a FAT", "file system in its", "first partition."]),
            State::Ready => {
                write(&["No games yet. Put them", "on the SD card, in", ""]);
                for system in System::ALL.iter().filter(|s| !s.about().app) {
                    v.text(x, y, ACCENT, format_args!("  games/{}", system.folder()));
                    let mut end = x + 15 * LETTER;
                    // The usual ones: more have no room on a small screen, and the README there has them all.
                    for ending in system.endings().iter().take(3) {
                        end = v.text(end, y, DIM, format_args!("{}", ending.name)) + LETTER;
                    }
                    y += TEXT;
                }
                v.text(x, y + TEXT, WHITE, format_args!("Folders in it are fine."));
            }
        }
    }

    fn hint(&self) -> (bool, &'static str) {
        match (self.shown(), self.damaged()) {
            _ if self.is_empty() => (false, "0 again  B back"),
            (State::Reading, _) => (true, "Reading the card..."),
            (_, 1..) => (true, "Card is damaged"),
            _ if self.is_full() => (true, "Too many for a list"),
            _ => (false, "A play  B back  0 new"),
        }
    }
}

/// What fits, and dots if that isn't all.
pub(crate) fn cut(text: &str, letters: usize) -> (&str, &'static str) {
    if text.chars().count() <= letters {
        return (text, "");
    }
    let end = text.char_indices().nth(letters.saturating_sub(2)).map_or(text.len(), |(i, _)| i);
    (text[..end].trim_end(), "..")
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
        let games = library(names.iter().map(String::as_str));
        let rows = ROWS;
        let mut l = List::default();
        let mut go = |button, held| {
            l.key(button, held, games);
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
        l.key(Down, false, library([].into_iter()));
        assert_eq!((l.marked(library([].into_iter())), l.choose(0, library([].into_iter()))), (None, None));
        // A row of the screen, wherever the list is.
        let mut l = List::default();
        l.key(Up, false, games);
        assert_eq!((l.choose(1, games), l.choose(rows, games), l.places(games, rows)), (Some(261 - rows), None, (261 - rows, 260 - rows)));
    }

    #[test]
    fn long_titles() {
        assert_eq!(cut("abcdef", 6), ("abcdef", ""));
        assert_eq!(cut("abc defg", 6), ("abc", ".."));
    }
}
