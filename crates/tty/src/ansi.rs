//! Escape sequences, as PCs, xterm and the Amiga know them.

use crate::{Held, Key, Kind, Mouse, MouseAct, MouseButton, Said, letters, palette, screen::{Cell, Screen, fit}};
use alloc::{format, string::String, vec, vec::Vec};

const MOST_NUMBERS: usize = 32;
const LONGEST_WORDS: usize = 1000;
const TAB: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum At {
    #[default]
    Text,
    Escape,
    /// ESC and one of ` ()*+#%`: another byte follows.
    Sign(u8),
    Control,
    /// Words for the terminal, like its title, up to BEL or ST.
    Words,
    /// Such ones that nobody wants to know.
    Skipped,
    /// ESC within them.
    WordsEscape,
    /// Music for the PC's loudspeaker, up to SO.
    Music,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    ink: u8,
    paper: u8,
    bold: bool,
    underline: bool,
    blink: bool,
    reverse: bool,
    hidden: bool,
}

const PLAIN: Look = Look { ink: 7, paper: 0, bold: false, underline: false, blink: false, reverse: false, hidden: false };

#[derive(Clone, Copy)]
struct Saved {
    row: usize,
    column: usize,
    look: Look,
    origin: bool,
    lines: [bool; 2],
    set: usize,
}

const START: Saved = Saved { row: 0, column: 0, look: PLAIN, origin: false, lines: [false; 2], set: 0 };

/// The cells of the other screen, and how many columns they have.
type Other = (Vec<Cell>, usize);

pub struct Ansi {
    kind: Kind,
    at: At,
    numbers: Vec<u16>,
    /// After which ones a `:` stood.
    joined: u32,
    /// `?` and the like in front, and what stands before the last letter.
    private: u8,
    sign: u8,
    words: Vec<u8>,
    utf8: (u32, u8, u32),
    pc: Vec<char>,
    look: Look,
    saved: Saved,
    /// While the second screen is on: the first one.
    other: Option<Other>,
    /// Lines instead of small letters, for both sets, and which of them is on.
    lines: [bool; 2],
    set: usize,
    /// Columns where Tab stops; `None`: every eighth.
    tabs: Option<Vec<usize>>,
    /// For `CSI b`, which repeats it.
    last: Option<char>,
    insert: bool,
    origin: bool,
    wraps: bool,
    /// LF goes to the beginning of the line, too.
    returns: bool,
    /// Bright papers instead of blinking.
    bright: bool,
    arrows: bool,
    pub brackets: bool,
    /// Which mouse mode is on, 0: none. And whether places are written as numbers.
    mouse: u16,
    numbered: bool,
    /// The wheel moves the cursor in the second screen.
    wheel: bool,
}

