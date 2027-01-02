//! Scripts as POSIX writes them, read into a tree. Flyback's own on top: `fn name(a b) { }`, and numbers as the C64 has them (`$0400`).

use alloc::{boxed::Box, format, rc::Rc, string::String, vec, vec::Vec};
use core::mem::take;

pub type List = Vec<Chain>;

/// Pipelines with `&&` and `||` between them.
#[derive(Debug)]
pub struct Chain {
    pub first: Pipeline,
    /// True: only if the one before went well.
    pub rest: Vec<(bool, Pipeline)>,
}

#[derive(Debug)]
pub struct Pipeline {
    pub not: bool,
    pub stages: Vec<Rc<Stage>>,
}

#[derive(Debug)]
pub struct Stage {
    /// Where it stands in the script.
    pub line: u32,
    pub command: Command,
    pub redirects: Vec<Redirect>,
}

#[derive(Debug)]
pub enum Command {
    Simple { assigns: Vec<Assign>, words: Vec<Word> },
    If { arms: Vec<(Rc<List>, Rc<List>)>, or_else: Option<Rc<List>> },
    /// `None`: `$@`.
    For { name: String, words: Option<Vec<Word>>, body: Rc<List> },
    /// `for ((start; test; step))`
    Count { parts: [Word; 3], body: Rc<List> },
    While { until: bool, test: Rc<List>, body: Rc<List> },
    Case { word: Word, arms: Vec<(Vec<Word>, Rc<List>, After)> },
    Group(Rc<List>),
    Sub(Rc<List>),
    Function(String, Rc<Function>),
    /// `(( ))`
    Math(Word),
    /// `[[ ]]`
    Test(Test),
}

/// `name=word`; `adds`: `name+=word`.
#[derive(Debug)]
pub struct Assign {
    pub name: String,
    pub adds: bool,
    pub word: Word,
}

/// How it goes on behind an arm of `case`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// `;;`
    End,
    /// `;&`: with the commands of the next one.
    Through,
    /// `;;&`: looks at the next ones, too.
    Look,
}

/// What stands in `[[ ]]`: words that are neither split nor patterns, but for the right side of `==`.
#[derive(Debug)]
pub enum Test {
    Words(Vec<Word>),
    Not(Box<Test>),
    /// True: `&&`.
    Both(bool, Box<Test>, Box<Test>),
}

#[derive(Debug)]
pub struct Function {
    /// Names for `$1`, `$2` ...
    pub names: Vec<String>,
    pub body: Rc<Stage>,
    /// Bytes it needs, by and large.
    pub size: usize,
}

#[derive(Debug)]
pub enum Redirect {
    In(Word),
    /// `<<`: the text itself.
    Here(Word),
    Out(Word, bool),
    Error(Word, bool),
    /// `&>`: words and errors.
    Both(Word, bool),
    /// `2>&-`
    NoErrors,
    /// `>&-`
    NoOut,
    /// `2>&1`
    ErrorToOut,
    /// `>&2`
    OutToError,
    /// `>&1`
    Same,
    /// `3> file`, `3< file`
    On(u8, Box<Redirect>),
    /// `3>&1`: the first one is what the other one is now.
    Copy(u8, u8),
    /// `3>&-`
    Close(u8),
}

pub type Word = Vec<Piece>;

/// `quoted`: neither split nor a pattern.
#[derive(Debug)]
pub enum Piece {
    Text { text: String, quoted: bool },
    Value { name: String, how: How, quoted: bool },
    Run { list: Rc<List>, quoted: bool },
    Math { word: Word, quoted: bool },
}

#[derive(Debug)]
pub enum How {
    Plain,
    Length,
    /// `-`, `=`, `?`, `+`; true: also if it is empty.
    Else(char, bool, Word),
    Cut { end: bool, longest: bool, pattern: Word },
    /// As bash has them. `/`: the first place, all, only at the start (`#`) or the end (`%`).
    Swap { place: char, pattern: Word, with: Word },
    /// `:from:length`
    Part { from: Word, len: Option<Word> },
    /// `^` and `,`: large or small letters; true: all of them, not only the first.
    Letters { large: bool, all: bool },
}

const DEEPEST: usize = 40;
/// Letters of a script.
pub const LARGEST: usize = 64 * 1024;
/// Words, values and commands in it, and the bytes that each needs by and large.
const MOST_THINGS: usize = 30_000;
const THING: usize = 100;
/// Commands with `|` between them.
const MOST_STAGES: usize = 50;
const RESERVED: &[&str] = &["then", "elif", "else", "fi", "do", "done", "esac", "}"];

struct Parser {
    chars: Vec<char>,
    at: usize,
    depth: usize,
    things: usize,
    /// A typed line: a quote that is still open ends with it.
    typed: bool,
    /// Where the line ends whose `<<` were read last, and where it goes on behind their texts.
    here: Option<(usize, usize)>,
    /// The word that would end a text of `<<`, if it never came.
    waits: Option<String>,
    /// Where in the last word `{`, `,` and `}` stand outside of quotes.
    marks: Vec<usize>,
    /// A place and its line, to count on from there.
    line: (usize, usize),
}

/// The word that a typed line still waits for, to end a text of `<<`. It is empty if that is there, but what is around it isn't closed.
pub fn waits(text: &str) -> Option<String> {
    let mut p = Parser::new(text, true);
    p.list().err()?;
    let is_open = p.here.is_some() && p.peek().is_none();
    p.waits.or(is_open.then(String::new))
}

pub fn parse(text: &str, typed: bool) -> Result<List, String> {
    sized(text, typed).map(|(list, _)| list)
}

