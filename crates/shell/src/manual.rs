//! The manual: `man amiga-500`, `man -k hard disk`. Its pages come from crates/manual and are only in commands.app, beside the program that shows them: so they are as old
//! as the system itself, and an update brings both. Stan reads the same pages, but never more of one than he needs.

use crate::{
    help, path,
    streams::{Fixed, Input},
    text,
    work::{Ctx, Res, Thing},
};
use alloc::{format, string::String, vec, vec::Vec};
use flyback_home::{Ink, Line, Span};

/// A page, as crates/manual makes them.
#[derive(Clone, Copy, Debug)]
pub struct Book {
    pub name: &'static str,
    pub title: &'static str,
    /// The chapter that it is in.
    pub part: &'static str,
    /// What it is about, in a few words.
    pub about: &'static str,
    /// Titles begin with `#`, the rest is Markdown.
    pub text: &'static str,
}

/// What stands below one title of a page. What comes before the first has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub deep: usize,
    pub title: &'static str,
    pub text: &'static str,
}

/// Where somebody finds these words.
pub struct Hit {
    pub book: Book,
    pub section: Section,
    pub weight: usize,
    /// So many of the words are there, and so many of them in its title or that of its page.
    pub found: usize,
    pub named: usize,
}

/// No search has more words.
const MOST_WORDS: usize = 24;

impl Book {
    pub fn sections(&self) -> Vec<Section> {
        let (mut all, mut is_code) = (Vec::new(), false);
        let (mut deep, mut title, mut from, mut at) = (0, "", 0, 0);
        for line in self.text.split_inclusive('\n') {
            is_code ^= line.starts_with("```");
            let rest = line.trim_start_matches('#');
            if !is_code && rest.len() < line.len() && rest.starts_with(' ') {
                all.push(Section { deep, title, text: self.text[from..at].trim_matches('\n') });
                (deep, title, from) = (line.len() - rest.len(), rest.trim(), at + line.len());
            }
            at += line.len();
        }
        all.push(Section { deep, title, text: self.text[from..].trim_matches('\n') });
        all.retain(|s| !s.title.is_empty() || !s.text.is_empty());
        all
    }

    fn is(&self, name: &str) -> bool {
        path::same(self.name, name) || path::same(self.title, name)
    }
}

/// Small letters, and only the words. `hard-disk` is two.
pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(MOST_WORDS).map(String::from).collect()
}

/// `disks` is found by `disk`, and the other way round. One or two letters have to be the whole word.
fn has(text: &str, word: &str) -> usize {
    let stem = word.strip_suffix('s').filter(|w| w.len() > 3).unwrap_or(word);
    if stem.len() > 2 {
        return text.matches(stem).count();
    }
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| *w == word).count()
}

/// The page of this name, or the only one that begins like it or has it in its name.
pub fn page<'a>(books: &'a [Book], name: &str) -> Option<&'a Book> {
    let name = words(name).join("-");
    let only = |fits: &dyn Fn(&Book) -> bool| {
        let mut all = books.iter().filter(|b| fits(b));
        all.next().filter(|_| all.next().is_none())
    };
    if name.is_empty() {
        return None;
    }
    books.iter().find(|b| b.name == name).or_else(|| only(&|b| b.name.starts_with(&name))).or_else(|| only(&|b| b.name.split('-').any(|w| w == name)))
}

/// What stands below the title that these words are of, with all titles below that one.
fn below(book: &Book, wanted: &[String]) -> Vec<Section> {
    let all = book.sections();
    let count = |s: &Section| {
        let title = s.title.to_lowercase();
        wanted.iter().filter(|w| has(&title, w) > 0).count()
    };
    let Some(best) = all.iter().map(count).max().filter(|n| *n > 0) else { return Vec::new() };
    let from = all.iter().position(|s| count(s) == best).unwrap_or_default();
    let deep = all[from].deep;
    let more = all[from + 1..].iter().take_while(|s| s.deep > deep).count();
    all[from..=from + more].to_vec()
}

