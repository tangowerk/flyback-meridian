//! ZMODEM: headers with a place in the file, and data that flows until somebody objects.

use super::{CAN, File, Line, News, Talk, Why, read_file, sums::{crc16, crc32}};
use alloc::{format, vec::Vec};

const PAD: u8 = b'*';
const ZDLE: u8 = CAN;
const LONGEST: usize = 8192;
const PIECE: usize = 1024;
/// Asked for at once.
const MUCH: usize = 8 * PIECE;
const LATE: u64 = 10_000;
const TRIES: u32 = 10;

// Headers.
const RQINIT: u8 = 0;
const RINIT: u8 = 1;
const SINIT: u8 = 2;
const ACK: u8 = 3;
const FILE: u8 = 4;
const SKIP: u8 = 5;
const NAK: u8 = 6;
const ABORT: u8 = 7;
const FIN: u8 = 8;
const RPOS: u8 = 9;
const DATA: u8 = 10;
const EOF: u8 = 11;
const FERR: u8 = 12;
const CHALLENGE: u8 = 14;
const FREECNT: u8 = 17;

// Ends of a piece of data.
const LAST: u8 = b'h';
const GOES_ON: u8 = b'i';
const GOES_ON_ACK: u8 = b'j';
const LAST_ACK: u8 = b'k';

// What a receiver can.
const DUPLEX: u8 = 1;
const OVERLAPS: u8 = 2;
const CRC32: u8 = 32;
const ESCAPES: u8 = 64;

/// What the other side is about to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// It sends files.
    Sends,
    /// It waits for some.
    Waits,
}

/// Hears in the text of a terminal when the other side starts ZMODEM.
#[derive(Default)]
pub struct Ear(usize);

impl Ear {
    /// Also how many bytes there were up to it: those after it are for the `Transfer`.
    pub fn hear(&mut self, bytes: &[u8]) -> Option<(usize, Call)> {
        const SIGN: &[u8] = b"**\x18B0";
        for (i, b) in bytes.iter().enumerate() {
            match *b {
                b'0' | b'1' if self.0 == SIGN.len() => {
                    self.0 = 0;
                    return Some((i + 1, if *b == b'0' { Call::Sends } else { Call::Waits }));
                }
                b if SIGN.get(self.0) == Some(&b) => self.0 += 1,
                PAD => self.0 = if self.0 == 2 { 2 } else { 1 },
                _ => self.0 = 0,
            }
        }
        None
    }
}

enum Got {
    Header(u8, [u8; 4]),
    Data(Vec<u8>, u8),
    /// Something with a wrong sum.
    Bad,
    Cancel,
}

#[derive(Default)]
enum At {
    #[default]
    Text,
    Pad,
    Kind,
    Hex(Vec<u8>),
    /// A header in bytes, with CRC-32 if true.
    Bytes(Vec<u8>, bool),
    /// Data; once its end is known, the sum.
    Data(Vec<u8>, Option<(u8, Vec<u8>)>),
}

#[derive(Default)]
struct Reader {
    at: At,
    escaped: bool,
    cancels: u8,
    long_sums: bool,
}

impl Reader {
    fn byte(&mut self, b: u8) -> Option<Got> {
        self.cancels = if b == CAN { self.cancels + 1 } else { 0 };
        if self.cancels == 5 {
            return Some(Got::Cancel);
        }
        match &mut self.at {
            At::Text => {
                if b == PAD {
                    self.at = At::Pad;
                }
            }
            At::Pad => match b {
                PAD => (),
                ZDLE => self.at = At::Kind,
                _ => self.at = At::Text,
            },
            At::Kind => {
                self.escaped = false;
                self.at = match b {
                    b'B' => At::Hex(Vec::new()),
                    b'A' | b'C' => At::Bytes(Vec::new(), b == b'C'),
                    _ => At::Text,
                }
            }
            At::Hex(digits) => {
                let Some(d) = (b as char).to_digit(16) else {
                    self.at = At::Text;
                    return Some(Got::Bad);
                };
                digits.push(d as u8);
                if digits.len() == 14 {
                    let bytes: Vec<u8> = digits.chunks(2).map(|d| d[0] << 4 | d[1]).collect();
                    return Some(self.header(&bytes, false));
                }
            }
            At::Bytes(..) | At::Data(..) => return self.raw(b),
        }
        None
    }

