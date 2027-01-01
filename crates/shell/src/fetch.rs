//! `curl` and `wget`: what a web server has, into the pipe or a file, in pieces of any number. With https the line itself is another one
//! ([`Line`]), which only opens if the server has shown who it is; all else is the same.
//!
//! What a server says isn't believed: heads have a limit, and an answer that is shorter than it says is an error, so that a file from before stays. Who
//! types an address may call whatever they like, also a device at home. But a server out there can't lead them to one: it would be asked in their name.

use crate::{
    commands::{Done, May, may_replace, piece},
    ftp::{self, To},
    net::{PIECE, SECOND, Wire, find},
    pack::at_once,
    parse::Word,
    path,
    safe::Pen,
    streams::{Batch, Input, Tap, Work},
    table::{Flags, how_to},
    text,
    work::{Ctx, Res, pause},
};
use alloc::{boxed::Box, format, string::{String, ToString}, vec, vec::Vec};
use flyback_classic::ftp::Address;
use flyback_files::is_name;
use flyback_home::{Fault, News, SocketAddrV4, Stage, Way, is_outside};
use flyback_web::{Head, Reader, Url};

const NAME: &str = concat!("flyback/", env!("CARGO_PKG_VERSION"));
/// So long until somebody is there, and without a word from there.
const OPEN_US: u64 = 30 * SECOND;
const SILENT_US: u64 = 60 * SECOND;
/// For something that is shown at once.
const BRING_US: u64 = 60 * SECOND;
/// So much of what came is looked at in one turn: a game beside it needs its sound.
const PART: usize = 16 << 10;
/// How often it tells how far it is.
const TELL_US: u64 = SECOND / 4;
/// So often an answer may lead to another address.
const FOLLOWS: usize = 10;
/// Of what is sent.
const LARGEST: u64 = 4 << 20;

/// The codes are those of curl.
#[derive(Debug)]
struct Wrong(i32, String);

type Try<T> = Result<T, Wrong>;

fn wrong<T>(code: i32, why: impl ToString) -> Try<T> {
    Err(Wrong(code, why.to_string()))
}

/// The way to a server, with TLS or without; nobody else has to know.
struct Line(Wire);

impl Line {
    async fn open(ctx: &Ctx, url: &Url, to: SocketAddrV4) -> Try<Self> {
        let no = |why: String| Wrong(7, format!("{}: {why}", url.place()));
        let way = if url.secure { Way::Tls { to, host: url.host.clone() } } else { Way::Tcp(to) };
        let wire = Wire::open(ctx, way).await.map_err(no)?;
        let until = ctx.port.borrow().now + OPEN_US;
        if wire.opens(until).await.map_err(|why| {
            let code = match why {
                Fault::Certificate(_) => 60,
                Fault::Secure(_) => 35,
                _ => 7,
            };
            Wrong(code, no(why.to_string()).1)
        })? { Ok(Self(wire)) } else { wrong(28, format!("{}: no answer", url.place())) }
    }

    /// Sends what it can; how much that was, what came, and how it stands.
    async fn turn(&self, out: &[u8]) -> (usize, Vec<u8>, Stage) {
        let (sent, news, stage) = self.0.turn(out[..out.len().min(PIECE)].to_vec()).await;
        let mut all = Vec::new();
        for news in news {
            if let News::Bytes(bytes, _) = news {
                if all.is_empty() { all = bytes } else { all.extend_from_slice(&bytes) }
            }
        }
        (sent, all, stage)
    }
}

/// What is asked for.
#[derive(Clone)]
struct Ask {
    method: String,
    /// The person has named it.
    fixed: bool,
    /// Lines for the head, instead of or beside the usual ones.
    lines: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    follows: bool,
    /// The head goes into the pipe, too.
    heads: bool,
    /// A no from the server is an error.
    fails: bool,
    until: u64,
}

impl Ask {
    /// The person has said something else for this line, or that there is none.
    fn says(&self, name: &str) -> bool {
        self.lines.iter().any(|l| l.0.eq_ignore_ascii_case(name))
    }

