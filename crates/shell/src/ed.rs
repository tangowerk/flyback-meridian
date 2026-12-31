//! `ed`: the oldest editor of Unix, line by line. Scripts write to it through a pipe, and a person can sit in front of it, too.

use crate::{
    more::{Mouth, Pace, made},
    path,
    regex::{Desk, Regex},
    safe::{Behind, Pen},
    sed::{Part, parts, swapped, visible},
    streams::{Files, Input},
    table::Flags,
    text,
    texts::Texts,
    work::{Ctx, NULL, Out, Res, pause, says},
};
use alloc::{collections::VecDeque, format, rc::Rc, string::String, vec::Vec};
use core::{iter::Peekable, mem::{replace, take}, str::Chars};
use luneo_beam_home::{Fault, Ink};

/// Of the text.
const MOST_LINES: usize = 20_000;
const MOST_BYTES: usize = 2 << 20;
/// Of the commands behind one `g`.
const MOST_LIST: usize = 64 << 10;
/// Letters in a line of `l`.
const WIDTH: usize = 72;
const PIECE: usize = 8192;

/// A line, known by where it is in memory: marks and `g` find it again wherever it has moved to.
type Row = Rc<str>;
type Rest<'a> = Peekable<Chars<'a>>;

enum From {
    Pipe(Texts),
    Person,
}

/// What `s` did last.
#[derive(Clone)]
struct Swap {
    find: Rc<Regex>,
    with: Rc<Vec<Part>>,
    nth: usize,
    all: bool,
}

struct Ed {
    ctx: Ctx,
    mouth: Mouth,
    from: From,
    rows: Vec<Row>,
    /// The line one is at; 0: before the first.
    at: usize,
    bytes: usize,
    /// How it was before the last command that changed something.
    before: Option<(Vec<Row>, usize, usize)>,
    /// This command has noted it already.
    noted: bool,
    marks: [Option<Row>; 26],
    find: Option<Rc<Regex>>,
    swap: Option<Swap>,
    file: Option<String>,
    /// The file isn't UTF-8: each letter is one byte.
    old: bool,
    changed: bool,
    /// What the clipboard would get now.
    kept: String,
    /// It has said that something isn't stored.
    warned: bool,
    /// The first mistake is the end.
    strict: bool,
    quiet: bool,
    prompt: Option<String>,
    prompts: bool,
    /// Says why, not only `?`.
    helps: bool,
    why: String,
    code: i32,
    over: bool,
    /// The commands behind `g` that wait for their turn.
    list: Option<VecDeque<String>>,
    desk: Desk,
    pace: Pace,
}

pub async fn ed(ctx: &Ctx, flags: Flags, file: Option<String>, input: Option<Input>, seen: bool) -> Res<Input> {
    let has = |c| flags.iter().any(|f| f.0 == c);
    let person = input.is_none();
    if person && !seen {
        return Err("ed: its commands come through the pipe: ed file < commands. edit is for people".into());
    }
    let (quiet, prompt) = (has('s'), flags.iter().rfind(|f| f.0 == 'p').map(|f| f.1.clone()));
    let mut input = input;
    // Commands in a file end with the first mistake, those of a pipe go on: so POSIX and others have it.
    let strict = input.as_mut().is_some_and(|i| i.seek(0));
    let from = input.map_or(From::Person, |i| From::Pipe(Texts::on(i)));
    let ctx = ctx.clone();
    let work = move |mouth| async move {
        let mut ed = Ed {
            ctx, mouth, from, rows: Vec::new(), at: 0, bytes: 0, before: None, noted: false, marks: Default::default(), find: None, swap: None, file: None, old: false, changed: false, kept: String::new(),
            warned: false, strict, quiet, prompts: prompt.is_some(), prompt, helps: person, why: String::new(), code: 0, over: false, list: None, desk: Desk::default(), pace: Pace::default(),
        };
        if person {
            ed.ctx.out(Out::Lines([text::line(Ink::Dim, "a writes, a . alone ends that, w stores, q leaves. help ed says more.")].into()));
        }
        let done = ed.work(file).await;
        let (rows, before) = (take(&mut ed.rows), ed.before.take());
        forget(rows).await;
        forget(before.map(|b| b.0).unwrap_or_default()).await;
        done
    };
    if person {
        // What it says goes straight to the screen.
        work(Mouth::default()).await?;
        return Ok(crate::commands::none());
    }
    Ok(made(work))
}

