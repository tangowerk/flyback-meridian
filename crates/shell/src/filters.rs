//! More of what stands in a pipe: `uniq`, `cut`, `tr`, `tee`; and `find` and `du`, which go through folders.

use crate::{
    fit, path,
    regex::Range,
    safe::{Behind, Writer, is_far},
    streams::{Batch, Input, Lines, Step, Stream},
    text,
    walk::{MOST_FILES, Walk, Way},
    work::{Ctx, Found, NULL, Res, Thing, pause, says},
};
use alloc::{boxed::Box, collections::VecDeque, format, string::String, vec, vec::Vec};
use core::cmp::Ordering;
use flyback_home::{Entry, Fault, Ink, Kind};

/// The next lines or entries.
async fn things(input: &mut Lines) -> Res<Option<Vec<Thing>>> {
    Ok(match input.next().await? {
        Some(Batch::Things(t)) => Some(t),
        _ => None,
    })
}

/// Lines that are the same and follow each other become one.
pub struct Uniq {
    input: Lines,
    /// Says how many it were.
    count: bool,
    /// `Some(true)`: only those that came more than once; `Some(false)`: only the others.
    only: Option<bool>,
    fold: bool,
    last: Option<(Thing, usize)>,
    /// Of the number: as scripts know it, or less for a person.
    width: usize,
}

impl Uniq {
    pub fn on(ctx: &Ctx, input: Input, options: &str) -> Input {
        let only = if options.contains('d') { Some(true) } else { options.contains('u').then_some(false) };
        Box::new(Self { input: Lines::on(input), count: options.contains('c'), only, fold: options.contains('i'), last: None, width: if ctx.screen { 4 } else { 7 } })
    }

    fn done(&mut self) -> Option<Thing> {
        let ((thing, n), width) = (self.last.take()?, self.width);
        if self.only.is_some_and(|several| several != (n > 1)) {
            return None;
        }
        Some(if self.count { Thing::Row(vec![text::span(Ink::Dim, format!("{n:width$} ")), text::span(Ink::Normal, thing.text())], None) } else { thing })
    }
}

impl Stream for Uniq {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            while let Some(some) = things(&mut self.input).await? {
                let mut out = Vec::new();
                for thing in some {
                    let same = self.last.as_ref().is_some_and(|(l, _)| if self.fold { path::same(&l.text(), &thing.text()) } else { l.text() == thing.text() });
                    match &mut self.last {
                        Some((_, n)) if same => *n += 1,
                        _ => {
                            out.extend(self.done());
                            self.last = Some((thing, 1));
                        }
                    }
                }
                if !out.is_empty() {
                    return Ok(Some(Batch::Things(out)));
                }
            }
            Ok(self.done().map(|t| Batch::Things(vec![t])))
        })
    }
}

/// Which parts of a line, from 1 on.
type Parts = Vec<(usize, usize)>;

pub struct Cut {
    input: Lines,
    parts: Parts,
    /// What stands between the fields; `None`: letters are counted.
    by: Option<char>,
    /// Lines without it are left out.
    only: bool,
}

/// `1,3-5,7-`
fn parts(typed: &str) -> Option<Parts> {
    let number = |t: &str, or: usize| if t.is_empty() { Some(or) } else { t.parse::<usize>().ok().filter(|n| *n > 0) };
    typed.split(',').map(|p| match p.split_once('-') {
        Some(("", "")) => None,
        Some((from, to)) => Some((number(from, 1)?, number(to, usize::MAX)?)).filter(|(a, b)| a <= b),
        None => number(p, 0).filter(|n| *n > 0).map(|n| (n, n)),
    }).collect()
}

/// What `cut` was told: where the names of files begin is left in `args`.
pub struct CutHow {
    parts: Parts,
    by: Option<char>,
    only: bool,
}

pub fn cut_how(flags: &[(char, String)], usage: &str) -> Res<CutHow> {
    let (mut fields, mut letters, mut by, mut only) = (None, None, '\t', false);
    for (option, value) in flags {
        match option {
            's' => only = true,
            'd' => {
                let mut all = value.chars();
                by = match (all.next(), all.next()) {
                    (Some(d), None) => d,
                    _ => return Err("cut: -d takes one letter".into()),
                };
            }
            c => {
                let all = parts(value).ok_or_else(|| format!("cut: {value} isn't like 1,3-5"))?;
                if *c == 'f' { fields = Some(all) } else { letters = Some(all) }
            }
        }
    }
    match (fields, letters) {
        (Some(parts), None) => Ok(CutHow { parts, by: Some(by), only }),
        (None, Some(parts)) => Ok(CutHow { parts, by: None, only }),
        _ => Err(format!("cut: which parts? {usage}")),
    }
}