impl Ansi {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind, at: At::Text, numbers: Vec::new(), joined: 0, private: 0, sign: 0, words: Vec::new(), utf8: (0, 0, 0), pc: letters::all_pc(), look: PLAIN, saved: START, other: None,
            lines: [false; 2], set: 0, tabs: None, last: None, insert: false, origin: false, wraps: true, returns: false, bright: false, arrows: false, brackets: false, mouse: 0, numbered: false, wheel: true,
        }
    }

    fn is_modern(&self) -> bool {
        self.kind == Kind::Xterm
    }

    pub fn byte(&mut self, b: u8, s: &mut Screen, said: &mut Said) {
        match self.at {
            At::Music => {
                if b == 14 {
                    self.at = At::Text;
                }
                return;
            }
            At::Words | At::Skipped | At::WordsEscape => return self.word(b, said),
            _ => (),
        }
        match b {
            // They work also in the middle of a sequence.
            0x1B => (self.at, self.utf8.1) = (At::Escape, 0),
            0x18 | 0x1A if self.at != At::Text => self.at = At::Text,
            0..0x20 if self.at == At::Text || self.is_modern() || matches!(b, 7..=13) => self.control(b, s, said),
            _ => match self.at {
                At::Escape => self.escape(b, s, said),
                At::Sign(sign) => {
                    self.at = At::Text;
                    self.signed(sign, b, s);
                }
                At::Control => self.parameter(b, s, said),
                _ => self.text(b, s, said),
            },
        }
    }

    fn word(&mut self, b: u8, said: &mut Said) {
        let ends = b == 7 || b == 0x9C && !self.is_modern() || self.at == At::WordsEscape && b == b'\\' || matches!(b, 0x18 | 0x1A);
        match b {
            _ if ends => {
                self.at = At::Text;
                let words = core::mem::take(&mut self.words);
                if let Some((b"0" | b"2", title)) = words.iter().position(|b| *b == b';').map(|i| (&words[..i], &words[i + 1..])) {
                    let title = if self.is_modern() { String::from_utf8_lossy(title).into_owned() } else { title.iter().map(|b| self.pc[*b as usize]).collect() };
                    said.title = Some(title.chars().filter(|c| !c.is_control()).collect());
                }
            }
            0x1B => self.at = At::WordsEscape,
            _ => {
                if self.at == At::WordsEscape {
                    self.at = At::Skipped;
                    self.words.clear();
                }
                if self.at == At::Words && self.words.len() < LONGEST_WORDS {
                    self.words.push(b);
                }
            }
        }
    }

    fn control(&mut self, b: u8, s: &mut Screen, said: &mut Said) {
        match b {
            7 => said.bell = true,
            8 => s.column = s.column.min(s.columns() - 1).saturating_sub(1),
            9 => self.tab(1, s),
            10 | 11 if !matches!((b, self.kind), (11, Kind::Ansi)) => self.line_feed(s),
            12 if self.is_modern() => self.line_feed(s),
            12 => {
                s.erase_rows(0..s.rows());
                s.go(0, 0);
            }
            13 => s.column = 0,
            14 | 15 if self.kind != Kind::Ansi => self.set = (b == 14) as usize,
            0 => (),
            _ if self.kind == Kind::Ansi => self.put(self.pc[b as usize], s),
            _ => (),
        }
    }

    fn line_feed(&mut self, s: &mut Screen) {
        if self.returns {
            s.column = 0;
        }
        // A full line stays full.
        s.feed();
    }

    fn tab(&mut self, n: usize, s: &mut Screen) {
        let last = s.columns() - 1;
        for _ in 0..n.min(s.columns()) {
            let from = s.column.min(last);
            s.column = match &self.tabs {
                Some(tabs) => tabs.iter().copied().find(|t| *t > from).unwrap_or(last),
                None => (from / TAB + 1) * TAB,
            }.min(last);
        }
    }

    fn tab_back(&mut self, n: usize, s: &mut Screen) {
        for _ in 0..n.min(s.columns()) {
            let from = s.column.min(s.columns() - 1);
            s.column = match &self.tabs {
                Some(tabs) => tabs.iter().rev().copied().find(|t| *t < from).unwrap_or(0),
                None => from.saturating_sub(1) / TAB * TAB,
            };
        }
    }

    fn text(&mut self, b: u8, s: &mut Screen, said: &mut Said) {
        match self.kind {
            Kind::Xterm => self.unicode(b, s),
            // One byte for ESC and [, and the like.
            Kind::Amiga if (0x80..0xA0).contains(&b) => self.escape(b - 0x40, s, said),
            Kind::Amiga => self.put(self.drawn(b as char), s),
            _ => self.put(self.pc[b as usize], s),
        }
    }

    fn drawn(&self, c: char) -> char {
        if self.lines[self.set] { letters::line(c) } else { c }
    }

    fn unicode(&mut self, b: u8, s: &mut Screen) {
        let (code, left, least) = self.utf8;
        if left > 0 && b & 0xC0 == 0x80 {
            let code = code << 6 | (b & 0x3F) as u32;
            self.utf8 = (code, left - 1, least);
            if left == 1 {
                self.put(char::from_u32(code).filter(|_| code >= least).unwrap_or('\u{FFFD}'), s);
            }
            return;
        }
        if left > 0 {
            // It was broken off.
            self.utf8.1 = 0;
            self.put('\u{FFFD}', s);
        }
        match b {
            0x7F => (),
            0..0x80 => self.put(self.drawn(b as char), s),
            0xC2..0xE0 => self.utf8 = ((b & 0x1F) as u32, 1, 0x80),
            0xE0..0xF0 => self.utf8 = ((b & 0x0F) as u32, 2, 0x800),
            0xF0..0xF5 => self.utf8 = ((b & 0x07) as u32, 3, 0x10000),
            _ => self.put('\u{FFFD}', s),
        }
    }

    fn cell(&self, letter: char) -> Cell {
        let l = self.look;
        let ink = if l.bold && l.ink < 8 { l.ink + 8 } else { l.ink };
        let (blink, paper) = if l.blink && self.bright && l.paper < 8 { (false, l.paper + 8) } else { (l.blink, l.paper) };
        let (ink, paper) = if l.reverse { (paper, ink) } else { (ink, paper) };
        Cell { letter, ink: if l.hidden { paper } else { ink }, paper, underline: l.underline, blink }
    }

    fn put(&mut self, c: char, s: &mut Screen) {
        let width = if self.is_modern() { letters::width(c).min(s.columns()) } else { 1 };
        if width == 0 {
            return;
        }
        self.last = Some(c);
        if s.column + width > s.columns() {
            if self.wraps {
                s.column = 0;
                s.feed();
            } else {
                s.column = s.columns() - width;
            }
        }
        let (row, column) = (s.row, s.column);
        if self.insert {
            s.shift(row, column, width, true);
        }
        let cell = self.cell(c);
        // Half of a wide letter is none.
        if self.is_modern() && column > 0 && let Some(before) = s.cell(row, column - 1).filter(|b| letters::width(b.letter) == 2) {
            before.letter = ' ';
        }
        for i in 0..width {
            if let Some(place) = s.cell(row, column + i) {
                *place = Cell { letter: if i == 0 { c } else { ' ' }, ..cell };
            }
        }
        s.column += width;
        // PCs don't wait for the next letter.
        if s.column == s.columns() && self.kind == Kind::Ansi {
            if self.wraps {
                s.column = 0;
                s.feed();
            } else {
                s.column -= 1;
            }
        }
    }

    fn escape(&mut self, b: u8, s: &mut Screen, said: &mut Said) {
        self.at = At::Text;
        match b {
            b'[' => {
                (self.at, self.private, self.sign, self.joined) = (At::Control, 0, 0, 0);
                self.numbers.clear();
            }
            b']' => {
                self.words.clear();
                self.at = At::Words;
            }
            b'P' | b'X' | b'^' | b'_' => {
                self.words.clear();
                self.at = At::Skipped;
            }
            b' ' | b'(' | b')' | b'*' | b'+' | b'#' | b'%' => self.at = At::Sign(b),
            b'7' => self.save(s),
            b'8' => self.restore(s),
            b'D' => s.feed(),
            b'E' => {
                s.column = 0;
                s.feed();
            }
            b'H' => {
                let column = s.column.min(s.columns() - 1);
                let tabs = self.tabs.get_or_insert_with(|| (0..s.columns()).step_by(TAB).collect());
                if let Err(i) = tabs.binary_search(&column) {
                    tabs.insert(i, column);
                }
            }
            b'M' if s.row == s.region.start => s.roll(s.region.clone(), 1, false),
            b'M' => s.row = s.row.saturating_sub(1),
            b'Z' => self.who(said),
            b'c' => self.reset(s),
            _ => (),
        }
    }

    fn signed(&mut self, sign: u8, b: u8, s: &mut Screen) {
        match (sign, b) {
            (b'(' | b')', _) => self.lines[(sign == b')') as usize] = b == b'0',
            (b'#', b'8') => {
                for row in 0..s.rows() {
                    for column in 0..s.columns() {
                        if let Some(cell) = s.cell(row, column) {
                            *cell = Cell { letter: 'E', ink: PLAIN.ink, paper: 0, underline: false, blink: false };
                        }
                    }
                }
                s.region = 0..s.rows();
                s.go(0, 0);
            }
            _ => (),
        }
    }

    fn reset(&mut self, s: &mut Screen) {
        self.leave_other(s);
        *self = Self::new(self.kind);
        (s.region, s.shown) = (0..s.rows(), true);
        s.blank = self.blank();
        s.erase_rows(0..s.rows());
        s.go(0, 0);
    }

    fn blank(&self) -> Cell {
        // Empty places have the paper that is on, but nothing else.
        let paper = if self.look.blink && self.bright && self.look.paper < 8 { self.look.paper + 8 } else { self.look.paper };
        Cell { letter: ' ', ink: PLAIN.ink, paper, underline: false, blink: false }
    }

    fn save(&mut self, s: &Screen) {
        self.saved = Saved { row: s.row, column: s.column, look: self.look, origin: self.origin, lines: self.lines, set: self.set };
    }

    fn restore(&mut self, s: &mut Screen) {
        let saved = self.saved;
        (self.look, self.origin, self.lines, self.set) = (saved.look, saved.origin, saved.lines, saved.set);
        (s.row, s.column) = (saved.row.min(s.rows() - 1), saved.column.min(s.columns()));
        s.blank = self.blank();
    }

    fn who(&self, said: &mut Said) {
        said.back.extend(b"\x1B[?1;2c");
    }

    fn parameter(&mut self, b: u8, s: &mut Screen, said: &mut Said) {
        match b {
            b'0'..=b'9' => {
                if self.numbers.is_empty() {
                    self.numbers.push(0);
                }
                if let Some(n) = self.numbers.last_mut() {
                    *n = n.saturating_mul(10).saturating_add((b - b'0') as u16);
                }
            }
            b';' | b':' => {
                if self.numbers.is_empty() {
                    self.numbers.push(0);
                }
                if self.numbers.len() < MOST_NUMBERS {
                    if b == b':' {
                        self.joined |= 1 << self.numbers.len();
                    }
                    self.numbers.push(0);
                }
            }
            b'<'..=b'?' if self.numbers.is_empty() => self.private = b,
            b' '..=b'/' => self.sign = b,
            b'@'..=b'~' => {
                self.at = At::Text;
                self.act(b, s, said);
            }
            _ => self.at = At::Text,
        }
    }

    /// The number at this place, 1 if there is none.
    fn n(&self, i: usize) -> usize {
        self.numbers.get(i).copied().filter(|n| *n > 0).unwrap_or(1) as usize
    }

    fn first(&self) -> u16 {
        self.numbers.first().copied().unwrap_or(0)
    }

    fn act(&mut self, b: u8, s: &mut Screen, said: &mut Said) {
        let (rows, columns) = (s.rows(), s.columns());
        let column = s.column.min(columns - 1);
        let n = self.n(0);
        match (self.private, self.sign, b) {
            (b'?', 0, b'h' | b'l') => {
                for mode in core::mem::take(&mut self.numbers) {
                    self.mode(mode, b == b'h', s);
                }
                return;
            }
            (b'?', 0, b'n') if self.first() == 6 => return said.back.extend(format!("\x1B[?{};{}R", s.row + 1, column + 1).bytes()),
            (b'>', 0, b'c') => return said.back.extend(b"\x1B[>0;10;0c"),
            (0, b'!', b'p') => {
                (self.look, self.insert, self.origin, self.wraps, self.arrows, self.lines, self.set) = (PLAIN, false, false, true, false, [false; 2], 0);
                (s.region, s.shown, self.saved, s.blank) = (0..rows, true, START, self.blank());
                return;
            }
            (0, 0, _) => (),
            _ => return,
        }
        // Up and down stay within the rows that roll, if they begin there.
        let top = if s.row >= s.region.start { s.region.start } else { 0 };
        let bottom = if s.row < s.region.end { s.region.end } else { rows } - 1;
        match b {
            b'@' => {
                s.shift(s.row, column, n, true);
                s.column = column;
            }
            b'A' | b'F' => {
                s.row = s.row.saturating_sub(n).max(top);
                s.column = if b == b'F' { 0 } else { column };
            }
            b'e' => (s.row, s.column) = ((s.row + n).min(rows - 1), column),
            b'B' | b'E' => {
                s.row = (s.row + n).min(bottom);
                s.column = if b == b'E' { 0 } else { column };
            }
            b'C' | b'a' => s.column = (column + n).min(columns - 1),
            b'D' => s.column = column.saturating_sub(n),
            b'G' | b'`' => s.column = (n - 1).min(columns - 1),
            b'H' | b'f' | b'd' => {
                let to = n - 1 + if self.origin { s.region.start } else { 0 };
                let last = if self.origin { s.region.end - 1 } else { rows - 1 };
                s.go(to.min(last), if b == b'd' { column } else { self.n(1) - 1 });
            }
            b'I' => self.tab(n, s),
            b'Z' => self.tab_back(n, s),
            b'J' => match self.first() {
                0 => {
                    s.erase(s.row, column..columns);
                    s.erase_rows(s.row + 1..rows);
                }
                1 => {
                    s.erase_rows(0..s.row);
                    s.erase(s.row, 0..column + 1);
                }
                2 => {
                    s.erase_rows(0..rows);
                    // As ANSI.SYS did it.
                    if !self.is_modern() {
                        s.go(0, 0);
                    }
                }
                _ => (),
            },
            b'K' => match self.first() {
                0 => s.erase(s.row, column..columns),
                1 => s.erase(s.row, 0..column + 1),
                2 => s.erase(s.row, 0..columns),
                _ => (),
            },
            b'L' | b'M' if s.region.contains(&s.row) => {
                s.roll_from(s.row, n, b == b'M');
                if self.is_modern() {
                    s.column = 0;
                }
            }
            b'N' | b'|' if self.kind == Kind::Ansi => self.at = At::Music,
            b'P' => {
                s.shift(s.row, column, n, false);
                s.column = column;
            }
            b'S' => s.roll(s.region.clone(), n, true),
            b'T' if self.numbers.len() < 2 => s.roll(s.region.clone(), n, false),
            b'X' => s.erase(s.row, column..column.saturating_add(n)),
            b'b' => {
                // More than a line of it nobody needs, and a few bytes would be the work of thousands.
                if let Some(c) = self.last {
                    (0..n.min(columns)).for_each(|_| self.put(c, s));
                }
            }
            b'c' if self.first() == 0 => self.who(said),
            b'g' => match self.first() {
                0 => self.tabs.get_or_insert_with(|| (0..columns).step_by(TAB).collect()).retain(|t| *t != column),
                3 => self.tabs = Some(Vec::new()),
                _ => (),
            },
            b'h' | b'l' => {
                for mode in &self.numbers {
                    match mode {
                        4 => self.insert = b == b'h',
                        20 => self.returns = b == b'h',
                        _ => (),
                    }
                }
            }
            b'm' => {
                self.colour();
                s.blank = self.blank();
            }
            b'n' => match self.first() {
                5 => said.back.extend(b"\x1B[0n"),
                6 => {
                    let row = s.row - if self.origin { s.region.start.min(s.row) } else { 0 };
                    said.back.extend(format!("\x1B[{};{}R", row + 1, column + 1).bytes());
                }
                // How large the screen is, as some BBS systems ask.
                255 if self.kind == Kind::Ansi => said.back.extend(format!("\x1B[{rows};{columns}R").bytes()),
                _ => (),
            },
            b'r' => {
                let (from, to) = (n - 1, self.numbers.get(1).copied().filter(|n| *n > 0).map_or(rows, |n| (n as usize).min(rows)));
                if from + 1 < to {
                    s.region = from..to;
                    s.go(if self.origin { from } else { 0 }, 0);
                }
            }
            b's' => self.save(s),
            b'u' if self.is_modern() => self.restore(s),
            // Only the place, not the colours.
            b'u' => (s.row, s.column) = (self.saved.row.min(rows - 1), self.saved.column.min(columns - 1)),
            b't' if self.first() == 18 => said.back.extend(format!("\x1B[8;{rows};{columns}t").bytes()),
            _ => (),
        }
    }

    fn mode(&mut self, mode: u16, on: bool, s: &mut Screen) {
        match mode {
            1 => self.arrows = on,
            6 => {
                self.origin = on;
                s.go(if on { s.region.start } else { 0 }, 0);
            }
            7 => self.wraps = on,
            25 => s.shown = on,
            33 => {
                self.bright = on;
                s.blank = self.blank();
            }
            47 | 1047 => if on { self.enter_other(s) } else { self.leave_other(s) },
            1048 => if on { self.save(s) } else { self.restore(s) },
            1049 if on => {
                self.save(s);
                self.enter_other(s);
                s.erase_rows(0..s.rows());
            }
            1049 => {
                self.leave_other(s);
                self.restore(s);
            }
            2004 => self.brackets = on,
            9 | 1000 | 1002 | 1003 => self.mouse = if on { mode } else { 0 },
            1006 => self.numbered = on,
            1007 => self.wheel = on,
            _ => (),
        }
    }

    fn enter_other(&mut self, s: &mut Screen) {
        if self.other.is_none() && self.is_modern() {
            let mut cells = s.empty();
            s.swap(&mut cells);
            s.keep_gone(false);
            self.other = Some((cells, s.columns()));
        }
    }

    fn leave_other(&mut self, s: &mut Screen) {
        if let Some((cells, width)) = self.other.take() {
            // It may have got another size by now.
            let mut cells = fit(&cells, width, 0, s.columns(), s.rows(), self.blank());
            s.swap(&mut cells);
            s.keep_gone(true);
        }
    }

    fn colour(&mut self) {
        let numbers = core::mem::take(&mut self.numbers);
        let numbers = if numbers.is_empty() { vec![0] } else { numbers };
        let mut i = 0;
        while let Some(n) = numbers.get(i).copied() {
            i += 1;
            // `4:3`: what belongs to a number.
            let own = (i..numbers.len()).take_while(|i| self.joined >> i & 1 == 1).count();
            let l = &mut self.look;
            match n {
                0 => *l = PLAIN,
                1 => l.bold = true,
                4 => l.underline = own == 0 || numbers[i] > 0,
                5 | 6 => l.blink = true,
                7 => l.reverse = true,
                8 => l.hidden = true,
                21 if self.kind == Kind::Xterm => l.underline = true,
                21 | 22 => l.bold = false,
                24 => l.underline = false,
                25 => l.blink = false,
                27 => l.reverse = false,
                28 => l.hidden = false,
                30..=37 => l.ink = n as u8 - 30,
                39 => l.ink = PLAIN.ink,
                40..=47 => l.paper = n as u8 - 40,
                49 => l.paper = PLAIN.paper,
                90..=97 => l.ink = n as u8 - 90 + 8,
                100..=107 => l.paper = n as u8 - 100 + 8,
                38 | 48 => {
                    let rest = &numbers[i..if own > 0 { i + own } else { numbers.len() }];
                    let (colour, used) = match rest {
                        [5, n, ..] => (Some(*n as u8), 2),
                        // With colons a place for the kind of colours stands before them.
                        [2, _, r, g, b, ..] if own >= 5 => (Some(self.nearest([*r, *g, *b])), 5),
                        [2, r, g, b, ..] => (Some(self.nearest([*r, *g, *b])), 4),
                        _ => (None, rest.len()),
                    };
                    if let Some(c) = colour {
                        let c = if self.kind == Kind::Xterm || c < 16 { c } else { palette::nearest(bytes(palette::xterm(c)), (0..).zip(palette::VGA)) };
                        if n == 38 { self.look.ink = c } else { self.look.paper = c }
                    }
                    if own == 0 {
                        i += used;
                    }
                }
                _ => (),
            }
            i += own;
        }
    }

    /// Among those that stay the same on every terminal, for 256 colours.
    fn nearest(&self, rgb: [u16; 3]) -> u8 {
        let rgb = rgb.map(|c| c.min(255) as u8);
        if self.kind == Kind::Xterm { palette::nearest(rgb, (16..=255).map(|n| (n, palette::xterm(n)))) } else { palette::nearest(rgb, (0..).zip(palette::VGA)) }
    }

    pub fn wants_mouse(&self) -> bool {
        self.mouse != 0
    }

    pub fn mouse(&self, mouse: Mouse, (columns, rows): (usize, usize)) -> Vec<u8> {
        let Mouse { row, column, act, held } = mouse;
        if self.mouse == 0 {
            // As xterm does it: three lines.
            return match act {
                MouseAct::Wheel { up } if self.wheel && self.other.is_some() => self.key(if up { Key::Up } else { Key::Down }, Held::default()).repeat(3),
                _ => Vec::new(),
            };
        }
        let of = |b| match b {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
        };
        let code = match act {
            MouseAct::Down(b) => of(b),
            MouseAct::Up(_) | MouseAct::Move(_) | MouseAct::Wheel { .. } if self.mouse == 9 => return Vec::new(),
            MouseAct::Up(b) if self.numbered => of(b),
            MouseAct::Up(_) => 3,
            MouseAct::Move(Some(b)) if self.mouse >= 1002 => 32 + of(b),
            MouseAct::Move(None) if self.mouse == 1003 => 32 + 3,
            MouseAct::Move(_) => return Vec::new(),
            MouseAct::Wheel { up } => 64 + !up as usize,
        };
        let code = if self.mouse == 9 { code } else { code + 4 * held.shift as usize + 8 * held.alt as usize + 16 * held.ctrl as usize };
        let (column, row) = (column.min(columns.saturating_sub(1)) + 1, row.min(rows.saturating_sub(1)) + 1);
        if self.numbered {
            return format!("\x1B[<{code};{column};{row}{}", if matches!(act, MouseAct::Up(_)) { 'm' } else { 'M' }).into_bytes();
        }
        // A byte each: further out there is no place.
        match [code, column, row].map(|n| u8::try_from(n + 32)) {
            [Ok(code), Ok(column), Ok(row)] => vec![0x1B, b'[', b'M', code, column, row],
            _ => Vec::new(),
        }
    }

    pub fn key(&self, key: Key, held: Held) -> Vec<u8> {
        let modern = self.is_modern();
        // 1 and what is held: how xterm tells it.
        let with = 1 + held.shift as u8 + 2 * held.alt as u8 + 4 * held.ctrl as u8;
        let letter = |c: char| -> Vec<u8> {
            if with > 1 { format!("\x1B[1;{with}{c}") } else if self.arrows || matches!(c, 'P'..='S') { format!("\x1BO{c}") } else { format!("\x1B[{c}") }.into_bytes()
        };
        let number = |n: u8| if with > 1 { format!("\x1B[{n};{with}~") } else { format!("\x1B[{n}~") }.into_bytes();
        let mut out = match key {
            Key::Char(c) if held.ctrl => match c {
                ' ' | '@' | '2' => vec![0],
                'a'..='z' | 'A'..='Z' | '['..='_' => vec![c as u8 & 0x1F],
                '3'..='7' => vec![c as u8 - b'3' + 0x1B],
                '8' | '?' => vec![0x7F],
                '/' => vec![0x1F],
                _ => vec![],
            },
            Key::Char(c) => match self.kind {
                Kind::Xterm => String::from(c).into_bytes(),
                Kind::Amiga => u8::try_from(c as u32).into_iter().collect(),
                _ => letters::to_pc(c).into_iter().collect(),
            },
            Key::Enter => vec![b'\r'],
            Key::Backspace => vec![if modern != held.ctrl { 0x7F } else { 8 }],
            Key::Tab if held.shift => return b"\x1B[Z".into(),
            Key::Tab => vec![9],
            Key::Escape => vec![0x1B],
            Key::Up => return letter('A'),
            Key::Down => return letter('B'),
            Key::Right => return letter('C'),
            Key::Left => return letter('D'),
            Key::Home => return letter('H'),
            Key::End if modern => return letter('F'),
            Key::End => return b"\x1B[K".into(),
            Key::Insert if modern => return number(2),
            Key::Insert => return b"\x1B[@".into(),
            Key::Delete if modern => return number(3),
            Key::Delete => vec![0x7F],
            Key::PageUp if modern => return number(5),
            Key::PageUp => return b"\x1B[V".into(),
            Key::PageDown if modern => return number(6),
            Key::PageDown => return b"\x1B[U".into(),
            Key::F(n @ 1..=4) if modern => return letter((b'O' + n) as char),
            Key::F(n @ 1..=12) => return number([11, 12, 13, 14, 15, 17, 18, 19, 20, 21, 23, 24][n as usize - 1]),
            Key::F(_) => vec![],
        };
        if held.alt && !out.is_empty() {
            out.insert(0, 0x1B);
        }
        out
    }
}

fn bytes(rgb: u32) -> [u8; 3] {
    [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]
}
