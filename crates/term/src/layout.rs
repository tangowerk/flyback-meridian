//! Puts the parts of a transcript on the screen. The same code measures: with nothing in sight it only counts lines.

use crate::frame::{Bar, Element, Frame, Grid, Kind, Spot, is_whole};
use crate::{Faces, GROUND, Geometry, HOVER, colour, font, icons};
use alloc::{string::String, sync::Arc, vec::Vec};
use core::ops::Range;
use luneo_beam_home::{ACTIONS, Actions, Block, Cells, Icon, Ink, Item, Letters, Line, Page, Part, Picture, Place, Transcript, grid_columns, item_width, tile_width};

/// The guest's picture and a number that changes with it.
pub type Live<'a> = Option<(&'a Arc<Picture>, u32)>;

const FROM_WIDE: usize = 60;
/// Columns and rows of a screen that is drawn at all.
const MOST_CELLS: usize = 500;

pub struct Pen<'a> {
    pub g: &'a Geometry,
    pub frame: &'a mut Frame,
    /// A number for each picture, see `Screen`.
    pub known: &'a mut Vec<(Arc<Picture>, u64)>,
    pub numbers: &'a mut u64,
    pub live: Live<'a>,
    pub faces: &'a Faces,
    /// What blinks is there just now.
    pub lit: bool,
    /// Lines that are drawn: none when measuring.
    pub sight: Range<i32>,
    pub focus: Option<Place>,
    /// The row of buttons below a thing.
    pub actions: Option<&'a Actions>,
    /// What the pointer is on.
    pub hover: Option<Place>,
    /// Drawing on the ground of a question.
    pub asks: bool,
    /// Where the focus is.
    pub found: Option<Range<i32>>,
}

/// A letter and its colour.
type Letter = (u8, u32);

fn letters<'a>(text: &'a str, ink: Ink) -> impl Iterator<Item = Letter> + 'a {
    text.chars().map(move |c| (font::index(c), colour(ink)))
}

/// Ends of a line that begins at `from`: of what is shown and where the next one begins. With `words` it ends at a space, if there is one.
fn wrap(text: &[Letter], from: usize, width: usize, words: bool) -> (usize, usize) {
    let end = from.saturating_add(width.max(1));
    if end >= text.len() {
        return (text.len(), text.len());
    }
    if words {
        // The space right behind the line counts, too.
        if let Some(at) = text[from + 1..=end].iter().rposition(|l| l.0 == font::SPACE) {
            return (from + 1 + at, from + 2 + at);
        }
    }
    (end, end)
}

/// Cut off with an ellipsis if it is longer.
fn cut(text: &mut Vec<Letter>, width: usize) {
    if text.len() > width {
        text.truncate(width);
        if let Some(last) = text.last_mut() {
            last.0 = font::index('…');
        }
    }
}

fn is_short(line: &Line, width: usize) -> bool {
    line.iter().map(|span| span.text.len()).sum::<usize>() <= width || line.iter().map(|span| span.text.chars().count()).sum::<usize>() <= width
}

