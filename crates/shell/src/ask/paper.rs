//! What Stan says, as it comes: words, and lines for the shell between them. And how it gets onto the screen.

use super::{offer::{Known, MOST}, web};
use crate::{streams::{Fixed, Input}, table, text, work::{Ctx, Out, Thing}};
use alloc::{format, string::String, vec::Vec};
use flyback_home::{Ink, Line};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Words(String),
    /// Something to be run, that can work here.
    Line(String),
    /// A text to be written, and where.
    File(String, String),
    /// Something that can't.
    Wrong,
    /// Not his: about what he said.
    Note(String),
}

const LOOK: &str = "LOOK";
const SEE: &str = "SEE";
/// Behind his commands: he wants to know what they said.
const MORE: &str = "MORE";
/// Stands for all names that he has found.
const LIST: &str = "LIST";
const FILE: &str = "FILE /";
const END: &str = "END";
/// How a script begins that stands there bare.
const SCRIPT: &str = "#!/";
const NO_TEXT: &str = "a text is written as a whole: FILE and its path, the text, END";

/// The file of `cat > /home/a.sh <<'END'`, and the word that ends its text.
fn below(line: &str) -> Option<(Option<String>, String)> {
    let (before, behind) = line.split_once("<<")?;
    if behind.starts_with('<') {
        return None;
    }
    let bare = |w: &str| String::from(w.trim_matches(['"', '\'']));
    let (end, rest) = behind.trim_start_matches(['-', ' ']).split_once(' ').unwrap_or((behind.trim_start_matches(['-', ' ']), ""));
    if !bare(end).starts_with(|c: char| c.is_alphabetic() || c == '_') {
        return None;
    }
    let path = [before, rest].iter().find_map(|part| part.split_once('>')).filter(|p| before.trim_start().starts_with("cat ") && !p.1.starts_with('>')).map(|p| bare(p.1.trim()));
    Some((path.filter(|p| p.starts_with('/') && !p.contains(['"', '\'', ' ', '|', ';', '&', '$'])), bare(end)))
}

/// Whether this line replaces, empties or removes what is at this path.
fn undoes(line: &str, path: &str) -> bool {
    let is_it = |w: &str| crate::path::same(w.trim_matches(['"', '\'']).trim_start_matches('>'), path);
    let words: Vec<&str> = line.split_whitespace().collect();
    let Some(first) = words.first() else { return false };
    match *first {
        "cp" | "ln" => words.len() > 2 && is_it(words[words.len() - 1]),
        "rm" | "mv" | "tee" | "truncate" | "unlink" => words[1..].iter().any(|w| is_it(w)),
        _ => words.windows(2).any(|w| matches!(w[0], ">" | "1>" | ">|") && is_it(w[1])) || words.iter().any(|w| w.starts_with('>') && !w.starts_with(">>") && is_it(w)),
    }
}
/// Nobody reads a text as long as this.
const LARGEST: usize = 16 << 10;
/// So many of them at once.
const SIGHTS: usize = 4;
const LEFT_OUT: &str = "(A command of his doesn't work here and was left out.)";

/// How a sentence begins that only says that there is no command, and what it then says of it. Whoever asked wants to hear something, or nothing at all.
const IDLE: [&str; 13] = ["kein befehl", "keine befehle", "kein weiterer befehl", "keine weiteren befehle", "hier ist kein befehl", "dafür ist kein befehl", "es ist kein befehl", "dazu ist kein befehl", "no command", "no further command", "no more command", "nothing to look up", "nichts nachzuschlagen"];
const NEEDED: [&str; 7] = ["nötig", "notwendig", "erforderlich", "gebraucht", "needed", "necessary", "required"];
const LONGEST_IDLE: usize = 100;
/// As a whole answer: he has nothing to look up, or to mend.
const NOTHING: &str = "NONE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Idle {
    /// Its end will tell.
    Perhaps,
    Yes,
    No,
}

