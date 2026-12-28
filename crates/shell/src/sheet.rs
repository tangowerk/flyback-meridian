//! A text that is edited: one string with a cursor in it, what is marked, and the way back. Places are bytes. Everything goes
//! through the text at most a few times, which is quick enough up to `MOST`.

use crate::path;
use alloc::{string::String, vec::Vec};
use core::ops::Range;

/// Bytes of a text, as it is in its file.
pub const MOST: usize = 256 << 10;
/// Of what can be taken back.
const MOST_BACK: usize = 1 << 20;
const MOST_STEPS: usize = 500;
const TAB: usize = 8;

/// How the lines of the file end. In the text it is always `\n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    /// `\n`; also if only some lines have a `\r`: these stay in the text.
    Unix,
    /// `\r\n`
    Dos,
    /// `\r`, as on a disk of the C64.
    Cbm,
}

/// What was at `at`, and what is there instead.
struct Step {
    at: usize,
    old: String,
    new: String,
    /// Those of the same number are taken back together; 0: each alone.
    group: u32,
    /// Where the cursor was before.
    before: usize,
}

#[derive(Default)]
pub struct Sheet {
    text: String,
    cursor: usize,
    /// The other end of what is marked.
    anchor: Option<usize>,
    /// Where up and down want to go.
    column: Option<usize>,
    done: Vec<Step>,
    undone: Vec<Step>,
    /// The next letter belongs to the last step.
    joins: bool,
    /// Of the steps that are made now.
    group: u32,
    groups: u32,
    /// Where the cursor was when they began.
    began: usize,
    /// Of the last `step`: its first change, and where the cursor was before it.
    touched: usize,
    before: usize,
}

/// Columns of a letter that begins in this one.
pub fn wide(c: char, column: usize) -> usize {
    if c == '\t' { TAB - column % TAB } else { 1 }
}

pub fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn low(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { path::low(c) }
}

pub fn lines(text: &str) -> usize {
    // Small counters: many bytes are compared at once.
    text.as_bytes().chunks(255).map(|c| c.iter().fold(0u8, |n, b| n + (*b == b'\n') as u8) as usize).sum()
}

/// Every byte is one column wide.
fn is_plain(text: &[u8]) -> bool {
    text.chunks(256).all(|c| c.iter().fold(true, |plain, b| plain & (*b < 0x80) & (*b != b'\t')))
}

/// The text of a file and how its lines end. `None`: it isn't one.
pub fn decode(data: Vec<u8>) -> Option<(String, Ends)> {
    let text = String::from_utf8(data).ok().filter(|t| !t.contains('\0'))?;
    let (all, dos) = (lines(&text), text.as_bytes().windows(2).filter(|w| w == b"\r\n").count());
    Some(match all {
        0 if text.contains('\r') => (text.replace('\r', "\n"), Ends::Cbm),
        1.. if all == dos => (text.replace("\r\n", "\n"), Ends::Dos),
        _ => (text, Ends::Unix),
    })
}

/// A piece of about `len` bytes from `at` on as it gets into the file, and where the next one begins.
pub fn encode(text: &str, at: usize, len: usize, ends: Ends) -> (Vec<u8>, usize) {
    let mut end = at.saturating_add(len).min(text.len());
    while !text.is_char_boundary(end) {
        end += 1;
    }
    let piece = &text[at..end];
    let piece = match ends {
        Ends::Unix => piece.into(),
        Ends::Dos => piece.replace('\n', "\r\n"),
        Ends::Cbm => piece.replace('\n', "\r"),
    };
    (piece.into_bytes(), end)
}

/// The same within a text that begins with column 0.
pub fn at_column(text: &str, wanted: usize) -> usize {
    // Usually no letter has to be looked at.
    if let Some(before) = text.as_bytes().get(..wanted).filter(|b| is_plain(b)) {
        return before.iter().position(|b| *b == b'\n').unwrap_or_else(|| wanted.min(text.len()));
    }
    let mut column = 0;
    for (i, c) in text.char_indices() {
        column += wide(c, column);
        if c == '\n' || column > wanted {
            return i;
        }
    }
    text.len()
}

