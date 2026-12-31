//! Patterns as `grep`, `sed` and `awk` have them (POSIX, both kinds, and what GNU adds: `\+ \? \| \w \s \b \< \>`).
//! All ways are followed at once, so there is no pattern that takes for ever; the longest hit counts. A pattern can't point back to its own groups.

use crate::{
    path::low,
    work::{Res, pause},
};
use alloc::{boxed::Box, format, string::String, vec, vec::Vec};

/// `\0` to `\9`
pub const GROUPS: usize = 10;
const NONE: u32 = u32::MAX;
/// Steps of a compiled pattern: so many ways there can be for each letter of a text.
const MOST: usize = 1000;
const DEEPEST: usize = 30;
const MOST_TIMES: u32 = 255;
/// Ways in one turn of the main loop.
const AT_ONCE: usize = 6_000;

pub type Range = (char, char);

#[derive(Debug, Clone)]
enum Node {
    Char(char),
    Any,
    Set(Vec<Range>, bool),
    At(Place),
    Group(Box<Node>, usize),
    All(Vec<Node>),
    One(Vec<Node>),
    Times(Box<Node>, u32, Option<u32>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Start,
    End,
    /// `\b`, `\B`, `\<`, `\>`
    Edge,
    NoEdge,
    WordStart,
    WordEnd,
}

#[derive(Debug)]
enum Step {
    Char(char),
    Any,
    Set(Vec<Range>, bool),
    At(Place),
    Save(usize),
    Jump(usize),
    /// The first way is the better one.
    Split(usize, usize),
    Hit,
}

struct Parser<'a> {
    rest: core::iter::Peekable<core::str::Chars<'a>>,
    /// Without `\` in front of `( ) { } | + ?`.
    extended: bool,
    /// `awk` has \ in [ ], too.
    escapes: bool,
    groups: usize,
    depth: usize,
}

#[derive(PartialEq, Clone, Copy, Debug)]
enum Sign {
    Char(char),
    /// `( ) { | + ?`, however they are written, and `*`
    Special(char),
    End,
}

/// `[:alpha:]` and the like.
pub fn class(name: &str) -> Option<&'static [Range]> {
    Some(match name {
        "alpha" => &[('a', 'z'), ('A', 'Z'), ('À', 'Ö'), ('Ø', 'ö'), ('ø', 'ÿ')],
        "digit" => &[('0', '9')],
        "alnum" => &[('a', 'z'), ('A', 'Z'), ('0', '9'), ('À', 'Ö'), ('Ø', 'ö'), ('ø', 'ÿ')],
        "upper" => &[('A', 'Z'), ('À', 'Ö'), ('Ø', 'Þ')],
        "lower" => &[('a', 'z'), ('ß', 'ö'), ('ø', 'ÿ')],
        "space" => &[(' ', ' '), ('\t', '\r')],
        "blank" => &[(' ', ' '), ('\t', '\t')],
        "punct" => &[('!', '/'), (':', '@'), ('[', '`'), ('{', '~')],
        "xdigit" => &[('0', '9'), ('a', 'f'), ('A', 'F')],
        "print" => &[(' ', '~'), ('\u{A0}', '\u{10FFFF}')],
        "graph" => &[('!', '~'), ('\u{A1}', '\u{10FFFF}')],
        "cntrl" => &[('\0', '\x1F'), ('\x7F', '\x7F')],
        _ => return None,
    })
}

