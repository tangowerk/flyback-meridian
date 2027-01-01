//! What stands for something else in a word: `$name`, `$(command)`, `$((1 + 2))`, `*.d64`.

use crate::{
    calc::{self, Names},
    parse,
    path,
    purse::{Args, EACH, Held, MOST_TEXT},
    script::{Env, State, capture},
    syntax::{Assign, How, Piece, Word, is_name},
    text,
    work::{Res, pause},
};
use alloc::{boxed::Box, collections::BTreeMap, format, rc::Rc, string::String, vec, vec::Vec};
use core::{cell::RefCell, future::Future, mem::take, pin::Pin};

/// A letter, and whether it was in quotes.
pub type Letter = (char, bool);

const MOST_WORDS: usize = 10_000;
/// Letters of `$(( ))`.
const LONGEST_MATH: usize = 10_000;
/// Letters that are compared in one turn.
const AT_ONCE: usize = 50_000;

/// Words that are being made.
struct Fields {
    done: Vec<Field>,
    now: Field,
    /// What it is split at; `None`: it stays one.
    split: Option<String>,
    held: Held,
    /// Letters so far.
    len: usize,
}

#[derive(Default)]
struct Field {
    letters: Vec<Letter>,
    /// Counts even if there is nothing in it.
    quoted: bool,
}

impl Fields {
    fn new(env: &Env, split: Option<String>) -> Res<Self> {
        let held = env.state.borrow().purse.take(0)?;
        Ok(Self { done: Vec::new(), now: Field::default(), split, held, len: 0 })
    }

    fn room(&mut self, text: &str) -> Res<()> {
        self.len += text.len();
        if self.len > MOST_TEXT {
            return Err(format!("too much text at once: {} is the most", text::size(MOST_TEXT as u64)));
        }
        self.held.more(text.len() * size_of::<Letter>())
    }

    fn push(&mut self, text: &str, quoted: bool) -> Res<()> {
        self.room(text)?;
        self.now.quoted |= quoted;
        self.now.letters.extend(text.chars().map(|c| (c, quoted)));
        Ok(())
    }

    fn end(&mut self) -> Res<()> {
        if self.done.len() == MOST_WORDS {
            return Err(format!("more than {MOST_WORDS} words"));
        }
        self.held.more(EACH)?;
        self.done.push(take(&mut self.now));
        Ok(())
    }

    fn next(&mut self) -> Res<()> {
        if self.now.quoted || !self.now.letters.is_empty() { self.end() } else { Ok(()) }
    }

    fn value(&mut self, value: &str, quoted: bool) -> Res<()> {
        let Some(at) = self.split.clone().filter(|_| !quoted) else { return self.push(value, quoted) };
        self.room(value)?;
        for c in value.chars() {
            if !at.contains(c) {
                self.now.letters.push((c, false));
            } else if c.is_whitespace() {
                self.next()?;
            } else {
                // Two of them have an empty word between them.
                self.end()?;
            }
        }
        Ok(())
    }

    fn all(&mut self, args: &[String], quoted: bool) -> Res<()> {
        for (i, a) in args.iter().enumerate() {
            if i > 0 && self.split.is_some() {
                self.end()?;
            } else if i > 0 {
                self.push(" ", quoted)?;
            }
            self.value(a, quoted)?;
        }
        Ok(())
    }
}

type Work<'a> = Pin<Box<dyn Future<Output = Res<()>> + 'a>>;

fn pieces<'a>(env: &'a Env, word: &'a Word, within: bool, out: &'a mut Fields) -> Work<'a> {
    Box::pin(async move {
        for piece in word {
            match piece {
                Piece::Text { text, quoted } => out.push(text, *quoted || within)?,
                Piece::Run { list, quoted } => {
                    let text = capture(env, list.clone()).await?;
                    out.value(&text, *quoted || within)?;
                }
                Piece::Math { word, quoted } => {
                    let text = one(env, word).await?;
                    out.value(&format!("{}", math(env, &text).await?), *quoted || within)?;
                }
                Piece::Value { name, how, quoted } => value(env, name, how, *quoted || within, out).await?,
            }
        }
        Ok(())
    })
}

