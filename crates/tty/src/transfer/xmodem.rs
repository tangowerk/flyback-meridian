//! XMODEM and YMODEM: blocks of 128 or 1024 bytes, each one is answered.

use super::{CAN, File, Line, News, Talk, Why, read_file, sums::crc16};
use alloc::{format, vec, vec::Vec};

const SOH: u8 = 1;
const STX: u8 = 2;
const EOT: u8 = 4;
const ACK: u8 = 6;
const NAK: u8 = 0x15;
const FILL: u8 = 0x1A;
const LATE: u64 = 10_000;
/// The sender is slower to say something again: if both do it at once, one answer counts twice and a block is missing.
const PATIENCE: u64 = 3 * LATE;
/// Between two calls for the first block, and how often it calls for one with a CRC.
const CALL: u64 = 3000;
const CALLS: u32 = 5;
const TRIES: u32 = 15;

/// The last bytes of a block: CRC, or all bytes added.
fn sum_of(data: &[u8], crc: bool) -> Vec<u8> {
    if crc { crc16(0, data).to_be_bytes().into() } else { vec![data.iter().fold(0, |s, b| s.wrapping_add(*b))] }
}

#[derive(PartialEq, Eq)]
enum Stage {
    /// Before the first byte of a file: also of the block with its name.
    Calls,
    Asks,
    Receives,
}

pub struct Receiver {
    batch: bool,
    stage: Stage,
    crc: bool,
    block: Vec<u8>,
    /// The number of the next one.
    next: u8,
    left: Option<u64>,
    /// After something wrong: until it is quiet.
    waits: bool,
    /// The other side has understood the call and sends, even if nothing whole has come yet.
    heard: bool,
    ended: bool,
    cancels: u8,
}

impl Receiver {
    pub fn new(batch: bool) -> Self {
        Self { batch, stage: Stage::Calls, crc: true, block: Vec::new(), next: !batch as u8, left: None, waits: false, heard: false, ended: false, cancels: 0 }
    }

    fn call(&self, line: &mut Line) {
        line.say(&[if self.crc { b'C' } else { NAK }]);
        line.wait(CALL);
    }

    fn answer(&self, byte: u8, line: &mut Line) {
        line.say(&[byte]);
        line.wait(LATE);
    }

    fn bad(&mut self, line: &mut Line) {
        self.block.clear();
        self.waits = true;
        line.wait(1000);
    }

    fn whole(&mut self, line: &mut Line) {
        let block = core::mem::take(&mut self.block);
        let end = block.len() - if self.crc { 2 } else { 1 };
        let data = &block[3..end];
        if block[1] != !block[2] || block[end..] != sum_of(data, self.crc) {
            return self.bad(line);
        }
        let number = block[1];
        if number != self.next {
            // The one before: it didn't hear the answer.
            return if number == self.next.wrapping_sub(1) { self.answer(ACK, line) } else { line.cancel(&[CAN; 5]) };
        }
        line.well();
        self.ended = false;
        if self.batch && self.stage == Stage::Calls && number == 0 {
            if data[0] == 0 {
                line.say(&[ACK]);
                return line.done();
            }
            let file = read_file(data);
            self.left = file.size;
            self.stage = Stage::Asks;
            line.until = None;
            return line.tell(News::File(file));
        }
        self.stage = Stage::Receives;
        self.next = number.wrapping_add(1);
        let n = self.left.map_or(data.len(), |l| l.min(data.len() as u64) as usize);
        self.left = self.left.map(|l| l - n as u64);
        if n > 0 {
            line.tell(News::Data(data[..n].into()));
        }
        self.answer(ACK, line);
    }
}

impl Talk for Receiver {
    fn start(&mut self, line: &mut Line) {
        if self.batch {
            self.call(line);
        } else {
            self.stage = Stage::Asks;
            line.tell(News::File(File::default()));
        }
    }

    fn byte(&mut self, b: u8, line: &mut Line) {
        if self.waits {
            return line.wait(1000);
        }
        if self.block.is_empty() {
            self.cancels = if b == CAN { self.cancels + 1 } else { 0 };
            match b {
                CAN if self.cancels == 2 => line.fail(Why::Cancelled),
                SOH | STX if self.stage != Stage::Asks => self.block.push(b),
                // A byte alone may be wrong: only the second one is believed.
                EOT if self.stage == Stage::Receives || self.stage == Stage::Calls && self.next == 1 => {
                    if !self.ended {
                        self.ended = true;
                        return self.answer(NAK, line);
                    }
                    if self.left.is_some_and(|l| l > 0) {
                        line.say(&[CAN; 5]);
                        return line.fail(Why::Broken);
                    }
                    line.say(&[ACK]);
                    line.tell(News::End);
                    if !self.batch {
                        return line.done();
                    }
                    *self = Self::new(true);
                    self.call(line);
                }
                _ => (),
            }
            return;
        }
        self.block.push(b);
        self.heard |= self.block.len() == 3 && self.block[1] == !b;
        let size = if self.block[0] == SOH { 128 } else { 1024 };
        if self.block.len() == 3 + size + if self.crc { 2 } else { 1 } {
            self.whole(line);
        }
    }