const WORD: &[Range] = &[('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_'), ('À', 'Ö'), ('Ø', 'ö'), ('ø', 'ÿ')];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Parser<'_> {
    /// The next sign, which is still there.
    fn peek(&self) -> Sign {
        let mut rest = self.rest.clone();
        match rest.next() {
            None => Sign::End,
            Some('*') => Sign::Special('*'),
            Some(c) if self.extended && "(){|+?".contains(c) => Sign::Special(c),
            Some('\\') if !self.extended => match rest.next() {
                Some(c) if "(){|+?".contains(c) => Sign::Special(c),
                _ => Sign::Char('\\'),
            },
            Some(c) => Sign::Char(c),
        }
    }

    fn take(&mut self) {
        if self.rest.next() == Some('\\') && !self.extended {
            self.rest.next();
        }
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Sign::Special(c);
        if found {
            self.take();
        }
        found
    }

    fn choice(&mut self) -> Res<Node> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err("too many ( inside each other".into());
        }
        let mut all = vec![self.sequence()?];
        while self.eat('|') {
            all.push(self.sequence()?);
        }
        self.depth -= 1;
        Ok(if all.len() == 1 { all.remove(0) } else { Node::One(all) })
    }

    fn sequence(&mut self) -> Res<Node> {
        let mut all: Vec<Node> = Vec::new();
        loop {
            let node = match self.peek() {
                Sign::End | Sign::Special('|') => break,
                // One without a ( is a letter in the new kind.
                Sign::Special(')') if self.depth > 1 || !self.extended => break,
                Sign::Special('(') => {
                    self.take();
                    self.groups += 1;
                    let n = self.groups;
                    let inner = self.choice()?;
                    if !self.eat(')') {
                        return Err("( isn't closed".into());
                    }
                    Node::Group(Box::new(inner), n)
                }
                // Nothing in front of it: a letter.
                Sign::Special(c) if all.is_empty() || matches!(all.last(), Some(Node::At(Place::Start))) => {
                    self.take();
                    Node::Char(c)
                }
                Sign::Special(c) => {
                    let (least, most) = match c {
                        '*' => (0, None),
                        '+' => (1, None),
                        '?' => (0, Some(1)),
                        '{' => match self.times()? {
                            Some(times) => times,
                            None => {
                                all.push(Node::Char('{'));
                                continue;
                            }
                        },
                        _ => {
                            self.take();
                            all.push(Node::Char(c));
                            continue;
                        }
                    };
                    if c != '{' {
                        self.take();
                    }
                    let last = all.pop().unwrap_or(Node::All(Vec::new()));
                    Node::Times(Box::new(last), least, most)
                }
                Sign::Char(_) => self.letter(all.is_empty())?,
            };
            all.push(node);
        }
        Ok(if all.len() == 1 { all.remove(0) } else { Node::All(all) })
    }

    fn number(&mut self) -> Option<u32> {
        let mut n = None;
        while let Some(d) = self.rest.peek().and_then(|c| c.to_digit(10)) {
            n = Some((n.unwrap_or(0) * 10 + d).min(MOST_TIMES + 1));
            self.rest.next();
        }
        n
    }

    /// `{2}`, `{2,}`, `{2,3}`. `None`: it is only a `{`, which is gone then.
    fn times(&mut self) -> Res<Option<(u32, Option<u32>)>> {
        self.take();
        if self.extended && !self.rest.peek().is_some_and(|c| c.is_ascii_digit() || *c == ',') {
            return Ok(None);
        }
        let least = self.number();
        let most = if self.rest.next_if_eq(&',').is_some() { self.number() } else { least };
        let closed = (self.extended || self.rest.next() == Some('\\')) && self.rest.next() == Some('}');
        let least = least.unwrap_or(0);
        if !closed || most.is_some_and(|m| m < least) {
            return Err("{ } isn't like {2} or {2,5}".into());
        }
        if least.max(most.unwrap_or(0)) > MOST_TIMES {
            return Err(format!("{{ }}: {MOST_TIMES} times are the most"));
        }
        Ok(Some((least, most)))
    }

    /// `first`: of its part.
    fn letter(&mut self, first: bool) -> Res<Node> {
        let set = |ranges: &[Range], not| Node::Set(ranges.to_vec(), not);
        Ok(match self.rest.next().unwrap_or('\\') {
            '.' => Node::Any,
            '[' => return self.set(),
            '^' if first || self.extended => Node::At(Place::Start),
            '$' if self.extended || matches!(self.peek(), Sign::End | Sign::Special(')' | '|')) => Node::At(Place::End),
            '\\' => match self.rest.next().ok_or("a \\ stands at the end")? {
                'n' => Node::Char('\n'),
                't' => Node::Char('\t'),
                'r' => Node::Char('\r'),
                'f' => Node::Char('\x0C'),
                'w' => set(WORD, false),
                'W' => set(WORD, true),
                's' => set(class("space").unwrap_or_default(), false),
                'S' => set(class("space").unwrap_or_default(), true),
                'b' => Node::At(Place::Edge),
                'B' => Node::At(Place::NoEdge),
                '<' => Node::At(Place::WordStart),
                '>' => Node::At(Place::WordEnd),
                c @ '1'..='9' => return Err(format!("\\{c}: a pattern can't point back to a group of its own")),
                c => Node::Char(c),
            },
            c => Node::Char(c),
        })
    }

    /// Behind a `[`.
    fn set(&mut self) -> Res<Node> {
        const OPEN: &str = "[ isn't closed";
        let not = self.rest.next_if_eq(&'^').is_some();
        let mut ranges: Vec<Range> = Vec::new();
        let mut first = true;
        loop {
            let c = self.rest.next().ok_or(OPEN)?;
            if c == ']' && !first {
                return Ok(Node::Set(ranges, not));
            }
            first = false;
            if c == '[' && let Some(kind) = self.rest.next_if(|c| ":.=".contains(*c)) {
                let mut name = String::new();
                loop {
                    let c = self.rest.next().ok_or(OPEN)?;
                    if c == kind && self.rest.next_if_eq(&']').is_some() {
                        break;
                    }
                    name.push(c);
                }
                match (kind, name.chars().next()) {
                    (':', _) => ranges.extend(class(&name).ok_or_else(|| format!("[:{name}:] isn't known"))?),
                    (_, Some(c)) => ranges.push((c, c)),
                    _ => (),
                }
                continue;
            }
            // Not in POSIX, but everybody writes them.
            let from = match c {
                '\\' => match self.rest.peek() {
                    Some('n') => self.rest.next().map_or(c, |_| '\n'),
                    Some('t') => self.rest.next().map_or(c, |_| '\t'),
                    Some(_) if self.escapes => self.rest.next().unwrap_or(c),
                    _ => c,
                },
                c => c,
            };
            let mut ahead = self.rest.clone();
            if ahead.next() == Some('-') && ahead.next().is_some_and(|c| c != ']') {
                self.rest.next();
                let to = self.rest.next().ok_or(OPEN)?;
                if to < from {
                    return Err(format!("[{from}-{to}] isn't in order"));
                }
                ranges.push((from, to));
            } else {
                ranges.push((from, from));
            }
        }
    }
}