    fn bytes(&self, url: &Url) -> Vec<u8> {
        let mut out = format!("{} {} HTTP/1.1\r\n", self.method, url.path);
        let len = self.body.as_ref().map(|b| b.len().to_string());
        let kind = self.body.as_ref().map(|_| "application/x-www-form-urlencoded".to_string());
        let usual = [("Host", Some(url.place())), ("User-Agent", Some(NAME.into())), ("Accept", Some("*/*".into())), ("Content-Type", kind), ("Content-Length", len), ("Connection", Some("close".into()))];
        for (name, value) in usual.into_iter().filter(|l| !self.says(l.0)) {
            if let Some(value) = value {
                out += &format!("{name}: {value}\r\n");
            }
        }
        for (name, value) in self.lines.iter().filter(|l| !l.1.is_empty()) {
            out += &format!("{name}: {value}\r\n");
        }
        let mut out = (out + "\r\n").into_bytes();
        out.extend(self.body.iter().flatten());
        out
    }

    /// As others do it when an answer leads elsewhere: a form is sent only once, and what is secret only to the one it was meant for.
    fn follow(&mut self, status: u16, from: &Url, to: &Url) {
        if !self.fixed && (status == 303 && self.method != "HEAD" || matches!(status, 301 | 302) && self.method == "POST") {
            (self.method, self.body) = ("GET".into(), None);
        }
        if (&from.host, from.port, from.secure) != (&to.host, to.port, to.secure) {
            self.lines.retain(|l| !["authorization", "cookie", "host"].iter().any(|n| l.0.eq_ignore_ascii_case(n)));
        }
    }
}

pub type Each<'a> = &'a mut dyn FnMut(&[u8], Option<u64>) -> Res<()>;

/// Where it goes.
struct Sink<'a> {
    ctx: &'a Ctx,
    tap: Option<&'a Tap>,
    /// Instead of both: here, and so many bytes at the most.
    kept: Option<(Vec<u8>, usize)>,
    /// Hears of each piece before it is kept, and of all that comes, and may say no.
    each: Option<Each<'a>>,
    pen: Option<&'a mut Pen>,
    name: String,
    quiet: bool,
    bytes: u64,
    /// All that comes, if the server says it.
    all: Option<u64>,
    told: u64,
}

impl Sink<'_> {
    async fn give(&mut self, data: Vec<u8>) -> Try<()> {
        self.bytes += data.len() as u64;
        if let Some(each) = &mut self.each {
            each(&data, self.all).map_err(|why| Wrong(63, why))?;
        }
        if let Some((kept, most)) = &mut self.kept {
            if kept.len() + data.len() > *most {
                return wrong(63, format!("it is larger than {}", text::size(*most as u64)));
            }
            kept.extend(data);
            return Ok(());
        }
        let Some(pen) = &mut self.pen else {
            if let Some(tap) = self.tap {
                tap.give(Batch::Bytes(data)).await;
            }
            return Ok(());
        };
        pen.add(&data).await.map_err(|why| Wrong(23, why))?;
        let now = self.ctx.port.borrow().now;
        if !self.quiet && now >= self.told + TELL_US {
            self.told = now;
            let of = self.all.map_or(String::new(), |n| format!(" of {}", text::size(n)));
            self.ctx.status(format!("{}  {}{of}", self.name, text::size(self.bytes)));
        }
        Ok(())
    }
}

fn no(status: u16) -> String {
    let words = match status {
        401 => "it wants to know who asks",
        403 => "it isn't allowed",
        404 | 410 => "there is no such thing",
        429 | 503 => "it has too much to do",
        500.. => "something is wrong there",
        _ => "no",
    };
    format!("the server says {status}: {words}")
}

