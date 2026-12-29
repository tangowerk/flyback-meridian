//! Punter (C1), of the BBS systems on the C64: words of three letters, blocks of up to 255 bytes that tell how large the next one is.
//! First the kind of the file goes, as if it were a file of one byte, then the file.

use super::{File, Line, News, PROGRAM, Talk, Why, sums::punter};
use alloc::vec::Vec;

const HEAD: usize = 7;
const MOST: usize = 255;
const GOOD: [u8; 3] = *b"GOO";
const BAD: [u8; 3] = *b"BAD";
const ACK: [u8; 3] = *b"ACK";
const SEND: [u8; 3] = *b"S/B";
const SYN: [u8; 3] = *b"SYN";
const LATE: u64 = 2000;
const TRIES: u32 = 15;
/// The other side may still be looking for its file.
const PATIENCE: u32 = 60;

/// The last three letters. They count when nothing comes after them.
#[derive(Default)]
struct Word([u8; 3]);

impl Word {
    fn letter(&mut self, b: u8) {
        self.0 = [self.0[1], self.0[2], b];
    }

    fn clear(&mut self) {
        self.0 = [0; 3];
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    /// It has said whether the last block was good.
    #[default]
    Judged,
    Asks,
    Block,
    /// After the last block, asked for the word SYN.
    Closes,
    Closed,
    /// The other side says a word three times, a second apart.
    Leaves,
}

pub struct Receiver {
    word: Word,
    stage: Stage,
    good: bool,
    /// The kind has come, now it is the file.
    file: bool,
    /// And it is wanted.
    taken: bool,
    last: bool,
    begun: bool,
    size: usize,
    block: Vec<u8>,
    words: u32,
}

impl Default for Receiver {
    fn default() -> Self {
        Self { word: Word::default(), stage: Stage::Judged, good: true, file: false, taken: false, last: false, begun: false, size: HEAD + 1, block: Vec::new(), words: 0 }
    }
}

impl Receiver {
    fn speak(&mut self, line: &mut Line) {
        match self.stage {
            Stage::Judged => line.say(if self.good { &GOOD } else { &BAD }),
            Stage::Block | Stage::Closes => {
                self.block.clear();
                line.say(&SEND);
            }
            Stage::Closed => line.say(&SYN),
            Stage::Asks | Stage::Leaves => (),
        }
        line.wait(LATE);
    }

    fn enter(&mut self, stage: Stage, line: &mut Line) {
        self.stage = stage;
        self.speak(line);
    }

    fn judge(&mut self, good: bool, line: &mut Line) {
        self.good = good;
        if good {
            line.well();
        } else if !line.again(TRIES, Why::Broken) {
            return;
        }
        self.enter(Stage::Judged, line);
    }

    fn whole(&mut self, line: &mut Line) {
        let block = core::mem::take(&mut self.block);
        if punter(&block[4..]) != block[..4] {
            return self.judge(false, line);
        }
        self.begun = true;
        self.last = block[6] == 0xFF || !self.file;
        if !self.file {
            self.size = HEAD;
            line.tell(News::File(File { kind: Some(block[HEAD]), ..File::default() }));
        } else {
            if !self.last && (block[4] as usize) < HEAD {
                return line.cancel(self.cancel());
            }
            self.size = block[4] as usize;
            if block.len() > HEAD {
                line.tell(News::Data(block[HEAD..].into()));
            }
        }
        self.judge(true, line);
    }
}

impl Talk for Receiver {
    fn start(&mut self, line: &mut Line) {
        self.speak(line);
    }

    fn byte(&mut self, b: u8, line: &mut Line) {
        if self.stage != Stage::Block {
            return self.word.letter(b);
        }
        self.block.push(b);
        line.wait(LATE);
        if self.block.len() == self.size {
            self.whole(line);
        }
    }

    fn pause(&mut self, line: &mut Line) {
        if self.stage == Stage::Block {
            return;
        }
        match (self.stage, self.word.0) {
            (Stage::Judged, ACK) => self.enter(if self.last && self.good { Stage::Closes } else { Stage::Block }, line),
            (Stage::Closes, SYN) => self.enter(Stage::Closed, line),
            (Stage::Closed, SEND) if self.file => {
                line.tell(News::End);
                self.words = 1;
                self.enter(Stage::Leaves, line);
            }
            (Stage::Closed, SEND) => {
                // Now for the file, if it is wanted.
                (self.stage, self.file, self.last) = (Stage::Asks, true, false);
                line.until = None;
                if self.taken {
                    self.enter(Stage::Judged, line);
                }
            }
            (Stage::Leaves, SEND) => {
                self.words += 1;
                line.wait(LATE);
                if self.words == 3 {
                    line.done();
                }
            }
            _ => return,
        }
        self.word.clear();
    }

    fn late(&mut self, line: &mut Line) {
        match self.stage {
            Stage::Leaves => return line.done(),
            Stage::Asks => return,
            // Half a block. What looks like the word is only that.
            Stage::Block if !self.block.is_empty() && self.block != ACK => return self.judge(false, line),
            _ => (),
        }
        if line.again(if self.begun { TRIES } else { PATIENCE }, Why::Silent) {
            self.speak(line);
        }
    }

