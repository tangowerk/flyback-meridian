//! `ftp`: files from a server and to it, with the words of the old client, or in one line with an address. `curl` and `wget` use it for such addresses.
//!
//! The server only says a port for its files, never another computer. A file is written beside its place as `name.part` and stays there if the line
//! breaks off: `reget` goes on with it. Nothing here is replaced, nor there, without a question.

use crate::{
    cable::Cable,
    commands::{Done, May, files, may_replace, piece},
    net::{self, SECOND},
    parse::{self, Word},
    pack::at_once,
    path,
    safe::Pen,
    streams::{Batch, Input, Lines, Tap, Work},
    table::{Flags, how_to},
    text,
    work::{Ctx, Found, Out, Res, Thing, says},
};
use alloc::{format, string::{String, ToString}, vec, vec::Vec};
use flyback_classic::{Lines as Rows, ftp::{Address, COMMANDS, Ends, Entry, PORT, Replies, Reply, command, known, listed, told}, text::line as shown};
use flyback_files::is_name;
use flyback_home::{Fault, Ink, SocketAddrV4, Way};

/// So long one answer may take in all, and one that only says why something broke off.
const ANSWER_US: u64 = 120 * SECOND;
const WHY_US: u64 = 3 * SECOND;
const TELL_US: u64 = SECOND / 4;
/// Of a list, and of a file that is on its way out.
const LONGEST_LIST: usize = 2 << 20;
const MOST_ENTRIES: usize = 20_000;
const WAITING: usize = 32 << 10;
const NOBODY: &str = "nobody is there. open name goes to a server";
const GUEST: &str = "anonymous";

/// Where a file goes that is fetched.
#[derive(Clone, Debug)]
pub enum To {
    Pipe,
    /// The whole path of it.
    File(String),
}

struct Server {
    cable: Cable,
    replies: Replies,
    /// What it says that it can.
    can: Option<Reply>,
    /// It knows the newer way to open a line for files.
    extended: bool,
    /// Its names aren't UTF-8.
    latin: bool,
    /// Its files come as they are; `None`: nothing was said yet.
    binary: Option<bool>,
}

impl Server {
    async fn open(ctx: &Ctx, host: &str, port: u16) -> Res<(Self, Reply)> {
        ctx.status(format!("calling {host}"));
        let cable = Cable::open(ctx, host, port, false).await?;
        let mut server = Self { cable, replies: Replies::default(), can: None, extended: true, latin: false, binary: None };
        let mut hello = server.reply(ctx, ANSWER_US).await?;
        // "Ready in a moment."
        while hello.kind() == 1 {
            hello = server.reply(ctx, ANSWER_US).await?;
        }
        if hello.is_good() { Ok((server, hello)) } else { Err(server.no("", &hello)) }
    }

    fn no(&self, name: &str, reply: &Reply) -> String {
        let words = text::short(reply.words().into(), 200);
        self.cable.says(&if name.is_empty() { words } else { format!("{}: {words}", shown(name.as_bytes())) })
    }

    async fn reply(&mut self, ctx: &Ctx, patience: u64) -> Res<Reply> {
        let end = ctx.port.borrow().now + patience;
        loop {
            if let Some(reply) = self.replies.reply().map_err(|why| self.cable.says(why))? {
                return Ok(reply);
            }
            if self.cable.over {
                return Err(self.cable.says("the server has hung up"));
            }
            let came = self.cable.turn().await?;
            if came.is_empty() && ctx.port.borrow().now > end {
                return Err(self.cable.says("no answer"));
            }
            self.replies.feed(&came);
        }
    }

    /// The first answer to a command.
    async fn say(&mut self, ctx: &Ctx, verb: &str, what: &str) -> Res<Reply> {
        let mut line = command(verb, what).ok_or_else(|| format!("{}: no server can be asked for this name", shown(what.as_bytes())))?;
        if self.latin && what.chars().all(|c| (c as u32) < 256) {
            line = line_of_latin(verb, what);
        }
        self.cable.send(&line);
        self.reply(ctx, ANSWER_US).await
    }

    async fn good(&mut self, ctx: &Ctx, verb: &str, what: &str) -> Res<Reply> {
        let reply = self.say(ctx, verb, what).await?;
        if reply.is_good() { Ok(reply) } else { Err(self.no(what, &reply)) }
    }