/// The sections that have to do with these words, the best first. `all`: only those that have every word, in their text, their title or the name of their page.
pub fn search(books: &[Book], wanted: &[String], all: bool) -> Vec<Hit> {
    let mut sections: Vec<(Book, Section, Vec<usize>)> = Vec::new();
    for book in books {
        let page = format!("{} {}", book.title, book.about).to_lowercase();
        for section in book.sections() {
            let (title, text) = (section.title.to_lowercase(), section.text.to_lowercase());
            let found = wanted.iter().map(|w| 8 * has(&title, w).min(1) + 4 * has(&page, w).min(1) + has(&text, w).min(3)).collect();
            sections.push((*book, section, found));
        }
    }
    // What stands everywhere says little.
    let rare: Vec<usize> = (0..wanted.len()).map(|i| 1000 / (4 + sections.iter().filter(|s| s.2[i] > 0).count())).collect();
    let fits = |found: &[usize]| if all { found.iter().all(|n| *n > 0) } else { found.iter().any(|n| *n > 0) };
    let weigh = |found: &[usize]| {
        let sum: usize = found.iter().zip(&rare).map(|(n, rare)| n * rare).sum();
        // Two words in one place are worth more than one of them twice.
        sum * found.iter().filter(|n| **n > 0).count()
    };
    let mut hits: Vec<Hit> = sections.iter().filter(|s| !s.2.is_empty() && fits(&s.2)).map(|(book, section, found)| Hit { book: *book, section: *section, weight: weigh(found), found: found.iter().filter(|n| **n > 0).count(), named: found.iter().filter(|n| **n > 3).count() }).collect();
    hits.sort_by_key(|h| core::cmp::Reverse(h.weight));
    hits
}

/// Pages and titles that `man -k` shows at most, and titles of one page.
const SHOWN: usize = 12;
const TITLES: usize = 3;

/// Nothing ends a line in the middle of a word, but for a word that is wider than the screen.
struct Flow {
    width: usize,
    /// What goes on in a second line begins here.
    indent: usize,
    all: Vec<Line>,
    line: Line,
    len: usize,
}

impl Flow {
    fn new(width: usize, indent: usize) -> Self {
        Self { width: width.max(8), indent, all: Vec::new(), line: Line::new(), len: 0 }
    }

    fn put(&mut self, ink: Ink, text: &str) {
        self.len += text.chars().count();
        match self.line.last_mut() {
            Some(last) if last.ink == ink => last.text += text,
            _ => self.line.push(text::span(ink, text)),
        }
    }

    fn breaks(&mut self) {
        self.all.push(core::mem::take(&mut self.line));
        self.len = 0;
        if self.indent > 0 {
            self.put(Ink::Normal, &" ".repeat(self.indent));
        }
    }

    /// One word, which may have more than one ink: `F1`, with a dot behind it.
    fn word(&mut self, pieces: &[Span], spaced: bool) {
        let len: usize = pieces.iter().map(|p| p.text.chars().count()).sum();
        let is_new = self.len <= self.indent && self.line.iter().all(|s| s.text.trim().is_empty());
        if !is_new && self.len + usize::from(spaced) + len > self.width {
            self.breaks();
        } else if spaced && !is_new {
            let ink = self.line.last().map_or(Ink::Normal, |s| s.ink);
            // Between two words of one command, or of two things.
            self.put(if pieces.first().is_some_and(|p| p.ink == ink) { ink } else { Ink::Normal }, " ");
        }
        for piece in pieces {
            for c in piece.text.chars() {
                if self.len >= self.width {
                    self.breaks();
                }
                self.put(piece.ink, c.encode_utf8(&mut [0; 4]));
            }
        }
    }

    fn text(&mut self, text: &str) {
        let mut word: Vec<Span> = Vec::new();
        let mut spaced = false;
        for Span { ink, text } in inked(text) {
            for (i, part) in text.split(' ').enumerate() {
                if i > 0 {
                    if !word.is_empty() {
                        self.word(&core::mem::take(&mut word), spaced);
                    }
                    spaced = true;
                }
                if !part.is_empty() {
                    word.push(text::span(ink, part));
                }
            }
        }
        if !word.is_empty() {
            self.word(&word, spaced);
        }
    }

    fn end(mut self) -> Vec<Line> {
        self.all.push(self.line);
        self.all
    }
}

