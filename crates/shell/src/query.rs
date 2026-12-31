//! The small old ones: `finger` and `whois` ask one line and show the answer, `tftp` brings one file in packets.

use crate::{
    cable::Cable,
    commands::{Done, May, may_replace, piece},
    net::{SECOND, Wire, find, port},
    pack::at_once,
    parse::Word,
    path,
    safe::Pen,
    streams::{Input, Tap, Work},
    table::{Flags, how_to},
    text,
    work::{Ctx, Res, says},
};
use alloc::{format, string::{String, ToString}, vec::Vec};
use luneo_beam_classic::{is_host, text::{decode, line as shown}, tftp::{self, Packet}, whois};
use luneo_beam_home::{Fault, News, SocketAddrV4, Way, is_outside};

const FINGER: u16 = 79;
/// Nobody has more to tell, and nobody may take longer.
const LONGEST: usize = 256 << 10;
const ANSWER_US: u64 = 60 * SECOND;
/// Servers that one question of `whois` goes through.
const MOST_SERVERS: usize = 4;
/// A packet that got lost is sent again after a second, then after two and so on.
const TRIES: u64 = 6;

async fn answer(cable: &mut Cable, ctx: &Ctx, line: &str) -> Res<Vec<u8>> {
    cable.send(format!("{line}\r\n").as_bytes());
    let end = ctx.port.borrow().now + ANSWER_US;
    let mut all = Vec::new();
    while !cable.over {
        all.extend(cable.turn().await?);
        if all.len() > LONGEST || ctx.port.borrow().now > end {
            all.truncate(LONGEST);
            all.extend(b"\n(it goes on, but this is enough)");
            break;
        }
    }
    Ok(all)
}

fn rows(answer: &[u8]) -> Vec<String> {
    let all = decode(answer);
    all.trim_end().lines().map(|l| shown(l.as_bytes()).trim_end().to_string()).collect()
}

/// `finger kim@host`, `finger @host`
pub fn finger(ctx: &Ctx, flags: &Flags, words: Vec<Word>) -> Res<Input> {
    let [word] = &words[..] else { return Err(format!("finger: who? {}", how_to("finger"))) };
    let (user, host) = word.text.rsplit_once('@').ok_or_else(|| format!("finger: {}: at which computer? {}", word.text, how_to("finger")))?;
    let (host, port) = match host.split_once(':') {
        Some((host, p)) => (host, port(p)?),
        None => (host, FINGER),
    };
    if !is_host(host) || user.chars().any(char::is_control) || user.len() > 200 {
        return Err(format!("finger: {}: that is no address", shown(word.text.as_bytes())));
    }
    let line = if flags.iter().any(|f| f.0 == 'l') { format!("/W {user}") } else { user.to_string() };
    let (own, host) = (ctx.clone(), host.to_string());
    Ok(Work::on(async move |tap: Tap| {
        let mut cable = Cable::open(&own, &host, port, false).await?;
        let all = answer(&mut cable, &own, line.trim_end()).await?;
        tap.rows(rows(&all)).await;
        Ok(())
    }))
}