    /// `password`: `None` asks for it if the server wants one.
    async fn enter(&mut self, ctx: &Ctx, user: &str, password: Option<String>) -> Res<Reply> {
        let mut reply = self.say(ctx, "USER", user).await?;
        if reply.kind() == 3 {
            let password = match password {
                Some(password) => password,
                None if user == GUEST => "flyback@".into(),
                None if !ctx.screen || ctx.sure => return Err(self.cable.says("it wants a password, and nobody is there who could type it")),
                None => {
                    ctx.out(Out::Lines(vec![text::line(Ink::Normal, format!("Password of {user} (anybody on the way there can read it):"))]));
                    ctx.ask_secret().await
                }
            };
            reply = self.say(ctx, "PASS", &password).await?;
        }
        if !reply.is_good() {
            return Err(self.no("", &reply));
        }
        self.can = self.say(ctx, "FEAT", "").await.ok().filter(Reply::is_good);
        if self.can("UTF8") {
            // Some want to be told.
            self.say(ctx, "OPTS", "UTF8 ON").await?;
        }
        Ok(reply)
    }

    fn can(&self, what: &str) -> bool {
        self.can.as_ref().is_some_and(|c| c.has(what))
    }

    async fn kind(&mut self, ctx: &Ctx, binary: bool) -> Res<()> {
        if self.binary != Some(binary) {
            self.good(ctx, "TYPE", if binary { "I" } else { "A" }).await?;
            self.binary = Some(binary);
        }
        Ok(())
    }

    /// The line for a file: always from here to there, and to nobody else than the one who was called.
    async fn data(&mut self, ctx: &Ctx) -> Res<Cable> {
        let mut port = None;
        if self.extended {
            port = self.say(ctx, "EPSV", "").await?.port();
            self.extended = port.is_some();
        }
        if port.is_none() {
            let reply = self.say(ctx, "PASV", "").await?;
            port = Some(reply.port().ok_or_else(|| self.no("no line for files", &reply))?);
        }
        let to = SocketAddrV4::new(*self.cable.to.ip(), port.unwrap_or(PORT));
        Cable::on(ctx, &to.to_string(), to, Way::Tcp(to)).await
    }

    /// Begins with a file or a list. The second: the server has said already that it was all.
    async fn begin(&mut self, ctx: &Ctx, verb: &str, what: &str, from: u64) -> Res<(Cable, bool)> {
        let data = self.data(ctx).await?;
        if from > 0 {
            let reply = self.say(ctx, "REST", &format!("{from}")).await?;
            if reply.kind() != 3 {
                return Err(self.no("it can't go on in the middle of a file", &reply));
            }
        }
        let reply = self.say(ctx, verb, what).await?;
        if matches!(reply.kind(), 1 | 2) { Ok((data, reply.kind() == 2)) } else { Err(self.no(what, &reply)) }
    }

    /// How it went, in the end. `sent`: what is known of it here.
    async fn end(&mut self, ctx: &Ctx, what: &str, said: bool, sent: Res<()>) -> Res<()> {
        let reply = if said { None } else { Some(self.reply(ctx, if sent.is_ok() { ANSWER_US } else { WHY_US }).await) };
        // Its answer may still come, and would be taken for another one.
        self.cable.over |= matches!(reply, Some(Err(_)));
        match (sent, reply) {
            (_, Some(Ok(reply))) if !reply.is_good() => Err(self.no(what, &reply)),
            (Ok(()), Some(Err(why))) => Err(why),
            (sent, _) => sent,
        }
    }

    async fn size(&mut self, ctx: &Ctx, what: &str) -> Res<Option<u64>> {
        self.kind(ctx, true).await?;
        Ok(self.say(ctx, "SIZE", what).await?.size())
    }

    /// What is in a folder there; also the lines as they came, if nobody can read them.
    async fn list(&mut self, ctx: &Ctx, folder: &str) -> Res<(Vec<Entry>, Vec<String>)> {
        self.kind(ctx, false).await?;
        let facts = self.can("MLST");
        let (mut data, said) = self.begin(ctx, if facts { "MLSD" } else { "LIST" }, folder, 0).await?;
        let (mut rows, mut all, mut raw, mut n) = (Rows::new(2000), Vec::new(), Vec::new(), 0);
        let sent = loop {
            match data.turn().await {
                Ok(came) => {
                    n += came.len();
                    rows.feed(&came);
                }
                Err(why) => break Err(why),
            }
            let mut some: Vec<_> = core::iter::from_fn(|| rows.line()).collect();
            if data.over {
                some.push(rows.rest());
            }
            for row in some {
                self.latin |= core::str::from_utf8(&row).is_err();
                match if facts { told(&row) } else { listed(&row) } {
                    Some(entry) => all.push(entry),
                    None if !facts && !row.is_empty() && raw.len() < 1000 => raw.push(shown(&row)),
                    None => (),
                }
            }
            if data.over {
                break Ok(());
            }
            if n > LONGEST_LIST || all.len() > MOST_ENTRIES {
                break Err(self.cable.says("too many files in it"));
            }
        };
        drop(data);
        self.end(ctx, folder, said, sent).await?;
        all.sort_by(|a, b| b.is_folder.cmp(&a.is_folder).then_with(|| a.name.cmp(&b.name)));
        Ok((all, raw))
    }
}