#[derive(Debug)]
pub struct Regex {
    steps: Vec<Step>,
    /// Large and small letters are the same.
    fold: bool,
    pub groups: usize,
    /// Nothing in it is special.
    plain: Option<Vec<char>>,
}

/// Where the hit and its groups are, in letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit([u32; 2 * GROUPS]);

impl Hit {
    pub fn all(&self) -> (usize, usize) {
        (self.0[0] as usize, self.0[1] as usize)
    }

    pub fn group(&self, n: usize) -> Option<(usize, usize)> {
        let (from, to) = (self.0[2 * n], self.0[2 * n + 1]);
        (from != NONE && to != NONE).then_some((from as usize, to as usize))
    }
}

/// What the search needs, for whoever does it often.
#[derive(Default)]
pub struct Desk {
    now: Vec<(usize, Hit)>,
    next: Vec<(usize, Hit)>,
    /// When a step was reached last.
    seen: Vec<usize>,
    round: usize,
    todo: Vec<Todo>,
    worked: usize,
}

enum Todo {
    Step(usize),
    Back(usize, u32),
}

fn set_has(ranges: &[Range], c: char) -> bool {
    ranges.iter().any(|(from, to)| (*from..=*to).contains(&c))
}

impl Regex {
    pub fn new(pattern: &str, extended: bool, fold: bool) -> Res<Self> {
        Self::made(pattern, extended, fold, false)
    }

    pub fn awk(pattern: &str) -> Res<Self> {
        Self::made(pattern, true, false, true)
    }