/// Whether this sentence is one of these.
fn idles(sentence: &str) -> Idle {
    let words = sentence.trim_start_matches([' ', '(', '[', '*', '_', '-']).to_lowercase();
    let bare = words.trim_end_matches(['.', '!', ')', ']', '*', ' ', '\n']);
    let is_over = words.ends_with(['.', '!', ')', '\n']);
    if !is_over && words.len() < LONGEST_IDLE && IDLE.iter().any(|i| i.starts_with(&words) || words.starts_with(i)) {
        return Idle::Perhaps;
    }
    let is_one = is_over && IDLE.iter().any(|i| bare.trim_end_matches('s') == *i || bare.starts_with(i) && NEEDED.iter().any(|n| bare.contains(n)));
    if is_one { Idle::Yes } else { Idle::No }
}

/// Takes his words apart, line by line: most of them can be shown while they come.
#[derive(Default)]
pub struct Pieces {
    /// He may still want to look something up, or look at something here.
    looks: bool,
    /// Or in the web.
    pub web: bool,
    wanted: Option<String>,
    pub more: bool,
    /// What `LIST` stands for.
    pub list: Vec<String>,
    /// Names that stand there already.
    listed: Vec<String>,
    /// The text that he is writing now.
    file: Option<(String, String)>,
    sees: Vec<String>,
    /// What may be something else than words.
    line: String,
    /// This one is words.
    flows: bool,
    fenced: bool,
    /// The beginning of a sentence that may be one that nobody needs, and whether one begins now.
    quiet: String,
    goes_on: bool,
    /// The letter before was the end of one.
    stops: bool,
    /// Something of this line is there, or something of it was left out.
    has_words: bool,
    left_out: bool,
    /// A `*` that may be the first of two.
    star: bool,
    all: Vec<Piece>,
    /// From here on nobody has seen it: what stands before wants to be mended.
    held: Option<usize>,
    /// Lines that can't work, and why.
    pub wrong: Vec<(String, String)>,
    /// A text behind `<<`, and the word that ends it.
    below: Option<(String, String)>,
    /// All that he has written, as it came.
    pub raw: String,
}

fn is_seen(c: char) -> bool {
    // Small pictures: no letters of this device have them.
    !matches!(c as u32, 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x1F000..=0x1FBFF) && c != '`'
}

impl Pieces {
    pub fn new(looks: bool) -> Self {
        Self { looks, ..Self::default() }
    }

    pub fn wanted(&self) -> Option<String> {
        self.wanted.clone()
    }

    /// Commands whose words he wants to have.
    pub fn sees(&self) -> &[String] {
        &self.sees
    }

    /// Nobody sees any of it before somebody has looked at it.
    pub fn hold(&mut self) {
        self.held = Some(0);
    }

    /// He has something else in mind first.
    pub fn is_away(&self) -> bool {
        self.wanted.is_some() || !self.sees.is_empty()
    }

    /// What of it can be shown now.
    pub fn feed(&mut self, words: &str, known: &Known) -> Vec<Piece> {
        let from = self.all.len();
        let mut new = Vec::new();
        if self.raw.len() < LARGEST {
            self.raw += words;
        }
        for (i, part) in words.split('\n').enumerate() {
            if i > 0 {
                self.ends(known, &mut new);
            }
            for c in flyback_classic::text::clean(part).chars() {
                if self.flows {
                    self.word(c, &mut new);
                    continue;
                }
                self.line.push(c);
                if !self.may_be_more() {
                    self.flows = true;
                    for c in core::mem::take(&mut self.line).chars() {
                        self.word(c, &mut new);
                    }
                }
            }
        }
        self.keep(from, new)
    }

    /// He has nothing more to say.
    pub fn end(&mut self, known: &Known) -> Vec<Piece> {
        let mut new = Vec::new();
        if self.flows || !self.line.is_empty() {
            self.ends(known, &mut new);
        }
        if let Some((line, _)) = self.below.take() {
            self.wrong.push((line, NO_TEXT.into()));
            new.push(Piece::Wrong);
        }
        if let Some((path, _)) = self.file.take() {
            self.wrong.push((format!("FILE {path}"), "the line END behind the text is missing".into()));
            new.push(Piece::Wrong);
        }
        self.keep(self.all.len(), new)
    }