fn line_of_latin(verb: &str, what: &str) -> Vec<u8> {
    let mut line = format!("{verb} ").into_bytes();
    line.extend(what.chars().map(|c| c as u32 as u8));
    line.extend(b"\r\n");
    line
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.into() } else { format!("{}/{name}", folder.trim_end_matches('/')) }
}

/// Name of the file that a path there means. It is never more than a name here.
fn last(path: &str) -> Res<&str> {
    let name = path::name(path);
    if is_name(name) { Ok(name) } else { Err(format!("{}: no file here can have this name. Say another one behind it", shown(name.as_bytes()))) }
}

struct Session<'a> {
    ctx: &'a Ctx,
    tap: &'a Tap,
    server: Option<Server>,
    /// The folder here.
    folder: String,
    binary: bool,
    /// `mget` and `mput` ask for each.
    asks: bool,
    quiet: bool,
    done: Done,
    told: u64,
}

impl<'a> Session<'a> {
    fn new(ctx: &'a Ctx, tap: &'a Tap, quiet: bool) -> Self {
        Self { ctx, tap, server: None, folder: ctx.folder.clone(), binary: true, asks: !ctx.sure, quiet, done: Done { all: ctx.sure, ..Done::default() }, told: 0 }
    }

    async fn row(&self, words: String) {
        if !self.quiet {
            self.tap.rows(vec![words]).await;
        }
    }

    fn server(&mut self) -> Res<&mut Server> {
        self.server.as_mut().ok_or_else(|| NOBODY.into())
    }

    fn tell(&mut self, name: &str, at: u64, all: Option<u64>) {
        let now = self.ctx.port.borrow().now;
        if !self.quiet && now >= self.told + TELL_US {
            self.told = now;
            let of = all.filter(|a| *a > 0).map_or(String::new(), |n| format!(" of {}, {} %", text::size(n), (at as f64 / n as f64 * 100.0) as u32));
            self.ctx.status(format!("{}  {}{of}", text::short(shown(name.as_bytes()), 40), text::size(at)));
        }
    }

    async fn come_in(&mut self, a: &Address) -> Res<Reply> {
        let (mut server, _) = Server::open(self.ctx, &a.host, a.port).await?;
        let reply = server.enter(self.ctx, a.user.as_deref().unwrap_or(GUEST), a.password.clone()).await?;
        self.server = Some(server);
        Ok(reply)
    }

    /// The server sends it, behind so many bytes.
    async fn begin(&mut self, name: &str, from: u64) -> Res<(Cable, bool)> {
        let (ctx, binary) = (self.ctx, self.binary);
        let server = self.server()?;
        server.kind(ctx, binary).await?;
        server.begin(ctx, "RETR", name, from).await
    }

    /// Bytes from there, into the pipe or a file. `from`: so many are here.
    async fn pour(&mut self, name: &str, from: u64, all: Option<u64>, mut pen: Option<&mut Pen>, (mut data, said): (Cable, bool)) -> Res<u64> {
        let (ctx, tap, binary) = (self.ctx, self.tap, self.binary);
        let (mut at, mut ends, mut full) = (from, Ends::default(), None);
        let sent = loop {
            let mut came = match data.turn().await {
                Ok(came) => came,
                Err(why) => break Err(why),
            };
            at += came.len() as u64;
            if !binary {
                came = ends.here(&came);
                if data.over {
                    came.extend(ends.last());
                }
            }
            if !came.is_empty() {
                match &mut pen {
                    Some(pen) => {
                        if let Err(why) = pen.add(&came).await {
                            full = Some(why);
                            break Err(String::new());
                        }
                        self.tell(name, at, all);
                    }
                    None => tap.give(Batch::Bytes(came)).await,
                }
            }
            if data.over {
                break Ok(());
            }
        };
        drop(data);
        let end = self.server()?.end(ctx, name, said, sent).await;
        full.map_or(end, Err)?;
        if binary && all.is_some_and(|all| at < all) { Err(format!("{}: the end of it is missing", shown(name.as_bytes()))) } else { Ok(at) }
    }