/// Many lines at once take milliseconds to give back.
async fn forget(mut rows: Vec<Row>) {
    while !rows.is_empty() {
        rows.truncate(rows.len().saturating_sub(1000));
        pause().await;
    }
}

fn wrong() -> String {
    "Invalid address".into()
}

fn number(rest: &mut Rest) -> Option<usize> {
    let mut n = None;
    while let Some(d) = rest.peek().and_then(|c| c.to_digit(10)) {
        n = Some((n.unwrap_or(0) * 10 + d as usize).min(1 << 40));
        rest.next();
    }
    n
}

fn blanks(rest: &mut Rest) {
    while rest.next_if(|c| *c == ' ' || *c == '\t').is_some() {}
}

/// Up to this sign, and whether it is there. In `[ ]` it is a letter.
fn until(rest: &mut Rest, end: char, sets: bool) -> (String, bool) {
    let (mut out, mut inside) = (String::new(), false);
    while let Some(c) = rest.next() {
        match c {
            '\\' => match rest.next() {
                Some(c) if c == end => {
                    // & and \1 count behind it.
                    if !sets && matches!(c, '&' | '0'..='9') {
                        out.push('\\');
                    }
                    out.push(c);
                }
                Some(c) => {
                    out.push('\\');
                    out.push(c);
                }
                None => out.push('\\'),
            },
            c if c == end && !inside => return (out, true),
            c => {
                if sets {
                    inside = if inside { c != ']' || out.ends_with('[') || out.ends_with("[^") } else { c == '[' };
                }
                out.push(c);
            }
        }
    }
    (out, false)
}

/// Whether the next line belongs to this one.
fn goes_on(line: &str) -> bool {
    line.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1
}

/// The lines that a command is for: none, one or two were named.
struct Range {
    named: usize,
    from: usize,
    to: usize,
}

impl Ed {
    async fn say(&self, words: &str) {
        if let From::Person = self.from {
            // The screen has its turn now and then.
            self.ctx.out(Out::Lines([text::line(Ink::Normal, words)].into()));
            if self.ctx.port.borrow().out.len() > 100 {
                pause().await;
            }
        } else {
            self.mouth.line(words).await;
        }
    }

    /// The next line of commands or text. `None`: there are no more.
    async fn line(&mut self) -> Res<Option<String>> {
        if let Some(list) = &mut self.list {
            return Ok(list.pop_front());
        }
        match &mut self.from {
            From::Person => Ok(Some(self.ctx.ask_line().await)),
            From::Pipe(texts) => texts.next().await.inspect_err(|_| self.over = true),
        }
    }

    async fn work(&mut self, file: Option<String>) -> Res<()> {
        if let Some(name) = file {
            // One that isn't there yet will be.
            let read = self.open(&name).await;
            self.file = Some(name);
            if let Err(why) = read {
                self.complain(why).await;
            }
        }
        while !self.over {
            if self.prompts {
                let prompt = self.prompt.clone().unwrap_or("*".into());
                if let From::Person = self.from { self.ctx.status(prompt) } else { self.mouth.say(&prompt).await }
            }
            let Some(line) = self.line().await? else {
                if self.changed {
                    self.say("?").await;
                    self.code = 2;
                }
                break;
            };
            self.noted = false;
            let warned = self.warned;
            let done = self.command(&line).await;
            self.list = None;
            if warned {
                self.warned = false;
            }
            if let Err(why) = done {
                self.complain(why).await;
                self.over |= self.strict;
            }
            if self.changed && matches!(self.from, From::Person) {
                let port = &mut *self.ctx.port.borrow_mut();
                port.farewell = [String::from("The text wasn't stored: clip > file does it now")].into();
                // Whoever stops it doesn't lose the text.
                let text: String = self.rows.iter().flat_map(|r| [r.as_ref(), "\n"]).collect();
                if self.kept != text {
                    // From the first letter on that is another one.
                    let mut same = self.kept.bytes().zip(text.bytes()).take_while(|(a, b)| a == b).count();
                    while !text.is_char_boundary(same) {
                        same -= 1;
                    }
                    let from = port.rescue.take().map_or(same, |waits| waits.0.min(same));
                    port.rescue = Some((from, text[from..].into()));
                    self.kept = text;
                }
            }
        }
        if self.code > 0 && !matches!(self.from, From::Person) {
            self.ctx.code(self.code);
        }
        self.changed = false;
        self.ctx.port.borrow_mut().farewell.clear();
        Ok(())
    }