pub fn whois(ctx: &Ctx, flags: &Flags, words: Vec<Word>) -> Res<Input> {
    let name = words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
    if !whois::is_name(&name) {
        return Err(format!("whois: which name? {}", how_to("whois")));
    }
    let typed = flags.iter().rfind(|f| f.0 == 'h').map(|f| f.1.clone());
    let own = ctx.clone();
    Ok(Work::on(async move |tap: Tap| {
        let follows = typed.is_none();
        let first = typed.unwrap_or_else(|| whois::FIRST.into());
        let (mut host, mut at) = match first.split_once(':') {
            Some((host, p)) => (host.to_string(), port(p)?),
            None => (first, whois::PORT),
        };
        let mut asked: Vec<String> = Vec::new();
        let mut last = Vec::new();
        loop {
            let found = async {
                // One out there may not send us to a device at home.
                if !asked.is_empty() {
                    let link = own.now(|w| w.net().link_now()).await;
                    if !is_outside(find(&own, &host).await?, link.as_ref()) {
                        return Err(format!("{host} is in the network at home"));
                    }
                }
                let mut cable = Cable::open(&own, &host, at, false).await?;
                answer(&mut cable, &own, &whois::question(&host, &name)).await
            }.await;
            match found {
                Ok(all) if all.iter().all(u8::is_ascii_whitespace) && !asked.is_empty() => break,
                Ok(all) => last = all,
                // What the one before has said is better than nothing.
                Err(why) if !asked.is_empty() => {
                    own.fault(format!("whois: {why}"));
                    break;
                }
                Err(why) => return Err(why),
            }
            asked.push(host.clone());
            match whois::next(&decode(&last)).filter(|n| follows && !asked.contains(n) && asked.len() < MOST_SERVERS) {
                Some(next) => (host, at) = (next, whois::PORT),
                None => break,
            }
        }
        let mut all = rows(&last);
        if follows {
            all.insert(0, format!("% {}", asked.join(", ")));
        }
        tap.rows(all).await;
        Ok(())
    }))
}

/// A line for packets to one server, that answers from a port of its own.
struct Packets {
    ctx: Ctx,
    wire: Wire,
    to: SocketAddrV4,
    known: bool,
    host: String,
    waits: Vec<Vec<u8>>,
}

impl Packets {
    fn says(&self, why: &str) -> String {
        format!("{}: {why}", self.host)
    }

    /// Sends this until something comes for which `take` has an answer.
    async fn say<T>(&mut self, packet: &[u8], mut take: impl FnMut(Packet) -> Option<T>) -> Res<T> {
        for n in 1..=TRIES {
            self.wire.send_to(self.to, packet.to_vec()).await?;
            let until = self.ctx.port.borrow().now + n * SECOND;
            loop {
                while !self.waits.is_empty() {
                    let data = self.waits.remove(0);
                    match tftp::parse(&data) {
                        Some(Packet::Fault(why)) => return Err(self.says(&why)),
                        Some(packet) => {
                            if let Some(done) = take(packet) {
                                return Ok(done);
                            }
                        }
                        None => (),
                    }
                }
                for news in self.wire.news(until).await? {
                    match news {
                        // The first answer says from which port the rest comes. Nobody else has a word in it.
                        News::Packet { from, data, .. } if from == self.to || !self.known && from.ip() == self.to.ip() => {
                            (self.to, self.known) = (from, true);
                            self.waits.push(data);
                        }
                        News::Lost { .. } => return Err(self.says("nobody listens there")),
                        _ => (),
                    }
                }
                if self.waits.is_empty() && self.ctx.port.borrow().now >= until {
                    break;
                }
            }
        }
        Err(self.says("no answer"))
    }

    async fn bring(&mut self, name: &str, pen: &mut Pen) -> Res<u64> {
        let first = tftp::question(false, name, 0).ok_or("no server can be asked for this name")?;
        let mut each = tftp::USUAL;
        let mut size = None;
        let mut got = self.say(&first, |p| match p {
            Packet::Agreed(e, s) => {
                (each, size) = (e, s);
                Some(None)
            }
            // One that knows nothing of such wishes.
            Packet::Data(1, data) => Some(Some(data.to_vec())),
            _ => None,
        }).await?;
        let (mut block, mut at) = (0u16, 0u64);
        loop {
            let data = match got.take() {
                Some(data) => data,
                None => {
                    let next = block.wrapping_add(1);
                    self.say(&tftp::got(block), |p| if let Packet::Data(n, data) = p { (n == next).then(|| data.to_vec()) } else { None }).await?
                }
            };
            if data.len() > each {
                return Err(self.says("it sends more than was agreed"));
            }
            block = block.wrapping_add(1);
            at += data.len() as u64;
            pen.add(&data).await?;
            self.tell(name, at, size);
            if data.len() < each {
                // The last word. If it gets lost the server only asks once more.
                self.wire.send_to(self.to, tftp::got(block)).await?;
                return Ok(at);
            }
        }
    }

