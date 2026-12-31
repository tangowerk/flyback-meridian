//! The two windows of a story: above a grid that it writes into where it likes, below a text that runs on. The lower one keeps whole paragraphs and
//! where their lines begin, so that a screen of another width only has to break them anew, and a person can look back.

use alloc::{collections::VecDeque, string::String, vec, vec::Vec};
use luneo_beam_home::{Cell, Cells};

/// Letters of the lower window that are kept for looking back, and of one paragraph.
const MOST_LETTERS: usize = 40_000;
const LONGEST: usize = 4000;
/// Rows of the grid, whatever a story says.
const MOST_ROWS: usize = 100;

const REVERSE: u8 = 1;
const BOLD: u8 = 2;
const UNDERLINE: u8 = 4;

/// A way to look: the colour behind the letters, theirs and that of bright ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub name: &'static str,
    paper: u32,
    ink: u32,
    bright: u32,
    /// The tubes of old terminals have one colour: what a story wants besides isn't shown.
    pub is_mono: bool,
}

pub const THEMES: [Theme; 4] = [
    Theme { name: "white", paper: 0x00_0000, ink: 0xB8_B8B8, bright: 0xFF_FFFF, is_mono: false },
    Theme { name: "amber", paper: 0x0C_0600, ink: 0xE0_8A00, bright: 0xFF_C040, is_mono: true },
    Theme { name: "green", paper: 0x00_0A02, ink: 0x28_C840, bright: 0x90_FF98, is_mono: true },
    Theme { name: "blue", paper: 0x00_0080, ink: 0xC0_C0C8, bright: 0xFF_FFFF, is_mono: false },
];

/// The colours 2 to 12 of the standard, behind the three of the theme.
const COLOURS: [u32; 11] = [0x00_0000, 0xD8_1818, 0x18_B828, 0xE0_D000, 0x20_50D0, 0xC0_28B0, 0x10_B0B8, 0xF0_F0F0, 0xB0_B0B0, 0x88_8888, 0x58_5858];
/// Where they begin in the palette, as places of [`Cells::colours`].
const FIRST: u8 = 3;

/// How a letter looks. The colours are those of the standard, 0: the usual one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub style: u8,
    pub ink: u8,
    pub paper: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Glyph {
    letter: char,
    look: Look,
}

const EMPTY: Glyph = Glyph { letter: ' ', look: Look { style: 0, ink: 0, paper: 0 } };

/// Where a line begins: in which paragraph, counted from the first one there ever was, and at which letter of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    paragraph: u64,
    from: usize,
}

pub struct Screen {
    columns: usize,
    rows: usize,
    version: u8,
    /// Only up to version 3: the place, and two ways to say the rest.
    status: Option<(String, String, String)>,
    /// Rows of the grid, and how many are still seen of a larger one: what a story shows in between, until somebody has typed.
    upper: usize,
    tall: usize,
    grid: Vec<Glyph>,
    place: (usize, usize),
    is_upper: bool,
    look: Look,
    font: u16,
    /// Lines are broken between words.
    pub wraps: bool,
    paragraphs: VecDeque<Vec<Glyph>>,
    /// The number of the first one that is still there, and of the first line.
    first_paragraph: u64,
    lines: VecDeque<Line>,
    first_line: u64,
    letters: usize,
    /// The last space of the last line, from which it can be broken.
    space: Option<usize>,
    /// The first line that nobody has read yet, and the first one after the window was emptied.
    unread: u64,
    emptied: u64,
    /// The colour of the lower window.
    ground: u8,
    /// Lines that somebody has gone back.
    back: usize,
    pub changed: bool,
}

/// What somebody types right now, behind the text.
#[derive(Clone, Copy, Default)]
pub struct Typing<'a> {
    pub text: &'a [char],
    pub cursor: usize,
    pub is_open: bool,
}

/// Breaks a paragraph into lines: adds the beginning of each that a new letter makes necessary.
struct Breaker {
    columns: usize,
    wraps: bool,
}

impl Breaker {
    /// Where the next line begins, if this letter doesn't fit into the one that begins at `from`.
    fn next(&self, letter: char, at: usize, from: usize, space: &mut Option<usize>) -> Option<usize> {
        if letter == ' ' && self.wraps {
            // One at the end of a line doesn't need a place.
            *space = Some(at);
            return None;
        }
        if at - from < self.columns {
            return None;
        }
        let begin = space.take().map(|s| s + 1).filter(|s| *s > from).unwrap_or(at);
        // A word that is longer than a line.
        Some(if at - begin >= self.columns { at } else { begin })
    }
}

