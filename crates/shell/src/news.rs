//! `news`: groups, threads and articles of a server for news, on the whole screen; or only the words, for a pipe.
//!
//! Who one is and which server is a text, `/home/news.txt`; what was read is `/home/.newsrc`, as it has been since 1984. A password is asked for once each
//! time and kept nowhere.

use crate::{
    board::{AT_ONCE, BLUE, BRIGHT, Board, CYAN, DIM, GREEN, Hand, NORMAL, Row, View, YELLOW, flowed, is_escape},
    cable::Cable,
    commands::none,
    errand::{Favour, favour},
    fit::{self, end as cut},
    links::{self, MOST_LINKS},
    net::SECOND,
    notes::{self, Settings},
    parse::Word,
    path,
    safe::Pen,
    streams::{Input, Tap, Work},
    table::{Flags, how_to},
    text,
    work::{Ctx, Res, pause},
};
use alloc::{boxed::Box, collections::BTreeMap, format, string::{String, ToString}, vec, vec::Vec};
use flyback_classic::{flow, mime::Message, nntp::{self, Answers, Group, Head, PORT, Read, SECURE, Status, active, article, command, draft, head, is_group, threads, wants_mail}, text::clean};
use flyback_home::places;
use flyback_tty::Key;

const SETTINGS: &str = places::NEWS;
/// Without TLS and with it.
const PORTS: (u16, u16) = (PORT, SECURE);
const READ: &str = places::NEWS_READ;
const DRAFT: &str = places::NEWS_DRAFT;
const NEW: &str = "# For news. server: name [port] [tls]; name: who you are in what you write; user: if the server wants to know who comes\n";
/// So many of the last articles of a group, bytes of a list, of an article, and groups that are found.
const MOST_HEADS: u64 = 1000;
const LONGEST_LIST: usize = 2 << 20;
const LONGEST_ARTICLE: usize = 512 << 10;
const MOST_FOUND: usize = 1000;
/// So long one answer may take in all.
const ANSWER_US: u64 = 120 * SECOND;
const AGENT: &str = concat!("flyback/", env!("CARGO_PKG_VERSION"));
const MARK: [(u8, &str); 3] = [(BRIGHT, " █▄ █ █▀▀ █ █ █ █▀▀"), (NORMAL, " █ ▀█ █▀▀ █ █ █ ▀▀█"), (DIM, " ▀  ▀ ▀▀▀  ▀ ▀  ▀▀▀")];
const WANTS_NAME: &str = "it wants to know who comes";

/// The groups that somebody keeps, and what was read there.
#[derive(Default)]
struct Newsrc(Vec<(String, bool, Read)>);

impl Newsrc {
    fn read(text: &str) -> Self {
        let line = |l: &str| {
            let at = l.find([':', '!'])?;
            let name = l[..at].trim();
            is_group(name).then(|| (name.into(), l[at..].starts_with(':'), Read::parse(&l[at + 1..])))
        };
        Self(text.lines().filter_map(line).collect())
    }

    fn text(&self) -> String {
        self.0.iter().map(|(name, kept, read)| format!("{name}{} {read}\n", if *kept { ':' } else { '!' })).collect()
    }

    fn get(&mut self, name: &str) -> &mut (String, bool, Read) {
        let at = self.0.iter().position(|g| g.0 == name).unwrap_or_else(|| {
            self.0.push((name.into(), false, Read::default()));
            self.0.len() - 1
        });
        &mut self.0[at]
    }

    /// What was read there, without a line for a group that nobody has seen.
    fn of(&self, name: &str) -> Read {
        self.0.iter().find(|g| g.0 == name).map_or_else(Read::default, |g| g.2.clone())
    }

    fn is_kept(&self, name: &str) -> bool {
        self.0.iter().any(|g| g.0 == name && g.1)
    }
}

struct Server {
    ctx: Ctx,
    cable: Cable,
    answers: Answers,
    may_post: bool,
    /// The one that was chosen there.
    group: String,
}

impl Server {
    async fn open(ctx: &Ctx, set: &Settings, password: &str) -> Res<Self> {
        let cable = Cable::open(ctx, &set.host, set.port(PORTS), set.secure).await?;
        let mut server = Self { ctx: ctx.clone(), cable, answers: Answers::default(), may_post: false, group: String::new() };
        let hello = server.status().await?;
        if !hello.is_good() {
            return Err(server.no(&hello));
        }
        server.may_post = hello.code == 200;
        if !set.get("user").is_empty() && !password.is_empty() {
            let mut answer = server.say(&format!("AUTHINFO USER {}", set.get("user"))).await?;
            if answer.code == 381 {
                answer = server.say(&format!("AUTHINFO PASS {password}")).await?;
            }
            if !answer.is_good() {
                return Err(server.no(&answer));
            }
        }
        // Some have a door of their own for readers. Who doesn't know the word is one for them.
        let mode = server.say("MODE READER").await?;
        if mode.is_good() {
            server.may_post = mode.code == 200;
        }
        Ok(server)
    }

    fn no(&self, status: &Status) -> String {
        if status.code == 480 { self.cable.says(WANTS_NAME) } else { self.cable.says(&text::short(status.words(), 200)) }
    }