    async fn complain(&mut self, why: String) {
        self.say("?").await;
        if self.helps {
            self.say(&why).await;
        }
        self.why = why;
        self.code = 1;
    }

    /// Notes how it is, for `u`.
    async fn note(&mut self) {
        self.changed = true;
        if !replace(&mut self.noted, true) {
            let old = self.before.replace((self.rows.clone(), self.at, self.bytes));
            forget(old.map(|o| o.0).unwrap_or_default()).await;
        }
    }

    /// Lines behind this one; the last of them is where one is then.
    async fn insert(&mut self, behind: usize, new: Vec<Row>) -> Res<()> {
        let bytes: usize = new.iter().map(|r| r.len() + 1).sum();
        if self.rows.len() + new.len() > MOST_LINES || self.bytes + bytes > MOST_BYTES {
            return Err(format!("A text has at most {MOST_LINES} lines and 2M"));
        }
        self.note().await;
        self.bytes += bytes;
        self.at = behind + new.len();
        self.rows.splice(behind..behind, new);
        self.pace.step(self.rows.len()).await;
        Ok(())
    }

    async fn delete(&mut self, from: usize, to: usize) -> Vec<Row> {
        self.note().await;
        let gone: Vec<Row> = self.rows.drain(from - 1..to).collect();
        self.bytes -= gone.iter().map(|r| r.len() + 1).sum::<usize>();
        self.pace.step(self.rows.len()).await;
        gone
    }

    async fn open(&mut self, name: &str) -> Res<()> {
        self.note().await;
        forget(take(&mut self.rows)).await;
        (self.at, self.bytes, self.changed, self.before) = (0, 0, false, None);
        self.marks = Default::default();
        self.read(name, 0, true).await?;
        self.changed = false;
        forget(self.before.take().map(|b| b.0).unwrap_or_default()).await;
        Ok(())
    }

    async fn read(&mut self, name: &str, behind: usize, first: bool) -> Res<()> {
        let mut input = Files::of(&self.ctx, [self.ctx.find(&self.ctx.whole(name)).await?].into())?;
        let mut data = Vec::new();
        while let Some(batch) = input.next().await? {
            data.extend(batch.bytes());
            if data.len() > MOST_BYTES {
                return Err(format!("{name}: too large, at most 2M"));
            }
        }
        if let From::Person = self.from {
            // It is read, and may be written.
            self.ctx.port.borrow_mut().reads.clear();
        }
        let old = core::str::from_utf8(&data).is_err();
        if first {
            self.old = old;
        }
        let mut new: Vec<Row> = Vec::new();
        for line in data.split_inclusive(|b| *b == b'\n') {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            new.push(if old { line.iter().map(|b| char::from(*b)).collect::<String>().into() } else { text::decode(line).into() });
            self.pace.step(line.len()).await;
        }
        let open = data.last().is_some_and(|b| *b != b'\n');
        if open && !self.quiet {
            self.say("Newline appended").await;
        }
        if !new.is_empty() {
            self.insert(behind, new).await?;
        }
        if !self.quiet {
            self.say(&format!("{}", data.len() + open as usize)).await;
        }
        Ok(())
    }