    fn keep(&mut self, from: usize, new: Vec<Piece>) -> Vec<Piece> {
        if self.is_away() {
            return Vec::new();
        }
        self.looks &= new.is_empty();
        // Whether what a line is for is there, somebody still has to look.
        let wrong = new.iter().position(|p| matches!(p, Piece::Wrong | Piece::Line(_) | Piece::File(..)));
        let was_held = self.held.is_some();
        if let (None, Some(at)) = (self.held, wrong) {
            self.held = Some(from + at);
        }
        self.all.extend(new.iter().cloned());
        if was_held { Vec::new() } else { new.into_iter().take(wrong.unwrap_or(usize::MAX)).collect() }
    }

    fn may_be_more(&self) -> bool {
        let line = self.line.trim_start();
        let begins = |word: &str| word.starts_with(line) || line.starts_with(word) && (matches!(word, FILE | SCRIPT) || line.trim_end() == word || word == LIST && line[word.len()..].starts_with(':'));
        line.is_empty() || self.fenced || self.file.is_some() || self.below.is_some() || !self.listed.is_empty() || begins(MORE) || begins(NOTHING) || line.trim_end().trim_end_matches('.') == NOTHING || begins(SCRIPT) || begins(END) || begins(FILE) || begins(LIST) || line.starts_with(['$', '`']) || self.looks && self.web && web::is_wish(line) || self.looks && [LOOK, SEE, web::SEARCH, web::READ].iter().take(if self.web { 4 } else { 2 }).any(|w| w.starts_with(line) || line.starts_with(w) && !line[w.len()..].starts_with(char::is_alphabetic))
    }

    /// It had no room for the rest: half a command is another one.
    pub fn is_cut(&mut self) {
        if !self.flows && self.line.trim_start().starts_with(['$', '`']) {
            self.line.clear();
        }
    }

    /// A letter of a sentence, unless that is one that nobody needs.
    fn word(&mut self, c: char, new: &mut Vec<Piece>) {
        if self.goes_on {
            return self.letter(c, new);
        }
        // What has closed it belongs to it.
        if self.quiet.is_empty() && self.left_out && matches!(c, ')' | ']' | '*') {
            return;
        }
        self.quiet.push(c);
        match idles(&self.quiet) {
            Idle::Perhaps => (),
            Idle::Yes => {
                self.quiet.clear();
                self.left_out = true;
            }
            Idle::No => self.says_it(new),
        }
    }

    fn says_it(&mut self, new: &mut Vec<Piece>) {
        self.goes_on = true;
        for c in core::mem::take(&mut self.quiet).chars() {
            self.letter(c, new);
        }
    }

    /// The end of a line ends a sentence, too. Whether anything of it is there.
    fn ends_sentence(&mut self, new: &mut Vec<Piece>) -> bool {
        if !self.quiet.is_empty() {
            if idles(&format!("{}\n", self.quiet)) == Idle::Yes {
                self.quiet.clear();
                self.left_out = true;
            } else {
                self.says_it(new);
            }
        }
        (self.goes_on, self.stops) = (false, false);
        let is_empty = core::mem::take(&mut self.left_out) && !self.has_words;
        self.has_words = false;
        !is_empty
    }

    fn letter(&mut self, c: char, new: &mut Vec<Piece>) {
        self.has_words |= c.is_alphanumeric();
        if c == ' ' && self.stops {
            self.goes_on = false;
        }
        self.stops = matches!(c, '.' | '!' | '?' | ':');

        if c == '*' && !self.star {
            self.star = true;
            return;
        }
        let star = core::mem::take(&mut self.star);
        // Two of them make fat letters elsewhere.
        if c == '*' {
            return;
        }
        for c in star.then_some('*').into_iter().chain([c]).filter(|c| is_seen(*c)) {
            match new.last_mut() {
                Some(Piece::Words(words)) => words.push(c),
                _ => new.push(Piece::Words(c.into())),
            }
        }
    }

