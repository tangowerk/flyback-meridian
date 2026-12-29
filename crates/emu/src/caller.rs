//! HTTP for apps, over the calls of `Wish`: some requests at a time, each with a limit for bytes and time. Nothing here waits: the app asks
//! [`Caller::wants`] after every picture, hands on what it was told, and looks what has come.

use alloc::{format, string::{String, ToString}, vec::Vec};

use luneo_beam_web::{Head, Reader, Url};

use crate::{Calling, PIECE, Told, Wish};

/// Without a word from the other side it is given up.
const SILENT_MS: u32 = 20_000;
/// So often an answer may lead to another address.
const FOLLOWS: u8 = 5;
/// Who asks: some of the servers want to know.
const NAME: &str = concat!("luneo-beam/", env!("CARGO_PKG_VERSION"), " (github.com/tangowerk/luneo-beam)");

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Until a person has said whether this app may use the network.
    Asks,
    Working,
    /// All of it is there.
    Done,
    /// In words for a person.
    Failed(String),
}

enum Step {
    /// To be called.
    New,
    Calls,
    /// The rest of the request that has still to be sent.
    Says(u32, Vec<u8>),
    Hears(u32),
    Over,
}

/// One request and its answer.
pub struct Get {
    url: Url,
    /// Lines for the head of the request.
    more: &'static str,
    /// Most bytes of the body that lie here.
    limit: usize,
    /// The body is taken away while it comes, and more than the limit only waits.
    stream: bool,
    step: Step,
    reader: Reader,
    pub body: Vec<u8>,
    pub state: State,
    follows: u8,
    silent: u32,
    /// Before more is said: whether the line is open.
    look: bool,
}

impl Get {
    fn new(url: Url, more: &'static str, limit: usize, stream: bool) -> Self {
        let mut get = Self { url, more, limit, stream, step: Step::New, reader: Reader::default(), body: Vec::new(), state: State::Working, follows: 0, silent: 0, look: true };
        get.check();
        get
    }

    fn check(&mut self) {
        if self.url.secure {
            self.fail("only plain http can be reached, this is https");
        }
    }

    /// Once the answer has begun.
    pub fn head(&self) -> Option<&Head> {
        self.reader.head.as_ref()
    }

    fn fail(&mut self, why: impl ToString) {
        (self.state, self.step) = (State::Failed(why.to_string()), Step::Over);
    }

    fn call(&self) -> Option<u32> {
        if let Step::Says(call, _) | Step::Hears(call) = self.step { Some(call) } else { None }
    }

    fn is_full(&self) -> bool {
        self.stream && self.body.len() + PIECE > self.limit
    }

    fn wants(&mut self) -> Option<Wish> {
        match &mut self.step {
            Step::New => {
                self.step = Step::Calls;
                Some(Wish::Call { host: self.url.host.clone(), port: self.url.port })
            }
            Step::Says(call, data) if !self.look => Some(Wish::Say { call: *call, data: data[..data.len().min(PIECE)].to_vec() }),
            Step::Says(call, _) => Some(Wish::Take { call: *call, len: 0 }),
            Step::Hears(call) if !self.stream || self.body.len() + PIECE <= self.limit => Some(Wish::Take { call: *call, len: PIECE }),
            _ => None,
        }
    }

    /// The call that is to be ended.
    fn told(&mut self, told: &Told) -> Option<u32> {
        let call = self.call();
        match told {
            Told::Call(call) => {
                let request = format!("GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {NAME}\r\nAccept: */*\r\nConnection: close\r\n{}\r\n", self.url.path, self.url.place(), self.more);
                (self.step, self.look) = (Step::Says(*call, request.into_bytes()), true);
            }
            Told::Said(n) => {
                if let Step::Says(call, data) = &mut self.step {
                    data.drain(..(*n).min(data.len()));
                    if data.is_empty() {
                        self.step = Step::Hears(*call);
                    } else {
                        // Not all of it had room, or the line is gone.
                        self.look = true;
                    }
                }
            }
            Told::Taken(data, calling) => {
                if !data.is_empty() {
                    self.silent = 0;
                    if let Err(why) = self.reader.feed(data, &mut self.body) {
                        self.fail(why);
                        return call;
                    }
                }
                match calling {
                    Calling::Asks => (self.state, self.silent) = (State::Asks, 0),
                    Calling::Opening => self.state = State::Working,
                    Calling::Open => (self.state, self.look) = (State::Working, false),
                    Calling::Ended | Calling::Failed(_) if self.reader.end() && self.head().is_some() => self.finish(),
                    Calling::Ended => self.fail("the server hung up"),
                    Calling::Failed(why) => self.fail(why),
                }
                if self.head().is_some_and(|h| matches!(h.status, 301 | 302 | 303 | 307 | 308)) {
                    self.follow();
                    return call;
                }
                if self.reader.is_done() {
                    self.finish();
                }
                if !self.stream && self.body.len() > self.limit {
                    self.fail("the answer is too long");
                }
                if matches!(self.step, Step::Over) {
                    return call;
                }
            }
            Told::Failed(why) => {
                self.fail(why);
                return call;
            }
            _ => {}
        }
        None
    }

