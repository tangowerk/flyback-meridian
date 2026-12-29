//! `ping`, `traceroute`, `nslookup`, `dig` and `nc`.

use crate::{
    commands::usage,
    dns::{self, Message},
    streams::{Batch, Input, Step, Stream},
    text,
    work::{Ctx, Res, Thing, pause},
};
use alloc::{boxed::Box, collections::{BTreeMap, VecDeque}, format, rc::Rc, string::{String, ToString}, vec, vec::Vec};
use core::{cell::RefCell, future::{Future, poll_fn}, pin::Pin, task::Poll::{self, Pending, Ready}};
use luneo_beam_home::{Ink, Ipv4Addr, LineId, Link, News, PACKET, Reply, SocketAddrV4, Stage, Way, Why};

pub const COMMANDS: &[&str] = &["ping", "traceroute", "nslookup", "dig", "nc"];
pub const SECOND: u64 = 1_000_000;
/// How long a server for names may take, and how often it is asked.
const NAME_US: u64 = 2 * SECOND;
const NAME_TRIES: usize = 2;
const DNS: u16 = 53;
/// Bytes on their way out, and at a time.
const FULL: usize = 32 << 10;
pub const PIECE: usize = 4 << 10;
/// News at a time.
const SOME: usize = 32;

type Work<T> = Pin<Box<dyn Future<Output = Res<T>>>>;

/// Lines that nobody needs any more, for the shell to close.
pub type Hung = Rc<RefCell<Vec<LineId>>>;

struct Held(LineId, Hung);

impl Drop for Held {
    fn drop(&mut self) {
        self.1.borrow_mut().push(self.0);
    }
}

/// A line that is closed when it isn't needed any more, also when its command is stopped.
pub struct Wire {
    ctx: Ctx,
    held: Held,
}

impl Wire {
    pub async fn open(ctx: &Ctx, way: Way) -> Res<Self> {
        let hung = ctx.port.borrow().hung.clone();
        // It is held from the first moment on: the command may be stopped before it hears of it.
        let held = ctx.now(move |w| w.net().open(way.clone()).map(|id| Held(id, hung.clone()))).await;
        held.map(|held| Self { ctx: ctx.clone(), held }).map_err(|f| f.to_string())
    }

    /// Sends what it can of `out`; how much that was, what came, and how it stands.
    pub async fn turn(&self, out: Vec<u8>) -> (usize, Vec<News>, Stage) {
        let id = self.held.0;
        self.ctx.now(move |w| {
            let net = w.net();
            let sent = if out.is_empty() { 0 } else { net.send(id, &out) };
            let news = core::iter::from_fn(|| net.news(id)).take(SOME).collect();
            (sent, news, net.stage(id))
        }).await
    }

    /// Waits for news until this time. An error if none can come any more.
    async fn news(&self, until: u64) -> Res<Vec<News>> {
        loop {
            let (_, news, stage) = self.turn(Vec::new()).await;
            match stage {
                _ if !news.is_empty() => return Ok(news),
                Stage::Failed(why) => return Err(why.to_string()),
                Stage::Ended(_) => return Err("the other side has hung up".into()),
                _ if self.ctx.port.borrow().now >= until => return Ok(news),
                _ => (),
            }
        }
    }

    async fn sent(&self, send: impl FnMut(&mut dyn luneo_beam_home::Net, LineId) -> Option<u64> + Clone + 'static) -> Res<u64> {
        let id = self.held.0;
        loop {
            let mut send = send.clone();
            let (at, stage) = self.ctx.now(move |w| (send(w.net(), id), w.net().stage(id))).await;
            match (at, stage) {
                (Some(at), _) => return Ok(at),
                (None, Stage::Failed(why)) => return Err(why.to_string()),
                _ => (),
            }
        }
    }

    async fn send_to(&self, to: SocketAddrV4, data: Vec<u8>) -> Res<u64> {
        self.sent(move |net, id| net.send_to(id, to, &data, None)).await
    }

    async fn echo(&self, to: Ipv4Addr, number: u16, bytes: usize, hops: Option<u8>) -> Res<u64> {
        self.sent(move |net, id| net.echo(id, to, number, bytes, hops)).await
    }

