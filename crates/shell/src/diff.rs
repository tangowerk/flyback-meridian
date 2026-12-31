//! `diff`: what differs between two texts or two folders, also as `patch` and `ed` read it.

use crate::{
    more::{self, Mouth, Pace, made},
    path,
    streams::{Files, Input},
    walk::few,
    work::{Ctx, Found, Res},
};
use alloc::{collections::{BTreeMap, btree_map}, format, string::String, vec, vec::Vec};
use luneo_beam_home::{Entry, Kind};

/// Lines, and bytes, of a text.
const MOST_LINES: usize = 10_000;
const MOST_BYTES: usize = 2 << 20;
/// Differences that are looked for: their number counts twice, once for each way to go.
const MOST_CHANGES: usize = 1000;
const DEEPEST: usize = 100;
const NOTHING: &str = "/dev/null";
/// What stands behind a last line that has no end.
pub const NO_END: &str = "\\ No newline at end of file";

/// A text as it is, letter by letter: each line with its line feed, if it has one.
#[derive(Default)]
pub struct Rows {
    data: Vec<u8>,
    ends: Vec<usize>,
}

impl Rows {
    /// `None`: it has more lines than that, or more bytes than anybody keeps.
    pub async fn read(mut input: Input, most: usize) -> Res<Option<Self>> {
        let mut all = Self::default();
        while let Some(batch) = input.next().await? {
            for piece in batch.bytes().split_inclusive(|b| *b == b'\n') {
                all.add(piece);
            }
            if all.data.len() > MOST_BYTES || all.ends.len() > most {
                return Ok(None);
            }
        }
        Ok(Some(all))
    }

    /// Behind the last line, if that has no end yet.
    pub fn add(&mut self, piece: &[u8]) {
        if self.is_open() {
            self.ends.pop();
        }
        self.data.extend_from_slice(piece);
        self.ends.push(self.data.len());
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn get(&self, i: usize) -> &[u8] {
        let from = if i == 0 { 0 } else { self.ends[i - 1] };
        &self.data[from..self.ends[i]]
    }

    /// Its last line has no end.
    fn is_open(&self) -> bool {
        self.data.last().is_some_and(|b| *b != b'\n')
    }

    /// The same lines without what doesn't count.
    pub async fn loosely(&self, how: Loose) -> Self {
        let (mut new, mut pace) = (Self::default(), Pace::default());
        for i in 0..self.len() {
            let line = how.of(self.get(i));
            pace.step(line.len() * 4).await;
            new.add(&line);
        }
        new
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data
    }
}

/// What makes no difference.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Loose {
    /// How many blanks there are, or whether there are any.
    pub blanks: bool,
    pub all: bool,
    /// Large and small letters.
    pub fold: bool,
}

impl Loose {
    /// What of a line counts.
    pub fn of(self, line: &[u8]) -> Vec<u8> {
        let mut new = Vec::new();
        for b in if self.blanks || self.all { line.trim_ascii_end() } else { line.strip_suffix(b"\n").unwrap_or(line) } {
            match b {
                b' ' | b'\t' if self.all => (),
                b' ' | b'\t' if self.blanks => if new.last() != Some(&b' ') { new.push(b' ') },
                b => new.push(if self.fold { b.to_ascii_lowercase() } else { *b }),
            }
        }
        new.push(b'\n');
        new
    }
}

/// Lines that go, and that come: from, how many, in the first and in the second.
type Change = (usize, usize, usize, usize);

/// The shortest way from one to the other (Myers). It gives up if they have little in common.
async fn changes(a: &Rows, b: &Rows) -> Option<Vec<Change>> {
    let mut pace = Pace::default();
    let least = a.len().min(b.len());
    let mut start = 0;
    while start < least && a.get(start) == b.get(start) {
        pace.step(a.get(start).len() / 8).await;
        start += 1;
    }
    let mut end = 0;
    while end < least - start && a.get(a.len() - 1 - end) == b.get(b.len() - 1 - end) {
        pace.step(a.get(a.len() - 1 - end).len() / 8).await;
        end += 1;
    }
    let (n, m) = ((a.len() - end - start) as isize, (b.len() - end - start) as isize);
    if n == 0 && m == 0 {
        return Some(Vec::new());
    }
    let most = ((n + m) as usize).min(MOST_CHANGES);
    let mid = most as isize + 1;
    let mut v = vec![0isize; 2 * most + 3];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut found = None;
    'all: for d in 0..=most as isize {
        trace.push(v[(mid - d - 1) as usize..=(mid + d + 1) as usize].to_vec());
        for k in (-d..=d).step_by(2) {
            let i = (mid + k) as usize;
            let mut x = if k == -d || k != d && v[i - 1] < v[i + 1] { v[i + 1] } else { v[i - 1] + 1 };
            let before = x;
            while x < n && x - k < m && x - k >= 0 && a.get(start + x as usize) == b.get(start + (x - k) as usize) {
                x += 1;
            }
            v[i] = x;
            pace.step((x - before) as usize * 20).await;
            if x >= n && x - k >= m {
                found = Some(d);
                break 'all;
            }
        }
    }
    let mut steps = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (1..=found?).rev() {
        // Of this round the part from -d-1 to d+1.
        let v = &trace[d as usize];
        let of = |k: isize| v[(k + d + 1) as usize];
        let k = x - y;
        let down = k == -d || k != d && of(k - 1) < of(k + 1);
        let from = if down { k + 1 } else { k - 1 };
        (x, y) = (of(from), of(from) - from);
        steps.push((x as usize + start, y as usize + start, down));
    }
    let mut all: Vec<Change> = Vec::new();
    for (x, y, comes) in steps.into_iter().rev() {
        match all.last_mut() {
            Some(c) if c.0 + c.1 == x && c.2 + c.3 == y => if comes { c.3 += 1 } else { c.1 += 1 },
            _ => all.push(if comes { (x, 0, y, 1) } else { (x, 1, y, 0) }),
        }
    }
    Some(all)
}