    fn late(&mut self, line: &mut Line) {
        self.waits = false;
        self.block.clear();
        if self.stage == Stage::Asks || !line.again(TRIES, Why::Silent) {
            return;
        }
        if self.stage == Stage::Receives || self.heard {
            self.answer(NAK, line);
        } else {
            // An old one, maybe, that only adds.
            self.crc &= self.batch || line.tries < CALLS;
            self.call(line);
        }
    }

    fn take(&mut self, _: u64, line: &mut Line) -> u64 {
        if self.stage == Stage::Asks {
            (self.stage, self.next, self.heard) = (Stage::Calls, 1, false);
            if self.batch {
                line.say(&[ACK]);
            }
            self.call(line);
        }
        0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Until the other side calls: for the block with the name, for the first one with data.
    Name,
    First,
    /// The block with the name is out.
    Named,
    /// Asked for data.
    Reads,
    Sends,
    Ended,
}

pub struct Sender {
    files: Vec<File>,
    file: usize,
    at: u64,
    batch: bool,
    large: bool,
    crc: bool,
    step: Step,
    number: u8,
    block: Vec<u8>,
    cancels: u8,
}

impl Sender {
    pub fn new(mut files: Vec<File>, batch: bool, large: bool) -> Self {
        if !batch {
            files.truncate(1);
        }
        Self { files, file: 0, at: 0, batch, large, crc: true, step: if batch { Step::Name } else { Step::First }, number: 0, block: Vec::new(), cancels: 0 }
    }

    fn size(&self) -> u64 {
        self.files.get(self.file).and_then(|f| f.size).unwrap_or(0)
    }

    fn send(&mut self, data: &[u8], fill: u8, line: &mut Line) {
        let size = if data.len() > 128 { 1024 } else { 128 };
        let mut full = data.to_vec();
        full.resize(size, fill);
        self.block = vec![if size == 128 { SOH } else { STX }, self.number, !self.number];
        self.block.extend(&full);
        self.block.extend(sum_of(&full, self.crc));
        line.say(&self.block);
        line.wait(PATIENCE);
    }

    fn more(&mut self, line: &mut Line) {
        let left = self.size() - self.at;
        if left == 0 {
            self.step = Step::Ended;
            self.block = vec![EOT];
            line.say(&[EOT]);
            return line.wait(PATIENCE);
        }
        self.number = self.number.wrapping_add(1);
        self.step = Step::Reads;
        line.until = None;
        let most = if self.large && self.crc { 1024 } else { 128 };
        line.tell(News::Want { file: self.file, at: self.at, size: left.min(most) as usize });
    }

    fn call(&mut self, crc: bool, line: &mut Line) {
        line.well();
        self.crc = crc;
        self.number = 0;
        if self.step == Step::First {
            return self.more(line);
        }
        self.step = Step::Named;
        let told = self.files.get(self.file).map(|f| [&f.name[..], format!("\0{} 0 0 0", self.size()).as_bytes()].concat());
        // Longer ones don't fit into one block.
        let told = told.unwrap_or_default();
        self.send(&told[..told.len().min(1024)], 0, line);
    }
}

impl Talk for Sender {
    fn start(&mut self, line: &mut Line) {
        line.wait(2 * PATIENCE);
    }

    fn byte(&mut self, b: u8, line: &mut Line) {
        self.cancels = if b == CAN { self.cancels + 1 } else { 0 };
        match (b, self.step) {
            (CAN, _) if self.cancels == 2 => line.fail(Why::Cancelled),
            (b'C' | NAK, Step::Name | Step::First) => self.call(b == b'C', line),
            // Other calls wait in the line, they aren't for this block.
            (NAK, Step::Named | Step::Sends | Step::Ended) => {
                if line.again(TRIES, Why::Broken) {
                    line.say(&self.block);
                    line.wait(PATIENCE);
                }
            }
            (ACK, Step::Named) if self.file >= self.files.len() => line.done(),
            (ACK, Step::Named) => {
                line.well();
                (self.step, self.at) = (Step::First, 0);
                line.wait(2 * PATIENCE);
            }
            (ACK, Step::Sends) => {
                line.well();
                self.more(line);
            }
            (ACK, Step::Ended) => {
                line.well();
                line.tell(News::Sent(self.file));
                self.file += 1;
                if !self.batch {
                    return line.done();
                }
                self.step = Step::Name;
                line.wait(2 * PATIENCE);
            }
            _ => (),
        }
    }

    fn late(&mut self, line: &mut Line) {
        match self.step {
            Step::Name | Step::First => line.fail(Why::Silent),
            _ if line.again(TRIES, Why::Silent) => {
                line.say(&self.block);
                line.wait(PATIENCE);
            }
            _ => (),
        }
    }

    fn give(&mut self, at: u64, bytes: &[u8], line: &mut Line) {
        if self.step != Step::Reads || at != self.at {
            return;
        }
        if bytes.is_empty() {
            line.say(self.cancel());
            return line.fail(Why::Short);
        }
        self.at += bytes.len() as u64;
        self.step = Step::Sends;
        self.send(bytes, FILL, line);
    }
}