/// Code and what is strong are bright. A single star makes letters slant elsewhere, and nothing here.
fn inked(text: &str) -> Vec<Span> {
    let mut all: Vec<Span> = Vec::new();
    let mut put = |ink: Ink, text: &str| match all.last_mut() {
        _ if text.is_empty() => (),
        Some(last) if last.ink == ink => last.text += text,
        _ => all.push(text::span(ink, text)),
    };
    let mut strong = false;
    for (i, part) in text.split('`').enumerate() {
        if i % 2 == 1 {
            put(Ink::Bright, part);
            continue;
        }
        for (j, piece) in part.split("**").enumerate() {
            strong ^= j > 0;
            let mut plain = String::new();
            for (at, c) in piece.char_indices() {
                // `a * b` keeps its star.
                let before = piece[..at].chars().next_back().is_none_or(|c| c == ' ');
                let after = piece[at + c.len_utf8()..].chars().next().is_none_or(|c| c == ' ');
                if c != '*' || before && after && !piece[at + 1..].is_empty() && at > 0 {
                    plain.push(c);
                }
            }
            put(if strong { Ink::Bright } else { Ink::Normal }, &plain);
        }
    }
    all
}

fn flat(text: &str) -> usize {
    inked(text).iter().map(|s| s.text.chars().count()).sum()
}

fn cells(line: &str) -> Vec<String> {
    const STROKE: &str = "\u{1}";
    let line = line.trim().trim_start_matches('|').replace("\\|", STROKE);
    let line = line.strip_suffix('|').unwrap_or(&line);
    line.split('|').map(|c| c.trim().replace(STROKE, "|")).collect()
}

/// A table stands in columns if it is narrow enough, else each row is a block: its first cell, and the others below it.
fn table(lines: &[&str], columns: usize) -> Vec<Line> {
    const GAP: usize = 2;
    let mut rows: Vec<Vec<String>> = lines.iter().filter(|l| l.contains(|c: char| !matches!(c, '|' | '-' | ':' | ' '))).map(|l| cells(l)).collect();
    let titled = !lines.first().is_some_and(|l| cells(l).iter().all(String::is_empty));
    let titles = if titled && !rows.is_empty() { rows.remove(0) } else { Vec::new() };
    let count = rows.iter().chain([&titles]).map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..count).map(|i| rows.iter().chain([&titles]).filter_map(|r| r.get(i)).map(|c| flat(c)).max().unwrap_or(0)).collect();
    let before: usize = widths.iter().take(count.saturating_sub(1)).map(|w| w + GAP).sum();
    let mut all = Vec::new();
    // The last column may take several lines.
    if before + widths.last().copied().unwrap_or(0) <= columns || before * 5 <= columns * 2 {
        for (i, row) in [&titles].into_iter().filter(|t| !t.is_empty()).chain(&rows).enumerate() {
            let mut flow = Flow::new(columns, before);
            for (cell, width) in row.iter().zip(&widths).take(count - 1) {
                let used = flat(cell);
                inked(cell).iter().for_each(|s| flow.put(s.ink, &s.text));
                flow.put(Ink::Normal, &" ".repeat(width + GAP - used));
            }
            flow.text(row.get(count - 1).map_or("", |c| c));
            let mut lines = flow.end();
            if titled && i == 0 {
                lines.iter_mut().flatten().for_each(|s| s.ink = Ink::Dim);
            }
            all.extend(lines);
        }
        return all;
    }
    if titled && count < 3 {
        let mut flow = Flow::new(columns, 2);
        let words: Vec<&str> = titles.iter().map(String::as_str).filter(|t| !t.is_empty()).collect();
        flow.text(&words.join(" / "));
        let mut lines = flow.end();
        lines.iter_mut().flatten().for_each(|s| s.ink = Ink::Dim);
        all.extend(lines);
    }
    for row in &rows {
        let first = row.iter().position(|c| !c.is_empty()).unwrap_or(0);
        for (i, cell) in row.iter().enumerate().filter(|c| !c.1.is_empty()) {
            let title = titles.get(i).filter(|t| !t.is_empty() && count > 2 && i != first);
            let indent = if i == first { 0 } else { 2 };
            let mut flow = Flow::new(columns, 2);
            flow.put(Ink::Normal, &" ".repeat(indent));
            if let Some(title) = title {
                flow.put(Ink::Dim, title);
                flow.put(Ink::Dim, ": ");
            }
            flow.text(cell);
            all.extend(flow.end());
        }
    }
    all
}

