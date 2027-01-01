//! `ask`, inside of Flyback's own program: a talk with Stan, for whom a language model of somebody's own computer at home finds the words. The shell's side is `stan`: it
//! knows where that computer is and has the key, and nothing in here ever sees it.
//!
//! What the model says is a stranger's: it is bounded, cleaned, and of a command that it offers only a line is made that somebody may run.

mod kept;
mod line;
mod look;
mod offer;
mod paper;
mod words;

pub use offer::{MOST as MOST_OFFERED, is_line};

use crate::{
    commands::{none, say, say_all},
    errand::{Favour, favour, talk::About},
    parse::Word,
    streams::Input,
    table::Flags,
    text,
    work::{Ctx, Out, Res},
};
use alloc::{format, string::String, vec::Vec};
use flyback_home::Ink;
use kept::Kept;
use line::Heard;
use offer::Known;
use paper::{Paper, Piece, Pieces};

/// A chapter of the manual: what it is called, and its text.
pub type Book = (&'static str, &'static str);

/// Letters of a question.
const QUESTION: usize = 4000;
/// Of what the last command said: its end counts.
const SAID: usize = 6000;
/// So often he may look something up before he has to answer.
const LOOKS: usize = 3;

struct Talk<'a> {
    ctx: &'a Ctx,
    about: About,
    books: &'a [Book],
    kept: Kept,
    known: Known,
    /// Of his last answer.
    offered: Vec<String>,
}

pub async fn ask(ctx: &Ctx, flags: Flags, words: Vec<Word>, about: Option<About>, books: &[Book]) -> Res<Input> {
    let about = about.ok_or("ask: the shell didn't say whom")?;
    if flags.iter().any(|f| f.0 == 'l') {
        return Ok(say_all(line::models(ctx, &about).await?));
    }
    let asked = words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
    if asked == "new" {
        kept::forget(ctx).await?;
        return Ok(say("A new talk. What was said is gone."));
    }
    let known = Known::new(&about);
    let mut talk = Talk { ctx, kept: Kept::load(ctx).await, about, books, known, offered: Vec::new() };
    if asked == "why" {
        let Some((question, short)) = talk.why() else { return Err("ask why: nothing was run here yet".into()) };
        return talk.once(question, short).await;
    }
    if !asked.is_empty() {
        let short = asked.clone();
        return talk.once(asked, short).await;
    }
    if !ctx.screen {
        return Err("ask: what? A talk needs somebody at the keyboard: ask how do I copy a disk".into());
    }
    talk.goes_on().await?;
    talk.hands_over().await;
    Ok(none())
}