async fn value(env: &Env, name: &str, how: &How, quoted: bool, out: &mut Fields) -> Res<()> {
    if name == "@" && matches!(how, How::Plain) {
        let args: Args = env.state.borrow().args.clone();
        // Nothing at all is no word, not an empty one.
        return out.all(args.list(), quoted);
    }
    let known = find(env, name).await;
    if known.is_none() && matches!(how, How::Plain | How::Length) && env.state.borrow().strict {
        env.state.borrow_mut().fatal = true;
        return Err(format!("{name}: has no value"));
    }
    match how {
        How::Plain => out.value(&known.unwrap_or_default(), quoted)?,
        How::Length => {
            let n = if matches!(name, "@" | "*") { env.state.borrow().args.list().len() } else { known.map_or(0, |v| v.chars().count()) };
            out.push(&format!("{n}"), quoted)?;
        }
        How::Else(sign, empty, word) => {
            let there = known.filter(|v| !(*empty && v.is_empty()));
            match (sign, there) {
                ('+', Some(_)) | ('-', None) => pieces(env, word, quoted, out).await?,
                ('+', None) => (),
                ('=', None) => {
                    let new = one(env, word).await?;
                    env.state.borrow_mut().set(name, new.clone())?;
                    out.value(&new, quoted)?;
                }
                (_, Some(v)) => out.value(&v, quoted)?,
                (_, None) => {
                    let why = one(env, word).await?;
                    env.state.borrow_mut().fatal = true;
                    return Err(format!("{name}: {}", if why.is_empty() { "has no value" } else { &why }));
                }
            }
        }
        How::Cut { end, longest, pattern } => {
            let pattern = letters(env, pattern).await?;
            let text: Vec<char> = known.unwrap_or_default().chars().collect();
            let n = text.len();
            let fits = |cut: &usize| if *end { matches(&pattern, &text[n - cut..], false) } else { matches(&pattern, &text[..*cut], false) };
            let (mut cut, mut looked) = (0, 0);
            for i in 0..=n {
                let i = if *longest { n - i } else { i };
                if fits(&i) {
                    cut = i;
                    break;
                }
                looked += i;
                if looked > AT_ONCE {
                    looked = 0;
                    pause().await;
                }
            }
            let left: String = if *end { &text[..n - cut] } else { &text[cut..] }.iter().collect();
            out.value(&left, quoted)?;
        }
        How::Swap { place, pattern, with } => {
            let (pattern, with) = (letters(env, pattern).await?, one(env, with).await?);
            let text: Vec<char> = known.unwrap_or_default().chars().collect();
            let (n, mut new, mut at, mut looked) = (text.len(), String::new(), 0, 0);
            'all: while at < n && !pattern.is_empty() {
                // The longest one that begins here.
                let ends = if *place == '%' { n..n + 1 } else { at + 1..n + 1 };
                for end in ends.rev() {
                    looked += end - at;
                    if looked > AT_ONCE {
                        looked = 0;
                        pause().await;
                    }
                    if matches(&pattern, &text[at..end], false) {
                        new += &with;
                        if new.len() > MOST_TEXT {
                            return Err(format!("{name}: that is too much text"));
                        }
                        at = end;
                        if *place != '/' {
                            break 'all;
                        }
                        continue 'all;
                    }
                }
                if *place == '#' {
                    break;
                }
                new.push(text[at]);
                at += 1;
            }
            new.extend(&text[at..]);
            out.value(&new, quoted)?;
        }
        How::Part { from, len } => {
            let text: Vec<char> = known.unwrap_or_default().chars().collect();
            let n = text.len() as i64;
            let from = one(env, from).await?;
            let from = math(env, &from).await?;
            // Less than 0 counts from the end.
            let from = if from < 0 { n.saturating_add(from) } else { from };
            let end = match len {
                None => n,
                Some(len) => {
                    let len = one(env, len).await?;
                    let len = math(env, &len).await?;
                    if len < 0 { n.saturating_add(len) } else { from.saturating_add(len) }
                }
            };
            let part = if from < 0 { "".into() } else { text.iter().take(end.max(0) as usize).skip(from as usize).collect::<String>() };
            out.value(&part, quoted)?;
        }
        How::Letters { large, all } => {
            let mut new = String::new();
            for (i, c) in known.unwrap_or_default().chars().enumerate() {
                match (i == 0 || *all, large) {
                    (true, true) => new.extend(c.to_uppercase()),
                    (true, false) => new.extend(c.to_lowercase()),
                    _ => new.push(c),
                }
            }
            out.value(&new, quoted)?;
        }
    }
    Ok(())
}

