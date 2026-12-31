//! `patch`: does what a diff says. A file is read, all hunks find their places in memory, and only then the new one takes the place of the old one.

use crate::{
    diff::{Loose, NO_END, Rows},
    more::{Pace, made},
    parse::Word,
    path,
    safe::Pen,
    streams::{Files, Input},
    table::Flags,
    work::{Ctx, Found, NULL, Res, pause, says},
};
use alloc::{format, string::String, vec, vec::Vec};
use core::cell::RefCell;

/// Lines of a diff, and of a file.
const MOST_LINES: usize = 60_000;
/// Of a file at a time.
const PIECE: usize = 8192;
/// Lines around it that may differ.
const FUZZ: usize = 2;

/// Lines that belong together: from which line on, and each with a blank, `-` or `+`.
#[derive(Default)]
struct Hunk {
    /// Counted from 1; the line before, if there is none in the old text.
    old: i64,
    new: i64,
    lines: Vec<(u8, Vec<u8>)>,
}

impl Hunk {
    fn count(&self, without: u8) -> usize {
        self.lines.iter().filter(|l| l.0 != without).count()
    }

    fn reverse(&mut self) {
        core::mem::swap(&mut self.old, &mut self.new);
        for l in &mut self.lines {
            l.0 = match l.0 {
                b'+' => b'-',
                b'-' => b'+',
                sign => sign,
            };
        }
    }

    /// How many at the beginning and at the end are only there to find the place.
    fn around(&self) -> (usize, usize) {
        let blank = |l: &&(u8, Vec<u8>)| l.0 == b' ';
        (self.lines.iter().take_while(blank).count(), self.lines.iter().rev().take_while(blank).count())
    }
}

/// What is to be done to one file.
#[derive(Default)]
struct Patch {
    /// The old name, the new one, and what stood behind `Index:`.
    names: [Option<String>; 3],
    /// There was no old one, there will be no new one.
    gone: [bool; 2],
    hunks: Vec<Hunk>,
}

/// `1,5` or `1`, and what is behind it.
fn numbers(text: &str) -> Option<(i64, Option<i64>, &str)> {
    let number = |t: &str| {
        let end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
        t[..end].parse::<u32>().ok().map(|n| (i64::from(n), end))
    };
    let (from, end) = number(text)?;
    let rest = &text[end..];
    match rest.strip_prefix(',') {
        Some(more) => number(more).map(|(to, end)| (from, Some(to), &more[end..])),
        None => Some((from, None, rest)),
    }
}

struct Reader {
    rows: Rows,
    at: usize,
    /// The diff has been on a computer whose lines end in two signs.
    dos: bool,
    pace: Pace,
}

impl Reader {
    fn line(&self, i: usize) -> &[u8] {
        if i < self.rows.len() { self.rows.get(i) } else { b"" }
    }

    fn text(&self, i: usize) -> String {
        crate::text::decode(self.line(i).trim_ascii_end())
    }

    fn starts(&self, i: usize, with: &str) -> bool {
        self.line(i).starts_with(with.as_bytes())
    }

    fn wrong(&self) -> String {
        let line: String = self.text(self.at).chars().take(40).collect();
        if self.at < self.rows.len() { format!("patch: line {} of the diff isn't as it should be: {line}", self.at + 1) } else { "patch: the diff ends too early".into() }
    }

    /// The line without the signs in front.
    fn part(&self, signs: usize) -> Vec<u8> {
        let mut line = self.line(self.at).get(signs..).unwrap_or(b"\n").to_vec();
        if self.dos && line.ends_with(b"\r\n") {
            line.truncate(line.len() - 2);
            line.push(b'\n');
        }
        line
    }

    /// The line before has no end.
    fn no_end(&mut self, lines: &mut [(u8, Vec<u8>)]) {
        if self.starts(self.at, "\\") {
            self.at += 1;
            if let Some(last) = lines.last_mut() {
                last.1.pop_if(|b| *b == b'\n');
            }
        }
    }

