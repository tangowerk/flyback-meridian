//! What fills the screen, as a terminal with a slow line gets it: a text of `less` or `edit`, a story, another computer. All of them are looked at in one
//! place, as rows of cells: what differs from what the device's own screen shows comes in letter by letter, in the order one reads. Nothing here
//! waits for anything, and no program knows of it.
//!
//! There is no queue: if the program changes its picture meanwhile, it goes on with that one, from where it is. So one that shows something else every
//! second is never further behind than the screen is large.

use crate::slow::{LATE_US, TICK_US};
use alloc::{format, string::String, sync::Arc, vec, vec::Vec};
use core::ops::Range;
use flyback_home::{Cell, Cells, Ink, Letters, Line, Page, Part, Row, Span, Tick};

/// So long after a key what changes where the cursor is may be what was typed.
const ECHO_US: u64 = 500_000;
/// More rows than any screen has aren't searched for some that have moved.
const MOST_ROWS: usize = 200;
/// The way to another line, and the longest within one, as so many quarters of a letter.
const LINE: u64 = 8;
const GAP: u64 = 8;

/// What was pressed last in a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// A letter, or one away.
    Types,
    Enter,
    /// The cursor goes elsewhere.
    Moves,
}

/// How fast it comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    AtOnce,
    /// It comes slowly by itself, and only ticks.
    Own,
    /// So many letters a second.
    Letters(u32),
}

const EMPTY: Cell = Cell { letter: ' ', ink: 0, paper: 0, underline: false, blink: false };

/// Rows of cells, those of the text first and then the lines below it. In a page the ink is one of `Ink`, and paper 1 is marked.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sheet {
    width: usize,
    text: usize,
    rows: usize,
    /// Columns for numbers and the space behind them.
    before: usize,
    is_page: bool,
    cells: Vec<Cell>,
}

fn ink(n: u8) -> Ink {
    [Ink::Shade, Ink::Dim, Ink::Normal, Ink::Bright][usize::from(n & 3)]
}

fn length(line: &Line) -> usize {
    line.iter().map(|s| s.text.chars().count()).sum()
}

fn put(row: &mut [Cell], line: &Line) {
    let letters = line.iter().flat_map(|s| s.text.chars().map(|c| (c, s.ink)));
    row.iter_mut().zip(letters).for_each(|(cell, (letter, ink))| (cell.letter, cell.ink) = (letter, ink as u8));
}

fn line(row: &[Cell]) -> Line {
    let end = row.iter().rposition(|c| c.letter != ' ').map_or(0, |n| n + 1);
    row[..end].chunk_by(|a, b| a.ink == b.ink).map(|some| Span { ink: ink(some[0].ink), text: some.iter().map(|c| c.letter).collect::<String>() }).collect()
}

impl Sheet {
    /// `None`: that is nothing of this kind.
    fn of(part: &Part) -> Option<Self> {
        let status = match part {
            Part::Page(page) => &page.status,
            Part::Cells(cells) => &cells.status,
            _ => return None,
        };
        let below = status.iter().map(length).max().unwrap_or(0);
        let (width, text, before) = match part {
            Part::Page(page) => {
                let before = if page.numbers > 0 { page.numbers + 1 } else { 0 };
                (page.rows.iter().map(|r| before + length(&r.line).max(r.marked.end)).max().unwrap_or(0), page.rows.len(), before)
            }
            Part::Cells(cells) => (cells.columns, cells.rows, 0),
            _ => return None,
        };
        let width = width.max(below).max(1);
        let rows = text + status.len();
        let mut sheet = Self { width, text, rows, before, is_page: matches!(part, Part::Page(_)), cells: vec![EMPTY; width * rows] };
        match part {
            Part::Page(page) => {
                for (n, row) in page.rows.iter().enumerate() {
                    let to = &mut sheet.cells[n * width..][..width];
                    if before > 0 && row.number > 0 {
                        let number = format!("{:1$}", row.number, before - 1);
                        to[..before - 1].iter_mut().zip(number.chars()).for_each(|(cell, c)| cell.letter = c);
                    }
                    put(&mut to[before..], &row.line);
                    let marked = (before + row.marked.start).min(width)..(before + row.marked.end).min(width);
                    if !marked.is_empty() {
                        to[marked].iter_mut().for_each(|c| c.paper = 1);
                    }
                }
            }
            Part::Cells(cells) => {
                for n in 0..text {
                    let from = &cells.cells[(n * cells.columns).min(cells.cells.len())..];
                    sheet.cells[n * width..][..width].iter_mut().zip(from.iter().take(cells.columns)).for_each(|(to, from)| *to = *from);
                }
            }
            _ => (),
        }
        for (n, line) in status.iter().enumerate() {
            put(&mut sheet.cells[(text + n) * width..][..width], line);
        }
        Some(sheet)
    }