impl Talk<'_> {
    /// What to ask about the last command, and what the talk keeps of it.
    fn why(&self) -> Option<(String, String)> {
        let (line, said, folder) = self.about.last.clone()?;
        let said = clean(&said);
        let from = said.ceil_char_boundary(said.len().saturating_sub(SAID));
        let language = if self.kept.is_german() { "Erklär mir das auf Deutsch" } else { "Explain that to me" };
        let question = format!("In the folder {folder} I typed:\n{line}\nFlyback said:\n<output>\n{}\n</output>\n{language}: why is that so, and what do I type instead?", &said[from..]);
        Some((question, format!("ask why: {line}")))
    }

    /// One question, and its answer: on the screen word by word, for everybody else at the end.
    async fn once(mut self, question: String, short: String) -> Res<Input> {
        let mut paper = Paper::new(self.ctx, self.ctx.shown);
        self.ctx.port.borrow_mut().escape = Some(false);
        let done = self.answers(&question, &short, &mut paper).await;
        self.ctx.port.borrow_mut().escape = None;
        done?;
        self.hands_over().await;
        Ok(paper.rows())
    }

    /// The commands go into the line, where somebody may run them.
    async fn hands_over(&mut self) {
        if self.ctx.screen && !self.offered.is_empty() {
            let _ = favour(self.ctx, Favour::Offer(core::mem::take(&mut self.offered))).await;
        }
    }

    /// Until somebody leaves.
    async fn goes_on(&mut self) -> Res<()> {
        let dim = |words: &str| self.ctx.out(Out::Lines([text::line(Ink::Dim, words)].into()));
        let now = self.ctx.port.borrow().now;
        self.ctx.out(Out::Lines([text::line(Ink::Normal, words::hello(now, self.kept.is_empty()))].into()));
        dim("Escape ends the talk. ask new forgets it.");
        let mut told = false;
        loop {
            self.ctx.out(Out::Lines([text::line(Ink::Dim, "> ")].into()));
            {
                let mut port = self.ctx.port.borrow_mut();
                (port.open, port.escape) = (true, Some(false));
            }
            let Some(asked) = self.ctx.ask_or_leave().await else { return Ok(()) };
            let asked: String = asked.trim().chars().take(QUESTION).collect();
            match asked.as_str() {
                "" if !self.offered.is_empty() => return Ok(()),
                "" => continue,
                "bye" | "exit" | "quit" | "tschüss" => return Ok(()),
                _ => (),
            }
            self.ctx.port.borrow_mut().escape = Some(false);
            let mut paper = Paper::new(self.ctx, true);
            if let Err(why) = self.answers(&asked, &asked, &mut paper).await {
                self.ctx.out(Out::Lines([text::line(Ink::Normal, why)].into()));
            }
            if !self.offered.is_empty() && !core::mem::replace(&mut told, true) {
                let it = if self.offered.len() == 1 { "the command goes" } else { "the commands go" };
                self.ctx.out(Out::Lines([text::line(Ink::Dim, format!("Enter alone: {it} into the line, for you to run."))].into()));
            }
        }
    }

    /// Asks, lets him look things up, looks at his commands, and keeps what was said.
    async fn answers(&mut self, question: &str, short: &str, paper: &mut Paper) -> Res<()> {
        let question: String = clean(question).chars().take(QUESTION + SAID).collect();
        let system = words::system(&self.about, self.books, words::is_german(&question));
        let mut all: Vec<(&str, String)> = [("system", system)].into();
        all.extend(self.kept.said().flat_map(|(q, a)| [("user", q.into()), ("assistant", a.into())]));
        all.push(("user", question.clone()));
        self.offered.clear();
        let mut pieces = Pieces::default();
        for round in 0.. {
            pieces = Pieces::new(round < LOOKS);
            let heard = self.hear(&all, &mut pieces, paper).await?;
            if let Heard::Left = heard {
                break;
            }
            let Some(wanted) = pieces.wanted() else { break };
            let found = look::up(&wanted, self.books);
            self.ctx.status(format!("Stan looks it up: {}", text::short(wanted.clone(), 40)));
            all.push(("assistant", format!("LOOK {wanted}")));
            let now = if round + 1 == LOOKS { "\nAnswer now, without LOOK." } else { "" };
            all.push(("user", format!("{found}{now}")));
        }
        if !pieces.wrong.is_empty() {
            self.mends(&mut all, &mut pieces).await;
        }
        for piece in pieces.rest() {
            paper.put(&piece);
        }
        paper.end();
        let (said, lines) = pieces.all();
        if said.trim().is_empty() {
            return Err(format!("{}: it had nothing to say. Ask again", self.about.place));
        }
        self.offered = lines;
        self.kept.add(short, &said);
        self.kept.save(self.ctx).await;
        Ok(())
    }

    async fn hear(&self, all: &[(&str, String)], pieces: &mut Pieces, paper: &mut Paper) -> Res<Heard> {
        let heard = line::ask(self.ctx, &self.about, all, |words| {
            for piece in pieces.feed(words, &self.known) {
                paper.put(&piece);
            }
        }).await;
        for piece in pieces.end(&self.known) {
            paper.put(&piece);
        }
        if heard.is_err() {
            paper.end();
        }
        heard
    }

    /// Lines that can't work here: he gets one more try, and nobody sees the wrong ones.
    async fn mends(&self, all: &mut Vec<(&str, String)>, pieces: &mut Pieces) {
        let mut wrong: Vec<String> = pieces.wrong.iter().map(|(line, why)| format!("$ {line}   ({why})")).collect();
        wrong.truncate(MOST_OFFERED);
        all.push(("assistant", pieces.all().0));
        all.push(("user", format!("These lines don't work on Flyback:\n{}\nWrite only the right ones instead, each begins with \"$ \". Nothing else. If there is none write NONE.", wrong.join("\n"))));
        let mut new = Pieces::new(false);
        let mut heard = Vec::new();
        let done = line::ask(self.ctx, &self.about, all, |words| heard.extend(new.feed(words, &self.known))).await;
        heard.extend(new.end(&self.known));
        heard.extend(new.rest());
        let lines = heard.into_iter().filter(|p| done.is_ok() && matches!(p, Piece::Line(_))).collect();
        pieces.mend(lines);
    }
}

/// Each line as a screen can have it.
fn clean(text: &str) -> String {
    text.split('\n').map(flyback_classic::text::clean).collect::<Vec<_>>().join("\n")
}