/// `$d020` is an address if nobody has given it a value.
fn is_address(name: &str) -> bool {
    name.len() == 4 && name.chars().all(|c| c.is_ascii_hexdigit()) && name.contains(|c: char| c.is_ascii_digit())
}

/// Names that have a value from the start, for scripts that ask.
pub const FIXED: &[(&str, &str)] = &[("HOME", path::HOME), ("PPID", "1"), ("SHELL", "/bin/sh"), ("TERM", "dumb"), ("USER", "flyback")];

/// The value of a name.
pub async fn find(env: &Env, name: &str) -> Option<String> {
    // `${!x}`
    let other = name.strip_prefix('!').filter(|n| !n.is_empty()).map(|n| env.state.borrow().vars.get(n).map(|v| v.it.clone()));
    let other = match other {
        Some(value) => Some(value.filter(|n| !n.starts_with('!'))?),
        None => None,
    };
    let name = other.as_deref().unwrap_or(name);
    let (folder, setting) = {
        let mut s = env.state.borrow_mut();
        if let Ok(n) = name.parse::<usize>() {
            return if n == 0 { Some(s.name.clone()) } else { s.args.list().get(n - 1).cloned() };
        }
        match name {
            "#" => return Some(format!("{}", s.args.list().len())),
            "?" => return Some(format!("{}", s.status)),
            "@" => return Some(s.args.list().join(" ")),
            // The first letter of IFS stands between them.
            "*" => {
                let between = s.vars.get("IFS").map_or(" ".into(), |v| v.it.chars().take(1).collect::<String>());
                return Some(s.args.list().join(&between));
            }
            "$" => return Some("1".into()),
            "!" => return Some(String::new()),
            "-" => return Some(s.flags()),
            "_" => return Some(s.last.clone()),
            "RANDOM" => return Some(format!("{}", s.random())),
            "LINENO" => return Some(format!("{}", s.line)),
            "SECONDS" => return Some(format!("{}", env.now().saturating_sub(s.begun) / 1_000_000)),
            _ => (),
        }
        if let Some(v) = s.vars.get(name) {
            return Some(v.it.clone());
        }
        (s.folder.clone(), s.settings.iter().copied().find(|x| *x == name))
    };
    match name {
        "PWD" => Some(folder),
        "COLUMNS" => Some(format!("{}", env.columns)),
        _ if let Some(known) = FIXED.iter().find(|f| f.0 == name) => Some(known.1.into()),
        _ => match setting {
            Some(name) => env.ctx().now(move |w| w.setting(name)).await.map(|s| format!("{}", s.value)),
            None => is_address(name).then(|| format!("${name}")),
        },
    }
}

struct Known {
    state: Rc<RefCell<State>>,
    more: BTreeMap<String, String>,
    failed: Res<()>,
}

impl Names for Known {
    fn get(&self, name: &str) -> Option<String> {
        self.state.borrow().vars.get(name).map(|v| &v.it).or_else(|| self.more.get(name)).cloned()
    }

    fn set(&mut self, name: &str, value: String) {
        let set = self.state.borrow_mut().set(name, value);
        self.failed = core::mem::replace(&mut self.failed, Ok(())).and(set);
    }
}

pub async fn math(env: &Env, text: &str) -> Res<i64> {
    if text.len() > LONGEST_MATH {
        return Err("$((: that is too long".into());
    }
    let mut more = BTreeMap::new();
    for name in calc::names(text) {
        if let Some(v) = find(env, &name).await {
            // No number is as long.
            more.insert(name, v.chars().take(100).collect());
        }
    }
    let mut known = Known { state: env.state.clone(), more, failed: Ok(()) };
    let n = calc::calc(text, &mut known)?;
    known.failed.map(|()| n)
}

/// Of one word that stays one, with what was in quotes.
pub async fn letters(env: &Env, word: &Word) -> Res<Vec<Letter>> {
    let mut out = Fields::new(env, None)?;
    pieces(env, word, false, &mut out).await?;
    env.state.borrow_mut().worked(out.len);
    home(&mut out.now.letters);
    Ok(out.now.letters)
}

