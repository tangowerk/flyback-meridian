//! `less`: a text page by page on the whole screen, read in pieces as far as somebody goes. `man` and `watch` show theirs in it, too.
//!
//! Like the text of `edit` it is at `Port`, gets the keys as long as it is open, and is looked at by whoever draws the shell.

use crate::{
    keys::Key,
    page::{FROM_WIDE, cut, spread},
    regex::{Desk, Regex},
    streams::{Batch, Input, is_binary},
    text,
    work::{Ctx, Out, Res, Thing, pause},
};
use alloc::{boxed::Box, format, rc::Rc, string::String, vec, vec::Vec};
use core::{future::{Future, poll_fn}, mem::take, ops::Range, pin::Pin, task::Poll};
use luneo_beam_home::{Ink, Line, Page as Sight, Row};

/// Bytes that are kept, so that one can go back.
const MOST: usize = 16 << 20;
const BLOCK: usize = 16 << 10;
/// Bytes after which a line goes on as another one.
const LONGEST: usize = 4000;
/// Letters that are looked through in one turn.
const AT_ONCE: usize = 8000;
const LONGEST_WORD: usize = 200;
const LARGEST_SCREEN: (usize, usize) = (400, 200);

/// What was read so far.
struct Text {
    blocks: Vec<Vec<u8>>,
    len: usize,
    /// Where each line begins, also one that has no letter yet.
    starts: Vec<u32>,
    returned: bool,
}

impl Text {
    fn new() -> Self {
        Self { blocks: Vec::new(), len: 0, starts: vec![0], returned: false }
    }

    fn push(&mut self, bytes: &[u8]) {
        for &b in bytes {
            let at = self.len as u32;
            let returned = take(&mut self.returned) && b != b'\n';
            let long = self.starts.last().is_some_and(|s| at - s >= LONGEST as u32) && b & 0xC0 != 0x80 && !matches!(b, b'\n' | b'\r');
            if returned || long {
                self.starts.push(at);
            }
            match self.blocks.last_mut().filter(|b| b.len() < BLOCK) {
                Some(block) => block.push(b),
                None => {
                    let mut block = Vec::with_capacity(BLOCK);
                    block.push(b);
                    self.blocks.push(block);
                }
            }
            self.len += 1;
            if b == b'\n' {
                self.starts.push(at + 1);
            }
            self.returned = b == b'\r';
        }
    }

    fn lines(&self) -> usize {
        let empty = self.starts.last().is_some_and(|s| *s as usize == self.len);
        self.starts.len() - empty as usize
    }

    fn line(&self, n: usize) -> Vec<u8> {
        let from = self.starts.get(n).map_or(self.len, |s| *s as usize);
        let to = self.starts.get(n + 1).map_or(self.len, |s| *s as usize);
        let mut out: Vec<u8> = (from..to).map(|at| self.blocks[at / BLOCK][at % BLOCK]).collect();
        out.pop_if(|b| *b == b'\n');
        out.pop_if(|b| *b == b'\r');
        out
    }

    /// Its letters as they stand on the screen.
    fn letters(&self, n: usize) -> Vec<(char, Ink)> {
        let line = text::decode(&self.line(n));
        let (mut out, mut ink, mut rest) = (Vec::new(), Ink::Normal, line.chars());
        while let Some(c) = rest.next() {
            match c {
                '\t' => (0..8 - out.len() % 8).for_each(|_| out.push((' ', ink))),
                // As a terminal takes it: of all colours only bright and dim are left.
                '\x1b' if rest.as_str().starts_with('[') => {
                    let code = &rest.as_str()[1..];
                    let (code, end) = code.split_at(code.find(|c| ('@'..='~').contains(&c)).unwrap_or(code.len()));
                    rest = end.chars();
                    if rest.next() != Some('m') {
                        continue;
                    }
                    for n in code.split(';') {
                        match n {
                            "" | "0" | "22" => ink = Ink::Normal,
                            "1" => ink = Ink::Bright,
                            "2" => ink = Ink::Dim,
                            _ => (),
                        }
                    }
                }
                // A letter over another one, as printers made them bold.
                '\x08' => _ = out.pop(),
                c if c.is_control() => out.push(('·', Ink::Dim)),
                c => out.push((c, ink)),
            }
        }
        out
    }
}

