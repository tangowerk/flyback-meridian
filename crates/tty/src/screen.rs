//! The letters on the screen, and what can be done with them.

use alloc::{vec, vec::Vec};
use core::ops::Range;

/// For PETSCII `letter` is the screen code, 128 up reversed, and 256 more for the set with small letters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub letter: char,
    pub ink: u8,
    pub paper: u8,
    pub underline: bool,
    pub blink: bool,
}

#[derive(Clone, Debug)]
pub struct Screen {
    columns: usize,
    rows: usize,
    cells: Vec<Cell>,
    /// Row and column. The column may be the number of columns: the line is full, and the next letter goes on below.
    pub(crate) row: usize,
    pub(crate) column: usize,
    pub(crate) shown: bool,
    /// Only these rows roll.
    pub(crate) region: Range<usize>,
    /// What an empty place looks like now.
    pub(crate) blank: Cell,
    /// Rows that rolled out at the top, for whoever wants to look back.
    gone: Vec<Vec<Cell>>,
    keeps: bool,
    pub(crate) small: bool,
}

/// Rows to look back at that wait for `Screen::take_gone`.
const MOST_GONE: usize = 1000;

impl Screen {
    pub(crate) fn new(columns: usize, rows: usize, ink: u8) -> Self {
        let (columns, rows) = (columns.max(1), rows.max(1));
        let blank = Cell { letter: ' ', ink, paper: 0, underline: false, blink: false };
        Self {
            columns, rows, cells: vec![blank; columns * rows], row: 0, column: 0, shown: true, region: 0..rows, blank, gone: Vec::new(), keeps: true, small: false,
        }
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Row by row.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Row and column, `None` if it is hidden.
    pub fn cursor(&self) -> Option<(usize, usize)> {
        self.shown.then(|| (self.row, self.column.min(self.columns - 1)))
    }

    /// Rows that have rolled out since the last time, the oldest first.
    pub fn take_gone(&mut self) -> Vec<Vec<Cell>> {
        core::mem::take(&mut self.gone)
    }

    pub(crate) fn keep_gone(&mut self, on: bool) {
        self.keeps = on;
    }

    pub(crate) fn swap(&mut self, other: &mut Vec<Cell>) {
        core::mem::swap(&mut self.cells, other);
    }

    pub(crate) fn empty(&self) -> Vec<Cell> {
        vec![self.blank; self.cells.len()]
    }

    fn at(&self, row: usize, column: usize) -> usize {
        row * self.columns + column
    }

    pub(crate) fn cell(&mut self, row: usize, column: usize) -> Option<&mut Cell> {
        let i = self.at(row, column);
        if column < self.columns { self.cells.get_mut(i) } else { None }
    }

    pub(crate) fn go(&mut self, row: usize, column: usize) {
        (self.row, self.column) = (row.min(self.rows - 1), column.min(self.columns - 1));
    }

    /// Empties these columns of a row.
    pub(crate) fn erase(&mut self, row: usize, columns: Range<usize>) {
        let (a, b) = (columns.start.min(self.columns), columns.end.min(self.columns));
        if row < self.rows && a < b {
            let (from, to) = (self.at(row, a), self.at(row, b));
            self.cells[from..to].fill(self.blank);
        }
    }

    pub(crate) fn erase_rows(&mut self, rows: Range<usize>) {
        rows.for_each(|r| self.erase(r, 0..self.columns));
    }

    /// Makes room for `n` cells at the cursor, or takes them out.
    pub(crate) fn shift(&mut self, row: usize, column: usize, n: usize, opens: bool) {
        if column >= self.columns {
            return;
        }
        let n = n.min(self.columns - column);
        let (from, end) = (self.at(row, column), self.at(row, 0) + self.columns);
        if opens {
            self.cells.copy_within(from..end - n, from + n);
            self.cells[from..from + n].fill(self.blank);
        } else {
            self.cells.copy_within(from + n..end, from);
            self.cells[end - n..end].fill(self.blank);
        }
    }

    /// These rows go up by `n`, or down.
    pub(crate) fn roll(&mut self, rows: Range<usize>, n: usize, up: bool) {
        let n = n.min(rows.len());
        if n == 0 {
            return;
        }
        let (from, end, by) = (rows.start * self.columns, rows.end * self.columns, n * self.columns);
        if up {
            if rows.start == 0 && self.keeps {
                self.gone.extend(self.cells[..by].chunks(self.columns).map(Vec::from));
                let much = self.gone.len().saturating_sub(MOST_GONE);
                self.gone.drain(..much);
            }
            self.cells.copy_within(from + by..end, from);
            self.cells[end - by..end].fill(self.blank);
        } else {
            self.cells.copy_within(from..end - by, from + by);
            self.cells[from..from + by].fill(self.blank);
        }
    }

    /// Rows from this one on to the end of those that roll: `n` go out, or come in.
    pub(crate) fn roll_from(&mut self, row: usize, n: usize, out: bool) {
        // Those are not to look back at.
        let keeps = core::mem::replace(&mut self.keeps, false);
        self.roll(row..self.region.end, n, out);
        self.keeps = keeps;
    }

    /// One row down; at the lower end everything rolls.
    pub(crate) fn feed(&mut self) {
        if self.row + 1 == self.region.end {
            self.roll(self.region.clone(), 1, true);
        } else if self.row + 1 < self.rows {
            self.row += 1;
        }
    }

    pub(crate) fn resize(&mut self, columns: usize, rows: usize) {
        let (columns, rows) = (columns.max(1), rows.max(1));
        // The row with the cursor stays in sight.
        let first = (self.row + 1).saturating_sub(rows);
        self.cells = fit(&self.cells, self.columns, first, columns, rows, self.blank);
        self.row = (self.row - first).min(rows - 1);
        self.column = self.column.min(columns - 1);
        (self.columns, self.rows, self.region) = (columns, rows, 0..rows);
    }
}

/// The cells of a screen of another size.
pub(crate) fn fit(old: &[Cell], width: usize, first: usize, columns: usize, rows: usize, blank: Cell) -> Vec<Cell> {
    let mut new = vec![blank; columns * rows];
    for (from, to) in old.chunks(width).skip(first).zip(new.chunks_mut(columns)) {
        let n = width.min(columns);
        to[..n].copy_from_slice(&from[..n]);
    }
    new
}