impl Cut {
    pub fn on(input: Input, how: CutHow) -> Input {
        Box::new(Self { input: Lines::on(input), parts: how.parts, by: how.by, only: how.only })
    }

    fn has(&self, i: usize) -> bool {
        self.parts.iter().any(|(from, to)| (*from..=*to).contains(&(i + 1)))
    }

    fn cut(&self, line: &str) -> Option<String> {
        let Some(by) = self.by else { return Some(line.chars().enumerate().filter(|(i, _)| self.has(*i)).map(|(_, c)| c).collect()) };
        if !line.contains(by) {
            return (!self.only).then(|| line.into());
        }
        let some: Vec<&str> = line.split(by).enumerate().filter(|(i, _)| self.has(*i)).map(|(_, f)| f).collect();
        Some(some.join(by.encode_utf8(&mut [0; 4])))
    }
}

impl Stream for Cut {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            while let Some(some) = things(&mut self.input).await? {
                let rows: Vec<Thing> = some.iter().filter_map(|t| self.cut(&t.text())).map(|l| Thing::Row(text::line(Ink::Normal, l), None)).collect();
                if !rows.is_empty() {
                    return Ok(Some(Batch::Things(rows)));
                }
            }
            Ok(None)
        })
    }
}

/// Letters become others, or go away.
pub struct Tr {
    input: Input,
    /// Bytes of a letter that isn't whole yet.
    rest: Vec<u8>,
    from: Vec<char>,
    to: Vec<char>,
    /// All letters but these.
    others: bool,
    delete: bool,
    /// Several of the same become one.
    squeeze: Option<Vec<char>>,
    last: Option<char>,
    open: bool,
}

/// `a-z`, `\n`, `[:upper:]`
fn letters(typed: &str, fill: usize) -> Res<Vec<char>> {
    // One belongs to the other, so they are in the same order.
    const PAIRS: [(&str, &[Range]); 2] = [("upper", &[('A', 'Z'), ('À', 'Ö'), ('Ø', 'Þ')]), ("lower", &[('a', 'z'), ('à', 'ö'), ('ø', 'þ')])];
    const MOST: usize = 2000;
    let (mut all, mut rest) = (Vec::new(), typed);
    let one = |rest: &mut &str| -> Option<char> {
        let mut chars = rest.chars();
        let c = match chars.next()? {
            '\\' if chars.as_str().starts_with(|c: char| "abfnrtv01234567".contains(c)) => {
                let mut text = String::new();
                let (left, mut behind) = (chars.clone().count().min(3), chars.clone().take(3).peekable());
                crate::tools::escape(&mut behind, &mut text);
                for _ in behind.count()..left {
                    chars.next();
                }
                *rest = chars.as_str();
                // A byte that isn't UTF-8 comes in as this letter.
                return text.chars().next().map(|c| char::from_u32(u32::from(c) & 0xFF).unwrap_or(c));
            }
            '\\' => chars.next().unwrap_or('\\'),
            c => c,
        };
        *rest = chars.as_str();
        Some(c)
    };
    while !rest.is_empty() {
        if all.len() > MOST {
            return Err(format!("tr: more than {MOST} letters"));
        }
        if let Some((name, behind)) = rest.strip_prefix("[:").and_then(|r| r.split_once(":]")) {
            let ranges = PAIRS.iter().find(|p| p.0 == name).map(|p| p.1).or_else(|| crate::regex::class(name)).ok_or_else(|| format!("tr: [:{name}:] isn't known"))?;
            ranges.iter().for_each(|(from, to)| all.extend(*from..=(*to).min('ÿ')));
            rest = behind;
            continue;
        }
        // `[x*3]`: so many of them, `[x*]`: up to the end.
        if let Some(mut behind) = rest.strip_prefix('[')
            && let Some(c) = one(&mut behind)
            && let Some((n, behind)) = behind.strip_prefix('*').and_then(|r| r.split_once(']'))
            && let Some(n) = if n.starts_with('0') { usize::from_str_radix(n, 8).ok() } else if n.is_empty() { Some(0) } else { n.parse().ok() }
        {
            let n = if n == 0 { fill.saturating_sub(all.len()) } else { n.min(MOST + 1) };
            all.extend(core::iter::repeat_n(c, n));
            rest = behind;
            continue;
        }
        let Some(from) = one(&mut rest) else { break };
        let to = match rest.strip_prefix('-').filter(|r| !r.is_empty()) {
            Some(mut behind) => {
                let to = one(&mut behind).unwrap_or(from);
                rest = behind;
                to
            }
            None => from,
        };
        if to < from || to as u32 - from as u32 > 1000 {
            return Err(format!("tr: {from}-{to} isn't in order"));
        }
        all.extend(from..=to);
    }
    Ok(all)
}