/// How it is told, with so many lines around.
#[derive(Clone, Copy, PartialEq)]
pub enum Form {
    Normal,
    Unified(usize),
    Context(usize),
    /// What `ed` has to do.
    Ed,
}

#[derive(Clone)]
pub struct How {
    pub form: Form,
    pub loose: Loose,
    /// Only whether they differ.
    pub quick: bool,
    /// Also says so if they are the same.
    pub same: bool,
    /// Folders in folders, too.
    pub deep: bool,
    /// A file that isn't there is an empty one.
    pub new: bool,
    /// The options as they were typed, for the line above each file of a folder.
    pub typed: String,
}

pub enum What {
    Pipe(Input),
    There(Found),
    Nothing,
}

/// One of the two, and how it is called.
pub struct Side {
    pub name: String,
    pub what: What,
}

impl Side {
    fn folder(&self) -> Option<&Found> {
        if let What::There(f) = &self.what { Some(f).filter(|f| f.is_folder()) } else { None }
    }

    /// The file of this name in it.
    async fn inside(&self, ctx: &Ctx, folder: &str, other: &str) -> Res<Self> {
        let name = path::name(other);
        Ok(Self { name: path::join(&self.name, name), what: What::There(ctx.find(&path::join(folder, name)).await?) })
    }
}

pub fn diff(ctx: &Ctx, a: Side, b: Side, how: How) -> Input {
    let ctx = ctx.clone();
    made(move |mouth| async move {
        let work = Work { ctx, how, mouth };
        match (a.folder().map(|f| f.path.clone()), b.folder().map(|f| f.path.clone())) {
            (Some(x), Some(y)) => work.folders((a.name, x), (b.name, y)).await,
            (Some(x), None) => work.files(a.inside(&work.ctx, &x, &b.name).await?, b, false).await,
            (None, Some(y)) => {
                let b = b.inside(&work.ctx, &y, &a.name).await?;
                work.files(a, b, false).await
            }
            _ => work.files(a, b, false).await,
        }
    })
}

struct Work {
    ctx: Ctx,
    how: How,
    mouth: Mouth,
}

/// A name in two folders, by its small letters, and what is there.
type Both = BTreeMap<String, (Option<Entry>, Option<Entry>)>;

impl Work {
    async fn say(&self, words: String) {
        self.ctx.code(1);
        self.mouth.line(&words).await;
    }

    async fn both(&self, a: &str, b: &str) -> Res<Both> {
        let (mut all, mut pace) = (Both::new(), Pace::default());
        for (path, first) in [(a, true), (b, false)] {
            if path.is_empty() {
                continue;
            }
            for e in self.ctx.list(path).await? {
                pace.step(200).await;
                let both = all.entry(e.name.to_lowercase()).or_default();
                *(if first { &mut both.0 } else { &mut both.1 }) = Some(e);
            }
            few(all.len())?;
        }
        Ok(all)
    }

