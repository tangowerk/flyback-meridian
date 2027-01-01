//! `edit`: a text that is written in its block. The command is at work as long as the block is open, reads and saves; the keys go to
//! the `Page` at the `Port` in between, and the transcript gets what is in sight of it.

use crate::{
    keys::Key,
    path,
    safe::Writer,
    sheet::{self, Ends, MOST, Sheet, at_column, wide},
    text,
    vi::{self, Does, Vi},
    work::{Ctx, Found, Out, Res, pause, says},
};
use alloc::{format, rc::Rc, string::String, vec, vec::Vec};
use core::{
    future::poll_fn,
    ops::Range,
    task::Poll::{Pending, Ready},
};
use luneo_beam_home::{Entry, Fault, Ink, Kind, Line, Page as Sight, Row, Span};

const PIECE: usize = 16 * 1024;
/// From so many columns on there are numbers and longer lines below.
pub const FROM_WIDE: usize = 60;
/// Columns and rows of the largest screen.
const LARGEST_SCREEN: (usize, usize) = (300, 200);
/// Rows of a short text.
const FEW: usize = 6;
const LONG: usize = 1000;
const LONGEST_WORD: usize = 60;
const LONGEST_NAME: usize = 300;
const INDENT: &str = "  ";
const MORE_KEYS: [(&str, &str); 4] = [("Ctrl+S", "save"), ("Ctrl+O", "save as"), ("Ctrl+F", "find"), ("Esc", "leave")];
const NAME_KEYS: [(&str, &str); 2] = [("Enter", "save"), ("Esc", "don't")];
const VI_KEYS: [(&str, &str); 3] = [("i", "write"), (":w", "save"), (":q", "leave")];
const INSERT_KEYS: [(&str, &str); 1] = [("Esc", "commands")];
const KEYS: [(&str, &str); 3] = [("Ctrl+S", "save"), ("Ctrl+F", "find"), ("Esc", "leave")];
const FIND_KEYS: [(&str, &str); 3] = [("Enter", "next"), ("Up", "before"), ("Esc", "done")];
const LEAVE: &[&str] = &["Save", "Discard", "Go on editing"];

const REPLACE: &[&str] = &["Replace", "Another name", "Go on editing"];
/// Two clicks, or three, so many microseconds one after the other at most.
const CLICKS: u64 = 400_000;

#[derive(Clone, PartialEq, Eq)]
pub enum Wish {
    Save,
    /// Asks if something isn't saved.
    Leave,
    /// Only says so then.
    LeaveIfSaved,
    SaveAndLeave,
    Discard,
    /// Under another name, which it has from then on; true: nobody is asked if there is one already.
    SaveAs(String, bool),
    /// Only a copy.
    Copy(String, bool),
}

struct Find {
    word: String,
    /// Where the cursor was.
    from: usize,
    missing: bool,
}

pub struct Page {
    pub path: String,
    sheet: Sheet,
    ends: Ends,
    /// As it is on the card.
    saved: Rc<str>,
    on_card: bool,
    is_script: bool,
    find: Option<Find>,
    /// The name that is typed for it, to save it as that.
    naming: Option<String>,
    vi: Option<Vi>,
    /// When and where somebody clicked last, and how often.
    click: (u64, usize, u8),
    /// Instead of the keys, until the next one is pressed.
    note: String,
    wish: Option<Wish>,
    saving: bool,
    /// The first line and column in sight, and how many lines there are.
    top: usize,
    left: usize,
    height: usize,
    /// Turned away from the cursor by the wheel.
    away: bool,
    changed: bool,
    /// Columns and rows of the screen it was laid out for.
    size: (usize, usize),
}

impl Page {
    fn new(path: String, content: Option<(String, Ends)>, vi: bool) -> Self {
        let on_card = content.is_some();
        let (text, ends) = content.unwrap_or((String::new(), Ends::Unix));
        let is_script = is_script(&path, &text);
        Self {
            path, saved: text.as_str().into(), sheet: Sheet::new(text), ends, on_card, is_script, find: None, naming: None, vi: vi.then(Vi::default), click: (0, 0, 0), note: String::new(), wish: None, saving: false,
            top: 0, left: 0, height: FEW, away: false, changed: true, size: (0, 0),
        }
    }

    fn is_changed(&self) -> bool {
        *self.saved != *self.sheet.text()
    }