    fn made(pattern: &str, extended: bool, fold: bool, escapes: bool) -> Res<Self> {
        let named = |why: String| format!("{pattern}: {why}");
        let mut p = Parser { rest: pattern.chars().peekable(), extended, escapes, groups: 0, depth: 0 };
        let tree = p.choice().map_err(named)?;
        if p.peek() != Sign::End {
            return Err(named(") without (".into()));
        }
        let plain = match &tree {
            Node::Char(c) => Some(vec![*c]),
            Node::All(all) => all.iter().map(|n| if let Node::Char(c) = n { Some(*c) } else { None }).collect(),
            _ => None,
        };
        let mut r = Self { steps: Vec::new(), fold, groups: p.groups, plain: plain.map(|p: Vec<char>| r_fold(p, fold)) };
        r.step(Step::Save(0)).and_then(|()| r.add(&tree)).and_then(|()| r.step(Step::Save(1))).map_err(named)?;
        r.steps.push(Step::Hit);
        Ok(r)
    }

    /// As it stands there.
    pub fn text(text: &str, fold: bool) -> Self {
        Self { steps: Vec::new(), fold, groups: 0, plain: Some(r_fold(text.chars().collect(), fold)) }
    }

    fn step(&mut self, step: Step) -> Res<()> {
        self.steps.push(step);
        if self.steps.len() > MOST { Err("too large for a pattern".into()) } else { Ok(()) }
    }

    fn add(&mut self, node: &Node) -> Res<()> {
        match node {
            Node::Char(c) => self.step(Step::Char(if self.fold { low(*c) } else { *c })),
            Node::Any => self.step(Step::Any),
            Node::Set(ranges, not) => self.step(Step::Set(ranges.clone(), *not)),
            Node::At(place) => self.step(Step::At(*place)),
            Node::Group(inner, n) if *n < GROUPS => {
                self.step(Step::Save(2 * n))?;
                self.add(inner)?;
                self.step(Step::Save(2 * n + 1))
            }
            Node::Group(inner, _) => self.add(inner),
            Node::All(all) => all.iter().try_for_each(|n| self.add(n)),
            Node::One(all) => {
                let mut ends = Vec::new();
                for (i, n) in all.iter().enumerate() {
                    if i + 1 == all.len() {
                        self.add(n)?;
                        break;
                    }
                    let split = self.steps.len();
                    self.step(Step::Hit)?;
                    self.add(n)?;
                    ends.push(self.steps.len());
                    self.step(Step::Hit)?;
                    self.steps[split] = Step::Split(split + 1, self.steps.len());
                }
                let end = self.steps.len();
                ends.into_iter().for_each(|e| self.steps[e] = Step::Jump(end));
                Ok(())
            }
            Node::Times(inner, least, most) => {
                (0..*least).try_for_each(|_| self.add(inner))?;
                let start = self.steps.len();
                match most {
                    None => {
                        self.step(Step::Hit)?;
                        self.add(inner)?;
                        self.step(Step::Jump(start))?;
                        self.steps[start] = Step::Split(start + 1, self.steps.len());
                    }
                    Some(most) => {
                        let mut splits = Vec::new();
                        for _ in *least..*most {
                            splits.push(self.steps.len());
                            self.step(Step::Hit)?;
                            self.add(inner)?;
                        }
                        let end = self.steps.len();
                        splits.into_iter().for_each(|s| self.steps[s] = Step::Split(s + 1, end));
                    }
                }
                Ok(())
            }
        }
    }

    /// The first hit from `from` on, the longest one there.
    pub async fn find(&self, text: &[char], from: usize, desk: &mut Desk) -> Option<Hit> {
        if let Some(plain) = &self.plain {
            return self.find_plain(plain, text, from, desk).await;
        }
        desk.now.clear();
        desk.seen.resize(self.steps.len().max(desk.seen.len()), 0);
        let mut best: Option<Hit> = None;
        for at in from..=text.len() {
            desk.round += 1;
            // Those that began earlier come first, so theirs is each step that several reach.
            let mut now = core::mem::take(&mut desk.now);
            let mut next = core::mem::take(&mut desk.next);
            for (step, hit) in now.drain(..) {
                if best.is_none_or(|b| hit.0[0] <= b.0[0]) {
                    self.follow(step, hit, text, at, desk, &mut next, &mut best);
                }
            }
            if best.is_none() {
                self.follow(0, Hit([NONE; 2 * GROUPS]), text, at, desk, &mut next, &mut best);
            }
            desk.worked += next.len() + 1;
            if desk.worked > AT_ONCE {
                desk.worked = 0;
                pause().await;
            }
            // Only those that take the letter here go on.
            let c = text.get(at).copied();
            next.retain_mut(|(step, _)| {
                let fits = c.is_some_and(|c| self.takes(*step, c));
                *step += 1;
                fits
            });
            (desk.now, desk.next) = (next, now);
            if desk.now.is_empty() && best.is_some() {
                break;
            }
        }
        best
    }