    fn ends(&mut self, known: &Known, new: &mut Vec<Piece>) {
        let line = core::mem::take(&mut self.line);
        let words = line.trim();
        if let Some((_, text)) = &mut self.file {
            if words != END {
                if !words.starts_with("```") && text.len() < LARGEST {
                    *text += &format!("{}\n", line.trim_end());
                }
                return;
            }
            let Some((path, text)) = self.file.take() else { return };
            return self.writes(path, text, known, new);
        }
        if let Some((_, end)) = &self.below {
            if words == end {
                let (line, _) = self.below.take().unwrap_or_default();
                self.wrong.push((line, NO_TEXT.into()));
                new.push(Piece::Wrong);
            }
            return;
        }
        if words.is_empty() && !self.flows && self.all.is_empty() && new.is_empty() {
            return;
        }
        if core::mem::take(&mut self.flows) {
            let is_there = self.ends_sentence(new);
            if core::mem::take(&mut self.star) {
                new.push(Piece::Words("*".into()));
            }
            return new.extend(is_there.then(|| Piece::Words("\n".into())));
        }
        if let Some(wanted) = words.strip_prefix(LOOK).filter(|w| self.looks && !w.starts_with(char::is_alphabetic)) {
            let wanted = wanted.trim_start_matches(':').trim();
            match &mut self.wanted {
                Some(all) => *all += &format!(", {wanted}"),
                None => self.wanted = Some(wanted.into()),
            }
            return;
        }
        if self.looks && self.web && web::is_wish(words) {
            if self.sees.len() < SIGHTS && !self.sees.iter().any(|s| s == words) {
                self.sees.push(words.into());
            }
            return;
        }
        if let Some(line) = words.strip_prefix(SEE).filter(|_| self.looks) {
            let line = line.trim_start_matches(':').trim().trim_start_matches("$ ").trim_matches('`');
            if !line.is_empty() && self.sees.len() < SIGHTS && !self.sees.iter().any(|s| s == line) {
                self.sees.push(line.into());
            }
            return;
        }
        if let Some(rest) = words.strip_prefix(LIST).filter(|r| r.is_empty() || r.starts_with(':')) {
            // He may say which of them. That he names all he has seen, or something else, is no choice.
            let all = core::mem::take(&mut self.list);
            let is_named = |name: &String| rest.contains(name.as_str());
            let some = (1..all.len()).contains(&all.iter().filter(|n| is_named(n)).count());
            self.listed = all.into_iter().filter(|n| !some || is_named(n)).collect();
            return new.extend(self.listed.iter().map(|name| Piece::Words(format!("{name}\n"))));
        }
        // He often writes them once more, below it.
        if self.listed.iter().any(|name| words.ends_with(name.as_str())) {
            return;
        }
        if words == MORE {
            self.more = true;
            return;
        }
        if words.starts_with(FILE) {
            let path = words[FILE.len() - 1..].trim();
            self.file = Some((path.trim_end_matches('/').into(), String::new()));
            return;
        }
        // The end of a text that had no beginning.
        if words == END || words.trim_end_matches('.') == NOTHING {
            return;
        }
        if words.starts_with(SCRIPT) {
            self.below = Some((words.into(), END.into()));
            return;
        }
        if words.starts_with("```") {
            self.fenced = !self.fenced;
            return;
        }
        let bare = words.trim_matches('`').trim();
        let is_known = || bare.split(' ').next().is_some_and(|w| table::find(w).is_some());
        if let Some(line) = bare.strip_prefix('$').filter(|l| l.starts_with(' ')) {
            self.offers(line.trim(), known, new);
        } else if self.fenced && !bare.is_empty() || words.len() > bare.len() && is_known() {
            self.offers(bare, known, new);
        } else {
            for c in words.chars() {
                self.word(c, new);
            }
            if self.ends_sentence(new) {
                new.push(Piece::Words("\n".into()));
            }
        }
    }

    fn offers(&mut self, line: &str, known: &Known, new: &mut Vec<Piece>) {
        // What follows is its text, and nothing for the person.
        if let Some((path, end)) = below(line) {
            match path {
                Some(path) if end == END => self.file = Some((path, String::new())),
                _ => self.below = Some((line.into(), end)),
            }
            return;
        }
        let is_there = self.all.iter().chain(new.iter()).any(|p| matches!(p, Piece::Line(l) if l == line));
        if line.is_empty() || is_there || self.all.iter().chain(new.iter()).filter(|p| matches!(p, Piece::Line(_))).count() == MOST {
            return;
        }
        match known.check(line) {
            Ok(()) => new.push(Piece::Line(line.into())),
            Err(why) => {
                self.wrong.push((line.chars().take(200).collect(), why));
                new.push(Piece::Wrong);
            }
        }
    }

