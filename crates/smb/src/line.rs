//! Packets on one connection: who asked what, how much may be on its way, and that nobody has changed anything (MS-SMB2 3.2.4 and 3.2.5).
//!
//! Signing and encrypting go on in pieces: `work` is told how many bytes it may look at.

use crate::crypt::{BLOCK, Cipher, Crypt, Key, Mac, Signing, chain, same};
use crate::wire::{Reader, Writer, at};
use alloc::{collections::VecDeque, rc::Rc, vec::Vec};
use core::{cell::RefCell, future::poll_fn, mem, task::Poll};

pub const HEAD: usize = 64;
/// In front of an encrypted packet.
const OUTER: usize = 52;
/// In front of all of them: the length, as NetBIOS had it.
const LENGTH: usize = 4;
/// The largest packet: what is read at once, and some more.
const LONGEST: usize = crate::PIECE + (8 << 10);
/// Of a request with more than this both sides count several.
const UNIT: usize = 64 << 10;
/// So many requests may be on their way if the server agrees.
const CREDITS: u32 = 128;
/// Packets wait to be made while so much hasn't gone out.
const OUT: usize = 256 << 10;
/// An answer comes in this time; when the server has said that it takes longer, in that one. A disk that has to start needs ten seconds.
const PATIENCE_US: u64 = 25_000_000;
const LONG_US: u64 = 60_000_000;

const RESPONSE: u32 = 1;
const ASYNC: u32 = 2;
const RELATED: u32 = 4;
const SIGNED: u32 = 8;

pub const NEGOTIATE: u16 = 0;
pub const SETUP: u16 = 1;
pub const LOGOFF: u16 = 2;
pub const TREE: u16 = 3;
pub const CREATE: u16 = 5;
pub const CLOSE: u16 = 6;
pub const FLUSH: u16 = 7;
pub const READ: u16 = 8;
pub const WRITE: u16 = 9;
pub const CONTROL: u16 = 11;
pub const ECHO: u16 = 13;
pub const LIST: u16 = 14;
pub const QUERY: u16 = 16;
pub const SET: u16 = 17;

const PENDING: u32 = 0x103;

/// One request: its command, what comes behind the head, and how many bytes go along or come back.
#[derive(Clone)]
pub struct Ask {
    pub command: u16,
    pub body: Vec<u8>,
    pub bytes: usize,
}

impl Ask {
    pub fn new(command: u16, body: Writer) -> Self {
        Self { command, body: body.0, bytes: 0 }
    }
}

/// An answer that was looked at: nobody has changed it.
#[derive(Clone)]
pub struct Answer {
    frame: Rc<Vec<u8>>,
    from: usize,
    to: usize,
    pub status: u32,
}

impl Answer {
    /// With its head: places in it count from there.
    pub fn packet(&self) -> &[u8] {
        &self.frame[self.from..self.to]
    }

    /// Behind the head, from byte `n` on.
    pub fn body(&self, n: usize) -> Option<Reader<'_>> {
        at(self.packet(), HEAD + n)
    }
}

#[derive(Default)]
struct State {
    answers: Vec<Answer>,
    done: bool,
    lost: bool,
}

/// Requests that went out together, for whoever waits for the answers.
#[derive(Clone, Default)]
pub struct Call(Rc<RefCell<State>>);

/// The connection is gone, and with it the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lost;

impl Call {
    pub fn is_done(&self) -> bool {
        self.0.borrow().done
    }

    /// Once it is done: the answers in the order of the requests.
    pub fn take(&self) -> Result<Vec<Answer>, Lost> {
        let s = &mut *self.0.borrow_mut();
        if s.lost { Err(Lost) } else { Ok(mem::take(&mut s.answers)) }
    }

    pub async fn answers(&self) -> Result<Vec<Answer>, Lost> {
        poll_fn(|_| if self.is_done() { Poll::Ready(()) } else { Poll::Pending }).await;
        self.take()
    }

    fn end(&self, lost: bool) {
        let s = &mut *self.0.borrow_mut();
        (s.done, s.lost) = (true, lost);
    }

    fn is_wanted(&self) -> bool {
        Rc::strong_count(&self.0) > 1
    }
}