    async fn status(&mut self) -> Res<Status> {
        let end = self.ctx.port.borrow().now + ANSWER_US;
        loop {
            if let Some(status) = self.answers.status().map_err(|why| self.cable.says(why))? {
                return Ok(status);
            }
            self.more(end).await?;
        }
    }

    async fn more(&mut self, end: u64) -> Res<usize> {
        if self.cable.over {
            return Err(self.cable.says("the server has hung up"));
        }
        let came = self.cable.turn().await?;
        if came.is_empty() && self.ctx.port.borrow().now > end {
            return Err(self.cable.says("no answer"));
        }
        self.answers.feed(&came);
        Ok(came.len())
    }

    async fn say(&mut self, words: &str) -> Res<Status> {
        self.cable.send(&command(words).ok_or("that can't be said in one line")?);
        self.status().await
    }

    async fn good(&mut self, words: &str) -> Res<Status> {
        let status = self.say(words).await?;
        if status.is_good() { Ok(status) } else { Err(self.no(&status)) }
    }

    /// The lines behind a good answer. `take` says whether it wants more; what it doesn't want is still read to its end, up to a limit.
    async fn rows(&mut self, most: usize, mut take: impl FnMut(Vec<u8>)) -> Res<()> {
        let mut n = 0;
        let mut end = self.ctx.port.borrow().now + ANSWER_US;
        loop {
            while let Some(row) = self.answers.row() {
                match row {
                    Some(row) => take(row),
                    None => return Ok(()),
                }
            }
            let came = self.more(end).await?;
            n += came;
            if came > 0 {
                end = self.ctx.port.borrow().now + ANSWER_US;
            }
            if n > most {
                return Err(self.cable.says("that is too much"));
            }
        }
    }

    async fn enter(&mut self, group: &str) -> Res<Group> {
        let found = self.good(&format!("GROUP {group}")).await?.group().ok_or_else(|| self.cable.says("no group"))?;
        self.group = group.into();
        Ok(found)
    }

    async fn heads(&mut self, group: &str) -> Res<(Group, Vec<Head>)> {
        let g = self.enter(group).await?;
        let mut all = Vec::new();
        if g.count == 0 || g.last < g.first {
            return Ok((g, all));
        }
        let from = g.first.max(g.last.saturating_sub(MOST_HEADS - 1));
        let mut status = self.say(&format!("OVER {from}-{}", g.last)).await?;
        if status.code / 100 == 5 {
            status = self.say(&format!("XOVER {from}-{}", g.last)).await?;
        }
        match status.code {
            // None of them is there any more.
            420 | 423 => return Ok((g, all)),
            _ if !status.is_good() => return Err(self.no(&status)),
            _ => (),
        }
        self.rows(LONGEST_LIST, |row| all.extend(head(&row).filter(|h| (from..=g.last).contains(&h.number)))).await?;
        all.sort_by_key(|h| h.number);
        all.dedup_by_key(|h| h.number);
        Ok((g, all))
    }

    async fn article(&mut self, group: &str, number: u64) -> Res<Vec<u8>> {
        if self.group != group {
            self.enter(group).await?;
        }
        self.good(&format!("ARTICLE {number}")).await?;
        let mut all = Vec::new();
        self.rows(LONGEST_ARTICLE, |row| {
            all.extend(row);
            all.push(b'\n');
        }).await?;
        Ok(all)
    }

    async fn post(&mut self, bytes: &[u8]) -> Res<()> {
        let status = self.say("POST").await?;
        if status.code != 340 {
            return Err(self.no(&status));
        }
        self.cable.send(bytes);
        let done = self.status().await?;
        if done.is_good() { Ok(()) } else { Err(self.no(&done)) }
    }
}

/// What is wanted of the server: it is asked for once more if the line was gone.
#[derive(Clone)]
enum Want {
    /// How much is new in these.
    Counts(Vec<String>),
    Find(String),
    Heads(String),
    Article(String, u64),
    Post(Vec<u8>),
}

enum Got {
    Groups(Vec<Group>),
    Heads(Group, Vec<Head>),
    Article(Vec<u8>),
    Posted,
}

async fn work(server: &mut Server, want: &Want) -> Res<Got> {
    Ok(match want {
        Want::Counts(names) => {
            let mut all = Vec::new();
            for name in names {
                let status = server.say(&format!("GROUP {name}")).await?;
                match status.group() {
                    Some(group) => all.push(Group { name: name.clone(), ..group }),
                    None if status.code == 411 => (),
                    None => return Err(server.no(&status)),
                }
                server.group.clone_from(name);
            }
            Got::Groups(all)
        }
        Want::Find(word) => {
            let word: String = word.chars().filter(|c| !c.is_whitespace()).collect();
            server.good(&if word.is_empty() { "LIST ACTIVE".into() } else { format!("LIST ACTIVE *{word}*") }).await?;
            let mut all = Vec::new();
            server.rows(LONGEST_LIST * 2, |row| {
                if all.len() < MOST_FOUND {
                    all.extend(active(&row));
                }
            }).await?;
            all.sort_by(|a: &Group, b| a.name.cmp(&b.name));
            Got::Groups(all)
        }
        Want::Heads(group) => {
            let (group, heads) = server.heads(group).await?;
            Got::Heads(group, heads)
        }
        Want::Article(group, number) => Got::Article(server.article(group, *number).await?),
        Want::Post(bytes) => {
            server.post(bytes).await?;
            Got::Posted
        }
    })
}