    async fn find_plain(&self, plain: &[char], text: &[char], from: usize, desk: &mut Desk) -> Option<Hit> {
        let same = |t: &[char]| t.iter().zip(plain).all(|(t, p)| t == p || self.fold && low(*t) == *p);
        let end = (text.len() + 1).checked_sub(plain.len())?;
        for at in from..end {
            desk.worked += 1;
            if desk.worked > AT_ONCE {
                desk.worked = 0;
                pause().await;
            }
            if same(&text[at..at + plain.len()]) {
                let mut hit = Hit([NONE; 2 * GROUPS]);
                (hit.0[0], hit.0[1]) = (at as u32, (at + plain.len()) as u32);
                return Some(hit);
            }
        }
        None
    }

    fn takes(&self, step: usize, c: char) -> bool {
        match &self.steps[step] {
            Step::Char(want) => c == *want || self.fold && low(c) == *want,
            Step::Any => true,
            Step::Set(ranges, not) => {
                let has = set_has(ranges, c) || self.fold && (set_has(ranges, low(c)) || c.to_uppercase().next().is_some_and(|u| set_has(ranges, u)));
                has != *not
            }
            _ => false,
        }
    }

    /// All steps that can be reached from here without a letter.
    #[expect(clippy::too_many_arguments)]
    fn follow(&self, step: usize, mut hit: Hit, text: &[char], at: usize, desk: &mut Desk, next: &mut Vec<(usize, Hit)>, best: &mut Option<Hit>) {
        let word = |i: Option<usize>| i.and_then(|i| text.get(i)).is_some_and(|c| is_word(*c));
        desk.todo.push(Todo::Step(step));
        while let Some(todo) = desk.todo.pop() {
            let step = match todo {
                Todo::Step(step) => step,
                Todo::Back(slot, old) => {
                    hit.0[slot] = old;
                    continue;
                }
            };
            if desk.seen[step] == desk.round {
                continue;
            }
            desk.seen[step] = desk.round;
            match &self.steps[step] {
                Step::Jump(to) => desk.todo.push(Todo::Step(*to)),
                Step::Split(first, second) => desk.todo.extend([Todo::Step(*second), Todo::Step(*first)]),
                Step::Save(slot) => {
                    desk.todo.push(Todo::Back(*slot, hit.0[*slot]));
                    hit.0[*slot] = at as u32;
                    desk.todo.push(Todo::Step(step + 1));
                }
                Step::At(place) => {
                    let (before, behind) = (word(at.checked_sub(1)), word(Some(at)));
                    let fits = match place {
                        Place::Start => at == 0,
                        Place::End => at == text.len(),
                        Place::Edge => before != behind,
                        Place::NoEdge => before == behind,
                        Place::WordStart => !before && behind,
                        Place::WordEnd => before && !behind,
                    };
                    if fits {
                        desk.todo.push(Todo::Step(step + 1));
                    }
                }
                Step::Hit => {
                    if best.is_none_or(|b| hit.0[0] < b.0[0] || hit.0[0] == b.0[0] && hit.0[1] > b.0[1]) {
                        *best = Some(hit);
                    }
                }
                _ => next.push((step, hit)),
            }
        }
    }
}

