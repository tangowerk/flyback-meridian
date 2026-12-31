//! The page with the games: a list that may have thousands, of which only what is on the screen is looked at. Other long lists
//! are shown by it, too: `Rows`.

use crate::Button;
use crate::view::{ACCENT, DIM, HOVER, LETTER, LIGHT, LINE, MARKED, PANEL, Spot, Text, View, WHITE, scale};
use alloc::borrow::Cow;
use luneo_beam_games::{GameId, Library, State, System};

/// Lower than in other lists, for more games.
const ROW: i32 = 12;
/// Of the lines below the list.
const TEXT: i32 = 10;
/// Wider than this nobody follows a line from the title to its end.
const WIDEST: i32 = 340;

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
    /// The last line and its colour.
    fn hint(&self) -> (u32, &'static str);
}

pub(crate) struct Row<'a> {
    /// In ASCII.
    pub title: Cow<'a, str>,
    pub value: Text<12>,
    /// The value is more than its kind.
    pub strong: bool,
    pub folder: Cow<'a, str>,
}

/// Which one is marked. The list can grow while the page is open, so it is remembered by the game and not by its place.
#[derive(Clone, Copy)]
pub(crate) struct List<Id> {
    mark: Option<Id>,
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

impl<Id> Default for List<Id> {
    fn default() -> Self {
        Self { mark: None, above: 0 }
    }
}

fn rows_in(size: (usize, usize)) -> usize {
    let (sx, sy) = scale(size);
    Layout::new(((size.0 / sx) as i32, (size.1 / sy) as i32)).rows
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
    pub fn choose(&mut self, row: usize, size: (usize, usize), games: &impl Rows<Id = Id>) -> Option<usize> {
        let rows = rows_in(size);
        let place = self.places(games, rows).1 + row;
        self.mark = Some(games.id(place).filter(|_| row < rows)?);
        self.above = row;
        Some(place)
    }

    /// Moves the mark. `held`: the key repeats, and stops at the ends.
    pub fn key(&mut self, button: Button, held: bool, size: (usize, usize), games: &impl Rows<Id = Id>) {
        let Some(last) = games.len().checked_sub(1) else { return };
        let rows = rows_in(size);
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
        let Layout { x, y, width, rows } = Layout::new(v.size());
        let bottom = 24 + rows as i32 * ROW;
        v.fill(x, y, width, bottom + 3 * TEXT + 12, PANEL);
        v.fill(x + 12, y + 18, width - 24, 1, LINE);
        let foot = y + bottom + 5;
        let hint = foot + 2 * TEXT + 5;
        let (place, top) = self.places(games, rows);
        let (name, of) = games.head(place);
        let end = v.text(x + 12, y + 7, ACCENT, format_args!("{name}")) + LETTER;
        let (colour, keys) = games.hint();
        v.text(x + 12, hint, colour, format_args!("{keys}"));
        let Some(marked) = games.row(place) else { return games.nothing(v, x + 12, y + 28) };
        v.text(end, y + 7, LIGHT, format_args!("{of}"));
        v.text_right(x + width - 12, y + 7, LIGHT, format_args!("{}/{}", place + 1, games.len()));
        for (i, row) in (top..top + rows).map_while(|i| Some((i, games.row(i)?))) {
            let (y, marked) = (y + 24 + (i - top) as i32 * ROW, i == place);
            if v.spot(x + 6, y, width - 18, ROW, Spot::Row(i - top)) && !marked {
                v.fill(x + 6, y, width - 18, ROW, HOVER);
            }
            if marked {
                v.fill(x + 6, y, width - 18, ROW, MARKED);
                v.fill(x + 6, y, 3, ROW, ACCENT);
            }
            let letters = (width - 12 - 20) / LETTER;
            let value = core::str::from_utf8(row.value.bytes()).unwrap_or("");
            let (title, dots) = cut(&row.title, letters as usize - value.len() - 1);
            v.text(x + 12, y + 2, if marked { WHITE } else { LIGHT }, format_args!("{title}{dots}"));
            v.text_right(x + width - 20, y + 2, if row.strong { ACCENT } else { DIM }, format_args!("{value}"));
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
        let (first, rest) = wrap(&marked.title, letters);
        v.text(x + 12, foot, WHITE, format_args!("{first}"));
        if rest.is_empty() {
            let (folder, dots) = cut(&marked.folder, letters - 3);
            if !folder.is_empty() {
                v.text(x + 12, foot + TEXT, DIM, format_args!("in {folder}{dots}"));
            }
        } else {
            let (rest, dots) = cut(rest, letters);
            v.text(x + 12, foot + TEXT, WHITE, format_args!("{rest}{dots}"));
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
        Some(Row { title: game.title.into(), value, strong: game.disks > 1, folder: game.folder.into() })
    }

    fn head(&self, i: usize) -> (&'static str, &'static str) {
        ("GAMES", self.get(i).map_or("", |g| g.system.name()))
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
                    let mut end = x + 14 * LETTER;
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

    fn hint(&self) -> (u32, &'static str) {
        match (self.shown(), self.damaged()) {
            _ if self.is_empty() => (DIM, "0 read again  Back"),
            (State::Reading, _) => (ACCENT, "Reading the card..."),
            (_, 1..) => (ACCENT, "Card damaged, some missing"),
            _ if self.is_full() => (ACCENT, "Too many, some left out"),
            _ => (DIM, "OK play  0 read again"),
        }
    }
}

/// What fits, and dots if that isn't all.
pub fn cut(text: &str, letters: usize) -> (&str, &'static str) {
    if text.chars().count() <= letters {
        return (text, "");
    }
    let end = text.char_indices().nth(letters.saturating_sub(2)).map_or(text.len(), |(i, _)| i);
    (text[..end].trim_end(), "..")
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
        assert_eq!((l.marked(library([].into_iter())), l.choose(0, size, library([].into_iter()))), (None, None));
        // A row of the screen, wherever the list is.
        let mut l = List::default();
        l.key(Up, false, size, games);
        assert_eq!((l.choose(1, size, games), l.choose(rows, size, games), l.places(games, rows)), (Some(261 - rows), None, (261 - rows, 260 - rows)));
    }

    #[test]
    fn long_titles() {
        assert_eq!(cut("abcdef", 6), ("abcdef", ""));
        assert_eq!(cut("abc defg", 6), ("abc", ".."));
        assert_eq!(wrap("one two three", 8), ("one two", "three"));
        assert_eq!(wrap("one twothreefour", 8), ("one twot", "hreefour"));
    }
}
