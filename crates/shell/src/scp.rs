//! `scp`: files from here to another computer and back, by SFTP over SSH, as others have it, too. Who is let in and whom we trust is as with `ssh`.
//!
//! The names and sizes that the other side says aren't believed: a name is only a name here, never a way to another folder, and a file is there only
//! once all of it came. There it is written as `scp` does it everywhere: into its place at once.

use crate::{
    call,
    commands::{Done, May, may_replace, none, piece, say},
    net::{PIECE as SOME, SECOND, Wire},
    path,
    safe::Pen,
    streams::Input,
    table::{Flags, how_to},
    text,
    work::{Ctx, Found, Res, says},
};
use alloc::{collections::{BTreeMap, VecDeque}, format, string::{String, ToString}, vec, vec::Vec};
use luneo_beam_files::is_name;
use luneo_beam_home::{Fault, News, Stage};
use luneo_beam_sftp::{About, Answer, Ask, Client, END, PIECE};

const SILENT_US: u64 = 60 * SECOND;
const TELL_US: u64 = SECOND / 4;
/// Pieces that are on their way at once: more don't fit into the window of the line.
const READS: usize = 4;
const WRITES: usize = 8;
/// Bytes that wait here to go out.
const WAITING: usize = 64 << 10;
/// Folders in folders, and names in one of them.
const DEEP: usize = 40;
const MOST_NAMES: usize = 70_000;

/// `kim@pc:games/x`
#[derive(Clone, Debug, PartialEq, Eq)]
struct Far {
    user: Option<String>,
    host: String,
    path: String,
}

/// `None`: a file here. None of them has a colon in its name.
fn far(word: &str) -> Option<Far> {
    let (place, path) = word.split_once(':').filter(|(place, _)| !place.contains('/'))?;
    let (user, host) = place.rsplit_once('@').map_or((None, place), |(u, h)| (Some(u.to_string()), h));
    // The other side starts at home; it doesn't know this sign.
    let path = if path == "~" { "" } else { path.strip_prefix("~/").unwrap_or(path) };
    let path = if path.is_empty() { "." } else { path };
    Some(Far { user: user.filter(|u| !u.is_empty()), host: host.into(), path: path.into() })
}

fn join(folder: &str, name: &str) -> String {
    if folder == "." { name.into() } else { format!("{}/{name}", folder.trim_end_matches('/')) }
}

/// Something of the other side: its path, and what it is.
struct There {
    path: String,
    about: About,
}

struct Line<'a> {
    ctx: &'a Ctx,
    wire: Wire,
    client: Client,
    host: String,
    answers: BTreeMap<u32, Answer>,
    /// When something moved last.
    moved: u64,
    done: Done,
    several: bool,
    quiet: bool,
    told: u64,
}

impl<'a> Line<'a> {
    async fn open(ctx: &'a Ctx, far: &Far, port: Option<u16>, done: Done, several: bool, quiet: bool) -> Res<Self> {
        let (wire, early) = call::files(ctx, &far.host, port, far.user.clone()).await?;
        let mut client = Client::default();
        client.feed(&early);
        let moved = ctx.port.borrow().now;
        let mut line = Self { ctx, wire, client, host: far.host.clone(), answers: BTreeMap::new(), moved, done, several, quiet, told: 0 };
        while !line.client.is_ready() {
            line.turn().await?;
        }
        Ok(line)
    }

    fn says(&self, path: &str, why: &str) -> String {
        format!("{}:{}: {why}", self.host, text::short(path.into(), 200))
    }

    /// Sends some, and takes what came.
    async fn turn(&mut self) -> Res<()> {
        let out = self.client.output();
        let (sent, news, stage) = self.wire.turn(out[..out.len().min(SOME)].to_vec()).await;
        self.client.sent(sent);
        let now = self.ctx.port.borrow().now;
        if sent > 0 || !news.is_empty() {
            self.moved = now;
        }
        let silent = news.is_empty();
        for news in news {
            // What it says beside the files is for nobody.
            if let News::Bytes(bytes, false) = news {
                self.client.feed(&bytes);
                while let Some((id, answer)) = self.client.answer().map_err(|why| format!("{}: {}", self.host, why.0))? {
                    self.answers.insert(id, answer);
                }
            }
        }
        match stage {
            Stage::Failed(why) if silent => Err(format!("{}: {why}", self.host)),
            Stage::Ended(_) if silent && !self.client.is_ready() => Err(format!("{}: it doesn't give files away (no SFTP)", self.host)),
            Stage::Ended(_) if silent => Err(format!("{}: the other side has hung up", self.host)),
            _ if now > self.moved + SILENT_US => Err(format!("{}: it says nothing any more", self.host)),
            _ => Ok(()),
        }
    }