    /// The next file, and what is told of others on the way there.
    async fn next(&mut self, said: &Said) -> Res<Option<Patch>> {
        let mut patch = Patch::default();
        while self.at < self.rows.len() {
            self.pace.step(20).await;
            let at = self.at;
            for (word, name) in [("--- ", 0), ("+++ ", 1), ("*** ", 0), ("Index: ", 2)] {
                // In a diff with all lines twice the new one has the sign that the old one has elsewhere.
                let name = if word == "--- " && at > 0 && self.starts(at - 1, "*** ") { 1 } else { name };
                if self.starts(at, word) {
                    let text = self.text(at);
                    let named = text.get(word.len()..).unwrap_or_default();
                    let (file, time) = named.split_once('\t').unwrap_or((named, ""));
                    self.dos = self.line(at).ends_with(b"\r\n");
                    if name < 2 {
                        // At the beginning of time: there was none.
                        patch.gone[name] = file == NULL || time.starts_with("1970-01-01") || time.starts_with("1969-12-31");
                    }
                    patch.names[name] = Some(file.trim().trim_matches('"').into()).filter(|n| n != NULL);
                }
            }
            for word in ["Binary files ", "GIT binary patch", "rename to "] {
                if self.starts(at, word) {
                    let what = if word == "rename to " { "the new name of a file" } else { "a file that isn't text" };
                    said.line(&format!("Line {}: {what} is left out: {}", at + 1, self.text(at)));
                }
            }
            if self.starts(at, "diff ") {
                patch = Patch { names: [None, None, patch.names[2].take()], ..Patch::default() };
            }
            if self.starts(at, "@@ -") {
                while self.starts(self.at, "@@ -") {
                    let hunk = self.unified().await?;
                    patch.hunks.push(hunk);
                }
                return Ok(Some(patch));
            }
            if self.starts(at, "***************") && self.starts(at + 1, "*** ") {
                while self.starts(self.at, "***************") {
                    let hunk = self.twice().await?;
                    patch.hunks.push(hunk);
                }
                return Ok(Some(patch));
            }
            while let Some(hunk) = self.normal().await? {
                patch.hunks.push(hunk);
            }
            if !patch.hunks.is_empty() {
                return Ok(Some(patch));
            }
            self.at += 1;
        }
        Ok(None)
    }

    async fn unified(&mut self) -> Res<Hunk> {
        let text = self.text(self.at);
        let ranges = || {
            let (old, lines, rest) = numbers(text.strip_prefix("@@ -")?)?;
            let (new, others, rest) = numbers(rest.strip_prefix(" +")?)?;
            rest.starts_with(" @@").then_some((old, lines.unwrap_or(1), new, others.unwrap_or(1)))
        };
        let (old, mut gone, new, mut come) = ranges().ok_or_else(|| self.wrong())?;
        let mut lines = Vec::new();
        self.at += 1;
        while gone > 0 || come > 0 {
            let sign = match self.line(self.at).first() {
                // Whatever sent it has cut off the blanks at the end.
                Some(b' ' | b'\n' | b'\r') => b' ',
                Some(sign @ (b'-' | b'+')) => *sign,
                Some(b'\\') if !lines.is_empty() => {
                    self.no_end(&mut lines);
                    continue;
                }
                _ => return Err(self.wrong()),
            };
            gone -= (sign != b'+') as i64;
            come -= (sign != b'-') as i64;
            if gone < 0 || come < 0 {
                return Err(self.wrong());
            }
            let part = self.part(1);
            self.pace.step(part.len()).await;
            lines.push((sign, part));
            self.at += 1;
        }
        self.no_end(&mut lines);
        Ok(Hunk { old, new, lines })
    }