impl Tr {
    pub fn on(input: Input, options: &str, sets: &[&str], usage: &str) -> Res<Input> {
        let has = |c| options.contains(c);
        let (delete, squeeze) = (has('d'), has('s'));
        let right = match sets.len() {
            1 => delete != squeeze,
            2 => !delete || squeeze,
            _ => false,
        };
        if !right {
            return Err(format!("tr: which letters? {usage}"));
        }
        let from = letters(sets[0], 0)?;
        let second = sets.get(1).map(|s| letters(s, from.len())).transpose()?;
        let others = has('c') || has('C');
        if second.as_ref().is_some_and(Vec::is_empty) {
            return Err(format!("tr: into which letters? {usage}"));
        }
        // With one set the letters of that are meant, otherwise the new ones.
        let squeeze = squeeze.then(|| second.clone().unwrap_or(from.clone()));
        let to = if delete { None } else { second };
        Ok(Box::new(Self { input, rest: Vec::new(), from, to: to.unwrap_or_default(), others, delete, squeeze, last: None, open: false }))
    }

    fn change(&mut self, text: &str, out: &mut String) {
        for c in text.chars() {
            let at = self.from.iter().position(|f| *f == c);
            let meant = at.is_some() != self.others;
            if meant && self.delete {
                continue;
            }
            let new = match self.to.last() {
                Some(last) if meant => at.and_then(|i| self.to.get(i)).copied().unwrap_or(*last),
                _ => c,
            };
            if let Some(set) = &self.squeeze
                && self.last == Some(new)
                && set.contains(&new) != (self.others && self.to.is_empty() && !self.delete)
            {
                continue;
            }
            self.last = Some(new);
            out.push(new);
        }
    }
}

impl Stream for Tr {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            loop {
                let (batch, end) = match self.input.next().await? {
                    Some(b) => (b.bytes(), false),
                    None => (Vec::new(), true),
                };
                self.rest.extend(batch);
                // A letter can go on in the next piece.
                let keep = if end { 0 } else { self.rest.utf8_chunks().last().map_or(0, |c| c.invalid().len()).min(3) };
                let whole: Vec<u8> = self.rest.drain(..self.rest.len() - keep).collect();
                let mut out = String::new();
                self.change(&text::decode(&whole), &mut out);
                if !out.is_empty() {
                    self.open = !out.ends_with('\n');
                    return Ok(Some(Batch::Bytes(out.into_bytes())));
                }
                if end {
                    return Ok(None);
                }
                pause().await;
            }
        })
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

/// Writes what goes through into files, too.
pub struct Tee {
    input: Input,
    files: Vec<Target>,
    ended: bool,
}

enum Target {
    New(String, Writer),
    /// Behind what is there.
    Behind(String, Behind),
}

impl Tee {
    pub async fn on(ctx: &Ctx, input: Input, append: bool, names: &[&str]) -> Res<Input> {
        let mut files: Vec<Target> = Vec::new();
        for name in names.iter().filter(|n| **n != NULL) {
            let whole = ctx.whole(name);
            let found = ctx.look(&whole).await?;
            let path = found.as_ref().map_or(whole, |f| f.path.clone());
            let twice = files.iter().any(|f| matches!(f, Target::New(p, _) | Target::Behind(p, _) if path::same(p, &path)));
            let why = match &found {
                Some(f) if f.is_folder() => Some(says(&path, &Fault::IsAFolder)),
                _ if ctx.port.borrow().reads.iter().any(|r| path::same(r, &path)) => Some(format!("{}: is being read by the same line", path::shown(&path))),
                _ if twice => Some(format!("{}: is named twice", path::shown(&path))),
                _ => None,
            };
            if let Some(why) = why {
                give_up(&mut files).await;
                return Err(why);
            }
            files.push(match found {
                found if append && (found.is_some() || !is_far(&path)) => match Behind::on(ctx, &path, found.map(|f| f.entry.size)) {
                    Ok(end) => Target::Behind(path, end),
                    Err(why) => {
                        give_up(&mut files).await;
                        return Err(says(&path, &why));
                    }
                },
                found => Target::New(path.clone(), Writer::on(ctx, &path, found.is_some()).await),
            });
        }
        Ok(Box::new(Self { input, files, ended: false }))
    }