    async fn begin(&mut self, ask: Ask<'_>) -> Res<u32> {
        loop {
            if let Some(id) = self.client.ask(ask.clone()) {
                return Ok(id);
            }
            self.turn().await?;
        }
    }

    async fn answer(&mut self, id: u32) -> Res<Answer> {
        loop {
            if let Some(answer) = self.answers.remove(&id) {
                return Ok(answer);
            }
            self.turn().await?;
        }
    }

    async fn ask(&mut self, ask: Ask<'_>) -> Res<Answer> {
        let id = self.begin(ask).await?;
        self.answer(id).await
    }

    fn no(&self, path: &str, answer: Answer) -> String {
        match answer {
            Answer::Status(luneo_beam_sftp::NOT_FOUND, _) => self.says(path, "not found"),
            Answer::Status(3, _) => self.says(path, "it isn't allowed"),
            Answer::Status(_, words) if !words.is_empty() => self.says(path, &words),
            _ => self.says(path, "it doesn't work there"),
        }
    }

    async fn good(&mut self, path: &str, ask: Ask<'_>) -> Res<()> {
        match self.ask(ask).await? {
            Answer::Status(0, _) => Ok(()),
            other => Err(self.no(path, other)),
        }
    }

    async fn handle(&mut self, path: &str, ask: Ask<'_>) -> Res<Vec<u8>> {
        match self.ask(ask).await? {
            Answer::Handle(handle) => Ok(handle),
            other => Err(self.no(path, other)),
        }
    }

    async fn look(&mut self, path: &str) -> Res<Option<About>> {
        match self.ask(Ask::Look(path)).await? {
            Answer::About(about) => Ok(Some(about)),
            Answer::Status(luneo_beam_sftp::NOT_FOUND, _) => Ok(None),
            other => Err(self.no(path, other)),
        }
    }

    /// What is in a folder there, without `.` and `..`. A name that can't be read is said and left out.
    async fn list(&mut self, path: &str) -> Res<Vec<(String, About)>> {
        let handle = self.handle(path, Ask::OpenFolder(path)).await?;
        let mut all = Vec::new();
        loop {
            match self.ask(Ask::List(&handle)).await? {
                Answer::Names(names) => {
                    if names.is_empty() || all.len() + names.len() > MOST_NAMES {
                        return Err(self.says(path, "too many files in it"));
                    }
                    for (name, about) in names {
                        match String::from_utf8(name) {
                            Ok(name) if name == "." || name == ".." => (),
                            // Else it would be a way to somewhere else.
                            Ok(name) if !name.contains(['/', '\0']) => all.push((name, about)),
                            Ok(name) => self.ctx.fault(self.says(path, &format!("{} is no name", shown(&name)))),
                            Err(e) => self.ctx.fault(self.says(path, &format!("{} is no name", shown(&String::from_utf8_lossy(e.as_bytes()))))),
                        }
                    }
                }
                Answer::Status(END, _) => break,
                other => return Err(self.no(path, other)),
            }
        }
        self.good(path, Ask::Close(&handle)).await?;
        Ok(all)
    }

    fn tell(&mut self, name: &str, at: u64, all: Option<u64>) {
        let now = self.ctx.port.borrow().now;
        if !self.quiet && now >= self.told + TELL_US {
            self.told = now;
            let of = all.map_or(String::new(), |n| format!(" of {}", text::size(n)));
            self.ctx.status(format!("{}  {}{of}", shown(name), text::size(at)));
        }
    }

