//! `sed`: changes lines on their way.

use crate::{
    path,
    regex::{Desk, Hit, Regex},
    safe::Pen,
    streams::{Batch, Files, Input, Step, Stream},
    text,
    texts::Texts,
    work::{Ctx, NULL, Res, pause, says},
};
use alloc::{boxed::Box, collections::VecDeque, format, rc::Rc, string::String, vec::Vec};
use core::{iter::Peekable, mem::{replace, take}, str::Chars};
use flyback_home::Fault;

/// Letters that it keeps for a line and beside it.
const MOST: usize = 128 << 10;
const MOST_COMMANDS: usize = 1000;
const MOST_FILES: usize = 20;
/// Letters in a line of `l`.
const WIDTH: usize = 70;
const SAID: &str = "/dev/stdout";
/// Bytes that go on at once.
const PIECE: usize = 4096;
/// Commands in one turn of the main loop.
const AT_ONCE: usize = 500;

enum At {
    Line(usize),
    /// Every so many lines from the first number on.
    Every(usize, usize),
    Last,
    Hit(Rc<Regex>),
    /// So many lines more, as the end.
    More(usize),
}

enum What {
    /// `{`: where it goes on if the lines don't fit.
    Block(usize),
    End,
    Swap { find: Rc<Regex>, with: Vec<Part>, nth: usize, all: bool, print: bool, write: Option<usize> },
    Letters(Vec<(char, char)>),
    Append(String),
    Insert(String),
    Change(String),
    Read(String),
    /// Into which of the files.
    Write(usize),
    /// `b`, `t`, `T`
    Jump(char, usize),
    /// Those with one letter.
    Plain(char),
    Quit(bool, i32),
}

pub enum Part {
    Text(char),
    Group(usize),
    /// `\U`, `\L`, `\u`, `\l`, `\E`
    Case(char),
}

struct Command {
    from: Option<At>,
    to: Option<At>,
    not: bool,
    what: What,
    /// Lines from here to there fit; the last one, if it is known.
    on: Option<Option<usize>>,
}

struct Parser<'a> {
    rest: Peekable<Chars<'a>>,
    extended: bool,
    last: Option<Rc<Regex>>,
    /// Those that `w` writes.
    files: Vec<String>,
}