    /// Until somebody is there; false: that took too long.
    pub async fn is_open(&self, until: u64) -> Res<bool> {
        let id = self.held.0;
        loop {
            match self.ctx.now(move |w| w.net().stage(id)).await {
                Stage::Failed(why) => return Err(why.to_string()),
                Stage::Opening | Stage::Asks(_) if self.ctx.port.borrow().now >= until => return Ok(false),
                Stage::Opening | Stage::Asks(_) => (),
                Stage::Open(_) | Stage::Ended(_) => return Ok(true),
            }
        }
    }

    pub async fn answer(&self, reply: Reply) {
        let id = self.held.0;
        self.ctx.now(move |w| w.net().answer(id, reply.clone())).await;
    }

    pub async fn resize(&self, size: (u16, u16)) {
        let id = self.held.0;
        self.ctx.now(move |w| w.net().resize(id, size)).await;
    }

    async fn finish(&self) {
        let id = self.held.0;
        self.ctx.now(move |w| w.net().finish(id)).await;
    }
}

/// What a command says while it works.
#[derive(Clone, Default)]
pub struct Told(Rc<RefCell<VecDeque<Batch>>>);

impl Told {
    fn say(&self, words: impl Into<String>) {
        self.0.borrow_mut().push_back(Batch::Things(vec![Thing::Row(text::line(Ink::Normal, words), None)]));
    }

    pub fn bytes(&self, bytes: Vec<u8>) {
        self.0.borrow_mut().push_back(Batch::Bytes(bytes));
    }

    /// What this work says while it is at it.
    pub fn tale(self, work: impl Future<Output = Res<()>> + 'static) -> Input {
        Box::new(Tale { told: self, work: Some(Box::pin(work)), fault: None })
    }
}

struct Tale {
    told: Told,
    work: Option<Work<()>>,
    fault: Option<String>,
}

impl Stream for Tale {
    fn next(&mut self) -> Step<'_> {
        Box::pin(poll_fn(|context| loop {
            if let Some(batch) = self.told.0.borrow_mut().pop_front() {
                return Ready(Ok(Some(batch)));
            }
            let Some(work) = &mut self.work else { return Ready(self.fault.take().map_or(Ok(None), Err)) };
            match work.as_mut().poll(context) {
                Ready(done) => (self.work, self.fault) = (None, done.err()),
                Pending if self.told.0.borrow().is_empty() => return Pending,
                Pending => (),
            }
        }))
    }

    fn is_talk(&self) -> bool {
        true
    }
}

struct Flags {
    command: &'static str,
    set: BTreeMap<char, String>,
    words: VecDeque<String>,
}

impl Flags {
    /// `known`: letters, and those with a `:` behind them take a word.
    fn of(command: &'static str, args: Vec<String>, known: &str) -> Res<Self> {
        let mut all = Self { command, set: BTreeMap::new(), words: VecDeque::new() };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let Some(letters) = arg.strip_prefix('-').filter(|l| !l.is_empty()) else {
                all.words.push_back(arg);
                continue;
            };
            let mut letters = letters.chars();
            while let Some(c) = letters.next() {
                let Some(i) = known.find(c).filter(|_| c != ':') else { return Err(format!("{command}: there is no -{c}. {}", usage(command))) };
                if !known[i + 1..].starts_with(':') {
                    all.set.insert(c, String::new());
                    continue;
                }
                let rest: String = letters.by_ref().collect();
                let value = if rest.is_empty() { args.next() } else { Some(rest) };
                all.set.insert(c, value.ok_or_else(|| format!("{command}: -{c} what? {}", usage(command)))?);
            }
        }
        Ok(all)
    }

    fn has(&self, c: char) -> bool {
        self.set.contains_key(&c)
    }

    fn number(&self, c: char, or: usize, range: core::ops::RangeInclusive<usize>) -> Res<usize> {
        let Some(typed) = self.set.get(&c) else { return Ok(or) };
        typed.parse().ok().filter(|n| range.contains(n)).ok_or_else(|| format!("{}: -{c} takes a number from {} to {}", self.command, range.start(), range.end()))
    }

    fn seconds(&self, c: char) -> Res<Option<u64>> {
        self.set.get(&c).map(|t| crate::expand::seconds(t).filter(|s| *s > 0).ok_or_else(|| format!("{}: -{c} takes seconds", self.command))).transpose()
    }

    fn word(&mut self, what: &str) -> Res<String> {
        self.words.pop_front().ok_or_else(|| format!("{}: {what}? {}", self.command, usage(self.command)))
    }

    fn end(&self) -> Res<()> {
        if self.words.is_empty() { Ok(()) } else { Err(format!("{}: too many words. {}", self.command, usage(self.command))) }
    }
}

