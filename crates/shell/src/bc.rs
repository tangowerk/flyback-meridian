//! `bc`: numbers of any length. Its language is compiled into steps for a small machine, so that long loops let others have their turn.

use crate::{
    more::{Mouth, made},
    streams::Input,
    text,
    work::{Ctx, Out, Res, pause},
};
use alloc::{format, rc::Rc, string::String, vec, vec::Vec};
use core::{cmp::Ordering, future::{Future, poll_fn}, mem::{replace, take}, pin::pin};
use luneo_beam_home::Ink;

/// Nine digits each, the last ones first, without zeros at the end.
type Digits = Vec<u32>;
const BASE: u64 = 1_000_000_000;
/// Digits of a number: two of these are multiplied in less than a millisecond.
const LONGEST: usize = 4000;
/// The same for one that is typed in another base: each of them is multiplied by it.
const LONGEST_TYPED: usize = 1000;
/// Names with elements of arrays, functions inside each other, and steps of a program.
const MOST_NAMES: usize = 10_000;
const DEEPEST: usize = 200;
const MOST_STEPS: usize = 50_000;
/// Work in one turn, by and large in nanoseconds on the Pi.
const AT_ONCE: usize = 300_000;

fn trim(mut n: Digits) -> Digits {
    while n.last() == Some(&0) {
        n.pop();
    }
    n
}

fn compare(a: &[u32], b: &[u32]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}

fn add(a: &[u32], b: &[u32]) -> Digits {
    let (mut out, mut over) = (Vec::with_capacity(a.len().max(b.len()) + 1), 0);
    for i in 0..a.len().max(b.len()) {
        let sum = u64::from(a.get(i).copied().unwrap_or(0)) + u64::from(b.get(i).copied().unwrap_or(0)) + over;
        out.push((sum % BASE) as u32);
        over = sum / BASE;
    }
    if over > 0 {
        out.push(over as u32);
    }
    out
}

/// `a` is the larger one.
fn sub(a: &[u32], b: &[u32]) -> Digits {
    let mut under = 0;
    let digit = |(i, a): (usize, &u32)| {
        let less = u64::from(b.get(i).copied().unwrap_or(0)) + under;
        under = (u64::from(*a) < less) as u64;
        (u64::from(*a) + under * BASE - less) as u32
    };
    trim(a.iter().enumerate().map(digit).collect())
}

fn mul(a: &[u32], b: &[u32]) -> Digits {
    let mut out = vec![0; a.len() + b.len()];
    for (i, x) in a.iter().enumerate() {
        let mut over = 0;
        for (j, y) in b.iter().enumerate() {
            let sum = u64::from(*x) * u64::from(*y) + u64::from(out[i + j]) + over;
            out[i + j] = (sum % BASE) as u32;
            over = sum / BASE;
        }
        out[i + b.len()] = over as u32;
    }
    trim(out)
}

/// By a small one: what comes out, and what is left.
fn div_small(a: &[u32], by: u32) -> (Digits, u32) {
    let (mut out, mut rest) = (vec![0; a.len()], 0);
    for (i, x) in a.iter().enumerate().rev() {
        let now = rest * BASE + u64::from(*x);
        out[i] = (now / u64::from(by)) as u32;
        rest = now % u64::from(by);
    }
    (trim(out), rest as u32)
}

/// Without what is left (Knuth's algorithm D). `b` isn't 0.
fn div(a: &[u32], b: &[u32]) -> Digits {
    if compare(a, b) == Ordering::Less {
        return Vec::new();
    }
    if let [small] = b {
        return div_small(a, *small).0;
    }
    // So that the first digit of `b` is large, and a guess is nearly right.
    let by = (BASE / (u64::from(b[b.len() - 1]) + 1)) as u32;
    let (mut a, b) = (mul(a, &[by]), mul(b, &[by]));
    a.push(0);
    let n = b.len();
    let (first, second) = (u64::from(b[n - 1]), u64::from(b[n - 2]));
    let mut out = vec![0; a.len() - n];
    for i in (0..out.len()).rev() {
        let top = u64::from(a[i + n]) * BASE + u64::from(a[i + n - 1]);
        let (mut guess, mut rest) = (top / first, top % first);
        while rest < BASE && (guess >= BASE || guess * second > rest * BASE + u64::from(a[i + n - 2])) {
            guess -= 1;
            rest += first;
        }
        let (mut over, mut under) = (0, 0);
        for j in 0..=n {
            let part = guess * b.get(j).map_or(0, |b| u64::from(*b)) + over;
            over = part / BASE;
            let less = part % BASE + under;
            under = (u64::from(a[i + j]) < less) as u64;
            a[i + j] = (u64::from(a[i + j]) + under * BASE - less) as u32;
        }
        if under > 0 {
            guess -= 1;
            let mut over = 0;
            for j in 0..=n {
                let sum = u64::from(a[i + j]) + b.get(j).map_or(0, |b| u64::from(*b)) + over;
                a[i + j] = (sum % BASE) as u32;
                over = sum / BASE;
            }
        }
        out[i] = guess as u32;
    }
    trim(out)
}

/// Times ten, so many times.
fn longer(n: &[u32], by: usize) -> Digits {
    if n.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0; by / 9];
    out.extend(mul(n, &[10u32.pow(by as u32 % 9)]));
    out
}

/// The last digits go away.
fn shorter(n: &[u32], by: usize) -> Digits {
    div_small(n.get(by / 9..).unwrap_or(&[]), 10u32.pow(by as u32 % 9)).0
}