impl Parser<'_> {
    fn blanks(&mut self) {
        while self.rest.next_if(|c| *c == ' ' || *c == '\t').is_some() {}
    }

    fn number(&mut self) -> Option<usize> {
        let mut n = None;
        while let Some(d) = self.rest.peek().and_then(|c| c.to_digit(10)) {
            n = Some((n.unwrap_or(0) * 10 + d as usize).min(1 << 40));
            self.rest.next();
        }
        n
    }

    /// Up to the sign that ends it. `\` in front of it makes it a letter.
    fn until(&mut self, end: char, of: &str) -> Res<String> {
        let (mut out, mut inside) = (String::new(), false);
        loop {
            match self.rest.next() {
                Some('\\') => match self.rest.next() {
                    Some(c) if c == end => out.push(c),
                    Some('\n') if of == "s" => out.push('\n'),
                    Some(c) => {
                        out.push('\\');
                        out.push(c);
                    }
                    None => return Err(format!("{of}: {end} is missing")),
                },
                Some(c) if c == end && !inside => return Ok(out),
                None => return Err(format!("{of}: {end} is missing")),
                Some(c) => {
                    // In [ ] it is a letter like others.
                    if of != "s with" {
                        inside = if inside { c != ']' || out.ends_with('[') || out.ends_with("[^") } else { c == '[' };
                    }
                    out.push(c);
                }
            }
        }
    }

    /// Without letters it is the one from before.
    fn regex(&mut self, pattern: &str, fold: bool) -> Res<Rc<Regex>> {
        if pattern.is_empty() {
            return self.last.clone().ok_or_else(|| "// means the pattern before, and there is none".into());
        }
        let r = Rc::new(Regex::new(pattern, self.extended, fold)?);
        self.last = Some(r.clone());
        Ok(r)
    }

    fn at(&mut self) -> Res<Option<At>> {
        self.blanks();
        if let Some(n) = self.number() {
            return Ok(Some(if self.rest.next_if_eq(&'~').is_some() { At::Every(n, self.number().unwrap_or(0)) } else { At::Line(n) }));
        }
        let end = match self.rest.peek() {
            Some('$') => {
                self.rest.next();
                return Ok(Some(At::Last));
            }
            Some('/') => self.rest.next().unwrap_or('/'),
            Some('\\') => {
                self.rest.next();
                self.rest.next().ok_or("a \\ stands at the end")?
            }
            _ => return Ok(None),
        };
        let pattern = self.until(end, "/")?;
        let fold = self.rest.next_if_eq(&'I').is_some();
        Ok(Some(At::Hit(self.regex(&pattern, fold)?)))
    }

    /// Behind `a`, `i` and `c`: the text, up to a line without `\` at its end.
    fn text(&mut self) -> Res<String> {
        self.blanks();
        if self.rest.next_if_eq(&'\\').is_some() {
            self.blanks();
            self.rest.next_if_eq(&'\n');
        }
        let mut out = String::new();
        while let Some(c) = self.rest.next() {
            match c {
                '\n' => break,
                '\\' => out.extend(self.rest.next()),
                c => out.push(c),
            }
        }
        if out.is_empty() { Err("a, i and c want a text".into()) } else { Ok(out) }
    }

    fn label(&mut self) -> String {
        self.blanks();
        let mut out = String::new();
        while let Some(c) = self.rest.next_if(|c| !matches!(c, ';' | '\n' | '}')) {
            out.push(c);
        }
        out.trim().into()
    }

    /// Behind `w`: all of the line is the name.
    fn file(&mut self) -> Res<usize> {
        self.blanks();
        let mut name = String::new();
        while let Some(c) = self.rest.next_if(|c| *c != '\n') {
            name.push(c);
        }
        if name.is_empty() {
            return Err("w: into which file?".into());
        }
        if self.files.len() == MOST_FILES {
            return Err(format!("w: at most {MOST_FILES} files"));
        }
        Ok(self.files.iter().position(|f| *f == name).unwrap_or_else(|| {
            self.files.push(name);
            self.files.len() - 1
        }))
    }

    fn swap(&mut self) -> Res<What> {
        let end = self.rest.next().filter(|c| !matches!(c, '\n' | '\\')).ok_or("s: like s/old/new/")?;
        let pattern = self.until(end, "s")?;
        // A \ in front of the sign that ends it is still needed: & and \1 count in there.
        let with = self.until(end, "s with").map_err(|_| format!("s: {end} is missing"))?;
        let (mut nth, mut all, mut print, mut fold, mut write) = (1, false, false, false, None);
        loop {
            match self.rest.peek() {
                Some('g') => all = true,
                Some('p') => print = true,
                Some('i' | 'I') => fold = true,
                Some('0'..='9') => {
                    nth = self.number().filter(|n| *n > 0).ok_or("s: the first one is 1")?;
                    continue;
                }
                Some('w') => {
                    self.rest.next();
                    write = Some(self.file()?);
                    break;
                }
                Some('e' | 'm' | 'M') => return Err("s: only g, p, i, w and a number may follow".into()),
                _ => break,
            }
            self.rest.next();
        }
        let find = self.regex(&pattern, fold)?;
        let parts = parts(&with, find.groups)?;
        Ok(What::Swap { find, with: parts, nth, all, print, write })
    }

    fn letters(&mut self) -> Res<What> {
        let end = self.rest.next().ok_or("y: like y/abc/xyz/")?;
        let mut set = || -> Res<Vec<char>> {
            let (mut out, rest) = (Vec::new(), &mut self.rest);
            loop {
                match rest.by_ref().next().ok_or_else(|| format!("y: {end} is missing"))? {
                    '\\' => out.push(match rest.next() {
                        Some('n') => '\n',
                        Some('t') => '\t',
                        Some(c) => c,
                        None => '\\',
                    }),
                    c if c == end => return Ok(out),
                    c => out.push(c),
                }
            }
        };
        let (from, to) = (set()?, set()?);
        if from.len() != to.len() { Err("y: both need the same number of letters".into()) } else { Ok(What::Letters(from.into_iter().zip(to).collect())) }
    }
}

/// What comes instead of a hit.
pub fn parts(with: &str, groups: usize) -> Res<Vec<Part>> {
    let mut parts = Vec::new();
    let mut rest = with.chars();
    while let Some(c) = rest.next() {
        parts.push(match c {
            '&' => Part::Group(0),
            '\\' => match rest.next() {
                Some(d @ '0'..='9') => {
                    let n = d as usize - 48;
                    if n > groups {
                        return Err(format!("s: \\{n}, but there are only {} groups", groups));
                    }
                    Part::Group(n)
                }
                Some('n') => Part::Text('\n'),
                Some('t') => Part::Text('\t'),
                Some('r') => Part::Text('\r'),
                Some(c @ ('U' | 'L' | 'u' | 'l' | 'E')) => Part::Case(c),
                Some(c) => Part::Text(c),
                None => Part::Text('\\'),
            },
            c => Part::Text(c),
        });
    }
    Ok(parts)
}

