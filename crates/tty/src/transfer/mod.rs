//! Files over the line of a terminal: ZMODEM, XMODEM, YMODEM, and Punter for the C64. Bytes and the time come in, bytes and `News` come out;
//! whoever uses it reads and writes the files, and may take as long as it likes for that.
//!
//! In every round: `feed` what came, or `turn` if nothing did; send what `out` gives; do what `news` says.

mod punter;
mod sums;
mod xmodem;
mod zmodem;

use alloc::{boxed::Box, collections::VecDeque, vec::Vec};
pub use zmodem::{Call, Ear};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Zmodem,
    Ymodem,
    /// One file without a name; what is received is filled up to whole blocks.
    Xmodem,
    /// With blocks of 1024 bytes when sending.
    Xmodem1k,
    /// One file without a name.
    Punter,
}

/// What Punter tells of a file instead of its name.
pub const PROGRAM: u8 = 1;
pub const SEQUENTIAL: u8 = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct File {
    /// As the other side wrote it, maybe with folders: not to be trusted. Empty if the protocol has none.
    pub name: Vec<u8>,
    pub size: Option<u64>,
    /// Only with Punter: `PROGRAM` or `SEQUENTIAL`.
    pub kind: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The other side gave up.
    Cancelled,
    /// Nothing is heard of it any more.
    Silent,
    /// Too many errors, or something that makes no sense.
    Broken,
    /// A file to send was shorter than said.
    Short,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Receiving: here is a file. It waits for `take` or `skip`.
    File(File),
    /// The next bytes of it.
    Data(Vec<u8>),
    /// All of it is here.
    End,
    /// Sending: `give` it these bytes of this file, from `at` on, exactly `size` of them.
    Want { file: usize, at: u64, size: usize },
    /// The other side has all of this file, or doesn't want it.
    Sent(usize),
    Skipped(usize),
    /// The last ones.
    Done,
    Failed(Why),
}

pub struct Transfer {
    talk: Box<dyn Talk>,
    line: Line,
}

/// One side of a protocol.
trait Talk {
    fn start(&mut self, line: &mut Line);
    fn byte(&mut self, b: u8, line: &mut Line);
    /// No more bytes for now.
    fn pause(&mut self, _line: &mut Line) {}
    /// The time of `Line::wait` is over.
    fn late(&mut self, line: &mut Line);
    /// Everything has gone out: the next bytes may be asked for.
    fn drained(&mut self, _line: &mut Line) {}
    fn take(&mut self, _at: u64, _line: &mut Line) -> u64 {
        0
    }
    fn skip(&mut self, line: &mut Line) {
        // Most can't.
        line.cancel(&[CAN; 5]);
    }
    fn give(&mut self, _at: u64, _bytes: &[u8], _line: &mut Line) {}
    fn cancel(&self) -> &'static [u8] {
        &[CAN, CAN, CAN, CAN, CAN, CAN, CAN, CAN, 8, 8, 8, 8, 8, 8, 8, 8]
    }
}

const CAN: u8 = 0x18;

#[derive(Default)]
struct Line {
    out: Vec<u8>,
    news: VecDeque<News>,
    now: u64,
    until: Option<u64>,
    tries: u32,
    over: bool,
}

impl Line {
    fn say(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    fn wait(&mut self, ms: u64) {
        self.until = Some(self.now + ms);
    }

    /// The other side says things that make sense.
    fn well(&mut self) {
        self.tries = 0;
    }

    /// Once more, or it was once too often.
    fn again(&mut self, most: u32, why: Why) -> bool {
        self.tries += 1;
        if self.tries > most {
            self.fail(why);
        }
        !self.over
    }

    fn tell(&mut self, news: News) {
        self.news.push_back(news);
    }

    fn done(&mut self) {
        self.end(News::Done);
    }

    fn fail(&mut self, why: Why) {
        self.end(News::Failed(why));
    }

    fn cancel(&mut self, bytes: &[u8]) {
        self.say(bytes);
        self.fail(Why::Cancelled);
    }

    fn end(&mut self, news: News) {
        if !self.over {
            self.tell(news);
        }
        (self.over, self.until) = (true, None);
    }
}

impl Transfer {
    /// Times are in milliseconds, from anywhere on.
    pub fn receive(how: Protocol, now: u64) -> Self {
        Self::new(
            match how {
                Protocol::Zmodem => Box::new(zmodem::Receiver::default()),
                Protocol::Ymodem => Box::new(xmodem::Receiver::new(true)),
                Protocol::Xmodem | Protocol::Xmodem1k => Box::new(xmodem::Receiver::new(false)),
                Protocol::Punter => Box::new(punter::Receiver::default()),
            },
            now,
        )
    }

