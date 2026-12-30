//! More of what POSIX has for lines: `tac`, `rev`, `paste`, `comm`, `nl`, `fold`, `cmp`, `diff`, `expr` and `xargs`' words.

use crate::{
    calc, path,
    purse::MOST_TEXT,
    regex::{Desk, Regex},
    streams::{Batch, Input, Step, Stream},
    texts::Texts,
    work::{Ctx, Found, Res, pause},
};
use alloc::{boxed::Box, collections::VecDeque, format, rc::Rc, string::String, vec, vec::Vec};
use core::{
    cell::RefCell,
    future::{Future, poll_fn},
    mem::take,
    pin::Pin,
    task::Poll,
};

/// Bytes that wait for whoever reads them.
const WAITING: usize = 4096;
/// Lines, and bytes, that are kept.
const MOST_LINES: usize = 10_000;
const MOST_KEPT: usize = 2 << 20;
/// Differences that `diff` looks for: their number counts twice, once for each way to go.
const MOST_CHANGES: usize = 1000;

type Going = Pin<Box<dyn Future<Output = Res<()>>>>;

/// Where a command says its words, that runs as far as somebody takes them.
#[derive(Clone, Default)]
pub struct Mouth(Rc<RefCell<String>>);

impl Mouth {
    pub async fn say(&self, text: &str) {
        poll_fn(|_| if self.0.borrow().len() < WAITING { Poll::Ready(()) } else { Poll::Pending }).await;
        *self.0.borrow_mut() += text;
    }

    pub async fn line(&self, text: &str) {
        self.say(text).await;
        self.0.borrow_mut().push('\n');
    }

    /// What was said since the last time.
    pub fn take(&self) -> String {
        take(&mut *self.0.borrow_mut())
    }
}

struct Made {
    going: Option<Going>,
    mouth: Mouth,
    /// It has waited: the main loop has its turn first.
    waits: bool,
    open: bool,
}

/// A command as one piece of work that says something now and then.
pub fn made<F: Future<Output = Res<()>> + 'static>(work: impl FnOnce(Mouth) -> F) -> Input {
    let mouth = Mouth::default();
    Box::new(Made { going: Some(Box::pin(work(mouth.clone()))), mouth, waits: false, open: false })
}

