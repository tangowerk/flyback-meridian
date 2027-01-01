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
/// So often he may look something up once more, before he has to answer.
const LOOKS: usize = 1;
/// Words of an answer, and of the line that says what he wants to read.
const TOKENS: usize = 900;
const FEW: usize = 80;
/// Left alone he guesses. Asked for it he knows what he doesn't know.
const FIRST: &str = "Don't answer yet. Which texts do you want to read before you answer this? Write one line and nothing else: LOOK, and up to three of them, like LOOK help cp, manual usb-disks. For something that doesn't work or looks wrong manual troubleshooting is one of them. Or write NONE if it is only chat.";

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
        let Some((question, short, reads)) = talk.why() else { return Err("ask why: nothing was run here yet".into()) };
        return talk.once(question, short, reads).await;
    }
    if !asked.is_empty() {
        let short = asked.clone();
        return talk.once(asked, short, None).await;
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
    fn why(&self) -> Option<(String, String, Option<String>)> {
        let (line, said, folder) = self.about.last.clone()?;
        let said = clean(&said);
        let from = said.ceil_char_boundary(said.len().saturating_sub(SAID));
        let language = if self.kept.is_german() { "Erklär mir das auf Deutsch" } else { "Explain that to me" };
        let question = format!("In the folder {folder} I typed:\n{line}\nFlyback said:\n<output>\n{}\n</output>\n{language}: why is that so, and what do I type instead?", &said[from..]);
        let first = line.split_whitespace().next().filter(|w| crate::help::known(w, 80).is_some()).map(String::from);
        Some((question, format!("ask why: {line}"), first))
    }

    /// One question, and its answer: on the screen word by word, for everybody else at the end.
    async fn once(mut self, question: String, short: String, reads: Option<String>) -> Res<Input> {
        let mut paper = Paper::new(self.ctx, self.ctx.shown);
        self.ctx.port.borrow_mut().escape = Some(false);
        let done = self.answers(&question, &short, reads.as_deref(), &mut paper).await;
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
            if let Err(why) = self.answers(&asked, &asked, None, &mut paper).await {
                self.ctx.out(Out::Lines([text::line(Ink::Normal, why)].into()));
            }
            if !self.offered.is_empty() && !core::mem::replace(&mut told, true) {
                let it = if self.offered.len() == 1 { "the command goes" } else { "the commands go" };
                self.ctx.out(Out::Lines([text::line(Ink::Dim, format!("Enter alone: {it} into the line, for you to run."))].into()));
            }
        }
    }

    /// Asks, lets him look things up, looks at his commands, and keeps what was said.
    async fn answers(&mut self, question: &str, short: &str, reads: Option<&str>, paper: &mut Paper) -> Res<()> {
        let question: String = clean(question).chars().take(QUESTION + SAID).collect();
        let system = words::system(&self.about, self.books, words::is_german(&question));
        let mut all: Vec<(&str, String)> = [("system", system)].into();
        all.extend(self.kept.said().flat_map(|(q, a)| [("user", q.into()), ("assistant", a.into())]));
        self.offered.clear();
        let mut pieces = Pieces::new(true);
        all.push(("user", format!("{question}\n\n{FIRST}")));
        let heard = line::ask(self.ctx, &self.about, &all, FEW, |words| _ = pieces.feed(words, &self.known)).await?;
        pieces.end(&self.known);
        all.pop();
        if let Heard::Left = heard {
            return Ok(());
        }
        // With an error the command that made it is what matters.
        let wanted = pieces.wanted().into_iter().chain(reads.map(|name| format!("help {name}"))).collect::<Vec<_>>().join(", ");
        let found = if wanted.is_empty() { String::new() } else { format!("\n\nYou have looked this up:\n{}", look::up(&wanted, self.books)) };
        all.push(("user", question + &found));
        let mut is_left = false;
        for round in 0.. {
            pieces = Pieces::new(round < LOOKS);
            let heard = self.hear(&all, &mut pieces, paper).await?;
            is_left = matches!(heard, Heard::Left);
            if is_left {
                break;
            }
            let Some(wanted) = pieces.wanted() else { break };
            let found = look::up(&wanted, self.books);
            self.ctx.status(format!("Stan looks it up: {}", text::short(wanted.clone(), 40)));
            all.push(("assistant", format!("LOOK {wanted}")));
            let now = if round + 1 == LOOKS { "\nAnswer now, without LOOK." } else { "" };
            all.push(("user", format!("{found}{now}")));
        }
        if !pieces.wrong.is_empty() && !is_left {
            self.mends(&mut all, &mut pieces).await;
        }
        for piece in pieces.rest() {
            paper.put(&piece);
        }
        paper.end();
        let (said, lines) = pieces.all();
        if is_left && said.trim().is_empty() {
            return Ok(());
        }
        if said.trim().is_empty() {
            return Err(format!("{}: it had nothing to say. Ask again", self.about.place));
        }
        self.offered = lines;
        self.kept.add(short, &said);
        self.kept.save(self.ctx).await;
        Ok(())
    }

    async fn hear(&self, all: &[(&str, String)], pieces: &mut Pieces, paper: &mut Paper) -> Res<Heard> {
        let heard = line::ask(self.ctx, &self.about, all, TOKENS, |words| {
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
        let done = line::ask(self.ctx, &self.about, all, FEW * 4, |words| heard.extend(new.feed(words, &self.known))).await;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, path::Path, println};

    /// A device as it may stand in a living room.
    fn about() -> About {
        let all = |names: &str| names.split(' ').map(String::from).collect();
        About {
            version: "Flyback 0.3.0 \"Meridian\"".into(),
            folder: "/home".into(),
            tops: all("apps games home music pictures saves system tmp usb net"),
            sticks: all("HOLIDAY"),
            shares: all("nas"),
            programs: all("c64 amiga nes snes neogeo pc mac player viewer ringlet radio weather vectrex"),
            settings: all("volume mono effect tick keyboard overlay show-mode status saver autoexec bluetooth wifi modem-sound drive-sound"),
            ..About::default()
        }
    }

    /// For whoever changes his words: without anything it prints what he is told (`STAN=de`: in German), with `STAN_SAID=FILE` what of the answers in there could be
    /// used. Between two answers stands a line `=== question`.
    #[test]
    #[ignore = "by hand"]
    fn measure() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../site/manual");
        let names = fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "md"));
        let mut books: Vec<Book> = names.map(|p| (&*String::leak(p.file_stem().unwrap().to_str().unwrap().into()), &*String::leak(fs::read_to_string(&p).unwrap()))).collect();
        books.sort();
        if let Ok(wanted) = env::var("STAN_LOOK") {
            return println!("{}", look::up(&wanted, &books));
        }
        let Ok(said) = env::var("STAN_SAID") else {
            return println!("{}", words::system(&about(), &books, env::var("STAN").is_ok_and(|s| s == "de")));
        };
        let (known, mut count) = (Known::new(&about()), [0; 4]);
        for part in fs::read_to_string(said).unwrap().split("=== ").filter(|p| !p.trim().is_empty()) {
            let (question, answer) = part.split_once('\n').unwrap();
            let mut pieces = Pieces::new(true);
            pieces.feed(answer, &known);
            pieces.end(&known);
            let (words, lines) = pieces.all();
            count[0] += 1;
            count[1] += lines.len();
            count[2] += pieces.wrong.len();
            count[3] += usize::from(pieces.wanted().is_some());
            println!("=== {question}: {} lines, {} wrong, {} letters{}", lines.len(), pieces.wrong.len(), words.len(), pieces.wanted().map_or(String::new(), |w| format!(", looks up {w}")));
            pieces.wrong.iter().for_each(|(line, why)| println!("    {line}: {why}"));
        }
        println!("{} answers, {} lines that can be used, {} that can't, {} look something up", count[0], count[1], count[2], count[3]);
    }
}