/// The same as text.
pub async fn one(env: &Env, word: &Word) -> Res<String> {
    Ok(letters(env, word).await?.into_iter().map(|l| l.0).collect())
}

fn home(letters: &mut Vec<Letter>) {
    if letters.first() == Some(&('~', false)) && letters.get(1).is_none_or(|l| l.0 == '/') {
        letters.splice(..1, path::HOME.chars().map(|c| (c, true)));
    }
}

fn is_pattern(letters: &[Letter]) -> bool {
    // Without its end it is only a [, as the command of that name.
    let closed = || letters.iter().skip_while(|l| **l != ('[', false)).any(|l| *l == (']', false));
    letters.iter().any(|(c, quoted)| !quoted && (matches!(c, '*' | '?') || *c == '[' && closed()))
}

/// Words for a command. `finds`: it looks for files by itself, and tells if there are none.
pub async fn words(env: &Env, all: &[Word], finds: impl Fn(&str) -> bool) -> Res<(Vec<parse::Word>, Held)> {
    let mut words: Vec<parse::Word> = Vec::new();
    let (mut patterns, mut len) = (false, 0);
    let mut held = env.state.borrow().purse.take(0)?;
    for word in all {
        // Alone it is no word if there are none, although it is in quotes.
        if let [Piece::Text { text, quoted: true }, Piece::Value { name, how: How::Plain, quoted: true }] = &word[..]
            && text.is_empty() && name == "@" && env.state.borrow().args.list().is_empty()
        {
            continue;
        }
        let split = env.state.borrow().vars.get("IFS").map_or(" \t\n".into(), |v| v.it.clone());
        let mut out = Fields { len, ..Fields::new(env, Some(split))? };
        pieces(env, word, false, &mut out).await?;
        out.next()?;
        len = out.len;
        if words.len() + out.done.len() > MOST_WORDS {
            return Err(format!("more than {MOST_WORDS} words"));
        }
        for mut field in out.done {
            // `-d' '` is an option all the same.
            field.quoted &= field.letters.first() != Some(&('-', false));
            let as_text = |l: &[Letter]| l.iter().map(|l| l.0).collect::<String>();
            let typed = as_text(&field.letters);
            let last = typed.rfind('/').map_or(0, |i| typed[..=i].chars().count());
            if words.len() == 1 {
                patterns = finds(&words[0].text);
            }
            let pattern = is_pattern(&field.letters) && !env.state.borrow().plain;
            let simple = !field.quoted && !is_pattern(&field.letters[..last]) && !typed.contains('[');
            held.more(typed.len() + EACH)?;
            if patterns && (!pattern || simple) {
                words.push(parse::Word { text: typed, quoted: field.quoted || env.state.borrow().plain });
                continue;
            }
            home(&mut field.letters);
            let found = if pattern { glob(env, &field.letters).await? } else { Vec::new() };
            if found.is_empty() {
                words.push(parse::Word { text: as_text(&field.letters), quoted: field.quoted });
            }
            if words.len() + found.len() > MOST_WORDS {
                return Err(format!("{typed}: more than {MOST_WORDS} names"));
            }
            held.more(found.iter().map(|f| f.len() + EACH).sum())?;
            words.extend(found.into_iter().map(|text| parse::Word { text, quoted: true }));
        }
    }
    env.state.borrow_mut().worked(len);
    Ok((words, held))
}

