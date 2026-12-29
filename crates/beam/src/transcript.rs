//! What was typed and answered. Answers stay alive: whoever goes back to one can still use it.

use crate::{Cells, Picture};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Folder,
    File,
    Game,
    Machine,
    Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    /// Below or behind the name, dim: a size, an age.
    pub note: String,
    pub icon: Icon,
    /// Instead of the icon.
    pub picture: Option<Arc<Picture>>,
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

/// A text that is written in its block, or was: only what is in sight of it, so that it is quickly copied and compared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub rows: Vec<Row>,
    /// Columns for the numbers of the lines, 0: without.
    pub numbers: usize,
    /// Below the text: its name, the keys.
    pub status: Vec<Line>,
    /// Row and column; the lines of `status` follow those of `rows`.
    pub cursor: Option<(usize, usize)>,
    /// The keys go there. Otherwise it can be opened again.
    pub open: bool,
    /// It has the whole screen while it is open and has the focus.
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
    /// Side by side, `grid_columns` in a row. `large`: with icons or pictures, otherwise names with notes only.
    Items { items: Vec<Item>, large: bool },
    Slider { name: String, value: i32, min: i32, max: i32 },
    /// Buttons in one row.
    Buttons(Vec<String>),
    /// The guest in its line; its picture comes from the `World` when it is drawn. Once another one was started this is a still.
    Guest { title: String, still: Option<Arc<Picture>>, lines: Vec<Line> },
    Page(Page),
    /// Shared, as it is large.
    Cells(Arc<Cells>),
}

impl Part {
    /// How many things in it can be chosen.
    pub fn choices(&self) -> usize {
        match self {
            Part::Text(_) => 0,
            Part::Items { items, .. } => items.len(),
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

/// `Place::part` of the buttons in `Transcript::actions`; they are in the block of their thing.
pub const ACTIONS: usize = usize::MAX;

/// What can be done with a thing: a row of buttons below it. The focus is always on one of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Actions {
    pub of: Place,
    pub names: Vec<String>,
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
    pub actions: Option<Actions>,
    /// Lines the screen was moved back, 0: the end is in sight.
    pub back: usize,
    /// The system still tells how its start went: no line to type in yet.
    pub starting: bool,
    /// Grows with every change, so that nobody draws the same again.
    pub version: u32,
}

impl Transcript {
    /// The text that has the whole screen just now.
    pub fn whole_page(&self) -> Option<(Place, &Page)> {
        let place = self.focus?;
        match self.blocks.get(place.block)?.parts.get(place.part)? {
            Part::Page(page) if page.open && page.whole => Some((place, page)),
            _ => None,
        }
    }
}

/// Letters of an item's name and note in a grid without pictures, with the space behind it.
pub fn item_width(items: &[Item], columns: usize) -> usize {
    let longest = items.iter().map(|i| i.name.chars().count() + if i.note.is_empty() { 0 } else { 1 + i.note.chars().count() }).max().unwrap_or(0);
    (longest + 2).clamp(1, columns.max(1))
}

/// Letters of an item in a grid with icons or pictures, with the space behind it.
pub fn tile_width(items: &[Item], columns: usize) -> usize {
    // Pictures are larger where there is room for five of them; 13 are three in 40.
    if columns >= 60 && items.iter().any(|i| i.picture.is_some()) { 16 } else { 13 }
}

/// How many items are side by side on a screen of so many columns. The shell moves the focus by it, and the screen draws by it.
pub fn grid_columns(items: &[Item], large: bool, columns: usize) -> usize {
    let width = if large { tile_width(items, columns) } else { item_width(items, columns) };
    (columns / width).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn grids_fit() {
        let item = |name: &str| Item { name: name.into(), note: "12".into(), icon: Icon::File, picture: None };
        let items = vec![item("a"), item("scores.seq")];
        assert_eq!((item_width(&items, 40), grid_columns(&items, false, 40), grid_columns(&items, false, 80)), (15, 2, 5));
        assert_eq!((grid_columns(&items, true, 40), grid_columns(&items, true, 80), grid_columns(&items, false, 3)), (3, 6, 1));
        assert_eq!(grid_columns(&[], false, 40), 20);
        let still = [Item { picture: Some(Arc::new(Picture { width: 0, height: 0, pixels: vec![] })), ..item("a") }];
        assert_eq!((grid_columns(&still, true, 40), grid_columns(&still, true, 80)), (3, 5));
    }
}