    fn raw(&mut self, b: u8) -> Option<Got> {
        // Those are for modems, and never meant.
        if matches!(b, 0x11 | 0x13 | 0x91 | 0x93) {
            return None;
        }
        let (mut byte, mut end) = (b, None);
        if self.escaped {
            match b {
                // Maybe the other side gives up.
                CAN => return None,
                LAST..=LAST_ACK if matches!(self.at, At::Data(_, None)) => end = Some(b),
                b'l' => byte = 0x7F,
                b'm' => byte = 0xFF,
                b if b & 0x60 == 0x40 => byte = b ^ 0x40,
                _ => return Some(self.bad()),
            }
            self.escaped = false;
        } else if b == ZDLE {
            self.escaped = true;
            return None;
        }
        let long = self.long_sums;
        match &mut self.at {
            At::Bytes(bytes, long) => {
                bytes.push(byte);
                let long = *long;
                if bytes.len() == if long { 9 } else { 7 } {
                    let bytes = core::mem::take(bytes);
                    return Some(self.header(&bytes, long));
                }
            }
            At::Data(_, state @ None) if end.is_some() => *state = end.map(|e| (e, Vec::new())),
            At::Data(data, None) => {
                data.push(byte);
                if data.len() > LONGEST {
                    return Some(self.bad());
                }
            }
            At::Data(data, Some((end, sum))) => {
                sum.push(byte);
                if sum.len() == if long { 4 } else { 2 } {
                    let (data, end) = (core::mem::take(data), *end);
                    if *sum != sum_of(&[&data, &[end]], long) {
                        return Some(self.bad());
                    }
                    self.at = if matches!(end, GOES_ON | GOES_ON_ACK) { At::Data(Vec::new(), None) } else { At::Text };
                    return Some(Got::Data(data, end));
                }
            }
            _ => (),
        }
        None
    }

    fn bad(&mut self) -> Got {
        (self.at, self.escaped) = (At::Text, false);
        Got::Bad
    }

    fn header(&mut self, bytes: &[u8], long: bool) -> Got {
        let (head, sum) = bytes.split_at(5);
        if sum_of(&[head], long) != sum {
            return self.bad();
        }
        self.at = At::Text;
        self.long_sums = long;
        Got::Header(head[0], [head[1], head[2], head[3], head[4]])
    }

    /// Data follows the header that was just read.
    fn data(&mut self) {
        self.at = At::Data(Vec::new(), None);
    }
}

/// As it goes over the line.
fn sum_of(parts: &[&[u8]], long: bool) -> Vec<u8> {
    if long {
        (!parts.iter().fold(!0, |c, p| crc32(c, p))).to_le_bytes().into()
    } else {
        parts.iter().fold(0, |c, p| crc16(c, p)).to_be_bytes().into()
    }
}

fn hex(kind: u8, four: [u8; 4]) -> Vec<u8> {
    let mut bytes = [&[kind][..], &four].concat();
    bytes.extend(sum_of(&[&bytes], false));
    let mut out = b"**\x18B".to_vec();
    bytes.iter().for_each(|b| out.extend(format!("{b:02x}").bytes()));
    out.extend(b"\r\x8A");
    if !matches!(kind, FIN | ACK) {
        out.push(0x11);
    }
    out
}