    /// One half of a hunk that has all twice. `None`: only its first line is there.
    async fn half(&mut self, front: &str, end: &str, sign: u8) -> Res<(i64, Vec<(u8, Vec<u8>)>)> {
        let text = self.text(self.at);
        let range = text.strip_prefix(front).and_then(numbers).filter(|r| r.2.trim_end() == end);
        let (from, to, _) = range.ok_or_else(|| self.wrong())?;
        let most = to.map_or(1, |to| to - from + 1);
        self.at += 1;
        let mut lines = Vec::new();
        while (lines.len() as i64) < most {
            let line = self.line(self.at);
            let sign = match line {
                [b' ', b' ', ..] | b"\n" | b"\r\n" => b' ',
                [s, b' ', ..] if *s == sign || *s == b'!' => sign,
                _ => break,
            };
            let part = self.part(2);
            self.pace.step(part.len()).await;
            lines.push((sign, part));
            self.at += 1;
            self.no_end(&mut lines);
        }
        // Without changes in this half its lines aren't there.
        if !lines.is_empty() && to.is_some() && lines.len() as i64 != most {
            return Err(self.wrong());
        }
        Ok((from, lines))
    }

    async fn twice(&mut self) -> Res<Hunk> {
        self.at += 1;
        let (old, before) = self.half("*** ", " ****", b'-').await?;
        let (new, after) = self.half("--- ", " ----", b'+').await?;
        let lone = before.is_empty() || after.is_empty();
        let (mut before, mut after) = (before.into_iter().peekable(), after.into_iter().peekable());
        let mut lines = Vec::new();
        loop {
            self.pace.step(20).await;
            if let Some(l) = before.next_if(|l| l.0 == b'-').or_else(|| after.next_if(|l| l.0 == b'+')) {
                lines.push(l);
                continue;
            }
            match (before.next(), after.next()) {
                (None, None) => break,
                (Some(x), Some(y)) if x.1 == y.1 => lines.push(x),
                (Some(l), None) | (None, Some(l)) if lone => lines.push(l),
                _ => return Err(self.wrong()),
            }
        }
        Ok(Hunk { old, new, lines })
    }

    /// `5,7c8,9` and what follows it.
    async fn normal(&mut self) -> Res<Option<Hunk>> {
        if !self.line(self.at).first().is_some_and(u8::is_ascii_digit) {
            return Ok(None);
        }
        let text = self.text(self.at);
        let ranges = || {
            let (old, to, rest) = numbers(&text)?;
            let kind = rest.chars().next().filter(|c| "acd".contains(*c))?;
            let (new, until, rest) = numbers(&rest[1..])?;
            let gone = if kind == 'a' { 0 } else { to.unwrap_or(old) - old + 1 };
            let come = if kind == 'd' { 0 } else { until.unwrap_or(new) - new + 1 };
            (rest.is_empty() && gone >= 0 && come >= 0).then_some((old, gone, new, come, kind))
        };
        let Some((old, gone, new, come, kind)) = ranges() else { return Ok(None) };
        if !self.starts(self.at + 1, if kind == 'a' { ">" } else { "<" }) {
            return Ok(None);
        }
        self.at += 1;
        let mut lines = Vec::new();
        for (sign, front, n) in [(b'-', "<", gone), (b'+', ">", come)] {
            if sign == b'+' && kind == 'c' {
                if !self.starts(self.at, "---") {
                    return Err(self.wrong());
                }
                self.at += 1;
            }
            for _ in 0..n {
                if !self.starts(self.at, front) {
                    return Err(self.wrong());
                }
                let part = self.part(2);
                self.pace.step(part.len()).await;
                lines.push((sign, part));
                self.at += 1;
                self.no_end(&mut lines);
            }
        }
        Ok(Some(Hunk { old, new, lines }))
    }
}

/// The old text while its hunks look for their places.
struct Place {
    text: Rows,
    /// What of it counts, with `-l`.
    loose: Option<Rows>,
    /// Lines that had their turn.
    done: i64,
    /// So much later than they should be were the last ones.
    offset: i64,
    pace: Pace,
}

const BLANKS: Loose = Loose { blanks: true, all: false, fold: false };

impl Place {
    /// Whether these lines are there, the first of all from line `at` on, counted from 1.
    async fn fits(&mut self, lines: &[Vec<u8>], at: i64, (from, to): (usize, usize)) -> bool {
        let text = self.loose.as_ref().unwrap_or(&self.text);
        let (mut same, mut n) = (true, 0);
        for (i, line) in lines.iter().enumerate().take(lines.len() - to).skip(from) {
            let Some(row) = usize::try_from(at - 1).ok().map(|a| a + i).filter(|r| *r < text.len()) else {
                same = false;
                break;
            };
            n += line.len();
            if text.get(row) != line {
                same = false;
                break;
            }
        }
        self.pace.step(n).await;
        same
    }

