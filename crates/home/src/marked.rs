//! Text of the transcript that is marked: which letters, whatever the screen makes of them. So a mark stays where it is while the screen
//! scrolls, and a line that the screen has wrapped is copied as one.

use crate::{Item, Line, Part, Transcript, grid_columns};
use alloc::{format, string::String, vec::Vec};
use core::ops::Range;

/// Between two letters of the transcript, in the order in which they are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    pub block: usize,
    /// 0: what was typed, with its folder; the parts of the block follow.
    pub part: usize,
    /// Of a text; the names of a list count as lines, too.
    pub line: usize,
    /// So many letters are before it.
    pub at: usize,
}

impl Point {
    /// Instead of a block: the line that is being typed. It is behind all of them.
    pub const TYPING: usize = usize::MAX;

    pub fn is_beside(&self, other: &Self) -> bool {
        self.start() == other.start()
    }

    /// The beginning of its line.
    pub fn start(&self) -> Self {
        Self { at: 0, ..*self }
    }
}

/// Where the pointer is in a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Touch {
    /// The nearest place between two letters.
    pub edge: Point,
    /// The letter below the pointer, the last one if it is behind all of them.
    pub letter: usize,
}

/// Which letters are in which row of a line that was typed: it isn't wrapped at words, but where somebody has put a break, there is one.
/// Behind a full row there is one more if the cursor is there.
pub fn typed_rows(letters: impl Iterator<Item = char>, columns: usize, cursor: usize) -> Vec<Range<usize>> {
    let (mut rows, mut from, mut n) = (Vec::new(), 0, 0);
    for c in letters {
        if c == '\n' {
            rows.push(from..n);
            from = n + 1;
        } else if n - from == columns.max(1) {
            rows.push(from..n);
            from = n;
        }
        n += 1;
    }
    rows.push(from..n);
    if n - from == columns.max(1) && cursor >= n {
        rows.push(n..n);
    }
    rows
}

/// Row and column of the cursor in these.
pub fn typed_place(rows: &[Range<usize>], columns: usize, cursor: usize) -> (usize, usize) {
    let row = rows.iter().rposition(|r| r.start <= cursor).unwrap_or(0);
    (row, rows.get(row).map_or(0, |r| cursor - r.start.min(cursor)).min(columns.saturating_sub(1)))
}

fn flat(line: &Line) -> String {
    line.iter().map(|span| span.text.as_str()).collect()
}

fn item(item: &Item) -> String {
    if item.note.is_empty() { item.name.clone() } else { format!("{} {}", item.name, item.note) }
}

impl Transcript {
    /// Lines of a part that can be marked. Buttons, pictures and screens can't.
    fn lines_of(&self, block: usize, part: usize) -> usize {
        let Some(b) = self.blocks.get(block) else { return (block == Point::TYPING && part == 0) as usize };
        match part.checked_sub(1).map(|p| b.parts.get(p)) {
            None => b.typed.is_some() as usize,
            Some(Some(Part::Text(lines))) => lines.len(),
            Some(Some(Part::Items(items))) => items.len(),
            Some(Some(Part::Guest { lines, .. })) => 1 + lines.len(),
            Some(Some(Part::Slider { .. })) => 1,
            Some(_) => 0,
        }
    }

    /// The whole line that this is in.
    pub fn line_at(&self, p: Point) -> Option<String> {
        if p.block == Point::TYPING {
            return Some(format!("{} {}", self.prompt(&self.folder), self.typing));
        }
        let b = self.blocks.get(p.block)?;
        let Some(part) = p.part.checked_sub(1) else { return b.typed.as_ref().map(|typed| format!("{} {typed}", self.prompt(&b.folder))) };
        match b.parts.get(part)? {
            Part::Text(lines) => lines.get(p.line).map(flat),
            Part::Items(items) => items.get(p.line).map(item),
            Part::Guest { title, stands, lines } => p.line.checked_sub(1).map_or_else(|| Some(format!("{title}  {}", stands.words())), |l| lines.get(l).map(flat)),
            Part::Slider { name, value, .. } => Some(format!("{name} {value}")),
            _ => None,
        }
    }