/// `last`: how it went counts for the whole line.
pub fn start(ctx: &Ctx, command: &'static str, args: Vec<String>, input: Option<Input>, last: bool) -> Input {
    let (ctx, told) = (ctx.clone(), Told::default());
    let to = told.clone();
    let work = async move {
        let good = match command {
            "ping" => ping(&ctx, &to, args, last).await,
            "traceroute" => traceroute(&ctx, &to, args).await,
            "nslookup" => nslookup(&ctx, &to, args).await,
            "dig" => dig(&ctx, &to, args).await,
            _ => nc(&ctx, &to, args, input).await,
        };
        if !good.map_err(|why| if why.starts_with(command) { why } else { format!("{command}: {why}") })? && last {
            ctx.code(1);
        }
        Ok(())
    };
    told.tale(work)
}

fn ms(us: u64) -> String {
    if us < 10_000 { format!("{}.{:02} ms", us / 1000, us % 1000 / 10) } else { format!("{}.{} ms", us / 1000, us % 1000 / 100) }
}

async fn link(ctx: &Ctx) -> Res<Link> {
    ctx.now(|w| w.net().link()).await.ok_or_else(|| "no network yet".into())
}

/// Asks one server. The answer, how long it took, and how many bytes it has.
async fn ask(ctx: &Ctx, server: Ipv4Addr, name: &str, kind: u16, tries: usize, patience: u64) -> Res<(Message, u64, usize)> {
    let to = SocketAddrV4::new(server, DNS);
    let wire = Wire::open(ctx, Way::Udp(None)).await?;
    for _ in 0..tries {
        // From when it was sent nobody else can tell it exactly.
        let id = ctx.port.borrow().now.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48;
        let question = dns::ask(id as u16, name, kind).ok_or_else(|| format!("{name}: no name can be like this"))?;
        let sent = wire.send_to(to, question.clone()).await?;
        let until = ctx.port.borrow().now + patience;
        while ctx.port.borrow().now < until {
            for news in wire.news(until).await? {
                match news {
                    News::Packet { from, data, at } if from == to => {
                        let Some(m) = Message::read(&data).filter(|m| m.answers(id as u16, name, kind)) else { continue };
                        if m.is_cut() && let Ok((m, bytes)) = ask_long(ctx, to, &question, patience).await {
                            return Ok((m, ctx.port.borrow().now.saturating_sub(sent), bytes));
                        }
                        return Ok((m, at.saturating_sub(sent), data.len()));
                    }
                    News::Lost { why: Why::NoPort | Why::NoHost, .. } => return Err(format!("{server} knows no names")),
                    _ => (),
                }
            }
        }
    }
    Err(format!("no answer from the server for names, {server}"))
}

/// What doesn't fit into a packet comes over a line.
async fn ask_long(ctx: &Ctx, to: SocketAddrV4, question: &[u8], patience: u64) -> Res<(Message, usize)> {
    let until = ctx.port.borrow().now + patience;
    let wire = Wire::open(ctx, Way::Tcp(to)).await?;
    if !wire.is_open(until).await? {
        return Err("no answer".into());
    }
    let mut out = Vec::from((question.len() as u16).to_be_bytes());
    out.extend(question);
    let mut all = Vec::new();
    while ctx.port.borrow().now < until {
        let (sent, news, stage) = wire.turn(out.clone()).await;
        out.drain(..sent);
        let is_over = news.is_empty() && matches!(stage, Stage::Ended(_) | Stage::Failed(_));
        all.extend(news.into_iter().filter_map(|n| if let News::Bytes(b, _) = n { Some(b) } else { None }).flatten());
        if let Some((head, rest)) = all.split_first_chunk::<2>() {
            let len = u16::from_be_bytes(*head) as usize;
            if let Some(message) = rest.get(..len) {
                return Message::read(message).filter(|m| m.id.to_be_bytes() == question[..2]).map(|m| (m, len)).ok_or_else(|| "no answer".into());
            }
        }
        if is_over {
            break;
        }
    }
    Err("no answer".into())
}