    fn row(&self, n: usize) -> &[Cell] {
        &self.cells[n * self.width..][..self.width]
    }

    /// The letters of each row as a number, 0: it is empty.
    fn sums(&self) -> Vec<u64> {
        let sum = |row: &[Cell]| {
            let end = row.iter().rposition(|c| c.letter != ' ').map_or(0, |n| n + 1);
            row[..end].iter().fold(0u64, |sum, c| (sum.rotate_left(5) ^ u64::from(u32::from(c.letter))).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1) * (end > 0) as u64
        };
        (0..self.text).map(|n| sum(self.row(n))).collect()
    }

    /// The same rows with other room. What isn't there any more is lost.
    fn fit(&mut self, to: &Self) {
        if (self.width, self.text, self.rows) == (to.width, to.text, to.rows) {
            return;
        }
        let mut cells = vec![EMPTY; to.cells.len()];
        let texts = (0..self.text.min(to.text)).map(|n| (n, n));
        let below = (0..(self.rows - self.text).min(to.rows - to.text)).map(|n| (self.text + n, to.text + n));
        for (from, at) in texts.chain(below) {
            let width = self.width.min(to.width);
            cells[at * to.width..][..width].copy_from_slice(&self.row(from)[..width]);
        }
        (self.cells, self.width, self.text, self.rows) = (cells, to.width, to.text, to.rows);
    }
}

/// Rows that are somewhere else now: which ones, and how many further down they were (less than 0: further up).
fn moved(old: &[u64], new: &[u64]) -> Option<(Range<usize>, isize)> {
    if old.len() != new.len() || old.len() > MOST_ROWS || old == new {
        return None;
    }
    let rows = old.len();
    let there = |d: isize| (0..rows).filter(move |&n| new[n] != 0 && n.checked_add_signed(d).and_then(|from| old.get(from)) == Some(&new[n]));
    let mut best = (there(0).count(), 0);
    for d in (1..rows as isize).flat_map(|d| [d, -d]) {
        let count = there(d).count();
        if count > best.0 {
            best = (count, d);
        }
    }
    let (count, d) = best;
    // Two lines that happen to be the same are no reason.
    if d == 0 || count * 4 < new.iter().filter(|s| **s != 0).count() {
        return None;
    }
    let (first, last) = (there(d).next()?, there(d).next_back()?);
    Some((first..last + 1, d))
}

#[derive(Default)]
pub struct Tube {
    /// The block whose program this is.
    id: Option<u32>,
    /// Of the transcript when it was looked at last.
    version: u32,
    /// Letters in a line of the screen then.
    columns: usize,
    size: (usize, usize),
    /// All of it is there, and nobody has looked at it since.
    is_loose: bool,
    /// What the program shows, and what is there of it.
    target: Sheet,
    shown: Sheet,
    /// The cell to look at next.
    at: usize,
    /// Row and column behind the letter that came last.
    pen: Option<(usize, usize)>,
    due: u64,
    is_behind: bool,
    pressed: Option<(Pressed, u64)>,
    cursor: Option<(usize, usize)>,
    part: Option<Part>,
    /// Rows that aren't in `part` yet.
    stale: Range<usize>,
    number: u32,
    ticked: u64,
    tick: Option<Tick>,
}

impl Tube {
    /// No program is there.
    pub fn none(&mut self) {
        if self.id.is_some() {
            *self = Self { number: self.number, ticked: self.ticked, ..Self::default() };
        }
    }

    /// Somebody is back at this program: they have read it already.
    pub fn known(&mut self, id: u32) {
        self.none();
        (self.id, self.is_loose) = (Some(id), true);
    }