    fn finish(&mut self) {
        self.step = Step::Over;
        self.state = match self.head().map_or(0, |h| h.status) {
            200..=299 => State::Done,
            404 | 410 => State::Failed("the server doesn't have it any more".to_string()),
            429 => State::Failed("the server has too much to do".to_string()),
            status => State::Failed(format!("the server says no ({status})")),
        };
    }

    fn follow(&mut self) {
        self.follows += 1;
        let to = self.head().and_then(|h| h.get("location")).ok_or("the server leads nowhere").and_then(|to| self.url.follow(to));
        match to {
            Ok(url) if self.follows <= FOLLOWS => {
                (self.url, self.step, self.reader, self.state) = (url, Step::New, Reader::default(), State::Working);
                self.body.clear();
                self.check();
            }
            Ok(_) => self.fail("the server leads in circles"),
            Err(why) => self.fail(why),
        }
    }

    /// The call that is to be ended.
    fn pass(&mut self, ms: u32) -> Option<u32> {
        // Whoever has enough doesn't listen.
        if matches!(self.step, Step::Over) || self.state == State::Asks || self.is_full() {
            return None;
        }
        self.silent += ms;
        let call = self.call();
        if self.silent > SILENT_MS {
            self.fail("no answer");
            return call;
        }
        None
    }
}

/// `N` requests at a time, each in a place of its own.
pub struct Caller<const N: usize> {
    gets: [Option<Get>; N],
    /// A number for each, so that an answer for one that is gone isn't taken by the next.
    numbers: [u32; N],
    last: u32,
    /// Whose wish is on its way.
    asked: Option<(usize, u32)>,
    /// Calls that nobody needs any more.
    ends: Vec<u32>,
    turn: usize,
}

impl<const N: usize> Default for Caller<N> {
    fn default() -> Self {
        Self { gets: [const { None }; N], numbers: [0; N], last: 0, asked: None, ends: Vec::new(), turn: 0 }
    }
}

impl<const N: usize> Caller<N> {
    /// In place of what was there. At most `limit` bytes; `more`: whole lines for the head.
    pub fn get(&mut self, place: usize, url: Url, more: &'static str, limit: usize) {
        self.put(place, Get::new(url, more, limit, false));
    }

    /// One that has no end: whoever takes from `body` gets more.
    pub fn stream(&mut self, place: usize, url: Url, more: &'static str, limit: usize) {
        self.put(place, Get::new(url, more, limit, true));
    }

    fn put(&mut self, place: usize, get: Get) {
        self.stop(place);
        self.last += 1;
        (self.gets[place], self.numbers[place]) = (Some(get), self.last);
    }

    pub fn stop(&mut self, place: usize) {
        self.ends.extend(self.gets[place].take().and_then(|g| g.call()));
    }

    pub fn at(&mut self, place: usize) -> Option<&mut Get> {
        self.gets[place].as_mut()
    }

    /// Takes one that is over.
    pub fn take(&mut self, place: usize) -> Option<Get> {
        self.gets[place].take_if(|g| matches!(g.step, Step::Over))
    }

    pub fn wants(&mut self) -> Option<Wish> {
        if self.asked.is_some() {
            return None;
        }
        if let Some(call) = self.ends.pop() {
            return Some(Wish::HangUp(call));
        }
        for i in 0..N {
            let place = (self.turn + i) % N;
            if let Some(wish) = self.gets[place].as_mut().and_then(Get::wants) {
                (self.asked, self.turn) = (Some((place, self.numbers[place])), place + 1);
                return Some(wish);
            }
        }
        None
    }

    /// Only for answers to wishes from here.
    pub fn told(&mut self, told: &Told) {
        let Some((place, number)) = self.asked.take() else { return };
        match self.gets[place].as_mut().filter(|_| self.numbers[place] == number) {
            Some(get) => self.ends.extend(get.told(told)),
            None => {
                // It was given up while it was called.
                if let Told::Call(call) = told {
                    self.ends.push(*call);
                }
            }
        }
    }

