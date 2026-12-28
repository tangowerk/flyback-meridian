//! `vi`: the same page, with the keys that people know from there. Only what is used every day; words are found as they are written,
//! there are no regular expressions.

use crate::{
    keys::Key,
    page::Wish,
    path,
    sheet::{Ends, Sheet, is_word},
};
use alloc::{format, string::String, vec::Vec};
use core::ops::Range;

const INDENT: &str = "  ";
/// A slip of the fingers shall not take minutes.
const MOST_TIMES: usize = 10_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Normal,
    Insert,
    /// From where, and whether whole lines are meant.
    Visual(usize, bool),
    /// A line is typed that begins with this sign.
    Line(char),
}

#[derive(Default)]
pub struct Vi {
    mode: Mode,
    /// 0: none was typed.
    count: usize,
    /// `d`, `c` ... and the count in front of it.
    operator: Option<(char, usize)>,
    /// The first of two keys: `g`, `f`, `r` ...
    first: Option<char>,
    typed: String,
    /// The last `f`, `t` ... and its letter.
    seek: Option<(char, char)>,
    /// What was searched last, and whether backwards.
    search: (String, bool),
    /// Lines that were marked when `:` was typed.
    lines: Option<Range<usize>>,
    /// Keys since the last command ended, and those of the last change: for `.`
    keys: Vec<Key>,
    last: Vec<Key>,
    changed: bool,
    repeats: bool,
}

/// What the page has to do about a key.
pub enum Does {
    Nothing,
    Note(String),
    Wish(Wish),
    /// It is typed.
    Type(Key),
    /// These once more, then `done`.
    Again(Vec<Key>),
}

/// How far a way goes for `d` and the like.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Up to the letter. At the beginning of a line it is the end of the one before.
    To,
    With,
    Lines,
}

/// The page: its text, how its lines end, the first line in sight and how many there are.
pub struct Desk<'a> {
    pub sheet: &'a mut Sheet,
    pub ends: Ends,
    pub top: usize,
    pub height: usize,
    pub clipboard: &'a mut String,
}

fn class(c: char, large: bool) -> u8 {
    if c.is_whitespace() { 0 } else if large || is_word(c) { 1 } else { 2 }
}

fn at(text: &str, i: usize) -> Option<char> {
    text[i..].chars().next()
}

fn on(text: &str, i: usize) -> usize {
    i + at(text, i).map_or(0, char::len_utf8)
}

fn back(text: &str, i: usize) -> usize {
    text[..i].char_indices().next_back().map_or(0, |(i, _)| i)
}

/// An empty line counts as a word.
fn is_empty_line(text: &str, i: usize) -> bool {
    text[i..].starts_with('\n') && (i == 0 || text[..i].ends_with('\n'))
}

/// Behind the letters of the same kind.
fn end_of_kind(text: &str, mut i: usize, large: bool) -> usize {
    let kind = at(text, i).map(|c| class(c, large));
    while let Some(c) = at(text, i).filter(|c| Some(class(*c, large)) == kind) {
        i += c.len_utf8();
    }
    i
}

fn next_word(text: &str, from: usize, large: bool) -> usize {
    let mut i = if at(text, from).is_some_and(|c| class(c, large) > 0) { end_of_kind(text, from, large) } else { from };
    while let Some(c) = at(text, i).filter(|c| c.is_whitespace()) {
        if i > from && is_empty_line(text, i) {
            break;
        }
        i += c.len_utf8();
    }
    i
}

fn word_end(text: &str, from: usize, large: bool) -> usize {
    let mut i = on(text, from);
    while let Some(c) = at(text, i).filter(|c| c.is_whitespace()) {
        i += c.len_utf8();
    }
    if i >= text.len() { back(text, text.trim_end_matches('\n').len()).max(from) } else { back(text, end_of_kind(text, i, large)) }
}

fn word_before(text: &str, from: usize, large: bool) -> usize {
    let mut i = from;
    while i > 0 {
        i = back(text, i);
        if is_empty_line(text, i) {
            return i;
        }
        let Some(kind) = at(text, i).map(|c| class(c, large)).filter(|k| *k > 0) else { continue };
        while i > 0 && at(text, back(text, i)).is_some_and(|c| class(c, large) == kind) {
            i = back(text, i);
        }
        return i;
    }
    0
}