fn decimal(n: &[u32]) -> String {
    let mut out = String::new();
    for (i, d) in n.iter().rev().enumerate() {
        out += &if i == 0 { format!("{d}") } else { format!("{d:09}") };
    }
    out
}

/// How many digits.
fn len(n: &[u32]) -> usize {
    n.last().map_or(0, |d| (n.len() - 1) * 9 + d.ilog10() as usize + 1)
}

/// A whole number, and how many of its digits are behind the point.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Num {
    minus: bool,
    digits: Digits,
    scale: usize,
}

impl Num {
    fn new(minus: bool, digits: Digits, scale: usize) -> Self {
        Self { minus: minus && !digits.is_empty(), digits, scale }
    }

    fn small(n: usize) -> Self {
        let n = n as u64;
        Self::new(false, trim(vec![(n % BASE) as u32, (n / BASE % BASE) as u32, (n / BASE / BASE) as u32]), 0)
    }

    fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    /// With so many digits behind the point; others are cut off.
    fn with(&self, scale: usize) -> Self {
        let digits = if scale >= self.scale { longer(&self.digits, scale - self.scale) } else { shorter(&self.digits, self.scale - scale) };
        Self::new(self.minus, digits, scale)
    }

    /// The whole part, if it isn't too large.
    fn whole(&self) -> Option<usize> {
        let n = self.with(0);
        let value = n.digits.iter().rev().try_fold(0u64, |all, d| all.checked_mul(BASE)?.checked_add(u64::from(*d)))?;
        usize::try_from(value).ok().filter(|_| !n.minus)
    }

    fn neg(&self) -> Self {
        Self::new(!self.minus, self.digits.clone(), self.scale)
    }

    fn add(&self, other: &Self) -> Self {
        let scale = self.scale.max(other.scale);
        let (a, b) = (self.with(scale), other.with(scale));
        if a.minus == b.minus {
            return Self::new(a.minus, add(&a.digits, &b.digits), scale);
        }
        match compare(&a.digits, &b.digits) {
            Ordering::Less => Self::new(b.minus, sub(&b.digits, &a.digits), scale),
            _ => Self::new(a.minus, sub(&a.digits, &b.digits), scale),
        }
    }

    /// All digits of it.
    fn times(&self, other: &Self) -> Self {
        Self::new(self.minus != other.minus, mul(&self.digits, &other.digits), self.scale + other.scale)
    }

    fn mul(&self, other: &Self, scale: usize) -> Self {
        let whole = self.times(other);
        whole.with(whole.scale.min(scale.max(self.scale).max(other.scale)))
    }

    fn div(&self, by: &Self, scale: usize) -> Res<Self> {
        if by.is_zero() {
            return Err("divided by 0".into());
        }
        // As if both were whole numbers.
        let up = scale + by.scale;
        let a = if up >= self.scale { longer(&self.digits, up - self.scale) } else { shorter(&self.digits, self.scale - up) };
        Ok(Self::new(self.minus != by.minus, div(&a, &by.digits), scale))
    }

    fn rem(&self, by: &Self, scale: usize) -> Res<Self> {
        let all = self.div(by, scale)?.times(by);
        Ok(self.with(self.scale.max(all.scale)).add(&all.neg()))
    }