fn escape(bytes: &[u8], all: bool, out: &mut Vec<u8>) {
    for b in bytes {
        // CR isn't loved by telnet.
        if matches!(b & 0x7F, 0x0D | 0x10 | 0x11 | 0x13) || *b == ZDLE || all && b & 0x60 == 0 {
            out.extend([ZDLE, b ^ 0x40]);
        } else {
            out.push(*b);
        }
    }
}

const ZERO: [u8; 4] = [0; 4];

fn place(at: u64) -> [u8; 4] {
    (at.min(u32::MAX as u64) as u32).to_le_bytes()
}

#[derive(Default, PartialEq, Eq)]
enum Stage {
    /// For a file, or the end.
    #[default]
    Waits,
    /// The user has to say whether the file is wanted.
    Asks,
    Receives,
    /// The last two bytes: OO.
    Ends(u8),
}

#[derive(Default)]
pub struct Receiver {
    reader: Reader,
    stage: Stage,
    /// Whose data is being read.
    of: u8,
    at: u64,
}

impl Receiver {
    fn init(&self, line: &mut Line) {
        line.say(&hex(RINIT, [0, 0, 0, DUPLEX | OVERLAPS | CRC32]));
        line.wait(LATE);
    }

    fn ask(&self, line: &mut Line) {
        line.say(&hex(RPOS, place(self.at)));
        line.wait(LATE);
    }

    fn header(&mut self, kind: u8, four: [u8; 4], line: &mut Line) {
        let at = u32::from_le_bytes(four) as u64;
        self.of = kind;
        match kind {
            RQINIT if self.stage == Stage::Waits => self.init(line),
            SINIT | FILE => self.reader.data(),
            DATA if self.stage == Stage::Receives => {
                if at == self.at {
                    self.reader.data();
                } else {
                    self.ask(line);
                }
            }
            EOF if self.stage == Stage::Receives => {
                // Another place: data is missing, and `late` asks for it.
                if at == self.at {
                    self.stage = Stage::Waits;
                    line.well();
                    line.tell(News::End);
                    self.init(line);
                }
            }
            EOF if self.stage == Stage::Waits => self.init(line),
            FIN => {
                line.say(&hex(FIN, ZERO));
                self.stage = Stage::Ends(0);
                line.wait(1000);
            }
            FREECNT => line.say(&hex(ACK, [0xFF; 4])),
            CHALLENGE => line.say(&hex(ACK, four)),
            NAK if self.stage == Stage::Waits => self.init(line),
            NAK if self.stage == Stage::Receives => self.ask(line),
            ABORT | FERR => line.fail(Why::Cancelled),
            _ => (),
        }
    }

    fn data(&mut self, data: Vec<u8>, end: u8, line: &mut Line) {
        line.well();
        match self.of {
            SINIT => line.say(&hex(ACK, ZERO)),
            FILE => match self.stage {
                Stage::Waits => {
                    self.stage = Stage::Asks;
                    line.until = None;
                    line.tell(News::File(read_file(&data)));
                }
                // It didn't hear the answer.
                Stage::Receives => self.ask(line),
                _ => (),
            },
            _ if self.stage == Stage::Receives => {
                self.at += data.len() as u64;
                if !data.is_empty() {
                    line.tell(News::Data(data));
                }
                if matches!(end, GOES_ON_ACK | LAST_ACK) {
                    line.say(&hex(ACK, place(self.at)));
                }
                line.wait(LATE);
            }
            _ => (),
        }
    }
}

impl Talk for Receiver {
    fn start(&mut self, line: &mut Line) {
        self.init(line);
    }

    fn byte(&mut self, b: u8, line: &mut Line) {
        if let Stage::Ends(n) = &mut self.stage {
            match b {
                b'O' => {
                    *n += 1;
                    if *n == 2 {
                        line.done();
                    }
                    return;
                }
                // It is only the rest of its last header, or that once more.
                _ if *n == 0 => (),
                _ => return line.done(),
            }
        }
        match self.reader.byte(b) {
            Some(Got::Header(kind, four)) => self.header(kind, four, line),
            Some(Got::Data(data, end)) => self.data(data, end, line),
            Some(Got::Bad) if self.stage == Stage::Receives => {
                if line.again(TRIES, Why::Broken) {
                    self.ask(line);
                }
            }
            Some(Got::Cancel) => line.fail(Why::Cancelled),
            _ => (),
        }
    }