    /// The line where the hunk belongs, near the one it names, if so many of the lines around it may differ.
    async fn find(&mut self, hunk: &Hunk, fuzz: usize) -> Option<(i64, usize, usize)> {
        let lines: Vec<Vec<u8>> = hunk.lines.iter().filter(|l| l.0 != b'+').map(|l| if self.loose.is_some() { BLANKS.of(&l.1) } else { l.1.clone() }).collect();
        let (len, n) = (self.text.len() as i64, lines.len() as i64);
        let guess = hunk.old + self.offset;
        if lines.is_empty() {
            // Behind a line that is there.
            return (self.done..=len).contains(&guess).then_some((guess + 1, 0, 0));
        }
        let (front, behind) = hunk.around();
        let most = front.max(behind);
        // With fewer lines on one side it stands at the beginning, or at the end.
        let (before, after) = ((fuzz + front).checked_sub(most), (fuzz + behind).checked_sub(most));
        let ends = after.is_none();
        let (skip, leave) = (before.unwrap_or(0).min(lines.len()), after.unwrap_or(0));
        let leave = leave.min(lines.len() - skip);
        let last = len - (n - leave as i64) + 1;
        let first = self.done + 1 - skip as i64;
        let only = if before.is_none() && hunk.old <= 1 { Some(1) } else { ends.then_some(len - n + 1) };
        if let Some(at) = only {
            let fits = (first..=last).contains(&at) && (!ends || at == len - n + 1) && self.fits(&lines, at, (skip, leave)).await;
            return fits.then_some((at, skip, leave));
        }
        let near = (guess - last).max(first - guess).max(0);
        for away in near..=(last - guess).max(guess - first) {
            for at in [guess + away, guess - away] {
                if (first..=last).contains(&at) && self.fits(&lines, at, (skip, leave)).await {
                    return Some((at, skip, leave));
                }
            }
        }
        None
    }
}

/// What came out of it.
struct Done {
    text: Vec<u8>,
    failed: Vec<usize>,
    /// Not every hunk stood where it said.
    moved: bool,
    /// It has been done before: nothing was tried.
    twice: bool,
}

/// What there is to say about a file, until all of it is told at once.
#[derive(Default)]
struct Said(RefCell<String>);

impl Said {
    fn line(&self, words: &str) {
        *self.0.borrow_mut() += words;
        self.0.borrow_mut().push('\n');
    }
}

struct Work {
    ctx: Ctx,
    said: Said,
    /// The file that was named.
    file: Option<String>,
    /// Folders in front of names, `None`: only the name counts.
    strip: Option<usize>,
    out: Option<String>,
    fuzz: usize,
    reverse: bool,
    trial: bool,
    quiet: bool,
    keep: bool,
    loose: bool,
    empty: bool,
}

/// `--dry-run` and others that have a letter, too.
pub const LONG: &[(&str, &str)] = &[("--dry-run", "-C"), ("--check", "-C"), ("--reverse", "-R"), ("--strip=", "-p"), ("--input=", "-i")];

/// Words that others have for options with one letter.
pub fn long(words: &mut [Word], known: &[(&str, &str)]) {
    for w in words.iter_mut().filter(|w| !w.quoted) {
        if let Some((name, rest)) = known.iter().find_map(|(long, short)| w.text.strip_prefix(long).map(|rest| (*short, rest))) {
            w.text = format!("{name}{rest}");
        }
    }
}