/// Lines keep their inks on their way into the text.
fn bytes(batch: Batch) -> Vec<u8> {
    let things = match batch {
        Batch::Bytes(bytes) => return bytes,
        Batch::Things(things) => things,
    };
    let mut out = String::new();
    for thing in things {
        match thing {
            Thing::Row(line, _) if line.iter().any(|s| s.ink != Ink::Normal) => {
                for s in line {
                    out += match s.ink { Ink::Bright => "\x1b[1m", Ink::Dim => "\x1b[2m", _ => "\x1b[m" };
                    out += &s.text;
                }
            }
            thing => out += &thing.text(),
        }
        out.push('\n');
    }
    out.into_bytes()
}

/// Something that takes longer than a turn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Goal {
    /// The first one is 0.
    Line(usize),
    Percent(usize),
    End,
    /// The next line to look at.
    Find { line: usize, back: bool },
}

/// How it begins.
#[derive(Clone, Copy, Default)]
pub struct How {
    pub numbers: bool,
    /// Long lines are cut instead of wrapped.
    pub chop: bool,
    /// Large and small letters are the same.
    pub fold: bool,
    /// Something that is only looked at: any key ends it but those that move the text.
    pub glance: bool,
}

pub struct Pager {
    name: String,
    text: Text,
    ended: bool,
    how: How,
    /// The first line in sight, and which row of it.
    top: (usize, usize),
    left: usize,
    /// Rows and columns for the text.
    height: usize,
    width: usize,
    /// Below the text: `/` and what was typed behind it.
    typing: Option<(char, String)>,
    /// A number in front of a key.
    count: Option<usize>,
    find: Option<(Rc<Regex>, bool)>,
    hit: Option<(usize, Range<usize>)>,
    goal: Option<Goal>,
    /// The goal has to wait for more of the text.
    lacks: bool,
    /// It reads something that comes when it comes.
    talks: bool,
    note: String,
    over: bool,
    changed: bool,
    size: (usize, usize),
}

impl Pager {
    pub fn new(name: String, how: How) -> Self {
        Self {
            name, text: Text::new(), ended: false, how, top: (0, 0), left: 0, height: 20, width: 40, typing: None, count: None, find: None, hit: None, goal: None, lacks: false, talks: false, note: String::new(),
            over: false, changed: true, size: (0, 0),
        }
    }