struct Asked {
    call: Call,
    asks: Vec<Ask>,
    /// Also if nobody waits for the answer.
    must: bool,
    since: u64,
}

struct Sent {
    call: Call,
    first: u64,
    commands: Vec<u16>,
    /// So many of them have an answer.
    done: usize,
    since: u64,
    slow: bool,
}

/// One on its way out.
struct Making {
    frame: Vec<u8>,
    /// Where each request begins and ends.
    parts: Vec<(usize, usize)>,
    part: usize,
    at: usize,
    mac: Option<Mac>,
    crypt: Option<Crypt>,
}

/// One that came.
struct Looking {
    frame: Vec<u8>,
    crypt: Option<Crypt>,
    /// It was encrypted: nobody else could have made it.
    sealed: bool,
    start: usize,
    end: usize,
    at: usize,
    mac: Option<Mac>,
    parts: Vec<(usize, usize)>,
}

#[derive(Default)]
pub struct Line {
    pub signing: Option<(Signing, Key)>,
    /// With the keys for what goes out and what comes in.
    pub cipher: Option<(Cipher, Key, Key)>,
    pub encrypts: bool,
    pub session: u64,
    pub tree: u32,
    /// The server counts bytes, too.
    pub large: bool,
    /// Of all packets, until the session is there.
    pub hash: Option<[u8; 64]>,
    /// What came last was no packet of SMB 2, but of the first version.
    pub old: bool,
    nonce: u64,
    next: u64,
    credits: u32,
    waiting: VecDeque<Asked>,
    sent: Vec<Sent>,
    making: Option<Making>,
    out: Vec<u8>,
    gone: usize,
    head: Vec<u8>,
    coming: Option<(Vec<u8>, usize)>,
    came: VecDeque<Vec<u8>>,
    looking: Option<Looking>,
    dead: Option<&'static str>,
    /// When the last answer came, and when something was asked last.
    pub heard: u64,
}

const NONSENSE: &str = "the server's answers make no sense";

impl Line {
    pub fn new() -> Self {
        // The first request is free.
        Self { credits: 1, ..Self::default() }
    }