impl Sheet {
    pub fn new(text: String) -> Self {
        Self { text, ..Self::default() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Empty if nothing is.
    pub fn marked(&self) -> Range<usize> {
        let other = self.anchor.unwrap_or(self.cursor);
        self.cursor.min(other)..self.cursor.max(other)
    }

    pub fn start_of(&self, at: usize) -> usize {
        self.text[..at].rfind('\n').map_or(0, |i| i + 1)
    }

    pub fn end_of(&self, at: usize) -> usize {
        self.text[at..].find('\n').map_or(self.text.len(), |i| at + i)
    }

    /// Where line `n` begins, or the last one.
    pub fn line(&self, n: usize) -> usize {
        let (mut left, mut at) = (n, 0);
        for piece in self.text.as_bytes().chunks(255) {
            if left == 0 {
                return at;
            }
            let ends = piece.iter().fold(0u8, |n, b| n + (*b == b'\n') as u8) as usize;
            if ends >= left {
                let end = piece.iter().enumerate().filter(|(_, b)| **b == b'\n').nth(left - 1);
                return at + end.map_or(0, |(i, _)| i + 1);
            }
            (left, at) = (left - ends, at + piece.len());
        }
        if left == 0 { at } else { self.start_of(self.text.len()) }
    }

    pub fn column_of(&self, at: usize) -> usize {
        let before = &self.text[self.start_of(at)..at];
        if is_plain(before.as_bytes()) {
            return before.len();
        }
        before.chars().fold(0, |column, c| column + wide(c, column))
    }

    /// The letter in this column of the line that begins at `start`, or the line's end.
    pub fn at_column(&self, start: usize, wanted: usize) -> usize {
        start + at_column(&self.text[start..], wanted)
    }

    /// Moves the cursor; `mark`: and marks what is between.
    pub fn go(&mut self, to: usize, mark: bool) {
        self.anchor = if mark { self.anchor.or(Some(self.cursor)) } else { None };
        self.cursor = to;
        (self.column, self.joins) = (None, false);
    }

    pub fn mark(&mut self, range: Range<usize>) {
        self.go(range.start, false);
        self.go(range.end, true);
    }

    /// So many lines up (less than 0) or down.
    pub fn go_lines(&mut self, lines: isize, mark: bool) {
        let column = self.column.unwrap_or_else(|| self.column_of(self.cursor));
        let mut start = self.start_of(self.cursor);
        for _ in 0..lines.unsigned_abs() {
            start = match (lines < 0, start.checked_sub(1)) {
                (true, Some(before)) => self.start_of(before),
                (false, _) if self.end_of(start) < self.text.len() => self.end_of(start) + 1,
                // Beyond the first and the last line is their end.
                (up, _) => {
                    self.go(if up { 0 } else { self.text.len() }, mark);
                    self.column = Some(column);
                    return;
                }
            };
        }
        self.go(self.at_column(start, column), mark);
        self.column = Some(column);
    }

    pub fn left(&self, word: bool) -> usize {
        let mut before = self.text[..self.cursor].char_indices().rev().peekable();
        let Some((first, _)) = before.peek().copied() else { return 0 };
        if !word {
            return first;
        }
        while before.next_if(|(_, c)| !is_word(*c)).is_some() {}
        let mut at = before.peek().map_or(0, |(i, _)| *i);
        while let Some((i, _)) = before.next_if(|(_, c)| is_word(*c)) {
            at = i;
        }
        at
    }

    pub fn right(&self, word: bool) -> usize {
        let rest = &self.text[self.cursor..];
        if !word {
            return self.cursor + rest.chars().next().map_or(0, char::len_utf8);
        }
        let behind = rest.trim_start_matches(is_word).trim_start_matches(|c| !is_word(c));
        self.text.len() - behind.len()
    }

    /// The word at this place, or what is between two.
    pub fn word_at(&self, at: usize) -> Range<usize> {
        let line = self.start_of(at)..self.end_of(at);
        let is = self.text[at..line.end].chars().next().or(self.text[line.start..at].chars().next_back()).is_some_and(is_word);
        let before = self.text[line.start..at].trim_end_matches(|c| is_word(c) == is).len();
        let behind = self.text[at..line.end].trim_start_matches(|c| is_word(c) == is).len();
        line.start + before..line.end - behind
    }

    /// Where the first letter of the cursor's line is, or its beginning if the cursor is there already.
    pub fn home(&self) -> usize {
        let (start, end) = (self.start_of(self.cursor), self.end_of(self.cursor));
        let line = &self.text[start..end];
        let first = start + line.len() - line.trim_start_matches([' ', '\t']).len();
        if self.cursor == first { start } else { first }
    }

    /// Spaces and tabs before the cursor, at the beginning of its line.
    pub fn indentation(&self) -> &str {
        let line = &self.text[self.start_of(self.marked().start)..self.marked().start];
        &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
    }

    /// Puts `new` in the place of `range`, with the cursor behind it. False: the text would be too long.
    pub fn replace(&mut self, range: Range<usize>, new: &str, ends: Ends) -> bool {
        if range.is_empty() && new.is_empty() {
            return true;
        }
        let returns = |t: &str| if ends == Ends::Dos { lines(t) } else { 0 };
        let len = |t: &str| t.len() + returns(t);
        if len(new) > len(&self.text[range.clone()]) && len(&self.text) + len(new) - len(&self.text[range.clone()]) > MOST {
            return false;
        }
        let old = String::from(&self.text[range.clone()]);
        self.text.replace_range(range.clone(), new);
        self.note(range.start, old, new);
        self.undone.clear();
        self.go(range.start + new.len(), false);
        self.joins = true;
        true
    }

    /// Letters one after the other are one step up to the end of a word, and so is what is deleted letter by letter.
    fn note(&mut self, at: usize, old: String, new: &str) {
        let single = |t: &str| t.chars().nth(1).is_none() && t != "\n";
        if let Some(last) = self.done.last_mut().filter(|l| self.joins && l.group == self.group && single(&old) && single(new)) {
            let typed = old.is_empty() && last.old.is_empty() && last.at + last.new.len() == at && !(last.new.ends_with(' ') && new != " ");
            if typed {
                return last.new.push_str(new);
            }
            if new.is_empty() && last.new.is_empty() && last.old.len() < 200 {
                if last.at == at {
                    return last.old.push_str(&old);
                }
                if last.at == at + old.len() {
                    last.at = at;
                    return last.old.insert_str(0, &old);
                }
            }
        }
        self.done.push(Step { at, old, new: new.into(), group: self.group, before: if self.group > 0 { self.began } else { at } });
        let mut all: usize = self.done.iter().map(|s| s.old.len() + s.new.len()).sum();
        let mut gone = 0;
        while all > MOST_BACK || self.done.len() - gone > MOST_STEPS {
            all -= self.done[gone].old.len() + self.done[gone].new.len();
            gone += 1;
        }
        self.done.drain(..gone);
    }

    /// Where the last `step` changed something first, and where the cursor was before that was done.
    pub fn touched(&self) -> (usize, usize) {
        let mut before = self.before.min(self.text.len());
        while !self.text.is_char_boundary(before) {
            before -= 1;
        }
        (self.touched.min(self.text.len()), before)
    }

    /// What is changed up to `end` is one step.
    pub fn begin(&mut self) {
        self.groups += 1;
        (self.group, self.began) = (self.groups, self.cursor);
    }

    /// Where the cursor goes when it is taken back.
    pub fn began_at(&mut self, at: usize) {
        self.began = at;
    }

    pub fn end(&mut self) {
        self.group = 0;
    }

    /// The cursor goes there, but up and down still remember their column.
    pub fn slip(&mut self, to: usize) {
        self.column = self.column.or_else(|| Some(self.column_of(self.cursor)));
        self.cursor = to;
    }

    /// The same, into the line that begins there.
    pub fn slip_to_line(&mut self, start: usize) {
        let column = self.column.unwrap_or_else(|| self.column_of(self.cursor));
        self.slip(self.at_column(start, column));
    }

    /// Takes back the last step, or with `again` what was taken back. False: there is nothing more.
    pub fn step(&mut self, again: bool) -> bool {
        let (from, to) = if again { (&mut self.undone, &mut self.done) } else { (&mut self.done, &mut self.undone) };
        let Some(group) = from.last().map(|s| s.group) else { return false };
        let mut cursor = 0;
        self.touched = usize::MAX;
        while let Some(mut step) = from.pop_if(|s| s.group == group) {
            self.text.replace_range(step.at..step.at + step.new.len(), &step.old);
            (cursor, self.touched, self.before) = (step.at + step.old.len(), self.touched.min(step.at), step.before);
            core::mem::swap(&mut step.old, &mut step.new);
            to.push(step);
            if group == 0 {
                break;
            }
        }
        self.go(cursor, false);
        true
    }

    /// The next place with this word from `from` on, or the one before it; at the end it goes on from the beginning.
    pub fn find(&self, word: &str, from: usize, back: bool) -> Option<Range<usize>> {
        let word: Vec<char> = word.chars().map(low).collect();
        let first = *word.first()?;
        let fits = |at: usize| {
            let mut rest = self.text[at..].chars();
            word.iter().all(|w| rest.next().is_some_and(|c| low(c) == *w)).then(|| at..self.text.len() - rest.as_str().len())
        };
        let (before, behind) = self.text.split_at(from);
        let mut before = before.char_indices().filter(|(_, c)| low(*c) == first).map(|(i, _)| i);
        let mut behind = behind.char_indices().filter(|(_, c)| low(*c) == first).map(|(i, _)| from + i);
        if back { before.rev().find_map(fits).or_else(|| behind.rev().find_map(fits)) } else { behind.find_map(fits).or_else(|| before.find_map(fits)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &mut Sheet, text: &str) {
        for c in text.chars() {
            assert!(s.replace(s.marked(), c.encode_utf8(&mut [0; 4]), Ends::Unix));
        }
    }

    #[test]
    fn line_ends_stay_as_they_are() {
        for (file, text, ends) in [
            ("a\r\nb\r\n", "a\nb\n", Ends::Dos), ("a\nb", "a\nb", Ends::Unix), ("a\r\nb\n", "a\r\nb\n", Ends::Unix), ("a\rb\r", "a\nb\n", Ends::Cbm), ("\r\r\n", "\r\n", Ends::Dos), ("", "", Ends::Unix), ("ü", "ü", Ends::Unix),
        ] {
            let decoded = decode(file.into()).unwrap();
            assert_eq!(decoded, (text.into(), ends));
            let (mut at, mut back) = (0, Vec::new());
            while at < decoded.0.len() {
                let (piece, next) = encode(&decoded.0, at, 1, ends);
                back.extend(piece);
                at = next;
            }
            assert_eq!(back, file.as_bytes());
        }
        assert_eq!((decode(b"a\0".to_vec()), decode(b"\xE4".to_vec())), (None, None));
    }

    #[test]
    fn steps_back_and_again() {
        let mut s = Sheet::new("one".into());
        s.go(3, false);
        typed(&mut s, " two three");
        assert!(s.step(false));
        assert_eq!(s.text(), "one two ");
        typed(&mut s, "x");
        assert!(!s.step(true), "something else was typed");
        for _ in 0..2 {
            s.replace(s.left(false)..s.cursor(), "", Ends::Unix);
        }
        assert_eq!(s.text(), "one two");
        while s.step(false) {}
        assert_eq!((s.text(), s.cursor()), ("one", 3));
        while s.step(true) {}
        assert_eq!((s.text(), s.cursor()), ("one two", 7));
    }

    #[test]
    fn columns_and_words() {
        let mut s = Sheet::new("\tab ü_1\nx\n\nlonger line".into());
        assert_eq!((s.at_column(0, 3), s.at_column(0, 8), s.column_of(3)), (0, 1, 10));
        s.go(4, false);
        assert_eq!((s.right(true), s.left(true)), (s.line(1), 1));
        s.go_lines(1, false);
        s.go_lines(2, true);
        assert_eq!((s.cursor(), s.marked()), (s.text().len(), s.line(1) + 1..s.text().len()));
        s.go_lines(-9, false);
        assert_eq!((s.cursor(), s.home(), s.line(99)), (0, 1, s.line(3)));
    }

    #[test]
    fn finds() {
        let s = Sheet::new("Über über x".into());
        assert_eq!((s.find("üB", 1 + 1, false), s.find("ü", 0, true), s.find("y", 0, false), s.find("", 0, false)), (Some(6..9), Some(6..8), None, None));
        assert_eq!((s.find("über", 7 + 1, false), s.find("ÜBER", 6, true)), (Some(0..5), Some(0..5)));
    }

    #[test]
    fn has_an_end() {
        let mut s = Sheet::new("\n".repeat(MOST / 2));
        assert!(!s.replace(0..0, "a", Ends::Dos) && s.replace(0..1, "ab", Ends::Dos) && s.replace(0..0, "a", Ends::Unix));
    }
}