fn r_fold(text: Vec<char>, fold: bool) -> Vec<char> {
    if fold { text.into_iter().map(low).collect() } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    fn now<T>(f: impl Future<Output = T>) -> T {
        let mut f = pin!(f);
        loop {
            if let Poll::Ready(t) = f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
                return t;
            }
        }
    }

    /// The hit, and its groups behind it.
    fn hit(pattern: &str, extended: bool, text: &str) -> Option<String> {
        let r = Regex::new(pattern, extended, false).unwrap_or_else(|why| panic!("{why}"));
        let text: Vec<char> = text.chars().collect();
        let hit = now(r.find(&text, 0, &mut Desk::default()))?;
        let of = |n| hit.group(n).map_or("-".into(), |(a, b)| text[a..b].iter().collect::<String>());
        Some((0..=r.groups.min(9)).map(of).collect::<Vec<_>>().join("|"))
    }

    #[test]
    fn hits() {
        for (pattern, extended, text, want) in [
            ("a.c", false, "xabcabc", Some("abc")), ("^b", false, "ab", None), ("b$", false, "bab", Some("b")), ("a*", false, "baa", Some("")), ("a\\+", false, "baa", Some("aa")), ("a+", false, "a+", Some("a+")),
            ("a+", true, "baa", Some("aa")), ("(a|ab)(c|bcd)?", true, "abcd", Some("abcd|a|bcd")), ("a|ab|abc", true, "abcd", Some("abc")), ("\\(.\\)-\\(.\\)", false, "xa-by", Some("a-b|a|b")),
            ("[[:digit:]]\\{2,3\\}", false, "a1b12345", Some("123")), ("[^a-c]+", true, "abxyc", Some("xy")), ("[]x]", false, "a]", Some("]")), ("[a-]", false, "-", Some("-")), ("x{2}", true, "xxx", Some("xx")), ("x{2,}", true, "xxxx", Some("xxxx")),
            ("a{", true, "a{", Some("a{")), ("*a", false, "b*a", Some("*a")), ("\\bfoo\\b", false, "food foo", Some("foo")), ("\\<b", false, "ab b", Some("b")), ("(a*)*b", true, "aab", Some("aab|aa")), ("(a*)+", true, "b", Some("|")),
            ("()", true, "a", Some("|")), ("a\\.b", false, "axb a.b", Some("a.b")), ("", false, "a", Some("")), ("ä", false, "säge", Some("ä")), ("(^| )b", true, "a b", Some(" b| ")), ("a\\|b", false, "b", Some("b")), ("$x", false, "$x", Some("$x")), ("a^b", false, "a^b", Some("a^b")),
            ("abcd|c", true, "abcd", Some("abcd")), ("(.*)-(.*)", true, "a-b-c", Some("a-b-c|a-b|c")), ("\\w+@\\w+", true, "to me@here now", Some("me@here")),
        ] {
            assert_eq!(hit(pattern, extended, text).as_deref(), want, "{pattern} in {text}");
        }
        assert_eq!(now(Regex::new("[a-c]X", false, true).unwrap().find(&['B', 'x'], 0, &mut Desk::default())).unwrap().all(), (0, 2));
    }

    #[test]
    fn nonsense() {
        for (pattern, extended) in [("(", true), ("\\(", false), ("[a", true), ("a\\{2", false), ("a{3,2}", true), ("a{999}", true), ("(((a{99}){99}){99})", true), ("[z-a]", true), ("\\(a\\)\\1", false), ("a\\", false), ("[[:no:]]", true), ("\\)", false)] {
            assert!(Regex::new(pattern, extended, false).is_err(), "{pattern}");
        }
        assert!(Regex::new(&"(".repeat(5000), true, false).is_err() && Regex::new(&"a".repeat(5000), true, false).is_err());
        // Slow ones elsewhere.
        let text = vec!['a'; 3000];
        assert!(now(Regex::new("(a*)*b", true, false).unwrap().find(&text, 0, &mut Desk::default())).is_none());
        // Whatever stands there.
        let mut seed = 1u32;
        for _ in 0..30_000 {
            let pattern: String = (0..8).map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                char::from(b"ab()[]{}*+?|^$\\.,1-:"[(seed >> 16) as usize % 20])
            }).collect();
            for extended in [false, true] {
                if let Ok(r) = Regex::new(&pattern, extended, false) {
                    now(r.find(&['a', 'b', 'a', '1'], 0, &mut Desk::default()));
                }
            }
        }
    }
}