    /// The name of its file, if that isn't as it is here.
    pub fn unsaved(&self) -> Option<String> {
        self.is_changed().then(|| path::name(&self.path).into())
    }

    pub fn is_saving(&self) -> bool {
        self.saving
    }

    /// Only waits for keys.
    pub fn is_idle(&self) -> bool {
        !self.saving && self.wish.is_none()
    }

    fn touched(&mut self) {
        (self.changed, self.away) = (true, false);
        self.note.clear();
    }

    pub fn leave(&mut self) {
        self.touched();
        (self.find, self.naming) = (None, None);
        self.wish = Some(Wish::Leave);
    }

    /// `clipboard` stays when the text is left.
    pub fn key(&mut self, key: Key, shift: bool, ctrl: bool, clipboard: &mut String) {
        self.touched();
        let Some(vi) = &mut self.vi else { return self.type_key(key, shift, ctrl, clipboard) };
        let mut desk = vi::Desk { sheet: &mut self.sheet, ends: self.ends, top: self.top, height: self.height, clipboard };
        match vi.key(key, &mut desk) {
            Does::Nothing => (),
            Does::Note(note) => self.note = note,
            Does::Wish(wish) => self.wish = Some(wish),
            Does::Type(Key::Ctrl('o' | 'f')) => (),
            Does::Type(key) => self.type_key(key, shift, ctrl, clipboard),
            Does::Again(keys) => {
                keys.into_iter().for_each(|k| self.key(k, false, false, clipboard));
                if let Some(vi) = &mut self.vi {
                    vi.done();
                }
            }
        }
    }

    /// Whether Escape is no way out of it.
    pub fn is_vi(&self) -> bool {
        self.vi.is_some()
    }

    /// vi has the whole screen, as everywhere.
    pub fn is_whole(&self) -> bool {
        self.is_vi()
    }

    fn type_key(&mut self, key: Key, shift: bool, ctrl: bool, clipboard: &mut String) {
        if self.naming.is_some() {
            return self.name_key(key);
        }
        if self.find.is_some() && self.find_key(key) {
            return;
        }
        let s = &mut self.sheet;
        let page = self.height.saturating_sub(1).max(1) as isize;
        let is_marked = !s.marked().is_empty();
        match key {
            Key::Char(c) => self.put(c.encode_utf8(&mut [0; 4])),
            Key::Enter => {
                let new = format!("\n{}", s.indentation());
                self.put(&new);
            }
            Key::Tab { back } => self.indent(back),
            Key::Backspace { word } | Key::Delete { word } => {
                let there = if matches!(key, Key::Delete { .. }) { s.right(word) } else { s.left(word) };
                let range = if is_marked { s.marked() } else { there.min(s.cursor())..there.max(s.cursor()) };
                s.replace(range, "", self.ends);
            }
            // Out of what is marked to its end.
            Key::Left { word: false } if is_marked && !shift => s.go(s.marked().start, false),
            Key::Right { word: false } if is_marked && !shift => s.go(s.marked().end, false),
            Key::Left { word } => s.go(s.left(word), shift),
            Key::Right { word } => s.go(s.right(word), shift),
            Key::Home => s.go(if ctrl { 0 } else { s.home() }, shift),
            Key::End => s.go(if ctrl { s.text().len() } else { s.end_of(s.cursor()) }, shift),
            Key::Up { .. } => s.go_lines(-1, shift),
            Key::Down { .. } => s.go_lines(1, shift),
            Key::PageUp => s.go_lines(-page, shift),
            Key::PageDown => s.go_lines(page, shift),
            Key::Ctrl('a') => s.mark(0..s.text().len()),
            Key::Ctrl('c' | 'x') if is_marked => {
                *clipboard = s.text()[s.marked()].into();
                if key == Key::Ctrl('x') {
                    s.replace(s.marked(), "", self.ends);
                }
            }
            Key::Ctrl('v') => self.put(clipboard),
            Key::Ctrl(c @ ('y' | 'z')) => {
                let again = c == 'y' || shift;
                if !s.step(again) {
                    self.note = if again { "nothing to do again" } else { "nothing to take back" }.into();
                }
            }
            Key::Ctrl('f') => {
                let marked = &s.text()[s.marked()];
                let word = if marked.contains('\n') || marked.chars().count() > LONGEST_WORD { "" } else { marked };
                self.find = Some(Find { word: word.into(), from: s.marked().start, missing: false });
            }
            Key::Ctrl('s') => self.wish = Some(Wish::Save),
            Key::Ctrl('o') => self.naming = Some(path::shown(&self.path)),
            Key::Escape => self.wish = Some(Wish::Leave),
            Key::Ctrl(_) | Key::Insert | Key::F(_) | Key::Alt(_) => (),
        }
    }