pub async fn patch(ctx: &Ctx, flags: Flags, words: Vec<Word>, input: Option<Input>) -> Res<Input> {
    let has = |c| flags.iter().any(|f| f.0 == c);
    let value = |c| flags.iter().rfind(|f| f.0 == c).map(|f| f.1.clone());
    let number = |c| value(c).map(|n: String| n.parse::<usize>().map_err(|_| format!("patch: -{c} {n} isn't a number"))).transpose();
    let mut words = words.into_iter().map(|w| w.text);
    let file = words.next();
    let from = value('i').or(words.next()).filter(|n| n != "-");
    if words.next().is_some() {
        return Err(format!("patch: too many words. {}", crate::table::how_to("patch")));
    }
    let input = match (from, input) {
        (Some(name), _) => Files::of(ctx, vec![ctx.find(&ctx.whole(&name)).await?])?,
        (None, Some(input)) => input,
        _ => return Err(format!("patch: which diff? {}", crate::table::how_to("patch"))),
    };
    let mut ctx = ctx.clone();
    if let Some(folder) = value('d') {
        let found = ctx.find(&ctx.whole(&folder)).await?;
        if !found.is_folder() {
            return Err(format!("patch: {folder} isn't a folder"));
        }
        ctx.folder = found.path;
    }
    let (strip, fuzz) = (number('p')?, number('F')?.unwrap_or(FUZZ));
    let (reverse, trial, quiet, keep, loose, empty, out) = (has('R'), has('C'), has('s'), has('b'), has('l'), has('E'), value('o'));
    Ok(made(move |mouth| async move {
        let rows = Rows::read(input, MOST_LINES).await?.ok_or_else(|| format!("patch: a diff of more than {MOST_LINES} lines or 2M"))?;
        let mut reader = Reader { rows, at: 0, dos: false, pace: Pace::default() };
        let work = Work { ctx, said: Said::default(), file, strip, out, fuzz, reverse, trial, quiet, keep, loose, empty };
        let mut any = false;
        while let Some(patch) = reader.next(&work.said).await? {
            any = true;
            let done = work.one(patch).await;
            mouth.say(&work.said.0.take()).await;
            done?;
        }
        mouth.say(&work.said.0.take()).await;
        if any { Ok(()) } else { Err("patch: that isn't a diff".into()) }
    }))
}

/// As a line shows it.
fn quoted(name: &str) -> String {
    if name.contains(' ') { format!("'{name}'") } else { name.into() }
}

/// Without so many folders in front, or without all of them.
fn stripped(name: &str, n: Option<usize>) -> Option<&str> {
    let rest = match n {
        None => path::name(name),
        Some(0) => name,
        Some(n) => name.match_indices('/').nth(n - 1).map(|(i, _)| name[i..].trim_start_matches('/'))?,
    };
    // It comes from somebody else: it has no business outside of this folder.
    let good = !rest.is_empty() && !rest.starts_with(['/', '~']) && rest.split('/').all(|p| p != "..");
    good.then_some(rest)
}

impl Work {
    fn say(&self, words: String) {
        if !self.quiet {
            self.said.line(&words);
        }
    }

    /// The file that is meant, as it is named, and the file if it is there.
    async fn meant(&self, patch: &Patch, creates: bool) -> Res<Option<(String, Option<Found>)>> {
        if let Some(name) = &self.file {
            return Ok(Some((name.clone(), self.ctx.look(&self.ctx.whole(name)).await?)));
        }
        let mut best: Option<(String, Found)> = None;
        // That with the fewest folders, then the shortest: `a.txt` and not `a.txt.old`.
        let long = |n: &str| (n.split('/').count(), path::name(n).len(), n.len());
        for name in patch.names.iter().flatten().filter_map(|n| stripped(n, self.strip)) {
            if best.as_ref().is_none_or(|b| long(name) < long(&b.0)) && let Some(f) = self.ctx.look(&self.ctx.whole(name)).await?.filter(|f| !f.is_folder()) {
                best = Some((name.into(), f));
            }
        }
        if let Some((name, found)) = best {
            return Ok(Some((name, Some(found))));
        }
        let new = patch.names[!self.reverse as usize].as_ref().or(patch.names[2].as_ref()).filter(|_| creates);
        Ok(new.and_then(|n| stripped(n, self.strip)).map(|n| (n.into(), None)))
    }