    /// Each has its name and its path, which is empty if there is no such folder.
    async fn folders(&self, a: (String, String), b: (String, String)) -> Res<()> {
        type Open = ((String, String), (String, String), btree_map::IntoIter<String, (Option<Entry>, Option<Entry>)>);
        let all = self.both(&a.1, &b.1).await?;
        let mut open: Vec<Open> = vec![(a, b, all.into_iter())];
        while let Some((a, b, rest)) = open.last_mut() {
            let Some((_, (x, y))) = rest.next() else {
                open.pop();
                continue;
            };
            let below = |of: &(String, String), e: &Entry| (path::join(&of.0, &e.name), path::join(&of.1, &e.name));
            let (Some(e), other) = (if x.is_some() { (x.as_ref(), y.as_ref()) } else { (y.as_ref(), None) }) else { continue };
            let is_folder = |e: &Entry| e.kind == Kind::Folder;
            if let Some(other) = other
                && is_folder(e) != is_folder(other)
            {
                let kind = |e: &Entry| if is_folder(e) { "a directory" } else { "a regular file" };
                let words = format!("File {} is {} while file {} is {}", below(a, e).0, kind(e), below(b, other).0, kind(other));
                self.say(words).await;
                continue;
            }
            if other.is_none() && (!self.how.new || is_folder(e) && !self.how.deep) {
                let words = format!("Only in {}: {}", if x.is_some() { &a.0 } else { &b.0 }, e.name);
                self.say(words).await;
                continue;
            }
            if is_folder(e) {
                let none = || (String::from(NOTHING), String::new());
                let (p, q) = (x.as_ref().map_or_else(none, |x| below(a, x)), y.as_ref().map_or_else(none, |y| below(b, y)));
                if !self.how.deep {
                    self.mouth.line(&format!("Common subdirectories: {} and {}", p.0, q.0)).await;
                    continue;
                }
                if open.len() == DEEPEST {
                    return Err("diff: too many folders inside each other".into());
                }
                let all = self.both(&p.1, &q.1).await?;
                open.push((p, q, all.into_iter()));
                continue;
            }
            let side = |of: &(String, String), e: Option<Entry>| match e {
                Some(e) => {
                    let (name, path) = below(of, &e);
                    Side { name, what: What::There(Found::new(path, e)) }
                }
                None => Side { name: NOTHING.into(), what: What::Nothing },
            };
            let (p, q) = (side(a, x), side(b, y));
            // One that can't be read says nothing about the others.
            self.files(p, q, true).await.unwrap_or_else(|why| self.ctx.fault(why));
        }
        Ok(())
    }

    async fn read(&self, what: What) -> Res<Option<Rows>> {
        match what {
            What::Pipe(input) => Rows::read(input, MOST_LINES).await,
            What::There(f) => Rows::read(Files::of(&self.ctx, vec![f])?, MOST_LINES).await,
            What::Nothing => Ok(Some(Rows::default())),
        }
    }

    /// `titled`: they are two of many.
    async fn files(&self, a: Side, b: Side, titled: bool) -> Res<()> {
        let (names, how) = ((a.name, b.name), &self.how);
        let same = || async {
            if how.same {
                self.mouth.line(&format!("Files {} and {} are identical", names.0, names.1)).await;
            }
        };
        let paths = if let (What::There(x), What::There(y)) = (&a.what, &b.what) { Some((x.path.clone(), y.path.clone())) } else { None };
        // As they are, however large.
        if how.quick && how.loose == Loose::default() && let Some((x, y)) = &paths {
            match more::cmp(&self.ctx, x, y).await? {
                None => same().await,
                Some(_) => self.say(format!("Files {} and {} differ", names.0, names.1)).await,
            }
            return Ok(());
        }
        let (Some(a), Some(b)) = (self.read(a.what).await?, self.read(b.what).await?) else {
            if let Some((x, y)) = paths && more::cmp(&self.ctx, &x, &y).await?.is_none() {
                same().await;
                return Ok(());
            }
            return Err(format!("diff: {} and {}: more than {MOST_LINES} lines or 2M, only cmp can compare them", names.0, names.1));
        };
        let all = if how.loose == Loose::default() { changes(&a, &b).await } else { changes(&a.loosely(how.loose).await, &b.loosely(how.loose).await).await };
        // Else hardly a line is the same.
        let all = all.unwrap_or_else(|| vec![(0, a.len(), 0, b.len())]);
        if all.is_empty() {
            same().await;
            return Ok(());
        }
        if how.quick {
            self.say(format!("Files {} and {} differ", names.0, names.1)).await;
            return Ok(());
        }
        let is_binary = |r: &Rows| r.data[..r.data.len().min(8192)].contains(&0);
        if is_binary(&a) || is_binary(&b) {
            self.say(format!("Binary files {} and {} differ", names.0, names.1)).await;
            self.ctx.code(2);
            return Ok(());
        }
        self.ctx.code(1);
        if titled {
            self.mouth.line(&format!("diff{} {} {}", how.typed, names.0, names.1)).await;
        }
        match how.form {
            Form::Normal => self.normal(&a, &b, &all).await,
            Form::Unified(n) => self.around(&a, &b, &all, n, &names, true).await,
            Form::Context(n) => self.around(&a, &b, &all, n, &names, false).await,
            Form::Ed => self.for_ed(&b, &all).await,
        }
        Ok(())
    }