    /// One in each answer: a person reads it.
    fn writes(&mut self, path: String, text: String, known: &Known, new: &mut Vec<Piece>) {
        let is_first = !self.all.iter().chain(new.iter()).any(|p| matches!(p, Piece::File(..)));
        match if is_first { known.file(&path, &text) } else { Err("only one FILE in each answer".into()) } {
            Ok(()) => new.push(Piece::File(path, text)),
            Err(why) => {
                self.wrong.push((format!("FILE {path}"), why));
                new.push(Piece::Wrong);
            }
        }
    }

    pub fn file(&self) -> Option<(String, String)> {
        self.all.iter().find_map(|p| if let Piece::File(path, text) = p { Some((path.clone(), text.clone())) } else { None })
    }

    /// What he says instead of a line, if that is something.
    pub fn words(&self) -> Option<Piece> {
        let said = self.all().0;
        (!said.is_empty()).then(|| Piece::Words(said + "\n"))
    }

    /// His text gets another name, also where he runs it.
    pub fn rename(&mut self, old: &str, new: &str) {
        for piece in &mut self.all {
            match piece {
                Piece::File(path, text) => {
                    *text = text.replace(old, new);
                    *path = new.into();
                }
                Piece::Line(words) | Piece::Words(words) => *words = words.replace(old, new),
                _ => (),
            }
        }
    }

    /// He has named only the folder that the text belongs into. Its name is there now, also where he runs the text.
    pub fn places(&mut self, folder: &str, new: &str, known: &Known) {
        let mut wrong = None;
        for piece in &mut self.all {
            match piece {
                Piece::File(path, text) => match known.file(new, text) {
                    Ok(()) => *path = new.into(),
                    Err(why) => {
                        wrong = Some((format!("FILE {new}"), why));
                        *piece = Piece::Wrong;
                    }
                },
                Piece::Line(line) => {
                    if let Some((first, rest)) = line.split_once(' ') && matches!(first, "sh" | "run" | "." | "cat" | "chmod") {
                        let words: Vec<&str> = rest.split(' ').map(|w| if w.trim_matches(['"', '\'']).trim_end_matches('/') == folder { new } else { w }).collect();
                        *line = format!("{first} {}", words.join(" "));
                    }
                }
                _ => (),
            }
        }
        self.wrong.extend(wrong);
    }

    /// Something that Flyback knows better.
    pub fn note(&mut self, words: String) {
        self.all.push(Piece::Note(words));
    }

    /// And is run once, if he has forgotten that.
    pub fn runs(&mut self, line: String) {
        self.all.push(Piece::Line(line));
    }

    /// Nothing of it is for anybody: not a word, no line and no text.
    pub fn is_silent(&self) -> bool {
        self.wrong.is_empty() && !self.all.iter().any(|p| match p {
            Piece::Words(words) => !words.trim().is_empty(),
            _ => true,
        })
    }

    /// The lines that nobody has looked at yet.
    pub fn lines(&self) -> Vec<String> {
        self.all.iter().filter_map(|p| if let Piece::Line(line) = p { Some(line.clone()) } else { None }).collect()
    }

    /// What would undo the text that he has written just before.
    pub fn spares(&mut self, path: &str) {
        self.all.retain(|p| !matches!(p, Piece::Line(l) if undoes(l, path)));
    }

    /// One of them can't work, after all.
    pub fn refuse(&mut self, line: &str, why: String) {
        for piece in self.all.iter_mut().filter(|p| matches!(p, Piece::Line(l) if l == line)) {
            *piece = Piece::Wrong;
        }
        self.wrong.push((line.into(), why));
    }

    /// These stand for the wrong ones.
    pub fn mend(&mut self, mut lines: Vec<Piece>) {
        lines.retain(|l| !self.all.contains(l));
        lines.truncate(MOST);
        if lines.is_empty() {
            lines.push(Piece::Note(LEFT_OUT.into()));
        }
        let Some(at) = self.all.iter().position(|p| *p == Piece::Wrong) else { return };
        self.all.splice(at..=at, lines);
        self.all.retain(|p| *p != Piece::Wrong);
    }

    /// What nobody has seen yet.
    pub fn rest(&self) -> Vec<Piece> {
        self.held.map_or(Vec::new(), |at| self.all[at..].to_vec())
    }