    /// `goes_on`: with what is here of it.
    async fn get(&mut self, name: &str, to: &To, several: bool, goes_on: bool) -> Res<()> {
        let ctx = self.ctx;
        let size = if self.binary { self.server()?.size(ctx, name).await? } else { None };
        let To::File(to) = to else {
            let line = self.begin(name, 0).await?;
            return self.pour(name, 0, size, None, line).await.map(|_| ());
        };
        let part = format!("{to}.part");
        let is_file = |f: Option<Found>| f.filter(|f| !f.is_folder()).map(|f| f.entry.size);
        let (old, mut half) = (ctx.look(to).await?, is_file(ctx.look(&part).await?));
        let mut moves = false;
        if goes_on && half.is_none() && let Some(have) = is_file(old.clone()) {
            // One that another program has left.
            if size == Some(have) {
                self.row(format!("{} is whole already", path::shown(to))).await;
                return Ok(());
            }
            if size.is_some_and(|size| have < size) {
                (half, moves) = (Some(have), true);
            }
        }
        let mut over = match if moves || half.is_some() && goes_on && old.is_none() { May::Make } else { may_replace(ctx, to, several, &mut self.done).await? } {
            May::Keep => return Ok(()),
            May::Make => false,
            May::Replace(_) => true,
        };
        over |= !moves && ctx.look(to).await?.is_some();
        // More than there is can't be the beginning of it.
        let fits = |half: &u64| self.binary && *half > 0 && size.is_none_or(|size| *half <= size);
        let from = match half.filter(fits) {
            Some(half) if goes_on => half,
            Some(half) if ctx.screen && !ctx.sure => {
                let question = format!("{} of {} are here from before. Go on with them?", text::size(half), path::name(to));
                if ctx.ask(question, &["Go on", "From the beginning"]).await == 0 { half } else { 0 }
            }
            _ => 0,
        };
        let began = ctx.port.borrow().now;
        let goes_on_with = |kept: u64| if kept > 0 { format!(". {} are here as {}.part, reget goes on with it", text::size(kept), path::name(to)) } else { String::new() };
        // Nothing changes here before the server sends it.
        let line = match size.is_some_and(|size| from == size && from > 0) {
            true => None,
            false => Some(self.begin(name, from).await.map_err(|why| why + &goes_on_with(if moves { 0 } else { half.unwrap_or(0) }))?),
        };
        if moves && let Err(why) = ctx.rename(to, &part).await {
            if let Some((data, said)) = line {
                drop(data);
                let _ = self.server()?.end(ctx, name, said, Err(String::new())).await;
            }
            return Err(why);
        }
        let mut pen = Pen::part(ctx, to, over, piece(to), from).await;
        let mut result = match line {
            None => Ok(from),
            Some(line) => self.pour(name, from, size, Some(&mut pen), line).await,
        };
        if result.is_ok() {
            result = pen.finish().await.and(result);
        }
        let at = match result {
            Ok(at) => at,
            Err(why) => {
                let kept = pen.keep().await;
                return Err(why + &goes_on_with(kept));
            }
        };
        ctx.settle(to).await?;
        self.done.files += 1;
        let took = ctx.port.borrow().now.saturating_sub(began).max(1);
        self.row(format!("{}, {}, {}/s", path::name(to), text::size(at), text::size(((at - from) as u128 * SECOND as u128 / took as u128) as u64))).await;
        Ok(())
    }

    async fn is_there(&mut self, name: &str) -> Res<bool> {
        let ctx = self.ctx;
        let server = self.server()?;
        server.kind(ctx, true).await?;
        let reply = server.say(ctx, "SIZE", name).await?;
        if reply.size().is_some() || reply.code == 550 {
            return Ok(reply.code != 550);
        }
        // It doesn't know this question.
        let (folder, name) = name.rsplit_once('/').unwrap_or(("", name));
        Ok(server.list(ctx, folder).await?.0.iter().any(|e| e.name == name))
    }

