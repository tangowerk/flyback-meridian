//! Puts the parts of a transcript on the screen. The same code measures: with nothing in sight it only counts lines.

use crate::frame::{Bar, Element, Frame, Grid, Kind, Run, Spot, Typed};
use crate::{Faces, GROUND, Geometry, HOVER, colour, font};
use alloc::{string::String, vec::Vec};
use core::ops::Range;
use flyback_home::{Block, Cells, Coming, Ink, Item, Letters, Limit, Line, Page, Part, Place, Point, Stands, Transcript, grid_columns, item_width, shown_folder, typed_place, typed_rows};

/// Columns and rows of a screen that is drawn at all.
const MOST_CELLS: usize = 500;

pub struct Pen<'a> {
    pub g: &'a Geometry,
    pub frame: &'a mut Frame,
    pub faces: &'a Faces,
    /// What blinks is there just now.
    pub lit: bool,
    /// Lines that are drawn: none when measuring.
    pub sight: Range<i32>,
    pub focus: Option<Place>,
    pub marked: Option<(Point, Point)>,
    /// What the pointer is on.
    pub hover: Option<Place>,
    /// The transcript comes in, and ends here.
    pub limit: Option<Limit>,
    pub coming: Option<Coming<'a>>,
    /// Only the names of folders, see `shown_folder`.
    pub brief: bool,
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

/// The same for a name: what its ending says is still to be read.
fn shorten(text: &mut Vec<Letter>, width: usize) {
    let tail = width.saturating_sub(1) * 2 / 5;
    if text.len() > width && tail > 0 {
        text.drain(width - tail..text.len() - tail);
        text[width - tail - 1].0 = font::index('…');
    }
    cut(text, width);
}

fn is_short(line: &Line, width: usize) -> bool {
    line.iter().map(|span| span.text.len()).sum::<usize>() <= width || line.iter().map(|span| span.text.chars().count()).sum::<usize>() <= width
}