    async fn write(&mut self, data: &[u8]) -> Res<()> {
        for f in &mut self.files {
            match f {
                Target::New(path, w) => w.write(data.into()).await.map_err(|why| says(path, &why))?,
                Target::Behind(path, end) => end.write(data.into()).await.map_err(|why| says(path, &why))?,
            }
        }
        Ok(())
    }

    async fn step(&mut self) -> Res<Option<Batch>> {
        if self.ended {
            return Ok(None);
        }
        let Some(batch) = self.input.next().await? else {
            self.ended = true;
            for f in &mut self.files {
                match f {
                    Target::New(path, w) => w.finish().await.map_err(|why| says(path, &why))?,
                    Target::Behind(path, end) => end.finish().await.map_err(|why| says(path, &why))?,
                }
            }
            // Whoever is behind this may write them now.
            self.files.clear();
            return Ok(None);
        };
        // Entries stay entries on their way.
        let data = match &batch {
            Batch::Bytes(b) => b.clone(),
            Batch::Things(t) => t.iter().flat_map(|t| (t.text() + "\n").into_bytes()).collect(),
        };
        if !data.is_empty() {
            self.write(&data).await?;
        }
        Ok(Some(batch))
    }
}

async fn give_up(files: &mut [Target]) {
    for f in files {
        match f {
            Target::New(_, w) => w.give_up().await,
            Target::Behind(_, end) => end.give_up().await,
        }
    }
}

impl Stream for Tee {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            let result = self.step().await;
            if result.is_err() {
                self.ended = true;
                give_up(&mut self.files).await;
            }
            result
        })
    }

    fn is_open(&self) -> bool {
        self.input.is_open()
    }
}

/// What `find` asks of each file, as a tree.
pub enum Test {
    Name(String),
    Path(String),
    Folder(bool),
    /// More, less or as many of these units, rounded up.
    Size(Ordering, u64, u64),
    /// So many days old, and what time it is.
    Days(Ordering, u64, u64),
    Newer(u64),
    /// All of them, one after the other.
    All(Vec<Test>),
    Any(Vec<Test>),
    Not(Box<Test>),
    /// Shows it, however it goes on.
    Print,
    /// Doesn't go into this folder.
    Prune,
}

#[derive(Default)]
struct Told {
    print: bool,
    prune: bool,
}

impl Test {
    fn fits(&self, f: &Found, told: &mut Told) -> bool {
        match self {
            Self::Name(n) => path::fits(n, path::name(&f.path)),
            Self::Path(p) => path::fits(p, &f.entry.name),
            Self::Folder(folder) => *folder == f.is_folder(),
            Self::Size(order, n, unit) => !f.is_folder() && f.entry.size.div_ceil(*unit).cmp(n) == *order,
            Self::Days(order, n, now) => (now.saturating_sub(f.entry.time) / 86_400).cmp(n) == *order,
            Self::Newer(time) => f.entry.time > *time,
            Self::All(all) => all.iter().all(|t| t.fits(f, told)),
            Self::Any(all) => all.iter().any(|t| t.fits(f, told)),
            Self::Not(t) => !t.fits(f, told),
            Self::Print => {
                told.print = true;
                true
            }
            Self::Prune => {
                told.prune = true;
                true
            }
        }
    }
}

/// What `find` looks for.
#[derive(Default)]
pub struct Wanted {
    pub test: Option<Test>,
    /// There is a `-print`: only what gets there is shown.
    pub prints: bool,
    pub least: usize,
    pub deepest: Option<usize>,
}

/// Goes through folders and all in them. Its entries are named by the way to them.
pub struct Find {
    ctx: Ctx,
    wanted: Wanted,
    /// The next one is the last.
    starts: Vec<Found>,
    /// Paths, and how they are named.
    walk: Walk<(String, String)>,
}

impl Find {
    pub fn on(ctx: &Ctx, starts: Vec<Found>, wanted: Wanted) -> Input {
        Box::new(Self { ctx: ctx.clone(), wanted, starts: starts.into_iter().rev().collect(), walk: Walk::new() })
    }
}

/// `shown`: how the folder is named; empty: it was not named at all.
fn below(folder: &str, shown: &str, e: Entry) -> Found {
    let path = path::join(folder, &e.name);
    let name = if shown.is_empty() { e.name } else { path::join(shown, &e.name) };
    Found::new(path, Entry { name, ..e })
}

