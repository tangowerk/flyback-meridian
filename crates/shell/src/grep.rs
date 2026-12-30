//! `grep`: lines with a pattern in them. Entries of a folder stay entries.

use crate::{
    regex::{Desk, Regex},
    streams::{Batch, Files, Input, Lines, Step, Stream},
    text,
    work::{Ctx, Found, Thing, pause},
};
use alloc::{boxed::Box, collections::VecDeque, format, string::String, vec::Vec};
use luneo_beam_home::{Ink, Line};

/// More places in a line aren't marked.
const MOST_MARKS: usize = 100;
/// The path of the pipe, if it stands among files.
pub const PIPE: &str = "-";
/// Lines around a hit.
pub const MOST_AROUND: usize = 100;

#[derive(Default)]
pub struct How {
    pub finds: Vec<Regex>,
    pub without: bool,
    pub word: bool,
    pub line: bool,
    pub numbers: bool,
    pub count: bool,
    /// Only the names of files with one, or without.
    pub names: Option<bool>,
    pub only: bool,
    pub named: bool,
    /// Not more hits in a file.
    pub most: Option<usize>,
    pub before: usize,
    pub behind: usize,
}

pub struct Grep {
    ctx: Ctx,
    how: How,
    /// What comes through the pipe, or files.
    input: Option<Lines>,
    /// The pipe, if it has its turn among them.
    pipe: Option<Input>,
    files: VecDeque<Found>,
    now: Option<Found>,
    /// Lines and hits of this one.
    n: usize,
    hits: usize,
    around: VecDeque<(usize, Thing)>,
    /// So many lines behind a hit still come.
    after: usize,
    /// The last line that was said.
    said: usize,
    any: bool,
    desk: Desk,
    /// How it went counts.
    last: bool,
}

type Places = Vec<(usize, usize)>;

impl Grep {
    pub fn on(ctx: &Ctx, input: Option<Input>, files: Vec<Found>, how: How, last: bool) -> Input {
        let (input, pipe) = if files.is_empty() { (input, None) } else { (None, input) };
        Box::new(Self { ctx: ctx.clone(), how, input: input.map(Lines::on), pipe, files: files.into(), now: None, n: 0, hits: 0, around: VecDeque::new(), after: 0, said: 0, any: false, desk: Desk::default(), last })
    }

    /// `None`: it doesn't fit.
    async fn places(&mut self, text: &[char]) -> Option<Places> {
        let mut places = Places::new();
        let word = |i: Option<usize>| i.and_then(|i| text.get(i)).is_some_and(|c| c.is_alphanumeric() || *c == '_');
        for r in &self.how.finds {
            let mut at = 0;
            while at <= text.len() && places.len() < MOST_MARKS {
                let Some(hit) = r.find(text, at, &mut self.desk).await else { break };
                let (from, to) = hit.all();
                let fits = (!self.how.line || (from, to) == (0, text.len())) && (!self.how.word || from < to && !word(from.checked_sub(1)) && !word(Some(to)));
                if fits {
                    places.push((from, to));
                    // More of them only matter for whoever marks them.
                    if self.how.without || self.how.count {
                        break;
                    }
                }
                at = if fits && to > from { to } else { from + 1 };
            }
            if !places.is_empty() {
                break;
            }
        }
        (!places.is_empty()).then_some(places)
    }

    fn head(&self, n: usize, sign: char) -> Line {
        let mut head = String::new();
        if self.how.named && let Some(f) = &self.now {
            head += &format!("{}{sign}", f.entry.name);
        }
        if self.how.numbers {
            head += &format!("{n}{sign}");
        }
        if head.is_empty() { Vec::new() } else { text::line(Ink::Dim, head) }
    }

    fn row(&self, n: usize, thing: Thing, sign: char, marks: &Places) -> Thing {
        let head = self.head(n, sign);
        match thing {
            Thing::Row(line, at) => {
                let mut row = head;
                row.extend(mark(line, marks));
                Thing::Row(row, at)
            }
            thing if head.is_empty() => thing,
            thing => {
                let mut row = head;
                row.extend(text::line(Ink::Normal, thing.text()));
                Thing::Row(row, None)
            }
        }
    }