    async fn put(&mut self, from: &Found, name: &str, several: bool) -> Res<()> {
        let ctx = self.ctx;
        if from.is_folder() {
            return Err(says(&from.path, &Fault::IsAFolder));
        }
        // With `STOR` the one that is there is gone: before that it has to be certain that this one can be read.
        let mut first = Some(ctx.read(&from.path, 0, WAITING).await?);
        if !self.done.all && self.is_there(name).await? {
            let buttons: &[&str] = if several { &["Replace", "Keep", "All"] } else { &["Replace", "Keep"] };
            if !ctx.screen {
                return Err(format!("{} is there already", shown(name.as_bytes())));
            }
            match ctx.ask(format!("{} is there already. Replace it?", shown(name.as_bytes())), buttons).await {
                0 => (),
                1 => return Ok(()),
                _ => self.done.all = true,
            }
        }
        let binary = self.binary;
        let server = self.server()?;
        server.kind(ctx, binary).await?;
        let (mut data, said) = server.begin(ctx, "STOR", name, 0).await?;
        let (mut at, mut ends, mut end, mut lost, began) = (0, Ends::default(), false, None, ctx.port.borrow().now);
        let sent = loop {
            if !end && data.waiting() < WAITING {
                let some = match first.take() {
                    Some(some) => some,
                    None => match ctx.read(&from.path, at, WAITING).await {
                        Ok(some) => some,
                        Err(why) => {
                            lost = Some(why);
                            break Err(String::new());
                        }
                    },
                };
                at += some.len() as u64;
                end = some.is_empty();
                if binary { data.send(&some) } else { data.send(&ends.there(&some)) }
                self.tell(name, at, Some(from.entry.size));
            }
            match data.turn().await {
                Err(why) => break Err(why),
                Ok(_) if data.over => break if end && data.waiting() == 0 { Ok(()) } else { Err("the server didn't take all of it".into()) },
                Ok(_) if end && data.waiting() == 0 => {
                    data.finish().await;
                    break Ok(());
                }
                Ok(_) => (),
            }
        };
        if sent.is_err() {
            // The server waits for more of it, and only then says something.
            drop(data);
        }
        // Its end only comes once the server has it all.
        let done = self.server()?.end(ctx, name, said, sent).await;
        if let Some(why) = lost {
            return Err(format!("{why}. {} there may be cut off now", shown(name.as_bytes())));
        }
        done?;
        self.done.files += 1;
        let took = ctx.port.borrow().now.saturating_sub(began).max(1);
        self.row(format!("{}, {}, {}/s", shown(name.as_bytes()), text::size(at), text::size((at as u128 * SECOND as u128 / took as u128) as u64))).await;
        Ok(())
    }

    async fn show(&mut self, folder: &str) -> Res<()> {
        let ctx = self.ctx;
        let (all, raw) = self.server()?.list(ctx, folder).await?;
        let rows = if all.is_empty() {
            raw
        } else {
            all.iter().map(|e| {
                let size = if e.is_folder { "-".into() } else { e.size.map_or("?".into(), text::size) };
                let most = ctx.width().map_or(usize::MAX, |room| room.saturating_sub(9));
                format!("{size:>6}  {}{}", crate::fit::middle(&shown(e.name.as_bytes()), most), if e.is_folder { "/" } else if e.is_link { "@" } else { "" })
            }).collect()
        };
        self.tap.rows(if rows.is_empty() { vec!["nothing".into()] } else { rows }).await;
        Ok(())
    }

    /// Yes, no, or all others, too.
    async fn wanted(&mut self, what: &str) -> bool {
        if !self.asks || !self.ctx.screen {
            return true;
        }
        let answer = self.ctx.ask(format!("{what}?"), &["Yes", "No", "All"]).await;
        self.asks &= answer != 2;
        answer != 1
    }

    async fn several(&mut self, words: Vec<Word>, brings: bool) -> Res<()> {
        let (ctx, asks) = (self.ctx, self.asks);
        if brings {
            let here = Ctx { folder: self.folder.clone(), ..ctx.clone() };
            for f in files(&here, &words).await? {
                let name = path::name(&f.path).to_string();
                if !f.is_folder() && self.wanted(&format!("put {name}")).await {
                    self.put(&f, &name, true).await?;
                }
            }
        } else {
            for w in words {
                let (folder, pattern) = w.text.rsplit_once('/').unwrap_or(("", &w.text));
                let (all, _) = self.server()?.list(ctx, folder).await?;
                let mut any = false;
                for e in all.into_iter().filter(|e| !e.is_folder && (path::fits(pattern, &e.name) && !(w.text.starts_with('*') && e.name.starts_with('.')))) {
                    any = true;
                    if !is_name(&e.name) {
                        ctx.fault(format!("{}: no file here can have this name", shown(e.name.as_bytes())));
                    } else if self.wanted(&format!("get {}", e.name)).await {
                        self.get(&join(folder, &e.name), &To::File(path::join(&self.folder, &e.name)), true, false).await?;
                    }
                }
                if !any {
                    return Err(format!("{}: nothing fits", w.text));
                }
            }
        }
        // It holds for these.
        self.asks = asks;
        Ok(())
    }