/// One question and its answer, from one server. The address it leads to, if it does.
async fn once(ask: &Ask, url: &Url, line: Line, sink: &mut Sink<'_>) -> Try<Option<(u16, Url)>> {
    let (out, mut at) = (ask.bytes(url), 0);
    let (mut reader, mut any, mut seen) = (Reader::default(), false, false);
    let mut quiet = sink.ctx.port.borrow().now;
    let (mut came, mut used, mut stage) = (Vec::new(), 0, Stage::Opening);
    loop {
        let mut sent = 0;
        if used < came.len() {
            pause().await;
        } else {
            (sent, came, stage) = line.turn(&out[at..]).await;
            (at, used) = (at + sent, 0);
        }
        let data = &came[used..came.len().min(used + PART)];
        used += data.len();
        let now = sink.ctx.port.borrow().now;
        if now > ask.until {
            return wrong(28, "it took too long");
        }
        let mut body = Vec::new();
        if !data.is_empty() {
            any = true;
            reader.feed(data, &mut body).map_err(|why| Wrong(if seen { 56 } else { 1 }, why.into()))?;
        }
        if sent > 0 || !data.is_empty() {
            quiet = now;
        }
        if !seen && let Some(head) = &reader.head {
            seen = true;
            if let Some(tap) = sink.tap && ask.heads {
                tap.give(Batch::Bytes(shown(head))).await;
            }
            if ask.follows && matches!(head.status, 301 | 302 | 303 | 307 | 308) && let Some(to) = head.get("location") {
                return url.follow(to).map(|to| Some((head.status, to))).map_err(|why| Wrong(3, format!("{to}: {why}")));
            }
            if ask.fails && head.status >= 400 {
                return wrong(22, no(head.status));
            }
            sink.all = head.get("content-length").and_then(|n| n.parse().ok());
            if let Some(each) = &mut sink.each {
                each(&[], sink.all).map_err(|why| Wrong(63, why))?;
            }
        }
        if seen && ask.method == "HEAD" {
            return Ok(None);
        }
        if !body.is_empty() {
            sink.give(body).await?;
        }
        if reader.is_done() {
            return Ok(None);
        }
        match &stage {
            _ if !data.is_empty() => (),
            Stage::Ended(_) if seen && reader.end() => return Ok(None),
            Stage::Ended(_) if seen => return wrong(18, "the server has hung up, and the end is missing"),
            Stage::Ended(_) if !any => return wrong(52, "the server has hung up without an answer"),
            Stage::Ended(_) => return wrong(56, "the server has hung up"),
            Stage::Failed(why) => return wrong(56, why),
            _ if now > quiet + SILENT_US => return wrong(28, "the server says nothing any more"),
            _ => (),
        }
    }
}

fn shown(head: &Head) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {}\r\n", head.status);
    for (name, value) in &head.lines {
        out += &format!("{name}: {value}\r\n");
    }
    (out + "\r\n").into_bytes()
}

async fn fetch(mut ask: Ask, mut url: Url, sink: &mut Sink<'_>, may: Allowed<'_>) -> Try<Url> {
    let mut before = None;
    for _ in 0..=FOLLOWS {
        if !may(&url) {
            return Ok(url);
        }
        let ctx = sink.ctx;
        let address = find(ctx, &url.host).await.map_err(|why| Wrong(6, why))?;
        let link = ctx.now(|w| w.net().link()).await;
        let outside = is_outside(address, link.as_ref());
        if before == Some(true) && !outside {
            return wrong(7, format!("a server out there leads to {url}, into the network at home. That is only asked for if you type it"));
        }
        before = Some(outside);
        let line = Line::open(ctx, &url, SocketAddrV4::new(address, url.port)).await?;
        let Some((status, to)) = once(&ask, &url, line, sink).await? else { return Ok(url) };
        ask.follow(status, &url, &to);
        url = to;
    }
    wrong(47, "the server leads in circles")
}

struct Typed {
    wget: bool,
    flags: Flags,
}

impl Typed {
    fn has(&self, c: char) -> bool {
        self.flags.iter().any(|f| f.0 == c)
    }

    fn all(&self, c: char) -> impl Iterator<Item = &str> {
        self.flags.iter().filter(move |f| f.0 == c).map(|f| f.1.as_str())
    }
}