    /// Lines with a sign in front.
    async fn lines(&self, sign: &str, of: &Rows, from: usize, to: usize) {
        for i in from..to {
            let line = of.get(i);
            self.mouth.say(sign).await;
            self.mouth.bytes(line).await;
            if line.last() != Some(&b'\n') {
                self.mouth.say(&format!("\n{NO_END}\n")).await;
            }
        }
    }

    async fn normal(&self, a: &Rows, b: &Rows, all: &[Change]) {
        for &(x, gone, y, new) in all {
            let kind = if gone == 0 { 'a' } else if new == 0 { 'd' } else { 'c' };
            self.mouth.line(&format!("{}{kind}{}", range(x, gone), range(y, new))).await;
            self.lines("< ", a, x, x + gone).await;
            if kind == 'c' {
                self.mouth.line("---").await;
            }
            self.lines("> ", b, y, y + new).await;
        }
    }

    /// From the end on, so that the numbers of those before stay right.
    async fn for_ed(&self, b: &Rows, all: &[Change]) {
        for &(x, gone, y, new) in all.iter().rev() {
            let kind = if gone == 0 { 'a' } else if new == 0 { 'd' } else { 'c' };
            self.mouth.line(&format!("{}{kind}", range(x, gone))).await;
            for i in y..y + new {
                if matches!(b.get(i), b".\n" | b".") {
                    // Alone it would end the text.
                    self.mouth.say("..\n.\ns/.//\na\n").await;
                } else {
                    self.mouth.bytes(b.get(i)).await;
                    if b.get(i).last() != Some(&b'\n') {
                        self.mouth.line("").await;
                    }
                }
            }
            if new > 0 {
                self.mouth.line(".").await;
            }
        }
    }

    async fn around(&self, a: &Rows, b: &Rows, all: &[Change], around: usize, names: &(String, String), unified: bool) {
        // With a blank in it the name ends at a tab.
        let end = |n: &str| if n.contains(' ') { "\t" } else { "" };
        let signs = if unified { ["---", "+++"] } else { ["***", "---"] };
        self.mouth.line(&format!("{} {}{}\n{} {}{}", signs[0], names.0, end(&names.0), signs[1], names.1, end(&names.1))).await;
        let mut rest = all;
        while let Some(first) = rest.first() {
            // Those that are near each other stand together.
            let n = 1 + rest.windows(2).take_while(|w| w[1].0 - (w[0].0 + w[0].1) <= 2 * around).count();
            let (some, behind) = rest.split_at(n);
            rest = behind;
            let last = some[n - 1];
            let from = first.0.min(around);
            let end = (last.0 + last.1).saturating_add(around).min(a.len());
            let (x, y) = (first.0 - from, first.2 - from);
            let (lines, others) = (end - x, end - (last.0 + last.1) + last.2 + last.3 - y);
            if unified {
                let range = |at: usize, n: usize| match n {
                    0 => format!("{at},0"),
                    1 => format!("{}", at + 1),
                    n => format!("{},{n}", at + 1),
                };
                self.mouth.line(&format!("@@ -{} +{} @@", range(x, lines), range(y, others))).await;
                let mut at = x;
                for &(x, gone, y, new) in some {
                    self.lines(" ", a, at, x).await;
                    self.lines("-", a, x, x + gone).await;
                    self.lines("+", b, y, y + new).await;
                    at = x + gone;
                }
                self.lines(" ", a, at, end).await;
                continue;
            }
            // First all as it was, then all as it is; without lines if nothing went, or came.
            self.mouth.line(&format!("***************\n*** {} ****", range(x, lines))).await;
            if some.iter().any(|c| c.1 > 0) {
                let mut at = x;
                for c in some {
                    self.lines("  ", a, at, c.0).await;
                    self.lines(if c.3 > 0 { "! " } else { "- " }, a, c.0, c.0 + c.1).await;
                    at = c.0 + c.1;
                }
                self.lines("  ", a, at, end).await;
            }
            self.mouth.line(&format!("--- {} ----", range(y, others))).await;
            if some.iter().any(|c| c.3 > 0) {
                let mut at = y;
                for c in some {
                    self.lines("  ", b, at, c.2).await;
                    self.lines(if c.1 > 0 { "! " } else { "+ " }, b, c.2, c.2 + c.3).await;
                    at = c.2 + c.3;
                }
                self.lines("  ", b, at, y + others).await;
            }
        }
    }
}

/// Where nothing is, the line before is named.
fn range(from: usize, n: usize) -> String {
    match n {
        0 => format!("{from}"),
        1 => format!("{}", from + 1),
        n => format!("{},{}", from + 1, from + n),
    }
}