    /// Of the clipboard, in place of what is marked. vi takes it only where letters are typed.
    pub fn paste(&mut self, text: &str) {
        self.touched();
        if self.vi.as_ref().is_some_and(|vi| vi.line().is_some()) {
            // Below the text, a word that is looked for.
            text.lines().next().unwrap_or("").chars().for_each(|c| self.key(Key::Char(c), false, false, &mut String::new()));
        } else if self.naming.is_some() || self.find.is_some() {
            text.lines().next().unwrap_or("").chars().for_each(|c| self.type_key(Key::Char(c), false, false, &mut String::new()));
        } else if self.vi.as_ref().is_some_and(|vi| !vi.types()) {
            self.note = "i first, then paste".into();
        } else {
            self.put(text);
        }
    }

    pub fn is_marked(&self) -> bool {
        !self.marks().is_empty()
    }

    pub fn marked(&self) -> &str {
        &self.sheet.text()[self.marks()]
    }

    fn put(&mut self, new: &str) {
        if !self.sheet.replace(self.sheet.marked(), new, self.ends) {
            self.note = format!("a text ends at {}", text::size(MOST as u64));
        }
    }

    /// Two spaces; of several lines all go in, or out.
    fn indent(&mut self, back: bool) {
        let s = &mut self.sheet;
        let marked = s.marked();
        if !back && !s.text()[marked.clone()].contains('\n') {
            return self.put(INDENT);
        }
        let start = s.start_of(marked.start);
        // A line of which nothing is marked stays.
        let last = if marked.end > marked.start && s.text()[..marked.end].ends_with('\n') { marked.end - 1 } else { marked.end };
        let range = start..s.end_of(last);
        let line = |l: &str| match back {
            true => l.strip_prefix(INDENT).or(l.strip_prefix(['\t', ' '])).unwrap_or(l).into(),
            false if l.is_empty() => String::new(),
            false => format!("{INDENT}{l}"),
        };
        let new = s.text()[range.clone()].split('\n').map(line).collect::<Vec<_>>().join("\n");
        if new == s.text()[range.clone()] {
            return;
        }
        let (cursor, before) = (s.cursor(), range.len());
        if !s.replace(range, &new, self.ends) {
            self.note = format!("a text ends at {}", text::size(MOST as u64));
        } else if marked.is_empty() {
            let end = s.end_of(start);
            s.go((cursor + new.len()).saturating_sub(before).clamp(start, end), false);
        } else {
            s.mark(start..start + new.len());
        }
    }