impl Stream for Find {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            let (mut out, mut looked) = (Vec::new(), 0);
            loop {
                let depth = self.walk.depth();
                let f = match self.walk.next() {
                    Some(Way::To((folder, shown), e)) => below(folder, shown, e),
                    Some(Way::Out(_)) => continue,
                    None => match self.starts.pop() {
                        Some(f) => f,
                        None => break,
                    },
                };
                let mut told = Told::default();
                let fits = depth >= self.wanted.least && self.wanted.test.as_ref().is_none_or(|t| t.fits(&f, &mut told));
                let goes_on = f.is_folder() && !told.prune && self.wanted.deepest.is_none_or(|d| depth < d);
                if goes_on {
                    let all = self.ctx.list(&f.path).await?;
                    self.walk.enter((f.path.clone(), f.entry.name.clone()), all).map_err(|why| format!("find: {why}"))?;
                }
                if !f.entry.name.is_empty() && if self.wanted.prints { told.print } else { fits } {
                    out.push(Thing::Entry(f));
                }
                if goes_on && !out.is_empty() || out.len() >= 128 {
                    break;
                }
                looked += 1;
                if looked % 256 == 0 {
                    pause().await;
                }
            }
            pause().await;
            Ok((!out.is_empty()).then_some(Batch::Things(out)))
        })
    }
}

/// How much is in folders. `each`: also in those in them.
/// What `du` shows.
pub struct Shows {
    /// Folders inside each other, 0: only what was named.
    pub depth: usize,
    pub files: bool,
    pub total: bool,
    pub kilobytes: bool,
}

pub async fn du(ctx: &Ctx, starts: Vec<Found>, how: Shows) -> Res<Vec<Thing>> {
    struct Open {
        name: String,
        sum: u64,
        folders: VecDeque<Found>,
    }
    let size = |n: u64| if how.kilobytes { format!("{}", n.div_ceil(1024)) } else { text::size(n) };
    let most = ctx.width().map_or(usize::MAX, |room| room.saturating_sub(8).max(8));
    let row = |sum: u64, name: &str| Thing::Row(vec![text::span(Ink::Normal, format!("{:>6}  ", size(sum))), text::span(Ink::Normal, fit::middle(name, most))], None);
    let mut rows = Vec::new();
    let many = || format!("du: more than {MOST_FILES} files and folders");
    let mut total = 0;
    for start in starts {
        if !start.is_folder() {
            total += start.entry.size;
            rows.push(row(start.entry.size, &start.entry.name));
            continue;
        }
        let mut open: Vec<Open> = Vec::new();
        let mut next = Some(start);
        loop {
            if let Some(f) = next.take() {
                let (mut sum, mut folders) = (0, VecDeque::new());
                for e in ctx.list(&f.path).await? {
                    if e.kind == Kind::Folder {
                        folders.push_back(below(&f.path, &f.entry.name, e));
                        continue;
                    }
                    sum += e.size;
                    if how.files && open.len() < how.depth {
                        if rows.len() == MOST_FILES {
                            return Err(many());
                        }
                        rows.push(row(e.size, &below(&f.path, &f.entry.name, e).entry.name));
                    }
                }
                if open.iter().map(|o| o.folders.len() + 1).sum::<usize>() + folders.len() > MOST_FILES {
                    return Err(many());
                }
                open.push(Open { name: f.entry.name, sum, folders });
            }
            let Some(last) = open.last_mut() else { break };
            next = last.folders.pop_front();
            if next.is_none()
                && let Some(done) = open.pop()
            {
                if open.len() <= how.depth {
                    if rows.len() == MOST_FILES {
                        return Err(many());
                    }
                    rows.push(row(done.sum, &done.name));
                }
                match open.last_mut() {
                    Some(above) => above.sum += done.sum,
                    None => total += done.sum,
                }
            }
        }
    }
    if how.total {
        rows.push(row(total, "total"));
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets() {
        let all = |t: &str| letters(t, 0).unwrap().into_iter().collect::<String>();
        assert_eq!((all("a-e"), all("a-"), all("\\n-"), all("x[:digit:]y")), ("abcde".into(), "a-".into(), "\n-".into(), "x0123456789y".into()));
        assert_eq!(letters("[:upper:]", 0).unwrap().len(), letters("[:lower:]", 0).unwrap().len());
        assert!(letters("z-a", 0).is_err());
        assert_eq!(parts("1,3-5,7-,-2"), Some(vec![(1, 1), (3, 5), (7, usize::MAX), (1, 2)]));
        assert!(["", "0", "a", "3-1", "-", "1,,2"].iter().all(|p| parts(p).is_none()));
    }
}