/// Calls if nobody is there, and once more if the server has hung up in the meantime: they do that to whoever reads slowly.
async fn ask(ctx: &Ctx, server: &mut Option<Server>, set: &Settings, password: &str, want: &Want) -> Res<Got> {
    let was_open = server.is_some();
    if server.is_none() {
        *server = Some(Server::open(ctx, set, password).await?);
    }
    let Some(s) = server else { return Err("nobody is there".into()) };
    let result = work(s, want).await;
    let Err(why) = result else { return result };
    // Whatever is still on its way would be taken for another answer.
    *server = None;
    // An article could have gone out already.
    if !was_open || why.contains(WANTS_NAME) || matches!(want, Want::Post(_)) {
        return Err(why);
    }
    let mut new = Server::open(ctx, set, password).await?;
    let result = work(&mut new, want).await;
    if result.is_ok() {
        *server = Some(new);
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Groups,
    /// Those that a word was found in.
    Found,
    Threads,
    Article,
}

struct App {
    ctx: Ctx,
    board: Board,
    set: Settings,
    password: String,
    server: Option<Server>,
    read: Newsrc,
    place: Place,
    /// Of the groups that are kept: how it stands there.
    counts: BTreeMap<String, Group>,
    groups: View,
    found: Vec<Group>,
    finds: View,
    /// Where somebody came to the group from.
    from: Place,
    group: Group,
    heads: Vec<Head>,
    /// Places in `heads`, and how deep they stand.
    order: Vec<(usize, usize)>,
    list: View,
    /// Place in `order` of the one that is read, and all of it.
    at: usize,
    raw: Vec<u8>,
    page: View,
    note: String,
    wanted: String,
    zone: flyback_home::Zone,
}

fn len(text: &str) -> usize {
    text.chars().count()
}

fn pad(text: &str, width: usize) -> String {
    let some = cut(text, width);
    let n = width.saturating_sub(len(&some));
    some + &" ".repeat(n)
}

impl App {
    fn kept(&self) -> Vec<String> {
        self.read.0.iter().filter(|g| g.1).map(|g| g.0.clone()).collect()
    }

    fn unread(&self, g: &Group) -> u64 {
        if g.count == 0 {
            return 0;
        }
        self.read.0.iter().find(|r| r.0 == g.name).map_or(g.count, |r| r.2.unread(g.first, g.last).min(g.count))
    }

    fn group_rows(&self) -> Vec<Row> {
        let columns = self.board.columns;
        let mut all: Vec<Row> = [(NORMAL, "")].iter().chain(&MARK).chain(&[(NORMAL, "")]).map(|(ink, line)| Row::new(*ink, *line)).collect();
        let kept = self.kept();
        for (i, name) in kept.iter().enumerate() {
            let n = self.counts.get(name).map(|g| self.unread(g));
            let (ink, note) = match n {
                Some(0) => (NORMAL, "-".into()),
                Some(n) => (BRIGHT, n.to_string()),
                None => (DIM, "?".into()),
            };
            all.push(Row { spans: vec![(ink, format!(" {}", pad(name, columns.saturating_sub(10)))), (YELLOW, format!("{note:>7}"))], pick: Some(i) });
        }
        all.push(Row { spans: vec![(CYAN, " + Find groups...".into())], pick: Some(kept.len()) });
        all
    }

    fn found_rows(&self) -> Vec<Row> {
        let columns = self.board.columns;
        self.found.iter().enumerate().map(|(i, g)| {
            let sign = if self.read.is_kept(&g.name) { " √ " } else { "   " };
            Row { spans: vec![(GREEN, sign.into()), (BRIGHT, pad(&g.name, columns.saturating_sub(12))), (DIM, format!("{:>7}", g.count))], pick: Some(i) }
        }).collect()
    }

    fn day(&self, time: Option<u64>) -> String {
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let Some(time) = time else { return String::new() };
        let date = text::date(self.zone.local(time));
        let mut parts = date.split('-');
        let (year, month, day) = (parts.next().unwrap_or_default(), parts.next().and_then(|m| m.parse::<usize>().ok()).unwrap_or(1), parts.next().unwrap_or_default());
        format!("{:>2} {} {}", day.trim_start_matches('0'), MONTHS[(month - 1) % 12], year.get(2..).unwrap_or_default())
    }

    async fn thread_rows(&self) -> Vec<Row> {
        let columns = self.board.columns;
        let read = self.read.of(&self.group.name);
        let wide = columns >= 60;
        let mut all = Vec::with_capacity(self.order.len());
        for (i, (h, deep)) in self.order.iter().enumerate() {
            if i % AT_ONCE == 0 {
                pause().await;
            }
            let h = &self.heads[*h];
            let is_new = !read.has(h.number);
            let mark = (YELLOW, if is_new { "•" } else { " " }.into());
            let front = if *deep == 0 { " ".into() } else { format!(" {}└ ", " ".repeat((*deep - 1).min(if wide { 12 } else { 5 }))) };
            // Below its beginning the subject is the same: there the name counts.
            let before = i.checked_sub(1).map(|b| &self.heads[self.order[b].0].subject);
            let is_same = *deep > 0 && before.is_some_and(|b| b.trim_start_matches("Re: ") == h.subject.trim_start_matches("Re: "));
            let ink = if is_new { BRIGHT } else { DIM };
            let date = self.day(h.time);
            let room = columns.saturating_sub(1 + len(&front) + if wide { 30 } else { 0 });
            let what = if is_same && !wide { &h.from } else { &h.subject };
            let ink = if is_same && !wide && is_new { CYAN } else { ink };
            let mut spans = vec![mark, (DIM, front), (ink, pad(if what.is_empty() { "(no subject)" } else { what }, room))];
            if wide {
                spans.push((if is_new { CYAN } else { DIM }, format!(" {} ", pad(&h.from, 18))));
                spans.push((DIM, format!("{date:>9}")));
            }
            all.push(Row { spans, pick: Some(i) });
        }
        all
    }

    async fn page_rows(&self) -> Vec<Row> {
        let columns = self.board.columns;
        let m = Message::read(&self.raw);
        let mut all = Vec::new();
        let mut put = |ink: u8, line: &str| flow::wrap(line, columns, |l| all.push(Row::new(ink, l)));
        put(BRIGHT, &m.header("subject"));
        put(CYAN, &m.header("from"));
        let time = nntp::date(&m.header("date"));
        put(DIM, &time.map_or_else(|| m.header("date"), |t| format!("{}, {}", self.day(Some(t)).trim(), text::clock(self.zone.local(t)))));
        put(NORMAL, "");
        let (body, others) = m.text();
        pause().await;
        let mut signed = false;
        all.extend(flowed(&body, columns, |line| {
            signed |= line == "--";
            match line.bytes().filter(|b| *b == b'>').count() {
                _ if signed => DIM,
                0 => NORMAL,
                _ if !line.trim_start().starts_with('>') => NORMAL,
                1 => GREEN,
                _ => BLUE,
            }
        }).await);
        if !others.is_empty() {
            all.push(Row::default());
            all.extend(others.iter().map(|o| Row::new(YELLOW, format!("[{}]", cut(o, columns - 2)))));
        }
        all
    }

    fn view(&mut self) -> &mut View {
        match self.place {
            Place::Groups => &mut self.groups,
            Place::Found => &mut self.finds,
            Place::Threads => &mut self.list,
            Place::Article => &mut self.page,
        }
    }

    /// All rows anew, for another width or other marks.
    async fn renew(&mut self) {
        let rows = self.group_rows();
        self.groups.renew(rows);
        let rows = self.found_rows();
        self.finds.renew(rows);
        let rows = self.thread_rows().await;
        self.list.renew(rows);
        if !self.raw.is_empty() {
            let rows = self.page_rows().await;
            self.page.renew(rows);
        }
    }

    fn draw(&mut self) {
        let name = &self.group.name;
        let (title, below) = match self.place {
            Place::Groups => ("News".into(), self.set.host.clone()),
            Place::Found => ("Groups".into(), format!("{} with \"{}\"; + keeps one", self.found.len(), self.wanted)),
            Place::Threads => (name.clone(), format!("{} new", self.unread(&self.group))),
            Place::Article => (name.clone(), format!("{} of {}", self.at + 1, self.order.len())),
        };
        let keys: &[(&str, &str)] = match self.place {
            Place::Groups => &[("Enter", "open"), ("F1", "more"), ("Q", "leave"), ("Del", "give one up")],
            Place::Found => &[("Enter", "open"), ("+", "keep"), ("←", "back"), ("F1", "more")],
            Place::Threads => &[("Enter", "read"), ("←", "back"), ("F1", "more"), ("W", "write"), ("C", "all read"), ("/", "find")],
            Place::Article => &[("Space", "on"), ("←", "back"), ("F1", "more"), ("N", "next new"), ("R", "answer"), ("O", "open a link"), ("S", "save"), ("/", "find")],
        };
        self.board.clear();
        let (rows, columns) = (self.board.rows, self.board.columns);
        let view = match self.place {
            Place::Groups => &mut self.groups,
            Place::Found => &mut self.finds,
            Place::Threads => &mut self.list,
            Place::Article => &mut self.page,
        };
        view.draw(&mut self.board, 2, rows - 3);
        let part = view.part();
        self.board.title(&title, &part);
        self.board.short(1, 1, columns, &clean(&below), DIM, 0);
        if self.note.is_empty() { self.board.keys(keys) } else { self.board.note(&self.note) }
        self.board.show();
    }

    /// `None`: somebody didn't want to wait.
    async fn get(&mut self, want: Want, words: &str) -> Res<Option<Got>> {
        loop {
            if !self.set.get("user").is_empty() && self.password.is_empty() {
                let way = if self.set.secure { "" } else { " (not encrypted)" };
                let Some(password) = self.board.ask(&format!("Password of {}{way}:", cut(self.set.get("user"), 12)), "", true).await else { return Ok(None) };
                self.password = password;
            }
            self.board.note(&format!("{words}   Esc stops"));
            self.board.show();
            let done = self.board.until(ask(&self.ctx, &mut self.server, &self.set, &self.password, &want)).await;
            match done {
                None => {
                    // Its answer may still come.
                    self.server = None;
                    return Ok(None);
                }
                Some(Err(why)) if why.contains(WANTS_NAME) => {
                    let before = self.set.get("user").to_string();
                    let Some(user) = self.board.ask("Your name at this server:", &before, false).await else { return Err(why) };
                    self.password.clear();
                    self.change("user", &user).await?;
                }
                Some(Err(why)) => {
                    // It may have been a wrong one.
                    if self.server.is_none() {
                        self.password.clear();
                    }
                    return Err(why);
                }
                Some(Ok(got)) => return Ok(Some(got)),
            }
        }
    }

    async fn change(&mut self, name: &str, value: &str) -> Res<()> {
        self.set = Settings::read(PORTS, self.set.with(NEW, name, value));
        notes::save(&self.ctx, SETTINGS, self.set.text.clone()).await
    }

    async fn store(&mut self) -> Res<()> {
        notes::save(&self.ctx, READ, self.read.text()).await
    }

    /// Which server, for the first time or another one. False: none.
    async fn choose_server(&mut self) -> Res<bool> {
        let before = self.set.host.clone();
        let Some(typed) = self.board.ask("Server for news:", &before, false).await else { return Ok(false) };
        let mut set = self.set.place(&typed, PORTS)?;
        if set.port.is_none() {
            let words = "With TLS nobody on the way reads along. Its cryptography was never audited, so take a password that you use nowhere else.";
            match self.board.choose("News", words, &["With TLS", "Without"]).await {
                Some(n) => set.secure = n == 0,
                None => return Ok(false),
            }
        }
        (self.server, self.counts) = (None, BTreeMap::new());
        self.password.clear();
        self.change("server", &set.line()).await?;
        Ok(true)
    }

    async fn count(&mut self) -> Res<()> {
        let kept = self.kept();
        if !kept.is_empty() && let Some(Got::Groups(all)) = self.get(Want::Counts(kept), "looking for new ones").await? {
            self.counts = all.into_iter().map(|g| (g.name.clone(), g)).collect();
        }
        self.renew().await;
        Ok(())
    }

    async fn find_groups(&mut self) -> Res<()> {
        let Some(word) = self.board.ask("Groups with:", "", false).await else { return Ok(()) };
        if let Some(Got::Groups(all)) = self.get(Want::Find(word.clone()), "looking").await? {
            if all.is_empty() {
                return Err(format!("no group has \"{word}\" in its name"));
            }
            (self.found, self.wanted) = (all, word);
            self.finds = View::new(self.found_rows());
            self.place = Place::Found;
        }
        Ok(())
    }

    async fn enter_group(&mut self, name: String) -> Res<()> {
        let words = format!("opening {name}");
        if let Some(Got::Heads(group, heads)) = self.get(Want::Heads(name.clone()), &words).await? {
            if self.place != Place::Threads {
                self.from = self.place;
            }
            // Its server may write it in another way.
            self.group = Group { name: name.clone(), ..group };
            pause().await;
            self.order = threads(&heads);
            self.heads = heads;
            // What isn't there any more is read.
            let first = self.heads.first().map_or(self.group.last.saturating_add(1), |h| h.number);
            let read = &mut self.read.get(&name).2;
            if first > 1 {
                read.add(1, first - 1);
            }
            self.counts.insert(name, self.group.clone());
            self.list = View::new(self.thread_rows().await);
            self.place = Place::Threads;
            if let Some(new) = self.next_new(None) {
                self.list.choose(new);
            }
        }
        Ok(())
    }

    /// The next one in the list that wasn't read, behind this one.
    fn next_new(&self, behind: Option<usize>) -> Option<usize> {
        let read = self.read.of(&self.group.name);
        let from = behind.map_or(0, |b| b + 1);
        (from..self.order.len()).find(|i| !read.has(self.heads[self.order[*i].0].number))
    }

    async fn enter_article(&mut self, at: usize) -> Res<()> {
        let Some((h, _)) = self.order.get(at) else { return Ok(()) };
        let number = self.heads[*h].number;
        let name = self.group.name.clone();
        let got = self.get(Want::Article(name.clone(), number), "fetching it").await;
        // One that is gone doesn't count as new any more.
        if got.is_err() && self.server.is_none() {
            return got.map(|_| ());
        }
        self.read.get(&name).2.add(number, number);
        if let Some(Got::Article(raw)) = got? {
            (self.raw, self.at) = (raw, at);
            self.page = View::new(self.page_rows().await);
            self.place = Place::Article;
            self.list.choose(at);
        }
        self.renew_list().await;
        Ok(())
    }

    async fn renew_list(&mut self) {
        let rows = self.thread_rows().await;
        self.list.renew(rows);
    }

    async fn next(&mut self) -> Res<()> {
        let behind = if self.place == Place::Article { Some(self.at) } else { None };
        match self.next_new(behind).or_else(|| self.next_new(None)) {
            Some(next) => self.enter_article(next).await,
            None => {
                self.place = Place::Threads;
                self.note = "nothing new any more in this group".into();
                Ok(())
            }
        }
    }

    async fn write(&mut self, answers: bool) -> Res<()> {
        if self.server.as_ref().is_some_and(|s| !s.may_post) {
            return Err("this server only lets people read".into());
        }
        if self.set.get("name").is_empty() {
            let Some(name) = self.board.ask("You, like Kim <kim@example.org>:", "", false).await else { return Ok(()) };
            self.change("name", &name).await?;
        }
        if answers && wants_mail(&Message::read(&self.raw)) && self.board.choose("Write", "Who wrote this wants answers by mail, and Flyback has none.", &["Not now", "Answer in the group"]).await != Some(1) {
            return Ok(());
        }
        let old = notes::load(&self.ctx, DRAFT).await?.filter(|t| !t.trim().is_empty());
        let goes_on = old.is_some() && match self.board.choose("Write", "There is a text that wasn't sent.", &["Go on with it", "Begin a new one"]).await {
            Some(n) => n == 0,
            None => return Ok(()),
        };
        if !goes_on {
            let m = Message::read(&self.raw);
            notes::save(&self.ctx, DRAFT, draft(&self.group.name, self.set.get("name"), answers.then_some(&m))).await?;
        }
        loop {
            self.board.leave();
            let done = favour(&self.ctx, Favour::Edit(DRAFT.into())).await;
            self.board.take();
            done?;
            let text = notes::load(&self.ctx, DRAFT).await?.unwrap_or_default();
            let bytes = match article(&text, AGENT) {
                Ok(bytes) => bytes,
                Err(why) => {
                    match self.board.choose("Not yet", why, &["Change it", "Not now", "Throw it away"]).await {
                        Some(0) => continue,
                        Some(2) => self.ctx.remove(DRAFT).await?,
                        _ => (),
                    }
                    return Ok(());
                }
            };
            let to = text.lines().find_map(|l| l.strip_prefix("Newsgroups:")).unwrap_or_default().trim();
            // The first is the one that does nothing: this can't be taken back.
            match self.board.choose("Send it?", &format!("Everybody can read it in {to}, for ever."), &["Not now", "Send", "Change it", "Throw it away"]).await {
                Some(1) => {
                    if self.get(Want::Post(bytes), "sending").await?.is_some() {
                        self.ctx.remove(DRAFT).await?;
                        self.note = "it is on its way. It may take a while until it is in the list".into();
                    }
                }
                Some(2) => continue,
                Some(3) => self.ctx.remove(DRAFT).await?,
                _ => self.note = format!("it is kept: {}", path::shown(DRAFT)),
            }
            return Ok(());
        }
    }

    async fn save(&mut self) -> Res<()> {
        let name = format!("article-{}.txt", self.heads.get(self.order[self.at].0).map_or(0, |h| h.number));
        let Some((to, over)) = self.board.place(&name, "article.txt").await? else { return Ok(()) };
        let m = Message::read(&self.raw);
        let text = format!("From: {}\nDate: {}\nSubject: {}\n\n{}", m.header("from"), m.header("date"), m.header("subject"), m.text().0);
        let mut pen = Pen::on(&self.ctx, &to, over, 64 << 10).await;
        let mut done = pen.add(text.as_bytes()).await;
        if done.is_ok() {
            done = pen.finish().await;
        }
        if done.is_err() {
            pen.give_up().await;
        }
        done?;
        self.ctx.settle(&to).await?;
        self.note = format!("saved: {}", path::shown(&to));
        Ok(())
    }

    /// Of the group that is chosen or open.
    async fn keep(&mut self, keeps: Option<bool>) -> Res<()> {
        let name = match self.place {
            Place::Groups => self.kept().get(self.groups.at.unwrap_or(0)).cloned(),
            Place::Found => self.finds.at.and_then(|a| self.found.get(a)).map(|g| g.name.clone()),
            _ => Some(self.group.name.clone()),
        };
        let Some(name) = name else { return Ok(()) };
        let keeps = keeps.unwrap_or(!self.read.is_kept(&name));
        if self.place == Place::Groups && !keeps && self.board.choose("Groups", &format!("Give up {name}?"), &["Keep it", "Give it up"]).await != Some(1) {
            return Ok(());
        }
        self.read.get(&name).1 = keeps;
        if let Some(g) = self.found.iter().find(|g| g.name == name) {
            self.counts.insert(name.clone(), g.clone());
        }
        self.note = if keeps { format!("{name} is one of yours now") } else { format!("{name} is no longer one of yours") };
        self.store().await?;
        self.renew().await;
        Ok(())
    }

    /// False: that was it.
    async fn back(&mut self) -> Res<bool> {
        self.place = match self.place {
            Place::Groups => return Ok(false),
            Place::Found => Place::Groups,
            Place::Article => Place::Threads,
            Place::Threads => {
                // Also if the power goes soon.
                self.store().await?;
                self.from
            }
        };
        self.renew().await;
        Ok(true)
    }

    async fn enter(&mut self) -> Res<()> {
        let at = self.view().at;
        match (self.place, at) {
            (Place::Groups, Some(at)) => match self.kept().get(at).cloned() {
                Some(name) => self.enter_group(name).await,
                None => self.find_groups().await,
            },
            (Place::Found, Some(at)) => match self.found.get(at).map(|g| g.name.clone()) {
                Some(name) => self.enter_group(name).await,
                None => Ok(()),
            },
            (Place::Threads, Some(at)) => self.enter_article(at).await,
            _ => Ok(()),
        }
    }

    async fn more(&mut self) -> Res<bool> {
        let mut all = vec![if self.place == Place::Groups { "Go on" } else { "Back" }];
        let is_kept = self.read.is_kept(&self.group.name);
        match self.place {
            Place::Groups => all.extend(["Find groups...", "Look for new ones", "Another server...", "Give this group up"]),
            Place::Found => all.extend(["Keep this group", "Find groups..."]),
            Place::Threads => all.extend(["Next new one", "Write...", "All are read", if is_kept { "Give this group up" } else { "Keep this group" }, "Find..."]),
            Place::Article => all.extend(["Next new one", "Answer...", "Open a link...", "Save...", "Still new", "Find..."]),
        }
        all.push(if self.board.columns < 60 { "Small letters" } else { "Large letters" });
        all.push("Leave");
        let Some(chosen) = self.board.choose("News", "", &all).await else { return Ok(true) };
        let key = match all[chosen] {
            "Go on" => return Ok(true),
            "Back" => return self.back().await,
            "Find groups..." => 'g',
            "Look for new ones" => 'l',
            "Another server..." => 'o',
            "Keep this group" | "Give this group up" => '+',
            "Next new one" => 'n',
            "Write..." => 'w',
            "Answer..." => 'r',
            "All are read" => 'c',
            "Save..." => 's',
            "Open a link..." => 'o',
            "Still new" => 'u',
            "Find..." => '/',
            "Leave" => 'q',
            _ => 'z',
        };
        self.letter(key).await
    }

    async fn letter(&mut self, key: char) -> Res<bool> {
        let in_group = matches!(self.place, Place::Threads | Place::Article);
        match key.to_ascii_lowercase() {
            'q' => return Ok(false),
            'g' => self.find_groups().await?,
            'l' => self.count().await?,
            'o' if self.place == Place::Groups => {
                if self.choose_server().await? {
                    self.count().await?;
                }
            }
            'o' if self.place == Place::Article => {
                let (text, _) = Message::read(&self.raw).text();
                links::pick(&self.ctx, &mut self.board, links::all_in(text.lines(), MOST_LINKS)).await?;
            }
            '+' => self.keep(None).await?,
            '-' => self.keep(Some(false)).await?,
            'n' if in_group => self.next().await?,
            'p' if self.place == Place::Article && self.at > 0 => self.enter_article(self.at - 1).await?,
            'w' if in_group => self.write(false).await?,
            'r' if self.place == Place::Article => self.write(true).await?,
            'c' if in_group => {
                let (name, last) = (self.group.name.clone(), self.group.last);
                self.read.get(&name).2.add(1, last);
                self.store().await?;
                self.renew_list().await;
                self.note = "all of them are read".into();
            }
            'u' if self.place == Place::Article => {
                let number = self.heads[self.order[self.at].0].number;
                let name = self.group.name.clone();
                self.read.get(&name).2.remove(number);
                self.renew_list().await;
                self.note = "it is new again".into();
            }
            's' if self.place == Place::Article => self.save().await?,
            'z' => self.board.turn_letters(),
            '/' => {
                if let Some(wanted) = self.board.ask("Find:", "", false).await
                    && !self.view().find(&wanted)
                {
                    return Err(format!("{wanted} isn't here"));
                }
            }
            '?' => return Box::pin(self.more()).await,
            _ => (),
        }
        Ok(true)
    }

    async fn does(&mut self, hand: Hand) -> Res<bool> {
        match hand {
            Hand::Size => self.renew().await,
            Hand::Back | Hand::Key(Key::F(1 | 9), _) => return self.more().await,
            // At its end a page goes on to the next one.
            Hand::Key(Key::Char(' ') | Key::Enter, _) if self.place == Place::Article && self.page.is_at_end() => self.next().await?,
            Hand::Key(Key::Enter, _) if self.place == Place::Article => _ = self.page.key(Key::PageDown),
            Hand::Key(Key::Right, _) if self.place == Place::Article => self.next().await?,
            Hand::Key(Key::Enter | Key::Right, _) => self.enter().await?,
            Hand::Key(Key::Delete, _) if self.place == Place::Groups => self.keep(Some(false)).await?,
            Hand::Key(Key::Left | Key::Backspace, _) => _ = self.place == Place::Groups || self.back().await?,
            Hand::Key(Key::Char('c'), held) if held.ctrl => return Ok(false),
            hand if is_escape(hand) => return self.back().await,
            Hand::Key(key, held) => {
                if !self.view().key(key) && let (Key::Char(c), false) = (key, held.ctrl) {
                    return self.letter(c).await;
                }
            }
            Hand::Wheel { up } => self.view().wheel(up),
            Hand::At { row, click, .. } => {
                if click && row == self.board.rows - 1 {
                    return self.more().await;
                }
                if click && row < 2 {
                    return self.back().await;
                }
                if self.view().hit(row).is_some() && click {
                    self.enter().await?;
                }
            }
        }
        Ok(true)
    }

    async fn run(&mut self) {
        let mut first = if self.set.host.is_empty() { self.choose_server().await } else { Ok(true) };
        if matches!(first, Ok(true)) {
            self.renew().await;
            self.draw();
            first = self.count().await.map(|()| true);
        }
        let mut result = first;
        loop {
            match result {
                Ok(true) => (),
                Ok(false) => break,
                Err(why) => {
                    self.draw();
                    self.board.tell(&why).await;
                }
            }
            self.draw();
            let hand = loop {
                match self.board.wait().await {
                    Hand::At { click: false, row, .. } => {
                        let before = self.view().at;
                        if self.view().hit(row).is_some() && self.view().at != before {
                            self.draw();
                        }
                    }
                    hand => break hand,
                }
            };
            self.note.clear();
            result = self.does(hand).await;
        }
        if let Err(why) = self.store().await {
            self.board.tell(&why).await;
        }
    }
}

/// `news -p`: groups, what is in one, or one article.
async fn words(ctx: &Ctx, set: Settings, words: Vec<String>, find: bool) -> Res<Input> {
    if !set.get("user").is_empty() {
        return Err("news: the server wants a password, and that can only be typed on the screen".into());
    }
    let own = ctx.clone();
    let number = words.get(1).map(|n| n.parse::<u64>().map_err(|_| format!("{n}: which number?"))).transpose()?;
    let want = match (words.first().cloned(), number) {
        (Some(word), _) if find => Want::Find(word),
        (None, _) => return Err(format!("which group? {}", how_to("news"))),
        (Some(group), _) if !is_group(&group) => return Err(format!("{group}: no group is called like this")),
        (Some(group), None) => Want::Heads(group),
        (Some(group), Some(n)) => Want::Article(group, n),
    };
    let most = ctx.width().unwrap_or(usize::MAX);
    Ok(Work::on(async move |tap: Tap| {
        let mut server = None;
        let rows = match ask(&own, &mut server, &set, "", &want).await? {
            Got::Groups(all) => all.iter().map(|g| format!("{:>8}  {}", g.count, fit::middle(&g.name, most.saturating_sub(10)))).collect(),
            Got::Heads(_, heads) => heads.iter().map(|h| {
                // On a narrow screen who has written it is less than what about.
                let from = if most < 60 { 10 } else { 20 };
                fit::end(&format!("{}  {}  {}", h.number, pad(&h.from, from), h.subject), most)
            }).collect(),
            Got::Article(raw) => {
                let m = Message::read(&raw);
                let head = ["from", "date", "subject"].map(|n| format!("{}{}: {}", n[..1].to_uppercase(), &n[1..], m.header(n)));
                head.into_iter().chain([String::new()]).chain(m.text().0.lines().map(clean)).collect()
            }
            Got::Posted => vec![],
        };
        tap.rows(rows).await;
        Ok(())
    }))
}

pub async fn news(ctx: &Ctx, flags: Flags, words_: Vec<Word>) -> Res<Input> {
    let mut set = Settings::read(PORTS, notes::load(ctx, SETTINGS).await?.unwrap_or_default());
    if let Some(server) = flags.iter().rfind(|f| f.0 == 's') {
        // Another one only for now: neither its name nor its password goes there.
        let tls = flags.iter().any(|f| f.0 == 't');
        set = Settings::default().place(&server.1, PORTS)?;
        set.secure |= tls;
    }
    // -p group 12, -g word
    let asked = flags.iter().rfind(|f| matches!(f.0, 'g' | 'p'));
    let find = asked.is_some_and(|f| f.0 == 'g');
    let words_: Vec<String> = asked.map(|f| f.1.clone()).into_iter().chain(words_.into_iter().map(|w| w.text)).collect();
    if asked.is_some() || !ctx.screen || ctx.sure {
        if set.host.is_empty() {
            return Err("news: which server? news alone asks for it, -s says one".into());
        }
        return words(ctx, set, words_, find).await;
    }
    if words_.len() > 1 {
        return Err(format!("too many words. {}", how_to("news")));
    }
    let read = Newsrc::read(&notes::load(ctx, READ).await?.unwrap_or_default());
    let zone = ctx.now(|w| w.zone()).await;
    let board = Board::open(ctx, "news")?;
    let mut app = App {
        ctx: ctx.clone(), board, set, password: String::new(), server: None, read, place: Place::Groups, counts: BTreeMap::new(), groups: View::default(), found: vec![], finds: View::default(), from: Place::Groups,
        group: Group { name: String::new(), count: 0, first: 0, last: 0 }, heads: vec![], order: vec![], list: View::default(), at: 0, raw: vec![], page: View::default(), note: String::new(), wanted: String::new(), zone,
    };
    if let Some(group) = words_.first() {
        app.read.get(group).1 = true;
    }
    app.run().await;
    app.board.leave();
    Ok(none())
}