    /// What there is of it just now, and its number. `None`: everything.
    pub fn coming(&self) -> Option<(&Part, u32)> {
        self.part.as_ref().filter(|_| self.is_behind).map(|p| (p, self.number))
    }

    pub fn take_tick(&mut self) -> Option<Tick> {
        self.tick.take()
    }

    /// Somebody did something, and wants to see the rest.
    pub fn hurry(&mut self) {
        if self.is_behind {
            self.rest();
        }
    }

    /// A key for the program, after `hurry`.
    pub fn pressed(&mut self, what: Pressed, now: u64) {
        self.pressed = Some((what, now));
    }

    fn rest(&mut self) {
        self.shown.clone_from(&self.target);
        (self.is_behind, self.pen, self.at, self.part) = (false, None, 0, None);
    }

    /// Once a turn, with the program that has the keys.
    pub fn go(&mut self, id: u32, part: &Part, version: u32, columns: usize, pace: Pace, now: u64) {
        let is_new = self.id != Some(id);
        if pace == Pace::AtOnce {
            if is_new || !self.is_loose {
                self.none();
                (self.id, self.is_loose) = (Some(id), true);
            }
            return;
        }
        if is_new || self.is_loose || self.version != version {
            let Some(sheet) = Sheet::of(part) else { return self.none() };
            let size = if let Part::Cells(cells) = part { (cells.columns, cells.rows) } else { (0, 0) };
            // Another screen, or numbers that need more room: nobody has written that.
            let is_other = !is_new && (self.is_loose || (self.columns, self.size, self.target.before, self.target.is_page) != (columns, size, sheet.before, sheet.is_page));
            if is_new || is_other {
                self.none();
                // It begins on an empty screen.
                self.target = if is_new { Sheet { cells: vec![EMPTY; sheet.cells.len()], ..sheet.clone() } } else { sheet.clone() };
                self.shown = self.target.clone();
                (self.id, self.due, self.cursor) = (Some(id), now, cursor(part));
            }
            (self.version, self.columns, self.size, self.is_loose) = (version, columns, size, false);
            if !is_other {
                self.change(sheet, part, now);
            }
        }
        match pace {
            _ if !self.is_behind => self.due = now,
            Pace::AtOnce => (),
            Pace::Own => {
                let new = self.shown.cells.iter().zip(&self.target.cells).rposition(|(a, b)| a != b && !b.letter.is_whitespace());
                if let Some(at) = new {
                    self.sound(self.target.cells[at].letter, part, now);
                }
                self.rest();
            }
            Pace::Letters(speed) => {
                self.write(part, u64::from(speed), now);
                self.assemble(part);
            }
        }
    }

    /// The program shows something else.
    fn change(&mut self, mut new: Sheet, part: &Part, now: u64) {
        let was_behind = self.is_behind;
        let before = core::mem::replace(&mut self.cursor, cursor(part));
        if new.width < self.target.width {
            // Lines are as long as the longest: that isn't worth another size each time.
            let room = Sheet { width: self.target.width, cells: vec![EMPTY; self.target.width * new.rows], ..new };
            new.fit(&room);
        }
        self.target.fit(&new);
        let (old_text, old_width) = (self.shown.text, self.shown.width);
        self.shown.fit(&new);
        (self.shown.before, self.shown.is_page) = (new.before, new.is_page);
        if (old_text, old_width) != (new.text, new.width) {
            let (row, column) = (self.at / old_width.max(1), self.at % old_width.max(1));
            self.at = row * new.width + column;
        }
        let moved = moved(&self.target.sums(), &new.sums());
        if let Some((rows, d)) = &moved {
            self.move_rows(rows.clone(), *d);
        }
        // A letter that is there only takes on its colours, and so does the ground.
        for (shown, new) in self.shown.cells.iter_mut().zip(&new.cells) {
            if shown.letter == new.letter {
                *shown = *new;
            } else if shown.letter == ' ' {
                *shown = Cell { letter: ' ', underline: false, ..*new };
            }
        }
        self.target = new;
        (self.is_behind, self.stale) = (true, 0..self.target.rows);
        if self.next(0).is_none() || !was_behind && self.is_echo(before, moved.as_ref(), now) {
            // What somebody types is there at once.
            if !was_behind && self.pressed.is_some_and(|(_, at)| now < at + ECHO_US) {
                self.tick = Some(Tick::Key);
                self.ticked = now;
            }
            self.rest();
        }
    }