fn blanks(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

/// The bracket that belongs to the next one in the line.
fn partner(s: &Sheet) -> Option<usize> {
    const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let (text, from) = (s.text(), s.cursor());
    let (i, c) = text[from..s.end_of(from)].char_indices().map(|(i, c)| (from + i, c)).find(|(_, c)| "()[]{}".contains(*c))?;
    let (open, close) = PAIRS.into_iter().find(|p| p.0 == c || p.1 == c)?;
    let mut depth = 0usize;
    let mut found = |j: usize, x: char, up: char, down: char| {
        depth = if x == up { depth + 1 } else if x == down { depth.saturating_sub(1) } else { return None };
        (depth == 0).then_some(j)
    };
    if c == open { text[i..].char_indices().find_map(|(j, x)| found(i + j, x, open, close)) } else { text[..on(text, i)].char_indices().rev().find_map(|(j, x)| found(j, x, close, open)) }
}

/// `iw`, `a"`, `i(` ...
fn object(s: &Sheet, around: bool, what: char) -> Option<Range<usize>> {
    let (text, cursor) = (s.text(), s.cursor());
    let line = s.start_of(cursor)..s.end_of(cursor);
    match what {
        'w' | 'W' => {
            let large = what == 'W';
            let kind = class(at(text, cursor).filter(|c| *c != '\n')?, large);
            let mut from = cursor;
            while from > line.start && at(text, back(text, from)).is_some_and(|c| class(c, large) == kind) {
                from = back(text, from);
            }
            let mut to = end_of_kind(text, cursor, large).min(line.end);
            if around && kind > 0 && at(text, to).is_some_and(|c| matches!(c, ' ' | '\t')) {
                to += blanks(&text[to..line.end]);
            } else if around && kind > 0 {
                from -= text[line.start..from].len() - text[line.start..from].trim_end_matches([' ', '\t']).len();
            }
            Some(from..to)
        }
        '"' | '\'' | '`' => {
            let all: Vec<usize> = text[line.clone()].match_indices(what).map(|(i, _)| line.start + i).collect();
            let pair = all.as_chunks::<2>().0.iter().find(|p| p[1] >= cursor)?;
            Some(if around { pair[0]..pair[1] + 1 } else { pair[0] + 1..pair[1] })
        }
        _ => {
            let (open, close) = match what {
                '(' | ')' | 'b' => ('(', ')'),
                '[' | ']' => ('[', ']'),
                '{' | '}' | 'B' => ('{', '}'),
                _ => return None,
            };
            let mut depth = 0usize;
            let from = text[..cursor].char_indices().rev().chain(at(text, cursor).filter(|c| *c == open).map(|c| (cursor, c))).collect::<Vec<_>>();
            // The one under the cursor counts first.
            let from = if at(text, cursor) == Some(open) {
                cursor
            } else {
                from.into_iter().find_map(|(i, c)| {
                    if c == close {
                        depth += 1;
                    } else if c == open && depth == 0 {
                        return Some(i);
                    } else if c == open {
                        depth -= 1;
                    }
                    None
                }).or_else(|| text[cursor..].find(open).map(|i| cursor + i))?
            };
            depth = 0;
            let to = text[from..].char_indices().find_map(|(i, c)| {
                depth = if c == open { depth + 1 } else if c == close { depth - 1 } else { depth };
                (depth == 0).then_some(from + i)
            })?;
            if around {
                return Some(from..to + 1);
            }
            // Whole lines between two brackets: without the ends of the lines that these are in.
            let from = from + 1 + text[from + 1..to].starts_with('\n') as usize;
            let line = s.start_of(to);
            Some(from..if line > from && text[line..to].trim().is_empty() { line } else { to })
        }
    }
}

impl Desk<'_> {
    fn text(&self) -> &str {
        self.sheet.text()
    }

    /// Where the last line begins: what is behind the last line end isn't one.
    fn last_line(&self) -> usize {
        let text = self.text();
        self.sheet.start_of(if text.ends_with('\n') { text.len() - 1 } else { text.len() })
    }

    fn first_letter(&self, line: usize) -> usize {
        let start = self.sheet.start_of(line);
        start + blanks(&self.text()[start..self.sheet.end_of(start)])
    }

    /// Beginning of line `n`, from 0 on, or of the last one.
    fn line(&self, n: usize) -> usize {
        self.sheet.line(n).min(self.last_line())
    }

    /// Whole lines, with the end of the last one.
    fn lines(&self, a: usize, b: usize) -> Range<usize> {
        let end = self.sheet.end_of(a.max(b));
        self.sheet.start_of(a.min(b))..(end + 1).min(self.text().len())
    }

    fn put(&mut self, range: Range<usize>, new: &str) -> bool {
        self.sheet.replace(range, new, self.ends)
    }

    /// Lines have their end with them in the clipboard, and are put between lines.
    fn keep(&mut self, range: Range<usize>, lines: bool) {
        *self.clipboard = self.sheet.text()[range].into();
        if lines && !self.clipboard.ends_with('\n') {
            self.clipboard.push('\n');
        }
    }

    /// After something was taken back: where the cursor was before it, or the line that changed.
    fn back_to_change(&mut self) {
        let (first, before) = self.sheet.touched();
        let line = self.sheet.start_of(first);
        let to = if self.sheet.start_of(before) == line { before } else { self.first_letter(line) };
        self.sheet.go(to, false);
    }

    /// Without the letters: not behind the last one of a line, and not behind the last line.
    fn settle(&mut self) {
        let last = self.last_line();
        if self.sheet.cursor() > last && self.sheet.cursor() == self.text().len() && self.text().ends_with('\n') && !self.text().is_empty() {
            self.sheet.slip_to_line(last);
        }
        let cursor = self.sheet.cursor();
        if cursor == self.sheet.end_of(cursor) && cursor > self.sheet.start_of(cursor) {
            self.sheet.slip(back(self.text(), cursor));
        }
    }
}

impl Vi {
    /// Whether letters are typed into the text.
    pub fn types(&self) -> bool {
        self.mode == Mode::Insert
    }