/// How far a point of a list stands to the right, what is before its words, and these.
fn point(line: &str) -> Option<(usize, &str, &str)> {
    let rest = line.trim_start();
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let mark = match rest.as_bytes() {
        [b'-' | b'*', b' ', ..] => 2,
        _ if digits > 0 && rest[digits..].starts_with(". ") => digits + 2,
        _ => return None,
    };
    Some((line.len() - rest.len(), &rest[..mark], rest[mark..].trim()))
}

/// The lines of a text, without titles.
fn body(text: &str, columns: usize) -> Vec<Line> {
    let mut all: Vec<Line> = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while let Some(line) = lines.get(i) {
        i += 1;
        if line.starts_with("```") {
            for code in lines[i..].iter().take_while(|l| !l.starts_with("```")) {
                i += 1;
                let mut flow = Flow::new(columns, 4);
                flow.put(Ink::Bright, "  ");
                // As it is typed: spaces count.
                for c in code.chars() {
                    if flow.len >= flow.width {
                        flow.breaks();
                    }
                    flow.put(Ink::Bright, c.encode_utf8(&mut [0; 4]));
                }
                all.extend(flow.end());
            }
            i += 1;
            continue;
        }
        if line.starts_with('|') {
            let n = lines[i..].iter().take_while(|l| l.starts_with('|')).count();
            all.extend(table(&lines[i - 1..i + n], columns));
            i += n;
            continue;
        }
        if line.trim().is_empty() {
            all.push(vec![]);
            continue;
        }
        // A paragraph may have several lines in the file. One here ends with a full stop.
        let is_plain = |l: &str| !l.trim().is_empty() && !l.starts_with(['|', '`']) && point(l).is_none();
        let (indent, mark, first) = point(line).unwrap_or((0, "", line.trim()));
        let mut words = String::from(first);
        while let Some(next) = lines.get(i).filter(|l| is_plain(l) && !(words.starts_with("**") && words.ends_with("**"))) {
            words += " ";
            words += next.trim();
            i += 1;
        }
        let mut flow = Flow::new(columns, indent + mark.chars().count());
        flow.put(Ink::Normal, &format!("{:indent$}{mark}", ""));
        flow.text(&words);
        all.extend(flow.end());
    }
    all
}

fn shown(sections: &[Section], columns: usize) -> Vec<Line> {
    let mut all = Vec::new();
    for section in sections {
        if !section.title.is_empty() {
            if !all.is_empty() {
                all.push(vec![]);
            }
            let mut flow = Flow::new(columns, 0);
            // As pages of a manual always had them. Those below another one are as they are written.
            let title = if section.deep < 2 { section.title.to_uppercase() } else { section.title.into() };
            flow.text(&format!("**{title}**"));
            all.extend(flow.end());
        }
        all.extend(body(section.text, columns));
    }
    all
}

/// A page as it is read: from its name to the chapter behind it.
fn whole(book: &Book, columns: usize) -> Vec<Line> {
    let mut title = Flow::new(columns, 0);
    title.put(Ink::Bright, book.title);
    title.put(Ink::Normal, " ");
    title.word(&[text::span(Ink::Dim, format!("({})", book.part.replace(' ', "\u{A0}")))], true);
    let mut all = title.end();
    all.iter_mut().flatten().for_each(|s| s.text = s.text.replace('\u{A0}', " "));
    all.push(vec![]);
    all.extend(shown(&book.sections(), columns));
    all
}

fn rows(all: Vec<Line>) -> Input {
    Fixed::of(all.into_iter().map(|l| Thing::Row(l, None)))
}