    /// Why nothing more can come of it.
    pub fn dead(&self) -> Option<&'static str> {
        self.dead
    }

    /// Everybody who still waits hears of it.
    pub fn kill(&mut self, why: &'static str) {
        self.dead.get_or_insert(why);
        self.waiting.drain(..).for_each(|w| w.call.end(true));
        self.sent.drain(..).for_each(|s| s.call.end(true));
        (self.making, self.looking, self.coming) = (None, None, None);
        self.came.clear();
    }

    /// Something that came wasn't looked at yet.
    pub fn has_more(&self) -> bool {
        self.looking.is_some() || !self.came.is_empty()
    }

    pub fn is_idle(&self) -> bool {
        self.sent.is_empty() && self.waiting.is_empty() && self.making.is_none() && self.out.is_empty()
    }

    pub fn ask(&mut self, asks: Vec<Ask>, now: u64) -> Call {
        self.push(asks, false, now)
    }

    /// Nobody waits for an answer, but it has to go out.
    pub fn post(&mut self, ask: Ask, now: u64) {
        self.push(Vec::from([ask]), true, now);
    }

    fn push(&mut self, asks: Vec<Ask>, must: bool, now: u64) -> Call {
        let call = Call::default();
        if self.dead.is_some() {
            call.end(true);
        } else {
            self.waiting.push_back(Asked { call: call.clone(), asks, must, since: now });
        }
        call
    }

    /// What came from the network; how much of it was taken. The rest waits there while there is enough to look at.
    pub fn feed(&mut self, bytes: &[u8]) -> usize {
        let mut used = 0;
        while used < bytes.len() && self.dead.is_none() && self.came.len() < 4 {
            let rest = &bytes[used..];
            let Some((frame, len)) = &mut self.coming else {
                let n = rest.len().min(LENGTH - self.head.len());
                self.head.extend_from_slice(&rest[..n]);
                used += n;
                if let [kind, a, b, c] = self.head[..] {
                    let len = u32::from_be_bytes([0, a, b, c]) as usize;
                    self.head.clear();
                    if kind != 0 || !(HEAD..=LONGEST).contains(&len) {
                        // The first version's answers are shorter.
                        self.kill(NONSENSE);
                        break;
                    }
                    self.coming = Some((Vec::with_capacity(len), len));
                }
                continue;
            };
            let n = rest.len().min(*len - frame.len());
            frame.extend_from_slice(&rest[..n]);
            used += n;
            if frame.len() == *len {
                let frame = mem::take(frame);
                self.coming = None;
                self.came.push_back(frame);
            }
        }
        used
    }

    /// For the network.
    pub fn output(&self) -> &[u8] {
        &self.out[self.gone..]
    }

    pub fn sent(&mut self, n: usize) {
        self.gone += n;
        if self.gone == self.out.len() {
            (self.out, self.gone) = (Vec::new(), 0);
        }
    }

    /// Goes on with what came and what is to go out, for `most` bytes or so. False: there is nothing more to do now.
    pub fn work(&mut self, most: usize, now: u64) -> bool {
        if self.dead.is_some() {
            return false;
        }
        if self.looking.is_some() || !self.came.is_empty() {
            if self.look(most, now).is_none() {
                self.kill(if self.old { "the server only speaks the first version of SMB, which isn't safe" } else { NONSENSE });
            }
            return true;
        }
        if self.making.is_none() {
            self.begin(now);
        }
        let Some(mut m) = self.making.take() else { return false };
        if self.make(&mut m, most) {
            if self.out.is_empty() {
                self.out = m.frame;
            } else {
                self.out.extend_from_slice(&m.frame);
            }
        } else {
            self.making = Some(m);
        }
        true
    }

    /// Whoever is silent for too long is gone.
    pub fn watch(&mut self, now: u64) {
        let late = |since: u64, slow: bool| now > since + if slow { LONG_US } else { PATIENCE_US };
        // A slow network that still brings something isn't silence, but has an end, too.
        let brings = now < self.heard + PATIENCE_US;
        if self.sent.iter().any(|s| late(s.since, s.slow || brings)) || self.waiting.iter().any(|w| late(w.since, brings)) {
            self.kill("the server doesn't answer any more");
        }
    }

    fn cost(&self, ask: &Ask) -> u32 {
        if self.large { ask.bytes.div_ceil(UNIT).max(1) as u32 } else { 1 }
    }

    /// The next request, if it may go.
    fn begin(&mut self, now: u64) {
        self.waiting.retain(|w| w.must || w.call.is_wanted());
        if self.out.len() - self.gone >= OUT {
            return;
        }
        let Some(asked) = self.waiting.front() else { return };
        let cost: u32 = asked.asks.iter().map(|a| self.cost(a)).sum();
        if cost > self.credits {
            return;
        }
        let Some(Asked { call, asks, .. }) = self.waiting.pop_front() else { return };
        self.credits -= cost;
        let mut outer = Vec::new();
        if let Some((cipher, ..)) = self.cipher.filter(|_| self.encrypts) {
            // Never the same twice with one key.
            self.nonce += 1;
            let mut nonce = self.nonce.to_le_bytes().to_vec();
            nonce.resize(16, 0);
            debug_assert!(cipher.nonce() < 16);
            outer = nonce;
        }
        let mut w = Writer::default().zeros(LENGTH + if outer.is_empty() { 0 } else { OUTER });
        let start = w.0.len();
        let (first, count) = (self.next, asks.len());
        let (mut parts, mut commands) = (Vec::new(), Vec::new());
        for (i, ask) in asks.into_iter().enumerate() {
            let (cost, from) = (self.cost(&ask), w.0.len());
            let signs = self.signing.is_some() && outer.is_empty();
            let flags = if signs { SIGNED } else { 0 } | if i > 0 { RELATED } else { 0 };
            let wants = cost + CREDITS.saturating_sub(self.credits + cost);
            w = w.bytes(b"\xFESMB").u16(HEAD as u16).u16(if self.large { cost as u16 } else { 0 }).u32(0).u16(ask.command).u16(wants as u16).u32(flags).u32(0);
            w = w.u64(self.next).u32(0).u32(self.tree).u64(self.session).zeros(16).bytes(&ask.body);
            self.next += cost as u64;
            if i + 1 < count {
                w = Self::padded(w, start);
                let len = (w.0.len() - from) as u32;
                w.0[from + 20..from + 24].copy_from_slice(&len.to_le_bytes());
            }
            parts.push((from, w.0.len()));
            commands.push(ask.command);
        }
        let mut frame = w.0;
        let len = frame.len() - LENGTH;
        frame[..LENGTH].copy_from_slice(&(len as u32).to_be_bytes());
        let mut crypt = None;
        if let (Some((cipher, key, _)), false) = (self.cipher, outer.is_empty()) {
            let inner = (frame.len() - start) as u32;
            let head = Writer::default().bytes(&outer).u32(inner).u16(0).u16(1).u64(self.session).0;
            frame[LENGTH..LENGTH + 4].copy_from_slice(b"\xFDSMB");
            frame[LENGTH + 20..start].copy_from_slice(&head);
            crypt = Some(Crypt::new(cipher, &key, &outer[..cipher.nonce()], &head, inner as usize));
        }
        if let Some(hash) = &mut self.hash {
            chain(hash, &frame[start..]);
        }
        self.sent.push(Sent { call, first, commands, done: 0, since: now, slow: false });
        self.making = Some(Making { frame, parts, part: 0, at: start, mac: None, crypt });
    }

    /// Requests that go together begin at multiples of 8.
    fn padded(w: Writer, start: usize) -> Writer {
        let len = w.0.len() - start;
        w.zeros(len.next_multiple_of(8) - len)
    }

    /// True: it is whole.
    fn make(&mut self, m: &mut Making, most: usize) -> bool {
        let most = most.next_multiple_of(BLOCK);
        if let Some(crypt) = &mut m.crypt {
            let end = (m.at + most).min(m.frame.len());
            crypt.encrypt(&mut m.frame[m.at..end]);
            m.at = end;
            if end < m.frame.len() {
                return false;
            }
            if let Some(crypt) = m.crypt.take() {
                m.frame[LENGTH + 4..LENGTH + 20].copy_from_slice(&crypt.tag());
            }
            return true;
        }
        let Some((how, key)) = &self.signing else { return true };
        let Some(&(from, to)) = m.parts.get(m.part) else { return true };
        let end = (m.at + most).min(to);
        let mac = m.mac.get_or_insert_with(|| Mac::new(*how, key));
        mac.add(&m.frame[m.at..end]);
        m.at = end;
        if end == to
            && let Some(mac) = m.mac.take()
        {
            m.frame[from + 48..from + HEAD].copy_from_slice(&mac.end());
            m.part += 1;
        }
        m.part == m.parts.len()
    }

    /// Goes on with what came. `None`: no server says that.
    fn look(&mut self, most: usize, now: u64) -> Option<()> {
        let most = most.next_multiple_of(BLOCK);
        if self.looking.is_none() {
            let frame = self.came.pop_front()?;
            let mut l = Looking { crypt: None, sealed: false, start: 0, end: 0, at: 0, mac: None, parts: Vec::new(), frame };
            if l.frame.starts_with(b"\xFDSMB") {
                let (cipher, _, key) = self.cipher?;
                let mut r = at(&l.frame, 20)?;
                let (nonce, len) = (r.bytes(16)?, r.u32()? as usize);
                if len < HEAD || l.frame.len() != OUTER + len {
                    return None;
                }
                l.crypt = Some(Crypt::new(cipher, &key, &nonce[..cipher.nonce()], &l.frame[20..OUTER], len));
                (l.sealed, l.start, l.end, l.at) = (true, OUTER, OUTER, OUTER);
            } else if self.encrypts {
                return None;
            }
            self.looking = Some(l);
        }
        let mut l = self.looking.take()?;
        if let Some(crypt) = &mut l.crypt {
            let end = (l.at + most).min(l.frame.len());
            crypt.decrypt(&mut l.frame[l.at..end]);
            l.at = end;
            if end == l.frame.len() {
                let tag = l.crypt.take()?.tag();
                if !same(&tag, l.frame.get(4..20)?) {
                    return None;
                }
                l.at = l.start;
            }
            self.looking = Some(l);
            return Some(());
        }
        if l.at == l.end {
            // The next answer in it.
            let head = l.frame.get(l.start..l.start.checked_add(HEAD)?)?;
            if !head.starts_with(b"\xFESMB") {
                self.old = head.starts_with(b"\xFFSMB");
                return None;
            }
            let word = |n: usize| Some(u32::from_le_bytes(head.get(n..n + 4)?.try_into().ok()?));
            let (status, flags, next) = (word(8)?, word(16)?, word(20)? as usize);
            l.end = match next {
                0 => l.frame.len(),
                n if n >= HEAD && n.is_multiple_of(8) && n < l.frame.len() - l.start => l.start + n,
                _ => return None,
            };
            // Nobody signs that it takes longer, or what nobody has asked for.
            let is_only_news = status == PENDING && flags & ASYNC != 0 || head[24..32] == [0xFF; 8];
            l.at = l.end;
            if let Some((how, key)) = self.signing.as_ref().filter(|_| !l.sealed && !is_only_news) {
                if flags & SIGNED == 0 {
                    self.kill("the server's answers aren't signed");
                    return Some(());
                }
                let mut mac = Mac::new(*how, key);
                mac.add(&head[..48]);
                mac.add(&[0; 16]);
                (l.mac, l.at) = (Some(mac), l.start + HEAD);
            }
        }
        if let Some(mac) = &mut l.mac {
            let end = (l.at + most).min(l.end);
            mac.add(&l.frame[l.at..end]);
            l.at = end;
        }
        if l.at == l.end {
            if let Some(mac) = l.mac.take()
                && !same(&mac.end(), &l.frame[l.start + 48..l.start + HEAD])
            {
                self.kill("somebody has changed an answer of the server, or it has another password");
                return Some(());
            }
            l.parts.push((l.start, l.end));
            if l.end == l.frame.len() {
                let (frame, sealed) = (Rc::new(l.frame), l.sealed);
                return l.parts.into_iter().try_for_each(|(from, to)| self.dispatch(&frame, from, to, sealed, now));
            }
            l.start = l.end;
        }
        self.looking = Some(l);
        Some(())
    }

    fn dispatch(&mut self, frame: &Rc<Vec<u8>>, from: usize, to: usize, sealed: bool, now: u64) -> Option<()> {
        let mut r = at(&frame[from..to], 8)?;
        let (status, command, credits, flags, _, id) = (r.u32()?, r.u16()?, r.u16()?, r.u32()?, r.u32()?, r.u64()?);
        if flags & RESPONSE == 0 {
            return None;
        }
        if id == u64::MAX {
            return Some(());
        }
        self.credits = (self.credits + credits as u32).min(1 << 16);
        let i = self.sent.iter().position(|s| (s.first..s.first + s.commands.len() as u64).contains(&id))?;
        let s = &mut self.sent[i];
        if status == PENDING && flags & ASYNC != 0 {
            s.slow = true;
            return Some(());
        }
        // Each of them once, in their order.
        if s.first + s.done as u64 != id || s.commands[s.done] != command {
            return None;
        }
        if let Some(hash) = &mut self.hash
            && !(command == SETUP && status == 0)
        {
            chain(hash, &frame[from..to]);
        }
        debug_assert!(!sealed || self.cipher.is_some());
        self.heard = now;
        s.done += 1;
        let answer = Answer { frame: frame.clone(), from, to, status };
        s.call.0.borrow_mut().answers.push(answer.clone());
        if s.done == s.commands.len() {
            let s = self.sent.swap_remove(i);
            // Whoever opened it is gone.
            if s.commands[..] == [CREATE] && status == 0 && !s.call.is_wanted()
                && let Some(id) = crate::msg::opened(&answer).map(|o| o.id)
            {
                self.post(crate::msg::close(&id), now);
            }
            s.call.end(false);
        }
        Some(())
    }
}

/// Whether this answer has the right signature, for the one that ends the login: only then the key is known.
pub fn is_signed(answer: &Answer, how: Signing, key: &Key) -> bool {
    let p = answer.packet();
    let mut mac = Mac::new(how, key);
    mac.add(&p[..48]);
    mac.add(&[0; 16]);
    mac.add(&p[HEAD..]);
    p[16] & SIGNED as u8 != 0 && same(&mac.end(), &p[48..HEAD])
}