    /// Files with their names and sizes. Of a protocol without names only the first one goes.
    pub fn send(how: Protocol, files: Vec<File>, now: u64) -> Self {
        Self::new(
            match how {
                Protocol::Zmodem => Box::new(zmodem::Sender::new(files)),
                Protocol::Ymodem => Box::new(xmodem::Sender::new(files, true, true)),
                Protocol::Xmodem => Box::new(xmodem::Sender::new(files, false, false)),
                Protocol::Xmodem1k => Box::new(xmodem::Sender::new(files, false, true)),
                Protocol::Punter => Box::new(punter::Sender::new(files)),
            },
            now,
        )
    }

    fn new(mut talk: Box<dyn Talk>, now: u64) -> Self {
        let mut line = Line { now, ..Line::default() };
        talk.start(&mut line);
        Self { talk, line }
    }

    /// How many of the bytes belonged to it: after the end the rest is for the terminal again.
    pub fn feed(&mut self, bytes: &[u8], now: u64) -> usize {
        self.line.now = now;
        for (i, b) in bytes.iter().enumerate() {
            if self.line.over {
                return i;
            }
            self.talk.byte(*b, &mut self.line);
        }
        if !self.line.over {
            self.talk.pause(&mut self.line);
        }
        bytes.len()
    }

    /// Only to be called when there is nothing to feed.
    pub fn turn(&mut self, now: u64) {
        self.line.now = now;
        if self.line.until.is_some_and(|u| now >= u) {
            self.line.until = None;
            self.talk.late(&mut self.line);
        }
    }

    /// For the other side. To be asked again only when all of the last ones are on their way.
    pub fn out(&mut self) -> Vec<u8> {
        if self.line.out.is_empty() && !self.line.over {
            self.talk.drained(&mut self.line);
        }
        core::mem::take(&mut self.line.out)
    }

    pub fn news(&mut self) -> Option<News> {
        self.line.news.pop_front()
    }

    /// The file is wanted, from this byte on. Tells from where it really comes: only ZMODEM can begin in the middle.
    pub fn take(&mut self, at: u64, now: u64) -> u64 {
        self.line.now = now;
        self.talk.take(at, &mut self.line)
    }

    /// The file isn't wanted. Only ZMODEM goes on after that.
    pub fn skip(&mut self, now: u64) {
        self.line.now = now;
        self.talk.skip(&mut self.line);
    }

    /// Fewer bytes than were asked for: the transfer fails.
    pub fn give(&mut self, at: u64, bytes: &[u8], now: u64) {
        self.line.now = now;
        if !self.line.over {
            self.talk.give(at, bytes, &mut self.line);
        }
    }

    /// Tells the other side, too: `out` has it.
    pub fn cancel(&mut self) {
        if !self.line.over {
            let bytes = self.talk.cancel();
            self.line.cancel(bytes);
        }
    }

    pub fn is_over(&self) -> bool {
        self.line.over
    }
}

/// `name`, 0, and the size: how YMODEM and ZMODEM tell of a file.
fn read_file(block: &[u8]) -> File {
    let mut parts = block.splitn(2, |b| *b == 0);
    let name = parts.next().unwrap_or_default().to_vec();
    let digits = parts.next().unwrap_or_default().iter().take_while(|b| b.is_ascii_digit());
    let size = digits.fold(None, |n: Option<u64>, d| Some(n.unwrap_or(0).saturating_mul(10).saturating_add((d - b'0') as u64)));
    File { name, size, kind: None }
}