    async fn write(&mut self, name: &str, from: usize, to: usize, append: bool) -> Res<()> {
        let path = self.ctx.whole(name);
        let there = self.ctx.look(&path).await?.filter(|_| path != NULL);
        if there.as_ref().is_some_and(|f| f.is_folder()) {
            return Err(says(&path, &Fault::IsAFolder));
        }
        if self.ctx.port.borrow().reads.iter().any(|r| path::same(r, &path)) && self.file.as_ref().is_none_or(|f| !path::same(&self.ctx.whole(f), &path)) {
            return Err(format!("{name}: is being read by the same line"));
        }
        let (path, mut size) = (there.as_ref().map_or(path, |f| f.path.clone()), 0);
        let rows = self.rows.get(from.max(1) - 1..to).unwrap_or(&[]);
        // Whatever isn't in the old signs makes all of it UTF-8.
        let old = self.old && rows.iter().all(|r| r.chars().all(|c| (c as u32) < 256));
        let mut end = match there.as_ref().filter(|_| append) {
            Some(f) => Some(Behind::on(&self.ctx, &path, Some(f.entry.size)).map_err(|f| says(&path, &f))?),
            None => None,
        };
        let mut pen = if end.is_none() && path != NULL { Some(Pen::on(&self.ctx, &path, there.is_some(), PIECE).await) } else { None };
        let done = async {
            let mut piece = Vec::new();
            for (i, row) in rows.iter().enumerate() {
                if old { piece.extend(row.chars().map(|c| c as u8)) } else { piece.extend(row.bytes()) }
                piece.push(b'\n');
                if piece.len() < PIECE && i + 1 < rows.len() {
                    continue;
                }
                size += piece.len();
                match (&mut pen, &mut end) {
                    (Some(pen), _) => pen.add(&piece).await?,
                    (_, Some(end)) => end.write(take(&mut piece)).await.map_err(|f| says(&path, &f))?,
                    _ => (),
                }
                piece.clear();
            }
            if let Some(end) = &mut end {
                end.finish().await.map_err(|f| says(&path, &f))?;
            }
            if let Some(pen) = &mut pen { pen.finish().await } else { Ok(()) }
        };
        let done: Res<()> = done.await;
        if done.is_err() && let Some(pen) = &mut pen {
            pen.give_up().await;
        }
        done?;
        if !self.quiet {
            self.say(&format!("{size}")).await;
        }
        if from <= 1 && to == self.rows.len() {
            self.changed = false;
            self.ctx.port.borrow_mut().farewell.clear();
        }
        Ok(())
    }

    /// Without letters it is the one from before.
    fn regex(&mut self, pattern: &str, fold: bool) -> Res<Rc<Regex>> {
        if !pattern.is_empty() {
            self.find = Some(Rc::new(Regex::new(pattern, false, fold)?));
        }
        self.find.clone().ok_or_else(|| "No previous pattern".into())
    }

    async fn fits(&mut self, i: usize, find: &Regex) -> bool {
        let text: Vec<char> = self.rows[i - 1].chars().collect();
        self.pace.step(text.len()).await;
        find.find(&text, 0, &mut self.desk).await.is_some()
    }

    /// One address: a line, and what is added to it.
    async fn address(&mut self, rest: &mut Rest<'_>, dot: usize) -> Res<Option<usize>> {
        blanks(rest);
        let len = self.rows.len();
        let base = match rest.peek() {
            Some('0'..='9') => number(rest),
            Some('.') => {
                rest.next();
                Some(dot)
            }
            Some('$') => {
                rest.next();
                Some(len)
            }
            Some('\'') => {
                rest.next();
                let mark = rest.next().and_then(slot).ok_or("Invalid mark character")?;
                let row = self.marks[mark].clone().ok_or_else(wrong)?;
                Some(self.place(&row, 0).await.ok_or_else(wrong)?)
            }
            Some(sign @ ('/' | '?')) => {
                let sign = *sign;
                rest.next();
                let (pattern, _) = until(rest, sign, true);
                let fold = rest.next_if_eq(&'I').is_some();
                let find = self.regex(&pattern, fold)?;
                let mut found = None;
                for n in 1..=len {
                    // Around the end and on.
                    let i = if sign == '/' { (dot + n - 1) % len + 1 } else { (dot + 2 * len - n - 1) % len + 1 };
                    if self.fits(i, &find).await {
                        found = Some(i);
                        break;
                    }
                }
                Some(found.ok_or("No match")?)
            }
            _ => None,
        };
        let mut at = base.map(|b| b as i64);
        loop {
            blanks(rest);
            let by = match rest.peek() {
                Some(sign @ ('+' | '-' | '^')) => {
                    let down = *sign == '+';
                    rest.next();
                    let n = number(rest).unwrap_or(1) as i64;
                    if down { n } else { -n }
                }
                Some('0'..='9') if at.is_some() => number(rest).unwrap_or(0) as i64,
                _ => break,
            };
            at = Some(at.unwrap_or(dot as i64) + by);
        }
        at.map(|at| usize::try_from(at).ok().filter(|a| *a <= len).ok_or_else(wrong)).transpose()
    }