    /// Nobody knows which file it is.
    async fn lost(&self, patch: &Patch) -> Res<()> {
        self.ctx.code(1);
        let Some(name) = patch.names.iter().flatten().next() else {
            self.said.line("The diff doesn't say for which file it is: patch file a.diff");
            return Ok(());
        };
        let mut hint = String::new();
        for n in 0..6 {
            for name in patch.names.iter().flatten().filter_map(|name| stripped(name, Some(n))) {
                if hint.is_empty() && self.ctx.look(&self.ctx.whole(name)).await?.is_some() {
                    hint = format!(". It is there with -p{n}");
                }
            }
        }
        self.said.line(&format!("Can't find the file for {}{hint}", quoted(name)));
        Ok(())
    }

    async fn one(&self, mut patch: Patch) -> Res<()> {
        if self.reverse {
            patch.gone.reverse();
            patch.hunks.iter_mut().for_each(Hunk::reverse);
        }
        let creates = patch.gone[0] || matches!(&patch.hunks[..], [h] if h.old == 0 && h.count(b'+') == 0);
        let deletes = patch.gone[1];
        let Some((name, found)) = self.meant(&patch, creates).await? else { return self.lost(&patch).await };
        if found.is_none() && !creates {
            return self.lost(&Patch { names: [Some(name), None, None], ..patch }).await;
        }
        let from = self.out.as_ref().map_or(quoted(&name), |out| format!("{} (read from {})", quoted(out), quoted(&name)));
        self.say(format!("{} file {from}", if self.trial { "checking" } else { "patching" }));
        let text = match &found {
            Some(f) => Rows::read(Files::of(&self.ctx, vec![f.clone()])?, MOST_LINES).await?.ok_or_else(|| format!("patch: {name}: more than {MOST_LINES} lines or 2M"))?,
            None => Rows::default(),
        };
        let all = patch.hunks.len();
        let (there, done) = if patch.gone[0] && text.len() > 0 {
            self.said.line(&format!("{} is there already, and the diff would make it. Left as it is.", quoted(&name)));
            (text, Done { text: Vec::new(), failed: (0..all).collect(), moved: false, twice: true })
        } else {
            self.apply(text, &mut patch.hunks).await
        };
        let failed = done.failed.len();
        let target = self.out.clone().unwrap_or_else(|| name.clone());
        if failed > 0 {
            self.ctx.code(1);
            let rejects = if self.trial { String::new() } else { format!(" -- saving rejects to file {}", quoted(&format!("{target}.rej"))) };
            self.said.line(&format!("{failed} out of {all} hunk{} {}{rejects}", if all == 1 { "" } else { "s" }, if done.twice { "ignored" } else { "FAILED" }));
        }
        if self.trial {
            return Ok(());
        }
        if failed < all {
            let path = self.ctx.whole(&target);
            // The way back, if not all was as it should be.
            if found.is_some() && self.out.is_none() && (self.keep || done.moved || failed > 0) {
                self.store(&format!("{path}.orig"), there.bytes()).await?;
            }
            if done.text.is_empty() && (deletes || self.empty) && self.out.is_none() {
                self.ctx.remove(&path).await?;
            } else {
                if deletes {
                    self.ctx.code(1);
                    self.said.line(&format!("{} stays: there is more in it than the diff takes away", quoted(&name)));
                }
                if found.is_none() {
                    self.folders(&path).await?;
                }
                self.store(&path, &done.text).await?;
            }
        }
        if failed > 0 {
            let title = |i: usize| patch.names[i].as_deref().unwrap_or(&name);
            let mut text = format!("--- {}\n+++ {}\n", title(0), title(1)).into_bytes();
            for hunk in done.failed.iter().filter_map(|i| patch.hunks.get(*i)) {
                text.extend(format!("@@ -{},{} +{},{} @@\n", hunk.old, hunk.count(b'+'), hunk.new, hunk.count(b'-')).bytes());
                for (sign, line) in &hunk.lines {
                    text.push(*sign);
                    text.extend(line);
                    if line.last() != Some(&b'\n') {
                        text.extend(format!("\n{NO_END}\n").bytes());
                    }
                }
                pause().await;
            }
            self.store(&self.ctx.whole(&format!("{target}.rej")), &text).await?;
        }
        Ok(())
    }