    /// One line behind `ftp>`. False: that was the last one.
    async fn obey(&mut self, line: &str) -> Res<bool> {
        let ctx = self.ctx;
        let mut words: Vec<Word> = parse::tokens(line).into_iter().filter(|t| t.mark == parse::Mark::Word).map(|t| Word { text: t.text, quoted: false }).collect();
        if words.is_empty() {
            return Ok(true);
        }
        let first = words.remove(0).text;
        let name = known(&first)?;
        let word = |i: usize| words.get(i).map(|w| w.text.clone());
        let need = |i: usize| word(i).ok_or_else(|| COMMANDS.iter().find(|c| c.0.split(' ').next() == Some(name)).map_or(String::new(), |c| format!("{name} {}", c.1)));
        let said = match name {
            "quit" => {
                if let Some(server) = &mut self.server {
                    // It may be gone already.
                    let _ = server.say(ctx, "QUIT", "").await;
                }
                return Ok(false);
            }
            "help" => {
                let rows = COMMANDS.iter().map(|(names, usage, what)| format!("{:<24}{what}", format!("{} {usage}", names.split(' ').next().unwrap_or_default()))).collect();
                self.tap.rows(rows).await;
                None
            }
            "open" => {
                if let Some(mut server) = self.server.take() {
                    let _ = server.say(ctx, "QUIT", "").await;
                }
                let mut a = Address::parse(&need(0)?)?;
                if let Some(port) = word(1) {
                    a.port = net::port(&port)?;
                }
                self.greet(a).await?;
                None
            }
            "close" => {
                let server = self.server()?;
                let _ = server.say(ctx, "QUIT", "").await;
                self.server = None;
                Some("hung up".into())
            }
            "user" => Some(self.server.as_mut().ok_or(NOBODY)?.enter(ctx, &need(0)?, word(1)).await?.words().into()),
            "ls" => {
                self.show(&word(0).filter(|w| !w.starts_with('-')).unwrap_or_default()).await?;
                None
            }
            "cd" | "cdup" | "pwd" => {
                let server = self.server()?;
                match word(0).filter(|_| name == "cd") {
                    Some(folder) if folder == ".." => server.good(ctx, "CDUP", "").await?,
                    Some(folder) => server.good(ctx, "CWD", &folder).await?,
                    None if name == "cd" => return Err(need(0).err().unwrap_or_default()),
                    None if name == "cdup" => server.good(ctx, "CDUP", "").await?,
                    None => server.good(ctx, "PWD", "").await?,
                };
                Some(match server.say(ctx, "PWD", "").await?.folder() {
                    Some(folder) => shown(folder.as_bytes()),
                    None => "done".into(),
                })
            }
            "lcd" => {
                let whole = path::whole(&self.folder, &word(0).unwrap_or(".".into()));
                let found = ctx.find(&whole).await?;
                if !found.is_folder() {
                    return Err(says(&whole, &Fault::NotAFolder));
                }
                self.folder = found.path;
                Some(format!("here: {}", path::shown(&self.folder)))
            }
            "get" | "reget" => {
                let from = need(0)?;
                let to = match word(1) {
                    Some(to) if to == "-" => To::Pipe,
                    Some(to) => {
                        let whole = path::whole(&self.folder, &to);
                        To::File(if ctx.look(&whole).await?.is_some_and(|f| f.is_folder()) { path::join(&whole, last(&from)?) } else { whole })
                    }
                    None => To::File(path::join(&self.folder, last(&from)?)),
                };
                self.get(&from, &to, false, name == "reget").await?;
                None
            }
            "put" => {
                let from = ctx.find(&path::whole(&self.folder, &need(0)?)).await?;
                let to = word(1).unwrap_or(path::name(&from.path).into());
                self.put(&from, &to, false).await?;
                None
            }
            "mget" | "mput" => {
                need(0)?;
                self.several(words, name == "mput").await?;
                None
            }
            "binary" | "ascii" => {
                self.binary = name == "binary";
                Some(if self.binary { "files come as they are" } else { "texts: the ends of lines are fitted" }.into())
            }
            "prompt" => {
                self.asks = !self.asks;
                Some(format!("mget and mput {}", if self.asks { "ask for each file" } else { "don't ask" }))
            }
            "delete" => Some(self.simple("DELE", &need(0)?).await?),
            "mkdir" => Some(self.simple("MKD", &need(0)?).await?),
            "rmdir" => Some(self.simple("RMD", &need(0)?).await?),
            "rename" => {
                let (old, new) = (need(0)?, need(1)?);
                let server = self.server()?;
                let reply = server.say(ctx, "RNFR", &old).await?;
                if reply.kind() != 3 {
                    return Err(server.no(&old, &reply));
                }
                Some(self.simple("RNTO", &new).await?)
            }
            "size" => {
                let name = need(0)?;
                let size = self.server()?.size(ctx, &name).await?.ok_or("the server doesn't say it")?;
                Some(format!("{size}"))
            }
            "passive" => Some("the line for a file always goes from here to there (passive)".into()),
            _ => {
                let at = self.server.as_ref().map_or("nobody".into(), |s| s.cable.says(&s.cable.to.to_string()));
                self.tap.rows(vec![format!("there: {at}"), format!("here: {}", path::shown(&self.folder)), format!("files: {}", if self.binary { "binary" } else { "ascii" })]).await;
                None
            }
        };
        if let Some(said) = said {
            self.row(said).await;
        }
        Ok(true)
    }