impl Screen {
    pub fn new(columns: usize, rows: usize, version: u8) -> Self {
        let mut screen = Self {
            columns: columns.clamp(20, 250), rows: rows.clamp(5, 200), version, status: None, upper: 0, tall: 0, grid: Vec::new(), place: (0, 0), is_upper: false, look: Look::default(), font: 1, wraps: true, paragraphs: VecDeque::new(), first_paragraph: 0,
            lines: VecDeque::new(), first_line: 0, letters: 0, space: None, unread: 0, emptied: 0, ground: 0, back: 0, changed: true,
        };
        screen.reset();
        screen
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    /// As at the beginning; what was said before can still be looked at.
    pub fn reset(&mut self) {
        (self.status, self.is_upper, self.look, self.font, self.wraps, self.ground) = (None, false, Look::default(), 1, true, 0);
        self.split(0);
        self.tall = 0;
        self.empty();
    }

    // Lines of the lower window.

    fn bar(&self) -> usize {
        (self.version <= 3) as usize
    }

    /// Rows that the lower window has.
    fn height(&self) -> usize {
        (self.rows - self.bar()).saturating_sub(self.upper).max(1)
    }

    fn end(&self) -> u64 {
        self.first_line + self.lines.len() as u64
    }

    fn last_line(&self) -> Line {
        self.lines.back().copied().unwrap_or(Line { paragraph: self.first_paragraph, from: 0 })
    }

    fn begin_paragraph(&mut self) {
        self.lines.push_back(Line { paragraph: self.first_paragraph + self.paragraphs.len() as u64, from: 0 });
        self.paragraphs.push_back(Vec::new());
        self.space = None;
        while self.letters + self.paragraphs.len() * 8 > MOST_LETTERS && self.paragraphs.len() > 1 {
            self.letters -= self.paragraphs.pop_front().map_or(0, |p| p.len());
            self.first_paragraph += 1;
            while self.lines.front().is_some_and(|l| l.paragraph < self.first_paragraph) {
                self.lines.pop_front();
                self.first_line += 1;
            }
        }
        (self.unread, self.emptied) = (self.unread.max(self.first_line), self.emptied.max(self.first_line));
    }

    fn put_below(&mut self, glyph: Glyph) {
        if glyph.letter == '\n' || self.paragraphs.back().is_none_or(|p| p.len() >= LONGEST) {
            self.begin_paragraph();
            if glyph.letter == '\n' {
                return;
            }
        }
        let line = self.last_line();
        let breaker = Breaker { columns: self.columns, wraps: self.wraps };
        let Some(paragraph) = self.paragraphs.back_mut() else { return };
        let from = breaker.next(glyph.letter, paragraph.len(), line.from, &mut self.space);
        paragraph.push(glyph);
        self.letters += 1;
        if let Some(from) = from {
            self.lines.push_back(Line { from, ..line });
        }
    }

    /// The lines of a paragraph, but the first one.
    fn broken(&self, paragraph: impl Iterator<Item = char>, mut found: impl FnMut(usize)) -> Option<usize> {
        let breaker = Breaker { columns: self.columns, wraps: self.wraps };
        let (mut from, mut space) = (0, None);
        for (at, letter) in paragraph.enumerate() {
            if let Some(next) = breaker.next(letter, at, from, &mut space) {
                from = next;
                found(from);
            }
        }
        space
    }

    /// Begins an empty window; what was there can be looked back at.
    fn empty(&mut self) {
        if self.paragraphs.back().is_none_or(|p| !p.is_empty()) {
            self.begin_paragraph();
        }
        self.emptied = self.end() - 1;
        self.unread = self.emptied;
        self.changed = true;
    }

    /// Another size: all of the text is broken anew.
    pub fn resize(&mut self, columns: usize, rows: usize) {
        let (columns, rows) = (columns.clamp(20, 250), rows.clamp(5, 200));
        let marks = [self.unread, self.emptied].map(|n| self.lines.get((n.saturating_sub(self.first_line)) as usize).copied());
        let mut grid = vec![EMPTY; columns * self.grid_rows()];
        for (row, old) in self.grid.chunks(self.columns).enumerate() {
            let n = columns.min(old.len());
            if let Some(new) = grid.get_mut(row * columns..row * columns + n) {
                new.copy_from_slice(&old[..n]);
            }
        }
        (self.grid, self.columns, self.rows, self.back, self.changed) = (grid, columns, rows, 0, true);
        let mut lines = VecDeque::new();
        let mut space = None;
        for (i, p) in self.paragraphs.iter().enumerate() {
            let paragraph = self.first_paragraph + i as u64;
            lines.push_back(Line { paragraph, from: 0 });
            space = self.broken(p.iter().map(|g| g.letter), |from| lines.push_back(Line { paragraph, from }));
        }
        (self.lines, self.space) = (lines, space);
        let place = |mark: Option<Line>| mark.and_then(|m| self.lines.iter().rposition(|l| l.paragraph < m.paragraph || l.paragraph == m.paragraph && l.from <= m.from));
        [self.unread, self.emptied] = marks.map(|m| self.first_line + place(m).unwrap_or(self.lines.len() - 1) as u64);
    }

    /// There is more than anybody could have read: the story waits.
    pub fn is_full(&self) -> bool {
        self.end() - self.unread > self.height() as u64
    }

    /// The next page, for whoever has read this one.
    pub fn turn_page(&mut self) {
        // The last row says that there is more.
        let page = (self.height() - 1).max(1) as u64;
        self.unread = (self.unread + page).min(self.end() - 1);
        self.changed = true;
    }

    /// Somebody is there, has read all of it and typed something.
    pub fn read(&mut self) {
        (self.unread, self.back, self.tall, self.changed) = (self.end() - 1, 0, self.upper, true);
    }

    /// Looks back so many lines, or on again.
    pub fn look_back(&mut self, lines: isize) {
        let most = (self.lines.len()).saturating_sub(self.height());
        self.back = self.back.saturating_add_signed(lines).min(most);
        self.changed = true;
    }

    pub fn page(&self) -> usize {
        self.height().saturating_sub(1).max(1)
    }

    pub fn is_back(&self) -> bool {
        self.back > 0
    }

    pub fn look_on(&mut self) {
        (self.back, self.changed) = (0, true);
    }

    // What a story does.

    pub fn put(&mut self, letter: char) {
        self.changed = true;
        let glyph = Glyph { letter, look: self.look };
        if !self.is_upper {
            return self.put_below(glyph);
        }
        let (row, column) = self.place;
        if letter == '\n' {
            self.place = (row + 1, 0);
            return;
        }
        if column < self.columns {
            if let Some(cell) = self.grid.get_mut(row * self.columns + column) {
                *cell = glyph;
            }
            self.place.1 += 1;
        }
    }

    pub fn set_status(&mut self, place: String, long: String, short: String) {
        let new = Some((place, long, short));
        if self.status != new {
            (self.status, self.changed) = (new, true);
        }
    }

    fn grid_rows(&self) -> usize {
        self.upper.max(self.tall)
    }

    pub fn split(&mut self, rows: usize) {
        let rows = rows.min(self.rows - self.bar()).min(MOST_ROWS);
        let before = self.upper;
        self.upper = rows;
        self.tall = self.tall.max(rows);
        self.grid.resize(self.grid_rows() * self.columns, EMPTY);
        if self.version == 3 {
            self.clear_grid(0, rows);
        } else if rows > before {
            // What an old box has left there isn't the story's any more.
            self.clear_grid(before, rows);
        }
        if self.place.0 >= rows {
            self.place = (0, 0);
        }
        self.changed = true;
    }

    fn clear_grid(&mut self, from: usize, to: usize) {
        let look = Look { style: 0, ..self.look };
        let columns = self.columns;
        let end = (to * columns).min(self.grid.len());
        if let Some(cells) = self.grid.get_mut(from * columns..end) {
            cells.fill(Glyph { letter: ' ', look });
        }
    }

    pub fn choose(&mut self, window: u16) {
        self.is_upper = window == 1;
        if self.is_upper {
            self.place = (0, 0);
        }
    }

    pub fn is_upper(&self) -> bool {
        self.is_upper
    }

    pub fn erase(&mut self, window: i16) {
        if window == -1 {
            self.tall = 0;
            self.split(0);
            self.is_upper = false;
        }
        if matches!(window, 1 | -2) {
            self.clear_grid(0, self.upper);
            self.tall = self.upper;
            self.place = (0, 0);
        }
        if matches!(window, -2..=0) {
            self.ground = self.look.paper;
            self.empty();
        }
        self.changed = true;
    }

    /// To the end of the row.
    pub fn erase_line(&mut self) {
        if self.is_upper {
            let (row, column) = self.place;
            let look = Look { style: 0, ..self.look };
            let from = row * self.columns + column.min(self.columns);
            if let Some(cells) = self.grid.get_mut(from..(row + 1) * self.columns) {
                cells.fill(Glyph { letter: ' ', look });
            }
            self.changed = true;
        }
    }

    /// From 1 on. Only the upper window knows places.
    pub fn go(&mut self, row: u16, column: u16) {
        if self.is_upper {
            self.place = ((row as usize).clamp(1, MOST_ROWS) - 1, (column as usize).clamp(1, self.columns) - 1);
        }
    }

    pub fn place(&self) -> (u16, u16) {
        if self.is_upper {
            return (self.place.0 as u16 + 1, self.place.1 as u16 + 1);
        }
        let line = self.last_line();
        let column = self.paragraphs.back().map_or(0, |p| p.len() - line.from.min(p.len()));
        (self.rows as u16, column.min(self.columns - 1) as u16 + 1)
    }

    /// 0: as usual, others come on top of each other.
    pub fn set_style(&mut self, style: u16) {
        self.look.style = if style == 0 { 0 } else { self.look.style | style as u8 & 0xF };
    }

    /// The font before; 0: there is no such font. All of them have one width.
    pub fn set_font(&mut self, font: u16) -> u16 {
        match font {
            0 => self.font,
            1 | 4 => core::mem::replace(&mut self.font, font),
            _ => 0,
        }
    }

    /// 0: as it is, 1: the usual one.
    pub fn set_colours(&mut self, ink: u16, paper: u16) {
        for (colour, to) in [(ink, &mut self.look.ink), (paper, &mut self.look.paper)] {
            match colour {
                1 => *to = 0,
                2..=12 => *to = colour as u8,
                _ => (),
            }
        }
    }

    /// Colours of 15 bits become the nearest one of the others.
    pub fn set_true_colours(&mut self, ink: u16, paper: u16) {
        let near = |c: u16| match c {
            0xFFFF => 1,
            0x8000.. => 0,
            _ => {
                let parts = [c & 0x1F, c >> 5 & 0x1F, c >> 10 & 0x1F].map(|p| p as i32 * 255 / 31);
                let far = |i: &usize| [16, 8, 0].iter().zip(parts).map(|(shift, p)| ((COLOURS[*i] >> shift & 0xFF) as i32 - p).pow(2)).sum::<i32>();
                (0..COLOURS.len()).min_by_key(far).map_or(1, |i| i as u16 + 2)
            }
        };
        self.set_colours(near(ink), near(paper));
    }

    // For whoever keeps a state.

    /// Takes this away from the end, if it is there: it will be typed again.
    pub fn take_back(&mut self, text: &str) {
        let count = text.chars().count();
        let Some(paragraph) = self.paragraphs.back_mut() else { return };
        let from = paragraph.len().saturating_sub(count);
        if count > 0 && paragraph[from..].iter().map(|g| g.letter).eq(text.chars()) {
            paragraph.truncate(from);
            self.letters -= count;
            while self.lines.len() > 1 && self.lines.back().is_some_and(|l| l.from > 0 && l.from >= from) {
                self.lines.pop_back();
            }
            self.space = None;
            self.changed = true;
        }
    }

    /// The last paragraph, which a line is typed behind.
    pub fn prompt(&self) -> String {
        self.paragraphs.back().map_or(String::new(), |p| p.iter().map(|g| g.letter).collect())
    }

    /// What is seen, as bytes: the grid, how the story writes, and the last paragraphs.
    pub fn keep(&self) -> Vec<u8> {
        let mut out = vec![1, self.upper as u8, self.columns as u8, self.look.style, self.look.ink, self.look.paper, self.ground, self.is_upper as u8, self.wraps as u8, self.place.0 as u8, self.place.1 as u8];
        let put = |out: &mut Vec<u8>, letter: char| out.extend(letter.encode_utf8(&mut [0; 4]).bytes());
        for g in &self.grid[..self.upper * self.columns] {
            out.extend([g.look.style, g.look.ink, g.look.paper]);
            put(&mut out, g.letter);
        }
        let since = self.lines.get(self.emptied.saturating_sub(self.first_line) as usize).map_or(0, |l| l.paragraph - self.first_paragraph) as usize;
        let from = since.max(self.paragraphs.len().saturating_sub(self.rows));
        for (i, p) in self.paragraphs.iter().enumerate().skip(from) {
            if i > from {
                out.push(b'\n');
            }
            let long = p.len().saturating_sub(LONGEST / 2);
            for g in &p[long..] {
                // Styles are lost, but not those of a title.
                put(&mut out, g.letter);
            }
        }
        out
    }

    /// Shows that again. `false`: it is damaged, and nothing was changed that matters.
    pub fn show(&mut self, kept: &[u8]) -> bool {
        let Some((head, mut rest)) = kept.split_at_checked(11).filter(|(h, _)| h[0] == 1) else { return false };
        let (upper, columns) = (head[1] as usize, head[2] as usize);
        let mut letter = |styles: usize| -> Option<(char, [u8; 3])> {
            let (look, more) = rest.split_at_checked(styles)?;
            let length = match more.first()? {
                0..=0x7F => 1,
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                _ => 4,
            };
            let (bytes, more) = more.split_at_checked(length)?;
            rest = more;
            let mut looks = [0; 3];
            looks[..styles].copy_from_slice(look);
            Some((core::str::from_utf8(bytes).ok()?.chars().next()?, looks))
        };
        self.reset();
        self.split(upper);
        for i in 0..upper * columns {
            let Some((c, look)) = letter(3) else { return false };
            let (row, column) = (i / columns, i % columns);
            if row < self.upper && column < self.columns && !c.is_control() {
                self.grid[row * self.columns + column] = Glyph { letter: c, look: sound(look) };
            }
        }
        while let Some((c, _)) = letter(0) {
            if c == '\n' || !c.is_control() {
                self.put_below(Glyph { letter: c, look: Look::default() });
            }
        }
        self.look = sound([head[3], head[4], head[5]]);
        self.ground = sound([0, 0, head[6]]).paper;
        (self.is_upper, self.wraps) = (head[7] != 0, head[8] != 0);
        self.place = (head[9] as usize, (head[10] as usize).min(self.columns - 1));
        // It was read before.
        self.unread = self.end() - 1;
        true
    }

    // The picture.

    fn cell(&self, glyph: Glyph, theme: &Theme, ground: u8) -> Cell {
        let Look { style, ink, paper } = glyph.look;
        let bright = style & BOLD != 0;
        let (mut front, mut behind) = (if bright { 2 } else { 1 }, 0);
        let mut reverse = style & REVERSE != 0;
        let light = |c: u8, usual: u32| (2..=12).contains(&c).then(|| COLOURS[c as usize - 2]).map_or(usual, |c| (c >> 16 & 0xFF) + 2 * (c >> 8 & 0xFF) + (c & 0xFF));
        if theme.is_mono {
            // Dark letters on something light are the other way round.
            reverse ^= light(ink, 700) < light(if paper == 0 { ground } else { paper }, 0);
        } else {
            if ink != 0 {
                front = FIRST + ink - 2;
            }
            match (paper, ground) {
                (0, 0) => (),
                (0, g) => behind = FIRST + g - 2,
                (p, _) => behind = FIRST + p - 2,
            }
        }
        if reverse {
            (front, behind) = (behind, front);
        }
        Cell { letter: glyph.letter, ink: front, paper: behind, underline: style & UNDERLINE != 0, blink: false }
    }

    /// All of it as a screen of cells. `more`: the last row says so.
    pub fn draw(&self, theme: &Theme, typing: Typing, more: bool) -> Cells {
        let (columns, rows) = (self.columns, self.rows);
        let empty = self.cell(EMPTY, theme, self.ground);
        let mut cells = vec![empty; columns * rows];
        let row = |n: usize| n * columns..(n + 1) * columns;
        if self.bar() > 0 {
            let look = Look { style: REVERSE, ..Look::default() };
            let (place, long, short) = self.status.as_ref().map_or(("", "", ""), |s| (&s.0, &s.1, &s.2));
            let room = |right: &str| place.chars().count() + right.chars().count() + 4 <= columns;
            let right = if room(long) { long } else { short };
            let from = columns.saturating_sub(right.chars().count() + 1);
            let left = place.chars().take(from.saturating_sub(2));
            let mut bar: Vec<char> = core::iter::once(' ').chain(left).collect();
            bar.resize(from, ' ');
            bar.extend(right.chars().chain([' ']));
            cells[row(0)].iter_mut().zip(bar).for_each(|(cell, letter)| *cell = self.cell(Glyph { letter, look }, theme, 0));
        }
        let top = self.bar() + self.upper;
        let height = (rows - self.bar()).saturating_sub(self.upper);
        let mut cursor = None;
        // The last paragraph with what is typed behind it.
        let last = self.last_line();
        let typed = Look { style: if theme.is_mono { BOLD } else { self.look.style | BOLD }, ..self.look };
        let mut end: Vec<Glyph> = self.paragraphs.back().cloned().unwrap_or_default();
        let before = end.len();
        end.extend(typing.text.iter().map(|c| Glyph { letter: *c, look: typed }));
        let mut lines: Vec<Line> = self.lines.iter().take_while(|l| l.paragraph < last.paragraph).copied().collect();
        lines.push(Line { from: 0, ..last });
        self.broken(end.iter().map(|g| g.letter), |from| lines.push(Line { from, ..last }));
        let at = before + typing.cursor;
        let mut cursor_line = lines.iter().rposition(|l| l.paragraph < last.paragraph || l.from <= at).unwrap_or(0);
        let mut cursor_column = at - lines[cursor_line].from.min(at);
        if cursor_column >= columns {
            // Behind a full line.
            (cursor_line, cursor_column) = (cursor_line + 1, 0);
            if cursor_line == lines.len() {
                lines.push(Line { from: end.len(), ..last });
            }
        }
        let first = self.first_line;
        let since = (self.emptied - first) as usize;
        let shown = if more { height.saturating_sub(1) } else { height };
        let begin = if more {
            (self.unread - first) as usize
        } else {
            let begin = lines.len().saturating_sub(height);
            // Newer stories begin at the top of an empty window.
            let begin = if self.back == 0 { begin.max(since.min(lines.len())) } else { begin };
            begin.saturating_sub(self.back)
        };
        let below = if self.version <= 4 && !more { shown.saturating_sub(lines.len() - begin) } else { 0 };
        for (i, line) in lines.iter().enumerate().skip(begin).take(shown - below) {
            let paragraph = if line.paragraph == last.paragraph { Some(&end) } else { self.paragraphs.get((line.paragraph - self.first_paragraph) as usize) };
            let to = lines.get(i + 1).filter(|n| n.paragraph == line.paragraph).map_or(usize::MAX, |n| n.from);
            let glyphs = paragraph.map_or(&[][..], |p| &p[line.from.min(p.len())..to.min(p.len())]);
            let place = top + below + i - begin;
            cells[row(place)].iter_mut().zip(glyphs).for_each(|(cell, g)| *cell = self.cell(*g, theme, self.ground));
            if i == cursor_line && typing.is_open {
                cursor = Some((place, cursor_column));
            }
        }
        if more && height > 0 {
            let words = "[MORE]".chars().map(|letter| Glyph { letter, look: Look { style: REVERSE, ..Look::default() } });
            cells[row(rows - 1)].iter_mut().zip(words).for_each(|(cell, g)| *cell = self.cell(g, theme, self.ground));
            cursor = Some((rows - 1, 6));
        }
        // What is left of a box lies over the text.
        for (n, line) in self.grid.chunks(columns).enumerate().take(rows - self.bar()) {
            if n < self.upper || line.iter().any(|g| g.letter != ' ' || g.look.style & REVERSE != 0) {
                cells[row(self.bar() + n)].iter_mut().zip(line).for_each(|(cell, g)| *cell = self.cell(*g, theme, 0));
            }
        }
        if self.is_upper && typing.is_open && !more {
            let (r, c) = (self.place.0 + self.bar(), self.place.1);
            for (i, letter) in typing.text.iter().enumerate() {
                if let Some(cell) = cells.get_mut(r * columns + c + i).filter(|_| c + i < columns) {
                    *cell = self.cell(Glyph { letter: *letter, look: typed }, theme, 0);
                }
            }
            cursor = Some((r.min(rows - 1), (c + typing.cursor).min(columns - 1)));
        }
        let colours = [theme.paper, theme.ink, theme.bright].into_iter().chain(COLOURS).collect();
        Cells { columns, rows, cells, colours, border: if self.ground == 0 || theme.is_mono { theme.paper } else { COLOURS[self.ground as usize - 2] }, cursor, open: true, ..Cells::default() }
    }

    /// Rows as text, for tests.
    pub fn rows_of(cells: &Cells) -> Vec<String> {
        (0..cells.rows).map(|r| cells.text(r)).collect()
    }
}

/// A look from a file: only colours that there are.
fn sound([style, ink, paper]: [u8; 3]) -> Look {
    let colour = |c: u8| if (2..=12).contains(&c) { c } else { 0 };
    Look { style: style & 0xF, ink: colour(ink), paper: colour(paper) }
}