    /// One file from there. An error in it leaves nothing of it here.
    async fn get(&mut self, from: &There, handle: &[u8], to: &str, over: bool) -> Res<()> {
        let mut pen = Pen::on(self.ctx, to, over, piece(to)).await;
        let result = match self.pieces(from, handle, &mut pen).await {
            Ok(()) => pen.finish().await,
            wrong => wrong,
        };
        if result.is_err() {
            pen.give_up().await;
            return result;
        }
        self.done.files += 1;
        // Nothing depends on how that goes: it was only read.
        self.ask(Ask::Close(handle)).await?;
        Ok(())
    }

    async fn pieces(&mut self, from: &There, handle: &[u8], pen: &mut Pen) -> Res<()> {
        let (mut asked, mut next, mut at, mut end) = (VecDeque::new(), 0, 0, false);
        loop {
            while !end && asked.len() < READS {
                asked.push_back((self.begin(Ask::Read(handle, next, PIECE as u32)).await?, PIECE));
                next += PIECE as u64;
            }
            let Some((id, len)) = asked.pop_front() else { break };
            match self.answer(id).await? {
                // What was asked for behind the end.
                _ if end => (),
                Answer::Data(data) if !data.is_empty() && data.len() <= len => {
                    pen.add(&data).await?;
                    at += data.len() as u64;
                    if data.len() < len {
                        // It may give less at once: the rest comes before all others.
                        asked.push_front((self.begin(Ask::Read(handle, at, (len - data.len()) as u32)).await?, len - data.len()));
                    }
                    self.tell(path::name(&from.path), at, from.about.size);
                }
                Answer::Status(END, _) => end = true,
                Answer::Data(_) => return Err(self.says(&from.path, "the other side sends rubbish")),
                other => return Err(self.no(&from.path, other)),
            }
        }
        // Some files of a system say 0 and have more.
        if from.about.size.is_some_and(|size| at < size) { Err(self.says(&from.path, "the end of it is missing")) } else { Ok(()) }
    }

    async fn put(&mut self, from: &Found, to: &str) -> Res<()> {
        let handle = self.handle(to, Ask::Create(to)).await?;
        let (mut asked, mut at, mut end) = (VecDeque::new(), 0, false);
        while !end || !asked.is_empty() {
            while !end && asked.len() < WRITES && self.client.output().len() < WAITING {
                let data = self.ctx.read(&from.path, at, PIECE).await?;
                if data.is_empty() {
                    end = true;
                } else {
                    asked.push_back(self.begin(Ask::Write(&handle, at, &data)).await?);
                    at += data.len() as u64;
                    self.tell(path::name(&from.path), at, Some(from.entry.size));
                }
            }
            if let Some(id) = asked.pop_front() {
                match self.answer(id).await? {
                    Answer::Status(0, _) => (),
                    other => return Err(self.no(to, other)),
                }
            }
        }
        // A full disk may only be noticed now.
        self.good(to, Ask::Close(&handle)).await?;
        self.done.files += 1;
        Ok(())
    }

    /// From there to here, folders with all that is in them.
    async fn take(&mut self, from: There, to: String, folders: bool) -> Res<()> {
        let mut todo = vec![(from, to, 0)];
        while let Some((mut from, to, deep)) = todo.pop() {
            let ctx = self.ctx;
            // Whoever is asked for by name may be a link: that was looked up already.
            if deep > 0 && !from.about.is_folder() && !from.about.is_file() {
                match self.look(&from.path).await? {
                    // Folders could lead in circles.
                    Some(about) if about.is_file() => from.about = about,
                    _ => {
                        ctx.fault(self.says(&from.path, "is a link or no file, left out"));
                        continue;
                    }
                }
            }
            if !from.about.is_folder() {
                if !from.about.is_file() {
                    ctx.fault(self.says(&from.path, "is no file, left out"));
                    continue;
                }
                match may_replace(ctx, &to, self.several, &mut self.done).await? {
                    May::Keep => (),
                    May::Make => self.one(&from, &to, false).await?,
                    May::Replace(old) => self.one(&from, &old.path, true).await?,
                }
                continue;
            }
            if !folders {
                ctx.fault(self.says(&from.path, "is a folder, -r copies it"));
                continue;
            }
            if deep >= DEEP {
                return Err(self.says(&from.path, "too many folders in each other"));
            }
            match ctx.look(&to).await? {
                Some(t) if !t.is_folder() => return Err(says(&to, &Fault::NotAFolder)),
                Some(_) => (),
                None => ctx.make_folder(&to).await.map_err(|e| says(&to, &e))?,
            }
            self.several = true;
            let mut inside = self.list(&from.path).await?;
            inside.sort_by(|a, b| b.0.cmp(&a.0));
            for (name, about) in inside {
                let path = join(&from.path, &name);
                if is_name(&name) {
                    todo.push((There { path, about }, path::join(&to, &name), deep + 1));
                } else {
                    ctx.fault(self.says(&path, "no file here can have this name"));
                }
            }
        }
        Ok(())
    }