    /// Another text in its place, whole.
    pub fn show(&mut self, name: String, text: &str) {
        (self.name, self.text, self.ended, self.hit, self.changed) = (name, Text::new(), true, None, true);
        self.text.push(text.as_bytes());
        self.top.0 = self.top.0.min(self.text.lines().saturating_sub(1));
        self.settle();
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Only waits for keys.
    pub fn is_idle(&self) -> bool {
        self.goal.is_none() && !self.over && (self.talks || !self.needs())
    }

    /// Letters in a line and lines of the screen that it has.
    pub fn size(&self) -> (usize, usize) {
        self.size
    }

    pub fn leave(&mut self) {
        self.over = true;
    }

    /// Some more than what is in sight is always there.
    fn needs(&self) -> bool {
        !self.ended && (self.lacks || self.text.lines() <= self.top.0 + 3 * self.height)
    }

    fn take(&mut self, batch: Batch) {
        let was = self.text.lines();
        self.text.push(&bytes(batch));
        self.lacks = false;
        self.changed |= was <= self.top.0 + self.height || self.goal.is_some();
        if self.text.len >= MOST {
            self.ended = true;
            self.note = format!("less keeps only the first {}", text::size(MOST as u64));
        }
    }

    fn end(&mut self) {
        (self.ended, self.lacks, self.changed) = (true, false, true);
        self.settle();
    }

    fn rows(&self, line: usize) -> usize {
        if self.how.chop { 1 } else { self.text.letters(line).len().div_ceil(self.width).max(1) }
    }

    fn forward(&mut self, rows: usize) {
        let mut inside = self.rows(self.top.0);
        for _ in 0..rows {
            if self.top.1 + 1 < inside {
                self.top.1 += 1;
            } else if self.top.0 + 1 < self.text.lines() {
                self.top = (self.top.0 + 1, 0);
                inside = self.rows(self.top.0);
            } else {
                break;
            }
        }
        self.settle();
    }

    fn back(&self, mut from: (usize, usize), rows: usize) -> (usize, usize) {
        for _ in 0..rows {
            if from.1 > 0 {
                from.1 -= 1;
            } else if from.0 > 0 {
                from = (from.0 - 1, self.rows(from.0 - 1) - 1);
            } else {
                break;
            }
        }
        from
    }

    /// The end of the text stays at the lower edge.
    fn settle(&mut self) {
        let lines = self.text.lines();
        if self.ended && self.top.0 + self.height >= lines {
            self.top = self.top.min(self.last_top());
        }
    }

    fn last_top(&self) -> (usize, usize) {
        let Some(last) = self.text.lines().checked_sub(1) else { return (0, 0) };
        self.back((last, self.rows(last) - 1), self.height - 1)
    }

    fn go(&mut self, goal: Goal) {
        (self.goal, self.lacks) = (Some(goal), false);
    }

    pub fn wheel(&mut self, lines: i32) {
        self.changed = true;
        let rows = lines.unsigned_abs() as usize;
        if lines > 0 { self.top = self.back(self.top, rows) } else { self.forward(rows) }
    }

    pub fn key(&mut self, key: Key) {
        self.changed = true;
        self.note.clear();
        if self.how.glance && !matches!(key, Key::Down { .. } | Key::Up { .. } | Key::Left { .. } | Key::Right { .. } | Key::PageDown | Key::PageUp | Key::Home | Key::End) {
            return self.over = true;
        }
        if self.goal.take().is_some() && matches!(key, Key::Escape | Key::Ctrl('c')) {
            self.note = "stopped".into();
            return;
        }
        if self.typing.is_some() {
            return self.type_key(key);
        }
        if let Key::Char(c @ '0'..='9') = key {
            self.count = Some((self.count.unwrap_or(0) * 10 + c as usize - '0' as usize).min(99_999_999));
            return;
        }
        let count = self.count.take();
        let n = count.unwrap_or(1).min(1000);
        let half = (self.height / 2).max(1);
        match key {
            Key::Char('q' | 'Q') | Key::Escape | Key::Ctrl('c') => self.over = true,
            Key::Char('j' | 'e') | Key::Down { .. } | Key::Enter | Key::Ctrl('e' | 'n' | 'j') => self.forward(n),
            Key::Char('k' | 'y') | Key::Up { .. } | Key::Ctrl('y' | 'p' | 'k') => self.top = self.back(self.top, n),
            Key::Char(' ' | 'f') | Key::PageDown | Key::Ctrl('f' | 'v') => self.forward(count.unwrap_or(self.height).min(1000)),
            Key::Char('b') | Key::PageUp | Key::Ctrl('b') => self.top = self.back(self.top, count.unwrap_or(self.height).min(1000)),
            Key::Char('d') | Key::Ctrl('d') => self.forward(half),
            Key::Char('u') | Key::Ctrl('u') => self.top = self.back(self.top, half),
            Key::Char('g' | '<') | Key::Home => self.go(Goal::Line(count.unwrap_or(1).max(1) - 1)),
            Key::Char('G' | '>') | Key::End => self.go(count.map_or(Goal::End, |n| Goal::Line(n.max(1) - 1))),
            Key::Char('p' | '%') => self.go(Goal::Percent(count.unwrap_or(0).min(100))),
            Key::Right { .. } if self.how.chop => self.left += half.max(8),
            Key::Left { .. } => self.left = self.left.saturating_sub(half.max(8)),
            Key::Char(c @ ('/' | '?' | ':' | '-')) => self.typing = Some((c, String::new())),
            Key::Char(c @ ('n' | 'N')) => self.again(c == 'N'),
            Key::Char('h' | 'H') => self.note = "man less tells all keys".into(),
            _ => (),
        }
    }

    fn type_key(&mut self, key: Key) {
        let Some((what, word)) = &mut self.typing else { return };
        match key {
            Key::Char(c) if *what == '-' => {
                self.typing = None;
                match c {
                    'N' => self.how.numbers = !self.how.numbers,
                    'S' => (self.how.chop, self.left, self.top.1) = (!self.how.chop, 0, 0),
                    'i' | 'I' => self.how.fold = !self.how.fold,
                    _ => self.note = "only -N, -S and -i can be switched".into(),
                }
            }
            Key::Char(c) if word.len() < LONGEST_WORD => word.push(c),
            Key::Backspace { .. } if word.pop().is_some() => (),
            Key::Backspace { .. } | Key::Escape | Key::Ctrl('c') => self.typing = None,
            Key::Ctrl('u') => word.clear(),
            Key::Enter => {
                let (what, word) = (*what, take(word));
                self.typing = None;
                if what == ':' {
                    match word.trim().parse::<usize>() {
                        Ok(n) => self.go(Goal::Line(n.max(1) - 1)),
                        Err(_) if word.starts_with(['q', 'Q']) => self.over = true,
                        Err(_) => self.note = "only :q and :12 are there".into(),
                    }
                    return;
                }
                // Nothing typed: the same word once more.
                if word.is_empty() {
                    if let Some(find) = &mut self.find {
                        find.1 = what == '?';
                    }
                    return self.again(false);
                }
                match Regex::new(&word, true, self.how.fold) {
                    Ok(regex) => {
                        (self.find, self.hit) = (Some((Rc::new(regex), what == '?')), None);
                        self.again(false);
                    }
                    Err(why) => self.note = why,
                }
            }
            _ => (),
        }
    }

    pub fn paste(&mut self, text: &str) {
        if self.typing.as_ref().is_some_and(|t| t.0 != '-') {
            text.lines().next().unwrap_or("").chars().filter(|c| !c.is_control()).for_each(|c| self.type_key(Key::Char(c)));
            self.changed = true;
        }
    }

    /// The next line with what was looked for, `other`: the other way.
    fn again(&mut self, other: bool) {
        let Some((_, back)) = &self.find else {
            self.note = "nothing was looked for: /word".into();
            return;
        };
        let back = *back != other;
        // From the last one on, if that is still in sight.
        let from = self.hit.as_ref().map(|h| h.0).filter(|h| (self.top.0..self.top.0 + self.height).contains(h));
        match if back { from.unwrap_or(self.top.0).checked_sub(1) } else { Some(from.map_or(self.top.0, |h| h + 1)) } {
            Some(line) => self.go(Goal::Find { line, back }),
            None => self.note = "not found".into(),
        }
    }

    /// Goes there, or says that the text has to be read on for that.
    fn reach(&mut self, goal: Goal) {
        let lines = self.text.lines();
        let line = match goal {
            Goal::Line(n) if n < lines || self.ended => n,
            Goal::End if self.ended => {
                self.top = self.last_top();
                return self.done();
            }
            Goal::Percent(p) if self.ended => lines * p / 100,
            _ => {
                self.lacks = true;
                return;
            }
        };
        self.top = (line.min(lines.saturating_sub(1)), 0);
        self.done();
    }

    fn done(&mut self) {
        (self.goal, self.changed) = (None, true);
        self.settle();
    }

    fn found(&mut self, line: usize, hit: Range<usize>) {
        let row = if self.how.chop { 0 } else { hit.start / self.width };
        if self.how.chop {
            self.left = if hit.end <= self.width { 0 } else { hit.start.saturating_sub(self.width / 4) };
        }
        self.top = (line, row);
        self.hit = Some((line, hit));
        self.done();
    }

    /// What is in sight, if that isn't what was asked for the last time.
    pub fn look(&mut self, columns: usize, rows: usize) -> Option<Sight> {
        let size = (columns.min(LARGEST_SCREEN.0), rows.min(LARGEST_SCREEN.1));
        if !take(&mut self.changed) && self.size == size {
            return None;
        }
        self.size = size;
        let is_wide = size.0 >= FROM_WIDE;
        let numbers = if self.how.numbers { (self.text.lines().max(1).ilog10() as usize + 1).max(3) } else { 0 };
        let (width, height) = (Sight::width(size.0, numbers, true), size.1.saturating_sub(1 + !is_wide as usize).max(1));
        if width != self.width {
            // The same letters stay at the upper edge.
            self.top.1 = self.top.1 * self.width / width;
            self.top.1 = self.top.1.min((self.text.letters(self.top.0).len().max(1) - 1) / width);
        }
        (self.width, self.height) = (width, height);
        self.settle();
        let (mut all, mut line, mut row, lines) = (Vec::with_capacity(height), self.top.0, self.top.1, self.text.lines());
        while all.len() < height {
            if line >= lines {
                all.push(Row { line: text::line(Ink::Dim, "~"), ..Row::default() });
                continue;
            }
            let letters = self.text.letters(line);
            let hit = self.hit.as_ref().filter(|h| h.0 == line).map(|h| h.1.clone());
            loop {
                let from = if self.how.chop { self.left } else { row * width };
                let end = letters.len().min(from + width);
                let mut out = Line::new();
                for (c, ink) in letters.get(from..end).unwrap_or(&[]) {
                    match out.last_mut() {
                        Some(last) if last.ink == *ink => last.text.push(*c),
                        _ => out.push(text::span(*ink, *c)),
                    }
                }
                let marked = hit.as_ref().map_or(0..0, |h| h.start.clamp(from, from + width) - from..h.end.clamp(from, from + width) - from);
                let cut = if self.how.chop { (from > 0 && !letters.is_empty(), letters.len() > end) } else { (false, false) };
                all.push(Row { number: if row == 0 { line + 1 } else { 0 }, line: out, marked, cut });
                row += 1;
                if self.how.chop || row * width >= letters.len() || all.len() == height {
                    break;
                }
            }
            (line, row) = (line + 1, 0);
        }
        let (status, cursor) = self.status(size.0, is_wide, line.min(lines));
        Some(Sight { rows: all, numbers, status, cursor: cursor.map(|column| (height, column)), whole: true })
    }

    /// The lines below the text, and where somebody types in the first one. `last`: so many lines are in sight or before it.
    fn status(&self, width: usize, is_wide: bool, last: usize) -> (Vec<Line>, Option<usize>) {
        let mut keys = Line::new();
        let known: &[_] = if self.how.glance { &[("Any key", "ends it")] } else { &[("Space", "on"), ("b", "back"), ("/", "find"), ("q", "end")] };
        for (i, (key, what)) in known.iter().enumerate() {
            keys.push(text::span(Ink::Normal, *key));
            keys.push(text::span(Ink::Dim, format!(" {what}{}", if i + 1 == known.len() { "" } else { "  " })));
        }
        let typed = self.typing.as_ref().map(|(what, word)| format!("{what}{word}")).or(self.count.map(|n| format!(":{n}")));
        let (first, cursor) = if let Some(typed) = typed {
            let room = width.saturating_sub(if is_wide { 40 } else { 1 });
            let word: String = typed.chars().skip(typed.chars().count().saturating_sub(room)).collect();
            let column = word.chars().count();
            (text::line(Ink::Bright, word), Some(column.min(width - 1)))
        } else if !self.note.is_empty() {
            (text::line(Ink::Bright, cut(&self.note, width)), None)
        } else {
            let lines = self.text.lines();
            let place = match (self.goal, self.ended) {
                (Some(_), _) => format!("  {} ...", text::size(self.text.len as u64)),
                (None, true) if self.how.glance && last >= lines => String::new(),
                (None, true) if last >= lines => format!("  {lines} (END)"),
                (None, true) => format!("  {last}/{lines} {}%", last * 100 / lines.max(1)),
                (None, false) => format!("  {last}"),
            };
            (vec![text::span(Ink::Bright, cut(&self.name, width.saturating_sub(place.len() + if is_wide { 32 } else { 0 }))), text::span(Ink::Dim, place)], None)
        };
        (if is_wide { vec![spread(first, keys, width)] } else { vec![first, keys] }, cursor)
    }
}

/// The pager is there as long as its command is at work.
pub fn with<T: Default>(ctx: &Ctx, f: impl FnOnce(&mut Pager) -> T) -> T {
    ctx.port.borrow_mut().pager.as_mut().map(f).unwrap_or_default()
}

pub fn open(ctx: &Ctx, pager: Pager) {
    ctx.port.borrow_mut().pager = Some(pager);
}

/// As in any shell, only the line stays that opened it.
pub fn close(ctx: &Ctx) {
    ctx.port.borrow_mut().pager = None;
    ctx.out(Out::Left);
}

/// Looks for the word in some lines. It goes on in the next turn if there are more.
async fn find(ctx: &Ctx, mut line: usize, back: bool, desk: &mut Desk) {
    let Some(regex) = with(ctx, |p| p.find.as_ref().map(|f| f.0.clone())) else { return with(ctx, Pager::done) };
    let mut seen = 0;
    while seen < AT_ONCE {
        let Some(letters) = with(ctx, |p| (line < p.text.lines()).then(|| p.text.letters(line).into_iter().map(|l| l.0).collect::<Vec<char>>())) else {
            return with(ctx, |p| {
                if p.ended {
                    p.note = "not found".into();
                    return p.done();
                }
                (p.goal, p.lacks) = (Some(Goal::Find { line, back }), true);
            });
        };
        seen += letters.len() + 50;
        if let Some(hit) = regex.find(&letters, 0, desk).await {
            // Somebody may have pressed a key meanwhile.
            return with(ctx, |p| if p.goal.is_some() { p.found(line, hit.all().0..hit.all().1) });
        }
        match if back { line.checked_sub(1) } else { Some(line + 1) } {
            Some(next) => line = next,
            None => return with(ctx, |p| {
                p.note = "not found".into();
                p.done();
            }),
        }
    }
    with(ctx, |p| if p.goal.is_some() { p.goal = Some(Goal::Find { line, back }) });
}

type Reading = Pin<Box<dyn Future<Output = (Input, Res<Option<Batch>>)>>>;

fn read(mut input: Input) -> Reading {
    Box::pin(async move {
        let batch = input.next().await;
        (input, batch)
    })
}

/// Shows it until somebody leaves.
pub async fn less(ctx: &Ctx, name: String, input: Input, how: How) -> Res<()> {
    let talks = input.is_talk();
    let (input, first) = read(input).await;
    let first = first?;
    if matches!(&first, Some(Batch::Bytes(b)) if is_binary(b)) {
        return Err(format!("less: {name} isn't a text. hex shows its bytes"));
    }
    let mut pager = Pager { talks, ..Pager::new(name, how) };
    match first {
        Some(batch) => pager.take(batch),
        None => pager.end(),
    }
    open(ctx, pager);
    let mut reading = read(input);
    let mut desk = Desk::default();
    loop {
        let (over, goal) = with(ctx, |p| (p.over, p.goal.filter(|_| !p.lacks)));
        if over {
            break;
        }
        if let Some(goal) = goal {
            match goal {
                Goal::Find { line, back } => find(ctx, line, back, &mut desk).await,
                goal => with(ctx, |p| p.reach(goal)),
            }
            pause().await;
            continue;
        }
        // Keys count while it reads, too: what comes through a pipe may take as long as it wants.
        let batch = poll_fn(|c| {
            let (wakes, needs) = with(ctx, |p| (p.over || p.goal.is_some() && !p.lacks, p.needs()));
            if wakes {
                return Poll::Ready(None);
            }
            if needs { reading.as_mut().poll(c).map(Some) } else { Poll::Pending }
        });
        let Some((input, batch)) = batch.await else { continue };
        reading = read(input);
        match batch {
            Ok(Some(batch)) => with(ctx, |p| p.take(batch)),
            Ok(None) => with(ctx, Pager::end),
            Err(why) => {
                with(ctx, |p| {
                    p.end();
                    p.note = why.clone();
                });
                ctx.fault(why);
            }
        }
    }
    close(ctx);
    Ok(())
}