/// Names of files, as they would have been typed, in order.
async fn glob(env: &Env, pattern: &[Letter]) -> Res<Vec<String>> {
    let ctx = env.ctx();
    let mut found = vec![String::new()];
    let mut parts = pattern.split(|l| l.0 == '/').peekable();
    while let Some(part) = parts.next() {
        let slash = if parts.peek().is_some() { "/" } else { "" };
        let name: String = part.iter().map(|l| l.0).collect();
        if !is_pattern(part) {
            let mut there = Vec::new();
            for f in found {
                let next = format!("{f}{name}{slash}");
                // Only what stands behind a pattern has to be looked at.
                if name.is_empty() || !is_pattern(pattern) || ctx.look(&ctx.whole(&next)).await?.is_some() {
                    there.push(next);
                }
            }
            found = there;
            continue;
        }
        let mut next = Vec::new();
        for f in found {
            let folder = ctx.whole(&f);
            if !ctx.look(&folder).await?.is_some_and(|x| x.is_folder()) {
                continue;
            }
            let mut names: Vec<String> = Vec::new();
            for (i, e) in ctx.list(&folder).await?.into_iter().enumerate() {
                if i % 128 == 127 {
                    pause().await;
                }
                let hidden = e.name.starts_with('.') && part[0].0 != '.';
                if !hidden && matches(part, &e.name.chars().collect::<Vec<_>>(), true) {
                    if next.len() + names.len() == MOST_WORDS {
                        return Err(format!("{}: more than {MOST_WORDS} names", pattern.iter().map(|l| l.0).collect::<String>()));
                    }
                    names.push(e.name);
                }
            }
            names.sort_by_cached_key(|n| n.chars().map(path::low).collect::<String>());
            next.extend(names.into_iter().map(|n| format!("{f}{n}{slash}")));
        }
        found = next;
    }
    Ok(found)
}

/// Whether the letter is in the `[a-z]` that begins here, and how long that is.
fn class(p: &[Letter], c: char, fold: bool) -> Option<(bool, usize)> {
    let not = matches!(p.get(1), Some(('!' | '^', false)));
    let first = 1 + not as usize;
    let low = |c| if fold { path::low(c) } else { c };
    let (mut i, mut found) = (first, false);
    loop {
        let at = *p.get(i)?;
        if at == (']', false) && i > first {
            return Some((found != not, i + 1));
        }
        // `[:digit:]`
        if at == ('[', false) && p.get(i + 1) == Some(&(':', false)) && let Some(len) = p[i + 2..].iter().position(|l| l.0 == ':').filter(|n| p.get(i + 3 + n) == Some(&(']', false))) {
            let name: String = p[i + 2..i + 2 + len].iter().map(|l| l.0).collect();
            found |= crate::regex::class(&name)?.iter().any(|(from, to)| (*from..=*to).contains(&c));
            i += len + 4;
            continue;
        }
        let to = p.get(i + 2).filter(|l| p[i + 1] == ('-', false) && **l != (']', false));
        found |= (low(at.0)..=low(to.unwrap_or(&at).0)).contains(&low(c));
        i += if to.is_some() { 3 } else { 1 };
    }
}

/// `*`: anything, `?`: one letter, `[a-z]`: one of these. `fold`: upper and lower case are the same.
pub fn matches(p: &[Letter], t: &[char], fold: bool) -> bool {
    let (mut i, mut k, mut star) = (0, 0, None);
    while k < t.len() {
        let step = match p.get(i) {
            Some(('*', false)) => {
                star = Some((i, k));
                i += 1;
                continue;
            }
            Some(('?', false)) => Some(1),
            Some(('[', false)) => match class(&p[i..], t[k], fold) {
                Some((fits, len)) => fits.then_some(len),
                None => (t[k] == '[').then_some(1),
            },
            Some((c, _)) => (*c == t[k] || fold && path::low(*c) == path::low(t[k])).then_some(1),
            None => None,
        };
        match (step, star) {
            (Some(n), _) => (i, k) = (i + n, k + 1),
            (None, Some((s, from))) => {
                star = Some((s, from + 1));
                (i, k) = (s + 1, from + 1);
            }
            (None, None) => return false,
        }
    }
    p[i..].iter().all(|l| *l == ('*', false))
}

/// Gives a name its value: a setting its new one, everything else is remembered.
pub async fn assign(env: &Env, name: &str, value: String) -> Res<()> {
    debug_assert!(is_name(name));
    // `declare -i`
    let counts = env.state.borrow().numbers.contains(name);
    let value = if counts { format!("{}", math(env, &value).await?) } else { value };
    if name == "SECONDS" && let Ok(n) = value.parse::<u64>() {
        env.state.borrow_mut().begun = env.now().saturating_sub(n.saturating_mul(1_000_000));
        return Ok(());
    }
    let setting = env.state.borrow().settings.iter().copied().find(|s| *s == name);
    match setting {
        Some(name) => crate::commands::change(&env.ctx(), name, &value).await,
        None => {
            let mut s = env.state.borrow_mut();
            // It ends the script, not only this line.
            s.fatal |= s.may_change(name).is_err();
            s.set(name, value)
        }
    }
}