/// With the bytes that the tree needs, by and large.
pub fn sized(text: &str, typed: bool) -> Result<(List, usize), String> {
    if text.len() > LARGEST {
        return Err("too large for a script".into());
    }
    let mut p = Parser::new(text, typed);
    let list = p.list()?;
    match p.peek() {
        None => Ok((list, p.things * THING + text.len())),
        Some(')') => Err(p.says(") without (")),
        Some(';') => Err(p.says(";; belongs into case")),
        Some(_) => {
            let word = p.plain();
            let start = match word.as_str() {
                "then" | "elif" | "else" | "fi" => "if",
                "do" | "done" => "for or while",
                "esac" => "case",
                _ => "{",
            };
            Err(p.says(&format!("{word} without {start}")))
        }
    }
}

/// Whether `text` is a name for a value.
pub fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_alphabetic() || c == '_') && text.chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// Whether it belongs to the language.
pub fn is_reserved(word: &str) -> bool {
    RESERVED.contains(&word) || ["if", "while", "until", "for", "case", "in", "{", "!", "fn", "function", "[["].contains(&word)
}

/// The word if nothing in it is special.
pub fn bare(word: &Word) -> Option<&str> {
    match &word[..] {
        [Piece::Text { text, quoted: false }] => Some(text),
        _ => None,
    }
}

fn ends_word(c: char) -> bool {
    c.is_whitespace() || ";|&<>()".contains(c)
}

fn push(word: &mut Word, c: char, quoted: bool) {
    match word.last_mut() {
        Some(Piece::Text { text, quoted: q }) if *q == quoted => text.push(c),
        _ => word.push(Piece::Text { text: c.into(), quoted }),
    }
}

/// What the first `{ }` in the text of a word stands for, as bash has it. `marks`: where in it `{`, `,` and `}` stand outside of quotes.
fn braces(text: &[char], marks: &[usize], most: usize) -> Option<Result<Vec<Vec<char>>, ()>> {
    for (n, &open) in marks.iter().enumerate().filter(|m| text[*m.1] == '{') {
        let (mut depth, mut cuts) = (0, vec![open]);
        for &at in &marks[n..] {
            match text[at] {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ if depth == 1 => cuts.push(at),
                _ => (),
            }
            if depth == 0 {
                cuts.push(at);
                break;
            }
        }
        if depth > 0 {
            continue;
        }
        let close = cuts[cuts.len() - 1];
        let middles = if cuts.len() > 2 {
            cuts.windows(2).map(|c| text[c[0] + 1..c[1]].to_vec()).collect()
        } else {
            match range(&text[open + 1..close], most) {
                None => continue,
                Some(Err(())) => return Some(Err(())),
                Some(Ok(all)) => all,
            }
        };
        return Some(Ok(middles.into_iter().map(|middle| [&text[..open], &middle, &text[close + 1..]].concat()).collect()));
    }
    None
}

/// `1..9`, `01..10`, `a..e`, `0..10..2`
fn range(text: &[char], most: usize) -> Option<Result<Vec<Vec<char>>, ()>> {
    let number = |t: &[char]| {
        let digits = t.strip_prefix(&['-']).unwrap_or(t);
        if !(1..=9).contains(&digits.len()) {
            return None;
        }
        let n = digits.iter().try_fold(0, |n, c| Some(n * 10 + c.to_digit(10)? as i64))?;
        Some(if digits.len() < t.len() { -n } else { n })
    };
    let two = text.windows(2).position(|w| w == ['.', '.'])?;
    let (from, rest) = (&text[..two], &text[two + 2..]);
    let end = rest.windows(2).position(|w| w == ['.', '.']);
    let to = &rest[..end.unwrap_or(rest.len())];
    let step = end.map_or(Some(1), |e| number(&rest[e + 2..]))?.unsigned_abs().max(1);
    let (a, b, is_letter) = match (from, to) {
        ([a], [b]) if a.is_ascii_alphabetic() && b.is_ascii_alphabetic() => (*a as i64, *b as i64, true),
        _ => (number(from)?, number(to)?, false),
    };
    let steps = a.abs_diff(b) / step;
    if steps >= most as u64 {
        return Some(Err(()));
    }
    // As wide as the wider one, if one of them begins with a 0.
    let zero = |t: &[char]| matches!(t.strip_prefix(&['-']).unwrap_or(t), ['0', _, ..]);
    let width = if zero(from) || zero(to) { from.len().max(to.len()) } else { 0 };
    let all = (0..=steps).map(|n| {
        let at = if a <= b { a + (n * step) as i64 } else { a - (n * step) as i64 };
        if is_letter { vec![at as u8 as char] } else { format!("{at:0width$}").chars().collect() }
    });
    Some(Ok(all.collect()))
}

impl Parser {
    fn new(text: &str, typed: bool) -> Self {
        Self::within(text.chars().filter(|c| *c != '\r').collect(), 0, typed)
    }