    pub fn note(&self) -> &'static str {
        match self.mode {
            Mode::Insert => "insert",
            Mode::Visual(_, false) => "mark",
            Mode::Visual(_, true) => "mark lines",
            _ => "",
        }
    }

    /// The line that is typed below the text.
    pub fn line(&self) -> Option<String> {
        if let Mode::Line(sign) = self.mode { Some(format!("{sign}{}", self.typed)) } else { None }
    }

    pub fn marked(&self, s: &Sheet) -> Option<Range<usize>> {
        let Mode::Visual(from, lines) = self.mode else { return None };
        let (from, cursor) = (from.min(s.text().len()), s.cursor());
        let (a, b) = (from.min(cursor), from.max(cursor));
        Some(if lines { s.start_of(a)..(s.end_of(b) + 1).min(s.text().len()) } else { a..on(s.text(), b) })
    }

    /// Somebody clicked into the text.
    pub fn clicked(&mut self, desk: &mut Desk) {
        self.reset();
        if self.mode != Mode::Insert {
            self.mode = Mode::Normal;
            desk.settle();
        }
    }

    pub fn done(&mut self) {
        self.repeats = false;
    }

    fn reset(&mut self) {
        (self.count, self.operator, self.first) = (0, None, None);
    }

    pub fn key(&mut self, key: Key, desk: &mut Desk) -> Does {
        let key = if key == Key::Ctrl('c') || key == Key::Ctrl('[') { Key::Escape } else { key };
        if !self.repeats {
            self.keys.push(key);
        }
        let does = match self.mode {
            Mode::Insert if key == Key::Escape => {
                self.mode = Mode::Normal;
                let cursor = desk.sheet.cursor();
                if cursor > desk.sheet.start_of(cursor) {
                    desk.sheet.go(back(desk.text(), cursor), false);
                }
                Does::Nothing
            }
            Mode::Insert => {
                if key == Key::Enter {
                    // The new line has its own indentation.
                    let cursor = desk.sheet.cursor();
                    let gap = blanks(&desk.text()[cursor..desk.sheet.end_of(cursor)]);
                    desk.put(cursor..cursor + gap, "");
                }
                return Does::Type(key);
            }
            Mode::Line(sign) => self.type_line(sign, key, desk),
            _ => {
                if self.mode == Mode::Normal && self.operator.is_none() && self.first.is_none() && self.count == 0 {
                    desk.sheet.begin();
                }
                self.command(key, desk)
            }
        };
        if self.mode == Mode::Normal {
            desk.settle();
            if self.operator.is_none() && self.first.is_none() && self.count == 0 {
                desk.sheet.end();
                let keys = core::mem::take(&mut self.keys);
                if core::mem::take(&mut self.changed) && !self.repeats {
                    self.last = keys;
                }
            }
        }
        does
    }

    fn type_line(&mut self, sign: char, key: Key, desk: &mut Desk) -> Does {
        match key {
            Key::Char(c) => self.typed.push(c),
            Key::Backspace { .. } if !self.typed.is_empty() => _ = self.typed.pop(),
            Key::Escape | Key::Backspace { .. } => {
                self.mode = Mode::Normal;
                self.reset();
            }
            Key::Enter => {
                self.mode = Mode::Normal;
                let typed = core::mem::take(&mut self.typed);
                if sign == ':' {
                    return self.run(typed.trim(), desk);
                }
                if !typed.is_empty() {
                    self.search.0 = typed;
                }
                self.search.1 = sign == '?';
                return self.command(Key::Char('n'), desk);
            }
            _ => (),
        }
        Does::Nothing
    }

    /// A key that is no letter of the text.
    fn command(&mut self, key: Key, desk: &mut Desk) -> Does {
        let half = (desk.height / 2).max(1);
        let c = match key {
            Key::Char(c) => c,
            _ if key == Key::Escape || self.first.is_some() => {
                self.reset();
                self.mode = Mode::Normal;
                return Does::Nothing;
            }
            Key::Left { .. } | Key::Backspace { .. } => 'h',
            Key::Right { .. } => 'l',
            Key::Up { .. } => 'k',
            Key::Down { .. } => 'j',
            Key::Enter => '+',
            Key::Home => '0',
            Key::End => '$',
            Key::Delete { .. } => 'x',
            Key::PageUp | Key::PageDown | Key::Ctrl('b' | 'f' | 'u' | 'd') => {
                let lines = if matches!(key, Key::Ctrl('u' | 'd')) { half } else { desk.height.saturating_sub(2).max(1) };
                self.count = lines;
                if matches!(key, Key::PageUp | Key::Ctrl('b' | 'u')) { 'k' } else { 'j' }
            }
            Key::Ctrl('r' | 'y') => {
                self.reset();
                if !desk.sheet.step(true) {
                    return Does::Note("nothing to do again".into());
                }
                desk.back_to_change();
                return Does::Nothing;
            }
            Key::Ctrl('s') => return Does::Wish(Wish::Save),
            _ => return Does::Nothing,
        };
        if let Some(first) = self.first.take() {
            return self.second(first, c, desk);
        }
        if let Some(digit) = c.to_digit(10).filter(|d| *d > 0 || self.count > 0) {
            self.count = (self.count * 10 + digit as usize).min(MOST_TIMES);
            return Does::Nothing;
        }
        if let Some((o, n)) = self.operator {
            // `2d3w`: six.
            if n > 0 {
                (self.count, self.operator) = ((n * self.count.max(1)).min(MOST_TIMES), Some((o, 0)));
            }
            if c == o {
                // `dd`: whole lines.
                let times = self.times();
                let from = desk.sheet.cursor();
                if times > 1 && desk.sheet.start_of(from) == desk.last_line() {
                    self.reset();
                    return Does::Nothing;
                }
                let to = desk.line(crate::sheet::lines(&desk.text()[..from]) + times - 1).max(from);
                return self.operate(o, from..to, Reach::Lines, desk);
            }
            if matches!(c, 'i' | 'a') {
                self.first = Some(c);
                return Does::Nothing;
            }
        }
        if matches!(c, 'g' | 'f' | 'F' | 't' | 'T') {
            self.first = Some(c);
            return Does::Nothing;
        }
        if let Some(mut way) = self.way(c, desk) {
            // These go nowhere: nothing is done then.
            if self.operator.is_some() && matches!(c, 'b' | 'B' | 'w' | 'W' | 'e' | 'E' | '}') {
                let stuck = |w: &(usize, Reach)| w.0 == desk.sheet.cursor() && w.1 == Reach::To;
                way = way.filter(|w| !stuck(w));
            }
            return self.go(way, desk);
        }
        if self.operator.is_some() {
            self.reset();
            return Does::Nothing;
        }
        if let Mode::Visual(from, lines) = self.mode {
            return self.marked_key(c, from, lines, desk);
        }
        self.normal(c, desk)
    }

    fn times(&mut self) -> usize {
        core::mem::take(&mut self.count).max(1)
    }

    /// The second one of two keys.
    fn second(&mut self, first: char, c: char, desk: &mut Desk) -> Does {
        match first {
            'g' if c == 'g' => {
                let n = self.times() - 1;
                let to = desk.first_letter(desk.line(n));
                return self.go(Some((to, Reach::Lines)), desk);
            }
            'f' | 'F' | 't' | 'T' => {
                self.seek = Some((first, c));
                let way = self.seek(first, c, desk);
                return self.go(way, desk);
            }
            'i' | 'a' => {
                let found = self.objects(first == 'a', c, desk);
                match (found, self.operator, self.mode) {
                    (Some(range), Some((o, _)), _) => return self.operate(o, range, Reach::To, desk),
                    (Some(range), None, Mode::Visual(..)) if !range.is_empty() => {
                        self.mode = Mode::Visual(range.start, false);
                        desk.sheet.go(back(desk.text(), range.end), false);
                    }
                    _ => (),
                }
            }
            'r' => {
                let (times, from) = (self.times(), desk.sheet.cursor());
                let mut to = from;
                for _ in 0..times {
                    if at(desk.text(), to).is_none_or(|c| c == '\n') {
                        return Does::Nothing;
                    }
                    to = on(desk.text(), to);
                }
                let new: String = core::iter::repeat_n(c, times).collect();
                self.changed = true;
                desk.put(from..to, &new);
                desk.sheet.go(from + new.len() - c.len_utf8(), false);
            }
            'Z' if c == 'Z' => return Does::Wish(Wish::SaveAndLeave),
            'Z' if c == 'Q' => return Does::Wish(Wish::Discard),
            _ => (),
        }
        self.reset();
        Does::Nothing
    }

    /// Several words in a row; of the others only one.
    fn objects(&mut self, around: bool, c: char, desk: &mut Desk) -> Option<Range<usize>> {
        let (times, cursor) = (self.times(), desk.sheet.cursor());
        let mut all = object(desk.sheet, around, c)?;
        if times > 1 && !matches!(c, 'w' | 'W') {
            return None;
        }
        for _ in 1..times {
            desk.sheet.slip(all.end);
            let next = object(desk.sheet, around, c);
            desk.sheet.slip(cursor);
            all.end = next?.end;
        }
        Some(all)
    }

    /// `f` and the like: a letter in the line.
    fn seek(&mut self, how: char, c: char, desk: &Desk) -> Option<(usize, Reach)> {
        let (s, times) = (&desk.sheet, self.times());
        let (text, cursor) = (s.text(), s.cursor());
        let (start, end) = (s.start_of(cursor), s.end_of(cursor));
        if how.is_lowercase() {
            let from = on(text, cursor).min(end);
            let found = from + text[from..end].match_indices(c).nth(times - 1)?.0;
            Some((if how == 't' { back(text, found) } else { found }, Reach::With))
        } else {
            let found = start + text[start..cursor].rmatch_indices(c).nth(times - 1)?.0;
            Some((if how == 'T' { on(text, found) } else { found }, Reach::To))
        }
    }

    /// Where a key goes. `None`: it doesn't go anywhere; `Some(None)`: there is nothing.
    fn way(&mut self, c: char, desk: &mut Desk) -> Option<Option<(usize, Reach)>> {
        let counted = self.count;
        let cursor = desk.sheet.cursor();
        let (start, end) = (desk.sheet.start_of(cursor), desk.sheet.end_of(cursor));
        let mut again = |mut f: alloc::boxed::Box<dyn FnMut(usize) -> usize + '_>| {
            let mut i = cursor;
            for _ in 0..core::mem::take(&mut self.count).max(1) {
                let next = f(i);
                if next == i {
                    break;
                }
                i = next;
            }
            i
        };
        use alloc::boxed::Box;
        let text = desk.sheet.text();
        let large = c.is_uppercase();
        Some(Some(match c {
            'h' => (again(Box::new(|i| if i > start { back(text, i) } else { i })), Reach::To),
            'l' | ' ' => (again(Box::new(|i| if i < end { on(text, i) } else { i })), Reach::To),
            'w' | 'W' if self.operator.is_some_and(|o| o.0 == 'c') && at(text, cursor).is_some_and(|c| !c.is_whitespace()) => {
                // What follows the word isn't changed.
                let mut to = back(text, end_of_kind(text, cursor, large));
                for _ in 1..self.times() {
                    to = word_end(text, to, large);
                }
                (to, Reach::With)
            }
            'w' | 'W' => {
                let mut to = again(Box::new(|i| next_word(text, i, large)));
                // The last word of a line goes without its end.
                if self.operator.is_some()
                    && let Some(i) = text[cursor..to].rfind('\n')
                    && text[cursor + i..to].trim().is_empty()
                {
                    let before = text[cursor..cursor + i].trim_end().len();
                    to = desk.sheet.end_of(cursor + before);
                }
                (to, Reach::To)
            }
            'e' | 'E' => (again(Box::new(|i| word_end(text, i, large))), Reach::With),
            'b' | 'B' => (again(Box::new(|i| word_before(text, i, large))), Reach::To),
            '0' => (start, Reach::To),
            '^' => (desk.first_letter(cursor), Reach::To),
            '$' => {
                let mut line = cursor;
                for _ in 1..self.times() {
                    line = (desk.sheet.end_of(line) + 1).min(desk.last_line().max(line));
                }
                (desk.sheet.end_of(line), Reach::To)
            }
            'j' | 'k' | '+' | '-' => {
                let line = crate::sheet::lines(&text[..cursor]);
                let last = crate::sheet::lines(&text[..desk.last_line()]);
                let times = self.times();
                let down = matches!(c, 'j' | '+');
                let to = if down { (line + times).min(last.max(line)) } else { line.saturating_sub(times) };
                if to == line {
                    return Some(None);
                }
                if matches!(c, 'j' | 'k') && self.operator.is_none() {
                    // It remembers its column.
                    desk.sheet.go_lines(to as isize - line as isize, false);
                    return Some(Some((desk.sheet.cursor(), Reach::Lines)));
                }
                (desk.first_letter(desk.line(to)), Reach::Lines)
            }
            'G' => {
                let n = self.times();
                (desk.first_letter(if counted > 0 { desk.line(n - 1) } else { desk.last_line() }), Reach::Lines)
            }
            'H' | 'M' | 'L' => {
                let lines = match c {
                    'H' => self.times() - 1,
                    'M' => desk.height / 2,
                    _ => desk.height.saturating_sub(self.times()),
                };
                (desk.first_letter(desk.line(desk.top + lines)), Reach::Lines)
            }
            '{' => {
                let paragraph = |i: usize| {
                    let before = text[..i].trim_end_matches('\n');
                    before.rfind("\n\n").map_or(0, |i| i + 1)
                };
                (again(Box::new(paragraph)), Reach::To)
            }
            '}' => {
                let paragraph = |i: usize| {
                    let words = i + (text[i..].len() - text[i..].trim_start_matches('\n').len());
                    text[words..].find("\n\n").map_or(text.len(), |i| words + i + 1)
                };
                (again(Box::new(paragraph)), Reach::To)
            }
            '%' => match partner(desk.sheet) {
                Some(to) => (to, Reach::With),
                None => return Some(None),
            },
            ';' | ',' => {
                let Some((how, letter)) = self.seek else { return Some(None) };
                let other = if how.is_lowercase() { how.to_ascii_uppercase() } else { how.to_ascii_lowercase() };
                return Some(self.seek(if c == ';' { how } else { other }, letter, desk));
            }
            'n' | 'N' | '*' => {
                if c == '*' {
                    let Some(word) = object(desk.sheet, false, 'w') else { return Some(None) };
                    self.search = (text[word].into(), false);
                }
                let backwards = self.search.1 != (c == 'N');
                let mut to = cursor;
                for _ in 0..self.times() {
                    let from = if backwards { to } else { on(text, to) };
                    let Some(found) = desk.sheet.find(&self.search.0, from, backwards) else { return Some(None) };
                    to = found.start;
                }
                (to, Reach::To)
            }
            _ => return None,
        }))
    }

    fn go(&mut self, way: Option<(usize, Reach)>, desk: &mut Desk) -> Does {
        self.count = 0;
        match (way, self.operator) {
            (Some((to, reach)), Some((o, _))) => self.operate(o, desk.sheet.cursor()..to, reach, desk),
            (Some((to, _)), None) => {
                // Behind the text there is nothing to stand on.
                let to = if to == desk.text().len() { to.min(desk.sheet.end_of(desk.last_line())) } else { to };
                if to != desk.sheet.cursor() {
                    desk.sheet.go(to, false);
                }
                if matches!(self.mode, Mode::Visual(..)) {
                    desk.settle();
                }
                Does::Nothing
            }
            (None, _) => {
                self.reset();
                Does::Note("not there".into())
            }
        }
    }

    /// `d`, `c`, `y`, `<`, `>` with what lies between two places.
    fn operate(&mut self, o: char, way: Range<usize>, reach: Reach, desk: &mut Desk) -> Does {
        self.reset();
        self.mode = Mode::Normal;
        let (a, mut b, mut reach) = (way.start.min(way.end), way.start.max(way.end), reach);
        if reach == Reach::To && b > desk.sheet.end_of(a) && (b == desk.sheet.start_of(b) || b == desk.text().len()) {
            b = back(desk.text(), b);
            // From the first letter on it is all of the lines.
            if a <= desk.first_letter(a) {
                reach = Reach::Lines;
            }
        }
        desk.sheet.began_at(a);
        if matches!(o, '<' | '>') {
            self.changed = true;
            return self.shift(o, desk.lines(a, b), desk);
        }
        let lines = reach == Reach::Lines;
        let range = match reach {
            Reach::Lines => desk.lines(a, b),
            Reach::With => a..on(desk.text(), b),
            Reach::To => a..b,
        };
        if range.is_empty() && !(lines || o == 'c') {
            return Does::Nothing;
        }
        desk.keep(range.clone(), lines);
        match o {
            'y' => {
                desk.sheet.go(a, false);
                return Does::Nothing;
            }
            'c' => {
                let end = if lines && desk.text()[range.clone()].ends_with('\n') { range.end - 1 } else { range.end };
                let start = if lines { desk.first_letter(range.start) } else { range.start };
                desk.sheet.began_at(start);
                desk.put(start..end, "");
                desk.sheet.go(start, false);
                self.mode = Mode::Insert;
            }
            _ if lines => {
                // The last line takes the end of the one before with it.
                let from = if range.end == desk.text().len() && !desk.text().ends_with('\n') { back(desk.text(), range.start) } else { range.start };
                desk.put(from..range.end, "");
                let line = desk.sheet.start_of(desk.sheet.cursor()).min(desk.last_line());
                desk.sheet.go(desk.first_letter(line), false);
            }
            _ => _ = desk.put(range, ""),
        }
        self.changed = true;
        Does::Nothing
    }

    fn shift(&mut self, o: char, range: Range<usize>, desk: &mut Desk) -> Does {
        let line = |l: &str| match o {
            _ if l.trim().is_empty() => l.into(),
            '>' => format!("{INDENT}{l}"),
            _ => l.strip_prefix(INDENT).or(l.strip_prefix(['\t', ' '])).unwrap_or(l).into(),
        };
        let new = desk.text()[range.clone()].split('\n').map(line).collect::<Vec<String>>().join("\n");
        let start = range.start;
        if !desk.put(range, &new) {
            return Does::Note("the text would be too long".into());
        }
        desk.sheet.go(desk.first_letter(start), false);
        Does::Nothing
    }

    /// With something marked.
    fn marked_key(&mut self, c: char, from: usize, lines: bool, desk: &mut Desk) -> Does {
        let cursor = desk.sheet.cursor();
        let reach = if lines { Reach::Lines } else { Reach::With };
        match c {
            'd' | 'x' => return self.operate('d', from..cursor, reach, desk),
            'c' | 's' => return self.operate('c', from..cursor, reach, desk),
            'y' | '<' | '>' => return self.operate(c, from..cursor, reach, desk),
            'D' | 'X' => return self.operate('d', from..cursor, Reach::Lines, desk),
            'p' | 'P' => {
                let mut new = core::mem::take(desk.clipboard);
                match (lines, new.ends_with('\n')) {
                    (true, false) => new.push('\n'),
                    (false, true) => new.insert(0, '\n'),
                    _ => (),
                }
                let Some(range) = self.marked(desk.sheet) else { return Does::Nothing };
                desk.keep(range.clone(), lines);
                let start = range.start;
                desk.put(range, &new);
                let first = start + (!lines && new.starts_with('\n')) as usize;
                desk.sheet.go(if new.ends_with('\n') { desk.first_letter(first) } else { back(desk.text(), start + new.len()).max(start) }, false);
                self.changed = true;
                self.mode = Mode::Normal;
            }
            '~' | 'u' | 'U' => {
                let Some(range) = self.marked(desk.sheet) else { return Does::Nothing };
                self.changed = true;
                self.mode = Mode::Normal;
                let new = other_case(&desk.text()[range.clone()], c);
                let start = range.start;
                desk.put(range, &new);
                desk.sheet.go(start, false);
            }
            'J' => {
                let n = crate::sheet::lines(&desk.text()[from.min(cursor)..from.max(cursor)]);
                desk.sheet.go(from.min(cursor), false);
                self.mode = Mode::Normal;
                self.join(n.max(1), desk);
            }
            'o' => {
                self.mode = Mode::Visual(cursor, lines);
                desk.sheet.go(from, false);
            }
            'v' | 'V' => self.mode = if lines == (c == 'V') { Mode::Normal } else { Mode::Visual(from, c == 'V') },
            'i' | 'a' => self.first = Some(c),
            ':' => {
                self.lines = Some(desk.lines(from, cursor));
                self.open_line(':', "'<,'>");
            }
            _ => (),
        }
        Does::Nothing
    }

    fn open_line(&mut self, sign: char, typed: &str) {
        self.reset();
        (self.mode, self.typed) = (Mode::Line(sign), typed.into());
    }

    fn join(&mut self, times: usize, desk: &mut Desk) {
        self.changed = true;
        for _ in 0..times {
            let end = desk.sheet.end_of(desk.sheet.cursor());
            if end >= desk.last_line().max(desk.sheet.start_of(end)) && desk.sheet.start_of(end) == desk.last_line() {
                return;
            }
            let next = end + 1 + blanks(&desk.text()[end + 1..desk.sheet.end_of(end + 1)]);
            let gap = if desk.text()[..end].ends_with([' ', '\n']) || end == 0 || next == desk.sheet.end_of(next) || at(desk.text(), next) == Some(')') { "" } else { " " };
            desk.put(end..next, gap);
            desk.sheet.go(end, false);
        }
    }

    fn insert(&mut self, at: usize, desk: &mut Desk) {
        desk.sheet.go(at, false);
        (self.mode, self.changed) = (Mode::Insert, true);
    }

    fn normal(&mut self, c: char, desk: &mut Desk) -> Does {
        let cursor = desk.sheet.cursor();
        let (start, end) = (desk.sheet.start_of(cursor), desk.sheet.end_of(cursor));
        let behind = if cursor < end { on(desk.text(), cursor) } else { end };
        match c {
            'd' | 'c' | 'y' | '<' | '>' => {
                self.operator = Some((c, core::mem::take(&mut self.count)));
                return Does::Nothing;
            }
            'r' | 'Z' => {
                self.first = Some(c);
                return Does::Nothing;
            }
            'i' | 'I' | 'a' | 'A' => {
                let at = match c {
                    'i' => cursor,
                    'I' => desk.first_letter(cursor),
                    'a' => behind,
                    _ => end,
                };
                desk.sheet.began_at(at);
                self.insert(at, desk);
            }
            'o' | 'O' => {
                let indent: String = desk.text()[start..desk.first_letter(cursor)].into();
                let (place, new) = if c == 'o' { (end, format!("\n{indent}")) } else { (start, format!("{indent}\n")) };
                if desk.put(place..place, &new) {
                    self.insert(place + new.len() - (c == 'O') as usize, desk);
                }
            }
            'x' | 'X' | 's' => {
                let mut to = cursor;
                for _ in 0..self.times() {
                    to = if c == 'X' { back(desk.text(), to).max(start) } else if to < end { on(desk.text(), to) } else { to };
                }
                return self.operate(if c == 's' { 'c' } else { 'd' }, cursor..to, Reach::To, desk);
            }
            'D' => return self.operate('d', cursor..end, Reach::To, desk),
            'C' => return self.operate('c', cursor..end, Reach::To, desk),
            'S' => return self.operate('c', cursor..cursor, Reach::Lines, desk),
            'Y' => {
                let to = desk.line(crate::sheet::lines(&desk.text()[..cursor]) + self.times() - 1).max(cursor);
                return self.operate('y', cursor..to, Reach::Lines, desk);
            }
            'p' | 'P' => return self.paste(c == 'P', desk),
            'J' => {
                let n = self.times();
                self.join(n.max(2) - 1, desk);
            }
            '~' => {
                let mut to = cursor;
                for _ in 0..self.times() {
                    to = if to < end { on(desk.text(), to) } else { to };
                }
                self.changed = true;
                let new = other_case(&desk.text()[cursor..to], c);
                desk.put(cursor..to, &new);
            }
            'u' => {
                let times = self.times();
                let done = (0..times).take_while(|_| desk.sheet.step(false)).count();
                if done > 0 {
                    desk.back_to_change();
                }
                if done < times {
                    return Does::Note("nothing to take back".into());
                }
            }
            '.' => {
                self.reset();
                if self.last.is_empty() {
                    return Does::Nothing;
                }
                self.repeats = true;
                return Does::Again(self.last.clone());
            }
            'v' | 'V' => self.mode = Mode::Visual(cursor, c == 'V'),
            ':' | '/' | '?' => self.open_line(c, ""),
            _ => (),
        }
        self.count = 0;
        Does::Nothing
    }

    fn paste(&mut self, before: bool, desk: &mut Desk) -> Does {
        let times = self.times();
        if desk.clipboard.is_empty() {
            return Does::Note("nothing was cut out or copied".into());
        }
        if desk.clipboard.len() * times > crate::sheet::MOST {
            return Does::Note("the text would be too long".into());
        }
        let cursor = desk.sheet.cursor();
        let mut new = desk.clipboard.repeat(times);
        let lines = new.ends_with('\n');
        let mut place = match (lines, before) {
            (true, true) => desk.sheet.start_of(cursor),
            (true, false) => desk.sheet.end_of(cursor) + 1,
            (false, false) if cursor < desk.sheet.end_of(cursor) => on(desk.text(), cursor),
            (false, _) => cursor,
        };
        let mut first = place;
        if place > desk.text().len() {
            // Behind a last line that has no end.
            new.insert(0, '\n');
            new.pop();
            place = desk.text().len();
            first = place + 1;
        }
        if !desk.put(place..place, &new) {
            return Does::Note("the text would be too long".into());
        }
        self.changed = true;
        desk.sheet.go(if lines { desk.first_letter(first) } else { back(desk.text(), place + new.len()) }, false);
        Does::Nothing
    }

    /// A line behind `:`.
    fn run(&mut self, typed: &str, desk: &mut Desk) -> Does {
        let unknown = || Does::Note(format!(":{typed} isn't known here"));
        let Some((lines, rest)) = self.range(typed, desk) else { return unknown() };
        let end = rest.find(|c: char| !c.is_alphabetic()).unwrap_or(rest.len());
        let (name, behind) = rest.split_at(end);
        if name == "s" {
            return self.substitute(lines.unwrap_or_else(|| desk.lines(desk.sheet.cursor(), desk.sheet.cursor())), behind, desk);
        }
        let (force, file) = behind.strip_prefix('!').map_or((false, behind), |b| (true, b));
        let file = file.trim();
        match (name, file) {
            ("", "") => {
                if let Some(lines) = lines {
                    let last = desk.sheet.start_of(lines.end.saturating_sub(1).max(lines.start));
                    desk.sheet.go(desk.first_letter(last), false);
                }
                Does::Nothing
            }
            ("w", "") => Does::Wish(Wish::Save),
            ("w", file) => Does::Wish(Wish::Copy(file.into(), force)),
            ("sav" | "saveas", file) if !file.is_empty() => Does::Wish(Wish::SaveAs(file.into(), force)),
            ("wq" | "x", "") => Does::Wish(Wish::SaveAndLeave),
            ("q", "") if force => Does::Wish(Wish::Discard),
            ("q", "") => Does::Wish(Wish::LeaveIfSaved),
            ("d" | "y", "") => {
                let lines = lines.unwrap_or_else(|| desk.lines(desk.sheet.cursor(), desk.sheet.cursor()));
                self.operate(if name == "d" { 'd' } else { 'y' }, lines.start..lines.end.saturating_sub(1).max(lines.start), Reach::Lines, desk)
            }
            _ => unknown(),
        }
    }

    /// `%`, `3`, `1,$`, `'<,'>` in front of a command: those lines, and the rest. `None`: it isn't one.
    fn range<'t>(&mut self, typed: &'t str, desk: &Desk) -> Option<(Option<Range<usize>>, &'t str)> {
        if let Some(rest) = typed.strip_prefix("'<,'>") {
            return Some((self.lines.take(), rest));
        }
        if let Some(rest) = typed.strip_prefix('%') {
            return Some((Some(0..desk.text().len()), rest));
        }
        let one = |t: &'t str| -> Option<(usize, &'t str)> {
            if let Some(rest) = t.strip_prefix('.') {
                return Some((desk.sheet.cursor(), rest));
            }
            if let Some(rest) = t.strip_prefix('$') {
                return Some((desk.last_line(), rest));
            }
            let end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
            Some((desk.line(t[..end].parse::<usize>().ok()?.saturating_sub(1)), &t[end..]))
        };
        let Some((from, rest)) = one(typed) else { return Some((None, typed)) };
        let (to, rest) = match rest.strip_prefix(',') {
            Some(rest) => one(rest)?,
            None => (from, rest),
        };
        Some((Some(desk.lines(from, to)), rest))
    }

    /// `/old/new/g`; the old words are meant as they are written.
    fn substitute(&mut self, lines: Range<usize>, typed: &str, desk: &mut Desk) -> Does {
        let mut chars = typed.chars();
        let Some(by) = chars.next().filter(|c| !c.is_whitespace()) else { return Does::Note("as in :s/old/new/g".into()) };
        let mut parts = alloc::vec![String::new()];
        while let Some(c) = chars.next() {
            match (c, parts.last_mut()) {
                ('\\', Some(last)) => match chars.next() {
                    Some('n') => last.push('\n'),
                    Some('t') => last.push('\t'),
                    Some(c) if c == by || c == '\\' => last.push(c),
                    c => {
                        last.push('\\');
                        last.extend(c);
                    }
                },
                (c, _) if c == by => parts.push(String::new()),
                (c, Some(last)) => last.push(c),
                _ => (),
            }
        }
        let (old, new, how) = match &parts[..] {
            [old, new] => (old, new, ""),
            [old, new, how] if how.chars().all(|c| matches!(c, 'g' | 'i')) => (old, new, how.as_str()),
            _ => return Does::Note("as in :s/old/new/g".into()),
        };
        let old = if old.is_empty() { &self.search.0 } else { old };
        if old.is_empty() {
            return Does::Note("as in :s/old/new/g".into());
        }
        let (all, fold) = (how.contains('g'), how.contains('i'));
        let text = &desk.text()[lines.clone()];
        let (mut out, mut rest, mut hits, mut in_line, mut last) = (String::new(), text, 0usize, false, None);
        while !rest.is_empty() {
            let behind = if in_line && !all { None } else if fold { path::behind(rest, old) } else { rest.strip_prefix(old.as_str()) };
            if let Some(behind) = behind {
                last = Some(lines.start + out.len());
                out += new;
                rest = behind;
                (hits, in_line) = (hits + 1, true);
                continue;
            }
            let Some(c) = rest.chars().next() else { break };
            in_line &= c != '\n';
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
        let Some(last) = last else { return Does::Note(format!("{old}: not there")) };
        if !desk.put(lines, &out) {
            return Does::Note("the text would be too long".into());
        }
        self.changed = true;
        desk.sheet.go(desk.first_letter(last), false);
        Does::Note(format!("{hits} changed"))
    }
}

fn other_case(text: &str, how: char) -> String {
    let one = |c: char| match how {
        'u' => path::low(c),
        // ß has none of its own.
        'U' if c != 'ß' => c.to_uppercase().next().unwrap_or(c),
        '~' if c.is_uppercase() => path::low(c),
        '~' if c != 'ß' => c.to_uppercase().next().unwrap_or(c),
        _ => c,
    };
    text.chars().map(one).collect()
}