    async fn range(&mut self, rest: &mut Rest<'_>) -> Res<Range> {
        let (mut last, mut dot, mut named, mut behind) = ((0, 0), self.at, 0, 0);
        let mut now = self.address(rest, dot).await?;
        while let Some(sign) = rest.next_if(|c| matches!(c, ',' | ';' | '%')) {
            // , alone is all of it, ; from here to the end.
            let from = now.unwrap_or(if named > 0 { behind } else if sign == ';' { dot } else { 1 });
            behind = if now.is_none() && named == 0 { self.rows.len() } else { from };
            if sign == ';' {
                dot = from;
                self.at = from;
            }
            last = (last.1, from);
            named += 1;
            now = self.address(rest, dot).await?.or_else(|| match rest.peek() {
                Some(',' | ';') => None,
                _ => Some(behind),
            });
        }
        if let Some(now) = now {
            last = (last.1, now);
            named += 1;
        }
        let range = Range { named: named.min(2), from: if named > 1 { last.0 } else { last.1 }, to: last.1 };
        if range.from > range.to { Err(wrong()) } else { Ok(range) }
    }

    /// Where the line is now; most likely near here.
    async fn place(&mut self, row: &Row, near: usize) -> Option<usize> {
        let near = near.min(self.rows.len());
        let is_it = |r: &Row| Rc::ptr_eq(r, row);
        let found = self.rows[near..].iter().position(is_it).map(|i| near + i).or_else(|| self.rows[..near].iter().position(is_it));
        self.pace.step(found.map_or(self.rows.len(), |f| f.abs_diff(near))).await;
        found.map(|i| i + 1)
    }

    /// `p`, `n` and `l` behind a command.
    fn signs(rest: &mut Rest) -> Res<String> {
        let mut signs = String::new();
        while let Some(c) = rest.next_if(|c| matches!(c, 'p' | 'n' | 'l')) {
            signs.push(c);
        }
        blanks(rest);
        if rest.peek().is_some() { Err("Invalid command suffix".into()) } else { Ok(signs) }
    }

    async fn show(&mut self, from: usize, to: usize, signs: &str) {
        for i in from..=to {
            let row = &self.rows[i - 1];
            let text = if signs.contains('l') { visible(&row.chars().collect::<Vec<_>>(), WIDTH) } else { row.as_ref().into() };
            self.say(&if signs.contains('n') { format!("{i}\t{text}") } else { text }).await;
            self.pace.step(100).await;
        }
        self.at = to;
    }

    /// The name behind a command, or the one it has.
    fn name(&mut self, rest: &mut Rest) -> Res<String> {
        if rest.peek().is_some_and(|c| !c.is_whitespace()) {
            return Err("Unexpected command suffix".into());
        }
        let typed: String = rest.by_ref().collect();
        let typed = typed.trim();
        if typed.starts_with('!') {
            return Err("There is no ! here: it can't run commands".into());
        }
        if typed.is_empty() {
            return self.file.clone().ok_or_else(|| "No current filename".into());
        }
        if self.file.is_none() {
            self.file = Some(typed.into());
        }
        Ok(typed.into())
    }