/// Asks the servers that the network has named, one after the other.
async fn ask_any(ctx: &Ctx, name: &str, kind: u16) -> Res<(Ipv4Addr, Message, u64, usize)> {
    let mut why = String::from("the network has named no server for names");
    for server in link(ctx).await?.names {
        match ask(ctx, server, name, kind, NAME_TRIES, NAME_US).await {
            Ok((m, _, _)) if !m.is_good() && !m.is_unknown() => why = format!("{server} says {}", m.fault()),
            Ok((m, time, bytes)) => return Ok((server, m, time, bytes)),
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// The address of a computer.
pub async fn find(ctx: &Ctx, name: &str) -> Res<Ipv4Addr> {
    if let Ok(address) = name.parse() {
        return Ok(address);
    }
    let (_, m, _, _) = ask_any(ctx, name, dns::A).await?;
    let unknown = if m.is_unknown() { "there is no such name" } else { "has no address" };
    m.answers.iter().find_map(|r| r.address).ok_or_else(|| format!("{name}: {unknown}"))
}

fn why(why: Why) -> String {
    match why {
        Why::Hops => "too many routers on the way".into(),
        Why::NoHost => "nobody has this address".into(),
        Why::NoPort => "nobody listens there".into(),
        Why::Other(kind, code) => format!("lost, ICMP {kind}/{code}"),
    }
}

/// What `ping` says at the end; `times`: the shortest, all together and the longest.
fn summary(sent: usize, back: u64, times: (u64, u64, u64)) -> Vec<String> {
    let mut all = vec![format!("{sent} sent, {back} came back, {} % lost", (sent as u64 - back) * 100 / sent as u64)];
    if let Some(average) = times.1.checked_div(back) {
        all.push(format!("shortest {}, average {}, longest {}", ms(times.0), ms(average), ms(times.2)));
    }
    all
}

/// `last`: nothing comes behind it in the pipe.
async fn ping(ctx: &Ctx, told: &Told, args: Vec<String>, last: bool) -> Res<bool> {
    let mut flags = Flags::of("ping", args, "c:i:s:t:W:")?;
    let count = flags.number('c', 4, 0..=1_000_000)?;
    let every = flags.seconds('i')?.unwrap_or(SECOND).max(SECOND / 10);
    let size = flags.number('s', 56, 0..=PACKET)?;
    let hops = flags.has('t').then_some(flags.number('t', 64, 1..=255)? as u8);
    let patience = flags.seconds('W')?.unwrap_or(SECOND);
    let name = flags.word("which computer")?;
    flags.end()?;
    let to = find(ctx, &name).await?;
    told.say(format!("{name}{}, {size} bytes", if name.parse::<Ipv4Addr>().is_ok() { String::new() } else { format!(" is {to}") }));
    let wire = Wire::open(ctx, Way::Echo).await?;
    let (mut open, mut times): (BTreeMap<u16, u64>, _) = (BTreeMap::new(), (u64::MAX, 0, 0));
    let (mut sent, mut back) = (0usize, 0u64);
    while count == 0 || sent < count {
        sent += 1;
        open.insert(sent as u16, wire.echo(to, sent as u16, size, hops).await?);
        let next = ctx.port.borrow().now + if sent == count { patience } else { every };
        while ctx.port.borrow().now < next && !(sent == count && open.is_empty()) {
            // Not longer than for the oldest one.
            let until = open.values().min().map_or(next, |s| (s + patience).min(next)).max(ctx.port.borrow().now);
            for news in wire.news(until).await? {
                match news {
                    News::Echo { from, number, bytes, ttl, at } => {
                        let Some(began) = open.remove(&number) else { continue };
                        let time = at.saturating_sub(began);
                        (back, times) = (back + 1, (times.0.min(time), times.1 + time, times.2.max(time)));
                        told.say(format!("{number}: {bytes} bytes from {from}, ttl {ttl}, {}", ms(time)));
                    }
                    News::Lost { from, number, why: w, .. } if open.remove(&number).is_some() => told.say(format!("{number}: {from} says: {}", why(w))),
                    _ => (),
                }
            }
            let now = ctx.port.borrow().now;
            open.retain(|n, began| {
                let waits = now < *began + patience;
                if !waits {
                    told.say(format!("{n}: no answer"));
                }
                waits
            });
            // The one that is on its way isn't lost.
            if last && sent > open.len() {
                ctx.port.borrow_mut().farewell = summary(sent - open.len(), back, times);
            }
        }
    }
    ctx.port.borrow_mut().farewell.clear();
    summary(sent, back, times).into_iter().for_each(|words| told.say(words));
    Ok(back > 0)
}

async fn traceroute(ctx: &Ctx, told: &Told, args: Vec<String>) -> Res<bool> {
    let mut flags = Flags::of("traceroute", args, "m:q:w:n")?;
    let most = flags.number('m', 30, 1..=255)?;
    let probes = flags.number('q', 3, 1..=8)?;
    let patience = flags.seconds('w')?.unwrap_or(2 * SECOND);
    let name = flags.word("to which computer")?;
    flags.end()?;
    let to = find(ctx, &name).await?;
    let servers = link(ctx).await?.names;
    told.say(format!("to {to}, over {most} routers at most"));
    let wire = Wire::open(ctx, Way::Echo).await?;
    for hop in 1..=most {
        // All at once: a router that says nothing costs the time only once.
        let mut sent: BTreeMap<u16, u64> = BTreeMap::new();
        for i in 0..probes {
            let number = (hop * 8 + i) as u16;
            sent.insert(number, wire.echo(to, number, 32, Some(hop as u8)).await?);
        }
        let until = ctx.port.borrow().now + patience;
        // Who answered, and when.
        let mut came: Vec<(Ipv4Addr, Vec<u64>)> = Vec::new();
        let (mut there, mut fault) = (false, None);
        while !sent.is_empty() && ctx.port.borrow().now < until {
            for news in wire.news(until).await? {
                let (from, number, at) = match news {
                    News::Echo { from, number, at, .. } => (from, number, at),
                    News::Lost { from, number, at, .. } => (from, number, at),
                    _ => continue,
                };
                let Some(began) = sent.remove(&number) else { continue };
                match news {
                    News::Echo { .. } => there = true,
                    News::Lost { why: Why::Hops, .. } => (),
                    News::Lost { why: w, .. } => fault = Some(why(w)),
                    _ => (),
                }
                let time = at.saturating_sub(began);
                match came.iter_mut().find(|c| c.0 == from) {
                    Some(c) => c.1.push(time),
                    None => came.push((from, vec![time])),
                }
            }
        }
        let mut line = format!("{hop:2} ");
        for (from, times) in &came {
            let name = match servers.first().filter(|_| !flags.has('n')) {
                // Who doesn't know it soon doesn't matter.
                Some(server) => ask(ctx, *server, &dns::reverse(*from), dns::PTR, 1, SECOND).await.ok().and_then(|a| a.0.answers.into_iter().find(|r| r.kind == dns::PTR)),
                None => None,
            };
            line += &name.map_or_else(|| format!(" {from}"), |n| format!(" {} ({from})", n.data.trim_end_matches('.')));
            times.iter().for_each(|t| line += &format!(" {}", ms(*t)));
        }
        line += &" *".repeat(sent.len());
        if let Some(fault) = &fault {
            line += &format!(" {fault}");
        }
        told.say(line);
        if there || fault.is_some() {
            return Ok(there);
        }
    }
    Ok(false)
}

async fn nslookup(ctx: &Ctx, told: &Told, args: Vec<String>) -> Res<bool> {
    let mut flags = Flags::of("nslookup", args, "")?;
    let name = flags.word("which name")?;
    let server = flags.words.pop_front();
    flags.end()?;
    let address = name.parse::<Ipv4Addr>().ok();
    let (asked, kind) = address.map_or((name.clone(), dns::A), |a| (dns::reverse(a), dns::PTR));
    let (server, m) = match server {
        Some(s) => {
            let server = find(ctx, &s).await?;
            (server, ask(ctx, server, &asked, kind, NAME_TRIES, NAME_US).await?.0)
        }
        None => ask_any(ctx, &asked, kind).await.map(|a| (a.0, a.1))?,
    };
    told.say(format!("Server: {server}"));
    if !m.is_good() && !m.is_unknown() {
        return Err(format!("{server} says {}", m.fault()));
    }
    let found: Vec<_> = m.answers.iter().filter(|r| r.kind == kind).collect();
    if found.is_empty() {
        return Err(format!("{name}: {}", if m.is_unknown() { "there is no such name" } else if address.is_some() { "has no name" } else { "has no address" }));
    }
    for r in m.answers.iter().filter(|r| r.kind == 5) {
        told.say(format!("{} is {}", r.name.trim_end_matches('.'), r.data.trim_end_matches('.')));
    }
    for r in found {
        told.say(if address.is_some() { format!("Name: {}", r.data.trim_end_matches('.')) } else { format!("Address: {}", r.data) });
    }
    Ok(true)
}

async fn dig(ctx: &Ctx, told: &Told, args: Vec<String>) -> Res<bool> {
    let (mut server, mut name, mut kind, mut short) = (None, None, None, false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "+short" => short = true,
            "-x" => {
                let typed = args.next().unwrap_or_default();
                let address = typed.parse().map_err(|_| format!("-x takes an address. {}", usage("dig")))?;
                (name, kind) = (Some(dns::reverse(address)), kind.or(Some(dns::PTR)));
            }
            "-t" => {
                let typed = args.next().unwrap_or_default();
                kind = Some(dns::kind(&typed).ok_or_else(|| format!("{typed}: this kind isn't known"))?);
            }
            a if a.starts_with('@') => server = Some(String::from(&a[1..])),
            a if a.starts_with(['+', '-']) => return Err(format!("there is no {a}. {}", usage("dig"))),
            // A name comes first, so that something can have the name of a kind.
            a if name.is_some() && dns::kind(a).is_some() => kind = dns::kind(a),
            a if name.is_none() => name = Some(a.into()),
            _ => return Err(format!("too many words. {}", usage("dig"))),
        }
    }
    let name = name.ok_or_else(|| format!("which name? {}", usage("dig")))?;
    let kind = kind.unwrap_or(dns::A);
    let server = match server {
        Some(s) => find(ctx, &s).await?,
        None => *link(ctx).await?.names.first().ok_or("the network has named no server for names")?,
    };
    let (m, time, bytes) = ask(ctx, server, &name, kind, NAME_TRIES, NAME_US).await?;
    if short {
        m.answers.iter().for_each(|r| told.say(r.data.clone()));
        return Ok(m.is_good());
    }
    told.say(format!(";; {}, id {}, flags {}", m.fault(), m.id, m.flag_names()));
    told.say(format!(";; asked: {name} {}", dns::kind_name(kind)));
    for (title, records) in [("answer", &m.answers), ("authority", &m.authority), ("additional", &m.more)] {
        if !records.is_empty() {
            told.say(format!(";; {title}"));
        }
        for r in records {
            told.say(format!("{} {} IN {} {}", r.name, r.life, dns::kind_name(r.kind), r.data));
        }
    }
    told.say(format!(";; {} from {server}, {bytes} bytes", ms(time)));
    Ok(m.is_good())
}

pub fn port(typed: &str) -> Res<u16> {
    typed.parse().ok().filter(|p| *p > 0).ok_or_else(|| format!("{typed}: a port is a number from 1 to 65535"))
}

async fn nc(ctx: &Ctx, told: &Told, args: Vec<String>, input: Option<Input>) -> Res<bool> {
    let mut flags = Flags::of("nc", args, "luzvw:p:")?;
    let wait = flags.seconds('w')?;
    let own = flags.set.get(&'p').map(|p| port(p)).transpose()?;
    if flags.has('l') {
        let own = own.map_or_else(|| flags.word("which port").and_then(|p| port(&p)), Ok)?;
        flags.end()?;
        let wire = Wire::open(ctx, if flags.has('u') { Way::Udp(Some(own)) } else { Way::Listen(own) }).await?;
        if !flags.has('u') && !wire.is_open(wait.map_or(u64::MAX, |w| ctx.port.borrow().now + w)).await? {
            return Err("nobody has called".into());
        }
        return talk(ctx, told, wire, input, None, flags.has('u'), wait).await.map(|n| n == 0);
    }
    let name = flags.word("which computer")?;
    let ports = flags.word("which port")?;
    flags.end()?;
    if flags.has('z') {
        let (from, to) = match ports.split_once('-') {
            Some((a, b)) => (port(a)?, port(b)?),
            None => (port(&ports)?, port(&ports)?),
        };
        let address = find(ctx, &name).await?;
        let mut any = false;
        for p in from..=to {
            let wire = Wire::open(ctx, Way::Tcp(SocketAddrV4::new(address, p))).await?;
            let until = ctx.port.borrow().now + wait.unwrap_or(2 * SECOND);
            match wire.is_open(until).await {
                Ok(true) => {
                    any = true;
                    told.say(format!("{name} {p} open"));
                }
                closed if flags.has('v') => told.say(format!("{name} {p} {}", closed.err().unwrap_or_else(|| "no answer".into()))),
                _ => (),
            }
        }
        return Ok(any);
    }
    let to = SocketAddrV4::new(find(ctx, &name).await?, port(&ports)?);
    if flags.has('u') {
        let wire = Wire::open(ctx, Way::Udp(own)).await?;
        return talk(ctx, told, wire, input, Some(to), true, wait).await.map(|n| n == 0);
    }
    let wire = Wire::open(ctx, Way::Tcp(to)).await?;
    if !wire.is_open(wait.map_or(u64::MAX, |w| ctx.port.borrow().now + w)).await? {
        return Err(format!("{name}: no answer"));
    }
    talk(ctx, told, wire, input, None, false, wait).await.map(|n| n == 0)
}

/// Both ways at once, until the other side ends. Without a pipe a person types the lines. `to`: with whom, for packets. How it went: 0 is good.
pub async fn talk(ctx: &Ctx, told: &Told, wire: Wire, input: Option<Input>, mut to: Option<SocketAddrV4>, packets: bool, wait: Option<u64>) -> Res<u32> {
    let out: Rc<RefCell<VecDeque<u8>>> = Rc::default();
    let types = input.is_none();
    let mut feed: Option<Work<()>> = input.map(|mut input| {
        let out = out.clone();
        let feed = async move {
            while let Some(batch) = input.next().await? {
                out.borrow_mut().extend(batch.bytes());
                while out.borrow().len() > FULL {
                    pause().await;
                }
            }
            Ok(())
        };
        Box::pin(feed) as Work<()>
    });
    ctx.port.borrow_mut().reading = types;
    let (mut finished, mut quiet) = (false, ctx.port.borrow().now);
    let done = loop {
        if let Some(work) = &mut feed {
            match poll_fn(|c| Ready(work.as_mut().poll(c))).await {
                Poll::Ready(done) => {
                    feed = None;
                    if done.is_err() {
                        break done.map(|()| 1);
                    }
                }
                Poll::Pending => (),
            }
        }
        let line = ctx.port.borrow_mut().line.take();
        if let Some(line) = line.filter(|_| types) {
            ctx.port.borrow_mut().reading = true;
            out.borrow_mut().extend((line + "\n").bytes());
        }
        let some: Vec<u8> = out.borrow().iter().take(if packets { PACKET } else { PIECE }).copied().collect();
        let (mut sent, news, stage) = wire.turn(if packets { Vec::new() } else { some.clone() }).await;
        if packets && !some.is_empty() && let Some(to) = to {
            sent = some.len();
            if let Err(why) = wire.send_to(to, some).await {
                break Err(why);
            }
        }
        out.borrow_mut().drain(..sent);
        let now = ctx.port.borrow().now;
        if sent > 0 || !news.is_empty() {
            quiet = now;
        }
        let nothing = news.is_empty();
        let mut lost = None;
        for news in news {
            match news {
                News::Bytes(bytes, _) => told.bytes(bytes),
                News::Packet { from, data, .. } if *to.get_or_insert(from) == from => told.bytes(data),
                News::Lost { why: w, .. } => lost = Some(why(w)),
                _ => (),
            }
        }
        if let Some(why) = lost {
            break Err(why);
        }
        let all_sent = !types && feed.is_none() && out.borrow().is_empty();
        if all_sent && !finished {
            finished = true;
            wire.finish().await;
        }
        match stage {
            Stage::Failed(why) if nothing => break Err(why.to_string()),
            // What is still to be sent may be wanted.
            Stage::Ended(code) if nothing && (types || all_sent || code.is_some()) => break Ok(code.unwrap_or(0)),
            _ => (),
        }
        // Packets have no end.
        let limit = wait.or((packets && all_sent).then_some(2 * SECOND));
        if limit.is_some_and(|w| now >= quiet + w) {
            break Ok(0);
        }
    };
    ctx.port.borrow_mut().reading = false;
    done
}