/// `name=word`, or `name+=word`.
pub async fn given(env: &Env, a: &Assign) -> Res<String> {
    let new = one(env, &a.word).await?;
    if a.adds { more(env, &a.name, new).await } else { Ok(new) }
}

/// What `name` is with this behind it, or added to it if it is a number.
pub async fn more(env: &Env, name: &str, new: String) -> Res<String> {
    let mut all = find(env, name).await.unwrap_or_default();
    if env.state.borrow().numbers.contains(name) {
        return Ok(format!("{all}+({new})"));
    }
    if all.len() + new.len() > MOST_TEXT {
        return Err(format!("{name}: too much text for a value"));
    }
    all += &new;
    Ok(all)
}

/// Splits a line for `read`: the last name gets the rest. What is quoted is no border.
pub fn parts(line: &[Letter], at: &str, n: usize) -> Vec<String> {
    let border = |l: &Letter| !l.1 && at.contains(l.0);
    let white = |l: &Letter| border(l) && l.0.is_whitespace();
    let behind = |l: &[Letter]| l.iter().take_while(|l| white(l)).count();
    let text = |l: &[Letter]| l.iter().map(|l| l.0).collect::<String>();
    let mut rest = &line[behind(line)..];
    let mut all = Vec::new();
    while all.len() + 1 < n {
        let Some(i) = rest.iter().position(border) else { break };
        all.push(text(&rest[..i]));
        rest = &rest[i..];
        rest = &rest[behind(rest)..];
        // One sign that isn't a space, with spaces around it, is one border.
        if rest.first().is_some_and(border) {
            rest = &rest[1..];
            rest = &rest[behind(rest)..];
        }
    }
    while let Some((_, front)) = rest.split_last().filter(|(l, _)| white(l)) {
        rest = front;
    }
    // One border at the end belongs to nobody, if nothing else is behind it.
    if let Some((last, front)) = rest.split_last()
        && border(last) && !front.iter().any(border)
    {
        rest = front;
    }
    all.push(text(rest));
    all.resize(n, String::new());
    all
}

/// Seconds as `sleep` has them, in microseconds.
pub fn seconds(typed: &str) -> Option<u64> {
    let (whole, part) = typed.split_once('.').unwrap_or((typed, ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if !digits(whole) || !digits(part) || whole.is_empty() && part.is_empty() {
        return None;
    }
    let part: u64 = format!("{:0<6.6}", part).parse().ok()?;
    let whole = if whole.is_empty() { 0 } else { text::number(whole)? };
    whole.checked_mul(1_000_000)?.checked_add(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fits(p: &str, t: &str) -> bool {
        matches(&p.chars().map(|c| (c, false)).collect::<Vec<_>>(), &t.chars().collect::<Vec<_>>(), false)
    }

    #[test]
    fn patterns() {
        for (p, t) in [("*.d64", "a.b.d64"), ("a?c", "abc"), ("[a-c]x[!0-9]", "bxy"), ("[]a]", "]"), ("[a", "[a"), ("*", ""), ("[a-]", "-"), ("*[0-9]", "ab7")] {
            assert!(fits(p, t), "{p} {t}");
        }
        for (p, t) in [("*.d64", "a.D64"), ("[a-c]", "d"), ("[!a]", "a"), ("a", "ab"), ("?", "")] {
            assert!(!fits(p, t), "{p} {t}");
        }
        assert!(!matches(&[('*', true)], &['a'], false) && matches(&[('*', true)], &['*'], false));
    }

    #[test]
    fn lines_in_parts() {
        let parts = |line: &str, at, n| parts(&line.chars().map(|c| (c, false)).collect::<Vec<_>>(), at, n);
        assert_eq!(parts("  a b  c d ", " \t\n", 3), ["a", "b", "c d"]);
        assert_eq!(parts("a:b::c", ":", 4), ["a", "b", "", "c"]);
        assert_eq!(parts(" a ", "", 1), [" a "]);
        assert_eq!(parts("a", " ", 3), ["a", "", ""]);
        assert_eq!((seconds("0.25"), seconds("2"), seconds(".5"), seconds("x"), seconds("1.2.3")), (Some(250_000), Some(2_000_000), Some(500_000), None, None));
    }
}