impl Pen<'_> {
    fn px(&self, columns: usize) -> i32 {
        (columns * self.g.cell) as i32
    }

    fn left(&self) -> i32 {
        self.g.left as i32
    }

    /// So many dots high.
    fn dots(&self, n: usize) -> i32 {
        (n * self.g.dot) as i32
    }

    fn pitch(&self) -> i32 {
        self.g.pitch as i32
    }

    fn sees(&self, y: i32, height: i32) -> bool {
        y < self.sight.end && y + height > self.sight.start
    }

    fn push(&mut self, x: i32, y: i32, width: i32, height: i32, colour: u32, kind: Kind) {
        if self.sees(y, height) {
            self.frame.elements.push(Element { x, y, width, height, colour, kind });
        }
    }

    fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, colour: u32) {
        self.push(x, y, width, height, colour, Kind::Fill);
    }

    /// Four lines around the inside of a rectangle.
    fn border(&mut self, x: i32, y: i32, width: i32, height: i32, colour: u32) {
        let (side, edge) = (self.g.icon() as i32, self.dots(1));
        self.fill(x, y, width, edge, colour);
        self.fill(x, y + height - edge, width, edge, colour);
        self.fill(x, y + edge, side, height - 2 * edge, colour);
        self.fill(x + width - side, y + edge, side, height - 2 * edge, colour);
    }

    /// Of one line; a line that isn't whole on the screen is left out.
    fn write(&mut self, x: i32, y: i32, text: &[Letter]) {
        let height = self.dots(font::DOTS);
        if !self.sees(y, height) || y < self.sight.start || y + height > self.sight.end {
            return;
        }
        let mut column = 0;
        for piece in text.chunk_by(|a, b| a.1 == b.1) {
            if piece.iter().any(|l| l.0 != font::SPACE) {
                let start = self.frame.letters.len();
                self.frame.letters.extend(piece.iter().map(|l| l.0));
                self.push(x + self.px(column), y, self.px(piece.len()), height, piece[0].1, Kind::Letters { start, len: piece.len() });
            }
            column += piece.len();
        }
    }

    /// Returns how many lines it took, at least one.
    fn flow(&mut self, x: i32, y: i32, width: usize, words: bool, text: &[Letter]) -> i32 {
        let (mut from, mut row) = (0, 0);
        loop {
            let (end, next) = wrap(text, from, width, words);
            self.write(x, y + row * self.pitch(), &text[from..end]);
            row += 1;
            from = next;
            if from >= text.len() {
                return row;
            }
        }
    }

    /// Returns its height.
    fn lines(&mut self, x: i32, y: i32, width: usize, lines: &[Line]) -> i32 {
        let mut at = y;
        for line in lines {
            // Most are short, and most aren't in sight: then there is nothing to do.
            if !(is_short(line, width) && !self.sees(at, self.pitch())) {
                let text: Vec<Letter> = line.iter().flat_map(|span| letters(&span.text, span.ink)).collect();
                at += (self.flow(x, at, width, true, &text) - 1) * self.pitch();
            }
            at += self.pitch();
        }
        at - y
    }

    /// Something that can be chosen. Returns whether it has the focus.
    fn spot(&mut self, x: i32, y: i32, width: i32, height: i32, place: Place, bar: Option<Bar>) -> bool {
        if self.sees(y, height) {
            self.frame.spots.push(Spot { x, y, width, height, place, bar, grid: None });
        }
        // Of a row of buttons and its thing both are to be seen, if there is room.
        let focused = self.focus == Some(place) || self.actions.is_some_and(|a| a.of == place);
        if focused {
            let both = self.found.take().map(|f| f.start.min(y)..f.end.max(y + height)).filter(|f| f.end - f.start <= self.g.view() as i32);
            self.found = Some(both.unwrap_or(y..y + height));
        } else if self.hover == Some(place) {
            self.fill(x, y, width, height, if self.asks { GROUND } else { HOVER });
        }
        focused
    }

    /// The row of buttons, if it belongs below this thing. Returns its height.
    fn row_below(&mut self, thing: impl FnOnce(Place) -> bool, y: i32) -> i32 {
        match self.actions {
            Some(a) if thing(a.of) => self.buttons(Place { part: ACTIONS, choice: 0, ..a.of }, &a.names, y),
            _ => 0,
        }
    }

    /// The ground and the frame of what has the focus.
    fn focus_box(&mut self, x: i32, y: i32, width: i32, height: i32) {
        self.fill(x, y, width, height, colour(Ink::Shade));
        self.border(x, y, width, height, colour(Ink::Normal));
    }

    fn picture(&mut self, x: i32, y: i32, width: i32, height: i32, picture: Option<(&Arc<Picture>, Option<u32>)>) {
        if !self.sees(y, height) {
            return;
        }
        let picture = picture.filter(|(p, _)| is_whole(p));
        let number = picture.map_or(0, |(picture, frame)| {
            let known = self.known.iter().find(|(p, _)| Arc::ptr_eq(p, picture)).map(|k| k.1);
            let number = known.unwrap_or_else(|| {
                *self.numbers += 1;
                self.known.push((picture.clone(), *self.numbers));
                *self.numbers
            });
            // The same place in memory with another number is another picture.
            frame.map_or(number, |f| crate::frame::mix(number, f as u64 + 1))
        });
        self.frame.pictures.push((picture.map(|p| p.0.clone()), number));
        self.push(x, y, width, height, colour(Ink::Shade), Kind::Picture(self.frame.pictures.len() - 1));
    }

    /// Returns the block's height.
    pub fn block(&mut self, n: usize, block: &Block, y: i32) -> i32 {
        let mut at = y;
        if let Some(typed) = &block.typed {
            let text: Vec<Letter> = prompt(&block.folder).chain(letters(typed, Ink::Bright)).collect();
            at += self.flow(self.left(), at, self.g.columns, false, &text) * self.pitch();
        }
        // The names of several sliders are one column.
        let names = || block.parts.iter().filter_map(|p| match p {
            Part::Slider { name, .. } => Some(name),
            _ => None,
        });
        let alone = names().count() == 1 && names().next().map(String::as_str) == block.typed.as_deref().map(str::trim);
        let named = if alone { 0 } else { names().map(|n| n.chars().count() + 2).max().unwrap_or(0).min(self.g.columns / 3) };
        let mut skip = false;
        for (part, p) in block.parts.iter().enumerate() {
            if core::mem::take(&mut skip) {
                continue;
            }
            let place = Place { block: n, part, choice: 0 };
            at += match p {
                Part::Text(lines) => {
                    // A short question and its answers are one thing.
                    let answers = block.parts.get(part + 1).and_then(|next| match (next, &lines[..]) {
                        (Part::Buttons(names), [question]) => self.question(Place { part: part + 1, ..place }, question, names, at),
                        _ => None,
                    });
                    skip = answers.is_some();
                    match answers {
                        Some(height) => height,
                        None => self.lines(self.left(), at, self.g.columns, lines),
                    }
                }
                Part::Items { items, large: false } => self.names(place, items, at),
                Part::Items { items, large: true } => self.tiles(place, items, at),
                Part::Slider { name, value, min, max } => self.slider(place, named, name, *value, (*min, *max), at),
                Part::Buttons(names) => self.buttons(place, names, at),
                Part::Guest { title, still, lines } => self.guest(place, title, still.as_ref(), lines, at),
                Part::Page(page) => self.page(place, page, at),
                Part::Cells(cells) => self.cells(place, cells, at),
            };
            // In a grid it is below its row.
            if !matches!(p, Part::Items { .. }) {
                at += self.row_below(|of| (of.block, of.part) == (n, part), at);
            }
        }
        if block.busy {
            if self.sees(at, self.pitch()) {
                self.frame.busy.push((self.left(), at));
            }
            at += self.pitch();
        }
        at - y
    }

    fn names(&mut self, place: Place, items: &[Item], y: i32) -> i32 {
        let columns = grid_columns(items, false, self.g.columns);
        // The space between two isn't part of either.
        let width = item_width(items, self.g.columns);
        let room = width.saturating_sub(2).max(1);
        let mut below = 0;
        for (i, item) in items.iter().enumerate() {
            if i > 0 && i % columns == 0 {
                below += self.row_below(|of| is_in(of, place, i - columns..i), y + (i / columns) as i32 * self.pitch() + below);
            }
            let (x, y) = (self.left() + self.px(i % columns * width), y + (i / columns) as i32 * self.pitch() + below);
            let above = (self.pitch() - self.dots(font::DOTS)) / 2;
            let focused = self.spot(x - self.g.icon() as i32, y - above, self.px(room) + 2 * self.g.icon() as i32, self.pitch(), Place { choice: i, ..place }, None);
            if !self.sees(y, self.pitch()) {
                continue;
            }
            let (ink, note) = if focused { (GROUND, GROUND) } else { (colour(if item.icon == Icon::Folder { Ink::Bright } else { Ink::Normal }), colour(Ink::Dim)) };
            if focused {
                self.fill(x - self.g.icon() as i32, y - above, self.px(room) + 2 * self.g.icon() as i32, self.pitch(), colour(Ink::Normal));
            }
            let mut text: Vec<Letter> = item.name.chars().map(|c| (font::index(c), ink)).collect();
            if !item.note.is_empty() {
                let notes: Vec<Letter> = item.note.chars().map(|c| (font::index(c), note)).collect();
                let gap = room.saturating_sub(text.len() + notes.len()).max(1);
                text.extend(core::iter::repeat_n((font::SPACE, note), gap));
                text.extend(notes);
            }
            cut(&mut text, room);
            self.write(x, y, &text);
        }
        let height = items.len().div_ceil(columns) as i32 * self.pitch() + below;
        let last = items.len().saturating_sub(1) / columns * columns;
        height + self.row_below(|of| is_in(of, place, last..items.len()), y + height)
    }

    fn tiles(&mut self, place: Place, items: &[Item], y: i32) -> i32 {
        let columns = grid_columns(items, true, self.g.columns);
        let pictures = items.iter().any(|i| i.picture.is_some());
        // As in `grid_columns`; one column stays free between two.
        let width = tile_width(items, self.g.columns).min(self.g.columns.max(4));
        let (outer, inner) = (width - 1, width - 3 + !pictures as usize);
        let picture = self.px(width - 3);
        let above = self.dots(3);
        let image = if pictures { (self.g.lines(picture as usize) as i32).min(self.g.view() as i32) } else { self.dots(icons::SIZE) };
        let small = self.dots(9).min(self.pitch());
        let mut at = y + self.dots(2);
        for (row, items) in items.chunks(columns).enumerate() {
            let names: Vec<(Vec<Letter>, usize)> = items
                .iter()
                .map(|item| {
                    let mut text: Vec<Letter> = letters(&item.name, Ink::Normal).collect();
                    let (_, next) = wrap(&text, 0, inner, true);
                    let mut second = text.split_off(next);
                    cut(&mut second, inner);
                    text.extend(second);
                    (text, next)
                })
                .collect();
            let lines = if names.iter().any(|(text, next)| text.len() > *next) { 2 } else { 1 };
            let noted = items.iter().any(|i| !i.note.is_empty()) as i32;
            let height = above + image + self.dots(3) + (lines + noted) * small + self.dots(1);
            for (i, (item, (mut text, next))) in items.iter().zip(names).enumerate() {
                let x = self.left() + self.px(i * width);
                let focused = self.spot(x, at, self.px(outer), height, Place { choice: row * columns + i, ..place }, None);
                if !self.sees(at, height) {
                    continue;
                }
                if focused {
                    self.focus_box(x, at, self.px(outer), height);
                    text.iter_mut().for_each(|l| l.1 = colour(Ink::Bright));
                }
                let line = colour(if focused { Ink::Normal } else { Ink::Dim });
                if let Some(p) = &item.picture {
                    let (side, edge) = (self.g.icon() as i32, self.dots(1));
                    let x = x + self.px(1);
                    self.picture(x, at + above, picture, image, Some((p, None)));
                    self.border(x - side, at + above - edge, picture + 2 * side, image + 2 * edge, line);
                } else {
                    let across = self.g.icon();
                    let size = (icons::SIZE * across) as i32;
                    let (x, y) = (x + (self.px(outer) - size) / 2, at + above + (image - self.dots(icons::SIZE)) / 2);
                    self.push(x, y, size, self.dots(icons::SIZE), line, Kind::Art { art: icons::icon(item.icon), across });
                }
                // Below a picture from its left, below an icon in the middle.
                let start = |pen: &Self, len: usize| if pictures { x + pen.px(1) } else { x + (pen.px(outer) - pen.px(len)) / 2 };
                let mut y = at + above + image + self.dots(3);
                let first = text[..next].iter().rposition(|l| l.0 != font::SPACE).map_or(0, |n| n + 1);
                self.write(start(self, first), y, &text[..first]);
                y += small;
                if text.len() > next {
                    self.write(start(self, text.len() - next), y, &text[next..]);
                    y += small;
                }
                let mut note: Vec<Letter> = letters(&item.note, if focused { Ink::Normal } else { Ink::Dim }).collect();
                cut(&mut note, inner);
                self.write(start(self, note.len()), y, &note);
            }
            at += height + self.dots(2);
            at += self.row_below(|of| is_in(of, place, row * columns..row * columns + items.len()), at);
        }
        at + self.dots(2) - y
    }

    fn slider(&mut self, place: Place, named: usize, name: &str, value: i32, (min, max): (i32, i32), y: i32) -> i32 {
        let height = self.dots(16);
        let mut number = String::new();
        // Never fails.
        let _ = core::fmt::write(&mut number, format_args!("{value}"));
        let digits = [value, min, max].map(|v| v.unsigned_abs().checked_ilog10().unwrap_or(0) as usize + 1 + (v < 0) as usize).into_iter().max().unwrap_or(1);
        let x = self.left();
        let columns = self.g.columns.saturating_sub(named + digits + 2).clamp(1, 30);
        let bar = Bar { x: x + self.px(named), width: self.px(columns), min, max };
        // Half a letter more on both sides.
        let half = self.px(1) / 2;
        let whole = self.px(named + columns + 2 + digits);
        let focused = self.spot(x - half, y, whole + 2 * half, height, place, Some(bar));
        if self.sees(y, height) {
            if focused {
                self.focus_box(x - half, y, whole + 2 * half, height);
            }
            let mut name: Vec<Letter> = letters(name, if focused { Ink::Bright } else { Ink::Normal }).collect();
            cut(&mut name, named.saturating_sub(1));
            self.write(x, y + self.dots(4), &name);
            let along = bar.along(value);
            // What isn't filled yet must be seen on the ground of the focus, too.
            self.fill(bar.x, y + self.dots(5), bar.width, self.dots(6), if focused { GROUND } else { colour(Ink::Shade) });
            self.fill(bar.x, y + self.dots(5), along, self.dots(6), colour(Ink::Normal));
            let handle = self.px(1);
            self.fill(bar.x + along.min(bar.width - handle).max(0), y + self.dots(2), handle, self.dots(12), colour(Ink::Bright));
            let number: Vec<Letter> = letters(&number, if focused { Ink::Bright } else { Ink::Normal }).collect();
            self.write(bar.x + bar.width + self.px(2), y + self.dots(4), &number);
        }
        height
    }

    /// Columns of a button.
    fn button_width(&self, name: &str) -> usize {
        name.chars().count().saturating_add(4).min(self.g.columns)
    }

    fn button(&mut self, x: i32, y: i32, name: &str, place: Place) {
        let (columns, height) = (self.button_width(name), self.dots(14));
        let width = self.px(columns);
        let focused = self.spot(x, y, width, height, place, None);
        if !self.sees(y, height) {
            return;
        }
        if focused {
            self.fill(x, y, width, height, colour(Ink::Normal));
        } else {
            self.border(x, y, width, height, colour(Ink::Normal));
        }
        let mut text: Vec<Letter> = letters(name, Ink::Normal).collect();
        cut(&mut text, columns.saturating_sub(2));
        if focused {
            text.iter_mut().for_each(|l| l.1 = GROUND);
        }
        self.write(x + (width - self.px(text.len())) / 2, y + self.dots(3), &text);
    }

    fn buttons(&mut self, place: Place, names: &[String], y: i32) -> i32 {
        if names.is_empty() {
            return 0;
        }
        let (mut column, mut at) = (0, y + self.dots(2));
        for (choice, name) in names.iter().enumerate() {
            let width = self.button_width(name);
            if column > 0 && column + width > self.g.columns {
                (column, at) = (0, at + self.dots(16));
            }
            self.button(self.left() + self.px(column), at, name, Place { choice, ..place });
            column += width + 2;
        }
        at + self.dots(18) - y
    }

    /// A box with a question and buttons side by side; `None`: they don't fit.
    fn question(&mut self, place: Place, question: &Line, names: &[String], y: i32) -> Option<i32> {
        let asked: usize = question.iter().map(|span| span.text.chars().count()).sum();
        let answers: usize = names.iter().map(|n| self.button_width(n) + 2).sum();
        let columns = asked.checked_add(answers)?.checked_add(4)?;
        if names.is_empty() || columns > self.g.columns {
            return None;
        }
        let (x, at, height) = (self.left(), y + self.dots(2), self.dots(24));
        self.focus_box(x, at, self.px(columns), height);
        let text: Vec<Letter> = question.iter().flat_map(|span| letters(&span.text, span.ink)).collect();
        self.write(x + self.px(2), at + self.dots(8), &text);
        self.asks = true;
        let mut column = asked + 4;
        for (choice, name) in names.iter().enumerate() {
            self.button(x + self.px(column), at + self.dots(5), name, Place { choice, ..place });
            column += self.button_width(name) + 2;
        }
        self.asks = false;
        Some(height + self.dots(6))
    }

    fn guest(&mut self, place: Place, title: &str, still: Option<&Arc<Picture>>, lines: &[Line], y: i32) -> i32 {
        let columns = self.g.columns;
        let (wide, beside) = match (columns >= FROM_WIDE, still) {
            // A third of the lines there are, frame included.
            (true, None) => (24, true),
            (true, Some(_)) => (16, true),
            (false, still) if columns >= 30 => (columns * if still.is_some() { 3 } else { 4 } / 10, true),
            _ => (columns, false),
        };
        // Lower than the screen, with a line above and below.
        let (mut width, most) = (self.px(wide), self.g.view() as i32 - 4 * self.pitch());
        let mut height = self.g.lines(width as usize) as i32;
        if height > most {
            (width, height) = (width * most / height, most);
        }
        let (side, edge) = (self.g.icon() as i32, self.dots(1));
        let (x, top) = (self.left(), y + self.dots(4));
        let (text_x, room) = if beside { (x + self.px(wide + 2), columns - wide - 2) } else { (x, columns) };
        let text_y = if beside { top } else { top + height + self.dots(3) };
        let title: Vec<Letter> = letters(title, Ink::Bright).collect();
        // Measured first: the ground of the focus lies below it.
        let sight = core::mem::replace(&mut self.sight, i32::MAX..i32::MAX);
        let mut text = self.flow(text_x, text_y, room, true, &title) * self.pitch();
        text += self.lines(text_x, text_y + text, room, lines);
        self.sight = sight;
        let inner = (text_y + text - top).max(height);
        let around = self.dots(3);
        let half = self.px(1) / 2 + side;
        let whole = if beside { self.px(columns) } else { width.max(self.px(columns)) };
        let focused = self.spot(x - half, top - around, whole + 2 * half, inner + 2 * around, place, None);
        if self.sees(top - around, inner + 2 * around) {
            if focused {
                self.focus_box(x - half, top - around, whole + 2 * half, inner + 2 * around);
            }
            let shown = still.map(|p| (p, None)).or(self.live.map(|(p, frame)| (p, Some(frame))));
            self.picture(x, top, width, height, shown);
            self.border(x - side, top - edge, width + 2 * side, height + 2 * edge, colour(if focused || still.is_none() { Ink::Normal } else { Ink::Dim }));
            let rows = self.flow(text_x, text_y, room, true, &title);
            self.lines(text_x, text_y + rows * self.pitch(), room, lines);
        }
        inner + self.dots(4 + 6)
    }

    /// A text in a frame. Dark as long as nobody writes in it.
    fn page(&mut self, place: Place, page: &Page, y: i32) -> i32 {
        // Half a letter more on both sides: room for the signs beside the text.
        let half = self.px(1) / 2;
        let (x, top, width) = (self.left() - half, y + self.dots(2), self.px(self.g.columns) + 2 * half);
        let (rows, status) = (page.rows.len() as i32, page.status.len() as i32);
        let text_y = top + self.dots(4);
        let status_y = text_y + rows * self.pitch() + self.dots(4);
        let bottom = status_y + status * self.pitch() + self.dots(1);
        let height = bottom - top;
        let numbers = page.numbers.min(self.g.columns);
        let inner = self.left() + self.px(1);
        let text_x = inner + self.px(if numbers > 0 { numbers + 1 } else { 0 });
        let focused = self.spot(x, top, width, height, place, None);
        if !self.sees(top, height) {
            return height + self.dots(5);
        }
        if let Some(spot) = self.frame.spots.last_mut() {
            spot.grid = page.open.then_some(Grid { x: text_x, y: text_y, cell: self.g.cell as i32, pitch: self.g.pitch as i32, first: 0, rows: page.rows.len() });
        }
        if focused && !page.open {
            self.fill(x, top, width, height, colour(Ink::Shade));
        }
        let above = (self.pitch() - self.dots(font::DOTS)) / 2;
        if page.open {
            self.fill(x, status_y - self.dots(2), width, bottom - status_y + self.dots(2), colour(Ink::Shade));
        }
        self.border(x, top, width, height, colour(if page.open || focused { Ink::Normal } else { Ink::Dim }));
        let room = Page::width(self.g.columns, numbers, false);
        for i in 0..page.rows.len() {
            let y = text_y + i as i32 * self.pitch();
            if self.sees(y - above, self.pitch()) {
                self.page_row(page, i, (text_x, y), (0, room), focused);
            }
        }
        for i in 0..page.status.len() {
            self.page_status(page, i, (inner, status_y + i as i32 * self.pitch()), (0, Page::width(self.g.columns, 0, false)), focused);
        }
        height + self.dots(5)
    }

    /// A row of a text: `room` letters of it from `shift` on, with its number before it.
    fn page_row(&mut self, page: &Page, i: usize, (x, y): (i32, i32), (shift, room): (usize, usize), focused: bool) {
        let (row, above) = (&page.rows[i], (self.pitch() - self.dots(font::DOTS)) / 2);
        let all = row.line.iter().flat_map(|span| letters(&span.text, if page.open { span.ink } else { Ink::Dim }));
        let mut text: Vec<Letter> = all.skip(shift).take(room + 1).collect();
        let more = text.len() > room;
        text.truncate(room);
        let [from, to] = [row.marked.start, row.marked.end].map(|at| at.saturating_sub(shift).min(room));
        if from < to {
            self.fill(x + self.px(from), y - above, self.px(to - from), self.pitch(), colour(Ink::Normal));
            text.iter_mut().take(to).skip(from).for_each(|l| l.1 = GROUND);
        }
        self.write(x, y, &text);
        let here = page.cursor.is_some_and(|c| c.0 == i);
        let numbers = page.numbers.min(self.g.columns);
        if numbers > 0 && row.number > 0 {
            let mut number = String::new();
            // Never fails.
            let _ = core::fmt::write(&mut number, format_args!("{:1$}", row.number, numbers));
            let number: Vec<Letter> = letters(&number, if here { Ink::Normal } else { Ink::Dim }).take(self.g.columns).collect();
            self.write(x - self.px(numbers + 1), y, &number);
        }
        for (cut, at, sign) in [(row.cut.0 || shift > 0 && !row.line.is_empty(), x - self.px(1), '←'), (row.cut.1 || more, x + self.px(room), '→')] {
            if cut {
                self.write(at, y, &[(font::index(sign), colour(Ink::Dim))]);
            }
        }
        if here && focused {
            self.writing(page, x, y, &text, (shift, room));
        }
    }

    /// A line below it.
    fn page_status(&mut self, page: &Page, i: usize, (x, y): (i32, i32), (shift, room): (usize, usize), focused: bool) {
        let text: Vec<Letter> = page.status[i].iter().flat_map(|span| letters(&span.text, span.ink)).skip(shift).take(room).collect();
        self.write(x, y, &text);
        if focused && page.cursor.is_some_and(|c| c.0 == page.rows.len() + i) {
            self.writing(page, x, y, &text, (shift, room));
        }
    }

    /// The whole screen for a text. If it was laid out for a larger one somewhere else, the part with the cursor.
    pub fn whole_page(&mut self, place: Place, page: &Page) {
        let g = self.g;
        let status = page.status.len().min(g.rows / 2);
        let rows = (g.rows - status).min(page.rows.len());
        let numbers = page.numbers.min(g.columns);
        let before = if numbers > 0 { numbers + 1 } else { 0 };
        let (row, column) = page.cursor.unwrap_or_default();
        // The cursor may be in the lines below: the text stays at its beginning then.
        let in_text = row < page.rows.len();
        let first = if in_text { (row + 1).saturating_sub(rows) } else { 0 };
        let room = Page::width(g.columns, numbers, true);
        let shift = |room: usize| column.saturating_add(1).saturating_sub(room);
        let (x, top) = (self.left() + self.px(before), g.top as i32);
        let status_y = g.height as i32 - top - status as i32 * self.pitch();
        self.spot(0, 0, g.width as i32, g.height as i32, place, None);
        let right = if in_text { shift(room) } else { 0 };
        if let Some(spot) = self.frame.spots.last_mut() {
            // Rather far to the left than a column that no screen has.
            let right = right.min(MOST_CELLS) as i32 * g.cell as i32;
            spot.grid = Some(Grid { x: x - right, y: top, cell: g.cell as i32, pitch: g.pitch as i32, first, rows });
        }
        for i in 0..rows {
            self.page_row(page, first + i, (x, top + i as i32 * self.pitch()), (right, room), true);
        }
        let half = self.px(1) / 2;
        self.fill(self.left() - half, status_y - self.dots(1), self.px(g.columns) + 2 * half, status as i32 * self.pitch() + self.dots(1), colour(Ink::Shade));
        for i in 0..status {
            let right = if row == page.rows.len() + i { shift(g.columns) } else { 0 };
            self.page_status(page, i, (self.left(), status_y + i as i32 * self.pitch()), (right, g.columns), true);
        }
    }

    /// Pixels and lines of a cell: all columns are always there, and all rows if it can be. `lines`: so many are free.
    fn cell(&self, cells: &Cells, lines: usize) -> (usize, usize) {
        let columns = cells.columns.max(1);
        let fits = |room: usize| [32, 24, 16, 12, 8, 7, 6, 5, 4].into_iter().find(|w| columns * w <= room);
        // Rather up to the edge than so small that nobody can read it.
        let width = fits(self.g.seen).filter(|w| *w >= 6).or_else(|| fits(self.g.width)).unwrap_or((self.g.width / columns).max(1));
        // Never higher than 25 rows of 80 in a picture of 4:3, or 40 of twice the width.
        let most = (self.g.lines(width * 80) / if width > 12 { 50 } else { 25 }).max(font::DOTS);
        let height = (lines / cells.rows.max(1)).min(most);
        // Dots of these are all equally high; an interlaced picture has them in pairs.
        let whole = if cells.letters == Letters::Ansi { 1 } else { font::DOTS };
        (width, (height / whole * whole).max(font::DOTS))
    }

    /// The rows of cells `first..` with the left upper corner at `x`, `y`.
    fn rows(&mut self, cells: &Cells, first: usize, rows: usize, (x, y): (i32, i32), (width, height): (usize, usize)) {
        for row in 0..rows {
            let y = y + (row * height) as i32;
            if !self.sees(y, height as i32) || cells.columns == 0 {
                continue;
            }
            let start = self.frame.cells.len();
            self.frame.blinks |= self.faces.row(cells, first + row, self.lit, &mut self.frame.cells);
            self.push(x, y, (cells.columns * width) as i32, height as i32, 0, Kind::Cells { start, len: cells.columns });
        }
    }

    /// One that isn't open or has no focus: as large as if it were, in its place among the answers.
    fn cells(&mut self, place: Place, cells: &Cells, y: i32) -> i32 {
        if cells.columns > MOST_CELLS || cells.rows > MOST_CELLS {
            return 0;
        }
        let size = self.cell(cells, self.g.view());
        let (width, height) = ((cells.columns.max(1) * size.0) as i32, (cells.rows.max(1) * size.1) as i32);
        let (side, edge) = (self.g.icon() as i32, self.dots(1));
        let (x, top) = ((self.g.width as i32 - width) / 2, y + self.dots(3));
        let focused = self.spot(x - side, top - edge, width + 2 * side, height + 2 * edge, place, None);
        self.rows(cells, 0, cells.rows, (x, top), size);
        self.border(x - side, top - edge, width + 2 * side, height + 2 * edge, colour(if focused { Ink::Normal } else { Ink::Dim }));
        height + self.dots(6)
    }

    /// The whole screen for it.
    pub fn whole(&mut self, place: Place, cells: &Cells) {
        let (width, height) = (self.g.width as i32, self.g.height as i32);
        if cells.columns > MOST_CELLS || cells.rows > MOST_CELLS {
            return;
        }
        let status = cells.status.len().min(self.g.rows / 4);
        let mut below = (status * self.g.pitch) as i32;
        let mut top = self.g.top as i32;
        let mut free = height - 2 * top - below;
        // Half of the margins before anything is left out.
        if free < (cells.rows * font::DOTS) as i32 {
            top /= 2;
            free = height - 2 * top - below;
        }
        let size = self.cell(cells, free as usize);
        let rows = (free as usize / size.1).min(cells.rows);
        // Not all of them fit: those with the cursor.
        let first = cells.cursor.map_or(0, |c| c.0.min(cells.rows.saturating_sub(1)) + 1).saturating_sub(rows);
        if status > 0 {
            below += top;
        }
        self.fill(0, 0, width, height - below, cells.border & 0xFF_FFFF);
        let x = (width - (cells.columns * size.0) as i32) / 2;
        // On whole dots, so that an interlaced picture keeps its lines in pairs.
        let y = top + (free - (rows * size.1) as i32) / 2 / self.dots(1) * self.dots(1);
        self.rows(cells, first, rows, (x, y), size);
        self.spot(0, 0, width, height, place, None);
        if let Some(spot) = self.frame.spots.last_mut() {
            spot.grid = Some(Grid { x, y, cell: size.0 as i32, pitch: size.1 as i32, first, rows });
        }
        for (i, line) in cells.status.iter().take(status).enumerate() {
            let text: Vec<Letter> = line.iter().flat_map(|span| letters(&span.text, span.ink)).take(self.g.columns).collect();
            self.write(self.left(), height - below + self.dots(1) + (i * self.g.pitch) as i32, &text);
        }
    }

    fn writing(&mut self, page: &Page, x: i32, y: i32, text: &[Letter], (shift, room): (usize, usize)) {
        let column = page.cursor.map_or(0, |c| c.1.saturating_sub(shift)).min(room.saturating_sub(1));
        if page.open && y >= self.sight.start && y + self.dots(font::DOTS) <= self.sight.end {
            self.frame.writing = Some((x + self.px(column), y, text.get(column).map_or(font::SPACE, |l| l.0)));
        }
    }

    /// The line that is being typed. Returns its height.
    pub fn typing(&mut self, t: &Transcript, y: i32) -> i32 {
        if t.starting {
            return 0;
        }
        let mut text: Vec<Letter> = prompt(&t.folder).collect();
        let before = text.len();
        text.extend(letters(&t.typing, Ink::Bright));
        let cursor = before + t.cursor.min(text.len() - before);
        text.extend(letters(&t.hint, Ink::Dim));
        let columns = self.g.columns;
        // Behind the last letter of a full line the cursor is in the next one.
        let rows = text.len().max(cursor + 1).div_ceil(columns);
        self.flow(self.left(), y, columns, false, &text);
        let at = (self.left() + self.px(cursor % columns), y + (cursor / columns) as i32 * self.pitch());
        if self.sees(at.1, self.pitch()) {
            self.frame.cursor = Some((at.0, at.1, text.get(cursor).map_or(font::SPACE, |l| l.0)));
        }
        let above = (self.pitch() - self.dots(font::DOTS)) / 2;
        self.frame.line = Some((Grid { x: self.left(), y: y - above, cell: self.g.cell as i32, pitch: self.pitch(), first: 0, rows }, before, columns));
        rows as i32 * self.pitch()
    }
}

/// Whether a thing is one of these of a part.
fn is_in(of: Place, part: Place, choices: Range<usize>) -> bool {
    (of.block, of.part) == (part.block, part.part) && choices.contains(&of.choice)
}

fn prompt(folder: &str) -> impl Iterator<Item = Letter> + '_ {
    letters(folder, Ink::Dim).chain(letters(" ", Ink::Dim))
}