    async fn simple(&mut self, verb: &str, what: &str) -> Res<String> {
        let ctx = self.ctx;
        Ok(self.server()?.good(ctx, verb, what).await?.words().into())
    }

    /// Calls, and asks who somebody is.
    async fn greet(&mut self, mut a: Address) -> Res<()> {
        let ctx = self.ctx;
        let (mut server, hello) = Server::open(ctx, &a.host, a.port).await?;
        self.tap.rows(hello.lines.iter().filter(|l| !l.is_empty()).cloned().collect()).await;
        if a.user.is_none() && ctx.screen && !ctx.sure {
            ctx.out(Out::Lines(vec![text::line(Ink::Normal, format!("Name (only Enter: {GUEST}):"))]));
            a.user = Some(ctx.ask_line().await.trim().to_string()).filter(|u| !u.is_empty());
        }
        let entered = server.enter(ctx, a.user.as_deref().unwrap_or(GUEST), a.password).await;
        // Whoever has mistyped may say `user`.
        self.server = Some(server);
        let mut rows = entered?.lines;
        rows.retain(|l| !l.is_empty());
        self.tap.rows(rows).await;
        if !a.path.is_empty() {
            self.simple("CWD", a.path.trim_end_matches('/')).await?;
        }
        Ok(())
    }

    /// Line by line, from a person or the pipe.
    async fn talk(&mut self, first: Option<Address>, mut input: Option<Input>) -> Res<()> {
        let ctx = self.ctx;
        let mut lines = input.take().map(Lines::on);
        let by_hand = lines.is_none();
        let mut result = match first {
            Some(a) => self.greet(a).await,
            None => Ok(()),
        };
        let mut waiting = Vec::new().into_iter();
        loop {
            if let Err(why) = core::mem::replace(&mut result, Ok(())) {
                if !by_hand {
                    // A list of commands doesn't go on blindly.
                    return Err(why);
                }
                self.tap.rows(vec![why]).await;
            }
            if self.server.as_ref().is_some_and(|s| s.cable.over) {
                self.server = None;
            }
            let line = match &mut lines {
                None => {
                    ctx.out(Out::Lines(vec![text::line(Ink::Bright, "ftp> ")]));
                    ctx.port.borrow_mut().open = true;
                    ctx.ask_line().await
                }
                Some(lines) => match waiting.next() {
                    Some(line) => line,
                    None => match crate::streams::Stream::next(lines).await? {
                        Some(Batch::Things(things)) => {
                            waiting = things.iter().map(Thing::text).collect::<Vec<_>>().into_iter();
                            continue;
                        }
                        Some(_) => continue,
                        None => return self.obey("quit").await.map(|_| ()),
                    },
                },
            };
            match self.obey(&line).await {
                Ok(true) => (),
                Ok(false) => return Ok(()),
                Err(why) => result = Err(why),
            }
        }
    }
}

pub fn is_address(word: &str) -> bool {
    word.get(..6).is_some_and(|w| w.eq_ignore_ascii_case("ftp://"))
}