    fn late(&mut self, line: &mut Line) {
        match self.stage {
            Stage::Ends(_) => line.done(),
            Stage::Asks => (),
            _ if !line.again(TRIES, Why::Silent) => (),
            Stage::Waits => self.init(line),
            Stage::Receives => self.ask(line),
        }
    }

    fn take(&mut self, at: u64, line: &mut Line) -> u64 {
        if self.stage == Stage::Asks {
            (self.stage, self.at) = (Stage::Receives, at.min(u32::MAX as u64));
            self.ask(line);
        }
        self.at
    }

    fn skip(&mut self, line: &mut Line) {
        if self.stage == Stage::Asks {
            self.stage = Stage::Waits;
            line.say(&hex(SKIP, ZERO));
            line.wait(LATE);
        }
    }
}

#[derive(PartialEq, Eq)]
enum Step {
    /// For the receiver.
    Calls,
    /// Told of a file.
    Names,
    /// `true`: it has asked for bytes already.
    Sends(bool),
    /// The receiver has a small buffer and says when it is empty.
    Rests,
    /// All of the file is out.
    Ended,
    Leaves,
}

pub struct Sender {
    files: Vec<File>,
    file: usize,
    at: u64,
    reader: Reader,
    step: Step,
    long_sums: bool,
    escapes: bool,
    /// Of the receiver, 0: it takes all that comes.
    buffer: usize,
}

impl Sender {
    pub fn new(files: Vec<File>) -> Self {
        Self { files, file: 0, at: 0, reader: Reader::default(), step: Step::Calls, long_sums: false, escapes: false, buffer: 0 }
    }

    fn size(&self) -> u64 {
        self.files.get(self.file).and_then(|f| f.size).unwrap_or(0)
    }

    fn header(&self, kind: u8, four: [u8; 4], line: &mut Line) {
        let mut bytes = [&[kind][..], &four].concat();
        bytes.extend(sum_of(&[&bytes], self.long_sums));
        line.say(&[PAD, ZDLE, if self.long_sums { b'C' } else { b'A' }]);
        escape(&bytes, self.escapes, &mut line.out);
    }

    fn piece(&self, data: &[u8], end: u8, line: &mut Line) {
        escape(data, self.escapes, &mut line.out);
        line.say(&[ZDLE, end]);
        escape(&sum_of(&[data, &[end]], self.long_sums), self.escapes, &mut line.out);
        if end == LAST_ACK {
            line.say(&[0x11]);
        }
    }

    /// Says once more what the other side hasn't answered.
    fn speak(&mut self, line: &mut Line) {
        match self.step {
            Step::Calls => {
                line.say(b"rz\r");
                line.say(&hex(RQINIT, ZERO));
            }
            Step::Names => {
                let Some(file) = self.files.get(self.file) else { return };
                let left: u64 = self.files[self.file..].iter().filter_map(|f| f.size).sum();
                let told = format!("{} 0 0 0 {} {left}\0", self.size(), self.files.len() - self.file);
                let told = [&file.name[..], &[0], told.as_bytes()].concat();
                self.header(FILE, [0, 0, 0, 1], line);
                self.piece(&told, LAST_ACK, line);
            }
            Step::Sends(_) | Step::Rests => return self.go_on(line),
            Step::Ended => self.header(EOF, place(self.at), line),
            Step::Leaves => line.say(&hex(FIN, ZERO)),
        }
        line.wait(LATE);
    }

    fn go_on(&mut self, line: &mut Line) {
        if self.at >= self.size() {
            self.step = Step::Ended;
            return self.speak(line);
        }
        self.header(DATA, place(self.at), line);
        self.step = Step::Sends(false);
        line.until = None;
    }