/// What is to be sent: `-d` as often as one likes, `@name` out of a file, `@-` out of the pipe.
async fn body(ctx: &Ctx, typed: &Typed, mut input: Option<Input>) -> Res<Option<Vec<u8>>> {
    let mut all: Option<Vec<u8>> = None;
    for d in typed.all('d') {
        let some = match d.strip_prefix('@') {
            None => d.as_bytes().to_vec(),
            Some(name) => {
                let mut from = if name == "-" {
                    input.take().ok_or("curl: - is the pipe, and there is none")?
                } else {
                    let file = ctx.find(&ctx.whole(name)).await?;
                    crate::streams::Files::large(ctx, &file)?
                };
                let mut data = Vec::new();
                while let Some(batch) = from.next().await? {
                    // As others have it: lines become one.
                    data.extend(batch.bytes().into_iter().filter(|b| !b"\r\n".contains(b)));
                    if data.len() as u64 > LARGEST {
                        return Err(format!("-d: at most {} can be sent", text::size(LARGEST)));
                    }
                }
                data
            }
        };
        match &mut all {
            Some(all) => {
                all.push(b'&');
                all.extend(some);
            }
            None => all = Some(some),
        }
    }
    Ok(all)
}

fn line(typed: &str) -> Res<(String, String)> {
    let (name, value) = typed.split_once(':').ok_or_else(|| format!("-H {typed}: isn't like \"Name: value\""))?;
    let good = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)) && !value.chars().any(char::is_control);
    if good { Ok((name.into(), value.trim().into())) } else { Err(format!("-H {}: isn't like \"Name: value\"", text::short(typed.into(), 40))) }
}

/// Name of the file that an address means. Never more than a name: a server has no say in where it goes.
fn last(url: &Url) -> &str {
    path::name(url.path.split('?').next().unwrap_or_default())
}

/// What is at an address, for a command that needs it itself. It goes where the address leads, and takes no page that says no.
pub async fn bring(ctx: &Ctx, address: &str, most: usize) -> Res<Vec<u8>> {
    let url = Url::parse(address).map_err(|why| format!("{address}: {why}"))?;
    let until = ctx.port.borrow().now + BRING_US;
    let ask = Ask { method: "GET".into(), fixed: false, lines: Vec::new(), body: None, follows: true, heads: false, fails: true, until };
    let mut sink = Sink { ctx, tap: None, kept: Some((Vec::new(), most)), each: None, pen: None, name: String::new(), quiet: true, bytes: 0, all: None, told: 0 };
    fetch(ask, url, &mut sink, &|_| true).await.map_err(|why| why.1)?;
    Ok(sink.kept.map(|k| k.0).unwrap_or_default())
}

/// What an answer may lead to. The one that may not is where it ends.
pub type Allowed<'a> = &'a dyn Fn(&Url) -> bool;

/// The same, and where it came from in the end. An address that nobody may go to comes back without anything.
pub async fn bring_from(ctx: &Ctx, address: &str, most: usize, may: Allowed<'_>) -> Res<(Vec<u8>, Url)> {
    let url = Url::parse(address).map_err(|why| format!("{address}: {why}"))?;
    let until = ctx.port.borrow().now + BRING_US;
    let ask = Ask { method: "GET".into(), fixed: false, lines: Vec::new(), body: None, follows: true, heads: false, fails: true, until };
    let mut sink = Sink { ctx, tap: None, kept: Some((Vec::new(), most)), each: None, pen: None, name: String::new(), quiet: true, bytes: 0, all: None, told: 0 };
    let to = fetch(ask, url, &mut sink, may).await.map_err(|why| why.1)?;
    Ok((sink.kept.map(|k| k.0).unwrap_or_default(), to))
}