    /// Time goes by.
    pub fn pass(&mut self, ms: u32) {
        for get in self.gets.iter_mut().flatten() {
            self.ends.extend(get.pass(ms));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// The other side of the wishes: says these pieces, then hangs up.
    fn talk(pieces: &[&[u8]], limit: usize, stream: bool) -> (Caller<1>, Vec<String>, Vec<u32>) {
        let mut c = Caller::<1>::default();
        let url = Url::parse("http://a.example/x").unwrap();
        if stream { c.stream(0, url, "", limit) } else { c.get(0, url, "X: y\r\n", limit) }
        let (mut hosts, mut ended, mut call, mut heard, mut pieces, mut looks) = (vec![], vec![], 0, Vec::new(), pieces.iter(), 0);
        for _ in 0..1000 {
            c.pass(20);
            let told = match c.wants() {
                Some(Wish::Call { host, port }) => {
                    hosts.push(format!("{host}:{port}"));
                    (call, looks) = (call + 1, 0);
                    Told::Call(call)
                }
                Some(Wish::Say { call: n, data }) => {
                    assert_eq!(n, call);
                    // Not before it is open, and never all at once.
                    let some = if looks < 3 { 0 } else { data.len().min(50) };
                    heard.extend_from_slice(&data[..some]);
                    Told::Said(some)
                }
                Some(Wish::Take { len: 0, .. }) => {
                    looks += 1;
                    Told::Taken(vec![], [Calling::Asks, Calling::Opening, Calling::Open][looks.min(3) - 1].clone())
                }
                Some(Wish::Take { call: n, .. }) => {
                    assert!(n == call && heard.ends_with(b"\r\n\r\n") && heard.starts_with(b"GET /"));
                    pieces.next().map_or(Told::Taken(vec![], Calling::Ended), |p| Told::Taken(p.to_vec(), Calling::Open))
                }
                Some(Wish::HangUp(n)) => {
                    ended.push(n);
                    heard.clear();
                    Told::HungUp
                }
                Some(other) => panic!("{other:?}"),
                None => continue,
            };
            c.told(&told);
        }
        (c, hosts, ended)
    }

    #[test]
    fn a_page() {
        let (mut c, _, ended) = talk(&[b"HTTP/1.1 200 OK\r\nContent-", b"Length: 5\r\n\r\nhel", b"lo"], 100, false);
        let get = c.take(0).unwrap();
        assert_eq!((get.state, &get.body[..], ended), (State::Done, &b"hello"[..], vec![1]));
        assert!(c.take(0).is_none() && c.wants().is_none());
    }

    #[test]
    fn what_goes_wrong_is_said() {
        for (pieces, why) in [
            (&[&b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhel"[..]][..], "the server hung up"), (&[b"HTTP/1.1 500 x\r\n\r\n"], "the server says no (500)"), (&[b"nonsense"], "the server sends rubbish"), (&[], "the server hung up"),
            (&[b"HTTP/1.1 200 OK\r\n\r\n", &[7; 101]], "the answer is too long"), (&[b"HTTP/1.1 302 x\r\nLocation: https://a.example/\r\n\r\n"], "only plain http can be reached, this is https"), (&[b"HTTP/1.1 302 x\r\n\r\n"], "the server leads nowhere"),
            (&[&b"HTTP/1.1 302 x\r\nLocation: /x\r\n\r\n"[..]; 20], "the server leads in circles"),
        ] {
            let (mut c, hosts, ended) = talk(pieces, 100, false);
            assert_eq!((c.at(0).unwrap().state.clone(), ended.len()), (State::Failed(why.into()), hosts.len()), "{why}");
        }
    }

    #[test]
    fn another_address() {
        let (mut c, hosts, ended) = talk(&[b"HTTP/1.1 301 x\r\nLocation: http://b.example:8000/y\r\n\r\nx", b"HTTP/1.1 200 OK\r\n\r\nz"], 100, false);
        assert_eq!((c.take(0).unwrap().body, hosts, ended), (b"z".to_vec(), vec!["a.example:80".into(), "b.example:8000".into()], vec![1, 2]));
    }

    #[test]
    fn a_stream_waits_when_it_is_full() {
        let piece = [1; PIECE];
        let (mut c, _, ended) = talk(&[b"HTTP/1.1 200 OK\r\n\r\n", &piece, &piece, &piece, &piece], 2 * PIECE, true);
        let get = c.at(0).unwrap();
        assert_eq!((get.body.len(), &get.state, ended.len()), (2 * PIECE, &State::Working, 0));
        get.body.clear();
        assert!(matches!(c.wants(), Some(Wish::Take { len: PIECE, .. })));
        // Given up while it is asked: what comes is for nobody, and the call ends.
        c.stop(0);
        c.told(&Told::Taken(vec![1], Calling::Open));
        assert_eq!((c.wants(), c.wants()), (Some(Wish::HangUp(1)), None));
        c.get(0, Url::parse("a.example").unwrap(), "", 10);
        c.wants();
        c.get(0, Url::parse("b.example").unwrap(), "", 10);
        c.told(&Told::Call(9));
        assert_eq!(c.wants(), Some(Wish::HangUp(9)));
    }

    #[test]
    fn silence_has_an_end() {
        let mut c = Caller::<1>::default();
        c.get(0, Url::parse("a.example").unwrap(), "", 10);
        c.wants();
        c.told(&Told::Call(1));
        c.wants();
        c.told(&Told::Taken(vec![], Calling::Asks));
        // A person may take their time.
        (0..100_000).for_each(|_| c.pass(20));
        assert_eq!(c.at(0).unwrap().state, State::Asks);
        c.wants();
        c.told(&Told::Taken(vec![], Calling::Opening));
        (0..2000).for_each(|_| c.pass(20));
        assert_eq!((c.at(0).unwrap().state.clone(), c.wants()), (State::Failed("no answer".into()), Some(Wish::HangUp(1))));
    }
}