    fn next(&mut self, news: News, line: &mut Line) {
        line.tell(news);
        self.file += 1;
        self.begin(line);
    }

    fn begin(&mut self, line: &mut Line) {
        self.at = 0;
        self.step = if self.file < self.files.len() { Step::Names } else { Step::Leaves };
        self.speak(line);
    }
}

impl Talk for Sender {
    fn start(&mut self, line: &mut Line) {
        self.speak(line);
    }

    fn byte(&mut self, b: u8, line: &mut Line) {
        let (kind, four) = match self.reader.byte(b) {
            Some(Got::Header(kind, four)) => (kind, four),
            Some(Got::Cancel) => return line.fail(Why::Cancelled),
            _ => return,
        };
        match (kind, &self.step) {
            (RINIT, Step::Calls) => {
                line.well();
                (self.long_sums, self.escapes) = (four[3] & CRC32 != 0, four[3] & ESCAPES != 0);
                self.buffer = if four[3] & OVERLAPS != 0 { u16::from_le_bytes([four[0], four[1]]) as usize } else { LONGEST };
                self.begin(line);
            }
            (RINIT, Step::Ended) => {
                line.well();
                self.next(News::Sent(self.file), line);
            }
            (RPOS, Step::Names | Step::Sends(_) | Step::Rests | Step::Ended) => {
                let at = u32::from_le_bytes(four) as u64;
                // The same place again and again: the line is too bad.
                if at > self.at || self.step == Step::Names {
                    line.well();
                } else if !line.again(2 * TRIES, Why::Broken) {
                    return;
                }
                self.at = at.min(self.size());
                line.out.clear();
                self.go_on(line);
            }
            (SKIP, Step::Names | Step::Sends(_) | Step::Rests | Step::Ended) => {
                line.out.clear();
                self.next(News::Skipped(self.file), line);
            }
            (ACK, Step::Rests) => {
                line.well();
                self.go_on(line);
            }
            (CHALLENGE, _) => line.say(&hex(ACK, four)),
            (NAK, step) if !matches!(step, Step::Sends(_)) => self.speak(line),
            (FIN, Step::Leaves) => {
                line.say(b"OO");
                line.done();
            }
            (FIN | ABORT | FERR, _) => line.fail(Why::Cancelled),
            _ => (),
        }
    }

    fn late(&mut self, line: &mut Line) {
        if line.again(TRIES, Why::Silent) {
            self.speak(line);
        }
    }

    fn drained(&mut self, line: &mut Line) {
        if self.step == Step::Sends(false) {
            self.step = Step::Sends(true);
            let most = if self.buffer == 0 { MUCH } else { self.buffer.min(MUCH) };
            line.tell(News::Want { file: self.file, at: self.at, size: (self.size() - self.at).min(most as u64) as usize });
        }
    }

    fn give(&mut self, at: u64, bytes: &[u8], line: &mut Line) {
        // The other side may have asked for another place meanwhile.
        if self.step != Step::Sends(true) || at != self.at {
            return;
        }
        if bytes.is_empty() {
            line.say(self.cancel());
            return line.fail(Why::Short);
        }
        self.at += bytes.len() as u64;
        let is_last = self.at >= self.size();
        let pieces = bytes.len().div_ceil(PIECE);
        for (i, piece) in bytes.chunks(PIECE).enumerate() {
            let end = match (i + 1 == pieces, is_last) {
                (true, true) => LAST,
                (true, false) if self.buffer > 0 => LAST_ACK,
                _ => GOES_ON,
            };
            self.piece(piece, end, line);
        }
        if is_last {
            self.step = Step::Ended;
            self.speak(line);
        } else if self.buffer > 0 {
            self.step = Step::Rests;
            line.wait(LATE);
        } else {
            self.step = Step::Sends(false);
        }
    }
}