    /// What is marked, `most` bytes of it, and whether that is all. Names that are beside each other on a screen of so many columns are so here.
    pub fn marked_text(&self, columns: usize, most: usize) -> (String, bool) {
        let mut out = String::new();
        let Some((from, to)) = self.marked else { return (out, true) };
        let blocks = (from.block..self.blocks.len()).take_while(|b| *b <= to.block).chain((to.block == Point::TYPING).then_some(Point::TYPING));
        let mut last: Option<Point> = None;
        for block in blocks {
            let parts = self.blocks.get(block).map_or(0, |b| b.parts.len());
            for part in 0..=parts {
                let across = match part.checked_sub(1).map(|p| &self.blocks[block].parts[p]) {
                    Some(Part::Items(items)) => grid_columns(items, columns),
                    _ => 1,
                };
                for line in 0..self.lines_of(block, part) {
                    let here = Point { block, part, line, at: 0 };
                    if here < from.start() {
                        continue;
                    }
                    if here > to {
                        return (out, true);
                    }
                    let text = self.line_at(here).unwrap_or_default();
                    let skip = if here == from.start() { from.at } else { 0 };
                    let take = if here == to.start() { to.at.saturating_sub(skip) } else { usize::MAX };
                    let text: String = text.chars().skip(skip).take(take).collect();
                    let is_beside = last.is_some_and(|l| (l.block, l.part) == (block, part)) && !line.is_multiple_of(across);
                    if out.len() + text.len() + 2 > most {
                        return (out, false);
                    }
                    if last.is_some() {
                        out += if !is_beside { "\n" } else if text.is_empty() { "" } else { "  " };
                    }
                    out += &text;
                    last = Some(here);
                }
            }
        }
        (out, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Ink, Span};
    use alloc::vec;

    #[test]
    fn rows() {
        let of = |text: &str, cursor| typed_rows(text.chars(), 4, cursor);
        assert_eq!((of("", 0), of("abcd", 0)), (vec![0..0; 1], vec![0..4; 1]));
        assert_eq!((of("abcd", 4), typed_place(&of("abcd", 4), 4, 4)), (vec![0..4, 4..4], (1, 0)));
        assert_eq!(of("abcde", 0), [0..4, 4..5]);
        assert_eq!(of("abcd\nx\n\ny", 0), [0..4, 5..6, 7..7, 8..9]);
        // In front of a break behind a full row, and behind it.
        let rows = of("abcd\nx", 0);
        assert_eq!([3, 4, 5, 6].map(|c| typed_place(&rows, 4, c)), [(0, 3), (0, 3), (1, 0), (1, 1)]);
    }

    #[test]
    fn copies() {
        let line = |text: &str| vec![Span { ink: Ink::Dim, text: text[..1].into() }, Span { ink: Ink::Normal, text: text[1..].into() }];
        let name = |name: &str, note: &str| Item { name: name.into(), note: note.into(), is_folder: false };
        let mut t = Transcript { folder: "~".into(), typing: "ec".into(), ..Transcript::default() };
        t.blocks = vec![
            Block { folder: "/".into(), typed: Some("ls".into()), parts: vec![Part::Items(vec![name("one", ""), name("two", "9"), name("three", "")]), Part::Buttons(vec!["Yes".into()]), Part::Text(vec![line("first Ä"), line("second")])], ..Block::default() },
            Block { parts: vec![Part::Slider { name: "volume".into(), value: 7, min: 0, max: 9 }], ..Block::default() },
        ];
        let p = |block, part, line, at| Point { block, part, line, at };
        let mut of = |from, to| {
            t.marked = Some((from, to));
            t.marked_text(16, 1000)
        };
        let all = |text: &str| (String::from(text), true);
        assert_eq!(of(p(0, 0, 0, 0), p(Point::TYPING, 0, 0, 3)), all("/ ls\none  two 9\nthree\nfirst Ä\nsecond\nvolume 7\n~ e"));
        assert_eq!(of(p(0, 3, 0, 6), p(0, 3, 1, 0)), all("Ä\n"));
        assert_eq!(of(p(0, 3, 0, 1), p(0, 3, 0, 3)), all("ir"));
        assert_eq!(of(p(0, 1, 0, 1), p(0, 1, 1, 0)), all("ne"));
        assert_eq!(of(p(0, 1, 1, 0), p(0, 1, 1, 99)), all("two 9"));
        // Things that aren't there any more.
        assert_eq!(of(p(7, 0, 0, 0), p(9, 0, 0, 0)), all(""));
        t.marked = Some((p(0, 0, 0, 0), p(1, 0, 0, 0)));
        assert_eq!(t.marked_text(16, 20), ("/ ls\none  two 9".into(), false));
    }
}