/// The text with other words for what fits, from the `nth` hit on. `None`: nothing does.
pub async fn swapped(text: &[char], find: &Regex, with: &[Part], nth: usize, all: bool, desk: &mut Desk) -> Res<Option<Vec<char>>> {
    let (mut new, mut from, mut at, mut n, mut done) = (Vec::new(), 0, 0, 0, false);
    while at <= text.len() {
        let Some(hit) = find.find(text, at, desk).await else { break };
        let (start, end) = hit.all();
        // Nothing, right behind a hit, is none.
        let counts = !(start == end && n > 0 && start == from);
        if counts {
            n += 1;
            if n >= nth {
                new.extend(&text[from..start]);
                put(&mut new, with, &hit, text);
                from = end;
                done = true;
                if !all {
                    break;
                }
            }
        }
        if n < nth {
            // Those that don't count yet stay.
            new.extend(&text[from..end]);
            from = end;
        }
        at = if start == end { end + 1 } else { end };
        if new.len() > MOST {
            return Err("s: that is too much text".into());
        }
    }
    if done {
        new.extend(&text[from.min(text.len())..]);
    }
    Ok(done.then_some(new))
}

/// As `l` shows it: what can't be seen as `\t` or `\033`, long lines in several, and a $ at the end.
pub fn visible(text: &[char], width: usize) -> String {
    let (mut out, mut n) = (String::new(), 0);
    for c in text {
        let shown = match c {
            '\\' => "\\\\".into(),
            '\x07' => "\\a".into(),
            '\x08' => "\\b".into(),
            '\x0c' => "\\f".into(),
            '\n' => "\\n".into(),
            '\r' => "\\r".into(),
            '\t' => "\\t".into(),
            '\x0b' => "\\v".into(),
            c if c.is_control() => format!("\\{:03o}", *c as u32),
            c => String::from(*c),
        };
        let len = shown.chars().count();
        if n + len + 1 > width {
            out += "\\\n";
            n = 0;
        }
        out += &shown;
        n += len;
    }
    out + "$"
}

fn parse(script: &str, extended: bool) -> Res<(Vec<Command>, Vec<String>)> {
    let mut p = Parser { rest: script.chars().peekable(), extended, last: None, files: Vec::new() };
    let (mut all, mut open): (Vec<Command>, Vec<usize>) = (Vec::new(), Vec::new());
    let mut labels: Vec<(String, usize)> = Vec::new();
    let mut jumps: Vec<(String, usize)> = Vec::new();
    loop {
        while p.rest.next_if(|c| c.is_whitespace() || *c == ';').is_some() {}
        if p.rest.peek().is_none() {
            break;
        }
        if all.len() == MOST_COMMANDS {
            return Err(format!("more than {MOST_COMMANDS} commands"));
        }
        let from = p.at()?;
        p.blanks();
        let to = if from.is_some() && p.rest.next_if_eq(&',').is_some() {
            p.blanks();
            Some(if p.rest.next_if_eq(&'+').is_some() { At::More(p.number().unwrap_or(0)) } else { p.at()?.ok_or("behind , belongs a line")? })
        } else {
            None
        };
        p.blanks();
        let mut not = false;
        while p.rest.next_if(|c| *c == '!' || *c == ' ').is_some_and(|c| {
            not |= c == '!';
            true
        }) {}
        let c = p.rest.next().ok_or("a command is missing")?;
        let mut ends = true;
        let what = match c {
            '#' if from.is_none() => {
                while p.rest.next_if(|c| *c != '\n').is_some() {}
                continue;
            }
            ':' => {
                labels.push((p.label(), all.len()));
                continue;
            }
            '{' => {
                open.push(all.len());
                ends = false;
                What::Block(0)
            }
            '}' => {
                let start = open.pop().ok_or("} without {")?;
                all[start].what = What::Block(all.len());
                What::End
            }
            's' => p.swap()?,
            'y' => p.letters()?,
            'a' | 'i' | 'c' => {
                ends = false;
                let text = p.text()?;
                match c {
                    'a' => What::Append(text),
                    'i' => What::Insert(text),
                    _ => What::Change(text),
                }
            }
            'r' => What::Read(p.label()),
            'b' | 't' | 'T' => {
                jumps.push((p.label(), all.len()));
                What::Jump(c, 0)
            }
            'q' | 'Q' => {
                p.blanks();
                What::Quit(c == 'q', p.number().unwrap_or(0) as i32)
            }
            'd' | 'D' | 'g' | 'G' | 'h' | 'H' | 'n' | 'N' | 'p' | 'P' | 'x' | '=' | 'l' => What::Plain(c),
            'w' => What::Write(p.file()?),
            c => return Err(format!("{c} isn't known")),
        };
        if ends {
            p.blanks();
            match p.rest.peek() {
                None | Some(';' | '\n' | '}' | '#') => (),
                Some(other) => return Err(format!("{other} behind {c}: a ; is missing")),
            }
        }
        all.push(Command { from, to, not, what, on: None });
    }
    if !open.is_empty() {
        return Err("{ isn't closed".into());
    }
    let end = all.len();
    for (label, i) in jumps {
        let to = if label.is_empty() { end } else { labels.iter().find(|l| l.0 == label).ok_or_else(|| format!("there is no :{label}"))?.1 };
        if let What::Jump(_, at) = &mut all[i].what {
            *at = to;
        }
    }
    Ok((all, p.files))
}