    fn name_key(&mut self, key: Key) {
        let Some(name) = &mut self.naming else { return };
        match key {
            Key::Char(c) if name.chars().count() < LONGEST_NAME => name.push(c),
            Key::Backspace { word: false } => _ = name.pop(),
            // Up to the folder.
            Key::Backspace { word: true } => name.truncate(name.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1)),
            Key::Ctrl('u') => name.clear(),
            Key::Enter => {
                let name = self.naming.take().unwrap_or_default();
                if !name.trim().is_empty() {
                    self.wish = Some(Wish::SaveAs(name.trim().into(), false));
                }
            }
            Key::Escape => self.naming = None,
            _ => (),
        }
    }

    /// False: the key isn't for the search, which ends.
    fn find_key(&mut self, key: Key) -> bool {
        let Some(f) = &mut self.find else { return false };
        let marked = self.sheet.marked();
        let (from, back) = match key {
            Key::Char(c) if f.word.chars().count() < LONGEST_WORD => {
                f.word.push(c);
                (f.from, false)
            }
            Key::Char(_) => return true,
            Key::Backspace { .. } => {
                f.word.pop();
                (f.from, false)
            }
            Key::Enter | Key::Down { .. } | Key::Ctrl('f') => (marked.end, false),
            Key::Up { .. } => (marked.start, true),
            Key::Escape => {
                self.find = None;
                return true;
            }
            _ => {
                self.find = None;
                return false;
            }
        };
        let found = self.sheet.find(&f.word, from, back);
        f.missing = found.is_none() && !f.word.is_empty();
        match found {
            Some(range) => self.sheet.mark(range),
            None => self.sheet.go(f.from, false),
        }
        true
    }

    /// Lines back (more than 0) or on; the cursor stays where it is.
    pub fn wheel(&mut self, lines: i32) {
        (self.changed, self.away) = (true, true);
        self.top = self.top.saturating_add_signed(-(lines as isize));
    }

    /// Into the text, at this place in sight.
    pub fn click(&mut self, row: usize, column: usize, mark: bool, now: u64) {
        self.touched();
        (self.find, self.naming) = (None, None);
        let start = self.sheet.line(self.top + row);
        let at = self.sheet.at_column(start, self.left + column);
        let (last, place, n) = self.click;
        let n = if !mark && n > 0 && place == at && now < last + CLICKS { n % 3 + 1 } else { 1 };
        self.click = (now, at, n);
        self.sheet.go(at, mark && self.vi.is_none());
        if let Some(vi) = &mut self.vi {
            return vi.clicked(&mut vi::Desk { sheet: &mut self.sheet, ends: self.ends, top: self.top, height: self.height, clipboard: &mut String::new() });
        }
        // Twice: the word. Three times: the line.
        match n {
            2 => self.sheet.mark(self.sheet.word_at(at)),
            3 => self.sheet.mark(start..(self.sheet.end_of(at) + 1).min(self.sheet.text().len())),
            _ => (),
        }
    }

    /// The mouse goes on with its button held: what is between is marked.
    pub fn drag(&mut self, row: usize, column: usize) {
        if self.vi.is_some() || self.find.is_some() || self.naming.is_some() {
            return;
        }
        let at = self.sheet.at_column(self.sheet.line(self.top + row), self.left + column);
        if at != self.sheet.cursor() {
            self.touched();
            self.click.2 = 0;
            self.sheet.go(at, true);
        }
    }

    fn marks(&self) -> Range<usize> {
        self.vi.as_ref().and_then(|v| v.marked(&self.sheet)).unwrap_or_else(|| self.sheet.marked())
    }

    /// What is in sight, if that isn't what was asked for the last time.
    pub fn look(&mut self, columns: usize, rows: usize) -> Option<Sight> {
        let (columns, rows) = (columns.min(LARGEST_SCREEN.0), rows.min(LARGEST_SCREEN.1));
        if !core::mem::take(&mut self.changed) && self.size == (columns, rows) {
            return None;
        }
        self.size = (columns, rows);
        let s = &self.sheet;
        let (text, cursor) = (s.text(), s.cursor());
        let lines = sheet::lines(text) + 1;
        let is_wide = columns >= FROM_WIDE;
        let numbers = if is_wide { (lines.ilog10() as usize + 1).max(3) } else { 0 };
        let whole = self.is_whole();
        let width = Sight::width(columns, numbers, whole);
        // What was typed, the frame and the line that follows are to be seen, too.
        let below = if whole { 1 } else { 5 } + !is_wide as usize;
        let most = rows.saturating_sub(below).max(1);
        self.height = if whole { most } else { (lines + 1).max(self.height).max(FEW).min(most) };
        let (line, column) = (sheet::lines(&text[..cursor]), s.column_of(cursor));
        if self.away {
            self.top = self.top.min(lines.saturating_sub(self.height));
        } else {
            self.top = self.top.clamp((line + 1).saturating_sub(self.height), line);
            if column < width {
                self.left = 0;
            } else if !(self.left..self.left + width).contains(&column) {
                self.left = if column < self.left { column.saturating_sub(width / 4) } else { column + 1 + width / 4 - width };
            }
        }
        let shown = self.height;
        let mut all = Vec::with_capacity(shown);
        let mut start = s.line(self.top);
        for n in self.top..self.top + shown {
            if n >= lines {
                all.push(Row { line: if whole { text::line(Ink::Dim, "~") } else { Line::new() }, ..Row::default() });
                continue;
            }
            let end = s.end_of(start);
            all.push(self.row(n + 1, start..end, width));
            start = end + 1;
        }
        let place = (line.checked_sub(self.top).filter(|r| *r < shown)).zip(column.checked_sub(self.left).filter(|c| *c < width));
        let (status, field) = self.status(Sight::width(columns, 0, whole), is_wide, (line + 1, column + 1));
        let cursor = field.map(|column| (shown, column)).or(place);
        Some(Sight { rows: all, numbers, status, cursor, whole })
    }

    fn row(&self, number: usize, line: Range<usize>, width: usize) -> Row {
        let (text, marked) = (&self.sheet.text()[line.clone()], self.marks());
        let (from, to) = (self.left, self.left + width);
        // In a very long line there are no inks, or it would take too long to get there.
        let skipped = if from > LONG { at_column(text, from) } else { 0 };
        let is_script = self.is_script && skipped == 0;
        let mut inks = Script::default();
        let mut spans: Vec<Span> = Vec::new();
        let mut push = |ink: Ink, c: char| match spans.last_mut() {
            Some(last) if last.ink == ink => last.text.push(c),
            _ => spans.push(text::span(ink, c)),
        };
        // One more than there are letters: the line's end can be marked, too.
        let (mut column, mut cut, mut marks) = (if skipped > 0 { self.sheet.column_of(line.start + skipped) } else { 0 }, false, None::<Range<usize>>);
        for (i, c) in text[skipped..].char_indices().map(|(i, c)| (skipped + i, Some(c))).chain([(text.len(), None)]) {
            if column >= to {
                cut = c.is_some();
                break;
            }
            let next = column + c.map_or(1, |c| wide(c, column));
            let ink = if is_script { inks.ink(&text[i..]) } else { Ink::Normal };
            let seen = column.max(from)..next.min(to);
            if marked.contains(&(line.start + i)) && !seen.is_empty() {
                marks = Some(marks.map_or(seen.start, |m| m.start)..seen.end);
            }
            for _ in if c.is_some() { seen } else { 0..0 } {
                match c {
                    Some('\t') | None => push(ink, ' '),
                    Some(c) if c.is_control() => push(Ink::Dim, '·'),
                    Some(c) => push(ink, c),
                }
            }
            column = next;
        }
        let marked = marks.map_or(0..0, |m| m.start - from..m.end - from);
        Row { number, line: spans, marked, cut: (from > 0 && !text.is_empty(), cut) }
    }

    /// The lines below the text, and the cursor's column in the first one, if somebody types there.
    fn status(&self, width: usize, is_wide: bool, (line, column): (usize, usize)) -> (Vec<Line>, Option<usize>) {
        let keys = |all: &[(&str, &str)]| -> Line {
            let mut out = Line::new();
            for (i, (key, what)) in all.iter().enumerate() {
                out.push(text::span(Ink::Normal, *key));
                out.push(text::span(Ink::Dim, format!(" {what}{}", if i + 1 < all.len() { "  " } else { "" })));
            }
            out
        };
        let name = cut(path::name(&self.path), width / 2);
        if let Some(f) = &self.find {
            let (label, room) = ("Find: ", width.saturating_sub(18));
            let skip = f.word.chars().count().saturating_sub(room);
            let word: String = f.word.chars().skip(skip).collect();
            let field = label.len() + word.chars().count();
            let mut first = vec![text::span(Ink::Dim, label), text::span(Ink::Bright, word)];
            if f.missing {
                first.push(text::span(Ink::Dim, "  not there"));
            }
            let below = if is_wide { vec![spread(first, keys(&FIND_KEYS), width)] } else { vec![first, keys(&FIND_KEYS)] };
            return (below, Some(field));
        }
        // A line that is typed below the text.
        let typed = match (&self.naming, self.vi.as_ref().and_then(Vi::line)) {
            (Some(name), _) => Some(("Save as: ", name.clone(), keys(&NAME_KEYS))),
            (None, line) => line.map(|l| ("", l, keys(&[("Esc", "back")]))),
        };
        if let Some((label, word, keys)) = typed {
            let room = width.saturating_sub(label.len() + if is_wide { 22 } else { 1 });
            let skip = word.chars().count().saturating_sub(room);
            let word: String = word.chars().skip(skip).collect();
            let field = label.len() + word.chars().count();
            let first = vec![text::span(Ink::Dim, label), text::span(Ink::Bright, word)];
            return (if is_wide { vec![spread(first, keys, width)] } else { vec![first, keys] }, Some(field.min(width - 1)));
        }
        let state = match (self.on_card, self.is_changed()) {
            (false, _) => "  new",
            (true, true) => "  changed",
            (true, false) => "",
        };
        let mode = self.vi.as_ref().map(Vi::note).filter(|n| !n.is_empty()).map_or(String::new(), |n| format!("  {n}"));
        let first = vec![text::span(Ink::Bright, name), text::span(Ink::Normal, state), text::span(Ink::Dim, mode)];
        let place = text::span(Ink::Dim, format!("{line}:{column}"));
        let below = if self.note.is_empty() {
            match &self.vi {
                Some(vi) if vi.types() => keys(&INSERT_KEYS),
                Some(_) => keys(&VI_KEYS),
                None if is_wide => keys(&MORE_KEYS),
                None => keys(&KEYS),
            }
        } else { text::line(Ink::Bright, self.note.as_str()) };
        let below = if is_wide {
            // The place keeps its width, or the keys would jump.
            let mut right = below;
            right.push(text::span(Ink::Dim, format!("{:>10}", place.text)));
            vec![spread(first, right, width)]
        } else {
            vec![spread(first, vec![place], width), below]
        };
        (below, None)
    }
}