/// All pages, by chapter.
fn list(books: &[Book], columns: usize) -> Vec<Line> {
    let wide = books.iter().map(|b| b.name.len()).max().unwrap_or(0) + 2;
    let mut all = Vec::new();
    let mut part = "";
    for book in books {
        if book.part != part {
            part = book.part;
            if !all.is_empty() {
                all.push(vec![]);
            }
            all.push(text::line(Ink::Dim, part));
        }
        // With large letters there is only room for one below the other.
        if wide + 20 > columns {
            all.push(text::line(Ink::Bright, book.name));
            let mut flow = Flow::new(columns, 2);
            flow.put(Ink::Normal, "  ");
            flow.text(book.about);
            all.extend(flow.end());
        } else {
            let mut flow = Flow::new(columns, wide);
            flow.put(Ink::Bright, &format!("{:wide$}", book.name));
            flow.text(book.about);
            all.extend(flow.end());
        }
    }
    all.push(vec![]);
    let mut flow = Flow::new(columns, 0);
    flow.text("`man disks` reads a page, `man amiga-500 hard disk` a part of it, `man cp` is about a command. `man -k sound` looks in all of them.");
    all.extend(flow.end());
    all
}

/// Commands and pages that have to do with something.
fn about(books: &[Book], wanted: &str, columns: usize) -> Res<Vec<Line>> {
    let found = words(wanted);
    let mut all = help::named(wanted, columns);
    // Whoever knows what he looks for gets what has all of it. Else some of it is better than nothing.
    let mut hits = search(books, &found, true);
    if hits.is_empty() && all.is_empty() {
        hits = search(books, &found, false);
    }
    if hits.is_empty() && all.is_empty() {
        return Err(format!("man: nothing has to do with {wanted}. man lists all pages, help all commands"));
    }
    let mut pages: Vec<(Book, Vec<&str>)> = Vec::new();
    for hit in hits {
        let at = pages.iter().position(|p| p.0.name == hit.book.name).unwrap_or(pages.len());
        if at == pages.len() {
            if at == SHOWN {
                continue;
            }
            pages.push((hit.book, Vec::new()));
        }
        if pages[at].1.len() < TITLES && !hit.section.title.is_empty() {
            pages[at].1.push(hit.section.title);
        }
    }
    if !pages.is_empty() && !all.is_empty() {
        all.push(vec![]);
    }
    for (book, titles) in pages {
        let name = format!("man {}", book.name);
        let mut flow = Flow::new(columns, 2);
        flow.put(Ink::Bright, &name);
        flow.put(Ink::Normal, "  ");
        flow.text(&if titles.is_empty() { String::from(book.about) } else { titles.join("; ") });
        all.extend(flow.end());
    }
    Ok(all)
}

/// `man` in this program. What the shell knows by itself never gets here.
pub fn man(ctx: &Ctx, books: &[Book], search: Option<&str>, typed: &[&str]) -> Res<Input> {
    if let Some(word) = search {
        let wanted = [word].iter().chain(typed).copied().collect::<Vec<_>>().join(" ");
        return about(books, wanted.trim(), ctx.columns).map(rows);
    }
    let Some((name, more)) = typed.split_first() else { return Ok(rows(list(books, ctx.columns))) };
    let all = typed.join(" ");
    let known = |name: &str| help::known(name, ctx.columns).filter(|_| more.is_empty());
    let exact = books.iter().find(|b| b.is(&all)).map(|b| (b, &[][..]));
    if let Some((book, more)) = exact.or_else(|| books.iter().find(|b| b.is(name)).map(|b| (b, more))).or_else(|| page(books, name).filter(|_| known(name).is_none()).map(|b| (b, more))) {
        if more.is_empty() {
            return Ok(rows(whole(book, ctx.columns)));
        }
        let sections = below(book, &words(&more.join(" ")));
        if sections.is_empty() {
            let titles: Vec<&str> = book.sections().iter().map(|s| s.title).filter(|t| !t.is_empty()).collect();
            return Err(format!("man: {} has nothing called {}. There is: {}", book.name, more.join(" "), titles.join("; ")));
        }
        return Ok(rows(shown(&sections, ctx.columns)));
    }
    known(name).map(rows).ok_or_else(|| {
        let near: Vec<&str> = {
            let mut names: Vec<&str> = search_names(books, &words(&all));
            names.truncate(3);
            names
        };
        if near.is_empty() { format!("man: there is no page {all}. man lists them all") } else { format!("man: there is no page {all}. Perhaps {}. man lists them all", near.join(", ")) }
    })
}