/// Whether it writes no file. What it says goes to the next one.
pub fn only_speaks(script: &str, extended: bool) -> bool {
    parse(script, extended).is_ok_and(|(_, files)| files.is_empty())
}

pub struct Sed {
    ctx: Ctx,
    texts: Texts,
    commands: Vec<Command>,
    /// Files that are written, and whether they are open.
    files: Vec<(String, Option<Pen>)>,
    begun: bool,
    /// `-n`
    quiet: bool,
    /// The line, and what is kept beside it.
    space: Vec<char>,
    hold: Vec<char>,
    n: usize,
    out: String,
    /// What follows the line: a text, or a file.
    behind: VecDeque<(bool, String)>,
    desk: Desk,
    worked: usize,
    ended: bool,
    open: bool,
}

/// Where it goes on after a command.
enum Next {
    On,
    To(usize),
    /// The line is over; true: it says it, if it isn't quiet.
    Over(bool),
    /// Once more from the first command, without a new line.
    Again,
    Quit(bool),
}

impl Sed {
    /// `several`: other files are to get the same, each alone.
    pub fn on(ctx: &Ctx, input: Input, script: &str, quiet: bool, extended: bool, several: bool) -> Res<Input> {
        let (commands, files) = parse(script, extended).map_err(|why| format!("sed: {why}"))?;
        if several && !files.is_empty() {
            return Err("sed: w and -i go together only for one file".into());
        }
        let files = files.into_iter().map(|f| (f, None)).collect();
        Ok(Box::new(Self { ctx: ctx.clone(), texts: Texts::on(input), commands, files, begun: false, quiet, space: Vec::new(), hold: Vec::new(), n: 0, out: String::new(), behind: VecDeque::new(), desk: Desk::default(), worked: 0, ended: false, open: false }))
    }

    async fn work(&mut self) {
        self.worked += 1;
        if self.worked >= AT_ONCE {
            self.worked = 0;
            pause().await;
        }
    }

    async fn is_at(&mut self, i: usize, end: bool) -> Res<bool> {
        let c = &self.commands[i];
        Ok(match if end { &c.to } else { &c.from } {
            None => true,
            Some(At::Line(n)) => self.n == *n,
            Some(At::Every(first, 0)) => self.n == *first,
            Some(At::Every(first, by)) => self.n >= *first && (self.n - first).is_multiple_of(*by),
            Some(At::Last) => self.texts.is_last().await?,
            Some(At::Hit(r)) => r.find(&self.space, 0, &mut self.desk).await.is_some(),
            Some(At::More(_)) => false,
        })
    }

    async fn fits(&mut self, i: usize) -> Res<bool> {
        if self.commands[i].to.is_none() {
            return Ok(self.is_at(i, false).await? != self.commands[i].not);
        }
        let inside = match self.commands[i].on {
            Some(last) => {
                let over = match last {
                    Some(last) => self.n >= last,
                    None => self.is_at(i, true).await?,
                };
                if over {
                    self.commands[i].on = None;
                }
                // The line may already be behind the end.
                last.is_none_or(|last| self.n <= last) || self.is_at(i, false).await?
            }
            None => {
                let begins = self.is_at(i, false).await?;
                if begins {
                    let last = match &self.commands[i].to {
                        Some(At::Line(n)) => Some(*n),
                        Some(At::More(more)) => Some(self.n + more),
                        _ => None,
                    };
                    if last.is_none_or(|last| last > self.n) {
                        self.commands[i].on = Some(last);
                    }
                }
                begins
            }
        };
        Ok(inside != self.commands[i].not)
    }