/// A file from there into what `pen` writes, which stays open: whoever has it finishes it or takes it away, also if nobody waits for this any more.
pub async fn pour(ctx: &Ctx, address: &str, pen: &mut Pen, each: Each<'_>, may: Allowed<'_>) -> Res<()> {
    let url = Url::parse(address).map_err(|why| format!("{address}: {why}"))?;
    let ask = Ask { method: "GET".into(), fixed: false, lines: Vec::new(), body: None, follows: true, heads: false, fails: true, until: u64::MAX };
    let mut sink = Sink { ctx, tap: None, kept: None, each: Some(each), pen: Some(pen), name: String::new(), quiet: true, bytes: 0, all: None, told: 0 };
    let to = fetch(ask, url, &mut sink, may).await.map_err(|why| why.1)?;
    if may(&to) { Ok(()) } else { Err(format!("it leads to {}, which isn't its own", to.place())) }
}

pub async fn start(ctx: &Ctx, command: &'static str, flags: Flags, words: Vec<String>, input: Option<Input>) -> Res<Input> {
    let typed = Typed { wget: command == "wget", flags };
    let usage = |what: &str| format!("{command}: {what} {}", how_to(command));
    if words.is_empty() {
        return Err(usage("which address?"));
    }
    let named = typed.all(if typed.wget { 'O' } else { 'o' }).last().filter(|n| *n != "-");
    let by_itself = if typed.wget { !typed.has('O') } else { typed.has('O') };
    if words.len() > 1 && named.is_some() {
        return Err(usage("several addresses don't fit into one file."));
    }
    if words.iter().any(|w| ftp::is_address(w)) {
        // Who speaks that is beside the kernel, with `ftp`.
        let words = words.into_iter().map(|text| Word { text, quoted: true }).collect();
        return Box::pin(crate::errand::here::run(ctx, command, typed.flags, words, None)).await;
    }
    let lines = typed.all('H').map(line).collect::<Res<Vec<_>>>()?;
    let method = typed.all('X').last();
    if method.is_some_and(|m| m.is_empty() || !m.bytes().all(|b| b.is_ascii_alphabetic())) {
        return Err(usage("-X takes a word like PUT."));
    }
    let wait = typed.all('m').last().map(|t| crate::expand::seconds(t).filter(|s| *s > 0).ok_or("-m takes seconds")).transpose()?;
    let body = body(ctx, &typed, input).await?;
    let quiet = typed.has(if typed.wget { 'q' } else { 's' });
    let mut all = Vec::new();
    for word in words {
        let place = |url: &Url| {
            let name = match named {
                Some(name) => return Ok(Some(ctx.whole(name))),
                None if by_itself => Some(last(url)).filter(|n| !n.is_empty()).or(typed.wget.then_some("index.html")),
                None => return Ok(None),
            };
            let other = if typed.wget { "-O" } else { "-o" };
            match name {
                None => wrong(23, format!("{word}: there is no name for a file in it. {other} says one")),
                Some(name) if !is_name(name) => wrong(23, format!("{name}: no file here can have this name. {other} says another one")),
                Some(name) => Ok(Some(path::join(&ctx.whole(typed.all('P').last().unwrap_or_default()), name))),
            }
        };
        let url = Url::parse(&word).or_else(|why| wrong(3, format!("{word}: {why}")));
        all.push(url.and_then(|url| place(&url).map(|name| (url, name))));
    }
    let is_file = named.is_some() || by_itself;
    let head = !typed.wget && typed.has('I');
    let ask = Ask {
        method: method.map_or(if head { "HEAD" } else if body.is_some() { "POST" } else { "GET" }.into(), String::from),
        fixed: method.is_some(),
        lines,
        body,
        follows: typed.wget || typed.has('L'),
        heads: head || !typed.wget && typed.has('i'),
        fails: typed.wget || typed.has('f'),
        until: ctx.port.borrow().now.saturating_add(wait.unwrap_or(u64::MAX / 2)),
    };
    let (own, silent) = (ctx.clone(), quiet && !typed.has('S'));
    let work = Work::on(async move |tap: Tap| {
        let (ctx, several) = (&own, all.len() > 1);
        for each in all {
            let mut sink = Sink { ctx, tap: Some(&tap), kept: None, each: None, pen: None, name: String::new(), quiet, bytes: 0, all: None, told: 0 };
            let result = match each {
                Ok((url, to)) => get(ask.clone(), url, to, several, &mut sink).await,
                Err(why) => Err(why),
            };
            let Err(Wrong(code, why)) = result else { continue };
            let code = if typed.wget { of_wget(code) } else { code };
            // A file that is written from the pipe mustn't take half of it for all.
            if sink.bytes > 0 && !is_file || !several && !silent {
                ctx.port.borrow_mut().failure = Some(code);
                return Err(why);
            }
            if !silent {
                ctx.fault(why);
            }
            ctx.code(code);
        }
        Ok(())
    });
    if is_file { at_once(work).await } else { Ok(work) }
}