    fn move_rows(&mut self, rows: Range<usize>, d: isize) {
        let (width, by) = (self.shown.width, d.unsigned_abs() * self.shown.width);
        let cells = rows.start * width..rows.end * width;
        let place = |at: usize, up: bool| if up { at.saturating_sub(by) } else { at + by };
        let from = place(cells.start, d < 0)..place(cells.end, d < 0);
        let gone = if d > 0 { cells.end..from.end } else { from.start..cells.start };
        self.shown.cells.copy_within(from.clone(), cells.start);
        self.shown.cells[gone].fill(EMPTY);
        let goes = |at: usize| if from.contains(&at) { place(at, d > 0) } else { at };
        self.at = goes(self.at);
        self.pen = self.pen.map(|(row, column)| (goes(row * width) / width, column));
    }

    /// Whether what differs is only where somebody types: in the lines of the cursor and in those below the text.
    fn is_echo(&self, before: Option<(usize, usize)>, moved: Option<&(Range<usize>, isize)>, now: u64) -> bool {
        let Some((what, _)) = self.pressed.filter(|(_, at)| now < at + ECHO_US) else { return false };
        if what == Pressed::Enter && !self.target.is_page || what == Pressed::Moves && moved.is_some() {
            return false;
        }
        let by = moved.map_or(0, |m| m.1);
        let here = [before.map(|c| c.0), before.and_then(|c| c.0.checked_add_signed(-by)), self.cursor.map(|c| c.0)];
        (0..self.target.text).all(|n| here.contains(&Some(n)) || self.shown.row(n) == self.target.row(n))
    }

    /// The next cell from this one on that isn't there yet, and then from the beginning.
    fn next(&self, at: usize) -> Option<usize> {
        let (shown, target) = (&self.shown.cells, &self.target.cells);
        let at = at.min(target.len());
        let differs = |n: &usize| shown[*n] != target[*n];
        (at..target.len()).find(differs).or_else(|| (0..at).find(differs))
    }

    fn write(&mut self, part: &Part, speed: u64, now: u64) {
        let quarter = (250_000 / speed.max(1)).max(1);
        self.due = self.due.max(now.saturating_sub(LATE_US));
        let width = self.target.width;
        while let Some(at) = self.next(self.at) {
            self.at = at;
            if self.due > now {
                return;
            }
            let (row, column) = (at / width, at % width);
            match self.pen.replace((row, column)) {
                Some((r, _)) if r != row => {
                    self.due += LINE * quarter;
                    (self.tick, self.ticked) = (Some(Tick::Line), now);
                    continue;
                }
                Some((_, c)) if c != column => {
                    self.due += (3 + c.abs_diff(column) as u64).min(GAP) * quarter;
                    continue;
                }
                _ => (),
            }
            let end = (row + 1) * width;
            self.stale = self.stale.start.min(row)..self.stale.end.max(row + 1);
            self.number = self.number.wrapping_add(1);
            self.due += 4 * quarter;
            if self.target.cells[at..end].iter().all(|c| c.letter == ' ') {
                // The rest of a line goes away in one piece.
                self.shown.cells[at..end].copy_from_slice(&self.target.cells[at..end]);
                (self.at, self.pen) = (end, Some((row, width)));
                continue;
            }
            let cell = self.target.cells[at];
            self.shown.cells[at] = cell;
            (self.at, self.pen) = (at + 1, Some((row, column + 1)));
            self.sound(cell.letter, part, now);
        }
        self.rest();
    }

    fn sound(&mut self, letter: char, part: &Part, now: u64) {
        let letters = if let Part::Cells(cells) = part { cells.letters } else { Letters::Ansi };
        let (seen, reversed) = letters.unicode(letter);
        if now >= self.ticked + TICK_US && (reversed || !seen.is_whitespace()) {
            (self.tick, self.ticked) = (Some(Tick::Letter(seen)), now);
        }
    }