    /// Lines up to a dot.
    async fn text(&mut self) -> Res<Vec<Row>> {
        let (mut all, mut bytes) = (Vec::new(), 0);
        while let Some(line) = self.line().await?.filter(|l| l != ".") {
            bytes += line.len();
            all.push(line.into());
            if all.len() > MOST_LINES || bytes > MOST_BYTES {
                return Err(format!("A text has at most {MOST_LINES} lines and 2M"));
            }
        }
        Ok(all)
    }

    async fn command(&mut self, line: &str) -> Res<()> {
        let mut rest = line.chars().peekable();
        let r = self.range(&mut rest).await?;
        let here = self.at;
        blanks(&mut rest);
        let c = rest.next();
        // Lines that are meant if none are named.
        let or = |from: usize, to: usize| if r.named == 0 { (from, to) } else { (r.from, r.to) };
        let there = |(from, to): (usize, usize)| if from == 0 || to > self.rows.len() { Err(wrong()) } else { Ok((from, to)) };
        if r.named > 0 && c.is_some_and(|c| "efEhHPqQuf#".contains(c)) {
            return Err("Unexpected address".into());
        }
        let end = self.rows.len();
        // What is to be shown of the line one is at in the end.
        let mut signs = String::new();
        match c {
            None => {
                let (_, to) = there(or(here + 1, here + 1))?;
                self.show(to, to, "").await;
            }
            Some('#') => (),
            Some(c @ ('p' | 'n' | 'l')) => {
                let (from, to) = there(or(here, here))?;
                let how = Self::signs(&mut rest)? + c.encode_utf8(&mut [0; 4]);
                self.show(from, to, &how).await;
            }
            Some('=') => {
                signs = Self::signs(&mut rest)?;
                self.say(&format!("{}", or(end, end).1)).await;
            }
            Some(c @ ('a' | 'i' | 'c')) => {
                let (mut from, mut to) = or(here, here);
                if c == 'c' && from == 0 && r.named > 0 && to > 0 {
                    from = 1;
                }
                signs = Self::signs(&mut rest)?;
                if c == 'c' {
                    there((from, to))?;
                }
                let new = self.text().await?;
                if c == 'c' {
                    self.delete(from, to).await;
                    to = from - 1;
                    self.at = from.min(self.rows.len());
                } else {
                    to = if c == 'i' { to.max(1) - 1 } else { to };
                    self.at = or(here, here).1;
                }
                if !new.is_empty() {
                    self.insert(to, new).await?;
                }
            }
            Some('d') => {
                let (from, to) = there(or(here, here))?;
                signs = Self::signs(&mut rest)?;
                self.delete(from, to).await;
                self.at = from.min(self.rows.len());
            }
            Some('j') => {
                let (from, to) = there(or(here, here + 1))?;
                signs = Self::signs(&mut rest)?;
                if from < to {
                    let gone = self.delete(from, to).await;
                    self.insert(from - 1, [gone.concat().into()].into()).await?;
                }
            }
            Some('k') => {
                let (_, to) = there(or(here, here))?;
                let mark = rest.next().and_then(slot).ok_or("Invalid mark character")?;
                signs = Self::signs(&mut rest)?;
                self.marks[mark] = Some(self.rows[to - 1].clone());
            }
            Some(c @ ('m' | 't')) => {
                let (from, to) = there(or(here, here))?;
                let to_there = self.address(&mut rest, here).await?.unwrap_or(here);
                signs = Self::signs(&mut rest)?;
                if c == 't' {
                    // Lines of their own, that no mark means.
                    let new = self.rows[from - 1..to].iter().map(|r| Row::from(r.as_ref())).collect();
                    self.insert(to_there, new).await?;
                } else {
                    if (from..to).contains(&to_there) {
                        return Err("Invalid destination".into());
                    }
                    let rows = self.delete(from, to).await;
                    self.insert(if to_there >= to { to_there - (to - from + 1) } else { to_there }, rows).await?;
                }
            }
            Some('u') => {
                signs = Self::signs(&mut rest)?;
                let (rows, at, bytes) = self.before.take().ok_or("Nothing to undo")?;
                self.before = Some((replace(&mut self.rows, rows), replace(&mut self.at, at), replace(&mut self.bytes, bytes)));
                self.changed = true;
            }
            Some('s') => self.swap(&mut rest, there(or(here, here))?).await?,
            Some(c @ ('g' | 'v' | 'G' | 'V')) => self.all(&mut rest, there(or(1, end))?, c).await?,
            Some('r') => {
                let name = self.name(&mut rest)?;
                self.read(&name, or(end, end).1, false).await?;
            }
            Some(c @ ('w' | 'W')) => {
                let (from, to) = or(1, end);
                if r.named > 0 {
                    there((from, to))?;
                }
                let quits = rest.next_if_eq(&'q').is_some();
                let name = self.name(&mut rest)?;
                self.write(&name, from, to, c == 'W').await?;
                self.over |= quits;
            }
            Some('f') => {
                if rest.peek().is_some() {
                    self.file = None;
                }
                let name = self.name(&mut rest)?;
                self.say(&name).await;
            }
            Some(c @ ('e' | 'E' | 'q' | 'Q')) => {
                if matches!(c, 'e' | 'q') && self.changed && !self.warned {
                    self.warned = true;
                    return Err("The text isn't stored yet: w does it. The same again goes without".into());
                }
                if matches!(c, 'q' | 'Q') {
                    Self::signs(&mut rest)?;
                    self.over = true;
                    return Ok(());
                }
                let name = self.name(&mut rest)?;
                self.open(&name).await?;
                self.file = Some(name);
            }
            Some('h') => {
                let why = self.why.clone();
                if !why.is_empty() {
                    self.say(&why).await;
                }
            }
            Some('H') => {
                self.helps = !self.helps;
                let why = self.why.clone();
                if self.helps && !why.is_empty() {
                    self.say(&why).await;
                }
            }
            Some('P') => self.prompts = !self.prompts,
            Some('!') => return Err("There is no ! here: it can't run commands".into()),
            Some(_) => return Err("Unknown command".into()),
        }
        self.show_at(&signs).await;
        Ok(())
    }