/// The same for a server that speaks FTP, in `/apps/commands.app`: `start` has looked at the words before. Nothing of a web server's questions fits it.
pub async fn by_ftp(ctx: &Ctx, command: &'static str, flags: Flags, words: Vec<Word>) -> Res<Input> {
    let typed = Typed { wget: command == "wget", flags };
    let named = typed.all(if typed.wget { 'O' } else { 'o' }).last().filter(|n| *n != "-");
    let by_itself = if typed.wget { !typed.has('O') } else { typed.has('O') };
    if let Some(f) = typed.flags.iter().find(|f| !"oOPqsSLf".contains(f.0)) {
        return Err(format!("-{} is for web servers, not for ftp://", f.0));
    }
    let all = words.iter().map(|w| &w.text).map(|w| {
        let a = Some(w).filter(|w| ftp::is_address(w)).ok_or("either ftp:// or http://, not both")?;
        let a = Address::parse(a).map_err(|why| format!("{w}: {why}"))?;
        let to = match named {
            Some(name) => To::File(ctx.whole(name)),
            None if by_itself => ftp::name(ctx, &a, typed.all('P').last().unwrap_or_default())?,
            None => To::Pipe,
        };
        Ok((a, to))
    }).collect::<Res<_>>()?;
    ftp::fetch(ctx, all, typed.has(if typed.wget { 'q' } else { 's' }), false, if typed.wget { of_wget } else { |code| code }).await
}

/// wget has few codes, and others.
fn of_wget(code: i32) -> i32 {
    match code {
        3 => 2,
        6 | 7 | 18 | 28 | 52 | 56 => 4,
        22 | 47 => 8,
        35 | 60 => 5,
        23 => 3,
        _ => 1,
    }
}

/// One address, into the pipe or a file.
async fn get(ask: Ask, url: Url, to: Option<String>, several: bool, sink: &mut Sink<'_>) -> Try<()> {
    let ctx = sink.ctx;
    let Some(to) = to else { return fetch(ask, url, sink, &|_| true).await.map(|_| ()) };
    let mut done = Done { all: ctx.sure, ..Done::default() };
    let (to, over) = match may_replace(ctx, &to, several, &mut done).await.map_err(|why| Wrong(23, why))? {
        May::Keep => return Ok(()),
        May::Make => (to, false),
        May::Replace(old) => (old.path, true),
    };
    sink.name = path::name(&to).into();
    let mut pen = Pen::on(ctx, &to, over, piece(&to)).await;
    let mut into = Sink { ctx, tap: None, kept: None, each: None, pen: Some(&mut pen), name: sink.name.clone(), quiet: sink.quiet, bytes: 0, all: None, told: 0 };
    let mut result = fetch(ask, url, &mut into, &|_| true).await.map(|_| ());
    sink.bytes = into.bytes;
    if result.is_ok() {
        result = pen.finish().await.map_err(|why| Wrong(23, why));
    }
    if result.is_err() {
        pen.give_up().await;
    }
    result?;
    ctx.settle(&to).await.map_err(|why| Wrong(23, why))?;
    if let Some(tap) = sink.tap && !sink.quiet && !ctx.sure {
        tap.rows(vec![format!("{}, {}", sink.name, text::size(sink.bytes))]).await;
    }
    Ok(())
}