    fn say(&mut self, end: bool) {
        self.out.extend(&self.space);
        if end {
            self.out.push('\n');
        }
    }

    /// The files are there from the start on, also if nothing gets into them.
    async fn begin(&mut self) -> Res<()> {
        for (name, pen) in &mut self.files {
            let path = self.ctx.whole(name);
            if matches!(path.as_str(), NULL | SAID) {
                continue;
            }
            let there = self.ctx.look(&path).await?;
            let path = there.as_ref().map_or(path, |f| f.path.clone());
            if there.as_ref().is_some_and(|f| f.is_folder()) {
                return Err(says(&path, &Fault::IsAFolder));
            }
            if self.ctx.port.borrow().reads.iter().any(|r| path::same(r, &path)) {
                return Err(format!("sed: w {name}: is being read by the same line"));
            }
            *pen = Some(Pen::on(&self.ctx, &path, there.is_some(), PIECE).await);
        }
        Ok(())
    }

    async fn write(&mut self, file: usize) -> Res<()> {
        let (name, pen) = &mut self.files[file];
        if let Some(pen) = pen {
            let line: String = self.space.iter().chain(&['\n']).collect();
            pen.add(line.as_bytes()).await?;
        } else if name == SAID {
            self.say(true);
        }
        Ok(())
    }

    async fn finish(&mut self, good: bool) -> Res<()> {
        for (_, pen) in &mut self.files {
            if let Some(mut pen) = pen.take() {
                if good { pen.finish().await? } else { pen.give_up().await }
            }
        }
        Ok(())
    }

    async fn swap(&mut self, i: usize) -> Res<bool> {
        let What::Swap { find, with, nth, all, print, write } = &self.commands[i].what else { return Ok(false) };
        let Some(new) = swapped(&self.space, find, with, *nth, *all, &mut self.desk).await.map_err(|why| format!("sed: {why}"))? else { return Ok(false) };
        let (print, write) = (*print, *write);
        self.space = new;
        if print {
            self.say(true);
        }
        if let Some(file) = write {
            self.write(file).await?;
        }
        Ok(true)
    }

    async fn run(&mut self, i: usize, swapped: &mut bool) -> Res<Next> {
        match &self.commands[i].what {
            What::Block(_) | What::End => (),
            What::Swap { .. } => *swapped |= self.swap(i).await?,
            What::Letters(all) => {
                for c in &mut self.space {
                    if let Some((_, to)) = all.iter().find(|(from, _)| from == c) {
                        *c = *to;
                    }
                }
            }
            What::Append(text) => self.behind.push_back((false, text.clone())),
            What::Write(file) => self.write(*file).await?,
            What::Read(file) => self.behind.push_back((true, file.clone())),
            What::Insert(text) => {
                self.out += text;
                self.out.push('\n');
            }
            What::Change(text) => {
                // Of several lines the last one says it.
                if self.commands[i].to.is_none() || self.commands[i].not || self.commands[i].on.is_none() {
                    self.out += text;
                    self.out.push('\n');
                }
                return Ok(Next::Over(false));
            }
            What::Jump(kind, to) => {
                let jumps = match kind {
                    'b' => true,
                    't' => take(swapped),
                    _ => !take(swapped),
                };
                if jumps {
                    return Ok(Next::To(*to));
                }
            }
            What::Quit(say, code) => {
                if *code > 0 {
                    self.ctx.code(*code);
                }
                return Ok(Next::Quit(*say));
            }
            What::Plain(c) => match c {
                'd' => return Ok(Next::Over(false)),
                'D' => match self.space.iter().position(|c| *c == '\n') {
                    None => return Ok(Next::Over(false)),
                    Some(i) => {
                        self.space.drain(..=i);
                        return Ok(Next::Again);
                    }
                },
                'g' => self.space.clone_from(&self.hold),
                'h' => self.hold.clone_from(&self.space),
                'G' => {
                    self.space.push('\n');
                    self.space.extend(&self.hold);
                }
                'H' => {
                    self.hold.push('\n');
                    self.hold.extend(&self.space);
                }
                'x' => core::mem::swap(&mut self.space, &mut self.hold),
                'p' => self.say(true),
                'P' => {
                    self.out.extend(self.space.iter().take_while(|c| **c != '\n'));
                    self.out.push('\n');
                }
                'l' => {
                    self.out += &visible(&self.space, WIDTH);
                    self.out.push('\n');
                }
                '=' => self.out += &format!("{}\n", self.n),
                c => {
                    if self.texts.is_last().await? {
                        return Ok(Next::Quit(true));
                    }
                    if *c == 'n' {
                        if !self.quiet {
                            self.say(true);
                        }
                        self.space.clear();
                    } else {
                        self.space.push('\n');
                    }
                    self.after().await?;
                    let line = self.texts.next().await?.unwrap_or_default();
                    self.space.extend(line.chars());
                    self.n += 1;
                }
            },
        }
        if self.space.len().max(self.hold.len()) > MOST {
            return Err("sed: that is too much text".into());
        }
        Ok(Next::On)
    }