    /// One that can't be read doesn't stop the others; a card that is full or a line that is gone does.
    async fn one(&mut self, from: &There, to: &str, over: bool) -> Res<()> {
        match self.ask(Ask::Open(&from.path)).await? {
            Answer::Handle(handle) => self.get(from, &handle, to, over).await,
            other => {
                self.ctx.fault(self.no(&from.path, other));
                Ok(())
            }
        }
    }

    async fn bring(&mut self, from: Found, to: String, folders: bool) -> Res<()> {
        let mut todo = vec![(from, to, 0)];
        while let Some((from, to, deep)) = todo.pop() {
            if !from.is_folder() {
                self.put(&from, &to).await?;
                continue;
            }
            if !folders {
                self.ctx.fault(format!("{}: is a folder, -r copies it", path::shown(&from.path)));
                continue;
            }
            if deep >= DEEP {
                return Err(format!("{}: too many folders in each other", path::shown(&from.path)));
            }
            match self.look(&to).await? {
                Some(about) if !about.is_folder() => return Err(self.says(&to, "isn't a folder")),
                Some(_) => (),
                None => self.good(&to, Ask::MakeFolder(&to)).await?,
            }
            let mut inside = self.ctx.list(&from.path).await?;
            inside.reverse();
            for e in inside {
                let to = join(&to, &e.name);
                todo.push((Found::new(path::join(&from.path, &e.name), e), to, deep + 1));
            }
        }
        Ok(())
    }

    /// The files that a word means there; `*` and `?` in the last name, also in quotes: those are for the shell here.
    async fn find(&mut self, typed: &str) -> Res<Vec<There>> {
        let (folder, name) = typed.rsplit_once('/').map_or((".", typed), |(f, n)| (if f.is_empty() { "/" } else { f }, n));
        if let Some(about) = self.look(typed).await? {
            return Ok(vec![There { path: typed.into(), about }]);
        }
        if !path::is_pattern(name) {
            return Err(self.says(typed, "not found"));
        }
        let mut all: Vec<_> = self.list(folder).await?.into_iter().filter(|(n, _)| path::fits(name, n) && (name.starts_with('.') || !path::is_hidden(n))).collect();
        if all.is_empty() {
            return Err(self.says(typed, "nothing fits"));
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));
        let mut found = Vec::new();
        for (name, about) in all {
            let path = join(folder, &name);
            let about = if about.is_file() || about.is_folder() { about } else { self.look(&path).await?.unwrap_or(about) };
            found.push(There { path, about });
        }
        Ok(found)
    }

    /// The last name of a path there. `.` and the like have one, too, but only the other side knows it.
    async fn name(&mut self, typed: &str) -> Res<String> {
        let last = |p: &str| p.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_string();
        let mut name = last(typed);
        if ["", ".", ".."].contains(&&*name)
            && let Answer::Names(names) = self.ask(Ask::Whole(typed)).await?
            && let Some((whole, _)) = names.first()
        {
            name = last(&String::from_utf8_lossy(whole));
        }
        if is_name(&name) { Ok(name) } else { Err(self.says(typed, "no file here can have this name")) }
    }
}

/// Names of others may have anything in them.
fn shown(name: &str) -> String {
    text::short(name.chars().map(|c| if c.is_control() { '?' } else { c }).collect(), 60)
}