    async fn line(&mut self, thing: Thing, out: &mut Vec<Thing>) {
        self.n += 1;
        let chars: Vec<char> = thing.text().chars().collect();
        let places = self.places(&chars).await;
        if places.is_some() == self.how.without {
            if self.after > 0 {
                self.after -= 1;
                self.said = self.n;
                out.push(self.row(self.n, thing, '-', &Vec::new()));
            } else if self.how.before > 0 {
                if self.around.len() == self.how.before {
                    self.around.pop_front();
                }
                self.around.push_back((self.n, thing));
            }
            return;
        }
        self.hits += 1;
        self.any = true;
        if self.how.count || self.how.names.is_some() {
            return;
        }
        let places = places.unwrap_or_default();
        if self.how.only {
            for (from, to) in places.into_iter().filter(|(from, to)| to > from) {
                let mut row = self.head(self.n, ':');
                row.extend(text::line(Ink::Normal, chars[from..to].iter().collect::<String>()));
                out.push(Thing::Row(row, None));
            }
            return;
        }
        let first = self.around.front().map_or(self.n, |a| a.0);
        if self.how.before + self.how.behind > 0 && self.said > 0 && first > self.said + 1 {
            out.push(Thing::Row(text::line(Ink::Dim, "--"), None));
        }
        while let Some((n, thing)) = self.around.pop_front() {
            out.push(self.row(n, thing, '-', &Vec::new()));
        }
        out.push(self.row(self.n, thing, ':', &places));
        self.said = self.n;
        self.after = self.how.behind;
    }

    /// The end of a file, or of what came through the pipe.
    fn done(&mut self, out: &mut Vec<Thing>) {
        let name: String = self.now.as_ref().map_or("(input)".into(), |f| f.entry.name.clone());
        if self.how.count {
            let head = if self.how.named { format!("{name}:") } else { String::new() };
            out.push(Thing::Row(text::line(Ink::Normal, format!("{head}{}", self.hits)), None));
        } else if self.how.names == Some(self.hits > 0) {
            self.any = true;
            out.push(match self.now.take() {
                Some(f) => Thing::Entry(f),
                None => Thing::Row(text::line(Ink::Normal, name), None),
            });
        }
        (self.now, self.n, self.hits, self.after, self.input) = (None, 0, 0, 0, None);
        self.around.clear();
    }
}

/// The line with these places brighter. Whoever has inks of its own keeps them.
fn mark(line: Line, places: &Places) -> Line {
    let [one] = &line[..] else { return line };
    if places.is_empty() {
        return line;
    }
    let (chars, mut marked, mut from): (Vec<char>, _, _) = (one.text.chars().collect(), Line::new(), 0);
    let mut push = |ink, piece: &[char]| {
        if !piece.is_empty() {
            marked.push(text::span(ink, piece.iter().collect::<String>()));
        }
    };
    for (start, end) in places {
        push(one.ink, &chars[from..*start]);
        push(Ink::Bright, &chars[*start..*end]);
        from = *end;
    }
    push(one.ink, &chars[from..]);
    marked
}

impl Stream for Grep {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            let mut out = Vec::new();
            while out.is_empty() {
                let Some(input) = &mut self.input else {
                    let Some(found) = self.files.pop_front() else {
                        if !self.any && self.last {
                            self.ctx.code(1);
                        }
                        return Ok(None);
                    };
                    self.input = Some(Lines::on(match self.pipe.take_if(|_| found.path == PIPE) {
                        Some(pipe) => pipe,
                        None => Files::of(&self.ctx, [found.clone()].into())?,
                    }));
                    self.now = Some(found);
                    continue;
                };
                let enough = self.how.most.is_some_and(|m| self.hits >= m) && self.after == 0 || self.how.names.is_some() && self.hits > 0;
                match if enough { None } else { input.next().await? } {
                    Some(Batch::Things(things)) => {
                        for thing in things {
                            if self.how.most.is_some_and(|m| self.hits >= m) && self.after == 0 {
                                break;
                            }
                            self.line(thing, &mut out).await;
                        }
                    }
                    _ => {
                        self.done(&mut out);
                        pause().await;
                    }
                }
            }
            Ok(Some(Batch::Things(out)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks() {
        let marked = mark(text::line(Ink::Normal, "a Big big"), &[(2, 5), (6, 9)].into());
        assert_eq!(marked.iter().map(|s| (s.ink, s.text.as_str())).collect::<Vec<_>>(), [(Ink::Normal, "a "), (Ink::Bright, "Big"), (Ink::Normal, " "), (Ink::Bright, "big")]);
        assert_eq!(mark(text::line(Ink::Normal, "abc"), &Vec::new()), text::line(Ink::Normal, "abc"));
    }
}