fn length(line: &Line) -> usize {
    line.iter().map(|s| s.text.chars().count()).sum()
}

pub fn cut(name: &str, width: usize) -> String {
    if name.chars().count() <= width { name.into() } else { name.chars().take(width.saturating_sub(1)).chain(['…']).collect() }
}

/// One at the left and one at the right, if there is room for it.
pub fn spread(mut left: Line, right: Line, width: usize) -> Line {
    if let Some(gap) = width.checked_sub(length(&left) + length(&right)).filter(|g| *g > 0) {
        left.push(text::span(Ink::Dim, " ".repeat(gap)));
        left.extend(right);
    }
    left
}

/// The inks of a line of a script, letter by letter. It knows nothing of the lines before: quotes end with the line.
#[derive(Default)]
struct Script {
    /// The last letter, `None` at the beginning.
    last: Option<char>,
    quote: Option<char>,
    comment: bool,
    /// So many letters more have the ink of a word of the language.
    word: usize,
}

const WORDS: [&str; 16] = ["if", "then", "elif", "else", "fi", "for", "in", "do", "done", "while", "until", "case", "esac", "fn", "return", "local"];

impl Script {
    /// Of the first letter of what is left of the line.
    fn ink(&mut self, rest: &str) -> Ink {
        let Some(c) = rest.chars().next() else { return Ink::Normal };
        let last = self.last.replace(c);
        let parts = |c: char| c.is_whitespace() || ";&|()".contains(c);
        let begins = last.is_none_or(parts);
        if let Some(q) = self.quote {
            let escaped = q == '"' && last == Some('\\');
            if c == q && !escaped {
                self.quote = None;
            } else if c == '\\' && escaped {
                // The second one stands for itself.
                self.last = Some(' ');
            }
            return Ink::Bright;
        }
        self.comment |= c == '#' && begins;
        if self.comment {
            return Ink::Dim;
        }
        if matches!(c, '"' | '\'') && last != Some('\\') {
            self.quote = Some(c);
            return Ink::Bright;
        }
        if begins {
            let word = rest.split(parts).next().unwrap_or("");
            self.word = if WORDS.contains(&word) { word.len() } else { 0 };
        }
        if self.word > 0 {
            self.word -= 1;
            return Ink::Bright;
        }
        Ink::Normal
    }
}