fn search_names(books: &[Book], wanted: &[String]) -> Vec<&'static str> {
    let mut all: Vec<&'static str> = Vec::new();
    for hit in search(books, wanted, false) {
        if !all.contains(&hit.book.name) {
            all.push(hit.book.name);
        }
    }
    all
}

/// The real ones, for tests.
#[cfg(test)]
pub fn pages() -> Vec<Book> {
    let all = flyback_manual::pages(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let keep = |s: String| &*String::leak(s);
    all.into_iter().map(|p| Book { name: keep(p.name), title: keep(p.title), part: keep(p.part), about: keep(p.about), text: keep(p.text) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::println;

    fn said(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| text::flat(l).trim_end().into()).collect()
    }

    /// `PAGE=disks COLUMNS=40` prints one.
    #[test]
    fn every_page_fits() {
        let books = pages();
        for columns in [30, 40, 80, 120] {
            for book in &books {
                let lines = whole(book, columns);
                for line in said(&lines).iter().chain(&said(&list(&books, columns))) {
                    assert!(line.chars().count() <= columns, "{} {columns}: {line}", book.name);
                }
                // Nothing of the marks is left, but for those in code.
                let plain: String = lines.iter().flatten().filter(|s| s.ink != Ink::Bright).map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n");
                for mark in ["`", "**", "](", "|---", "{next}"] {
                    assert!(!plain.contains(mark), "{}: {mark}", book.name);
                }
                // And no word is lost.
                let all = |t: &str| t.to_lowercase().chars().filter(|c| c.is_alphanumeric()).count();
                let (is, was) = (all(&said(&lines).concat()), all(&format!("{}{}{}", book.title, book.part, book.text)));
                assert!(is >= was, "{} {columns}: {is} of {was}", book.name);
            }
        }
        if let Ok(name) = std::env::var("PAGE") {
            println!("{}", said(&whole(page(&books, &name).unwrap(), std::env::var("COLUMNS").unwrap().parse().unwrap())).join("\n"));
        }
    }

    #[test]
    fn tables_and_lists() {
        let text = "One `a b` **two**, *three* * 4.\n\n- first point that is long\n  and goes on\n1. x\n\n| Key | | What |\n|---|---|---|\n| `F1` | | a \\| b |\n\n```\nls   -l\n```\n";
        assert_eq!(said(&body(text, 24)), ["One a b two, three * 4.", "", "- first point that is", "  long and goes on", "1. x", "", "Key    What", "F1     a | b", "", "  ls   -l"]);
        let wide = "| Name | Long | More |\n|---|---|---|\n| a | bbbbbbbbbbbbbbbb | cccccccccccc |\n";
        assert_eq!(said(&body(wide, 24)), ["a", "  Long: bbbbbbbbbbbbbbbb", "  More: cccccccccccc"]);
        let bare = "| | |\n|---|---|\n| `a` | b c |\n";
        assert_eq!(said(&body(bare, 24)), ["a  b c"]);
    }

    /// What people ask for is where they look for it.
    #[test]
    fn what_is_looked_for() {
        let books = pages();
        for (wanted, is) in [
            ("workbench", "installing-workbench"), ("install workbench 1.3", "installing-workbench"), ("amiga hard disk", "amiga-500"), ("black borders", "modes-and-geometry"), ("no sound", "troubleshooting"), ("nas share", "network-drives"),
            ("change disk", "disks"), ("pair controller", "bluetooth"), ("kickstart", "amiga-500"), ("dos hard disk", "a-hard-disk-for-dos"), ("greaseweazle", "real-floppy-disks"), ("wifi password", "wi-fi"), ("macintosh install system", "macintosh"),
        ] {
            let found: Vec<&str> = search(&books, &words(wanted), false).iter().map(|h| h.book.name).take(4).collect();
            assert!(found.contains(&is), "{wanted}: {found:?}");
        }
        assert_eq!(page(&books, "amiga").map(|b| b.name), Some("amiga-500"));
        assert_eq!(page(&books, "Installing Workbench").map(|b| b.name), Some("installing-workbench"));
        assert!(page(&books, "a").is_none() && page(&books, "").is_none() && page(&books, "xyz").is_none());
        let part = below(page(&books, "amiga-500").unwrap(), &words("hard disk"));
        assert_eq!((part.len(), part[0].title), (1, "A hard disk"));
    }
}