    /// The line one is at, if signs behind the command ask for it.
    async fn show_at(&mut self, signs: &str) {
        if !signs.is_empty() && self.at > 0 {
            self.show(self.at, self.at, signs).await;
        }
    }

    async fn swap(&mut self, rest: &mut Rest<'_>, (from, to): (usize, usize)) -> Res<()> {
        let mut signs = String::new();
        let mut swap = match rest.peek().copied() {
            // The same once more.
            None | Some('g' | 'p' | 'r' | 'n' | 'l' | '0'..='9') => {
                let mut old = self.swap.clone().ok_or("No previous substitution")?;
                if rest.next_if_eq(&'r').is_some() {
                    old.find = self.regex("", false)?;
                }
                old
            }
            Some(' ' | '\\') => return Err("Invalid pattern delimiter".into()),
            Some(end) => {
                rest.next();
                let (pattern, _) = until(rest, end, true);
                let (mut with, mut closed) = until(rest, end, false);
                let mut tail: String = rest.by_ref().collect();
                // A \ at the end of the line: another line comes into the text. In a list for `g` that sign is gone already.
                while !closed && (goes_on(&with) || self.list.as_ref().is_some_and(|l| !l.is_empty())) {
                    let Some(more) = self.line().await? else { break };
                    let mut more = more.chars().peekable();
                    let (text, ends) = until(&mut more, end, false);
                    with = with + "\n" + &text;
                    if with.len() > MOST_LIST {
                        return Err("s: that is too much text".into());
                    }
                    (closed, tail) = (ends, more.collect());
                }
                if !closed {
                    signs.push('p');
                }
                let find = self.regex(&pattern, tail.contains(['i', 'I']))?;
                let old = self.swap.as_ref().map(|s| s.with.clone());
                let with = if with == "%" { old.ok_or("No previous substitution")? } else { Rc::new(parts(&with, find.groups)?) };
                let mut tail = tail.chars().peekable();
                let (mut nth, mut all) = (1, false);
                loop {
                    match tail.peek() {
                        Some('g') => all = true,
                        Some('i' | 'I') => (),
                        Some(c @ ('p' | 'n' | 'l')) => signs.push(*c),
                        Some('0'..='9') => {
                            nth = number(&mut tail).filter(|n| *n > 0).ok_or("Invalid command suffix")?;
                            continue;
                        }
                        None => break,
                        _ => return Err("Invalid command suffix".into()),
                    }
                    tail.next();
                }
                Swap { find, with, nth, all }
            }
        };
        for c in rest.by_ref() {
            match c {
                'g' => swap.all = !swap.all,
                'p' | 'n' | 'l' => signs.push(c),
                _ => return Err("Invalid command suffix".into()),
            }
        }
        self.swap = Some(swap.clone());
        let (mut i, mut end, mut last) = (from, to, None);
        while i <= end {
            let text: Vec<char> = self.rows[i - 1].chars().collect();
            self.pace.step(text.len() * 4).await;
            if let Some(new) = swapped(&text, &swap.find, &swap.with, swap.nth, swap.all, &mut self.desk).await? {
                let new: Vec<Row> = new.split(|c| *c == '\n').map(|l| l.iter().collect::<String>().into()).collect();
                let more = new.len() - 1;
                if let [one] = &new[..] {
                    self.note().await;
                    self.bytes = self.bytes + one.len() - self.rows[i - 1].len();
                    if self.bytes > MOST_BYTES {
                        return Err("A text has at most 2M".into());
                    }
                    self.rows[i - 1] = one.clone();
                } else {
                    self.delete(i, i).await;
                    self.insert(i - 1, new).await?;
                }
                (i, end) = (i + more, end + more);
                last = Some(i);
            }
            i += 1;
        }
        match last {
            Some(last) => self.at = last,
            // Of many lines some fit, and some don't.
            None if self.list.is_some() => return Ok(()),
            None => return Err("No match".into()),
        }
        self.show_at(&signs).await;
        Ok(())
    }