    async fn send(&mut self, from: &str, size: u64, name: &str) -> Res<u64> {
        let first = tftp::question(true, name, size).ok_or("no server can be asked for this name")?;
        let each = self.say(&first, |p| match p {
            Packet::Agreed(each, _) => Some(each),
            Packet::Got(0) => Some(tftp::USUAL),
            _ => None,
        }).await?;
        let (mut block, mut at) = (1u16, 0u64);
        let mut some = Vec::new();
        let mut end = false;
        loop {
            while some.len() < each && !end {
                let more = self.ctx.read(from, at + some.len() as u64, 4 << 10).await?;
                end = more.is_empty();
                some.extend(more);
            }
            let n = some.len().min(each);
            self.say(&tftp::data(block, &some[..n]), |p| (p == Packet::Got(block)).then_some(())).await?;
            some.drain(..n);
            at += n as u64;
            self.tell(name, at, Some(size));
            // The one that isn't full is the last one, even if there is nothing in it.
            if n < each {
                return Ok(at);
            }
            block = block.wrapping_add(1);
        }
    }

    fn tell(&self, name: &str, at: u64, all: Option<u64>) {
        let all = all.filter(|a| *a > 0).map_or(String::new(), |a| format!(" of {}", text::size(a)));
        self.ctx.status(format!("{}  {}{all}", shown(name.as_bytes()), text::size(at)));
    }
}

/// `tftp host get file [to]`, `tftp host put file [name]`
pub async fn tftp(ctx: &Ctx, words: Vec<Word>) -> Res<Input> {
    let words: Vec<String> = words.into_iter().map(|w| w.text).collect();
    let (host, puts, from, to) = match &words[..] {
        [host, way, from, rest @ ..] if rest.len() < 2 && (way == "get" || way == "put") => (host.clone(), way == "put", from.clone(), rest.first().cloned()),
        _ => return Err(format!("tftp: {}", how_to("tftp"))),
    };
    let (host, at) = match host.split_once(':') {
        Some((host, p)) => (host.to_string(), port(p)?),
        None => (host, tftp::PORT),
    };
    let own = ctx.clone();
    at_once(Work::on(async move |tap: Tap| {
        let ctx = &own;
        let to_there = SocketAddrV4::new(find(ctx, &host).await?, at);
        let mut line = Packets { ctx: ctx.clone(), wire: Wire::open(ctx, Way::Udp(None)).await?, to: to_there, known: false, host, waits: Vec::new() };
        let (name, size) = if puts {
            let file = ctx.find(&ctx.whole(&from)).await?;
            if file.is_folder() {
                return Err(says(&file.path, &Fault::IsAFolder));
            }
            let name = to.unwrap_or_else(|| path::name(&file.path).into());
            let size = line.send(&file.path, file.entry.size, &name).await?;
            (name, size)
        } else {
            let last = from.rsplit(['/', '\\']).next().unwrap_or_default().to_string();
            let mut whole = ctx.whole(to.as_deref().unwrap_or(&last));
            if ctx.look(&whole).await?.is_some_and(|f| f.is_folder()) {
                whole = path::join(&whole, &last);
            }
            let over = match may_replace(ctx, &whole, false, &mut Done::default()).await? {
                May::Keep => return Ok(()),
                May::Make => false,
                May::Replace(_) => true,
            };
            let mut pen = Pen::on(ctx, &whole, over, piece(&whole)).await;
            let mut done = line.bring(&from, &mut pen).await;
            if done.is_ok() {
                done = pen.finish().await.and(done);
            }
            if done.is_err() {
                pen.give_up().await;
            }
            let size = done?;
            ctx.settle(&whole).await?;
            (path::shown(&whole), size)
        };
        tap.rows(Vec::from([format!("{}, {}", shown(name.as_bytes()), text::size(size))])).await;
        Ok(())
    })).await
}