/// `local`: the files here that the words mean, if it goes from here to there.
pub async fn scp(ctx: &Ctx, flags: Flags, mut words: Vec<String>, local: Vec<Found>) -> Res<Input> {
    let has = |c: char| flags.iter().any(|f| f.0 == c);
    let port = flags.iter().rev().find(|f| f.0 == 'P').map(|f| crate::net::port(&f.1)).transpose()?;
    let (folders, quiet) = (has('r'), has('q') || ctx.sure);
    let Some(to) = words.pop().filter(|_| !words.is_empty()) else { return Err(format!("scp: what and where to? {}", how_to("scp"))) };
    let mut done = Done { all: ctx.sure, ..Done::default() };
    let several = words.len() > 1 || local.len() > 1;
    if let Some(there) = far(&to) {
        let mut line = Line::open(ctx, &there, port, done, several, quiet).await?;
        let about = line.look(&there.path).await?;
        let is_folder = about.is_some_and(|a| a.is_folder());
        if !is_folder && (several || there.path.ends_with('/')) {
            return Err(line.says(&there.path, if about.is_some() { "isn't a folder" } else { "not found" }));
        }
        for from in local {
            let to = if is_folder { join(&there.path, path::name(&from.path)) } else { there.path.clone() };
            line.bring(from, to, folders).await?;
        }
        done = line.done;
    } else {
        let whole = ctx.whole(&to);
        let target = ctx.look(&whole).await?;
        let is_folder = target.as_ref().is_some_and(Found::is_folder);
        let whole = target.as_ref().map_or(whole, |t| t.path.clone());
        let must = |several: bool| if !is_folder && (several || to.ends_with('/')) { Err(says(&whole, if target.is_some() { &Fault::NotAFolder } else { &Fault::NotFound })) } else { Ok(()) };
        must(several)?;
        let mut line: Option<(Far, Line)> = None;
        let (mut wrong, all) = (None, words.len());
        let mut n = 0;
        for word in words {
            let from = far(&word).ok_or_else(|| format!("scp: {word}: from there or from here, not both"))?;
            let same = line.as_ref().is_some_and(|(f, _)| (&f.user, &f.host) == (&from.user, &from.host));
            if !same {
                let before = line.take().map(|(_, l)| l.done);
                line = Some((from.clone(), Line::open(ctx, &from, port, before.unwrap_or(core::mem::take(&mut done)), several, quiet).await?));
            }
            let Some((_, line)) = &mut line else { continue };
            // One of several that isn't there doesn't stop the rest.
            let found = match line.find(&from.path).await {
                Ok(found) => found,
                Err(why) => {
                    n += 1;
                    if let Some(before) = wrong.replace(why) {
                        ctx.fault(before);
                    }
                    continue;
                }
            };
            must(found.len() > 1)?;
            line.several |= found.len() > 1;
            for one in found {
                let to = if is_folder { path::join(&whole, &line.name(&one.path).await?) } else { whole.clone() };
                line.take(one, to, folders).await?;
            }
        }
        match wrong {
            Some(why) if n == all => return Err(why),
            why => why.into_iter().for_each(|why| ctx.fault(why)),
        }
        done = line.map(|(_, l)| l.done).unwrap_or_default();
        // Whoever reads that it is done may pull the stick out.
        if done.files > 0 {
            ctx.settle(&whole).await?;
        }
    }
    Ok(if quiet { none() } else { say(text::count(done.files, "file")) })
}

/// Whether it goes from here to there: then the files here have to be found first.
pub fn is_from_here(words: &[String]) -> Res<bool> {
    let Some((to, from)) = words.split_last() else { return Ok(false) };
    let n = from.iter().filter(|w| far(w).is_some()).count();
    match (far(to).is_some(), n) {
        (true, 0) => Ok(true),
        (true, _) => Err("scp: from one computer to another: only by way of this one".into()),
        (false, 0) if !from.is_empty() => Err("scp: which other computer? name:path, or cp for files here".into()),
        (false, n) if n < from.len() => Err("scp: from there or from here, not both".into()),
        _ => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        let is = |word: &str, user: Option<&str>, host: &str, path: &str| assert_eq!(far(word), Some(Far { user: user.map(Into::into), host: host.into(), path: path.into() }));
        is("kim@pc:games/x", Some("kim"), "pc", "games/x");
        is("pc:", None, "pc", ".");
        is("pc:~/x:y", None, "pc", "x:y");
        is("kim@home@pc:/", Some("kim@home"), "pc", "/");
        assert_eq!((far("a/b:c"), far("abc")), (None, None));
        assert_eq!((join(".", "a"), join("/", "a"), join("x/", "a")), ("a".into(), "/a".into(), "x/a".into()));
    }
}
