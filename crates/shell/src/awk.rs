//! `awk`: a small language for lines with fields. A program is read into a tree, that into simple steps, and those run one after the other,
//! so that the main loop has its turn whatever a program does.

use crate::{
    format::{self, Spec},
    more::{Mouth, made},
    outlet::Outlet,
    purse::{EACH, Kept, MOST_TEXT, Purse},
    regex::{Desk, Regex},
    streams::{Files, Input},
    text,
    texts::Texts,
    tools::{joined, unescape},
    work::{Ctx, Res, pause},
};
use alloc::{boxed::Box, collections::BTreeMap, format, rc::Rc, string::String, vec, vec::Vec};
use core::{cell::RefCell, cmp::Ordering, mem::take};

/// Brackets count three times.
const DEEPEST: usize = 90;
/// `a + b + c ...` in one statement: each makes the tree deeper.
const MOST_LINKS: usize = 300;
/// Functions that call each other.
const MOST_CALLS: usize = 200;
/// Steps in one turn of the main loop.
const AT_ONCE: usize = 400;
/// Values that wait for each other.
const MOST_VALUES: usize = 20_000;
const MOST_FIELDS: usize = 20_000;

// ---- Words ----

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Text(String),
    Pattern(String),
    Name(String),
    /// A name with ( right behind it.
    Call(String),
    Sign(&'static str),
    Line,
    End,
}

const SIGNS: &[&str] = &[
    "**=", "&&", "||", "==", "<=", ">=", "!=", "!~", "++", "--", "+=", "-=", "*=", "/=", "%=", "^=", "**", ">>", "{", "}", "(", ")", "[", "]", ";", ",", "+", "-", "*", "/", "%", "^", "!", "<", ">", "|", "?", ":", "~", "$", "=",
];
const WORDS: &[&str] = &["BEGIN", "END", "function", "func", "if", "else", "while", "for", "do", "break", "continue", "next", "nextfile", "exit", "return", "delete", "in", "getline", "print", "printf"];
const BUILTINS: &[&str] = &["length", "substr", "index", "split", "sub", "gsub", "match", "sprintf", "sin", "cos", "atan2", "exp", "log", "sqrt", "int", "rand", "srand", "tolower", "toupper", "system", "close", "fflush"];

fn tokens(program: &str) -> Res<Vec<(Token, usize)>> {
    let mut all: Vec<(Token, usize)> = Vec::new();
    let (mut rest, mut line) = (program, 1);
    while let Some(c) = rest.chars().next() {
        let at = line;
        let before = all.last().map(|t| &t.0);
        // Behind a value it is a division.
        let divides = match before {
            Some(Token::Number(_) | Token::Text(_) | Token::Pattern(_)) => true,
            Some(Token::Name(n)) => !WORDS.contains(&n.as_str()),
            Some(Token::Sign(s)) => matches!(*s, ")" | "]" | "$" | "++" | "--"),
            _ => false,
        };
        let token = match c {
            '\n' => {
                line += 1;
                rest = &rest[1..];
                Token::Line
            }
            '\\' if rest[1..].trim_start_matches('\r').starts_with('\n') => {
                line += 1;
                rest = &rest[rest.find('\n').map_or(rest.len(), |i| i + 1)..];
                continue;
            }
            c if c.is_whitespace() => {
                rest = &rest[c.len_utf8()..];
                continue;
            }
            '#' => {
                rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
                continue;
            }
            '"' => {
                let mut end = None;
                let mut skip = false;
                for (i, c) in rest.char_indices().skip(1) {
                    match c {
                        _ if skip => skip = false,
                        '\\' => skip = true,
                        '"' => {
                            end = Some(i);
                            break;
                        }
                        '\n' => break,
                        _ => (),
                    }
                }
                let end = end.ok_or_else(|| format!("line {line}: a \" isn't closed"))?;
                let text = joined(unescape(&rest[1..end].replace("\\/", "/")));
                rest = &rest[end + 1..];
                Token::Text(text)
            }
            '/' if !divides => {
                let (mut end, mut skip, mut set) = (None, false, false);
                let mut out = String::new();
                for (i, c) in rest.char_indices().skip(1) {
                    match c {
                        '/' if skip => {
                            out.pop();
                            skip = false;
                        }
                        _ if skip => skip = false,
                        '\\' => skip = true,
                        '[' if !set => set = true,
                        ']' if set && !out.ends_with('[') && !out.ends_with("[^") => set = false,
                        '/' if !set => {
                            end = Some(i);
                            break;
                        }
                        '\n' => break,
                        _ => (),
                    }
                    out.push(c);
                }
                let end = end.ok_or_else(|| format!("line {line}: a / isn't closed"))?;
                rest = &rest[end + 1..];
                Token::Pattern(out)
            }
            c if c.is_ascii_digit() || c == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit()) => {
                if let Some(hex) = rest.strip_prefix("0x") && hex.starts_with(|c: char| c.is_ascii_hexdigit()) {
                    let len = hex.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(hex.len());
                    rest = &hex[len..];
                    Token::Number(u64::from_str_radix(&hex[..len], 16).unwrap_or(u64::MAX) as f64)
                } else {
                    let (n, len) = format::number(rest);
                    rest = &rest[len..];
                    Token::Number(n)
                }
            }
            c if c.is_alphabetic() || c == '_' => {
                let len = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
                let name = String::from(&rest[..len]);
                rest = &rest[len..];
                if rest.starts_with('(') && !WORDS.contains(&name.as_str()) { Token::Call(name) } else { Token::Name(name) }
            }
            c => {
                let sign = SIGNS.iter().find(|s| rest.starts_with(**s)).ok_or_else(|| format!("line {line}: {c} isn't known"))?;
                rest = &rest[sign.len()..];
                Token::Sign(sign)
            }
        };
        all.push((token, at));
    }
    all.push((Token::End, line));
    Ok(all)
}

// ---- The tree ----

type Many = Vec<Expr>;