impl<'a> Pen<'a> {
    /// The part at this place, as far as it is there.
    pub fn there<'b>(&self, place: Place, part: &'b Part) -> &'b Part
    where
        'a: 'b,
    {
        self.coming.filter(|c| c.place == place).map_or(part, |c| c.part)
    }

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
        let (side, edge) = (self.g.side() as i32, self.dots(1));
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

    /// So many letters of this line are there already, if not all of them are.
    fn limit_of(&self, at: Point) -> Option<usize> {
        self.limit.filter(|l| (l.block, l.part + 1, l.line) == (at.block, at.part, at.line)).map(|l| l.letters)
    }

    /// The same for letters of the transcript, from this place on: they can be marked. `ends`: nothing of the line follows.
    fn put(&mut self, x: i32, y: i32, text: &[Letter], from: Point, ends: bool) {
        let (mut text, mut ends) = (text, ends);
        if let Some(letters) = self.limit_of(from) {
            let there = letters.saturating_sub(from.at);
            if there <= text.len() && from.at <= letters && self.sees(y, self.pitch()) {
                // Where the next one comes. The one of a name may be behind the space before its note.
                self.frame.cursor = Some((x + self.px(there), y, font::SPACE));
            }
            (text, ends) = (&text[..there.min(text.len())], ends && there > text.len());
        }
        if !self.sees(y, self.pitch()) {
            return;
        }
        let above = (self.pitch() - self.dots(font::DOTS)) / 2;
        self.frame.runs.push(Run { x, y: y - above, height: self.pitch(), cell: self.px(1), len: text.len(), from });
        let Some((first, last)) = self.marked.filter(|(a, b)| a.start() <= from.start() && from.start() <= b.start()) else { return self.write(x, y, text) };
        let end = from.at + text.len();
        let start = if first.is_beside(&from) { first.at } else { 0 }.max(from.at);
        // The end of a line is marked, too, if what follows is.
        let (stop, more) = if last.is_beside(&from) { (last.at.min(end), 0) } else { (end, (ends && start <= end) as usize) };
        if start >= stop + more {
            return self.write(x, y, text);
        }
        let (start, stop) = (start - from.at, stop - from.at);
        self.fill(x + self.px(start), y - above, self.px(stop + more - start), self.pitch(), colour(Ink::Normal));
        let mut text = Vec::from(text);
        text.iter_mut().take(stop).skip(start).for_each(|l| l.1 = GROUND);
        self.write(x, y, &text);
    }

    /// Returns how many lines it took, at least one. `at`: which line of the transcript it is.
    fn flow(&mut self, x: i32, y: i32, width: usize, words: bool, text: &[Letter], at: Point) -> i32 {
        let (mut from, mut row) = (0, 0);
        loop {
            let (end, next) = wrap(text, from, width, words);
            self.put(x, y + row * self.pitch(), &text[from..end], Point { at: from, ..at }, next >= text.len());
            row += 1;
            from = next;
            if from >= text.len() || self.limit_of(at).is_some_and(|letters| letters < from) {
                return row;
            }
        }
    }

    /// A line that was typed, with its folder. Returns its rows, the letters before it, and all of its letters.
    fn typed(&mut self, y: i32, (folder, typed, hint): (&str, &str, &str), cursor: usize, at: Point) -> (Vec<Range<usize>>, usize, Vec<Letter>) {
        let columns = self.g.columns;
        let before = folder.chars().count() + 1;
        let rows = typed_rows(folder.chars().chain([' ']).chain(typed.chars()).chain(hint.chars()), columns, before.saturating_add(cursor));
        let mut text: Vec<Letter> = prompt(folder).chain(letters(typed, Ink::Bright)).collect();
        let end = text.len();
        text.extend(letters(hint, Ink::Dim));
        for (i, row) in rows.iter().enumerate() {
            let y = y + i as i32 * self.pitch();
            let own = row.start.min(end)..row.end.min(end);
            // Of what the line could become nothing can be marked.
            self.write(self.left() + self.px(own.end.max(row.start) - row.start), y, &text[own.end.max(row.start)..row.end]);
            if row.start <= end {
                let ends = i + 1 == rows.len() || rows[i + 1].start > row.end;
                self.put(self.left(), y, &text[own.clone()], Point { at: own.start, ..at }, ends);
            }
        }
        (rows, before, text)
    }

    /// Returns its height. `first`: which line of the transcript the first one is.
    fn lines(&mut self, x: i32, y: i32, width: usize, lines: &[Line], first: Point) -> i32 {
        let mut at = y;
        let all = match self.limit {
            Some(l) if (l.block, l.part + 1) == (first.block, first.part) => l.line.saturating_add(1).saturating_sub(first.line).min(lines.len()),
            _ => lines.len(),
        };
        for (i, line) in lines[..all].iter().enumerate() {
            // Most are short, and most aren't in sight: then there is nothing to do.
            if !(is_short(line, width) && !self.sees(at, self.pitch())) {
                let text: Vec<Letter> = line.iter().flat_map(|span| letters(&span.text, span.ink)).collect();
                at += (self.flow(x, at, width, true, &text, Point { line: first.line + i, ..first }) - 1) * self.pitch();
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
        let focused = self.focus == Some(place);
        if focused {
            self.found = Some(y..y + height);
        } else if self.hover == Some(place) {
            self.fill(x, y, width, height, if self.asks { GROUND } else { HOVER });
        }
        focused
    }

    /// The ground and the frame of what has the focus.
    fn focus_box(&mut self, x: i32, y: i32, width: i32, height: i32) {
        self.fill(x, y, width, height, colour(Ink::Shade));
        self.border(x, y, width, height, colour(Ink::Normal));
    }

    /// Returns the block's height.
    pub fn block(&mut self, n: usize, block: &Block, y: i32) -> i32 {
        if self.limit.is_some_and(|l| n > l.block) {
            return 0;
        }
        let limit = self.limit.filter(|l| l.block == n);
        let mut at = y;
        if let Some(typed) = &block.typed {
            let (rows, ..) = self.typed(at, (shown_folder(&block.folder, self.brief), typed, ""), 0, Point { block: n, part: 0, line: 0, at: 0 });
            at += rows.len() as i32 * self.pitch();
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
            if limit.is_some_and(|l| part > l.part) {
                break;
            }
            let place = Place { block: n, part, choice: 0 };
            at += match self.there(place, p) {
                Part::Text(lines) => {
                    // A short question and its answers are one thing.
                    let answers = block.parts.get(part + 1).and_then(|next| match (next, &lines[..]) {
                        (Part::Buttons(names), [question]) => self.question(Place { part: part + 1, ..place }, question, names, at),
                        _ => None,
                    });
                    skip = answers.is_some();
                    match answers {
                        Some(height) => height,
                        None => self.lines(self.left(), at, self.g.columns, lines, point(place, 0)),
                    }
                }
                Part::Items(items) => self.names(place, items, at),
                Part::Slider { name, value, min, max } => self.slider(place, named, name, *value, (*min, *max), at),
                Part::Buttons(names) => self.buttons(place, names, at),
                Part::Guest { title, stands, lines } => self.guest(place, title, *stands, lines, at),
                Part::Page(page) => self.page(place, page, at),
                Part::Cells(cells) => self.cells(place, cells, at),
            };
        }
        if block.busy && limit.is_none() {
            if self.sees(at, self.pitch()) {
                self.frame.busy.push((self.left(), at));
            }
            at += self.pitch();
        }
        at - y
    }

    fn names(&mut self, place: Place, items: &[Item], y: i32) -> i32 {
        let columns = grid_columns(items, self.g.columns);
        // The space between two isn't part of either.
        let width = item_width(items, self.g.columns);
        let room = width.saturating_sub(2).max(1);
        let all = match self.limit {
            Some(l) if (l.block, l.part) == (place.block, place.part) => l.line.saturating_add(1).min(items.len()),
            _ => items.len(),
        };
        for (i, item) in items[..all].iter().enumerate() {
            let (x, y) = (self.left() + self.px(i % columns * width), y + (i / columns) as i32 * self.pitch());
            let above = (self.pitch() - self.dots(font::DOTS)) / 2;
            let focused = self.spot(x - self.g.side() as i32, y - above, self.px(room) + 2 * self.g.side() as i32, self.pitch(), Place { choice: i, ..place }, None);
            if !self.sees(y, self.pitch()) {
                continue;
            }
            let (ink, note) = if focused { (GROUND, GROUND) } else { (colour(if item.is_folder { Ink::Bright } else { Ink::Normal }), colour(Ink::Dim)) };
            if focused {
                self.fill(x - self.g.side() as i32, y - above, self.px(room) + 2 * self.g.side() as i32, self.pitch(), colour(Ink::Normal));
            }
            let mut text: Vec<Letter> = item.name.chars().map(|c| (font::index(c), ink)).collect();
            let name = text.len();
            if !item.note.is_empty() {
                let notes: Vec<Letter> = item.note.chars().map(|c| (font::index(c), note)).collect();
                let gap = room.saturating_sub(text.len() + notes.len()).max(1);
                text.extend(core::iter::repeat_n((font::SPACE, note), gap));
                let from = text.len();
                text.extend(notes);
                cut(&mut text, room);
                if from < text.len() {
                    self.put(x + self.px(from), y, &text[from..], Point { at: name + 1, ..point(place, i) }, false);
                }
                text.truncate(name);
            }
            shorten(&mut text, room);
            self.put(x, y, &text, point(place, i), false);
        }
        all.div_ceil(columns) as i32 * self.pitch()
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
            let long = name.len();
            cut(&mut name, named.saturating_sub(1));
            self.put(x, y + self.dots(4), &name, point(place, 0), false);
            let along = bar.along(value);
            // What isn't filled yet must be seen on the ground of the focus, too.
            self.fill(bar.x, y + self.dots(5), bar.width, self.dots(6), if focused { GROUND } else { colour(Ink::Shade) });
            self.fill(bar.x, y + self.dots(5), along, self.dots(6), colour(Ink::Normal));
            let handle = self.px(1);
            self.fill(bar.x + along.min(bar.width - handle).max(0), y + self.dots(2), handle, self.dots(12), colour(Ink::Bright));
            let number: Vec<Letter> = letters(&number, if focused { Ink::Bright } else { Ink::Normal }).collect();
            self.put(bar.x + bar.width + self.px(2), y + self.dots(4), &number, Point { at: long + 1, ..point(place, 0) }, false);
        }
        // Names below begin a little above their text.
        height + self.dots(1)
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
        self.put(x + self.px(2), at + self.dots(8), &text, point(Place { part: place.part - 1, ..place }, 0), true);
        self.asks = true;
        let mut column = asked + 4;
        for (choice, name) in names.iter().enumerate() {
            self.button(x + self.px(column), at + self.dots(5), name, Place { choice, ..place });
            column += self.button_width(name) + 2;
        }
        self.asks = false;
        Some(height + self.dots(6))
    }

    /// Its title and what became of it: one thing to choose.
    fn guest(&mut self, place: Place, title: &str, stands: Stands, lines: &[Line], y: i32) -> i32 {
        let columns = self.g.columns;
        let (x, top) = (self.left(), y + self.dots(4));
        let ink = if stands == Stands::Here { Ink::Bright } else { Ink::Normal };
        let title: Vec<Letter> = letters(title, ink).chain(letters("  ", Ink::Dim)).chain(letters(stands.words(), Ink::Dim)).collect();
        // Measured first: the ground of the focus lies below it.
        let sight = core::mem::replace(&mut self.sight, i32::MAX..i32::MAX);
        let (first, next) = (point(place, 0), point(place, 1));
        let mut text = self.flow(x, top, columns, true, &title, first) * self.pitch();
        text += self.lines(x, top + text, columns, lines, next);
        self.sight = sight;
        let around = self.dots(3);
        let half = self.px(1) / 2;
        let focused = self.spot(x - half, top - around, self.px(columns) + 2 * half, text + 2 * around, place, None);
        if self.sees(top - around, text + 2 * around) {
            if focused {
                self.focus_box(x - half, top - around, self.px(columns) + 2 * half, text + 2 * around);
            }
            let rows = self.flow(x, top, columns, true, &title, first);
            self.lines(x, top + rows * self.pitch(), columns, lines, next);
        }
        text + self.dots(4 + 4)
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
            spot.grid = Some(Grid { x: text_x, y: text_y, cell: self.g.cell as i32, pitch: self.g.pitch as i32, first: 0, rows: page.rows.len() });
        }
        let above = (self.pitch() - self.dots(font::DOTS)) / 2;
        self.fill(x, status_y - self.dots(2), width, bottom - status_y + self.dots(2), colour(Ink::Shade));
        self.border(x, top, width, height, colour(Ink::Normal));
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
        let all = row.line.iter().flat_map(|span| letters(&span.text, span.ink));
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
        let (side, edge) = (self.g.side() as i32, self.dots(1));
        let (x, top) = ((self.g.width as i32 - width) / 2, y + self.dots(3));
        let focused = self.spot(x - side, top - edge, width + 2 * side, height + 2 * edge, place, None);
        self.rows(cells, 0, cells.rows, (x, top), size);
        self.border(x - side, top - edge, width + 2 * side, height + 2 * edge, colour(if focused { Ink::Normal } else { Ink::Dim }));
        height + self.dots(6)
    }

    /// The whole screen for it, or what is between the bar and the status line.
    pub fn whole(&mut self, place: Place, cells: &Cells) {
        if cells.framed {
            return self.between(place, cells);
        }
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

    fn between(&mut self, place: Place, cells: &Cells) {
        let (width, above, free) = (self.g.width as i32, self.g.first as i32, self.g.view());
        if cells.columns > MOST_CELLS || cells.rows > MOST_CELLS {
            return;
        }
        let size = self.cell(cells, free);
        let rows = (free / size.1).min(cells.rows);
        let first = cells.cursor.map_or(0, |c| c.0.min(cells.rows.saturating_sub(1)) + 1).saturating_sub(rows);
        self.fill(0, 0, width, self.g.height as i32, cells.border & 0xFF_FFFF);
        let x = (width - (cells.columns * size.0) as i32) / 2;
        let y = above + (free - rows * size.1) as i32 / 2 / self.dots(1) * self.dots(1);
        self.rows(cells, first, rows, (x, y), size);
        self.spot(0, above, width, free as i32, place, None);
        if let Some(spot) = self.frame.spots.last_mut() {
            spot.grid = Some(Grid { x, y, cell: size.0 as i32, pitch: size.1 as i32, first, rows });
        }
    }

    fn writing(&mut self, page: &Page, x: i32, y: i32, text: &[Letter], (shift, room): (usize, usize)) {
        let column = page.cursor.map_or(0, |c| c.1.saturating_sub(shift)).min(room.saturating_sub(1));
        if y >= self.sight.start && y + self.dots(font::DOTS) <= self.sight.end {
            self.frame.writing = Some((x + self.px(column), y, text.get(column).map_or(font::SPACE, |l| l.0)));
        }
    }

    /// The line that is being typed. Returns its height.
    pub fn typing(&mut self, t: &Transcript, y: i32) -> i32 {
        if t.starting || self.limit.is_some() {
            return 0;
        }
        let columns = self.g.columns;
        let cursor = t.cursor.min(t.typing.chars().count());
        let (rows, before, text) = self.typed(y, (t.prompt(&t.folder), &t.typing, &t.hint), cursor, Point { block: Point::TYPING, part: 0, line: 0, at: 0 });
        let cursor = before + cursor;
        let (row, column) = typed_place(&rows, columns, cursor);
        let at = (self.left() + self.px(column), y + row as i32 * self.pitch());
        if self.sees(at.1, self.pitch()) {
            self.frame.cursor = Some((at.0, at.1, text.get(cursor).map_or(font::SPACE, |l| l.0)));
        }
        let above = (self.pitch() - self.dots(font::DOTS)) / 2;
        let height = rows.len() as i32 * self.pitch();
        self.frame.line = Some(Typed { grid: Grid { x: self.left(), y: y - above, cell: self.g.cell as i32, pitch: self.pitch(), first: 0, rows: rows.len() }, before, columns, rows });
        height
    }
}

/// How a line of a part is called when it is marked.
fn point(place: Place, line: usize) -> Point {
    Point { block: place.block, part: place.part + 1, line, at: 0 }
}

fn prompt(folder: &str) -> impl Iterator<Item = Letter> + '_ {
    letters(folder, Ink::Dim).chain(letters(" ", Ink::Dim))
}