/// What every system takes for a name. Whoever wrote a text can't choose another one any more.
fn is_name(name: &str) -> bool {
    !name.is_empty() && name.encode_utf16().count() <= 255 && !name.contains(|c: char| c.is_control() || "\"*:<>?\\|".contains(c)) && !name.ends_with(['.', ' '])
}

fn is_script(path: &str, text: &str) -> bool {
    let ending = path::name(path).rsplit_once('.').map(|n| n.1);
    ending.is_some_and(|e| path::same(e, "sh")) || text.starts_with("#!") && text.lines().next().is_some_and(|l| l.ends_with("sh"))
}

/// Opens a text, and ends when it is left.
pub async fn edit(ctx: &Ctx, typed: &str, vi: bool) -> Res<()> {
    let (path, found) = target(ctx, typed).await?;
    let content = match found {
        Some(f) => Some(read(ctx, &path, &f.entry).await?),
        None => None,
    };
    ctx.port.borrow_mut().page = Some(Page::new(path, content, vi));
    loop {
        let wish = poll_fn(|_| with(ctx, |p| p.wish.take()).map_or(Pending, Ready)).await;
        let leaves = match wish {
            Wish::Save => {
                save(ctx).await;
                false
            }
            Wish::SaveAs(name, sure) => {
                save_as(ctx, &name, sure).await;
                false
            }
            Wish::Copy(name, sure) => {
                copy(ctx, &name, sure).await;
                false
            }
            Wish::SaveAndLeave => with(ctx, |p| p.on_card && !p.is_changed()) || save(ctx).await,
            Wish::LeaveIfSaved => with(ctx, |p| {
                let saved = !p.is_changed();
                if !saved {
                    (p.note, p.changed) = ("not saved. :w saves it, :q! leaves it".into(), true);
                }
                saved
            }),
            Wish::Discard => true,
            Wish::Leave => may_leave(ctx).await,
        };
        if leaves {
            // As in any shell, only the line stays that opened it.
            ctx.port.borrow_mut().page = None;
            ctx.out(Out::Left);
            return Ok(());
        }
    }
}

