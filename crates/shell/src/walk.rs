//! Names of files in large numbers: a folder of a card can have more than 60000.

use crate::{
    fit::{self, Column},
    path,
    streams::{Batch, Input, Step, Stream},
    text,
    work::{Found, Res, Tag, Thing, pause},
};
use alloc::{boxed::Box, collections::VecDeque, format, string::String, vec, vec::Vec};
use flyback_home::{Entry, Ink, Kind, Zone};

/// So many at once: a whole folder, however large it is, and what is left of those around it.
const MOST_NAMES: usize = 70_000;
/// The same with all their paths.
pub const MOST_FILES: usize = 10_000;
const DEEPEST: usize = 200;

/// What it says then.
pub const TOO_MANY: &str = "more than 10000 files at once";

pub fn few(files: usize) -> Res<()> {
    if files > MOST_FILES { Err(TOO_MANY.into()) } else { Ok(()) }
}

fn not_too_many(n: usize) -> Res<()> {
    if n > MOST_NAMES { Err(format!("more than {MOST_NAMES} names at once")) } else { Ok(()) }
}

/// Folders whose entries still have their turn, the innermost last, and what is known of each.
pub struct Walk<T>(Vec<(T, vec::IntoIter<Entry>)>);

pub enum Way<'a, T> {
    To(&'a T, Entry),
    /// All in this one had its turn.
    Out(T),
}

impl<T> Walk<T> {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn enter(&mut self, folder: T, all: Vec<Entry>) -> Res<()> {
        not_too_many(self.0.iter().map(|o| o.1.len()).sum::<usize>() + all.len())?;
        if self.0.len() == DEEPEST {
            return Err("too many folders inside each other".into());
        }
        self.0.push((folder, all.into_iter()));
        Ok(())
    }

    pub fn depth(&self) -> usize {
        self.0.len()
    }

    /// Whether the entry that came last was the last one of its folder.
    pub fn is_last(&self) -> bool {
        self.0.last().is_none_or(|open| open.1.as_slice().is_empty())
    }

    pub fn next(&mut self) -> Option<Way<'_, T>> {
        if self.0.last()?.1.as_slice().is_empty() {
            return self.0.pop().map(|(folder, _)| Way::Out(folder));
        }
        let (folder, rest) = self.0.last_mut()?;
        rest.next().map(|e| Way::To(folder, e))
    }
}

/// Name, size, day and time.
pub const LONG: [Column; 4] = [Column::Name, Column::Right, Column::Extra(1), Column::Extra(2)];
/// Letters of a name that tell one from the other, most of the time.
const ENOUGH: usize = 20;

/// The last three of them.
fn cells(e: &Entry, zone: Zone) -> [String; 4] {
    let size = if e.kind == Kind::Folder { "folder".into() } else { text::size(e.size) };
    let (day, clock) = match zone.local(e.time) {
        0 => Default::default(),
        time => (text::date(time), text::clock(time)),
    };
    [String::new(), size, day, clock]
}

/// What `ls` shows: folders and what of them.
#[derive(Default)]
pub struct Listed {
    /// The words above a folder, its path, what is in it.
    all: VecDeque<(Option<String>, String, vec::IntoIter<Entry>)>,
    /// Something was said already.
    begun: bool,
    n: usize,
    /// How wide name, size, day and time are, where there is a size and a time.
    long: Option<(Vec<usize>, Zone)>,
    /// Letters in a line, if somebody looks at it: then all stand below each other. Through a pipe goes every name.
    room: Option<usize>,
    /// Lines behind all of it.
    pub remarks: Vec<String>,
}

impl Listed {
    pub fn add(&mut self, folder: &str, some: Vec<Entry>) -> Res<()> {
        self.push(None, folder, some)
    }

    /// The same with its name above it.
    pub fn below(&mut self, title: &str, folder: &str, some: Vec<Entry>) -> Res<()> {
        // The name counts, too: an empty folder also needs its line.
        self.n += 1;
        self.push(Some(format!("{title}:")), folder, some)
    }

    fn push(&mut self, title: Option<String>, folder: &str, some: Vec<Entry>) -> Res<()> {
        self.n += some.len();
        not_too_many(self.n)?;
        self.all.push_back((title, folder.into(), some.into_iter()));
        Ok(())
    }

    /// `room`: letters in a line, if somebody looks at it.
    pub fn long(&mut self, room: Option<usize>, zone: Zone) {
        let mut longest = [0; 4];
        for e in self.all.iter().flat_map(|(_, _, some)| some.as_slice()) {
            let [_, size, day, time] = cells(e, zone);
            let wide = [e.name.chars().count(), size.len(), day.len(), time.len()];
            longest.iter_mut().zip(wide).for_each(|(w, n)| *w = n.max(*w));
        }
        self.room = room;
        self.long = Some((fit::widths(&LONG, &longest, 2, room.unwrap_or(usize::MAX), ENOUGH), zone));
    }

    pub fn on(self) -> Input {
        Box::new(self)
    }
}

impl Stream for Listed {
    fn next(&mut self) -> Step<'_> {
        Box::pin(async {
            pause().await;
            let mut out = Vec::new();
            while let Some((title, folder, some)) = self.all.front_mut().filter(|_| out.len() < 256) {
                if let Some(title) = title.take() {
                    if self.begun {
                        out.push(Thing::Row(Vec::new(), None));
                    }
                    let title = match self.room {
                        Some(room) => fit::middle(title.trim_end_matches(':'), room.saturating_sub(1)) + ":",
                        None => title,
                    };
                    out.push(Thing::Row(text::line(Ink::Dim, title), None));
                    self.begun = true;
                }
                let Some(e) = some.next() else {
                    self.all.pop_front();
                    continue;
                };
                self.begun = true;
                out.push(match self.long {
                    // A folder by the words that were typed for it (`ls -d ../texts`).
                    None if e.name.contains('/') || matches!(e.name.as_str(), "." | ".." | "~") => Thing::Entry(Found::new(path::whole(folder, &e.name), e)),
                    None => Thing::Entry(Found::new(path::join(folder, &e.name), e)),
                    // A line each, so that the columns stand below each other.
                    Some((ref wide, zone)) => {
                        let (name, [_, size, day, clock]) = (wide[0], cells(&e, zone));
                        let mut rest = if self.room.is_some() { format!("{size:>0$}", wide[1]) } else { size };
                        for (part, _) in [(format!("  {day}"), wide[2]), (format!(" {clock}"), wide[3])].iter().filter(|(_, w)| !day.is_empty() && *w > 0) {
                            rest += part;
                        }
                        Thing::Row(vec![text::span(Ink::Normal, format!("{:name$}  ", fit::middle(&e.name, name))), text::span(Ink::Dim, String::from(rest.trim_end()))], Some(Tag::File { size: e.size, time: e.time }))
                    }
                });
            }
            if out.is_empty() {
                out.extend(core::mem::take(&mut self.remarks).into_iter().map(|r| Thing::Row(vec![text::span(Ink::Dim, r)], None)));
            }
            Ok((!out.is_empty()).then_some(Batch::Things(out)))
        })
    }
}