    /// All of it as he would have written it, and the lines alone.
    pub fn all(&self) -> (String, Vec<String>) {
        let (mut said, mut lines) = (String::new(), Vec::new());
        for piece in &self.all {
            match piece {
                Piece::Words(words) => said += words,
                Piece::Line(line) => {
                    said += &format!("$ {line}\n");
                    lines.push(line.clone());
                }
                Piece::File(path, text) => said += &format!("FILE {path}\n{text}{END}\n"),
                Piece::Wrong | Piece::Note(_) => (),
            }
        }
        if self.more {
            said += MORE;
        }
        (said.trim().into(), lines)
    }
}

/// Where it is written: on the screen as it comes, or for whoever is behind it in the pipe, all at the end.
pub struct Paper {
    ctx: Ctx,
    shown: bool,
    /// His commands run now, and stand there then.
    pub hides: bool,
    width: usize,
    /// Letters of the line that goes on.
    at: usize,
    word: String,
    /// What is to go behind it.
    more: String,
    open: bool,
    rows: Vec<Line>,
}

impl Paper {
    pub fn new(ctx: &Ctx, shown: bool) -> Self {
        Self { ctx: ctx.clone(), shown, hides: false, width: if shown { ctx.columns.max(20) } else { usize::MAX }, at: 0, word: String::new(), more: String::new(), open: false, rows: Vec::new() }
    }

    pub fn put(&mut self, piece: &Piece) {
        match piece {
            Piece::Words(words) => {
                for c in words.chars() {
                    match c {
                        '\n' => self.ends_line(),
                        ' ' => self.ends_word(),
                        c => self.word.push(c),
                    }
                }
                self.flush();
            }
            Piece::Line(_) if self.hides => self.ends_line(),
            Piece::Line(line) => self.alone(text::line(Ink::Bright, format!("  {line}"))),
            // To a person the shell shows it, who then asks.
            Piece::File(..) if self.ctx.screen && !self.ctx.elsewhere => (),
            Piece::File(path, text) => {
                self.alone(text::line(Ink::Bright, format!("  {path}")));
                text.lines().for_each(|l| self.alone(text::line(Ink::Normal, format!("  {l}"))));
            }
            Piece::Note(words) => self.alone(text::line(Ink::Dim, words.clone())),
            Piece::Wrong => (),
        }
    }

    pub fn end(&mut self) {
        self.ends_line();
    }

    /// For the pipe.
    pub fn rows(self) -> Input {
        Fixed::of(self.rows.into_iter().map(|r| Thing::Row(r, None)))
    }

    fn alone(&mut self, line: Line) {
        self.ends_line();
        self.row(line);
    }

    fn ends_word(&mut self) {
        let word = core::mem::take(&mut self.word);
        let n = word.chars().count();
        if n == 0 {
            return;
        }
        if self.at > 0 && self.at + 1 + n > self.width {
            self.breaks();
        }
        if self.at > 0 {
            self.more.push(' ');
            self.at += 1;
        }
        self.more += &word;
        self.at += n;
    }

    fn breaks(&mut self) {
        self.flush();
        (self.at, self.open) = (0, false);
    }

    /// An empty one is none: a TV set has no room for it.
    fn ends_line(&mut self) {
        self.ends_word();
        self.breaks();
    }

    fn flush(&mut self) {
        if self.more.is_empty() {
            return;
        }
        let line = text::line(Ink::Normal, core::mem::take(&mut self.more));
        if !core::mem::replace(&mut self.open, true) {
            self.row(line);
        } else if self.shown {
            self.ctx.out(Out::More(line));
        } else if let Some(last) = self.rows.last_mut() {
            last.extend(line);
        }
    }