    /// May come while the kind's own end is still being talked about.
    fn take(&mut self, _: u64, line: &mut Line) -> u64 {
        self.taken = true;
        if self.stage == Stage::Asks {
            self.enter(Stage::Judged, line);
        }
        0
    }

    fn cancel(&self) -> &'static [u8] {
        b"\r\r\r"
    }

    fn skip(&mut self, line: &mut Line) {
        line.cancel(self.cancel());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Until the receiver judges the last block. At the very beginning it calls, too.
    Judged,
    Reads,
    /// It has said that a block is ready.
    Ready,
    Closes,
    Closed,
    Leaves,
}

pub struct Sender {
    files: Vec<File>,
    at: u64,
    file: bool,
    step: Step,
    calls: bool,
    word: Word,
    /// The one that goes, or went, last.
    block: Vec<u8>,
    number: u16,
    words: u32,
}

impl Sender {
    pub fn new(files: Vec<File>) -> Self {
        Self { files, at: 0, file: false, step: Step::Judged, calls: true, word: Word::default(), block: Vec::new(), number: 0, words: 0 }
    }

    fn left(&self) -> usize {
        let size = self.files.first().and_then(|f| f.size).unwrap_or(0);
        (size - self.at).min((MOST - HEAD) as u64) as usize
    }

    fn is_last(&self) -> bool {
        self.block.get(6) == Some(&0xFF)
    }

    /// The next block, after its data is known.
    fn build(&mut self, data: &[u8], last: bool, line: &mut Line) {
        let [low, high] = if last { [0xFF; 2] } else { self.number.to_le_bytes() };
        self.number += 1;
        self.block = [&[0, 0, 0, 0, (HEAD + self.left()) as u8, low, high], data].concat();
        let sums = punter(&self.block[4..]);
        self.block[..4].copy_from_slice(&sums);
        self.enter(Step::Ready, line);
    }

    /// The last one was good.
    fn next(&mut self, line: &mut Line) {
        if self.is_last() {
            self.enter(Step::Closes, line);
        } else if !self.file {
            let kind = self.files.first().and_then(|f| f.kind).unwrap_or(PROGRAM);
            self.build(&[kind], true, line);
        } else if self.block.is_empty() {
            // Only to tell how large the first one is.
            self.build(&[], false, line);
        } else if self.left() == 0 {
            self.build(&[], true, line);
        } else {
            self.step = Step::Reads;
            line.until = None;
            line.tell(News::Want { file: 0, at: self.at, size: self.left() });
        }
    }

    fn begin_file(&mut self) {
        (self.file, self.step, self.number) = (true, Step::Judged, 0);
        self.block.clear();
    }

    fn enter(&mut self, step: Step, line: &mut Line) {
        self.step = step;
        self.speak(line);
    }

    fn speak(&mut self, line: &mut Line) {
        match self.step {
            Step::Judged if self.calls => line.say(&GOOD),
            Step::Judged | Step::Reads => (),
            Step::Ready | Step::Closes => line.say(&ACK),
            Step::Closed => line.say(&SYN),
            Step::Leaves => {
                self.words += 1;
                line.say(&SEND);
                return line.wait(1000);
            }
        }
        line.wait(LATE);
    }
}

impl Talk for Sender {
    fn start(&mut self, line: &mut Line) {
        self.speak(line);
    }

    fn byte(&mut self, b: u8, _: &mut Line) {
        self.word.letter(b);
    }

    fn pause(&mut self, line: &mut Line) {
        match (self.step, self.word.0) {
            (Step::Judged, GOOD) => {
                self.calls = false;
                line.well();
                self.next(line);
            }
            (Step::Judged, BAD | SEND) if !self.block.is_empty() => {
                if line.again(TRIES, Why::Broken) {
                    self.enter(Step::Ready, line);
                }
            }
            (Step::Ready, SEND) => {
                line.say(&self.block);
                self.step = Step::Judged;
                line.wait(LATE);
            }
            (Step::Closes, SEND) => self.enter(Step::Closed, line),
            (Step::Closed, SYN) => {
                self.words = 0;
                self.enter(Step::Leaves, line);
            }
            // The other side is ready for the file before all three words are said.
            (Step::Leaves, GOOD) if !self.file => {
                self.begin_file();
                self.next(line);
            }
            _ => return,
        }
        self.word.clear();
    }

    fn late(&mut self, line: &mut Line) {
        if self.step == Step::Leaves {
            if self.words < 3 {
                return self.speak(line);
            }
            if self.file {
                line.tell(News::Sent(0));
                return line.done();
            }
            self.begin_file();
            self.word.clear();
            return line.wait(LATE);
        }
        // Nobody may have started the other side yet, or it asks its user where to put the file.
        let patient = self.step == Step::Judged && self.block.is_empty();
        if line.again(if patient { PATIENCE } else { TRIES }, Why::Silent) {
            self.speak(line);
        }
    }

    fn give(&mut self, at: u64, bytes: &[u8], line: &mut Line) {
        if self.step != Step::Reads || at != self.at {
            return;
        }
        if bytes.len() != self.left() {
            line.say(self.cancel());
            return line.fail(Why::Short);
        }
        self.at += bytes.len() as u64;
        let last = self.left() == 0;
        self.build(bytes, last, line);
    }

    fn cancel(&self) -> &'static [u8] {
        b"\r\r\r"
    }
}
