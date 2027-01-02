//! What was typed and answered. Answers stay alive: whoever goes back to one can still use it.

use crate::{Bar, Cells, Point, Status};
use alloc::{string::String, sync::Arc, vec::Vec};
use core::ops::Range;

/// One colour, four brightnesses. Only pictures have colours of their own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ink {
    /// Grounds and what isn't filled yet.
    Shade,
    Dim,
    #[default]
    Normal,
    Bright,
}

/// Ink and text of a piece of a line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub ink: Ink,
    pub text: String,
}

/// Longer ones than the screen is wide are wrapped by the screen.
pub type Line = Vec<Span>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    /// Behind the name, dim: a size, an age.
    pub note: String,
    pub is_folder: bool,
}

/// A line of a text that is written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// 0: the text has ended before.
    pub number: usize,
    /// Only what is in sight of it, without tabs.
    pub line: Line,
    /// Columns that are marked.
    pub marked: Range<usize>,
    /// It goes on to the left, to the right.
    pub cut: (bool, bool),
}

/// A text that is written in its block, as long as it is open: only what is in sight of it, so that it is quickly copied and compared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub rows: Vec<Row>,
    /// Columns for the numbers of the lines, 0: without.
    pub numbers: usize,
    /// Below the text: its name, the keys.
    pub status: Vec<Line>,
    /// Row and column; the lines of `status` follow those of `rows`.
    pub cursor: Option<(usize, usize)>,
    /// It has the whole screen while it has the focus.
    pub whole: bool,
}

impl Page {
    /// Letters in a row on a screen of so many columns: a frame is around them, unless it has the whole screen.
    pub fn width(columns: usize, numbers: usize, whole: bool) -> usize {
        columns.saturating_sub(if whole { 0 } else { 2 } + if numbers > 0 { numbers + 1 } else { 0 }).max(1)
    }
}

/// A part of an answer. Those with something to choose or to move can have the focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(Vec<Line>),
    /// Names with their notes side by side, `grid_columns` in a row.
    Items(Vec<Item>),
    Slider { name: String, value: i32, min: i32, max: i32 },
    /// Buttons in one row.
    Buttons(Vec<String>),
    /// A game or an app that was started, in one line. `lines`: what else there is to say of it.
    Guest { title: String, stands: Stands, lines: Vec<Line> },
    Page(Page),
    /// Shared, as it is large.
    Cells(Arc<Cells>),
}

/// What became of a guest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stands {
    /// It is the one in front.
    #[default]
    Here,
    /// Another one is in front now.
    Open,
    /// It is known from what it was started.
    Ended,
    /// It isn't.
    Gone,
}

impl Stands {
    /// What stands behind its title.
    pub fn words(self) -> &'static str {
        match self {
            Stands::Here => "Enter goes on",
            Stands::Open => "still open, Enter goes on",
            Stands::Ended => "ended, Enter starts it",
            Stands::Gone => "ended",
        }
    }
}

impl Part {
    /// How many things in it can be chosen.
    pub fn choices(&self) -> usize {
        match self {
            Part::Text(_) => 0,
            Part::Items(items) => items.len(),
            Part::Buttons(names) => names.len(),
            Part::Slider { .. } | Part::Guest { .. } | Part::Page(_) | Part::Cells(_) => 1,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Block {
    /// The folder it was typed in, as the prompt showed it.
    pub folder: String,
    /// `None`: nobody typed anything, the system says something by itself.
    pub typed: Option<String>,
    pub parts: Vec<Part>,
    /// Still at work.
    pub busy: bool,
}

/// A thing on the screen: part and choice of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub block: usize,
    pub part: usize,
    pub choice: usize,
}

/// How far a transcript is shown that comes in letter by letter: what follows isn't there yet, nor is the line to type in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    pub block: usize,
    pub part: usize,
    /// Of a text, or an item; and so many letters of it are there. Of other parts nothing is.
    pub line: usize,
    pub letters: usize,
}

/// The same for what fills the screen, or is written in its block: a page or a screen of cells as far as it is there.
#[derive(Clone, Copy, Debug)]
pub struct Coming<'a> {
    pub place: Place,
    /// Instead of the one at that place.
    pub part: &'a Part,
    /// Another one with every change.
    pub number: u32,
}

/// Everything there is to draw. The newest block is the last one, and below it the line that is being typed.
#[derive(Clone, Debug, Default)]
pub struct Transcript {
    pub blocks: Vec<Block>,
    pub folder: String,
    pub typing: String,
    /// In characters.
    pub cursor: usize,
    /// How the line could go on, dim behind the cursor.
    pub hint: String,
    /// `None`: the keys go to the line. The screen keeps what has the focus in sight.
    pub focus: Option<Place>,
    /// What the mouse has marked, from the first to the last place.
    pub marked: Option<(Point, Point)>,
    pub bar: Bar,
    /// Not counted in `version`: it is compared by itself.
    pub status: Status,
    /// Lines the screen was moved back, 0: the end is in sight.
    pub back: usize,
    /// The system still tells how its start went: no line to type in yet.
    pub starting: bool,
    /// Grows with every change, so that nobody draws the same again.
    pub version: u32,
}

/// What the screen shows of a folder before what was typed there. With the status line (`brief`) only its name, as the whole path stands below already.
pub fn shown_folder(folder: &str, brief: bool) -> &str {
    folder.rsplit_once('/').map(|(_, last)| last).filter(|last| brief && !last.is_empty()).unwrap_or(folder)
}

impl Transcript {
    /// See `shown_folder`.
    pub fn prompt<'a>(&self, folder: &'a str) -> &'a str {
        shown_folder(folder, !self.status.folder.is_empty())
    }

    /// A text or another computer has the whole screen: the bar isn't there, unless it is called.
    pub fn is_whole(&self) -> bool {
        let part = self.focus.and_then(|f| self.blocks.get(f.block)?.parts.get(f.part));
        matches!(part, Some(Part::Cells(c)) if c.open && !c.framed) || self.whole_page().is_some()
    }

    /// The screen of a program that is between the bar and the status line, and has the keys.
    pub fn framed(&self) -> Option<(Place, &Cells)> {
        let place = self.focus?;
        match self.blocks.get(place.block)?.parts.get(place.part)? {
            Part::Cells(c) if c.open && c.framed => Some((place, c)),
            _ => None,
        }
    }

    /// The text that has the whole screen just now.
    pub fn whole_page(&self) -> Option<(Place, &Page)> {
        let place = self.focus?;
        match self.blocks.get(place.block)?.parts.get(place.part)? {
            Part::Page(page) if page.whole => Some((place, page)),
            _ => None,
        }
    }
}

/// Letters of an item's name and note in a grid, with the space behind it.
pub fn item_width(items: &[Item], columns: usize) -> usize {
    let longest = items.iter().map(|i| i.name.chars().count() + if i.note.is_empty() { 0 } else { 1 + i.note.chars().count() }).max().unwrap_or(0);
    (longest + 2).clamp(1, columns.max(1))
}

/// How many items are side by side on a screen of so many columns. The shell moves the focus by it, and the screen draws by it.
pub fn grid_columns(items: &[Item], columns: usize) -> usize {
    (columns / item_width(items, columns)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn grids_fit() {
        let item = |name: &str| Item { name: name.into(), note: "12".into(), is_folder: false };
        let items = vec![item("a"), item("scores.seq")];
        assert_eq!((item_width(&items, 40), grid_columns(&items, 40), grid_columns(&items, 80), grid_columns(&items, 3)), (15, 2, 5, 1));
        assert_eq!(grid_columns(&[], 40), 20);
    }
}