    async fn apply(&self, text: Rows, hunks: &mut [Hunk]) -> (Rows, Done) {
        let loose = if self.loose { Some(text.loosely(BLANKS).await) } else { None };
        let mut place = Place { text, loose, done: 0, offset: 0, pace: Pace::default() };
        let mut done = Done { text: Vec::new(), failed: Vec::new(), moved: false, twice: false };
        // Lines that came until now, without those that went.
        let mut more = 0;
        for i in 0..hunks.len() {
            let (front, behind) = hunks[i].around();
            let mut found = None;
            for fuzz in 0..=self.fuzz.min(front.max(behind)) {
                found = place.find(&hunks[i], fuzz).await.map(|f| (f, fuzz));
                if found.is_some() {
                    break;
                }
                if i == 0 && fuzz == 0 && hunks[0].count(b'-') > 0 {
                    hunks[0].reverse();
                    done.twice = place.find(&hunks[0], 0).await.is_some();
                    hunks[0].reverse();
                }
                if done.twice {
                    self.said.line(if self.reverse { "That isn't in there: nothing to take back." } else { "That is in there already. patch -R takes it back." });
                    done.failed = (0..hunks.len()).collect();
                    return (place.text, done);
                }
            }
            let hunk = &hunks[i];
            // Of an empty one the line before is named.
            let named = hunk.old + (hunk.count(b'+') == 0) as i64;
            let Some(((at, skip, leave), fuzz)) = found else {
                self.said.line(&format!("Hunk #{} FAILED at {}.", i + 1, named + more));
                done.failed.push(i);
                continue;
            };
            place.offset = at - named;
            if fuzz > 0 || place.offset != 0 {
                let mut words = format!("Hunk #{} succeeded at {}", i + 1, at + more);
                if fuzz > 0 {
                    words += &format!(" with fuzz {fuzz}");
                }
                if place.offset != 0 {
                    words += &format!(" (offset {} line{})", place.offset, if place.offset == 1 { "" } else { "s" });
                }
                self.say(words + ".");
                done.moved = true;
            }
            more += hunk.count(b'-') as i64 - hunk.count(b'+') as i64;
            // Lines that weren't compared belong to the text around it.
            let mut row = at + skip as i64;
            self.copy(&mut place, &mut done.text, row).await;
            let lines = &hunk.lines[skip..hunk.lines.len() - leave];
            for (sign, line) in lines {
                place.pace.step(line.len()).await;
                if *sign == b'+' {
                    add(&mut done.text, line);
                    continue;
                }
                row += 1;
                if *sign == b' ' {
                    self.copy(&mut place, &mut done.text, row).await;
                }
                place.done = row - 1;
            }
        }
        let end = place.text.len() as i64 + 1;
        self.copy(&mut place, &mut done.text, end).await;
        (place.text, done)
    }

    /// Lines of the old text up to this one.
    async fn copy(&self, place: &mut Place, to: &mut Vec<u8>, until: i64) {
        while place.done + 1 < until {
            let line = place.text.get(place.done as usize);
            add(to, line);
            place.done += 1;
            place.pace.step(line.len() / 8).await;
        }
    }

    async fn folders(&self, path: &str) -> Res<()> {
        for (i, _) in path.match_indices('/').skip(1) {
            if self.ctx.look(&path[..i]).await?.is_none() {
                self.ctx.make_folder(&path[..i]).await.map_err(|f| says(&path[..i], &f))?;
            }
        }
        Ok(())
    }

    async fn store(&self, path: &str, text: &[u8]) -> Res<()> {
        let there = self.ctx.look(path).await?;
        let mut pen = Pen::on(&self.ctx, path, there.is_some(), PIECE).await;
        let done = async {
            for piece in text.chunks(PIECE) {
                pen.add(piece).await?;
            }
            pen.finish().await
        };
        let done = done.await;
        if done.is_err() {
            pen.give_up().await;
        }
        done
    }
}

/// A line behind others: one without an end gets it now.
fn add(to: &mut Vec<u8>, line: &[u8]) {
    if to.last().is_some_and(|b| *b != b'\n') {
        to.push(b'\n');
    }
    to.extend_from_slice(line);
}