    /// Commands for all lines that fit, or for all others. With a large letter somebody says them line by line.
    async fn all(&mut self, rest: &mut Rest<'_>, (from, to): (usize, usize), kind: char) -> Res<()> {
        if self.list.is_some() {
            return Err("Cannot nest global commands".into());
        }
        let sign = rest.next().filter(|c| *c != ' ' && *c != '\\').ok_or("Invalid pattern delimiter")?;
        let (pattern, _) = until(rest, sign, true);
        let fold = rest.next_if_eq(&'I').is_some();
        let find = self.regex(&pattern, fold)?;
        let asks = matches!(kind, 'G' | 'V');
        let mut list = VecDeque::new();
        let mut line: String = rest.by_ref().collect();
        let mut size = 0;
        loop {
            // Those that somebody says come later.
            let more = goes_on(&line) && !asks;
            if more {
                line.pop();
            }
            size += line.len() + 100;
            list.push_back(line);
            if !more || size > MOST_LIST {
                break;
            }
            line = self.line().await?.unwrap_or_default();
        }
        if size > MOST_LIST {
            return Err("g: too many commands".into());
        }
        if list.iter().all(String::is_empty) {
            list = ["p".into()].into();
        }
        let mut rows = Vec::new();
        for i in from..=to {
            if self.fits(i, &find).await == matches!(kind, 'g' | 'G') {
                rows.push(self.rows[i - 1].clone());
            }
        }
        let mut near = from;
        for row in rows {
            // It may be gone by now.
            let Some(at) = self.place(&row, near.saturating_sub(2)).await else { continue };
            (self.at, near) = (at, at);
            if asks {
                self.show(at, at, "").await;
                let Some(line) = self.line().await? else { break };
                if line.is_empty() {
                    continue;
                }
                if line != "&" {
                    list = [line].into();
                }
            }
            self.list = Some(list.clone());
            while let Some(line) = self.list.as_mut().and_then(VecDeque::pop_front) {
                // It would need itself again.
                core::pin::Pin::from(alloc::boxed::Box::new(self.command(&line)) as alloc::boxed::Box<dyn Future<Output = Res<()>> + '_>).await?;
            }
            self.list = None;
            if self.over {
                break;
            }
        }
        Ok(())
    }
}

fn slot(c: char) -> Option<usize> {
    c.is_ascii_lowercase().then(|| c as usize - 'a' as usize)
}