/// Fetches what these addresses mean, a folder as a list. For `curl` and `wget`, too.
/// `code`: how the command ends then, for what curl calls 6 (no such name), 7 (nobody there), 67 (not let in) and 78 (no such file).
pub async fn fetch(ctx: &Ctx, all: Vec<(Address, To)>, quiet: bool, goes_on: bool, code: fn(i32) -> i32) -> Res<Input> {
    let (own, is_file) = (ctx.clone(), all.iter().all(|a| matches!(a.1, To::File(_)) && !a.0.is_folder()));
    let work = Work::on(async move |tap: Tap| {
        let several = all.len() > 1;
        for (a, to) in all {
            let mut session = Session::new(&own, &tap, quiet);
            let fails_with = |n| own.port.borrow_mut().failure = Some(code(n));
            fails_with(6);
            net::find(&own, &a.host).await.map_err(|why| if why.starts_with(&a.host) { why } else { format!("{}: {why}", a.host) })?;
            fails_with(7);
            let (mut server, _) = Server::open(&own, &a.host, a.port).await?;
            fails_with(67);
            server.enter(&own, a.user.as_deref().unwrap_or(GUEST), a.password.clone()).await?;
            session.server = Some(server);
            fails_with(78);
            if a.is_folder() {
                let (all, raw) = session.server()?.list(&own, a.path.trim_end_matches(|c| c == '/' && a.path.len() > 1)).await?;
                tap.rows(if all.is_empty() { raw } else { all.iter().map(|e| shown(e.name.as_bytes()) + if e.is_folder { "/" } else { "" }).collect() }).await;
            } else {
                session.get(&a.path, &to, several, goes_on).await?;
            }
            own.port.borrow_mut().failure = None;
            session.obey("quit").await?;
        }
        Ok(())
    });
    if is_file { at_once(work).await } else { Ok(work) }
}

/// The name for a file that an address means.
pub fn name(ctx: &Ctx, a: &Address, folder: &str) -> Res<To> {
    if a.is_folder() { Ok(To::Pipe) } else { Ok(To::File(path::join(&ctx.whole(folder), last(&a.path)?))) }
}

pub async fn ftp(ctx: &Ctx, flags: Flags, mut words: Vec<Word>, input: Option<Input>) -> Res<Input> {
    let has = |c: char| flags.iter().any(|f| f.0 == c);
    let address = |w: &str| Address::parse(w).map_err(|why| format!("{w}: {why}"));
    let quiet = has('q');
    let named = flags.iter().rfind(|f| f.0 == 'o').map(|f| f.1.as_str());
    if has('u') {
        if words.len() < 2 {
            return Err(format!("where to, and which files? {}", how_to("ftp")));
        }
        let a = address(&words.remove(0).text)?;
        let from = files(ctx, &words).await?;
        if from.len() > 1 && !a.is_folder() {
            return Err(format!("{a}: several files need a folder there, with a / at the end"));
        }
        let own = ctx.clone();
        return at_once(Work::on(async move |tap: Tap| {
            let mut session = Session::new(&own, &tap, quiet);
            session.come_in(&a).await?;
            for f in &from {
                let name = if a.is_folder() { join(&a.path, path::name(&f.path)) } else { a.path.clone() };
                session.put(f, &name, from.len() > 1).await?;
            }
            session.obey("quit").await.map(|_| ())
        })).await;
    }
    let first = words.first().map(|w| w.text.clone());
    if first.as_deref().is_some_and(is_address) {
        let all = words.iter().map(|w| address(&w.text)).collect::<Res<Vec<_>>>()?;
        // A folder is one to look around in.
        if !(all.len() == 1 && all[0].is_folder() && (ctx.screen || input.is_some()) && named.is_none()) {
            if named.is_some() && all.len() > 1 {
                return Err(format!("several files don't fit into one. {}", how_to("ftp")));
            }
            let all = all.into_iter().map(|a| {
                let to = match named {
                    Some("-") => To::Pipe,
                    Some(name) => To::File(ctx.whole(name)),
                    None => name(ctx, &a, "")?,
                };
                Ok((a, to))
            }).collect::<Res<_>>()?;
            return fetch(ctx, all, quiet, has('C'), |_| 1).await;
        }
    }
    if input.is_none() && (!ctx.screen || ctx.sure) {
        return Err(format!("nobody is there who could type. {}", how_to("ftp")));
    }
    // With a whole address nobody is asked, nor if the commands come through the pipe: those may say `user name password`.
    let asks = input.is_none() && !first.as_deref().is_some_and(is_address);
    let mut first = first.map(|w| address(&w)).transpose()?;
    if let Some(a) = first.as_mut().filter(|a| !asks && a.user.is_none()) {
        a.user = Some(GUEST.into());
    }
    if let (Some(a), Some(port)) = (&mut first, words.get(1)) {
        a.port = net::port(&port.text)?;
    }
    let own = ctx.clone();
    Ok(Work::on(async move |tap: Tap| Session::new(&own, &tap, quiet).talk(first, input).await))
}