#[derive(Clone, Debug)]
enum Expr {
    Number(f64),
    Text(String),
    Pattern(usize),
    Var(usize, bool),
    /// An element: the array, and its key.
    At(usize, bool, Many),
    Field(Box<Expr>),
    Set(Box<Expr>, Option<Math>, Box<Expr>),
    /// `++` and `--`; true: behind it.
    Step(Box<Expr>, f64, bool),
    Math(Math, Box<Expr>, Box<Expr>),
    Compare(&'static str, Box<Expr>, Box<Expr>),
    Join(Box<Expr>, Box<Expr>),
    Fits(Box<Expr>, Box<Expr>, bool),
    In(Many, usize, bool),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Minus(Box<Expr>),
    Plus(Box<Expr>),
    Call(String, Many),
    Own(&'static str, Many),
    /// Into what, and out of which file, or if true which command.
    Getline(Option<Box<Expr>>, Option<Box<Expr>>, bool),
    /// `(a, b)`
    List(Many),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Math {
    Add,
    Less,
    Times,
    By,
    Rest,
    Power,
}

#[derive(Debug)]
enum Do {
    Block(Vec<Do>),
    Expr(Expr),
    /// True: `printf`. Behind it `>`, `>>` or `|`, and where to.
    Print(Many, bool, Option<(&'static str, Expr)>),
    If(Expr, Box<Do>, Option<Box<Do>>),
    While(Expr, Box<Do>),
    Until(Box<Do>, Expr),
    For(Option<Box<Do>>, Option<Expr>, Option<Box<Do>>, Box<Do>),
    Each(Expr, usize, bool, Box<Do>),
    Break,
    Continue,
    Next,
    NextFile,
    Exit(Option<Expr>),
    Return(Option<Expr>),
    Delete(usize, bool, Many),
}

#[derive(Debug)]
enum When {
    Begin,
    End,
    Always,
    If(Expr),
    From(Expr, Expr),
}

#[derive(Debug)]
struct Function {
    name: String,
    names: Vec<String>,
    body: Vec<Do>,
}

/// These are known from the start, in this order.
const KNOWN: &[&str] = &["NR", "NF", "FNR", "FS", "OFS", "ORS", "RS", "FILENAME", "SUBSEP", "RSTART", "RLENGTH", "CONVFMT", "OFMT"];
const NR: usize = 0;
const NF: usize = 1;
const FNR: usize = 2;
const FS: usize = 3;
const OFS: usize = 4;
const ORS: usize = 5;
const RS: usize = 6;
const FILENAME: usize = 7;
const SUBSEP: usize = 8;
const RSTART: usize = 9;
const RLENGTH: usize = 10;
const CONVFMT: usize = 11;
const OFMT: usize = 12;

struct Parser {
    all: Vec<(Token, usize)>,
    at: usize,
    depth: usize,
    links: usize,
    globals: Vec<String>,
    /// Of the function that is being read.
    locals: Vec<String>,
    patterns: Vec<Rc<Regex>>,
    /// In `print` a > would be a file.
    print: bool,
    /// In the head of a `for` it isn't the question.
    no_in: bool,
}

type Rule = (When, Vec<Do>);

impl Parser {
    fn peek(&self) -> &Token {
        self.all.get(self.at).map_or(&Token::End, |t| &t.0)
    }

    fn ahead(&self, n: usize) -> &Token {
        self.all.get(self.at + n).map_or(&Token::End, |t| &t.0)
    }

    fn says(&self, what: &str) -> String {
        format!("line {}: {what}", self.all.get(self.at).or(self.all.last()).map_or(1, |t| t.1))
    }

    fn next(&mut self) -> Token {
        let t = self.peek().clone();
        self.at += 1;
        t
    }

    fn eat(&mut self, sign: &str) -> bool {
        let found = matches!(self.peek(), Token::Sign(s) if *s == sign);
        self.at += found as usize;
        found
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let found = matches!(self.peek(), Token::Name(s) if s == word);
        self.at += found as usize;
        found
    }

    fn need(&mut self, sign: &str) -> Res<()> {
        if self.eat(sign) { Ok(()) } else { Err(self.says(&format!("{sign} is missing"))) }
    }

    fn lines(&mut self) {
        while *self.peek() == Token::Line {
            self.at += 1;
        }
    }

    fn ends(&mut self) {
        while matches!(self.peek(), Token::Line | Token::Sign(";")) {
            self.at += 1;
        }
    }

    fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > DEEPEST { Err(self.says("too many things inside each other")) } else { Ok(()) }
    }

    fn link(&mut self) -> Res<()> {
        self.links += 1;
        if self.links > MOST_LINKS { Err(self.says("that is too long for one statement")) } else { Ok(()) }
    }

    fn var(&mut self, name: &str) -> (usize, bool) {
        if let Some(i) = self.locals.iter().position(|l| l == name) {
            return (i, true);
        }
        let i = self.globals.iter().position(|l| l == name).unwrap_or_else(|| {
            self.globals.push(name.into());
            self.globals.len() - 1
        });
        (i, false)
    }

    fn name(&mut self) -> Res<String> {
        match self.next() {
            Token::Name(n) | Token::Call(n) if !WORDS.contains(&n.as_str()) && !BUILTINS.contains(&n.as_str()) => Ok(n),
            _ => {
                self.at -= 1;
                Err(self.says("a name is missing"))
            }
        }
    }

    fn program(&mut self) -> Res<(Vec<Rule>, Vec<Function>)> {
        let (mut rules, mut functions) = (Vec::new(), Vec::new());
        loop {
            self.ends();
            if *self.peek() == Token::End {
                return Ok((rules, functions));
            }
            if self.eat_word("function") || self.eat_word("func") {
                let name = self.name()?;
                self.need("(")?;
                self.locals.clear();
                while !self.eat(")") {
                    let n = self.name()?;
                    self.locals.push(n);
                    self.lines();
                    if !self.eat(",") {
                        self.need(")")?;
                        break;
                    }
                    self.lines();
                }
                self.lines();
                let body = self.block()?;
                functions.push(Function { name, names: take(&mut self.locals), body });
                continue;
            }
            let when = if self.eat_word("BEGIN") {
                When::Begin
            } else if self.eat_word("END") {
                When::End
            } else if matches!(self.peek(), Token::Sign("{")) {
                When::Always
            } else {
                self.links = 0;
                let from = self.expr()?;
                if self.eat(",") {
                    self.lines();
                    When::From(from, self.expr()?)
                } else {
                    When::If(from)
                }
            };
            let body = if matches!(self.peek(), Token::Sign("{")) {
                self.block()?
            } else if matches!(when, When::Begin | When::End) {
                return Err(self.says("{ is missing"));
            } else {
                vec![Do::Print(Vec::new(), false, None)]
            };
            rules.push((when, body));
        }
    }

    fn block(&mut self) -> Res<Vec<Do>> {
        self.need("{")?;
        let mut all = Vec::new();
        loop {
            self.ends();
            if self.eat("}") {
                return Ok(all);
            }
            if *self.peek() == Token::End {
                return Err(self.says("} is missing"));
            }
            all.push(self.statement()?);
        }
    }

    /// A simple one ends with its line, a ; or the }.
    fn over(&mut self) -> Res<()> {
        if matches!(self.peek(), Token::Sign("}") | Token::End) || self.eat(";") {
            return Ok(());
        }
        if *self.peek() == Token::Line {
            self.at += 1;
            return Ok(());
        }
        Err(self.says("something isn't expected here"))
    }

    fn body(&mut self) -> Res<Box<Do>> {
        self.lines();
        if self.eat(";") {
            return Ok(Box::new(Do::Block(Vec::new())));
        }
        Ok(Box::new(self.statement()?))
    }

    fn list(&mut self, end: &str) -> Res<Many> {
        let mut all = Vec::new();
        self.lines();
        if self.eat(end) {
            return Ok(all);
        }
        loop {
            all.push(self.expr()?);
            self.lines();
            if self.eat(end) {
                return Ok(all);
            }
            self.need(",")?;
            self.lines();
        }
    }

    fn statement(&mut self) -> Res<Do> {
        self.deeper()?;
        self.links = 0;
        let done = self.any_statement();
        self.depth -= 1;
        done
    }

    fn condition(&mut self) -> Res<Expr> {
        self.need("(")?;
        self.lines();
        let e = self.expr()?;
        self.lines();
        self.need(")")?;
        Ok(e)
    }

    fn printed(&mut self, printf: bool) -> Res<Do> {
        let mut all = Vec::new();
        self.print = true;
        while !matches!(self.peek(), Token::Line | Token::End | Token::Sign(";" | "}" | ">" | ">>" | "|")) {
            all.push(self.expr()?);
            if !self.eat(",") {
                break;
            }
            self.lines();
        }
        self.print = false;
        if let [Expr::List(inner)] = &mut all[..] {
            all = take(inner);
        }
        if printf && all.is_empty() {
            return Err(self.says("printf: which text?"));
        }
        let to = match *self.peek() {
            Token::Sign(sign @ (">" | ">>" | "|")) => {
                self.at += 1;
                Some((sign, self.join()?))
            }
            _ => None,
        };
        Ok(Do::Print(all, printf, to))
    }

    fn any_statement(&mut self) -> Res<Do> {
        if matches!(self.peek(), Token::Sign("{")) {
            return Ok(Do::Block(self.block()?));
        }
        let word = match self.peek() {
            Token::Name(n) => n.clone(),
            _ => String::new(),
        };
        if WORDS.contains(&word.as_str()) && !matches!(word.as_str(), "getline" | "in") {
            self.at += 1;
        }
        let done = match word.as_str() {
            "if" => {
                let when = self.condition()?;
                let then = self.body()?;
                let here = self.at;
                self.ends();
                if self.eat_word("else") {
                    return Ok(Do::If(when, then, Some(self.body()?)));
                }
                self.at = here;
                return Ok(Do::If(when, then, None));
            }
            "while" => {
                let when = self.condition()?;
                return Ok(Do::While(when, self.body()?));
            }
            "do" => {
                let body = self.body()?;
                self.ends();
                if !self.eat_word("while") {
                    return Err(self.says("do: while is missing"));
                }
                Do::Until(body, self.condition()?)
            }
            "for" => {
                self.need("(")?;
                if let (Token::Name(name), Token::Name(of), Token::Name(array), Token::Sign(")")) = (self.peek().clone(), self.ahead(1).clone(), self.ahead(2).clone(), self.ahead(3).clone())
                    && of == "in"
                {
                    self.at += 4;
                    let (i, local) = self.var(&name);
                    let (array, of_function) = self.var(&array);
                    return Ok(Do::Each(Expr::Var(i, local), array, of_function, self.body()?));
                }
                let first = if self.eat(";") { None } else { Some(self.simple(";")?) };
                self.lines();
                let when = if self.eat(";") { None } else { Some(self.expr()?) };
                if when.is_some() {
                    self.need(";")?;
                }
                self.lines();
                let step = if self.eat(")") { None } else { Some(self.simple(")")?) };
                return Ok(Do::For(first, when, step, self.body()?));
            }
            "print" => self.printed(false)?,
            "printf" => self.printed(true)?,
            "break" => Do::Break,
            "continue" => Do::Continue,
            "next" => Do::Next,
            "nextfile" => Do::NextFile,
            "exit" | "return" => {
                let value = if matches!(self.peek(), Token::Line | Token::End | Token::Sign(";" | "}")) { None } else { Some(self.expr()?) };
                if word == "exit" { Do::Exit(value) } else { Do::Return(value) }
            }
            "delete" => {
                let name = self.name()?;
                let (i, local) = self.var(&name);
                Do::Delete(i, local, if self.eat("[") { self.list("]")? } else { Vec::new() })
            }
            _ => Do::Expr(self.expr()?),
        };
        self.over()?;
        Ok(done)
    }

    fn simple(&mut self, end: &str) -> Res<Box<Do>> {
        let e = self.expr()?;
        self.need(end)?;
        Ok(Box::new(Do::Expr(e)))
    }

    fn expr(&mut self) -> Res<Expr> {
        self.deeper()?;
        let e = self.choice();
        self.depth -= 1;
        e
    }

    fn choice(&mut self) -> Res<Expr> {
        let left = self.or()?;
        if self.eat("?") {
            self.lines();
            let yes = self.expr()?;
            self.lines();
            self.need(":")?;
            self.lines();
            return Ok(Expr::If(Box::new(left), Box::new(yes), Box::new(self.expr()?)));
        }
        let math = match self.peek() {
            Token::Sign("=") => None,
            Token::Sign("+=") => Some(Math::Add),
            Token::Sign("-=") => Some(Math::Less),
            Token::Sign("*=") => Some(Math::Times),
            Token::Sign("/=") => Some(Math::By),
            Token::Sign("%=") => Some(Math::Rest),
            Token::Sign("^=" | "**=") => Some(Math::Power),
            _ => return Ok(left),
        };
        self.at += 1;
        self.lines();
        let value = Box::new(self.expr()?);
        // `a == b = c` and the like: what is right of it is meant.
        Ok(match left {
            Expr::Var(..) | Expr::At(..) | Expr::Field(_) => Expr::Set(Box::new(left), math, value),
            Expr::And(a, b) if is_place(&b) => Expr::And(a, Box::new(Expr::Set(b, math, value))),
            Expr::Or(a, b) if is_place(&b) => Expr::Or(a, Box::new(Expr::Set(b, math, value))),
            Expr::Not(a) if is_place(&a) => Expr::Not(Box::new(Expr::Set(a, math, value))),
            _ => return Err(self.says("= belongs behind a name")),
        })
    }

    fn or(&mut self) -> Res<Expr> {
        let mut left = self.and()?;
        while self.eat("||") {
            self.lines();
            self.link()?;
            left = Expr::Or(Box::new(left), Box::new(self.and()?));
        }
        Ok(left)
    }

    fn and(&mut self) -> Res<Expr> {
        let mut left = self.member()?;
        while self.eat("&&") {
            self.lines();
            self.link()?;
            left = Expr::And(Box::new(left), Box::new(self.member()?));
        }
        Ok(left)
    }

    fn member(&mut self) -> Res<Expr> {
        let mut left = self.fits()?;
        while !self.no_in && self.eat_word("in") {
            self.link()?;
            let name = self.name()?;
            let (i, local) = self.var(&name);
            let keys = if let Expr::List(all) = left { all } else { vec![left] };
            left = Expr::In(keys, i, local);
        }
        Ok(left)
    }

    fn fits(&mut self) -> Res<Expr> {
        let mut left = self.compare()?;
        loop {
            let not = matches!(self.peek(), Token::Sign("!~"));
            if !not && !matches!(self.peek(), Token::Sign("~")) {
                return Ok(left);
            }
            self.at += 1;
            self.link()?;
            left = Expr::Fits(Box::new(left), Box::new(self.compare()?), not);
        }
    }

    fn compare(&mut self) -> Res<Expr> {
        let mut left = self.join()?;
        while *self.peek() == Token::Sign("|") && matches!(self.all.get(self.at + 1), Some((Token::Name(n), _)) if n == "getline") {
            self.at += 2;
            self.link()?;
            left = Expr::Getline(self.into()?, Some(Box::new(left)), true);
        }
        let sign = match self.peek() {
            Token::Sign(s @ ("<" | "<=" | "==" | "!=" | ">=")) => *s,
            Token::Sign(">") if !self.print => ">",
            _ => return Ok(left),
        };
        self.at += 1;
        Ok(Expr::Compare(sign, Box::new(left), Box::new(self.join()?)))
    }

    fn join(&mut self) -> Res<Expr> {
        let mut left = self.sum()?;
        loop {
            let more = match self.peek() {
                Token::Number(_) | Token::Text(_) | Token::Call(_) => true,
                Token::Name(n) => !WORDS.contains(&n.as_str()),
                Token::Sign(s) => matches!(*s, "$" | "!" | "(" | "-" | "+" | "++" | "--"),
                _ => false,
            };
            if !more {
                return Ok(left);
            }
            self.link()?;
            left = Expr::Join(Box::new(left), Box::new(self.sum()?));
        }
    }

    fn sum(&mut self) -> Res<Expr> {
        let mut left = self.product()?;
        loop {
            let math = if self.eat("+") { Math::Add } else if self.eat("-") { Math::Less } else { return Ok(left) };
            self.link()?;
            left = Expr::Math(math, Box::new(left), Box::new(self.product()?));
        }
    }

    fn product(&mut self) -> Res<Expr> {
        let mut left = self.unary()?;
        loop {
            let math = if self.eat("*") { Math::Times } else if self.eat("/") { Math::By } else if self.eat("%") { Math::Rest } else { return Ok(left) };
            self.link()?;
            left = Expr::Math(math, Box::new(left), Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> Res<Expr> {
        self.deeper()?;
        let e = if self.eat("!") {
            Expr::Not(Box::new(self.unary()?))
        } else if self.eat("-") {
            Expr::Minus(Box::new(self.unary()?))
        } else if self.eat("+") {
            Expr::Plus(Box::new(self.unary()?))
        } else {
            self.power()?
        };
        self.depth -= 1;
        Ok(e)
    }

    fn power(&mut self) -> Res<Expr> {
        let left = self.step()?;
        if self.eat("^") || self.eat("**") {
            // From the right, and a sign may stand there.
            return Ok(Expr::Math(Math::Power, Box::new(left), Box::new(self.unary()?)));
        }
        Ok(left)
    }

    fn step(&mut self) -> Res<Expr> {
        for (sign, by) in [("++", 1.0), ("--", -1.0)] {
            if self.eat(sign) {
                let e = self.primary()?;
                return if is_place(&e) { Ok(Expr::Step(Box::new(e), by, false)) } else { Err(self.says("++ belongs to a name")) };
            }
        }
        let e = self.primary()?;
        if is_place(&e) {
            for (sign, by) in [("++", 1.0), ("--", -1.0)] {
                if self.eat(sign) {
                    return Ok(Expr::Step(Box::new(e), by, true));
                }
            }
        }
        Ok(e)
    }

    fn pattern(&mut self, text: &str) -> Res<usize> {
        self.patterns.push(Rc::new(Regex::awk(text).map_err(|why| self.says(&why))?));
        Ok(self.patterns.len() - 1)
    }

    /// Behind `getline`: where the line goes.
    fn into(&mut self) -> Res<Option<Box<Expr>>> {
        let any = matches!(self.peek(), Token::Name(n) if !WORDS.contains(&n.as_str())) || matches!(self.peek(), Token::Sign("$"));
        Ok(if any { Some(Box::new(self.primary()?)) } else { None })
    }

    fn primary(&mut self) -> Res<Expr> {
        self.deeper()?;
        let e = match self.next() {
            Token::Number(n) => Expr::Number(n),
            Token::Text(t) => Expr::Text(t),
            Token::Pattern(p) => Expr::Pattern(self.pattern(&p)?),
            Token::Sign("$") => {
                let inner = if matches!(self.peek(), Token::Sign("++" | "--")) {
                    self.step()?
                } else if self.eat("-") {
                    Expr::Minus(Box::new(self.primary()?))
                } else {
                    self.primary()?
                };
                Expr::Field(Box::new(inner))
            }
            Token::Sign("(") => {
                let (print, no_in) = (take(&mut self.print), take(&mut self.no_in));
                let mut all = self.list(")")?;
                (self.print, self.no_in) = (print, no_in);
                match all.len() {
                    0 => return Err(self.says("( ) is empty")),
                    // Its own brackets make it a value: `(x) = 1` isn't one.
                    1 => all.remove(0),
                    _ => Expr::List(all),
                }
            }
            Token::Name(n) if n == "getline" => {
                let into = self.into()?;
                let from = if self.eat("<") { Some(Box::new(self.primary()?)) } else { None };
                Expr::Getline(into, from, false)
            }
            Token::Name(n) if n == "length" => Expr::Own("length", Vec::new()),
            Token::Name(n) if !WORDS.contains(&n.as_str()) => {
                let (i, local) = self.var(&n);
                if self.eat("[") {
                    let (print, no_in) = (take(&mut self.print), take(&mut self.no_in));
                    let keys = self.list("]")?;
                    (self.print, self.no_in) = (print, no_in);
                    if keys.is_empty() {
                        return Err(self.says("[ ] is empty"));
                    }
                    Expr::At(i, local, keys)
                } else {
                    Expr::Var(i, local)
                }
            }
            Token::Call(n) => {
                self.need("(")?;
                let (print, no_in) = (take(&mut self.print), take(&mut self.no_in));
                let all = self.list(")")?;
                (self.print, self.no_in) = (print, no_in);
                match BUILTINS.iter().find(|b| **b == n) {
                    Some(own) => self.own(own, all)?,
                    None => Expr::Call(n, all),
                }
            }
            _ => {
                self.at -= 1;
                return Err(self.says("a value is missing"));
            }
        };
        self.depth -= 1;
        Ok(e)
    }

    fn own(&mut self, name: &'static str, all: Many) -> Res<Expr> {
        let (least, most) = match name {
            "length" => (0, 1),
            "rand" => (0, 0),
            "srand" | "fflush" => (0, 1),
            "substr" | "split" | "sub" | "gsub" => (2, 3),
            "index" | "match" | "atan2" => (2, 2),
            "sprintf" => (1, 1000),
            _ => (1, 1),
        };
        if !(least..=most).contains(&all.len()) {
            return Err(self.says(&format!("{name}: not so many values")));
        }
        if name == "split" && !matches!(all[1], Expr::Var(..)) {
            return Err(self.says("split: the second one is an array"));
        }
        if matches!(name, "sub" | "gsub") && all.get(2).is_some_and(|t| !is_place(t)) {
            return Err(self.says(&format!("{name}: the third one is a name")));
        }
        Ok(Expr::Own(name, all))
    }
}

fn is_place(e: &Expr) -> bool {
    matches!(e, Expr::Var(..) | Expr::At(..) | Expr::Field(_))
}

// ---- Steps ----

#[derive(Clone, Copy, Debug, PartialEq)]
struct Var(usize, bool);

#[derive(Debug, Clone)]
enum Op {
    Number(f64),
    Text(usize),
    Get(Var),
    /// The array itself, for a function.
    Array(Var),
    /// They leave the new value there.
    Set(Var),
    SetAt(Var),
    SetField,
    GetAt(Var),
    GetField,
    /// So many keys become one.
    Key(usize),
    Step(Var, f64, bool),
    StepAt(Var, f64, bool),
    StepField(f64, bool),
    In(Var),
    Delete(Var),
    Clear(Var),
    Math(Math),
    Compare(&'static str),
    Join,
    /// With a pattern of the program, or with a value.
    Fits(Option<usize>, bool),
    Not,
    Minus,
    Plus,
    Bool,
    Twice,
    Swap,
    /// The first of three goes to the top of them... the last one below both.
    Under,
    Drop,
    Jump(usize),
    IfNot(usize),
    If(usize),
    Call(usize, usize),
    Return,
    Own(&'static str, usize),
    Split(Var, Option<usize>, bool),
    /// All of them or the first; the pattern, if the program has it.
    Swaps(bool, Option<usize>),
    Match(Option<usize>),
    /// Out of a file or, if true, a command; its name is on top.
    Getline(Option<bool>),
    /// The next `print` goes there; the name is on top.
    To(&'static str),
    Print(usize),
    Printf(usize),
    /// Begins to go through an array, takes its next key or goes there, and ends it.
    Each(Var),
    NextKey(usize),
    EachEnd,
    /// Lines from one to another: which of them it is, and where it goes on if it isn't on.
    Next,
    NextFile,
    Exit,
    IsOn(usize),
    SetOn(usize, bool),
    /// The end of what runs.
    Stop,
}

#[derive(Default)]
struct Code {
    ops: Vec<Op>,
    texts: Vec<Rc<str>>,
    /// Where each function begins, and how many names it has.
    functions: Vec<(usize, usize)>,
    /// Which names of functions are arrays.
    arrays: Vec<Vec<bool>>,
    names: Vec<String>,
    breaks: Vec<Vec<usize>>,
    continues: Vec<Vec<usize>>,
    in_function: bool,
}

/// Steps of a program.
const MOST_OPS: usize = 30_000;

impl Code {
    fn op(&mut self, op: Op) -> usize {
        self.ops.push(op);
        self.ops.len() - 1
    }

    /// The jump at `i` leads here.
    fn here(&mut self, i: usize) {
        let to = self.ops.len();
        self.lead(i, to);
    }

    fn lead(&mut self, i: usize, to: usize) {
        if let Op::Jump(t) | Op::If(t) | Op::IfNot(t) | Op::NextKey(t) = &mut self.ops[i] {
            *t = to;
        }
    }

    fn text(&mut self, text: &str) -> usize {
        self.texts.push(text.into());
        self.texts.len() - 1
    }

    fn key(&mut self, keys: &[Expr]) -> Res<()> {
        keys.iter().try_for_each(|k| self.expr(k))?;
        if keys.len() > 1 {
            self.op(Op::Key(keys.len()));
        }
        Ok(())
    }

    /// A pattern for `~`, `sub` ...: known already, or a value on the stack.
    fn pattern(&mut self, e: &Expr) -> Res<Option<usize>> {
        if let Expr::Pattern(i) = e {
            return Ok(Some(*i));
        }
        self.expr(e).map(|()| None)
    }

    fn expr(&mut self, e: &Expr) -> Res<()> {
        if self.ops.len() > MOST_OPS {
            return Err("too large".into());
        }
        match e {
            Expr::Number(n) => drop(self.op(Op::Number(*n))),
            Expr::Text(t) => {
                let i = self.text(t);
                self.op(Op::Text(i));
            }
            Expr::Pattern(i) => {
                self.op(Op::Number(0.0));
                self.op(Op::GetField);
                self.op(Op::Fits(Some(*i), false));
            }
            Expr::Var(i, local) => drop(self.op(Op::Get(Var(*i, *local)))),
            Expr::At(i, local, keys) => {
                self.key(keys)?;
                self.op(Op::GetAt(Var(*i, *local)));
            }
            Expr::Field(n) => {
                self.expr(n)?;
                self.op(Op::GetField);
            }
            Expr::Set(place, math, value) => {
                match &**place {
                    Expr::At(_, _, keys) => self.key(keys)?,
                    Expr::Field(n) => self.expr(n)?,
                    _ => (),
                }
                if let Some(math) = math {
                    match &**place {
                        Expr::Var(i, local) => drop(self.op(Op::Get(Var(*i, *local)))),
                        Expr::At(i, local, _) => {
                            self.op(Op::Twice);
                            self.op(Op::GetAt(Var(*i, *local)));
                        }
                        _ => {
                            self.op(Op::Twice);
                            self.op(Op::GetField);
                        }
                    }
                    self.expr(value)?;
                    self.op(Op::Math(*math));
                } else {
                    self.expr(value)?;
                }
                self.set(place);
            }
            Expr::Step(place, by, behind) => match &**place {
                Expr::Var(i, local) => drop(self.op(Op::Step(Var(*i, *local), *by, *behind))),
                Expr::At(i, local, keys) => {
                    self.key(keys)?;
                    self.op(Op::StepAt(Var(*i, *local), *by, *behind));
                }
                Expr::Field(n) => {
                    self.expr(n)?;
                    self.op(Op::StepField(*by, *behind));
                }
                _ => (),
            },
            Expr::Math(math, a, b) => {
                self.expr(a)?;
                self.expr(b)?;
                self.op(Op::Math(*math));
            }
            Expr::Compare(sign, a, b) => {
                self.expr(a)?;
                self.expr(b)?;
                self.op(Op::Compare(sign));
            }
            Expr::Join(a, b) => {
                self.expr(a)?;
                self.expr(b)?;
                self.op(Op::Join);
            }
            Expr::Fits(text, pattern, not) => {
                self.expr(text)?;
                let known = self.pattern(pattern)?;
                self.op(Op::Fits(known, *not));
            }
            Expr::In(keys, i, local) => {
                self.key(keys)?;
                self.op(Op::In(Var(*i, *local)));
            }
            Expr::And(a, b) | Expr::Or(a, b) => {
                self.expr(a)?;
                self.op(Op::Bool);
                self.op(Op::Twice);
                let end = self.op(if matches!(e, Expr::And(..)) { Op::IfNot(0) } else { Op::If(0) });
                self.op(Op::Drop);
                self.expr(b)?;
                self.op(Op::Bool);
                self.here(end);
            }
            Expr::If(when, yes, no) => {
                self.expr(when)?;
                let other = self.op(Op::IfNot(0));
                self.expr(yes)?;
                let end = self.op(Op::Jump(0));
                self.here(other);
                self.expr(no)?;
                self.here(end);
            }
            Expr::Not(a) => {
                self.expr(a)?;
                self.op(Op::Not);
            }
            Expr::Minus(a) => {
                self.expr(a)?;
                self.op(Op::Minus);
            }
            Expr::Plus(a) => {
                self.expr(a)?;
                self.op(Op::Plus);
            }
            Expr::Call(name, args) => {
                let f = self.names.iter().position(|n| n == name).ok_or_else(|| format!("there is no function {name}"))?;
                if args.len() > self.functions[f].1 {
                    return Err(format!("{name}: too many values"));
                }
                for (i, a) in args.iter().enumerate() {
                    match a {
                        Expr::Var(v, local) if self.arrays[f][i] => drop(self.op(Op::Array(Var(*v, *local)))),
                        a => self.expr(a)?,
                    }
                }
                self.op(Op::Call(f, args.len()));
            }
            Expr::Own("split", args) => {
                self.expr(&args[0])?;
                let Expr::Var(i, local) = &args[1] else { return Err("split: an array is missing".into()) };
                let known = args.get(2).map_or(Ok(None), |p| self.pattern(p))?;
                self.op(Op::Split(Var(*i, *local), known, args.len() == 3));
            }
            Expr::Own("match", args) => {
                self.expr(&args[0])?;
                let known = self.pattern(&args[1])?;
                self.op(Op::Match(known));
            }
            Expr::Own(name @ ("sub" | "gsub"), args) => {
                let whole = Expr::Field(Box::new(Expr::Number(0.0)));
                let place = args.get(2).unwrap_or(&whole);
                match place {
                    Expr::At(i, local, keys) => {
                        self.key(keys)?;
                        self.op(Op::Twice);
                        self.op(Op::GetAt(Var(*i, *local)));
                    }
                    Expr::Field(n) => {
                        self.expr(n)?;
                        self.op(Op::Twice);
                        self.op(Op::GetField);
                    }
                    e => self.expr(e)?,
                }
                self.expr(&args[1])?;
                let known = self.pattern(&args[0])?;
                self.op(Op::Swaps(*name == "gsub", known));
                // The number of them is what stays.
                self.op(if matches!(place, Expr::Var(..)) { Op::Swap } else { Op::Under });
                self.set(place);
                self.op(Op::Drop);
            }
            Expr::Own("length", args) if matches!(args[..], [Expr::Var(..)]) => {
                // It may be an array.
                let Expr::Var(i, local) = args[0] else { return Ok(()) };
                self.op(Op::Get(Var(i, local)));
                self.op(Op::Own("length", 1));
            }
            Expr::Own(name, args) => {
                args.iter().try_for_each(|a| self.expr(a))?;
                self.op(Op::Own(name, args.len()));
            }
            Expr::Getline(into, from, command) => {
                // The key of the place, then the number and the line.
                match into.as_deref() {
                    Some(Expr::At(_, _, keys)) => self.key(keys)?,
                    Some(Expr::Field(n)) => self.expr(n)?,
                    None => drop(self.op(Op::Number(0.0))),
                    _ => (),
                }
                if let Some(from) = from {
                    self.expr(from)?;
                }
                self.op(Op::Getline(from.as_ref().map(|_| *command)));
                match into.as_deref() {
                    None => {
                        self.op(Op::Under);
                        self.op(Op::SetField);
                    }
                    Some(place @ Expr::Var(..)) => {
                        self.op(Op::Swap);
                        self.set(place);
                    }
                    Some(place) => {
                        self.op(Op::Under);
                        self.set(place);
                    }
                }
                self.op(Op::Drop);
            }
            Expr::List(_) => return Err("(a, b) belongs before in".into()),
        }
        Ok(())
    }

    fn set(&mut self, place: &Expr) {
        self.op(match place {
            Expr::Var(i, local) => Op::Set(Var(*i, *local)),
            Expr::At(i, local, _) => Op::SetAt(Var(*i, *local)),
            _ => Op::SetField,
        });
    }

    fn begin_loop(&mut self) {
        self.breaks.push(Vec::new());
        self.continues.push(Vec::new());
    }

    /// `again`: where `continue` goes.
    fn end_loop(&mut self, again: usize) {
        self.continues.pop().unwrap_or_default().into_iter().for_each(|i| self.lead(i, again));
        self.breaks.pop().unwrap_or_default().into_iter().for_each(|i| self.here(i));
    }

    fn all(&mut self, all: &[Do]) -> Res<()> {
        all.iter().try_for_each(|d| self.statement(d))
    }

    fn statement(&mut self, d: &Do) -> Res<()> {
        match d {
            Do::Block(all) => self.all(all)?,
            Do::Expr(e) => {
                self.expr(e)?;
                self.op(Op::Drop);
            }
            Do::Print(all, printf, to) => {
                all.iter().try_for_each(|e| self.expr(e))?;
                if let Some((sign, to)) = to {
                    self.expr(to)?;
                    self.op(Op::To(sign));
                }
                self.op(if *printf { Op::Printf(all.len()) } else { Op::Print(all.len()) });
            }
            Do::If(when, then, other) => {
                self.expr(when)?;
                let no = self.op(Op::IfNot(0));
                self.statement(then)?;
                if let Some(other) = other {
                    let end = self.op(Op::Jump(0));
                    self.here(no);
                    self.statement(other)?;
                    self.here(end);
                } else {
                    self.here(no);
                }
            }
            Do::While(when, body) => {
                let start = self.ops.len();
                self.expr(when)?;
                let end = self.op(Op::IfNot(0));
                self.begin_loop();
                self.statement(body)?;
                self.op(Op::Jump(start));
                self.here(end);
                self.end_loop(start);
            }
            Do::Until(body, when) => {
                let start = self.ops.len();
                self.begin_loop();
                self.statement(body)?;
                let again = self.ops.len();
                self.expr(when)?;
                self.op(Op::If(start));
                self.end_loop(again);
            }
            Do::For(first, when, step, body) => {
                if let Some(first) = first {
                    self.statement(first)?;
                }
                let start = self.ops.len();
                let end = match when {
                    Some(when) => {
                        self.expr(when)?;
                        Some(self.op(Op::IfNot(0)))
                    }
                    None => None,
                };
                self.begin_loop();
                self.statement(body)?;
                let again = self.ops.len();
                if let Some(step) = step {
                    self.statement(step)?;
                }
                self.op(Op::Jump(start));
                if let Some(end) = end {
                    self.here(end);
                }
                self.end_loop(again);
            }
            Do::Each(place, i, local, body) => {
                self.op(Op::Each(Var(*i, *local)));
                let start = self.op(Op::NextKey(0));
                self.set(place);
                self.op(Op::Drop);
                self.begin_loop();
                self.statement(body)?;
                self.op(Op::Jump(start));
                self.here(start);
                self.end_loop(start);
                self.op(Op::EachEnd);
            }
            Do::Break | Do::Continue => {
                let i = self.op(Op::Jump(0));
                let all = if matches!(d, Do::Break) { &mut self.breaks } else { &mut self.continues };
                all.last_mut().ok_or("break and continue belong into a loop")?.push(i);
            }
            Do::Next => drop(self.op(Op::Next)),
            Do::NextFile => drop(self.op(Op::NextFile)),
            Do::Exit(code) => {
                match code {
                    Some(code) => self.expr(code)?,
                    // As it was said before.
                    None => drop(self.op(Op::Number(-1.0))),
                }
                self.op(Op::Exit);
            }
            Do::Return(value) => {
                if !self.in_function {
                    return Err("return belongs into a function".into());
                }
                self.expr(value.as_ref().unwrap_or(&Expr::Text(String::new())))?;
                self.op(Op::Return);
            }
            Do::Delete(i, local, keys) => {
                if keys.is_empty() {
                    self.op(Op::Clear(Var(*i, *local)));
                } else {
                    self.key(keys)?;
                    self.op(Op::Delete(Var(*i, *local)));
                }
            }
        }
        Ok(())
    }
}

/// Which names of a function are arrays: those with [ ], and those that go to a function where they are one.
struct Arrays<'a> {
    names: &'a [String],
    known: &'a mut Vec<Vec<bool>>,
    f: usize,
    changed: bool,
}

impl Arrays<'_> {
    fn is(&mut self, i: usize, local: bool) {
        if local && let Some(a) = self.known[self.f].get_mut(i) {
            self.changed |= !*a;
            *a = true;
        }
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Number(_) | Expr::Text(_) | Expr::Pattern(_) | Expr::Var(..) => (),
            Expr::At(i, local, all) | Expr::In(all, i, local) => {
                self.is(*i, *local);
                all.iter().for_each(|e| self.expr(e));
            }
            Expr::Field(a) | Expr::Step(a, ..) | Expr::Not(a) | Expr::Minus(a) | Expr::Plus(a) => self.expr(a),
            Expr::Set(a, _, b) | Expr::Math(_, a, b) | Expr::Compare(_, a, b) | Expr::Join(a, b) | Expr::Fits(a, b, _) | Expr::And(a, b) | Expr::Or(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Expr::If(a, b, c) => [a, b, c].into_iter().for_each(|e| self.expr(e)),
            Expr::Call(name, all) => {
                let f = self.names.iter().position(|n| n == name);
                for (i, a) in all.iter().enumerate() {
                    if let (Expr::Var(v, local), Some(f)) = (a, f) && self.known[f].get(i) == Some(&true) {
                        self.is(*v, *local);
                    }
                    self.expr(a);
                }
            }
            Expr::Own(name, all) => {
                if let ("split", Some(Expr::Var(i, local))) = (*name, all.get(1)) {
                    self.is(*i, *local);
                }
                all.iter().for_each(|e| self.expr(e));
            }
            Expr::Getline(a, b, _) => [a, b].into_iter().flatten().for_each(|e| self.expr(e)),
            Expr::List(all) => all.iter().for_each(|e| self.expr(e)),
        }
    }

    fn statement(&mut self, d: &Do) {
        match d {
            Do::Block(all) => all.iter().for_each(|d| self.statement(d)),
            Do::Expr(e) => self.expr(e),
            Do::Print(all, _, to) => all.iter().chain(to.as_ref().map(|t| &t.1)).for_each(|e| self.expr(e)),
            Do::If(e, a, b) => {
                self.expr(e);
                self.statement(a);
                b.iter().for_each(|d| self.statement(d));
            }
            Do::While(e, d) | Do::Until(d, e) => {
                self.expr(e);
                self.statement(d);
            }
            Do::For(a, e, b, d) => {
                [a, b].into_iter().flatten().for_each(|d| self.statement(d));
                e.iter().for_each(|e| self.expr(e));
                self.statement(d);
            }
            Do::Each(e, i, local, d) => {
                self.expr(e);
                self.is(*i, *local);
                self.statement(d);
            }
            Do::Delete(i, local, all) => {
                self.is(*i, *local);
                all.iter().for_each(|e| self.expr(e));
            }
            Do::Exit(e) | Do::Return(e) => e.iter().for_each(|e| self.expr(e)),
            Do::Break | Do::Continue | Do::Next | Do::NextFile => (),
        }
    }
}

pub struct Program {
    ops: Vec<Op>,
    texts: Vec<Rc<str>>,
    functions: Vec<(usize, usize)>,
    patterns: Vec<Rc<Regex>>,
    globals: Vec<String>,
    begin: usize,
    /// `None`: no line is needed.
    each: Option<usize>,
    end: Option<usize>,
    ranges: usize,
}

impl Program {
    /// No line is needed, so no file.
    pub fn only_begins(&self) -> bool {
        self.each.is_none()
    }

    /// It writes no file, and runs no command.
    pub fn only_speaks(&self) -> bool {
        !self.ops.iter().any(|o| matches!(o, Op::To(_) | Op::Getline(Some(true)) | Op::Own("system", _)))
    }
}

pub fn parse(program: &str) -> Res<Program> {
    read(program).map_err(|why| format!("awk: {why}"))
}

fn read(program: &str) -> Res<Program> {
    let mut p = Parser { all: tokens(program)?, at: 0, depth: 0, links: 0, globals: KNOWN.iter().map(|k| String::from(*k)).collect(), locals: Vec::new(), patterns: Vec::new(), print: false, no_in: false };
    let (rules, functions) = p.program()?;
    let names: Vec<String> = functions.iter().map(|f| f.name.clone()).collect();
    let mut arrays: Vec<Vec<bool>> = functions.iter().map(|f| vec![false; f.names.len()]).collect();
    // Each round finds at least one more, or it was the last one.
    loop {
        let mut changed = false;
        for (f, function) in functions.iter().enumerate() {
            let mut a = Arrays { names: &names, known: &mut arrays, f, changed: false };
            function.body.iter().for_each(|d| a.statement(d));
            changed |= a.changed;
        }
        if !changed {
            break;
        }
    }
    let mut c = Code { names, arrays, functions: functions.iter().map(|f| (0, f.names.len())).collect(), in_function: true, ..Code::default() };
    for (i, f) in functions.iter().enumerate() {
        c.functions[i].0 = c.ops.len();
        c.all(&f.body)?;
        let empty = c.text("");
        c.op(Op::Text(empty));
        c.op(Op::Return);
    }
    c.in_function = false;
    let begin = c.ops.len();
    for (_, body) in rules.iter().filter(|r| matches!(r.0, When::Begin)) {
        c.all(body)?;
    }
    c.op(Op::Stop);
    let has_end = rules.iter().any(|r| matches!(r.0, When::End));
    let (each, mut ranges) = (c.ops.len(), 0);
    for (when, body) in &rules {
        match when {
            When::Begin | When::End => (),
            When::Always => c.all(body)?,
            When::If(e) => {
                c.expr(e)?;
                let no = c.op(Op::IfNot(0));
                c.all(body)?;
                c.here(no);
            }
            When::From(from, to) => {
                c.op(Op::IsOn(ranges));
                let on = c.op(Op::If(0));
                c.expr(from)?;
                let no = c.op(Op::IfNot(0));
                c.op(Op::SetOn(ranges, true));
                c.here(on);
                // It may end on the same line.
                c.expr(to)?;
                let goes_on = c.op(Op::IfNot(0));
                c.op(Op::SetOn(ranges, false));
                c.here(goes_on);
                c.all(body)?;
                c.here(no);
                ranges += 1;
            }
        }
    }
    c.op(Op::Stop);
    let end = c.ops.len();
    for (_, body) in rules.iter().filter(|r| matches!(r.0, When::End)) {
        c.all(body)?;
    }
    c.op(Op::Stop);
    let lines = has_end || rules.iter().any(|r| !matches!(r.0, When::Begin));
    Ok(Program { ops: c.ops, texts: c.texts, functions: c.functions, patterns: p.patterns, globals: p.globals, begin, each: lines.then_some(each), end: has_end.then_some(end), ranges })
}

// ---- What runs ----

type Text = Rc<Kept<String>>;
/// Numbers in their order, then words in theirs.
type Key = (u64, Rc<str>);
type Elements = BTreeMap<Key, (Value, crate::purse::Held)>;
type Map = Rc<RefCell<Elements>>;

fn key(text: &str) -> Key {
    let order = looks(text).map_or(u64::MAX, |n| if n < 0.0 { !n.to_bits() } else { n.to_bits() | 1 << 63 });
    (order, text.into())
}

/// Many at once would take too long for one turn.
async fn forget(map: &Map) {
    let mut old = take(&mut *map.borrow_mut());
    let mut n = 0;
    while old.pop_first().is_some() {
        n += 1;
        if n % AT_ONCE == 0 {
            pause().await;
        }
    }
}

#[derive(Clone, Default)]
enum Value {
    #[default]
    None,
    Number(f64),
    Text(Text),
    /// A text from outside that looks like a number.
    Both(Text, f64),
    Array(Map),
    /// `sub` has changed nothing.
    Same,
}

struct Frame {
    back: usize,
    base: usize,
    each: usize,
}

/// What comes next: a file, or `name=value`.
pub enum Source {
    File(String, crate::streams::Input),
    Set(String, String),
}

struct Machine {
    ctx: Ctx,
    mouth: Mouth,
    p: Program,
    purse: Purse,
    globals: Vec<Value>,
    locals: Vec<Value>,
    stack: Vec<Value>,
    frames: Vec<Frame>,
    each: Vec<vec::IntoIter<Rc<str>>>,
    on: Vec<bool>,
    /// `$0`, and the others once somebody has asked for them.
    line: Text,
    fields: Vec<Value>,
    split: bool,
    /// `$0` is to be made of them again.
    stale: bool,
    sources: vec::IntoIter<Source>,
    now: Option<Texts>,
    /// What is behind the end of a record, if that isn't a line.
    rest: String,
    files: Vec<(String, Option<Texts>)>,
    /// Those that it writes.
    outlets: Vec<(String, Outlet)>,
    /// Which of them the next `print` means.
    to: Option<usize>,
    regexes: Vec<(String, Rc<Regex>)>,
    desk: Desk,
    seed: u64,
    /// As `srand` was told.
    told: f64,
    code: i32,
    worked: usize,
}

enum End {
    Over,
    Exit,
}

fn whole(n: f64) -> bool {
    n == (n as i64) as f64 && n.abs() < 1e16
}

fn floor(n: f64) -> f64 {
    let t = (n as i64) as f64;
    if n.abs() >= 9e18 || !n.is_finite() { n } else if t > n { t - 1.0 } else { t }
}

fn power(base: f64, by: f64) -> f64 {
    if whole(by) && by.abs() < 1e6 {
        let (mut result, mut b, mut n) = (1.0, base, by.abs() as u32);
        while n > 0 {
            if n & 1 == 1 {
                result *= b;
            }
            b *= b;
            n >>= 1;
        }
        return if by < 0.0 { 1.0 / result } else { result };
    }
    if base < 0.0 { f64::NAN } else if base == 0.0 { 0.0 } else { exp(by * log(base)) }
}

/// Good to about 15 digits, which is what `print` could show at most.
fn exp(x: f64) -> f64 {
    if x.is_nan() || x > 709.8 {
        return if x.is_nan() { x } else { f64::INFINITY };
    }
    if x < -745.0 {
        return 0.0;
    }
    let k = floor(x / core::f64::consts::LN_2 + 0.5);
    let r = (x - k * 6.931_471_803_691_238e-1) - k * 1.908_214_929_270_587_7e-10;
    let (mut term, mut sum) = (1.0, 1.0);
    for i in 1..20 {
        term *= r / i as f64;
        sum += term;
    }
    // In two steps: 2^k alone may be too small.
    let half = floor(k / 2.0);
    sum * power(2.0, half) * power(2.0, k - half)
}

fn log(x: f64) -> f64 {
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x < 0.0 || !x.is_finite() {
        return if x > 0.0 { x } else { f64::NAN };
    }
    let (mut x, mut k) = (x, 0.0);
    while x > core::f64::consts::SQRT_2 {
        x /= 2.0;
        k += 1.0;
    }
    while x < core::f64::consts::FRAC_1_SQRT_2 {
        x *= 2.0;
        k -= 1.0;
    }
    let s = (x - 1.0) / (x + 1.0);
    let (mut term, mut sum) = (s, 0.0);
    for i in 0..24 {
        sum += term / (2 * i + 1) as f64;
        term *= s * s;
    }
    2.0 * sum + k * core::f64::consts::LN_2
}

fn sqrt(x: f64) -> f64 {
    if x < 0.0 || x.is_nan() {
        return f64::NAN;
    }
    if x == 0.0 || x.is_infinite() {
        return x;
    }
    // Half the exponent is near enough to begin with.
    let mut r = f64::from_bits((x.to_bits() >> 1) + (1023u64 << 51));
    for _ in 0..6 {
        r = 0.5 * (r + x / r);
    }
    // 25 is 5, not nearly.
    let n = floor(r + 0.5);
    if n * n == x { n } else { r }
}

fn sin(x: f64) -> f64 {
    use core::f64::consts::{PI, TAU};
    if !x.is_finite() {
        return f64::NAN;
    }
    let mut x = x - floor(x / TAU + 0.5) * TAU;
    if x > PI / 2.0 {
        x = PI - x;
    } else if x < -PI / 2.0 {
        x = -PI - x;
    }
    let (mut term, mut sum) = (x, x);
    for i in 1..14 {
        term *= -x * x / ((2 * i) * (2 * i + 1)) as f64;
        sum += term;
    }
    sum
}

fn atan(x: f64) -> f64 {
    if x.abs() > 1.0 {
        return if x > 0.0 { core::f64::consts::FRAC_PI_2 } else { -core::f64::consts::FRAC_PI_2 } - atan(1.0 / x);
    }
    // Twice half the angle, twice.
    let half = |x: f64| x / (1.0 + sqrt(1.0 + x * x));
    let y = half(half(x));
    let (mut term, mut sum) = (y, 0.0);
    for i in 0..24 {
        sum += if i % 2 == 0 { term } else { -term } / (2 * i + 1) as f64;
        term *= y * y;
    }
    4.0 * sum
}

fn atan2(y: f64, x: f64) -> f64 {
    use core::f64::consts::{FRAC_PI_2, PI};
    if x > 0.0 {
        atan(y / x)
    } else if x < 0.0 {
        atan(y / x) + if y >= 0.0 { PI } else { -PI }
    } else if y == 0.0 {
        0.0
    } else {
        if y > 0.0 { FRAC_PI_2 } else { -FRAC_PI_2 }
    }
}

/// Whether all of it is a number.
fn looks(text: &str) -> Option<f64> {
    let (n, len) = format::number(text);
    (len > 0 && text[len..].trim().is_empty()).then_some(n)
}

fn is_true(v: &Value) -> bool {
    match v {
        Value::None | Value::Same => false,
        Value::Number(n) | Value::Both(_, n) => *n != 0.0,
        Value::Text(t) => !t.it.is_empty(),
        Value::Array(_) => true,
    }
}

fn number(v: &Value) -> f64 {
    match v {
        Value::Number(n) | Value::Both(_, n) => *n,
        Value::Text(t) => format::number(&t.it).0,
        _ => 0.0,
    }
}

impl Machine {
    fn text(&self, text: String) -> Res<Text> {
        if text.len() > MOST_TEXT {
            return Err(format!("a text can have {} at most", text::size(MOST_TEXT as u64)));
        }
        let held = self.purse.take(text.len() + EACH)?;
        Ok(Kept::new(text, held))
    }

    /// As it comes from outside.
    fn outside(&self, text: &str) -> Res<Value> {
        let n = looks(text);
        let text = self.text(text.into())?;
        Ok(n.map_or_else(|| Value::Text(text.clone()), |n| Value::Both(text.clone(), n)))
    }

    /// `how`: the global that says how numbers with a point look.
    fn string_by(&self, v: &Value, how: usize) -> Res<String> {
        Ok(match v {
            Value::None | Value::Same => String::new(),
            Value::Number(n) if whole(*n) => format!("{}", *n as i64),
            // Beyond that there is nothing behind the point.
            Value::Number(n) if n.is_finite() && n.abs() >= 1e16 => format!("{n:.0}"),
            Value::Number(n) => {
                let pattern = match &self.globals[how] {
                    Value::Text(t) | Value::Both(t, _) => t.it.clone(),
                    _ => "%.6g".into(),
                };
                match pattern.strip_prefix('%') {
                    Some(spec) => {
                        let spec = Spec::read(&mut spec.chars().peekable(), || 0);
                        if spec.kind == 'd' { spec.whole(*n as i64) } else { spec.real(*n) }
                    }
                    None => pattern,
                }
            }
            Value::Text(t) | Value::Both(t, _) => t.it.clone(),
            Value::Array(_) => return Err("an array isn't a value".into()),
        })
    }

    fn string(&self, v: &Value) -> Res<String> {
        self.string_by(v, CONVFMT)
    }

    fn global(&self, i: usize) -> Res<String> {
        self.string(&self.globals[i])
    }

    fn pop(&mut self) -> Value {
        self.stack.pop().unwrap_or_default()
    }

    fn pop_text(&mut self) -> Res<String> {
        let v = self.pop();
        self.string(&v)
    }

    fn push(&mut self, v: Value) -> Res<()> {
        if self.stack.len() >= MOST_VALUES {
            return Err("too many values at once".into());
        }
        self.stack.push(v);
        Ok(())
    }

    fn slot(&mut self, v: Var) -> &mut Value {
        let base = self.frames.last().map_or(0, |f| f.base);
        if v.1 { &mut self.locals[base + v.0] } else { &mut self.globals[v.0] }
    }

    fn map(&mut self, v: Var) -> Res<Map> {
        match self.slot(v) {
            Value::Array(m) => Ok(m.clone()),
            slot @ Value::None => {
                let new = Map::default();
                *slot = Value::Array(new.clone());
                Ok(new)
            }
            _ => Err("a value isn't an array".into()),
        }
    }

    fn put(&mut self, map: &Map, text: &str, v: Value) -> Res<()> {
        if let Value::Array(_) = v {
            return Err("an array isn't a value".into());
        }
        // The text of the value is paid for already.
        let held = self.purse.take(text.len() + EACH)?;
        map.borrow_mut().insert(key(text), (v, held));
        Ok(())
    }

    async fn set(&mut self, var: Var, v: Value) -> Res<()> {
        if matches!(v, Value::Same) {
            return Ok(());
        }
        if matches!(v, Value::Array(_)) || matches!(self.slot(var), Value::Array(_)) {
            return Err("an array isn't a value".into());
        }
        if var == Var(NF, false) {
            self.fields().await?;
            let n = number(&v).max(0.0) as usize;
            if n > MOST_FIELDS {
                return Err(format!("more than {MOST_FIELDS} fields"));
            }
            self.fields.resize(n, Value::None);
            self.stale = true;
        }
        *self.slot(var) = v;
        Ok(())
    }

    fn set_line(&mut self, line: &str) -> Res<()> {
        self.line = self.text(line.into())?;
        (self.split, self.stale) = (false, false);
        self.fields.clear();
        Ok(())
    }

    /// The pieces of a text. `by`: a pattern that the program has, else what FS is.
    async fn pieces(&mut self, line: &str, by: Option<Rc<Regex>>, fs: &str) -> Res<Vec<Value>> {
        let mut all = Vec::new();
        let paragraphs = matches!(&self.globals[RS], Value::Text(t) if t.it.is_empty());
        let regex = match by {
            Some(r) => Some(r),
            None if fs.chars().count() > 1 => Some(self.regex(if paragraphs { format!("({fs})|\n") } else { fs.into() })?),
            None => None,
        };
        let many = || format!("more than {MOST_FIELDS} fields");
        if line.is_empty() {
            return Ok(all);
        }
        if let Some(r) = regex {
            let chars: Vec<char> = line.chars().collect();
            let mut from = 0;
            let mut at = 0;
            while let Some(hit) = r.find(&chars, at, &mut self.desk).await {
                let (start, end) = hit.all();
                if start == end {
                    at = end + 1;
                    if at > chars.len() {
                        break;
                    }
                    continue;
                }
                all.push(self.outside(&chars[from..start].iter().collect::<String>())?);
                (from, at) = (end, end);
                if all.len() > MOST_FIELDS {
                    return Err(many());
                }
            }
            all.push(self.outside(&chars[from..].iter().collect::<String>())?);
            return Ok(all);
        }
        self.worked += line.len() / 16;
        let one = fs.chars().next();
        let split: Vec<&str> = match one {
            Some(' ') => line.split([' ', '\t', '\n']).filter(|p| !p.is_empty()).take(MOST_FIELDS + 1).collect(),
            None => line.split("").filter(|p| !p.is_empty()).take(MOST_FIELDS + 1).collect(),
            Some(c) => line.split(|x| x == c || paragraphs && x == '\n').take(MOST_FIELDS + 1).collect(),
        };
        if split.len() > MOST_FIELDS {
            return Err(many());
        }
        for piece in split {
            all.push(self.outside(piece)?);
        }
        Ok(all)
    }

    async fn fields(&mut self) -> Res<()> {
        if !self.split {
            let (line, fs) = (self.line.clone(), self.global(FS)?);
            self.fields = self.pieces(&line.it, None, &fs).await?;
            self.split = true;
            self.globals[NF] = Value::Number(self.fields.len() as f64);
        }
        Ok(())
    }

    fn whole_line(&mut self) -> Res<Text> {
        if self.stale {
            let by = self.global(OFS)?;
            let mut line = String::new();
            for (i, f) in self.fields.iter().enumerate() {
                if i > 0 {
                    line += &by;
                }
                line += &self.string(f)?;
                if line.len() > MOST_TEXT {
                    break;
                }
            }
            self.line = self.text(line)?;
            self.stale = false;
        }
        Ok(self.line.clone())
    }

    fn field_number(v: &Value) -> Res<usize> {
        let n = number(v);
        if n < 0.0 || n > MOST_FIELDS as f64 || n.is_nan() { Err(format!("${} can't be a field", n as i64)) } else { Ok(n as usize) }
    }

    async fn get_field(&mut self, n: &Value) -> Res<Value> {
        let n = Self::field_number(n)?;
        if n == 0 {
            let line = self.whole_line()?;
            return Ok(looks(&line.it).map_or_else(|| Value::Text(line.clone()), |n| Value::Both(line.clone(), n)));
        }
        self.fields().await?;
        Ok(self.fields.get(n - 1).cloned().unwrap_or_default())
    }

    async fn set_field(&mut self, n: &Value, v: &Value) -> Res<()> {
        if matches!(v, Value::Same) {
            return Ok(());
        }
        let n = Self::field_number(n)?;
        if n == 0 {
            let line = self.string(v)?;
            return self.set_line(&line);
        }
        self.fields().await?;
        if self.fields.len() < n {
            self.fields.resize(n, Value::None);
            self.globals[NF] = Value::Number(n as f64);
        }
        self.fields[n - 1] = v.clone();
        self.stale = true;
        Ok(())
    }

    fn regex(&mut self, pattern: String) -> Res<Rc<Regex>> {
        if let Some((_, r)) = self.regexes.iter().find(|r| r.0 == pattern) {
            return Ok(r.clone());
        }
        let r = Rc::new(Regex::awk(&pattern)?);
        if self.regexes.len() == 20 {
            self.regexes.remove(0);
        }
        self.regexes.push((pattern, r.clone()));
        Ok(r)
    }

    fn pattern(&mut self, known: Option<usize>) -> Res<Rc<Regex>> {
        match known {
            Some(i) => Ok(self.p.patterns[i].clone()),
            None => {
                let pattern = self.pop_text()?;
                self.regex(pattern)
            }
        }
    }

    /// The next record out of the files that were named.
    async fn record(&mut self) -> Res<Option<String>> {
        loop {
            if self.now.is_none() {
                match self.sources.next() {
                    None => return Ok(None),
                    Some(Source::Set(name, value)) => {
                        self.assign(&name, &value)?;
                        continue;
                    }
                    Some(Source::File(name, input)) => {
                        self.now = Some(Texts::on(input));
                        self.rest.clear();
                        self.globals[FILENAME] = Value::Text(self.text(name)?);
                        self.globals[FNR] = Value::Number(0.0);
                    }
                }
            }
            let rs = self.global(RS)?;
            let Some(texts) = &mut self.now else { continue };
            let found = match rs.chars().next() {
                Some('\n') => texts.next().await?,
                None => {
                    let mut all: Option<String> = None;
                    while let Some(line) = texts.next().await? {
                        match &mut all {
                            None if line.is_empty() => (),
                            None => all = Some(line),
                            Some(_) if line.is_empty() => break,
                            Some(all) => {
                                all.push('\n');
                                *all += &line;
                                if all.len() > MOST_TEXT {
                                    return Err("that is too much text for one record".into());
                                }
                            }
                        }
                    }
                    all
                }
                Some(c) => loop {
                    if let Some(i) = self.rest.find(c) {
                        let record = self.rest[..i].into();
                        self.rest.drain(..i + c.len_utf8());
                        break Some(record);
                    }
                    match texts.next().await? {
                        Some(line) => {
                            self.rest += &line;
                            if !(texts.is_last().await? && texts.open) {
                                self.rest.push('\n');
                            }
                            if self.rest.len() > MOST_TEXT {
                                return Err("that is too much text for one record".into());
                            }
                        }
                        // A line feed at the end is none more.
                        None if self.rest.is_empty() || self.rest == "\n" => break None,
                        None => break Some(take(&mut self.rest)),
                    }
                },
            };
            match found {
                Some(record) => {
                    for i in [NR, FNR] {
                        self.globals[i] = Value::Number(number(&self.globals[i]) + 1.0);
                    }
                    return Ok(Some(record));
                }
                None => self.now = None,
            }
        }
    }

    fn assign(&mut self, name: &str, value: &str) -> Res<()> {
        // One that the program never names is of no use.
        if let Some(i) = self.p.globals.iter().position(|g| g == name) {
            self.globals[i] = self.outside(&joined(unescape(value)))?;
        }
        Ok(())
    }

    /// `printf` and `sprintf` of the last `n` values.
    fn formatted(&mut self, n: usize) -> Res<String> {
        let args = self.stack.split_off(self.stack.len().saturating_sub(n));
        let pattern = self.string(args.first().unwrap_or(&Value::None))?;
        let (mut out, mut rest, mut args) = (String::new(), pattern.chars().peekable(), args.iter().skip(1));
        while let Some(c) = rest.next() {
            if out.len() > MOST_TEXT {
                return Err("printf: that is too much text".into());
            }
            if c != '%' {
                out.push(c);
                continue;
            }
            if rest.next_if_eq(&'%').is_some() {
                out.push('%');
                continue;
            }
            let spec = Spec::read(&mut rest, || args.next().map_or(0, |v| number(v) as i64));
            let arg = args.next().cloned().unwrap_or_default();
            out += &match spec.kind {
                's' => spec.text(&self.string(&arg)?),
                'c' => match &arg {
                    Value::Number(n) => spec.text(&String::from(char::from_u32(*n as u32).unwrap_or('?'))),
                    v => spec.text(&self.string(v)?.chars().take(1).collect::<String>()),
                },
                'd' | 'i' | 'u' | 'x' | 'X' | 'o' => spec.whole(number(&arg) as i64),
                'e' | 'f' | 'g' | 'E' | 'F' | 'G' => spec.real(number(&arg)),
                c => return Err(format!("printf: %{c} isn't known")),
            };
        }
        Ok(out)
    }

    fn math(&self, math: Math, a: f64, b: f64) -> Res<f64> {
        Ok(match math {
            Math::Add => a + b,
            Math::Less => a - b,
            Math::Times => a * b,
            Math::By | Math::Rest if b == 0.0 => return Err("can't divide by 0".into()),
            Math::By => a / b,
            Math::Rest => a % b,
            Math::Power => power(a, b),
        })
    }

    fn compare(&self, a: &Value, b: &Value) -> Res<Option<Ordering>> {
        let is_number = |v: &Value| matches!(v, Value::Number(_) | Value::Both(..) | Value::None);
        if is_number(a) && is_number(b) {
            return Ok(number(a).partial_cmp(&number(b)));
        }
        Ok(Some(self.string(a)?.cmp(&self.string(b)?)))
    }

    async fn own(&mut self, name: &str, n: usize) -> Res<Value> {
        let mut args = self.stack.split_off(self.stack.len().saturating_sub(n)).into_iter();
        let first = args.next();
        let x = first.as_ref().map_or(0.0, number);
        Ok(match name {
            "length" => match first {
                Some(Value::Array(m)) => Value::Number(m.borrow().len() as f64),
                Some(v) => Value::Number(self.string(&v)?.chars().count() as f64),
                None => Value::Number(self.whole_line()?.it.chars().count() as f64),
            },
            "substr" => {
                let text = self.string(&first.unwrap_or_default())?;
                let round = |n: f64| floor(n + 0.5);
                let from = round(args.next().as_ref().map_or(1.0, number));
                let end = args.next().map_or(f64::INFINITY, |n| from + round(number(&n)));
                let skip = from.max(1.0);
                let len = (end - skip).max(0.0);
                Value::Text(self.text(text.chars().skip(skip as usize - 1).take(len as usize).collect())?)
            }
            "index" => {
                let (text, find) = (self.string(&first.unwrap_or_default())?, self.string(&args.next().unwrap_or_default())?);
                Value::Number(text.find(&find).map_or(0, |i| text[..i].chars().count() + 1) as f64)
            }
            "tolower" => Value::Text(self.text(self.string(&first.unwrap_or_default())?.to_lowercase())?),
            "toupper" => Value::Text(self.text(self.string(&first.unwrap_or_default())?.to_uppercase())?),
            "int" => Value::Number(if x.abs() < 9e18 { (x as i64) as f64 } else { x }),
            "sqrt" => Value::Number(sqrt(x)),
            "exp" => Value::Number(exp(x)),
            "log" => Value::Number(log(x)),
            "sin" => Value::Number(sin(x)),
            "cos" => Value::Number(sin(x + core::f64::consts::FRAC_PI_2)),
            "atan2" => Value::Number(atan2(x, args.next().as_ref().map_or(0.0, number))),
            "rand" => {
                self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                Value::Number((self.seed >> 11) as f64 / (1u64 << 53) as f64)
            }
            "srand" => {
                let new = match first {
                    Some(_) => x,
                    None => self.ctx.now(|w| w.now()).await as f64,
                };
                self.seed = (new as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                Value::Number(core::mem::replace(&mut self.told, new))
            }
            "close" => {
                let name = self.string(&first.unwrap_or_default())?;
                let n = self.files.len();
                self.files.retain(|f| f.0 != name);
                match self.outlets.iter().position(|o| o.0 == name) {
                    Some(i) => Value::Number(f64::from(self.outlets.remove(i).1.end().await?)),
                    None => Value::Number(if self.files.len() < n { 0.0 } else { -1.0 }),
                }
            }
            "system" => {
                let line = self.string(&first.unwrap_or_default())?;
                Value::Number(f64::from(self.outlet(line, "|")?.end().await?))
            }
            _ => Value::Number(0.0),
        })
    }

    async fn swaps(&mut self, all: bool, known: Option<usize>) -> Res<()> {
        let r = self.pattern(known)?;
        let (with, text) = (self.pop_text()?, self.pop_text()?);
        let chars: Vec<char> = text.chars().collect();
        let (mut out, mut from, mut at, mut n) = (String::new(), 0, 0, 0);
        while at <= chars.len() {
            let Some(hit) = r.find(&chars, at, &mut self.desk).await else { break };
            let (start, end) = hit.all();
            // Nothing, right behind a hit, is none.
            if !(start == end && n > 0 && start == from) {
                n += 1;
                out.extend(&chars[from..start]);
                let mut rest = with.chars().peekable();
                while let Some(c) = rest.next() {
                    match c {
                        '\\' if rest.next_if_eq(&'&').is_some() => out.push('&'),
                        '\\' if rest.next_if_eq(&'\\').is_some() => out.push('\\'),
                        '&' => out.extend(&chars[start..end]),
                        c => out.push(c),
                    }
                }
                from = end;
                if !all {
                    break;
                }
            }
            at = if start == end { end + 1 } else { end };
            if out.len() > MOST_TEXT {
                return Err("sub: that is too much text".into());
            }
        }
        if n == 0 {
            self.push(Value::Same)?;
        } else {
            out.extend(&chars[from..]);
            let out = self.text(out)?;
            self.push(Value::Text(out))?;
        }
        self.push(Value::Number(n as f64))
    }

    fn outlet(&self, name: String, sign: &str) -> Res<Outlet> {
        if sign != "|" && name != "/dev/stderr" {
            return Ok(Outlet::file(&self.ctx, name, sign == ">>"));
        }
        let runs = &self.ctx.inner.as_ref().ok_or("commands don't go here")?.runs;
        Ok(Outlet::command(runs, if sign == "|" { name } else { "cat >&2".into() }, self.mouth.clone()))
    }

    fn many(&self) -> Res<()> {
        if self.files.len() + self.outlets.len() == 20 { Err("more than 20 files. close(name) ends one".into()) } else { Ok(()) }
    }

    async fn tell(&mut self, text: &str) -> Res<()> {
        match self.to.take().and_then(|i| self.outlets.get_mut(i)) {
            Some((_, outlet)) => outlet.add(text.as_bytes()).await,
            None => {
                self.mouth.say(text).await;
                Ok(())
            }
        }
    }

    async fn getline(&mut self, from: Option<bool>) -> Res<()> {
        let line = if let Some(command) = from {
            let name = self.pop_text()?;
            let i = match self.files.iter().position(|f| f.0 == name) {
                Some(i) => i,
                None => {
                    self.many()?;
                    let texts = if command {
                        let (runs, line) = (self.ctx.inner.as_ref().ok_or("commands don't go here")?.runs.clone(), name.clone());
                        let said: Input = made(|mouth| async move { runs(line, crate::commands::none(), mouth).await.map(|_| ()) });
                        Some(Texts::on(said))
                    } else {
                        let found = self.ctx.look(&self.ctx.whole(&name)).await.ok().flatten().filter(|f| !f.is_folder());
                        found.map(|f| Files::of(&self.ctx, vec![f])).transpose()?.map(Texts::on)
                    };
                    self.files.push((name, texts));
                    self.files.len() - 1
                }
            };
            match &mut self.files[i].1 {
                Some(texts) => texts.next().await?.ok_or(0.0),
                None => Err(-1.0),
            }
        } else {
            self.record().await?.ok_or(0.0)
        };
        match line {
            Ok(line) => {
                let line = self.outside(&line)?;
                self.push(line)?;
                self.push(Value::Number(1.0))
            }
            Err(n) => {
                self.push(Value::Same)?;
                self.push(Value::Number(n))
            }
        }
    }

    /// From this step on, up to its end.
    async fn run(&mut self, start: usize) -> Res<End> {
        let mut i = start;
        loop {
            self.worked += 1;
            if self.worked >= AT_ONCE {
                self.worked = 0;
                pause().await;
            }
            let op = self.p.ops[i].clone();
            i += 1;
            match op {
                Op::Number(n) => self.push(Value::Number(n))?,
                Op::Text(t) => {
                    let text = self.text((*self.p.texts[t]).into())?;
                    self.push(Value::Text(text))?;
                }
                Op::Get(v) => {
                    if v == Var(NF, false) {
                        self.fields().await?;
                    }
                    let value = self.slot(v).clone();
                    self.push(value)?;
                }
                Op::Array(v) => {
                    let map = match self.slot(v) {
                        // It gives an error there.
                        Value::Array(_) | Value::None => Value::Array(self.map(v)?),
                        other => other.clone(),
                    };
                    self.push(map)?;
                }
                Op::Set(v) => {
                    let value = self.stack.last().cloned().unwrap_or_default();
                    self.set(v, value).await?;
                }
                Op::SetAt(v) => {
                    let value = self.pop();
                    let at = self.pop_text()?;
                    if !matches!(value, Value::Same) {
                        let map = self.map(v)?;
                        self.put(&map, &at, value.clone())?;
                    }
                    self.push(value)?;
                }
                Op::SetField => {
                    let value = self.pop();
                    let n = self.pop();
                    self.set_field(&n, &value).await?;
                    self.push(value)?;
                }
                Op::GetAt(v) => {
                    let at = self.pop_text()?;
                    let map = self.map(v)?;
                    let known = map.borrow().get(&key(&at)).map(|v| v.0.clone());
                    let value = match known {
                        Some(value) => value,
                        // To ask for it makes it.
                        None => {
                            self.put(&map, &at, Value::None)?;
                            Value::None
                        }
                    };
                    self.push(value)?;
                }
                Op::GetField => {
                    let n = self.pop();
                    let value = self.get_field(&n).await?;
                    self.push(value)?;
                }
                Op::Key(n) => {
                    let by = self.global(SUBSEP)?;
                    let all = self.stack.split_off(self.stack.len() - n);
                    let all = all.iter().map(|v| self.string(v)).collect::<Res<Vec<_>>>()?;
                    let text = self.text(all.join(&by))?;
                    self.push(Value::Text(text))?;
                }
                Op::Step(v, by, behind) => {
                    if v == Var(NF, false) {
                        self.fields().await?;
                    }
                    let old = number(self.slot(v));
                    self.set(v, Value::Number(old + by)).await?;
                    self.push(Value::Number(if behind { old } else { old + by }))?;
                }
                Op::StepAt(v, by, behind) => {
                    let at = self.pop_text()?;
                    let map = self.map(v)?;
                    let old = map.borrow().get(&key(&at)).map_or(0.0, |v| number(&v.0));
                    self.put(&map, &at, Value::Number(old + by))?;
                    self.push(Value::Number(if behind { old } else { old + by }))?;
                }
                Op::StepField(by, behind) => {
                    let n = self.pop();
                    let old = number(&self.get_field(&n).await?);
                    self.set_field(&n, &Value::Number(old + by)).await?;
                    self.push(Value::Number(if behind { old } else { old + by }))?;
                }
                Op::In(v) => {
                    let at = self.pop_text()?;
                    let has = self.map(v)?.borrow().contains_key(&key(&at));
                    self.push(Value::Number(has as u8 as f64))?;
                }
                Op::Delete(v) => {
                    let at = self.pop_text()?;
                    self.map(v)?.borrow_mut().remove(&key(&at));
                }
                Op::Clear(v) => forget(&self.map(v)?).await,
                Op::Math(math) => {
                    let (b, a) = (self.pop(), self.pop());
                    let n = self.math(math, number(&a), number(&b))?;
                    self.push(Value::Number(n))?;
                }
                Op::Compare(sign) => {
                    let (b, a) = (self.pop(), self.pop());
                    let order = self.compare(&a, &b)?;
                    let yes = match sign {
                        "==" => order == Some(Ordering::Equal),
                        "!=" => order != Some(Ordering::Equal),
                        "<" => order == Some(Ordering::Less),
                        ">" => order == Some(Ordering::Greater),
                        "<=" => matches!(order, Some(Ordering::Less | Ordering::Equal)),
                        _ => matches!(order, Some(Ordering::Greater | Ordering::Equal)),
                    };
                    self.push(Value::Number(yes as u8 as f64))?;
                }
                Op::Join => {
                    let (b, a) = (self.pop_text()?, self.pop_text()?);
                    self.worked += (a.len() + b.len()) / 256;
                    let text = self.text(a + &b)?;
                    self.push(Value::Text(text))?;
                }
                Op::Fits(known, not) => {
                    let r = self.pattern(known)?;
                    let text: Vec<char> = self.pop_text()?.chars().collect();
                    let fits = r.find(&text, 0, &mut self.desk).await.is_some();
                    self.push(Value::Number((fits != not) as u8 as f64))?;
                }
                Op::Not => {
                    let v = self.pop();
                    self.push(Value::Number(!is_true(&v) as u8 as f64))?;
                }
                Op::Minus => {
                    let v = self.pop();
                    self.push(Value::Number(-number(&v)))?;
                }
                Op::Plus => {
                    let v = self.pop();
                    self.push(Value::Number(number(&v)))?;
                }
                Op::Bool => {
                    let v = self.pop();
                    self.push(Value::Number(is_true(&v) as u8 as f64))?;
                }
                Op::Twice => {
                    let v = self.stack.last().cloned().unwrap_or_default();
                    self.push(v)?;
                }
                Op::Swap => {
                    let n = self.stack.len();
                    self.stack.swap(n - 1, n - 2);
                }
                Op::Under => {
                    // a b c: c a b
                    let n = self.stack.len();
                    self.stack[n - 3..].rotate_right(1);
                }
                Op::Drop => drop(self.pop()),
                Op::Jump(to) => i = to,
                Op::If(to) => {
                    if is_true(&self.pop()) {
                        i = to;
                    }
                }
                Op::IfNot(to) => {
                    if !is_true(&self.pop()) {
                        i = to;
                    }
                }
                Op::Call(f, n) => {
                    if self.frames.len() == MOST_CALLS {
                        return Err(format!("more than {MOST_CALLS} functions inside each other"));
                    }
                    let (start, names) = self.p.functions[f];
                    let args = self.stack.split_off(self.stack.len() - n);
                    let base = self.locals.len();
                    self.locals.extend(args);
                    self.locals.resize(base + names, Value::None);
                    self.frames.push(Frame { back: i, base, each: self.each.len() });
                    i = start;
                }
                Op::Return => {
                    let Some(f) = self.frames.pop() else { return Ok(End::Over) };
                    self.locals.truncate(f.base);
                    self.each.truncate(f.each);
                    i = f.back;
                }
                Op::Own("sprintf", n) => {
                    let text = self.formatted(n)?;
                    let text = self.text(text)?;
                    self.push(Value::Text(text))?;
                }
                Op::Own(name, n) => {
                    let v = self.own(name, n).await?;
                    self.push(v)?;
                }
                Op::Split(v, known, by) => {
                    let (r, fs) = match (known, by) {
                        (Some(i), _) => (Some(self.p.patterns[i].clone()), String::new()),
                        (None, true) => (None, self.pop_text()?),
                        _ => (None, self.global(FS)?),
                    };
                    let text = self.pop_text()?;
                    let all = self.pieces(&text, r, &fs).await?;
                    let map = self.map(v)?;
                    forget(&map).await;
                    let n = all.len();
                    for (i, piece) in all.into_iter().enumerate() {
                        self.put(&map, &format!("{}", i + 1), piece)?;
                    }
                    self.worked += n;
                    self.push(Value::Number(n as f64))?;
                }
                Op::Swaps(all, known) => self.swaps(all, known).await?,
                Op::Match(known) => {
                    let r = self.pattern(known)?;
                    let text: Vec<char> = self.pop_text()?.chars().collect();
                    let (at, len) = r.find(&text, 0, &mut self.desk).await.map_or((0.0, -1.0), |h| (h.all().0 as f64 + 1.0, (h.all().1 - h.all().0) as f64));
                    self.globals[RSTART] = Value::Number(at);
                    self.globals[RLENGTH] = Value::Number(len);
                    self.push(Value::Number(at))?;
                }
                Op::Getline(from) => self.getline(from).await?,
                Op::To(sign) => {
                    let name = self.pop_text()?;
                    let i = self.outlets.iter().position(|o| o.0 == name);
                    if i.is_none() && !(sign != "|" && matches!(name.as_str(), "/dev/stdout" | "-")) {
                        self.many()?;
                        let outlet = self.outlet(name.clone(), sign)?;
                        self.outlets.push((name, outlet));
                        self.to = Some(self.outlets.len() - 1);
                    } else {
                        self.to = i;
                    }
                }
                Op::Print(0) => {
                    let line = self.whole_line()?.it.clone() + &self.global(ORS)?;
                    self.tell(&line).await?;
                }
                Op::Print(n) => {
                    let all = self.stack.split_off(self.stack.len() - n);
                    let all = all.iter().map(|v| self.string_by(v, OFMT)).collect::<Res<Vec<_>>>()?;
                    let line = all.join(&self.global(OFS)?) + &self.global(ORS)?;
                    self.tell(&line).await?;
                }
                Op::Printf(n) => {
                    let text = self.formatted(n)?;
                    self.tell(&text).await?;
                }
                Op::Each(v) => {
                    let map = self.map(v)?;
                    let keys: Vec<Rc<str>> = map.borrow().keys().map(|k| k.1.clone()).collect();
                    self.worked += keys.len() / 16;
                    self.each.push(keys.into_iter());
                }
                Op::NextKey(end) => match self.each.last_mut().and_then(Iterator::next) {
                    Some(key) => {
                        let v = self.outside(&key)?;
                        self.push(v)?;
                    }
                    None => i = end,
                },
                Op::EachEnd => drop(self.each.pop()),
                Op::IsOn(n) => self.push(Value::Number(self.on[n] as u8 as f64))?,
                Op::SetOn(n, on) => self.on[n] = on,
                Op::NextFile => {
                    self.now = None;
                    self.clean();
                    return Ok(End::Over);
                }
                Op::Next | Op::Stop => {
                    self.clean();
                    return Ok(End::Over);
                }
                Op::Exit => {
                    let code = number(&self.pop());
                    if code >= 0.0 {
                        self.code = code as i32 & 0xFF;
                    }
                    self.clean();
                    return Ok(End::Exit);
                }
            }
        }
    }

    /// Nothing is left of what was in between.
    fn clean(&mut self) {
        self.stack.clear();
        self.locals.clear();
        self.frames.clear();
        self.each.clear();
    }

    async fn all(&mut self) -> Res<()> {
        let mut ends = matches!(self.run(self.p.begin).await?, End::Exit);
        if let Some(each) = self.p.each {
            while !ends && let Some(line) = self.record().await? {
                self.set_line(&line)?;
                ends = matches!(self.run(each).await?, End::Exit);
            }
            if let Some(end) = self.p.end {
                self.run(end).await?;
            }
        }
        if self.code != 0 {
            self.ctx.code(self.code);
        }
        Ok(())
    }
}

/// `values`: what `-v` and `-F` said. `words`: all behind the program.
pub async fn run(ctx: Ctx, program: Program, sources: Vec<Source>, values: Vec<(String, String)>, words: Vec<String>, mouth: Mouth) -> Res<()> {
    let purse = Purse::default();
    let empty = Kept::new(String::new(), purse.take(0)?);
    let mut m = Machine {
        ctx, mouth, purse, globals: vec![Value::None; program.globals.len()], locals: Vec::new(), stack: Vec::new(), frames: Vec::new(), each: Vec::new(), on: vec![false; program.ranges], line: empty, fields: Vec::new(),
        split: false, stale: false, sources: sources.into_iter(), now: None, rest: String::new(), files: Vec::new(), outlets: Vec::new(), to: None, regexes: Vec::new(), desk: Desk::default(), seed: 1, told: 0.0, code: 0, worked: 0, p: program,
    };
    for (i, text) in [(FS, " "), (OFS, " "), (ORS, "\n"), (RS, "\n"), (SUBSEP, "\x1C"), (CONVFMT, "%.6g"), (OFMT, "%.6g")] {
        m.globals[i] = Value::Text(m.text(text.into())?);
    }
    for i in [NR, NF, FNR] {
        m.globals[i] = Value::Number(0.0);
    }
    let [argc, argv, environ] = ["ARGC", "ARGV", "ENVIRON"].map(|name| m.p.globals.iter().position(|g| g == name).map(|i| Var(i, false)));
    if let Some(var) = argc {
        *m.slot(var) = Value::Number(words.len() as f64 + 1.0);
    }
    let lines = m.ctx.inner.as_ref().map(|i| i.exported.clone()).unwrap_or_default();
    let exported: Vec<(String, String)> = lines.iter().filter_map(|l| l.split_once('=')).map(|(n, v)| (n.into(), v.into())).collect();
    let words = core::iter::once("awk".into()).chain(words).enumerate().map(|(i, w)| (format!("{i}"), w)).collect();
    for (var, all) in [(argv, words), (environ, exported)] {
        // Only if the program uses it as an array.
        let Some(var) = var else { continue };
        let map = m.map(var)?;
        for (at, text) in all {
            let value = m.outside(&text)?;
            m.put(&map, &at, value)?;
        }
    }
    for (name, value) in values {
        m.assign(&name, &value)?;
    }
    let mut done = m.all().await;
    for (_, outlet) in take(&mut m.outlets) {
        done = done.and(outlet.end().await.map(|_| ()));
    }
    let done = done.map_err(|why| format!("awk: {why}"));
    for v in take(&mut m.globals) {
        if let Value::Array(map) = v {
            forget(&map).await;
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        for x in [0.001, 0.5, 1.0, 2.0, 25.0, 1e10, 3.7e-9] {
            assert!((sqrt(x) - x.sqrt()).abs() <= 1e-15 * x.sqrt() && (log(x) - x.ln()).abs() < 1e-13, "{x}");
        }
        for x in [-700.0, -20.0, -1.5, 0.0, 0.3, 1.0, 10.0, 700.0] {
            assert!((exp(x) / f64::exp(x) - 1.0).abs() < 1e-13 && (sin(x) - f64::sin(x)).abs() < 1e-12 && (atan(x) - f64::atan(x)).abs() < 1e-14, "{x}");
        }
    }

    #[test]
    fn broken_programs() {
        for p in ["{", "}", "{ print", "BEGIN", "BEGIN { x = }", "{ $ }", "/a", "\"a", "{ (1 }", "function", "function f(", "function f(a) { return a", "{ f(1) }", "{ break }", "{ a[ }", "{ for (", "{ for (i in", "return", "{ split(1, 2) }", "{ 1 = 2 }", "{ system() }", "{ print > }", "{ print | }", "{ \"x\" | }", "/(/", "@", "{ (1, 2) }", "{ getline <", "\\", "{ x[1", "do"] {
            assert!(parse(p).is_err(), "{p}");
        }
        assert!(parse(&(String::from("{ x = ") + &"(".repeat(5000))).is_err());
        assert!(parse(&(String::from("BEGIN ") + &"{".repeat(5000))).is_err());
        assert!(parse(&(String::from("{ x = ") + &"- ".repeat(5000))).is_err());
        assert!(parse(&(String::from("{ x = 1") + &" ^ 1".repeat(5000))).is_err());
        for more in [" + 1", " 1", " && 1", " ~ 1", " in a"] {
            assert!(parse(&(String::from("{ x = 1") + &more.repeat(50_000))).is_err());
        }
        let program = "function f(a, b) { a[b]++; return b ~ /x[/]y/ } BEGIN { for (k in z) if (f(z, k)) { print k > 1 } } $1 == \"a\", /b/ { sub(/a/, \"&\\\\&\", $2); print; next } END { do i++; while (i < 3); printf(\"%d\\n\", i) }";
        // Cut off anywhere: no panic.
        (0..program.len()).for_each(|i| drop(parse(&program[..i])));
    }
}