    fn within(chars: Vec<char>, depth: usize, typed: bool) -> Self {
        Self { chars, at: 0, depth, things: 0, typed, here: None, waits: None, marks: Vec::new(), line: (0, 1) }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn ahead(&self, n: usize) -> Option<char> {
        self.chars.get(self.at + n).copied()
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = text.chars().enumerate().all(|(i, c)| self.ahead(i) == Some(c));
        if found {
            self.at += text.chars().count();
        }
        found
    }

    /// The line that it is in.
    fn line(&mut self) -> usize {
        let (from, line) = self.line;
        let breaks = |c: &[char]| c.iter().filter(|c| **c == '\n').count();
        let to = self.at.min(self.chars.len());
        let line = if to < from { line - breaks(&self.chars[to..from]) } else { line + breaks(&self.chars[from..to]) };
        self.line = (to, line);
        line
    }

    /// For what stands inside of it here.
    fn inner(&mut self, chars: Vec<char>, typed: bool) -> Self {
        Self { things: self.things, line: (0, self.line()), ..Self::within(chars, self.depth, typed) }
    }

    /// At what ends an arm of `case`.
    fn ends_arm(&self) -> bool {
        self.peek() == Some(';') && matches!(self.ahead(1), Some(';' | '&'))
    }

    fn says(&self, what: &str) -> String {
        let line = 1 + self.chars[..self.at.min(self.chars.len())].iter().filter(|c| **c == '\n').count();
        if self.typed { what.into() } else { format!("line {line}: {what}") }
    }

    /// One more word, value or command.
    fn thing(&mut self) -> Result<(), String> {
        self.things += 1;
        if self.things > MOST_THINGS { Err(self.says("too large for a script")) } else { Ok(()) }
    }

    fn deeper(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > DEEPEST { Err(self.says("too many things inside each other")) } else { Ok(()) }
    }

    fn blanks(&mut self) {
        loop {
            match self.peek() {
                Some('\\') if self.ahead(1) == Some('\n') => self.at += 2,
                Some('#') => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                Some(c) if c != '\n' && c.is_whitespace() => self.at += 1,
                _ => return,
            }
        }
    }

    fn lines(&mut self) {
        self.blanks();
        while self.peek() == Some('\n') {
            self.at = self.here.filter(|h| h.0 == self.at).map_or(self.at + 1, |h| h.1);
            self.blanks();
        }
    }

    /// The next word if it has nothing special in it; it is still there then.
    fn plain(&self) -> String {
        self.chars[self.at..].iter().copied().take_while(|c| !ends_word(*c)).collect()
    }

    fn word_is(&mut self, word: &str) -> bool {
        let found = self.plain() == word;
        if found {
            self.at += word.chars().count();
        }
        found
    }

    fn expect(&mut self, word: &str, of: &str) -> Result<(), String> {
        self.lines();
        let found = if word == ")" { self.eat(")") } else { self.word_is(word) };
        if found { Ok(()) } else { Err(self.says(&format!("{of}: {word} is missing"))) }
    }

    /// Up to a word or sign that ends it, which is still there.
    fn list(&mut self) -> Result<List, String> {
        let mut all = Vec::new();
        loop {
            self.lines();
            match self.peek() {
                None | Some(')') => return Ok(all),
                _ if self.ends_arm() => return Ok(all),
                Some(';') => return Err(self.says("a command is missing before ;")),
                _ if RESERVED.contains(&self.plain().as_str()) => return Ok(all),
                _ => (),
            }
            all.push(self.chain()?);
            self.blanks();
            match self.peek() {
                Some(';') if !self.ends_arm() => self.at += 1,
                Some('&') => return Err(self.says("&: one thing at a time, nothing goes on in the background")),
                Some('(') => return Err(self.says("( has to be in quotes here")),
                _ => (),
            }
        }
    }

    /// A list that has something in it.
    fn body(&mut self, of: &str) -> Result<Rc<List>, String> {
        self.deeper()?;
        let list = self.list()?;
        self.depth -= 1;
        if list.is_empty() { Err(self.says(&format!("{of}: a command is missing"))) } else { Ok(Rc::new(list)) }
    }

    fn chain(&mut self) -> Result<Chain, String> {
        let first = self.pipeline()?;
        let mut rest = Vec::new();
        loop {
            self.blanks();
            let and = self.eat("&&");
            if !and && !self.eat("||") {
                return Ok(Chain { first, rest });
            }
            self.lines();
            rest.push((and, self.pipeline()?));
        }
    }

    fn pipeline(&mut self) -> Result<Pipeline, String> {
        let not = self.word_is("!");
        self.blanks();
        let mut stages = Vec::new();
        loop {
            let mut stage = self.stage()?;
            self.blanks();
            if self.peek() != Some('|') || self.ahead(1) == Some('|') {
                stages.push(Rc::new(stage));
                return Ok(Pipeline { not, stages });
            }
            self.at += 1;
            // `|&`, as bash has it.
            if self.eat("&") {
                stage.redirects.push(Redirect::ErrorToOut);
            }
            stages.push(Rc::new(stage));
            self.lines();
            if stages.len() == MOST_STAGES {
                return Err(self.says(&format!("more than {MOST_STAGES} commands in a pipe")));
            }
        }
    }

    fn stage(&mut self) -> Result<Stage, String> {
        self.things += 2;
        self.thing()?;
        let line = self.line() as u32;
        let command = match self.plain().as_str() {
            "if" => self.choice()?,
            "for" => self.each()?,
            "while" | "until" => {
                let until = self.word_is("until");
                if !until {
                    self.word_is("while");
                }
                let of = if until { "until" } else { "while" };
                let test = self.body(of)?;
                Command::While { until, test, body: self.doing(of)? }
            }
            "case" => self.case()?,
            "{" => {
                self.at += 1;
                let list = self.body("{")?;
                self.expect("}", "{")?;
                Command::Group(list)
            }
            "fn" => {
                self.at += 2;
                self.blanks();
                self.function(true)?
            }
            // As bash has it, for scripts from there.
            "function" if self.ahead(8) == Some(' ') => {
                self.at += 8;
                self.function(false)?
            }
            "[[" => {
                self.at += 2;
                let test = self.either()?;
                self.expect("]]", "[[")?;
                Command::Test(test)
            }
            "" if self.peek() == Some('(') && self.ahead(1) == Some('(') && let Some(word) = self.math_alone() => Command::Math(word),
            "" if self.eat("(") => {
                let list = self.body("(")?;
                self.expect(")", "(")?;
                Command::Sub(list)
            }
            name if is_name(name) && self.is_function(name.chars().count()) => self.function(false)?,
            _ => return self.simple(line),
        };
        let mut redirects = Vec::new();
        loop {
            self.blanks();
            match self.redirect()? {
                Some(r) => redirects.push(r),
                None => return Ok(Stage { line, command, redirects }),
            }
        }
    }

    /// `(( ))`; `((a); b)` is something else.
    fn math_alone(&mut self) -> Option<Word> {
        let (at, things) = (self.at, self.things);
        self.at += 2;
        let word = self.math().ok();
        if word.is_none() {
            (self.at, self.things) = (at, things);
        }
        word
    }

    fn either(&mut self) -> Result<Test, String> {
        self.deeper()?;
        let mut left = self.both()?;
        while self.eat("||") {
            left = Test::Both(false, Box::new(left), Box::new(self.both()?));
            self.thing()?;
        }
        self.depth -= 1;
        self.lines();
        Ok(left)
    }

    fn both(&mut self) -> Result<Test, String> {
        let mut left = self.test()?;
        while self.eat("&&") {
            left = Test::Both(true, Box::new(left), Box::new(self.test()?));
            self.thing()?;
        }
        Ok(left)
    }

    fn test(&mut self) -> Result<Test, String> {
        self.lines();
        if self.word_is("!") {
            self.deeper()?;
            let test = self.test()?;
            self.depth -= 1;
            return Ok(Test::Not(Box::new(test)));
        }
        if self.eat("(") {
            let test = self.either()?;
            self.expect(")", "[[")?;
            self.lines();
            return Ok(test);
        }
        let mut words = Vec::new();
        loop {
            self.blanks();
            let sign = self.peek().filter(|c| matches!(c, '<' | '>') && words.len() == 1);
            words.push(match sign {
                Some(c) => {
                    self.at += 1;
                    vec![Piece::Text { text: c.into(), quoted: true }]
                }
                // Behind =~ stands a pattern with ( and |.
                None if words.len() == 2 && bare(&words[1]) == Some("=~") => self.until(char::is_whitespace)?,
                None => self.argument()?,
            });
            self.lines();
            if self.plain() == "]]" || words.len() == 3 || matches!(self.peek(), None | Some('&' | '|' | ')')) {
                return Ok(Test::Words(words));
            }
        }
    }

    /// `()` behind the name.
    fn is_function(&self, name: usize) -> bool {
        let mut rest = self.chars[self.at + name..].iter().filter(|c| **c != ' ');
        rest.next() == Some(&'(') && rest.next() == Some(&')')
    }

    fn choice(&mut self) -> Result<Command, String> {
        self.word_is("if");
        let mut arms = Vec::new();
        loop {
            let test = self.body("if")?;
            self.expect("then", "if")?;
            arms.push((test, self.body("then")?));
            self.lines();
            if self.word_is("elif") {
                continue;
            }
            let or_else = if self.word_is("else") { Some(self.body("else")?) } else { None };
            self.expect("fi", "if")?;
            return Ok(Command::If { arms, or_else });
        }
    }

    fn doing(&mut self, of: &str) -> Result<Rc<List>, String> {
        self.expect("do", of)?;
        let body = self.body(of)?;
        self.expect("done", of)?;
        Ok(body)
    }

    fn name(&mut self, of: &str) -> Result<String, String> {
        self.blanks();
        let name = self.plain();
        if !is_name(&name) {
            return Err(self.says(&format!("{of}: a name is missing")));
        }
        self.at += name.chars().count();
        Ok(name)
    }

    fn each(&mut self) -> Result<Command, String> {
        self.word_is("for");
        self.blanks();
        if self.eat("((") {
            let all = self.math_text()?;
            let mut parts = all.split(|c| *c == ';');
            let (Some(a), Some(b), Some(c), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
                return Err(self.says("for: like ((i = 0; i < 5; i++))"));
            };
            let parts = [self.math_word(a.into())?, self.math_word(b.into())?, self.math_word(c.into())?];
            self.blanks();
            self.eat(";");
            return Ok(Command::Count { parts, body: self.doing("for")? });
        }
        let name = self.name("for")?;
        self.lines();
        let mut words = None;
        if self.word_is("in") {
            let mut all = Vec::new();
            self.blanks();
            while self.peek().is_some_and(|c| c != '\n' && c != ';') {
                let from = self.at;
                let word = self.argument()?;
                self.spread(from, word, &mut all)?;
                self.blanks();
            }
            words = Some(all);
        }
        self.blanks();
        self.eat(";");
        Ok(Command::For { name, words, body: self.doing("for")? })
    }

    fn case(&mut self) -> Result<Command, String> {
        self.word_is("case");
        self.blanks();
        let word = self.argument()?;
        self.expect("in", "case")?;
        let mut arms = Vec::new();
        loop {
            self.lines();
            if self.word_is("esac") {
                return Ok(Command::Case { word, arms });
            }
            if self.peek().is_none() {
                return Err(self.says("case: esac is missing"));
            }
            self.eat("(");
            let mut patterns = Vec::new();
            loop {
                self.blanks();
                patterns.push(self.argument()?);
                self.blanks();
                if !self.eat("|") {
                    break;
                }
            }
            self.expect(")", "case")?;
            self.deeper()?;
            let list = self.list()?;
            self.depth -= 1;
            self.lines();
            let after = [(";;&", After::Look), (";;", After::End), (";&", After::Through)].into_iter().find(|a| self.eat(a.0));
            arms.push((patterns, Rc::new(list), after.map_or(After::End, |a| a.1)));
            if after.is_none() {
                self.expect("esac", "case")?;
                return Ok(Command::Case { word, arms });
            }
        }
    }

    fn function(&mut self, names: bool) -> Result<Command, String> {
        let (at, things) = (self.at, self.things);
        let name = self.name("fn")?;
        self.blanks();
        let mut all = Vec::new();
        let open = self.eat("(");
        if !open && names {
            return Err(self.says(&format!("fn {name}: ( is missing")));
        }
        loop {
            self.lines();
            if !open || self.eat(")") {
                break;
            }
            let typed = self.plain();
            let name = typed.trim_end_matches(',');
            if !names || !is_name(name) {
                return Err(self.says(&format!("{}: names of values belong between ( and )", if names { "fn" } else { "()" })));
            }
            self.thing()?;
            all.push(name.into());
            self.at += typed.chars().count();
        }
        self.lines();
        if !matches!(self.plain().as_str(), "{" | "if" | "for" | "while" | "until" | "case") && self.peek() != Some('(') {
            return Err(self.says(&format!("{name}: {{ is missing")));
        }
        self.deeper()?;
        let body = Rc::new(self.stage()?);
        self.depth -= 1;
        Ok(Command::Function(name, Rc::new(Function { names: all, body, size: (self.things - things) * THING + self.at - at })))
    }

    fn redirect(&mut self) -> Result<Option<Redirect>, String> {
        let number = self.peek().filter(|_| matches!(self.ahead(1), Some('<' | '>'))).and_then(|c| c.to_digit(10)).map(|n| n as u8);
        self.at += number.is_some() as usize;
        if self.eat("&>") {
            let append = self.eat(">");
            self.blanks();
            return Ok(Some(Redirect::Both(self.file("&>")?, append)));
        }
        let reads = self.eat("<");
        if !reads && !self.eat(">") {
            return Ok(None);
        }
        let n = number.unwrap_or(!reads as u8);
        if self.eat("&") {
            let to = self.plain();
            // `>& file`, as csh and bash have it.
            if number.is_none() && !reads && !to.starts_with(|c: char| c == '-' || c.is_ascii_digit()) {
                self.blanks();
                return Ok(Some(Redirect::Both(self.file(">&")?, false)));
            }
            self.at += to.chars().count();
            let from = to.parse::<u8>().ok().filter(|n| *n < 10);
            return Ok(Some(match (n, from) {
                (0, None) if to == "-" => Redirect::In(vec![Piece::Text { text: "/dev/null".into(), quoted: true }]),
                (1, None) if to == "-" => Redirect::NoOut,
                (2, None) if to == "-" => Redirect::NoErrors,
                (n, None) if to == "-" => Redirect::Close(n),
                (2, Some(1)) => Redirect::ErrorToOut,
                (1, Some(2)) => Redirect::OutToError,
                (n, Some(from)) if n == from => Redirect::Same,
                (n, Some(from)) if n > 2 || from > 2 => Redirect::Copy(n, from),
                _ => return Err(self.says("like 2>&1, >&2 or 3>&1")),
            }));
        }
        let what = if reads {
            if self.eat("<<") {
                self.blanks();
                let mut word = self.file("<<<")?;
                push(&mut word, '\n', true);
                Redirect::Here(word)
            } else if self.eat("<") {
                self.here()?
            } else {
                if self.peek() == Some('>') {
                    return Err(self.says("a file is there for < or for >, not for both"));
                }
                self.blanks();
                Redirect::In(self.file("<")?)
            }
        } else {
            // `>|`: nothing is protected from >, so it is the same.
            let append = self.eat(">");
            if !append {
                self.eat("|");
            }
            self.blanks();
            let file = self.file(">")?;
            if n == 2 { Redirect::Error(file, append) } else { Redirect::Out(file, append) }
        };
        match (n, reads) {
            (0, true) | (1 | 2, false) => Ok(Some(what)),
            (0..3, _) => Err(self.says("0 is for <, 1 and 2 are for >")),
            _ => Ok(Some(Redirect::On(n, Box::new(what)))),
        }
    }

    /// Behind `<<`: the text begins in the next line, or behind that of the `<<` before.
    fn here(&mut self) -> Result<Redirect, String> {
        let tabs = self.eat("-");
        self.blanks();
        let (mut end, mut plain) = (String::new(), true);
        for piece in self.file("<<")? {
            let Piece::Text { text, quoted } = piece else { return Err(self.says("<<: only a plain word can end the text")) };
            end += &text;
            plain &= !quoted;
        }
        let line = self.chars[self.at..].iter().position(|c| *c == '\n').map_or(self.chars.len(), |i| self.at + i);
        let mut at = self.here.filter(|h| h.0 == line).map_or(line + 1, |h| h.1);
        let mut text = Vec::new();
        loop {
            let Some(rest) = self.chars.get(at..).filter(|r| !r.is_empty()) else {
                self.waits = Some(end.clone());
                return Err(self.says(&format!("<<: {end} is missing")));
            };
            let len = rest.iter().position(|c| *c == '\n').unwrap_or(rest.len());
            let mut found = &rest[..len];
            while let Some(('\t', behind)) = found.split_first().filter(|_| tabs) {
                found = behind;
            }
            at = (at + len + 1).min(self.chars.len());
            if found.iter().copied().eq(end.chars()) {
                break;
            }
            text.extend(found);
            text.push('\n');
        }
        self.here = Some((line, at));
        if !plain {
            return Ok(Redirect::Here(vec![Piece::Text { text: text.into_iter().collect(), quoted: true }]));
        }
        self.deeper()?;
        let mut word = Vec::new();
        let mut inner = self.inner(text, true);
        inner.quoted_up_to(None, &mut word)?;
        self.things = inner.things;
        self.depth -= 1;
        Ok(Redirect::Here(word))
    }

    fn file(&mut self, sign: &str) -> Result<Word, String> {
        if self.peek().is_none_or(ends_word) {
            return Err(self.says(&format!("{sign} which file?")));
        }
        self.word()
    }

    fn simple(&mut self, line: u32) -> Result<Stage, String> {
        let (mut assigns, mut words, mut redirects) = (Vec::new(), Vec::<Word>::new(), Vec::new());
        loop {
            self.blanks();
            if let Some(r) = self.redirect()? {
                redirects.push(r);
                continue;
            }
            if self.peek().is_none_or(ends_word) {
                break;
            }
            let from = self.at;
            let mut word = self.word()?;
            if words.is_empty()
                && let Some(Piece::Text { text, quoted: false }) = word.first_mut()
                && let Some((name, rest)) = text.split_once('=')
                && let bare = name.strip_suffix('+').unwrap_or(name)
                && is_name(bare)
            {
                let (adds, name) = (bare.len() < name.len(), bare.into());
                *text = rest.into();
                assigns.push(Assign { name, adds, word });
            } else {
                self.spread(from, word, &mut words)?;
            }
        }
        if words.is_empty() && assigns.is_empty() && redirects.is_empty() {
            let why = match self.peek() {
                Some('|') => "a command is missing beside |",
                Some('&') => "a command is missing beside &",
                Some('(') => "( has to be in quotes here",
                _ => "a command is missing",
            };
            return Err(self.says(why));
        }
        Ok(Stage { line, command: Command::Simple { assigns, words }, redirects })
    }

    /// The word that was read from there. `{a,b}` and `{1..9}` make several of it.
    fn spread(&mut self, from: usize, word: Word, words: &mut Vec<Word>) -> Result<(), String> {
        if self.marks.is_empty() {
            words.push(word);
            return Ok(());
        }
        let marks: Vec<usize> = take(&mut self.marks).into_iter().map(|m| m - from).collect();
        let mut left = vec![(self.chars[from..self.at].to_vec(), marks, word)];
        while let Some((text, marks, word)) = left.pop() {
            match braces(&text, &marks, MOST_THINGS.saturating_sub(self.things)) {
                None => words.push(word),
                Some(Err(())) => return Err(self.says("too many words in { }")),
                Some(Ok(some)) => {
                    for text in some.into_iter().rev() {
                        self.things += text.len() / THING;
                        let mut p = Self { line: (0, self.line()), ..Self::within(text, self.depth, self.typed) };
                        let word = p.word()?;
                        self.things += p.things;
                        self.thing()?;
                        left.push((p.chars, p.marks, word));
                    }
                }
            }
        }
        Ok(())
    }

    fn argument(&mut self) -> Result<Word, String> {
        match self.peek() {
            Some(c) if !ends_word(c) => self.word(),
            Some(c) if !c.is_whitespace() => Err(self.says(&format!("{c} has to be in quotes here"))),
            _ => Err(self.says("a word is missing")),
        }
    }

    fn word(&mut self) -> Result<Word, String> {
        self.marks.clear();
        self.until(ends_word)
    }

    /// Up to a character outside quotes that ends it.
    fn until(&mut self, ends: impl Fn(char) -> bool) -> Result<Word, String> {
        self.thing()?;
        let (mut word, mut marks) = (Vec::new(), take(&mut self.marks));
        let start = self.at;
        while let Some(c) = self.peek().filter(|c| !ends(*c)) {
            match c {
                '\\' => {
                    self.at += 1;
                    match self.peek() {
                        Some('\n') => (),
                        Some(c) => push(&mut word, c, true),
                        None => push(&mut word, '\\', true),
                    }
                    self.at += 1;
                }
                '\'' => {
                    let rest = &self.chars[self.at + 1..];
                    let end = rest.iter().position(|c| *c == '\'');
                    // In the middle of a typed word, and alone on its line, it is an apostrophe: `run Pirate's`.
                    if self.typed && self.at > start && self.chars[self.at - 1].is_alphanumeric() && !rest.iter().take_while(|c| **c != '\n').any(|c| *c == '\'') {
                        push(&mut word, '\'', true);
                        self.at += 1;
                        continue;
                    }
                    if end.is_none() && !self.typed {
                        return Err(self.says("a ' isn't closed"));
                    }
                    let len = end.unwrap_or(rest.len());
                    word.push(Piece::Text { text: rest[..len].iter().collect(), quoted: true });
                    self.at += 2 + len;
                    self.thing()?;
                }
                '"' => {
                    self.at += 1;
                    self.quoted(&mut word)?;
                }
                '$' if self.ahead(1) == Some('\'') => {
                    self.at += 2;
                    let mut text = String::new();
                    loop {
                        let c = self.peek().ok_or_else(|| self.says("a ' isn't closed"))?;
                        self.at += 1;
                        match c {
                            '\'' => break,
                            '\\' => {
                                let mut rest = self.chars[self.at..].iter().copied().peekable();
                                let left = rest.len();
                                crate::tools::escape(&mut rest, &mut text);
                                self.at += left - rest.len();
                            }
                            c => text.push(c),
                        }
                    }
                    word.push(Piece::Text { text: crate::tools::joined(text), quoted: true });
                    self.thing()?;
                }
                '$' => self.dollar(&mut word, false)?,
                '`' => self.old_run(&mut word, false)?,
                c => {
                    if matches!(c, '{' | ',' | '}') {
                        marks.push(self.at);
                    }
                    push(&mut word, c, false);
                    self.at += 1;
                }
            }
        }
        self.at = self.at.min(self.chars.len());
        // Not those of the words within it.
        self.marks = marks;
        // Most are one piece, and there are many.
        word.shrink_to_fit();
        Ok(word)
    }

    /// Behind a `"`, up to the next one.
    fn quoted(&mut self, word: &mut Word) -> Result<(), String> {
        self.quoted_up_to(Some('"'), word)
    }

    /// `None`: all there is.
    fn quoted_up_to(&mut self, end: Option<char>, word: &mut Word) -> Result<(), String> {
        self.thing()?;
        let line = self.at;
        // Also if there is nothing in it.
        word.push(Piece::Text { text: String::new(), quoted: true });
        loop {
            match self.peek() {
                None if self.typed => return Ok(()),
                None => {
                    self.at = line;
                    return Err(self.says("a \" isn't closed"));
                }
                c if c == end => {
                    self.at += 1;
                    return Ok(());
                }
                Some('\\') if self.ahead(1).is_some_and(|c| "$`\\\n".contains(c) || Some(c) == end) => {
                    if let Some(c) = self.ahead(1).filter(|c| *c != '\n') {
                        push(word, c, true);
                    }
                    self.at += 2;
                }
                Some('$') => self.dollar(word, true)?,
                Some('`') => self.old_run(word, true)?,
                Some(c) => {
                    push(word, c, true);
                    self.at += 1;
                }
            }
        }
    }

    fn old_run(&mut self, word: &mut Word, quoted: bool) -> Result<(), String> {
        let rest = &self.chars[self.at + 1..];
        let end = rest.iter().position(|c| *c == '`').ok_or_else(|| self.says("a ` isn't closed"))?;
        let text: String = rest[..end].iter().collect();
        self.at += end + 2;
        self.deeper()?;
        self.things += 1;
        let mut inner = self.inner(text.chars().collect(), self.typed);
        let list = inner.list()?;
        self.things = inner.things;
        self.depth -= 1;
        if inner.peek().is_some() {
            return Err(self.says("what stands in ` ` isn't whole"));
        }
        word.push(Piece::Run { list: Rc::new(list), quoted });
        Ok(())
    }

    /// At a `$`.
    fn dollar(&mut self, word: &mut Word, quoted: bool) -> Result<(), String> {
        self.thing()?;
        self.at += 1;
        if self.eat("((") {
            word.push(Piece::Math { word: self.math()?, quoted });
            return Ok(());
        }
        if self.eat("(") {
            self.deeper()?;
            let list = self.list()?;
            self.depth -= 1;
            self.expect(")", "$(")?;
            word.push(Piece::Run { list: Rc::new(list), quoted });
            return Ok(());
        }
        if self.eat("{") {
            return self.braced(word, quoted);
        }
        let digits = self.chars[self.at..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        match self.peek() {
            // $0400 is a number.
            Some(c) if c.is_ascii_digit() && digits > 1 => {
                push(word, '$', quoted);
                for _ in 0..digits {
                    push(word, self.chars[self.at], quoted);
                    self.at += 1;
                }
            }
            Some(c) if c.is_ascii_digit() || "?#@*$!-".contains(c) => {
                self.at += 1;
                word.push(Piece::Value { name: c.into(), how: How::Plain, quoted });
            }
            Some(c) if c.is_alphabetic() || c == '_' => {
                let name = self.long_name();
                word.push(Piece::Value { name, how: How::Plain, quoted });
            }
            _ => push(word, '$', quoted),
        }
        Ok(())
    }

    /// Behind `((`, up to `))`.
    fn math(&mut self) -> Result<Word, String> {
        let text = self.math_text()?;
        self.math_word(text)
    }

    fn math_text(&mut self) -> Result<Vec<char>, String> {
        let from = self.at;
        let mut open = 0;
        loop {
            match self.peek() {
                None => {
                    self.at = from;
                    return Err(self.says("$((: )) is missing"));
                }
                Some('(') => open += 1,
                Some(')') if open == 0 => break,
                Some(')') => open -= 1,
                _ => (),
            }
            self.at += 1;
        }
        let inner = self.chars[from..self.at].to_vec();
        if !self.eat("))") {
            return Err(self.says("$((: )) is missing"));
        }
        Ok(inner)
    }

    fn math_word(&mut self, text: Vec<char>) -> Result<Word, String> {
        self.deeper()?;
        let mut inner = self.inner(text, true);
        let mut math = Vec::new();
        inner.quoted(&mut math)?;
        self.things = inner.things;
        self.depth -= 1;
        Ok(math)
    }

    fn long_name(&mut self) -> String {
        let name: String = self.chars[self.at..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').collect();
        self.at += name.chars().count();
        name
    }

    /// Behind `${`.
    fn braced(&mut self, word: &mut Word, quoted: bool) -> Result<(), String> {
        let length = self.peek() == Some('#') && self.ahead(1) != Some('}');
        self.at += length as usize;
        let mut name = self.long_name();
        // `${!x}`: the value of what is in x.
        if name.is_empty() && self.peek() == Some('!') && self.ahead(1).is_some_and(|c| c.is_alphabetic() || c == '_') {
            self.at += 1;
            name = format!("!{}", self.long_name());
        }
        if name.is_empty()
            && let Some(c) = self.peek().filter(|c| "?#@*$!-".contains(*c))
        {
            name = c.into();
            self.at += 1;
        }
        if name.is_empty() {
            return Err(self.says("${: a name is missing"));
        }
        let mut how = if length { How::Length } else { How::Plain };
        if !length && self.peek() != Some('}') {
            let empty = self.eat(":");
            let sign = self.peek().unwrap_or(' ');
            self.at += 1;
            let longest = !empty && matches!(sign, '%' | '#') && self.peek() == Some(sign);
            self.at += longest as usize;
            self.deeper()?;
            how = match sign {
                '-' | '=' | '?' | '+' => How::Else(sign, empty, self.until(|c| c == '}')?),
                '%' | '#' if !empty => How::Cut { end: sign == '%', longest, pattern: self.until(|c| c == '}')? },
                '/' if !empty => {
                    let place = self.peek().filter(|c| "/#%".contains(*c)).unwrap_or(' ');
                    self.at += (place != ' ') as usize;
                    let pattern = self.until(|c| c == '/' || c == '}')?;
                    let with = if self.eat("/") { self.until(|c| c == '}')? } else { Vec::new() };
                    How::Swap { place, pattern, with }
                }
                '^' | ',' if !empty => {
                    let all = self.eat(if sign == '^' { "^" } else { "," });
                    How::Letters { large: sign == '^', all }
                }
                _ if empty => {
                    self.at -= 1;
                    let from = self.until(|c| c == ':' || c == '}')?;
                    How::Part { from, len: if self.eat(":") { Some(self.until(|c| c == '}')?) } else { None } }
                }
                _ => return Err(self.says(&format!("${{{name}{sign}: isn't known"))),
            };
            self.depth -= 1;
        }
        if !self.eat("}") {
            return Err(self.says("${: } is missing"));
        }
        word.push(Piece::Value { name, how, quoted });
        Ok(())
    }
}

/// Stands for what only the run knows.
pub const UNKNOWN: char = '\u{FFFC}';

/// Whether a word counts as quoted, by its letters and whether each was in quotes: `-d' '` is an option all the same. `""` has no letters, and is `quoted`.
pub fn is_quoted(quoted: bool, letters: impl IntoIterator<Item = (char, bool)>) -> bool {
    quoted && letters.into_iter().next() != Some(('-', false))
}

/// Its letters. A value or what another command says stands there as a sign that no word has. Such a word only counts as quoted if it stays one word, and no option,
/// whatever comes out of it.
pub fn said(word: &Word) -> crate::parse::Word {
    said_with(word, None)
}

/// `home`: what `$HOME` is, if that is known. It has neither blanks nor signs that stand for others.
pub fn said_with(word: &Word, home: Option<&str>) -> crate::parse::Word {
    let (mut text, mut any, mut is_bare, mut is_wild) = (String::new(), false, false, false);
    let mut letters = Vec::new();
    for piece in word {
        match piece {
            Piece::Text { text: some, quoted } => {
                text += some;
                any |= quoted;
                is_wild |= !quoted && some.contains(['*', '?', '[']);
                letters.extend(some.chars().next().map(|c| (c, *quoted)));
            }
            Piece::Value { name, how: How::Plain, quoted } if name == "HOME" && let Some(home) = home => {
                text += home;
                any |= quoted;
                letters.extend(home.chars().next().map(|c| (c, *quoted)));
            }
            Piece::Run { quoted, .. } | Piece::Math { quoted, .. } | Piece::Value { quoted, .. } => {
                text.push(UNKNOWN);
                any |= quoted;
                is_bare |= !quoted;
            }
        }
    }
    // A value may be empty: then what stands behind it is the first letter.
    let quoted = !is_bare && is_quoted(any, letters);
    if any && is_wild {
        // Which of the letters stand for others can't be seen any more.
        text.push(UNKNOWN);
    }
    crate::parse::Word { text, quoted }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_ones() {
        for text in [
            "", "ls", "ls | wc; pwd", "a && b || c", "! a | b", "x=1 y=2 cmd z=3", "if a; then b; elif c; then d; else e; fi", "for f in a b *; do echo $f; done",
            "for f\ndo\n x\ndone", "for f in\ndo x; done", "while read x; do y; done < in > out", "until a\ndo b\ndone", "case $x in a|b) c;; (*) d; esac", "case x in\nesac",
            "f() { a; }", "fn f(a, b) {\n a\n}\nf 1 2", "( cd x; ls )", "echo \"a $(ls \"$x\" | wc) $((1 + (2)))\"", "echo ${a:-b c} ${#a} ${a##*/} ${a%.*} $# ${#} $@",
            "a 2>/dev/null >x 2>&1", "echo hi >&2", "# only words", "a # b", "a \\\n b", "`ls`", "echo a}b {c", "echo done if", "> new", "echo 'a\nb'", "a |\nb &&\nc", "cat <<E\nif \" $x\nE", "cat <<A <<-'B' | b\n1\nA\n2\n\tB\nc", "x=$(cat <<E\na)\nE\n)\ny", "while a; do b <<E\n1\nE\ndone",
        ] {
            assert!(parse(text, false).is_ok(), "{text}: {:?}", parse(text, false));
        }
    }

    #[test]
    fn what_is_missing() {
        for (text, why) in [
            ("if a; then b", "line 1: if: fi is missing"), ("if a\nb\nfi", "line 3: if: then is missing"), ("fi", "line 1: fi without if"), ("a; }", "line 1: } without {"),
            ("for 1 in a; do b; done", "line 1: for: a name is missing"), ("while a; do done", "line 1: while: a command is missing"), ("a &", "line 1: &: one thing at a time, nothing goes on in the background"),
            ("a\nb | ", "line 2: a command is missing"), ("| a", "line 1: a command is missing beside |"), ("a | | b", "line 1: a command is missing beside |"), ("echo \"a", "line 1: a \" isn't closed"),
            ("echo $(ls", "line 1: $(: ) is missing"), ("echo $((1 + 2)", "line 1: $((: )) is missing"), ("cat a (1).x", "line 1: ( has to be in quotes here"), ("a >", "line 1: > which file?"),
            ("case x in a) b", "line 1: case: esac is missing"), ("a)", "line 1: ) without ("), ("echo ${a:-b", "line 1: ${: } is missing"), ("f() a", "line 1: f: { is missing"), ("cat <<E\na", "line 1: <<: E is missing"), ("cat <<$x\na", "line 1: <<: only a plain word can end the text"), ("cat <<", "line 1: << which file?"), ("cat <<E\n1\n2\nE\nfi", "line 5: fi without if"), ("; a", "line 1: a command is missing before ;"),
        ] {
            assert_eq!(parse(text, false).err().as_deref(), Some(why), "{text}");
        }
        assert!(parse(&"(".repeat(3000), true).is_err() && parse(&"$(".repeat(3000), true).is_err() && parse(&"${a:-".repeat(3000), true).is_err());
        assert_eq!(parse("echo \"a", true).err(), None);
    }
}