    /// What was to follow the line.
    async fn after(&mut self) -> Res<()> {
        while let Some((file, text)) = self.behind.pop_front() {
            if !self.out.is_empty() && !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            if !file {
                self.out += &text;
                self.out.push('\n');
                continue;
            }
            // One that isn't there is nothing.
            let Ok(Some(found)) = self.ctx.look(&self.ctx.whole(&text)).await else { continue };
            let mut bytes = Vec::new();
            let mut input = Files::of(&self.ctx, [found].into())?;
            while let Some(batch) = input.next().await? {
                bytes.extend(batch.bytes());
                if bytes.len() > MOST {
                    return Err(format!("sed: {text} is too large for r"));
                }
            }
            self.out += &text::decode(&bytes);
        }
        Ok(())
    }

    async fn line(&mut self) -> Res<()> {
        let Some(line) = self.texts.next().await? else {
            self.ended = true;
            return Ok(());
        };
        self.space.clear();
        self.space.extend(line.chars());
        self.n += 1;
        let (mut i, mut swapped) = (0, false);
        let mut say = true;
        while i < self.commands.len() {
            self.work().await;
            if self.out.len() > 2 * MOST {
                return Err("sed: one line says too much".into());
            }
            if !self.fits(i).await? {
                if let What::Block(end) = self.commands[i].what {
                    i = end;
                }
                i += 1;
                continue;
            }
            match self.run(i, &mut swapped).await? {
                Next::On => i += 1,
                Next::To(to) => i = to,
                Next::Over(also) => {
                    say = also;
                    break;
                }
                Next::Again => {
                    self.after().await?;
                    i = 0;
                }
                Next::Quit(also) => {
                    (say, self.ended) = (also, true);
                    break;
                }
            }
        }
        if say && !self.quiet {
            // The last line ends as it did before.
            let end = !(self.texts.is_last().await? && self.texts.open);
            self.say(end);
        }
        self.after().await
    }
}

fn put(new: &mut Vec<char>, with: &[Part], hit: &Hit, text: &[char]) {
    // For all that follows, and for one letter.
    let (mut all, mut once) = ('E', 'E');
    let mut push = |c: char, all: char, once: &mut char| match if *once == 'E' { all } else { core::mem::replace(once, 'E') } {
        'U' | 'u' => new.extend(c.to_uppercase()),
        'L' | 'l' => new.extend(c.to_lowercase()),
        _ => new.push(c),
    };
    for part in with {
        match part {
            Part::Text(c) => push(*c, all, &mut once),
            Part::Group(n) => {
                if let Some((from, to)) = hit.group(*n) {
                    text[from..to].iter().for_each(|c| push(*c, all, &mut once));
                }
            }
            Part::Case(c @ ('u' | 'l')) => once = *c,
            Part::Case(c) => all = *c,
        }
    }
}

impl Stream for Sed {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            if !replace(&mut self.begun, true) {
                self.begin().await?;
            }
            while !self.ended && self.out.len() < PIECE {
                if let Err(why) = self.line().await {
                    self.finish(false).await?;
                    return Err(why);
                }
                self.work().await;
            }
            if self.ended {
                self.finish(true).await?;
            }
            pause().await;
            if self.out.is_empty() {
                return Ok(None);
            }
            self.open = !self.out.ends_with('\n');
            Ok(Some(Batch::Bytes(take(&mut self.out).into_bytes())))
        })
    }

    fn is_open(&self) -> bool {
        self.open
    }
}