    async fn sqrt(&self, scale: usize) -> Res<Self> {
        if self.minus {
            return Err("the root of a negative number".into());
        }
        if self.compare(&Self::small(1)).is_eq() {
            return Ok(Self::small(1));
        }
        let scale = scale.max(self.scale);
        let n = self.with(2 * scale).digits;
        if n.is_empty() {
            return Ok(Self::new(false, n, scale));
        }
        // Newton's way, from above, over whole numbers.
        let mut root = longer(&[1], len(&n).div_ceil(2));
        loop {
            let next = div_small(&add(&root, &div(&n, &root)), 2).0;
            if compare(&next, &root) != Ordering::Less {
                return Ok(Self::new(false, root, scale));
            }
            root = next;
            if n.len() > 50 {
                pause().await;
            }
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        let less = self.add(&other.neg());
        if less.is_zero() { Ordering::Equal } else if less.minus { Ordering::Less } else { Ordering::Greater }
    }

    /// As others write it: `.5`, `-1.50`, in this base.
    async fn text(&self, base: usize) -> String {
        if self.is_zero() {
            return "0".into();
        }
        let mut out = String::from(if self.minus { "-" } else { "" });
        if base == 10 {
            let digits = format!("{:0>1$}", decimal(&self.digits), self.scale);
            let (whole, rest) = digits.split_at(digits.len() - self.scale);
            out += whole;
            if self.scale > 0 {
                out.push('.');
                out += rest;
            }
            return out;
        }
        // Digits above 9 are letters, of large bases each is a number of its own.
        let wide = len(&[base as u32 - 1]);
        let digit = |out: &mut String, n: u32| if base <= 16 { out.extend(char::from_digit(n, 16).map(|c| c.to_ascii_uppercase())) } else { *out += &format!("{}{n:0wide$}", if out.ends_with('.') { "" } else { " " }) };
        // As many of them in one division as there is room for.
        let (mut by, mut some) = (base as u32, 1);
        while let Some(more) = by.checked_mul(base as u32).filter(|m| u64::from(*m) < BASE) {
            (by, some) = (more, some + 1);
        }
        let whole = self.with(0);
        let (mut all, mut left) = (Vec::new(), whole.digits.clone());
        while !left.is_empty() {
            let (rest, mut n) = div_small(&left, by);
            left = rest;
            for _ in 0..some {
                all.push(n % base as u32);
                n /= base as u32;
            }
            if left.len() > 50 && all.len() % (32 * some) == 0 {
                pause().await;
            }
        }
        trim(all).iter().rev().for_each(|n| digit(&mut out, *n));
        if self.scale > 0 {
            out.push('.');
            // As many as say as much as the digits do.
            let mut rest = Self::new(false, self.digits.clone(), self.scale).add(&Self::new(true, whole.digits, 0));
            let (mut said, one) = (vec![1], longer(&[1], self.scale));
            while compare(&said, &one) == Ordering::Less {
                rest.digits = mul(&rest.digits, &[base as u32]);
                let now = rest.with(0);
                digit(&mut out, now.digits.first().copied().unwrap_or(0));
                rest = rest.add(&now.neg());
                said = mul(&said, &[base as u32]);
                if one.len() > 20 && out.len().is_multiple_of(32) {
                    pause().await;
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug)]
enum Op {
    Num(Num),
    /// A name, and whether it is an array: then the place in it is on the stack.
    Load(Rc<str>, bool),
    Store(Rc<str>, bool),
    /// The place in an array stays for `Store`.
    Copy(bool),
    /// The value from before is wanted: `x++`.
    Under(bool),
    Drop,
    /// An expression that stands alone.
    Show,
    Print,
    Say(String),
    Two(char),
    Neg,
    Not,
    Is(&'static str),
    Sqrt,
    Length,
    Scale,
    Jump(usize),
    /// If it is 0.
    Unless(usize),
    Call(Rc<str>, usize),
    Return,
    Quit,
}

struct Function {
    /// The first ones are what it is called with.
    names: Vec<Rc<str>>,
    given: usize,
    code: Rc<[Op]>,
}

/// Who has called, and goes on then.
struct Frame {
    code: Rc<[Op]>,
    at: usize,
    /// What the names of the function were before.
    before: Vec<(Rc<str>, Option<Num>)>,
    stack: usize,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(String),
    Name(Rc<str>),
    Text(String),
    Sign(&'static str),
    Line,
    End,
}

const SIGNS: &[&str] = &["++", "--", "+=", "-=", "*=", "/=", "%=", "^=", "==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "%", "^", "=", "<", ">", "!", "(", ")", "{", "}", "[", "]", ";", ","];

struct Parser<'a> {
    rest: &'a str,
    now: Token,
    /// The base that numbers are typed in.
    base: usize,
    code: Vec<Op>,
    /// Of each loop: jumps out of it, and to its next round.
    loops: Vec<(Vec<usize>, Vec<usize>)>,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, base: usize) -> Res<Self> {
        let mut p = Self { rest: text, now: Token::Line, base, code: Vec::new(), loops: Vec::new() };
        p.step()?;
        Ok(p)
    }

    fn step(&mut self) -> Res<Token> {
        let new = self.token()?;
        Ok(replace(&mut self.now, new))
    }

    fn token(&mut self) -> Res<Token> {
        loop {
            let rest = self.rest.trim_start_matches([' ', '\t', '\r']);
            self.rest = rest;
            if let Some(after) = rest.strip_prefix("/*") {
                self.rest = after.split_once("*/").ok_or("*/ is missing")?.1;
            } else if rest.starts_with('#') {
                self.rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
            } else if let Some(after) = rest.strip_prefix("\\\n") {
                self.rest = after;
            } else {
                break;
            }
        }
        let rest = self.rest;
        let Some(first) = rest.chars().next() else { return Ok(Token::End) };
        let mut take = |n: usize| {
            self.rest = &rest[n..];
            &rest[..n]
        };
        let length = |f: fn(char) -> bool| rest.find(|c| !f(c)).unwrap_or(rest.len());
        Ok(match first {
            '\n' => {
                take(1);
                Token::Line
            }
            '"' => {
                let end = rest[1..].find('"').ok_or("\" is missing")?;
                Token::Text(take(end + 2)[1..=end].into())
            }
            '0'..='9' | 'A'..='F' | '.' => {
                let typed = take(length(|c| matches!(c, '0'..='9' | 'A'..='F' | '.')));
                // What was shown last.
                if typed == "." { Token::Name("last".into()) } else { Token::Number(typed.into()) }
            }
            'a'..='z' => Token::Name(take(length(|c| matches!(c, 'a'..='z' | '0'..='9' | '_'))).into()),
            _ => {
                let sign = SIGNS.iter().find(|s| rest.starts_with(**s)).ok_or_else(|| format!("{first} isn't known"))?;
                take(sign.len());
                Token::Sign(sign)
            }
        })
    }

    fn is(&self, sign: &str) -> bool {
        matches!(&self.now, Token::Sign(s) if *s == sign)
    }

    fn takes(&mut self, sign: &str) -> Res<bool> {
        let there = self.is(sign);
        if there {
            self.step()?;
        }
        Ok(there)
    }

    fn wants(&mut self, sign: &str) -> Res<()> {
        if self.takes(sign)? { Ok(()) } else { Err(self.wrong(&format!("{sign} is missing"))) }
    }

    fn wrong(&self, why: &str) -> String {
        match &self.now {
            Token::End | Token::Line => format!("{why} at the end of a line"),
            Token::Number(n) => format!("{why} before {n}"),
            Token::Name(n) => format!("{why} before {n}"),
            Token::Text(_) => format!("{why} before a text"),
            Token::Sign(s) => format!("{why} before {s}"),
        }
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(&self.now, Token::Name(n) if **n == *word)
    }

    fn push(&mut self, op: Op) -> Res<()> {
        self.code.push(op);
        if self.code.len() > MOST_STEPS { Err("too long a program".into()) } else { Ok(()) }
    }

    /// Whose end isn't known yet.
    fn jump(&mut self, unless: bool) -> Res<usize> {
        self.push(if unless { Op::Unless(0) } else { Op::Jump(0) })?;
        Ok(self.code.len() - 1)
    }

    fn land(&mut self, from: usize, to: usize) {
        if let Op::Jump(at) | Op::Unless(at) = &mut self.code[from] {
            *at = to;
        }
    }

    fn land_here(&mut self, from: usize) {
        self.land(from, self.code.len());
    }

    /// Lines without anything.
    fn gap(&mut self) -> Res<()> {
        while self.now == Token::Line || self.is(";") {
            self.step()?;
        }
        Ok(())
    }

    /// Up to the bracket that closes.
    fn block(&mut self, depth: usize) -> Res<()> {
        self.gap()?;
        while !self.is("}") {
            self.statement(depth + 1)?;
            if !self.is("}") {
                self.ends()?;
            }
            self.gap()?;
        }
        self.step().map(|_| ())
    }

    fn ends(&self) -> Res<()> {
        if matches!(self.now, Token::Line | Token::End) || self.is(";") { Ok(()) } else { Err(self.wrong("an operator or ; is missing")) }
    }

    fn statement(&mut self, depth: usize) -> Res<()> {
        if depth > 50 {
            return Err("too many brackets inside each other".into());
        }
        if self.now == Token::End {
            return Err("} is missing".into());
        }
        if self.takes("{")? {
            return self.block(depth);
        }
        if let Token::Text(text) = &self.now {
            let text = text.clone();
            self.step()?;
            return self.push(Op::Say(text));
        }
        let word: Rc<str> = if let Token::Name(n) = &self.now { n.clone() } else { "".into() };
        match &*word {
            "if" => {
                let over = self.test(depth)?;
                self.inner(depth)?;
                if !self.is_word("else") {
                    self.land_here(over);
                    return Ok(());
                }
                self.step()?;
                let end = self.jump(false)?;
                self.land_here(over);
                self.inner(depth)?;
                self.land_here(end);
                Ok(())
            }
            "while" => {
                let start = self.code.len();
                let over = self.test(depth)?;
                self.round(depth, start)?;
                self.land_here(over);
                Ok(())
            }
            "for" => {
                self.step()?;
                self.wants("(")?;
                self.dropped(";", depth)?;
                self.wants(";")?;
                let test = self.code.len();
                if self.is(";") { self.push(Op::Num(Num::small(1)))? } else { self.expression(depth)? }
                self.wants(";")?;
                let (over, into) = (self.jump(true)?, self.jump(false)?);
                let next = self.code.len();
                self.dropped(")", depth)?;
                self.wants(")")?;
                self.push(Op::Jump(test))?;
                self.land_here(into);
                self.round(depth, next)?;
                self.land_here(over);
                Ok(())
            }
            "break" | "continue" => {
                self.step()?;
                let jump = self.jump(false)?;
                let out = self.loops.last_mut().ok_or_else(|| format!("{word} outside of a loop"))?;
                if &*word == "break" { &mut out.0 } else { &mut out.1 }.push(jump);
                Ok(())
            }
            "return" => {
                self.step()?;
                if self.is("}") || self.ends().is_ok() { self.push(Op::Num(Num::default()))? } else { self.expression(depth)? }
                self.push(Op::Return)
            }
            "quit" | "halt" => {
                self.step()?;
                self.push(Op::Quit)
            }
            "print" => loop {
                self.step()?;
                if let Token::Text(text) = &self.now {
                    let text = crate::tools::joined(crate::tools::unescape(text));
                    self.step()?;
                    self.push(Op::Say(text))?;
                } else {
                    self.expression(depth)?;
                    self.push(Op::Print)?;
                }
                if !self.is(",") {
                    return Ok(());
                }
            },
            _ => {
                self.expression(depth)?;
                // What only gives something a value says nothing.
                let silent = matches!(self.code.last(), Some(Op::Store(..)));
                self.push(if silent { Op::Drop } else { Op::Show })
            }
        }
    }

    /// The word, and what stands in brackets behind it. The jump if it isn't so.
    fn test(&mut self, depth: usize) -> Res<usize> {
        self.step()?;
        self.wants("(")?;
        self.expression(depth)?;
        self.wants(")")?;
        self.jump(true)
    }

    fn dropped(&mut self, end: &str, depth: usize) -> Res<()> {
        if self.is(end) {
            return Ok(());
        }
        self.expression(depth)?;
        self.push(Op::Drop)
    }

    /// It may stand in the next line.
    fn inner(&mut self, depth: usize) -> Res<()> {
        while self.now == Token::Line {
            self.step()?;
        }
        if self.is(";") { Ok(()) } else { self.statement(depth + 1) }
    }

    /// What a loop does, and the way back to `next`.
    fn round(&mut self, depth: usize, next: usize) -> Res<()> {
        self.loops.push(Default::default());
        self.inner(depth)?;
        self.push(Op::Jump(next))?;
        let (breaks, goes_on) = self.loops.pop().unwrap_or_default();
        breaks.into_iter().for_each(|j| self.land_here(j));
        goes_on.into_iter().for_each(|j| self.land(j, next));
        Ok(())
    }

    /// `define f(x, y) { auto z; ... }`
    fn function(&mut self) -> Res<(Rc<str>, Function)> {
        self.step()?;
        let name = self.name()?;
        self.wants("(")?;
        let mut names = Vec::new();
        while !self.takes(")")? {
            names.push(self.name()?);
            if !self.is(")") {
                self.wants(",")?;
            }
        }
        let given = names.len();
        while self.now == Token::Line {
            self.step()?;
        }
        self.wants("{")?;
        self.gap()?;
        while self.is_word("auto") {
            loop {
                self.step()?;
                names.push(self.name()?);
                if !self.is(",") {
                    break;
                }
            }
            self.gap()?;
        }
        self.block(0)?;
        self.push(Op::Num(Num::default()))?;
        self.push(Op::Return)?;
        Ok((name, Function { names, given, code: take(&mut self.code).into() }))
    }

    fn name(&mut self) -> Res<Rc<str>> {
        let Token::Name(name) = &self.now else { return Err(self.wrong("a name is missing")) };
        let name = name.clone();
        self.step()?;
        Ok(name)
    }

    fn expression(&mut self, depth: usize) -> Res<()> {
        self.level(0, depth + 1)
    }

    /// The looser ones have the smaller numbers.
    fn level(&mut self, level: usize, depth: usize) -> Res<()> {
        const LEVELS: [&[&str]; 7] = [&["||"], &["&&"], &[], &["==", "!=", "<=", ">=", "<", ">"], &["+", "-"], &["*", "/", "%"], &["^"]];
        /// The one that a value is given on: looser than `+`, tighter than comparing.
        const NOT: usize = 2;
        const POWER: usize = 6;
        if depth > 60 {
            return Err("too many brackets inside each other".into());
        }
        let Some(signs) = LEVELS.get(level) else { return self.value(depth) };
        if level == NOT && self.takes("!")? {
            self.level(NOT, depth + 1)?;
            return self.push(Op::Not);
        }
        self.level(level + 1, depth)?;
        while let Some(sign) = signs.iter().find(|s| self.is(s)) {
            self.step()?;
            // 2^3^2 is 2^9.
            if level == POWER { self.level(POWER, depth + 1)? } else { self.level(level + 1, depth)? }
            self.push(if level > 3 { Op::Two(char::from(sign.as_bytes()[0])) } else { Op::Is(sign) })?;
        }
        Ok(())
    }

    /// It is an answer now, and no longer something that got a value.
    fn seal(&mut self) -> Res<()> {
        if matches!(self.code.last(), Some(Op::Store(..))) {
            self.push(Op::Copy(false))?;
        }
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Res<()> {
        match self.now.clone() {
            Token::Number(typed) => {
                self.step()?;
                let n = number(&typed, self.base)?;
                self.push(Op::Num(n))
            }
            Token::Sign("(") => {
                self.step()?;
                self.expression(depth)?;
                self.wants(")")?;
                self.seal()
            }
            Token::Sign("-") => {
                self.step()?;
                if depth > 60 {
                    return Err("too many signs before each other".into());
                }
                self.value(depth + 1)?;
                self.push(Op::Neg)
            }
            Token::Sign(sign @ ("++" | "--")) => {
                self.step()?;
                let (name, array) = self.place(depth)?;
                self.push(Op::Copy(array))?;
                self.push(Op::Load(name.clone(), array))?;
                self.push(Op::Num(Num::small(1)))?;
                self.push(Op::Two(char::from(sign.as_bytes()[0])))?;
                self.push(Op::Store(name, array))?;
                self.seal()
            }
            Token::Name(name) => self.named(name, depth),
            _ => Err(self.wrong("a number is missing")),
        }
    }

    /// Something that can have a value. The place in an array is on the stack then.
    fn place(&mut self, depth: usize) -> Res<(Rc<str>, bool)> {
        let name = self.name()?;
        let array = self.takes("[")?;
        if array {
            self.expression(depth)?;
            self.wants("]")?;
        }
        Ok((name, array))
    }

    fn named(&mut self, name: Rc<str>, depth: usize) -> Res<()> {
        const OWN: [&str; 13] = ["if", "else", "while", "for", "break", "continue", "return", "quit", "halt", "print", "define", "auto", "read"];
        if OWN.contains(&&*name) {
            return Err(format!("{name} can't be there"));
        }
        let (place, array) = self.place(depth)?;
        if !array && self.takes("(")? {
            let mut n = 0;
            while !self.takes(")")? {
                self.expression(depth)?;
                n += 1;
                if !self.is(")") {
                    self.wants(",")?;
                }
            }
            return self.push(match (&*name, n) {
                ("sqrt", 1) => Op::Sqrt,
                ("length", 1) => Op::Length,
                ("scale", 1) => Op::Scale,
                _ => Op::Call(name, n),
            });
        }
        let Token::Sign(sign) = self.now else { return self.push(Op::Load(place, array)) };
        let two = Op::Two(char::from(sign.as_bytes()[0]));
        match sign {
            "=" => {
                self.step()?;
                // a = 3 < 5 compares a.
                self.level(4, depth + 1)?;
            }
            "+=" | "-=" | "*=" | "/=" | "%=" | "^=" => {
                self.step()?;
                self.push(Op::Copy(array))?;
                self.push(Op::Load(place.clone(), array))?;
                self.level(4, depth + 1)?;
                self.push(two)?;
            }
            "++" | "--" => {
                self.step()?;
                self.push(Op::Copy(array))?;
                self.push(Op::Load(place.clone(), array))?;
                self.push(Op::Under(array))?;
                self.push(Op::Num(Num::small(1)))?;
                self.push(two)?;
                self.push(Op::Store(place, array))?;
                return self.push(Op::Drop);
            }
            _ => return self.push(Op::Load(place, array)),
        }
        self.push(Op::Store(place, array))
    }
}

/// As it is typed, in this base.
fn number(typed: &str, base: usize) -> Res<Num> {
    if typed.len() > if base == 10 { LONGEST } else { LONGEST_TYPED } || typed.matches('.').count() > 1 {
        return Err(format!("{} isn't a number here", text::short(typed.into(), 20)));
    }
    let (whole, rest) = typed.split_once('.').unwrap_or((typed, ""));
    // A digit alone is what it is, in any base. Else none is larger than the base has them.
    let largest = if typed.len() == 1 { 15 } else { base as u32 - 1 };
    let digit = |c: char| c.to_digit(16).unwrap_or(0).min(largest);
    if base == 10 {
        let digits: Vec<u32> = whole.chars().chain(rest.chars()).map(digit).collect();
        // The first one may be larger than 9.
        let nines = digits.rchunks(9).map(|some| some.iter().fold(0, |n, d| 10 * n + d)).collect();
        return Ok(Num::new(false, trim(nines), rest.len()));
    }
    let base = [base as u32];
    let read = |t: &str| Num::new(false, t.chars().fold(Digits::new(), |n, c| add(&mul(&n, &base), &trim(vec![digit(c)]))), 0);
    let by = Num::new(false, rest.chars().fold(vec![1], |n, _| mul(&n, &base)), 0);
    Ok(read(whole).add(&read(rest).div(&by, rest.len())?))
}

/// What `-l` brings, by the series that others use: the last digits are the same then.
const LIBRARY: &str = "scale = 20
define e(x) {
  auto a, d, f, i, m, n, r, v, z
  if (x < 0) { m = 1; x = -x }
  z = scale; n = 6 + z + .44 * x; scale = scale(x) + 1
  while (x > 1) { f += 1; x /= 2; scale += 1 }
  scale = n; v = 1 + x; a = x; d = 1
  for (i = 2; 1; i++) {
    r = (a *= x) / (d *= i)
    if (r == 0) {
      while (f > 0) { f -= 1; v = v * v }
      scale = z
      if (m) return 1 / v
      return v / 1
    }
    v += r
  }
}
define l(x) {
  auto f, i, m, n, r, v, z
  if (x <= 0) return (1 - 10 ^ scale) / 1
  z = scale; scale = 6 + scale; f = 2
  while (x >= 2) { f *= 2; x = sqrt(x) }
  while (x <= .5) { f *= 2; x = sqrt(x) }
  v = n = (x - 1) / (x + 1); m = n * n
  for (i = 3; 1; i += 2) {
    r = (n *= m) / i
    if (r == 0) { v = f * v; scale = z; return v / 1 }
    v += r
  }
}
define a(x) {
  auto f, i, m, n, q, r, s, v, z
  m = 1
  if (x < 0) { m = -1; x = -x }
  if (x == 1 && scale <= 60) return .785398163397448309615660845819875721049292349843776455243736 / m
  z = scale
  if (x > .2) { scale = z + 5; q = a(.2) }
  scale = z + 3
  while (x > .2) { f += 1; x = (x - .2) / (1 + x * .2) }
  v = n = x; s = -x * x
  for (i = 3; 1; i += 2) {
    r = (n *= s) / i
    if (r == 0) { scale = z; return (f * q + v) / m }
    v += r
  }
}
define s(x) {
  auto i, m, n, r, s, v, z
  z = scale; scale = 1.1 * z + 2; v = a(1)
  if (x < 0) { m = 1; x = -x }
  scale = 0; n = (x / v + 2) / 4; x = x - 4 * n * v
  if (n % 2) x = -x
  scale = z + 2; v = r = x; s = -x * x
  for (i = 3; 1; i += 2) {
    r *= s / (i * (i - 1))
    if (r == 0) { scale = z; if (m) return -v / 1; return v / 1 }
    v += r
  }
}
define c(x) {
  auto v, z
  z = scale; scale = scale * 1.2; v = s(x + a(1) * 2); scale = z
  return v / 1
}
";

struct Machine {
    /// In order.
    names: Vec<((Rc<str>, usize), Num)>,
    functions: Vec<(Rc<str>, Rc<Function>)>,
    stack: Vec<Num>,
    scale: usize,
    ibase: usize,
    obase: usize,
    last: Num,
    worked: usize,
    /// Letters in the line that is being said.
    column: usize,
    over: bool,
}

/// Of a name that isn't an array.
const ALONE: usize = usize::MAX;
/// Letters in a line, then a long number goes on in the next one.
const LINE: usize = 68;

impl Machine {
    async fn new(library: bool) -> Res<Self> {
        let mut machine = Self { names: Vec::new(), functions: Vec::new(), stack: Vec::new(), scale: 0, ibase: 10, obase: 10, last: Num::default(), worked: 0, column: 0, over: false };
        if library {
            machine.run(LIBRARY, &Mouth::default()).await?;
        }
        Ok(machine)
    }

    /// Statement by statement: what one sets counts for the next one.
    async fn run(&mut self, text: &str, mouth: &Mouth) -> Res<()> {
        let mut p = Parser::new(text, self.ibase)?;
        loop {
            p.gap()?;
            if self.over || p.now == Token::End {
                return Ok(());
            }
            if p.is_word("define") {
                let (name, function) = p.function()?;
                self.functions.retain(|f| f.0 != name);
                self.functions.push((name, Rc::new(function)));
                if self.functions.len() > DEEPEST {
                    return Err("too many functions".into());
                }
                continue;
            }
            p.statement(0)?;
            p.ends()?;
            let code = take(&mut p.code).into();
            self.stack.clear();
            self.work(code, mouth).await?;
            p.base = self.ibase;
        }
    }

    fn pop(&mut self) -> Res<Num> {
        self.stack.pop().ok_or_else(|| "a value is missing".into())
    }

    fn place(&mut self, array: bool) -> Res<usize> {
        if !array {
            return Ok(ALONE);
        }
        self.pop()?.whole().filter(|n| *n < 1 << 24).ok_or_else(|| "an array has places from 0 to 16777215".into())
    }

    fn find(&self, name: &str, place: usize) -> Result<usize, usize> {
        self.names.binary_search_by(|n| (&*n.0.0, n.0.1).cmp(&(name, place)))
    }

    /// Its new value, or none any more. Returns the one from before.
    fn put(&mut self, name: Rc<str>, place: usize, value: Option<Num>) -> Option<Num> {
        match (self.find(&name, place), value) {
            (Ok(at), Some(value)) => Some(replace(&mut self.names[at].1, value)),
            (Ok(at), None) => Some(self.names.remove(at).1),
            (Err(at), Some(value)) => {
                self.worked += 10 * (self.names.len() - at);
                self.names.insert(at, ((name, place), value));
                None
            }
            (Err(_), None) => None,
        }
    }

    fn load(&self, name: &Rc<str>, place: usize) -> Num {
        match (&**name, place) {
            ("scale", ALONE) => Num::small(self.scale),
            ("ibase", ALONE) => Num::small(self.ibase),
            ("obase", ALONE) => Num::small(self.obase),
            ("last", ALONE) => self.last.clone(),
            _ => self.find(name, place).map(|at| self.names[at].1.clone()).unwrap_or_default(),
        }
    }

    fn store(&mut self, name: &Rc<str>, place: usize, value: &Num) -> Res<()> {
        let within = |from: usize, to: usize| value.whole().filter(|n| (from..=to).contains(n)).ok_or_else(|| format!("{name} is from {from} to {to}"));
        match (&**name, place) {
            ("scale", ALONE) => self.scale = within(0, LONGEST / 2)?,
            ("ibase", ALONE) => self.ibase = within(2, 16)?,
            ("obase", ALONE) => self.obase = within(2, 10_000)?,
            ("last", ALONE) => self.last = value.clone(),
            _ => {
                self.put(name.clone(), place, Some(value.clone()));
                if self.names.len() > MOST_NAMES {
                    return Err(format!("more than {MOST_NAMES} names"));
                }
            }
        }
        Ok(())
    }

    async fn power(&mut self, a: &Num, b: &Num) -> Res<Num> {
        let b = b.with(0);
        let n = Num { minus: false, ..b.clone() }.whole().ok_or("too large a power")?;
        let scale = if b.minus { self.scale } else { a.scale.saturating_mul(n).min(self.scale.max(a.scale)) };
        let (mut out, mut square, mut left) = (Num::small(1), a.clone(), n);
        // 1 and 0 stay as they are, only the sign changes. 0 has no digits that could become too many, but its places would.
        if n > 0 && (a.is_zero() || a.scale == 0 && a.digits[..] == [1]) {
            left = 2 - n % 2;
        }
        while left > 0 {
            if left % 2 > 0 {
                out = out.times(&square);
                fits(&out)?;
                self.worked += 10 * out.digits.len() * square.digits.len();
                self.pause().await;
            }
            left /= 2;
            if left > 0 {
                square = square.times(&square);
                fits(&square)?;
                self.worked += 10 * square.digits.len() * square.digits.len();
                self.pause().await;
            }
        }
        if b.minus { Num::small(1).div(&out, scale) } else { Ok(out.with(scale)) }
    }

    async fn pause(&mut self) {
        if self.worked > AT_ONCE {
            self.worked = 0;
            pause().await;
        }
    }

    async fn say(&mut self, text: &str, mouth: &Mouth) {
        let mut out = String::new();
        for c in text.chars() {
            if self.column == LINE {
                out += "\\\n";
                self.column = 0;
            }
            out.push(c);
            self.column += 1;
        }
        mouth.say(&out).await;
    }

    async fn work(&mut self, code: Rc<[Op]>, mouth: &Mouth) -> Res<()> {
        let mut frames: Vec<Frame> = Vec::new();
        let (mut code, mut at) = (code, 0);
        while let Some(op) = code.get(at) {
            at += 1;
            self.worked += 200;
            self.pause().await;
            match op {
                Op::Num(n) => self.stack.push(n.clone()),
                Op::Load(name, array) => {
                    let place = self.place(*array)?;
                    self.stack.push(self.load(name, place));
                }
                Op::Store(name, array) => {
                    let value = self.pop()?;
                    let place = self.place(*array)?;
                    self.store(name, place, &value)?;
                    self.stack.push(value);
                }
                Op::Copy(array) => if *array {
                    let place = self.pop()?;
                    self.stack.extend([place.clone(), place]);
                },
                Op::Under(array) => {
                    let value = self.pop()?;
                    let place = if *array { Some(self.pop()?) } else { None };
                    self.stack.push(value.clone());
                    self.stack.extend(place);
                    self.stack.push(value);
                }
                Op::Drop => _ = self.pop()?,
                Op::Show | Op::Print => {
                    let value = self.pop()?;
                    let text = value.text(self.obase).await;
                    self.say(&text, mouth).await;
                    if matches!(op, Op::Show) {
                        mouth.say("\n").await;
                        self.column = 0;
                    }
                    self.last = value;
                }
                Op::Say(text) => {
                    mouth.say(text).await;
                    self.column = text.chars().rev().take_while(|c| *c != '\n').count().min(LINE);
                }
                Op::Two(sign) => {
                    let (b, a) = (self.pop()?, self.pop()?);
                    let scale = self.scale;
                    self.worked += 10 * (a.digits.len() + scale / 9 + 1) * (b.digits.len() + 1);
                    let n = match sign {
                        '+' => a.add(&b),
                        '-' => a.add(&b.neg()),
                        '*' => a.mul(&b, scale),
                        '/' => a.div(&b, scale)?,
                        '%' => a.rem(&b, scale)?,
                        _ => self.power(&a, &b).await?,
                    };
                    fits(&n)?;
                    self.stack.push(n);
                }
                Op::Neg => {
                    let n = self.pop()?.neg();
                    self.stack.push(n);
                }
                Op::Not => {
                    let n = self.pop()?.is_zero();
                    self.stack.push(Num::small(n as usize));
                }
                Op::Is(sign) => {
                    let (b, a) = (self.pop()?, self.pop()?);
                    let order = a.compare(&b);
                    let is = match *sign {
                        "==" => order.is_eq(),
                        "!=" => order.is_ne(),
                        "<" => order.is_lt(),
                        ">" => order.is_gt(),
                        "<=" => order.is_le(),
                        ">=" => order.is_ge(),
                        "&&" => !a.is_zero() && !b.is_zero(),
                        _ => !a.is_zero() || !b.is_zero(),
                    };
                    self.stack.push(Num::small(is as usize));
                }
                Op::Sqrt => {
                    let root = self.pop()?.sqrt(self.scale).await?;
                    self.stack.push(root);
                }
                Op::Length => {
                    let a = self.pop()?;
                    self.stack.push(Num::small(len(&a.digits).max(a.scale).max(1)));
                }
                Op::Scale => {
                    let a = self.pop()?;
                    self.stack.push(Num::small(a.scale));
                }
                Op::Jump(to) => at = *to,
                Op::Unless(to) => if self.pop()?.is_zero() {
                    at = *to;
                },
                Op::Call(name, n) => {
                    let lacks = || if matches!(&**name, "e" | "l" | "s" | "c" | "a") { format!("{name}() is only there with -l") } else { format!("there is no function {name}") };
                    let f = self.functions.iter().find(|f| f.0 == *name).map(|f| f.1.clone()).ok_or_else(lacks)?;
                    if f.given != *n {
                        return Err(format!("{name} is called with {}", text::count(f.given, "value")));
                    }
                    if frames.len() == DEEPEST {
                        return Err("too many functions inside each other".into());
                    }
                    let mut given = self.stack.split_off(self.stack.len().saturating_sub(*n)).into_iter();
                    let mut before = Vec::new();
                    for name in &f.names {
                        before.push((name.clone(), self.put(name.clone(), ALONE, Some(given.next().unwrap_or_default()))));
                    }
                    frames.push(Frame { code: replace(&mut code, f.code.clone()), at: take(&mut at), before, stack: self.stack.len() });
                }
                Op::Return => {
                    let value = self.pop()?;
                    let frame = frames.pop().ok_or("return outside of a function")?;
                    for (name, value) in frame.before.into_iter().rev() {
                        self.put(name, ALONE, value);
                    }
                    self.stack.truncate(frame.stack);
                    self.stack.push(value);
                    (code, at) = (frame.code, frame.at);
                }
                Op::Quit => {
                    self.over = true;
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

fn fits(n: &Num) -> Res<()> {
    if n.digits.len() > LONGEST / 9 { Err(format!("a number with more than {LONGEST} digits")) } else { Ok(()) }
}

/// Larger programs are none.
const LARGEST: usize = 256 << 10;

/// What comes out of files and the pipe.
pub fn bc(input: Input, library: bool) -> Input {
    made(move |mouth| async move {
        let (mut input, mut text) = (input, Vec::new());
        while let Some(batch) = input.next().await? {
            text.extend(batch.bytes());
            if text.len() > LARGEST {
                return Err(format!("bc: more than {}", text::size(LARGEST as u64)));
            }
        }
        Machine::new(library).await?.run(&text::decode(&text), &mouth).await
    })
}

/// Whether something is open that the next lines may end.
fn goes_on(text: &str) -> bool {
    let Ok(mut p) = Parser::new(text, 10) else { return text.contains(['"', '*']) };
    let (mut open, mut last) = (0, Token::Line);
    while p.now != Token::End {
        open += p.is("{") as i32 - p.is("}") as i32;
        match p.step() {
            Ok(Token::Line) => (),
            Ok(token) => last = token,
            Err(why) => return why.contains("is missing"),
        }
    }
    open > 0 || text.ends_with("\\\n") || last == Token::Name("else".into())
}

/// Line by line, for a person.
pub async fn talk(ctx: &Ctx, library: bool) -> Res<()> {
    let mut machine = Machine::new(library).await?;
    ctx.out(Out::Lines(vec![text::line(Ink::Dim, "2^64, or scale=10; 1/3. quit ends it.")]));
    while !machine.over {
        let mut text = ctx.ask_line().await + "\n";
        while goes_on(&text) && text.len() < LARGEST {
            text += &ctx.ask_line().await;
            text.push('\n');
        }
        let mouth = Mouth::default();
        let mut going = pin!(machine.run(&text, &mouth));
        let result = poll_fn(|c| {
            let result = going.as_mut().poll(c);
            let lines: Vec<_> = text::decode(&mouth.take()).lines().map(|l| text::line(Ink::Normal, l)).collect();
            if !lines.is_empty() {
                ctx.out(Out::Lines(lines));
            }
            result
        });
        if let Err(why) = result.await {
            ctx.out(Out::Lines(vec![text::line(Ink::Normal, format!("bc: {why}"))]));
        }
    }
    Ok(())
}