impl Stream for Made {
    fn next(&mut self) -> Step<'_> {
        Box::pin(poll_fn(|cx| {
            if take(&mut self.waits) {
                return Poll::Pending;
            }
            if let Some(going) = &mut self.going {
                match going.as_mut().poll(cx) {
                    Poll::Pending => self.waits = true,
                    Poll::Ready(result) => {
                        self.going = None;
                        result?;
                    }
                }
            }
            let said = self.mouth.take();
            if !said.is_empty() {
                self.open = !said.ends_with('\n');
                return Poll::Ready(Ok(Some(Batch::Bytes(said.into_bytes()))));
            }
            self.waits = false;
            if self.going.is_none() { Poll::Ready(Ok(None)) } else { Poll::Pending }
        }))
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

/// Lines let others have their turn now and then.
#[derive(Default)]
struct Pace(usize);

impl Pace {
    async fn step(&mut self, work: usize) {
        self.0 += work + 20;
        if self.0 > 20_000 {
            self.0 = 0;
            pause().await;
        }
    }
}

async fn all_lines(input: Input, of: &str) -> Res<Vec<String>> {
    let (mut texts, mut all, mut bytes) = (Texts::on(input), Vec::new(), 0);
    while let Some(line) = texts.next().await? {
        bytes += line.len();
        all.push(line);
        if all.len() > MOST_LINES || bytes > MOST_KEPT {
            return Err(format!("{of}: more than {MOST_LINES} lines or 2M"));
        }
    }
    Ok(all)
}

/// Ten thousand lines at once take milliseconds to give back.
async fn give_back(mut all: Vec<String>) {
    while !all.is_empty() {
        all.truncate(all.len().saturating_sub(1000));
        pause().await;
    }
}

pub fn tac(input: Input) -> Input {
    made(|mouth| async move {
        let mut all = all_lines(input, "tac").await?;
        while let Some(line) = all.pop() {
            mouth.line(&line).await;
        }
        Ok(())
    })
}

pub fn rev(input: Input) -> Input {
    made(|mouth| async move {
        let (mut texts, mut pace) = (Texts::on(input), Pace::default());
        while let Some(line) = texts.next().await? {
            pace.step(line.len()).await;
            mouth.line(&line.chars().rev().collect::<String>()).await;
        }
        Ok(())
    })
}

/// All but so many at the end.
pub fn without_last(input: Input, n: u64) -> Res<Input> {
    let n = usize::try_from(n).ok().filter(|n| *n <= MOST_LINES).ok_or_else(|| format!("head: at most {MOST_LINES} lines"))?;
    Ok(made(move |mouth| async move {
        let (mut texts, mut pace, mut last) = (Texts::on(input), Pace::default(), VecDeque::new());
        let mut bytes = 0;
        while let Some(line) = texts.next().await? {
            pace.step(line.len()).await;
            bytes += line.len();
            last.push_back(line);
            if last.len() > n && let Some(line) = last.pop_front() {
                bytes -= line.len();
                mouth.line(&line).await;
            }
            if bytes > MOST_KEPT {
                return Err("head: that is too much text".into());
            }
        }
        Ok(())
    }))
}

/// `filled`: lines with nothing in them have no number.
pub fn numbered(input: Input, filled: bool) -> Input {
    made(move |mouth| async move {
        let (mut texts, mut pace, mut n) = (Texts::on(input), Pace::default(), 0);
        while let Some(line) = texts.next().await? {
            pace.step(line.len()).await;
            if filled && line.is_empty() {
                mouth.line("       ").await;
            } else {
                n += 1;
                mouth.line(&format!("{n:6}\t{line}")).await;
            }
        }
        Ok(())
    })
}

pub fn fold(input: Input, width: usize, words: bool) -> Input {
    made(move |mouth| async move {
        let (mut texts, mut pace) = (Texts::on(input), Pace::default());
        while let Some(line) = texts.next().await? {
            pace.step(line.len() * 2).await;
            let chars: Vec<char> = line.chars().collect();
            let mut rest = &chars[..];
            while rest.len() > width {
                let blank = rest[..width].iter().rposition(|c| c.is_whitespace()).filter(|_| words);
                let (front, behind) = rest.split_at(blank.map_or(width, |i| i + 1));
                mouth.line(&front.iter().collect::<String>()).await;
                rest = behind;
            }
            mouth.line(&rest.iter().collect::<String>()).await;
        }
        Ok(())
    })
}

/// `by`: the letters between them, one after the other. `serial`: each file becomes one line.
pub fn paste(inputs: Vec<Input>, by: Vec<char>, serial: bool) -> Input {
    made(move |mouth| async move {
        let mut all: Vec<Option<Texts>> = inputs.into_iter().map(|i| Some(Texts::on(i))).collect();
        let sign = |i: usize| by.get(i % by.len().max(1)).map_or(String::new(), |c| String::from(*c));
        let mut pace = Pace::default();
        if serial {
            for texts in all.iter_mut().flatten() {
                let mut i = 0;
                while let Some(line) = texts.next().await? {
                    pace.step(line.len()).await;
                    if i > 0 {
                        mouth.say(&sign(i - 1)).await;
                    }
                    mouth.say(&line).await;
                    i += 1;
                }
                mouth.line("").await;
            }
            return Ok(());
        }
        loop {
            let mut row = String::new();
            for (i, slot) in all.iter_mut().enumerate() {
                if i > 0 {
                    row += &sign(i - 1);
                }
                let line = if let Some(texts) = slot { texts.next().await? } else { None };
                match line {
                    Some(line) => row += &line,
                    None => *slot = None,
                }
            }
            if all.iter().all(Option::is_none) {
                return Ok(());
            }
            pace.step(row.len()).await;
            mouth.line(&row).await;
        }
    })
}

/// Lines only in the first one, only in the second one, in both; `without`: columns to leave out.
pub fn comm(a: Input, b: Input, without: [bool; 3]) -> Input {
    made(move |mouth| async move {
        let (mut a, mut b, mut pace) = (Texts::on(a), Texts::on(b), Pace::default());
        let (mut x, mut y) = (a.next().await?, b.next().await?);
        loop {
            let (column, line) = match (&x, &y) {
                (None, None) => return Ok(()),
                (Some(l), Some(r)) if l == r => {
                    y = b.next().await?;
                    (2, core::mem::replace(&mut x, a.next().await?))
                }
                (Some(l), Some(r)) if l > r => (1, core::mem::replace(&mut y, b.next().await?)),
                (None, _) => (1, core::mem::replace(&mut y, b.next().await?)),
                _ => (0, core::mem::replace(&mut x, a.next().await?)),
            };
            let line = line.unwrap_or_default();
            pace.step(line.len()).await;
            if !without[column] {
                let tabs = (0..column).filter(|c| !without[*c]).count();
                mouth.line(&format!("{}{line}", "\t".repeat(tabs))).await;
            }
        }
    })
}

/// `Some`: the first byte that differs and its line; or where the shorter one ends.
pub async fn cmp(ctx: &Ctx, a: &str, b: &str) -> Res<Option<(u64, u64, bool)>> {
    const PIECE: usize = 4096;
    let (mut at, mut line) = (0, 1);
    loop {
        let (x, y) = (ctx.read(a, at, PIECE).await?, ctx.read(b, at, PIECE).await?);
        let same = x.iter().zip(&y).take_while(|(x, y)| x == y).count();
        line += x[..same].iter().filter(|b| **b == b'\n').count() as u64;
        at += same as u64;
        if same < x.len().min(y.len()) {
            return Ok(Some((at + 1, line, false)));
        }
        if x.is_empty() && y.is_empty() {
            return Ok(None);
        }
        // Files may come in pieces of any size, only an empty one is the end.
        if same == 0 {
            return Ok(Some((at, line, true)));
        }
    }
}

/// Lines that go, and that come: from, how many, in the first and in the second.
type Change = (usize, usize, usize, usize);

/// The shortest way from one to the other (Myers). It gives up if they have little in common.
async fn changes(a: &[String], b: &[String]) -> Option<Vec<Change>> {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let end = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (p, q) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    if p.is_empty() && q.is_empty() {
        return Some(Vec::new());
    }
    let (n, m) = (p.len() as isize, q.len() as isize);
    let most = (p.len() + q.len()).min(MOST_CHANGES);
    let mid = most as isize + 1;
    let mut v = vec![0isize; 2 * most + 3];
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut pace = Pace::default();
    let mut found = None;
    'all: for d in 0..=most as isize {
        trace.push(v[(mid - d - 1) as usize..=(mid + d + 1) as usize].to_vec());
        for k in (-d..=d).step_by(2) {
            let i = (mid + k) as usize;
            let mut x = if k == -d || k != d && v[i - 1] < v[i + 1] { v[i + 1] } else { v[i - 1] + 1 };
            let before = x;
            while x < n && x - k < m && x - k >= 0 && p[x as usize] == q[(x - k) as usize] {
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

/// `names`: for `-u`; without them as POSIX has it at first.
pub fn diff(ctx: &Ctx, a: Input, b: Input, names: Option<(String, String)>) -> Input {
    let ctx = ctx.clone();
    made(move |mouth| async move {
        let (a, b) = (all_lines(a, "diff").await?, all_lines(b, "diff").await?);
        let all = match changes(&a, &b).await {
            Some(all) => all,
            // Hardly a line is the same.
            None => vec![(0, a.len(), 0, b.len())],
        };
        if all.is_empty() {
            return Ok(());
        }
        ctx.code(1);
        let Some((first, second)) = names else {
            for (x, gone, y, new) in all {
                // Where nothing is, the line before is named.
                let range = |from: usize, n: usize| match n {
                    0 => format!("{from}"),
                    1 => format!("{}", from + 1),
                    n => format!("{},{}", from + 1, from + n),
                };
                let kind = if gone == 0 { 'a' } else if new == 0 { 'd' } else { 'c' };
                mouth.line(&format!("{}{kind}{}", range(x, gone), range(y, new))).await;
                for line in &a[x..x + gone] {
                    mouth.line(&format!("< {line}")).await;
                }
                if kind == 'c' {
                    mouth.line("---").await;
                }
                for line in &b[y..y + new] {
                    mouth.line(&format!("> {line}")).await;
                }
            }
            give_back(a).await;
            give_back(b).await;
            return Ok(());
        };
        const AROUND: usize = 3;
        mouth.line(&format!("--- {first}\n+++ {second}")).await;
        let mut rest = &all[..];
        while let Some(first) = rest.first() {
            // Those that are near each other stand together.
            let n = 1 + rest.windows(2).take_while(|w| w[1].0 - (w[0].0 + w[0].1) <= 2 * AROUND).count();
            let (some, behind) = rest.split_at(n);
            rest = behind;
            let last = some[n - 1];
            let from = first.0.min(AROUND);
            let end = (last.0 + last.1 + AROUND).min(a.len());
            let (x, y) = (first.0 - from, first.2 - from);
            let (lines, others) = (end - x, end - (last.0 + last.1) + last.2 + last.3 - y);
            let range = |at: usize, n: usize| match n {
                0 => format!("{at},0"),
                1 => format!("{}", at + 1),
                n => format!("{},{n}", at + 1),
            };
            mouth.line(&format!("@@ -{} +{} @@", range(x, lines), range(y, others))).await;
            let mut at = x;
            for (x, gone, y, new) in some {
                for line in &a[at..*x] {
                    mouth.line(&format!(" {line}")).await;
                }
                for line in &a[*x..x + gone] {
                    mouth.line(&format!("-{line}")).await;
                }
                for line in &b[*y..y + new] {
                    mouth.line(&format!("+{line}")).await;
                }
                at = x + gone;
            }
            for line in &a[at..end] {
                mouth.line(&format!(" {line}")).await;
            }
        }
        give_back(a).await;
        give_back(b).await;
        Ok(())
    })
}

/// Loosest first, as POSIX has them.
const LEVELS: [&[&str]; 6] = [&["|"], &["&"], &["=", "==", ">", ">=", "<", "<=", "!="], &["+", "-"], &["*", "/", "%"], &[":"]];

/// What `expr` says.
pub async fn expr(words: &[&str]) -> Res<String> {
    if words.len() > 200 {
        return Err("expr: too many words".into());
    }
    let mut rest: VecDeque<&str> = words.iter().copied().collect();
    let value = level(&mut rest, 0, 0).await?;
    if rest.is_empty() { Ok(value) } else { Err(format!("expr: {} isn't expected", rest[0])) }
}

fn level<'a>(rest: &'a mut VecDeque<&str>, n: usize, depth: usize) -> Pin<Box<dyn Future<Output = Res<String>> + 'a>> {
    Box::pin(async move {
        let missing = || String::from("expr: a word is missing. * < > ( ) need quotes");
        if depth > 20 {
            return Err("expr: too many ( inside each other".into());
        }
        let Some(signs) = LEVELS.get(n) else {
            let word = rest.pop_front().ok_or_else(missing)?;
            if word == "(" {
                let inner = level(rest, 0, depth + 1).await?;
                return if rest.pop_front() == Some(")") { Ok(inner) } else { Err("expr: ) is missing".into()) };
            }
            // GNU has these words in front.
            if word == "length" && !rest.is_empty() {
                return Ok(format!("{}", level(rest, n, depth + 1).await?.chars().count()));
            }
            if word == "substr" && rest.len() >= 3 {
                let text = level(rest, n, depth + 1).await?;
                let from = calc::value(&level(rest, n, depth + 1).await?).unwrap_or(0);
                let len = calc::value(&level(rest, n, depth + 1).await?).unwrap_or(0);
                return Ok(if from < 1 || len < 1 { String::new() } else { text.chars().skip(from as usize - 1).take(len as usize).collect() });
            }
            return Ok(word.into());
        };
        let mut left = level(rest, n + 1, depth).await?;
        while let Some(sign) = rest.front().copied().filter(|s| signs.contains(s)) {
            rest.pop_front();
            let right = level(rest, n + 1, depth).await?;
            let is_not = |t: &str| t.is_empty() || calc::value(t) == Some(0);
            let numbers = calc::value(&left).filter(|_| !left.is_empty()).zip(calc::value(&right).filter(|_| !right.is_empty()));
            left = match sign {
                "|" => if is_not(&left) { if is_not(&right) { "0".into() } else { right } } else { left },
                "&" => if is_not(&left) || is_not(&right) { "0".into() } else { left },
                ":" => {
                    let (r, text): (_, Vec<char>) = (Regex::new(&format!("^{}", right.trim_start_matches('^')), false, false)?, left.chars().collect());
                    let hit = r.find(&text, 0, &mut Desk::default()).await;
                    match (r.groups, hit) {
                        (0, hit) => format!("{}", hit.map_or(0, |h| h.all().1)),
                        (_, hit) => hit.and_then(|h| h.group(1)).map_or(String::new(), |(a, b)| text[a..b].iter().collect()),
                    }
                }
                "+" | "-" | "*" | "/" | "%" => {
                    let (a, b) = numbers.ok_or("expr: that isn't a number")?;
                    let n = match sign {
                        "+" => a.checked_add(b),
                        "-" => a.checked_sub(b),
                        "*" => a.checked_mul(b),
                        _ if b == 0 => return Err("expr: can't divide by 0".into()),
                        "/" => a.checked_div(b),
                        _ => a.checked_rem(b),
                    };
                    format!("{}", n.ok_or("expr: the number is too large")?)
                }
                sign => {
                    let order = numbers.map_or_else(|| left.cmp(&right), |(a, b)| a.cmp(&b));
                    let yes = match sign {
                        "=" | "==" => order.is_eq(),
                        "!=" => order.is_ne(),
                        "<" => order.is_lt(),
                        "<=" => order.is_le(),
                        ">" => order.is_gt(),
                        _ => order.is_ge(),
                    };
                    format!("{}", yes as u8)
                }
            };
        }
        Ok(left)
    })
}

/// The words that `xargs` finds: entries of a folder are one each, whatever is in their names; text is split, quotes hold together.
pub struct Words {
    input: Input,
    folder: String,
    ready: VecDeque<String>,
    /// A line each.
    lines: bool,
    rest: Vec<u8>,
    ended: bool,
}

impl Words {
    pub fn on(ctx: &Ctx, input: Input, lines: bool) -> Self {
        Self { input, folder: ctx.folder.clone(), ready: VecDeque::new(), lines, rest: Vec::new(), ended: false }
    }

    fn name(&self, f: &Found) -> String {
        // Of another folder the name alone would say nothing.
        if path::same(&path::whole(&self.folder, &f.entry.name), &f.path) { f.entry.name.clone() } else { f.path.clone() }
    }

    fn split(&mut self, line: &str) -> Res<()> {
        if self.lines {
            self.ready.extend(line.split('\0').filter(|l| !l.trim().is_empty()).map(|l| l.trim_start().into()));
            return Ok(());
        }
        let (mut word, mut any, mut quote) = (String::new(), false, None);
        let mut rest = line.chars();
        while let Some(c) = rest.next() {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), c) => word.push(c),
                (None, '"' | '\'') => (quote, any) = (Some(c), true),
                (None, '\\') => word.extend(rest.next()),
                (None, c) if c.is_whitespace() => {
                    if any || !word.is_empty() {
                        self.ready.push_back(take(&mut word));
                    }
                    any = false;
                }
                (None, c) => word.push(c),
            }
        }
        if quote.is_some() {
            return Err("xargs: a quote isn't closed".into());
        }
        if any || !word.is_empty() {
            self.ready.push_back(word);
        }
        Ok(())
    }

    pub async fn next(&mut self) -> Res<Option<String>> {
        while self.ready.is_empty() && !self.ended {
            match self.input.next().await? {
                Some(Batch::Things(things)) => {
                    for t in things {
                        match t {
                            crate::work::Thing::Entry(f) => self.ready.push_back(self.name(&f)),
                            t => self.split(&t.text())?,
                        }
                    }
                }
                Some(Batch::Bytes(bytes)) => {
                    self.rest.extend(bytes);
                    let Some(end) = self.rest.iter().rposition(|b| *b == b'\n') else {
                        if self.rest.len() > MOST_TEXT {
                            return Err("xargs: a line is too long".into());
                        }
                        continue;
                    };
                    let lines: Vec<u8> = self.rest.drain(..=end).collect();
                    for line in crate::text::decode(&lines).lines() {
                        self.split(line)?;
                    }
                }
                None => {
                    self.ended = true;
                    let rest = crate::text::decode(&take(&mut self.rest));
                    self.split(&rest)?;
                }
            }
        }
        Ok(self.ready.pop_front())
    }
}