    fn row(&mut self, line: Line) {
        if self.shown { self.ctx.out(Out::Lines([line].into())) } else { self.rows.push(line) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    /// In pieces of so many letters.
    fn read(words: &str, piece: usize, looks: bool) -> (Pieces, Vec<Piece>) {
        let (mut p, known, mut shown) = (Pieces::new(looks), Known::default(), Vec::new());
        let chars: Vec<char> = words.chars().collect();
        for some in chars.chunks(piece) {
            shown.extend(p.feed(&some.iter().collect::<String>(), &known));
        }
        shown.extend(p.end(&known));
        (p, shown)
    }

    fn flat(all: &[Piece]) -> String {
        all.iter().map(|p| match p {
            Piece::Words(w) => w.clone(),
            Piece::Line(l) => format!("<{l}>"),
            Piece::File(p, t) => format!("<{p}:{t}>"),
            Piece::Wrong => "!".into(),
            Piece::Note(_) => "note".into(),
        }).collect()
    }

    #[test]
    fn lines_between_words() {
        let said = "We **had** less: *.d64 `once`.\n\n$ df -h\n```sh\nls /home\n```\n`pwd`\n`once` more\nCosts $5 \u{1b}\u{1f600}now";
        for piece in 1..90 {
            let (p, shown) = read(said, piece, true);
            // df has a -h or not, that is the table's business.
            assert_eq!((flat(&shown), flat(&p.rest()).replace("<df -h>", "").replace('!', "")), ("We had less: *.d64 once.\n\n".into(), "<ls /home><pwd>once more\nCosts $5 now\n".into()), "{piece}");
        }
        let (p, _) = read("a\n$ df\n$ df\n$ ls\nb", 3, false);
        assert_eq!(p.all(), ("a\n$ df\n$ ls\nb".to_string(), ["df".into(), "ls".into()].into()));
        assert_eq!(read(&"$ ls\n$ pwd\n$ df\n$ date\n$ cal\n$ free\n$ ver\n".repeat(3), 7, false).0.all().1.len(), MOST);
    }

    #[test]
    fn the_names_he_has_found() {
        for (said, is) in [("Three.\nLIST\nend", "Three.\na.d64\nb.d64\nc d.nes\nend\n"), ("LIST: /x/b.d64, c d.nes", "b.d64\nc d.nes\n"), ("LIST: a.d64 b.d64 c d.nes", "a.d64\nb.d64\nc d.nes\n"), ("LIST: made up", "a.d64\nb.d64\nc d.nes\n"), ("LISTEN to me", "LISTEN to me\n"), ("LIST:\n/x/a.d64\n- b.d64\nc d.nes\nend", "a.d64\nb.d64\nc d.nes\nend\n"), ("LIST\nLIST", "a.d64\nb.d64\nc d.nes\n")] {
            for piece in 1..20 {
                let mut p = Pieces { list: ["a.d64", "b.d64", "c d.nes"].map(String::from).into(), ..Pieces::new(true) };
                let chars: Vec<char> = said.chars().collect();
                let mut shown = Vec::new();
                chars.chunks(piece).for_each(|some| shown.extend(p.feed(&some.iter().collect::<String>(), &Known::default())));
                shown.extend(p.end(&Known::default()));
                assert_eq!(flat(&shown), is, "{said} {piece}");
            }
        }
    }

    /// Who waits for an answer doesn't want to hear that there is none.
    #[test]
    fn nothing_of_no_command() {
        for (said, is) in [
            ("Kein Befehl nötig.", ""), ("(Kein Befehl nötig.)", ""), ("Kein Befehl nötig", ""), ("NONE", ""), ("NONE.\n", ""), ("No command needed.\nIt runs.", "It runs.\n"), ("No commands", ""),
            ("Na klar. Kein Befehl nötig.", "Na klar.\n"), ("Hier ist kein Befehl nötig. Der Ton geht.", "Der Ton geht.\n"), ("Keine weiteren Befehle erforderlich!\n$ ls", "<ls>"),
            ("Kein Befehl hier kann das.", "Kein Befehl hier kann das.\n"), ("Keiner da. Nobody is.", "Keiner da. Nobody is.\n"), ("No command of mine does that.", "No command of mine does that.\n"), ("None of them is there.", "None of them is there.\n"),
        ] {
            for piece in 1..30 {
                let (p, _) = read(said, piece, false);
                let all: String = flat(&p.all).lines().map(|l| format!("{}{}", l.trim(), if l.starts_with('<') { "" } else { "\n" })).collect();
                assert_eq!(all, is, "{said} in {piece}");
            }
        }
        let (mut p, known) = (Pieces::new(false), Known::default());
        p.feed("Here.\n$ rm /home/old", &known);
        p.is_cut();
        p.end(&known);
        assert_eq!(p.all(), ("Here.".to_string(), Vec::new()));
    }

    #[test]
    fn a_text_behind_arrows() {
        let text = "#!/bin/sh\necho 10\n";
        for piece in 1..40 {
            // That is a FILE in other words.
            let (p, shown) = read(&format!("$ cat > /home/a.sh <<'END'\n{text}END\n$ sh /home/a.sh"), piece, false);
            assert_eq!((p.file(), p.lines(), flat(&shown).contains("echo 10")), (Some(("/home/a.sh".into(), text.into())), ["sh /home/a.sh".into()].into(), false), "{piece}");
            // With another end, without a file, without a beginning and without an end.
            for said in [format!("$ cat <<EOF > /home/a.sh\n{text}EOF"), format!("$ sh <<END\n{text}END"), format!("{text}END"), text.into()] {
                let (p, shown) = read(&said, piece, false);
                assert_eq!((flat(&shown).as_str(), p.all().0.as_str(), p.wrong.len()), ("", "", 1), "{said} {piece}");
                assert_eq!(p.raw, said);
            }
            assert_eq!(read("one\nEND\ntwo", piece, false).0.all().0, "one\ntwo");
        }
        for (line, is) in [("cp /dev/null /home/a.sh", true), ("rm \"/home/a.sh\"", true), ("echo > /home/A.sh", true), ("echo >/home/a.sh", true), ("mv /home/a.sh /home/b.sh", true), ("cp /home/a.sh /home/b.sh", false), ("sh /home/a.sh", false), ("sh /home/a.sh > /home/b.txt", false), ("echo x >> /home/a.sh", false), ("cat /home/a.sh", false)] {
            assert_eq!(undoes(line, "/home/a.sh"), is, "{line}");
        }
    }

    #[test]
    fn looking_up() {
        for piece in 1..30 {
            let (p, shown) = read("\nLOOK help cp, manual disks\nLOOK: help ls\nand more", piece, true);
            assert_eq!((p.wanted().as_deref(), shown.iter().filter(|s| **s != Piece::Words("\n".into())).count()), (Some("help cp, manual disks, help ls"), 0), "{piece}");
            let (p, shown) = read("LOOKS good to me", piece, false);
            assert_eq!((p.wanted(), flat(&shown).as_str()), (None, "LOOKS good to me\n"));
        }
        for piece in 1..30 {
            let (p, shown) = read("SEE ls /games/c64\nSEE: `find /games -name \"*giana*\"`\nSEE ls /games/c64\nIt is there.", piece, true);
            assert_eq!((p.sees(), p.is_away(), shown.len()), (&["ls /games/c64".to_string(), "find /games -name \"*giana*\"".into()][..], true, 0), "{piece}");
            assert_eq!(flat(&read("SEEMS fine", piece, true).1), "SEEMS fine\n");
        }
        // Only at the beginning.
        assert_eq!(read("first\nLOOK help cp", 4, true).0.wanted(), None);
    }

    #[test]
    fn a_wrong_one_is_mended_before_anybody_sees_it() {
        let said = "one\n$ apt install x\ntwo\n$ brew x\nthree";
        for piece in 1..40 {
            let (mut p, shown) = read(said, piece, false);
            assert_eq!((flat(&shown).as_str(), p.wrong.len()), ("one\n", 2), "{piece}");
            p.mend([Piece::Line("get tetris".into())].into());
            assert_eq!((flat(&p.rest()).as_str(), p.all().0.as_str()), ("<get tetris>two\nthree\n", "one\n$ get tetris\ntwo\nthree"));
        }
        // What only a look at the card shows.
        let (mut p, shown) = read("one\n$ run x\n$ ls\ntwo", 5, false);
        assert_eq!((flat(&shown).as_str(), p.lines()), ("one\n", ["run x".into(), "ls".into()].into()));
        p.refuse("run x", "there is no x".into());
        p.mend([Piece::Line("run y".into())].into());
        assert_eq!(flat(&p.rest()), "<run y><ls>two\n");
        let (mut p, _) = read(said, 5, false);
        p.mend(Vec::new());
        assert_eq!((flat(&p.rest()).as_str(), p.all().1.len()), ("notetwo\nthree\n", 0));
    }
}