/// Asks if something isn't saved.
async fn may_leave(ctx: &Ctx) -> bool {
    if !with(ctx, |p| p.is_changed()) {
        return true;
    }
    let name = with(ctx, |p| cut(path::name(&p.path), 20));
    let leaves = match ctx.ask(format!("Save {name}?"), LEAVE).await {
        0 => save(ctx).await,
        1 => true,
        _ => false,
    };
    // Shows it again, without the question.
    with(ctx, |p| p.changed = true);
    leaves
}

/// The path that was meant, and what is there.
async fn target(ctx: &Ctx, typed: &str) -> Res<(String, Option<Found>)> {
    let whole = ctx.whole(typed);
    if let Some(f) = ctx.look(&whole).await? {
        return Ok((f.path.clone(), Some(f)));
    }
    let folder = ctx.find(path::parent(&whole)).await?;
    if !folder.is_folder() {
        return Err(says(&folder.path, &Fault::NotAFolder));
    }
    if !is_name(path::name(&whole)) {
        return Err(says(&whole, &Fault::BadName));
    }
    Ok((path::join(&folder.path, path::name(&whole)), None))
}

/// Where a text may go; `None`: it stays where it is, and the page says why.
async fn other(ctx: &Ctx, typed: &str, sure: bool) -> Option<String> {
    let note = |note: String| with(ctx, |p| (p.note, p.changed) = (note, true));
    let (path, found) = match target(ctx, typed).await {
        Ok(there) => there,
        Err(why) => {
            note(why);
            return None;
        }
    };
    let Some(f) = found else { return Some(path) };
    if matches!(f.entry.kind, Kind::Folder | Kind::Value | Kind::State) {
        note(format!("{}: can't be written over", path::shown(&path)));
        return None;
    }
    if sure || with(ctx, |p| p.path == path) {
        return Some(path);
    }
    if with(ctx, |p| p.is_vi()) {
        note(format!("{} is there already, ! writes over it", path::shown(&path)));
        return None;
    }
    let answer = ctx.ask(format!("{} is there already. Replace it?", path::shown(&path)), REPLACE).await;
    with(ctx, |p| {
        p.changed = true;
        if answer == 1 {
            p.naming = Some(typed.into());
        }
    });
    (answer == 0).then_some(path)
}

/// Saves it under another name, which it has from then on.
async fn save_as(ctx: &Ctx, typed: &str, sure: bool) {
    let Some(path) = other(ctx, typed, sure).await else { return };
    let before = with(ctx, |p| (core::mem::replace(&mut p.path, path), core::mem::replace(&mut p.on_card, false)));
    save(ctx).await;
    with(ctx, |p| {
        if !p.on_card {
            (p.path, p.on_card) = before;
        }
        p.is_script = is_script(&p.path, p.sheet.text());
    });
}

/// Writes a copy; the page keeps its name.
async fn copy(ctx: &Ctx, typed: &str, sure: bool) {
    let Some(path) = other(ctx, typed, sure).await else { return };
    if with(ctx, |p| p.path == path) {
        save(ctx).await;
        return;
    }
    let (text, ends) = {
        let mut port = ctx.port.borrow_mut();
        let Some(p) = &mut port.page else { return };
        p.saving = true;
        (String::from(p.sheet.text()), p.ends)
    };
    let done = store(ctx, &path, &text, ends).await;
    with(ctx, |p| {
        (p.saving, p.changed) = (false, true);
        p.note = done.map_or_else(|why| format!("not saved: {why}"), |()| format!("saved as {}", path::shown(&path)));
    });
}