    /// Makes of the rows what whoever draws the screen knows.
    fn assemble(&mut self, target: &Part) {
        if !self.is_behind {
            return;
        }
        let stale = core::mem::take(&mut self.stale);
        let (shown, all) = (&self.shown, self.target.text);
        let cursor = Some((self.at / shown.width, self.at % shown.width));
        let is_all = self.part.is_none() || stale == (0..self.target.rows);
        if is_all {
            self.number = self.number.wrapping_add(1);
            self.part = match target {
                Part::Page(page) => Some(Part::Page(Page { rows: vec![Row::default(); all], status: vec![Line::new(); page.status.len()], ..*page })),
                Part::Cells(cells) => Some(Part::Cells(Cells { cells: vec![EMPTY; cells.columns * cells.rows], status: vec![Line::new(); cells.status.len()], colours: cells.colours.clone(), photo: None, ..**cells }.into())),
                _ => None,
            };
        }
        let stale = if is_all { 0..self.target.rows } else { stale };
        match (&mut self.part, target) {
            (Some(Part::Page(page)), Part::Page(target)) => {
                for n in stale {
                    let row = shown.row(n);
                    if n >= all {
                        page.status[n - all] = line(row);
                    } else if row == self.target.row(n) {
                        page.rows[n] = target.rows[n].clone();
                    } else {
                        let (number, text) = row.split_at(shown.before);
                        let marked = |c: &Cell| c.paper == 1;
                        let marks = text.iter().position(marked).map_or(0..0, |from| from..text.iter().rposition(marked).map_or(from, |to| to + 1));
                        let number = number.iter().filter_map(|c| c.letter.to_digit(10)).fold(0, |all, n| all * 10 + n as usize);
                        page.rows[n] = Row { number, line: line(text), marked: marks, cut: (false, false) };
                    }
                }
                // The numbers of the lines have no cursor.
                page.cursor = cursor.map(|(row, column)| (row, if row < all { column.saturating_sub(shown.before) } else { column }));
            }
            (Some(Part::Cells(cells)), Part::Cells(_)) => {
                let cells = Arc::make_mut(cells);
                for n in stale {
                    if n >= all {
                        cells.status[n - all] = line(shown.row(n));
                    } else {
                        let columns = cells.columns;
                        cells.cells[n * columns..][..columns].copy_from_slice(&shown.row(n)[..columns]);
                    }
                }
                cells.cursor = cursor.filter(|c| c.0 < all);
            }
            _ => (),
        }
    }
}