/// The page is there as long as `edit` is at work.
fn with<T: Default>(ctx: &Ctx, f: impl FnOnce(&mut Page) -> T) -> T {
    ctx.port.borrow_mut().page.as_mut().map(f).unwrap_or_default()
}

async fn read(ctx: &Ctx, path: &str, entry: &Entry) -> Res<(String, Ends)> {
    let shown = path::shown(path);
    let not_text = || format!("{shown}: isn't a text in UTF-8");
    match entry.kind {
        Kind::Folder => return Err(says(path, &Fault::IsAFolder)),
        Kind::Value => return Err(format!("{shown}: is a value. {} = something changes it", path::name(path))),
        Kind::State => return Err(not_text()),
        Kind::File | Kind::Game => (),
    }
    let mut data = Vec::new();
    loop {
        if data.len().max(entry.size as usize) > MOST {
            return Err(format!("{shown}: is too large, edit takes up to {}", text::size(MOST as u64)));
        }
        let piece = ctx.read(path, data.len() as u64, PIECE).await?;
        if piece.is_empty() {
            break;
        }
        if piece.contains(&0) {
            return Err(not_text());
        }
        data.extend(piece);
    }
    pause().await;
    let text = sheet::decode(data).ok_or_else(not_text)?;
    pause().await;
    Ok(text)
}

/// True: all of it is on the card. Somebody may go on writing while it works.
async fn save(ctx: &Ctx) -> bool {
    let (path, text, ends) = {
        let mut port = ctx.port.borrow_mut();
        let Some(p) = &mut port.page else { return false };
        (p.note, p.saving, p.changed) = ("saving ...".into(), true, true);
        // As vi has it: every line has its end.
        if p.is_vi() && !p.sheet.text().is_empty() && !p.sheet.text().ends_with('\n') {
            let (cursor, end) = (p.sheet.cursor(), p.sheet.text().len());
            p.sheet.replace(end..end, "\n", p.ends);
            p.sheet.go(cursor, false);
        }
        (p.path.clone(), Rc::<str>::from(p.sheet.text()), p.ends)
    };
    let done = store(ctx, &path, &text, ends).await;
    with(ctx, |p| {
        (p.saving, p.changed) = (false, true);
        match done {
            Ok(()) => (p.saved, p.on_card, p.note) = (text, true, "saved".into()),
            Err(why) => p.note = format!("not saved: {why}"),
        }
        p.on_card && !p.is_changed()
    })
}

async fn store(ctx: &Ctx, path: &str, text: &str, ends: Ends) -> Result<(), Fault> {
    if ctx.now(|w| w.guest()).await.is_some_and(|g| path::inside(path, &g.folder).is_some()) {
        // A guest's disk takes a file in one piece, or leaves it as it was.
        let (p, (data, _)) = (String::from(path), sheet::encode(text, 0, text.len(), ends));
        return ctx.world(move |w| w.write(&p, 0, &data)).await;
    }
    let p = String::from(path);
    let over = match ctx.world(move |w| w.entry(&p)).await {
        Ok(_) => true,
        Err(Fault::NotFound) => false,
        Err(why) => return Err(why),
    };
    let mut to = Writer::on(ctx, path, over).await;
    let done = write_all(&mut to, text, ends).await;
    if done.is_err() {
        to.give_up().await;
    }
    done
}

async fn write_all(to: &mut Writer, text: &str, ends: Ends) -> Result<(), Fault> {
    let mut at = 0;
    while at < text.len() {
        let (data, next) = sheet::encode(text, at, PIECE, ends);
        to.write(data).await?;
        at = next;
    }
    to.finish().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inks_of_a_script() {
        let inks = |line: &str| {
            let mut script = Script::default();
            line.char_indices().map(|(i, _)| match script.ink(&line[i..]) { Ink::Dim => 'd', Ink::Bright => 'b', _ => '.' }).collect::<String>()
        };
        assert_eq!(inks("if [ \"$a\" ]; then # x"), "bb...bbbb....bbbb.ddd");
        assert_eq!(inks("echo a#b 'c # d' done;"), ".........bbbbbbb.bbbb.");
        assert_eq!(inks(r#"echo \" "a\"b" iffy"#), "........bbbbbb.....");
    }

    #[test]
    fn names() {
        assert!(is_name("Größe 2.sh") && ["a:b", "a.", "", "x\ty", "a?"].iter().all(|n| !is_name(n)));
    }
}