fn cursor(part: &Part) -> Option<(usize, usize)> {
    match part {
        Part::Page(page) => page.cursor,
        Part::Cells(cells) => cells.cursor,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text;

    const MS: u64 = 1000;

    struct Screen {
        tube: Tube,
        now: u64,
        version: u32,
        ticks: Vec<Tick>,
    }

    impl Screen {
        fn new() -> Self {
            Self { tube: Tube::default(), now: 1_000_000, version: 0, ticks: Vec::new() }
        }

        /// So many milliseconds with this on the screen.
        fn go(&mut self, part: &Part, ms: usize) {
            self.version += 1;
            for _ in 0..ms {
                self.now += MS;
                self.tube.go(1, part, self.version, 80, Pace::Letters(30), self.now);
                self.ticks.extend(self.tube.take_tick());
            }
        }

        fn key(&mut self, what: Pressed) {
            self.tube.hurry();
            self.tube.pressed(what, self.now);
        }

        fn rows(&self, part: &Part) -> Vec<String> {
            rows(self.tube.coming().map_or(part, |c| c.0))
        }
    }

    fn rows(part: &Part) -> Vec<String> {
        match part {
            Part::Page(p) => p.rows.iter().map(|r| &r.line).chain(&p.status).map(|l| text::flat(l).trim_end().into()).collect(),
            Part::Cells(c) => (0..c.rows).map(|r| c.text(r)).chain(c.status.iter().map(text::flat)).collect(),
            _ => Vec::new(),
        }
    }

    fn page(lines: &[&str], cursor: Option<(usize, usize)>) -> Part {
        let (status, rows) = lines.split_last().unwrap();
        Part::Page(Page { rows: rows.iter().map(|l| Row { line: text::line(Ink::Normal, *l), ..Row::default() }).collect(), status: [text::line(Ink::Dim, *status)].into(), cursor, whole: true, numbers: 0 })
    }

    fn cells(lines: &[&str], paper: u8, cursor: Option<(usize, usize)>) -> Part {
        let columns = 20;
        let cells = lines.iter().flat_map(|l| l.chars().chain(core::iter::repeat(' ')).take(columns)).map(|letter| Cell { letter, paper, ink: 1, ..EMPTY }).collect();
        Part::Cells(Cells { columns, rows: lines.len(), cells, colours: [0, 0xFF_FFFF, 0xFF].into(), cursor, open: true, ..Cells::default() }.into())
    }

    #[test]
    fn letters_come_in_the_order_one_reads() {
        for part in [page(&["one two", "", "three", "below"], None), cells(&["one two", "", "three", "below"], 2, None)] {
            let mut s = Screen::new();
            s.go(&part, 1);
            assert_eq!(s.rows(&part), ["o", "", "", ""]);
            if let Some((Part::Cells(c), _)) = s.tube.coming() {
                assert!(c.cells.iter().all(|c| c.paper == 2), "the ground is there at once");
                assert_eq!(c.cursor, Some((0, 1)));
            }
            s.go(&part, 260);
            assert_eq!(s.rows(&part), ["one two", "", "", ""]);
            s.go(&part, 300);
            assert!(s.tube.coming().is_some());
            s.go(&part, 200);
            assert!(s.tube.coming().is_none());
            assert_eq!(s.ticks.iter().filter(|t| matches!(t, Tick::Letter(_))).count(), 16, "{:?}", s.ticks);
            assert_eq!(s.ticks.iter().filter(|t| matches!(t, Tick::Line)).count(), 2);
        }
    }

    #[test]
    fn what_scrolls_is_there_already() {
        let mut s = Screen::new();
        // With a line at the top that stays, as stories have it.
        let first = cells(&["Cellar     1", "It is dark.", "", ">look", "A lamp.", "A door.", ">"], 0, Some((6, 1)));
        s.go(&first, 5000);
        assert!(s.tube.coming().is_none());
        s.key(Pressed::Types);
        s.go(&cells(&["Cellar     1", "It is dark.", "", ">look", "A lamp.", "A door.", ">wait"], 0, Some((6, 5))), 1);
        assert!(s.tube.coming().is_none());
        let then = cells(&["Cellar     2", ">look", "A lamp.", "A door.", ">wait", "Time passes.", ">"], 0, Some((6, 1)));
        s.key(Pressed::Enter);
        s.go(&then, 1);
        assert_eq!(s.rows(&then), ["Cellar     2", ">look", "A lamp.", "A door.", ">wait", "", ""]);
        s.go(&then, 280);
        assert_eq!(s.rows(&then)[4..], [">wait", "Time p", ""]);
        // One line more before the rest is there: it goes on where it is.
        let more = cells(&["Cellar     3", "A lamp.", "A door.", ">wait", "Time passes.", ">wait", "Time passes."], 0, Some((6, 1)));
        s.go(&more, 100);
        assert_eq!(s.rows(&more)[..4], ["Cellar     2", "A lamp.", "A door.", ">wait"]);
        assert!("Time passes.".starts_with(&s.rows(&more)[4]) && !s.rows(&more)[4].is_empty());
        s.go(&more, 3000);
        assert!(s.tube.coming().is_none());
        // And back, as a text goes.
        s.go(&then, 1);
        assert_eq!(s.rows(&then)[2..4], ["A lamp.", "A door."]);
    }

    #[test]
    fn what_is_typed_is_there_at_once() {
        for of in [|c| page(&["a line", c, "", "Row 2, 5"], Some((1, c.len()))), |c| cells(&["a line", c, "", ""], 0, Some((1, c.len())))] {
            let mut s = Screen::new();
            s.go(&of(">"), 3000);
            s.ticks.clear();
            for line in [">a", ">ab wh", ">ab", ">xab"] {
                s.key(Pressed::Types);
                s.go(&of(line), 1);
                assert!(s.tube.coming().is_none(), "{line}");
                assert_eq!(core::mem::take(&mut s.ticks), [Tick::Key]);
            }
            // Long after the last key it is somebody else.
            s.go(&of(">xab"), 1000);
            s.go(&of(">xab and more"), 2);
            assert!(s.tube.coming().is_some());
            // The answer, too, and the next key shows all of it.
            s.key(Pressed::Enter);
            assert!(s.tube.coming().is_none());
        }
    }

    #[test]
    fn what_changes_all_the_time_isnt_left_behind() {
        // Each second another number in each of 20 rows: more than comes in a second.
        let of = |n: usize| {
            let lines: Vec<String> = (0..20).map(|r| format!("{r:2} busy {:04}", 1000 + n * 37 % 9000)).collect();
            cells(&lines.iter().map(String::as_str).collect::<Vec<_>>(), 0, None)
        };
        let mut s = Screen::new();
        s.go(&of(0), 20_000);
        let mut seen = [0; 20];
        for n in 1..200 {
            s.go(&of(n), 1000);
            for (row, words) in s.rows(&of(n)).iter().enumerate() {
                if let Some(from) = (seen[row]..=n).rev().find(|m| rows(&of(*m))[row] == *words) {
                    seen[row] = from;
                }
            }
            assert!(seen.iter().all(|at| at + 15 >= n), "{n}: {seen:?}");
        }
        // Once it rests all of it is there soon.
        s.go(&of(200), 20_000);
        assert!(s.tube.coming().is_none());
    }

    #[test]
    fn colours_take_no_time() {
        let mut s = Screen::new();
        s.go(&cells(&["one", "two"], 0, None), 3000);
        s.go(&cells(&["one", "two"], 2, None), 1);
        assert!(s.tube.coming().is_none());
        let mut s = Screen::new();
        let marked = |r| Part::Page(Page { rows: [Row { number: 12, line: text::line(Ink::Normal, "some words"), marked: r, cut: (false, true) }].into(), numbers: 3, ..Page::default() });
        s.go(&marked(0..0), 100);
        let Some((Part::Page(p), _)) = s.tube.coming() else { panic!() };
        assert_eq!((p.rows[0].number, p.rows[0].cut), (12, (false, false)));
        s.go(&marked(0..0), 3000);
        s.go(&marked(2..11), 1);
        assert!(s.tube.coming().is_none());
    }

    #[test]
    fn nothing_confuses_it() {
        let mut seed = 7u64;
        let mut dice = |n: usize| {
            seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            (seed >> 33) as usize % n
        };
        let words = ["", "a", "one two three", "~", "ein längerer Satz mit │", "    x", "}"];
        let mut s = Screen::new();
        for _ in 0..4000 {
            let mut some = |n: usize| (0..n).map(|_| words[dice(words.len())]).collect::<Vec<_>>();
            let (a, b) = (some(12), some(3));
            let rows = [1, 4, 12][dice(3)];
            let cursor = [None, Some((dice(14), dice(90)))][dice(2)];
            let part = match dice(4) {
                0 => cells(&a[..rows], dice(3) as u8, cursor),
                1 => page(&a[..rows.max(2)], cursor),
                2 => Part::Page(Page {
                    rows: a.iter().map(|l| Row { number: dice(20_000), line: text::line(Ink::Dim, *l), marked: dice(3)..dice(30), cut: (dice(2) > 0, false) }).collect(),
                    status: b.iter().map(|l| text::line(Ink::Dim, *l)).collect(), cursor, numbers: dice(6), whole: dice(2) > 0,
                }),
                // Fewer cells than it says.
                _ => Part::Cells(Cells { columns: dice(4), rows: dice(9), cells: vec![EMPTY; dice(9)], status: b.iter().map(|l| text::line(Ink::Dim, *l)).collect(), cursor, ..Cells::default() }.into()),
            };
            if dice(3) == 0 {
                s.key([Pressed::Types, Pressed::Enter, Pressed::Moves][dice(3)]);
            }
            let ms = [1, 30, 400, 60_000][dice(4)];
            s.go(&part, ms);
            if ms == 60_000 {
                assert!(s.tube.coming().is_none());
            }
            if let Some((shown, _)) = s.tube.coming() {
                assert!(super::cursor(shown).is_some() || matches!(shown, Part::Cells(_)));
                assert_eq!(rows_of(shown), rows_of(&part));
            }
        }
    }

    fn rows_of(part: &Part) -> (usize, usize) {
        match part {
            Part::Page(p) => (p.rows.len(), p.status.len()),
            Part::Cells(c) => (c.rows, c.status.len()),
            _ => (0, 0),
        }
    }
}
