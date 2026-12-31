//! A made-up device, for tests on a PC and in QEMU: a stick or card reader that does what the specifications say, or something else on purpose.

use crate::port::{Answer, BLOCK, Broken, Data, Job, Outcome, PAGE, STATUS, Stage, Why};
use alloc::{boxed::Box, collections::{BTreeMap, VecDeque}, vec, vec::Vec};

type Block = [u8; BLOCK];

/// Where the blocks are for good.
pub trait Medium {
    fn blocks(&self) -> u64;
    fn read(&self, at: u64, to: &mut Block);
    fn write(&mut self, at: u64, from: &Block);
}

impl Medium for Vec<u8> {
    fn blocks(&self) -> u64 {
        (self.len() / BLOCK) as u64
    }

    fn read(&self, at: u64, to: &mut Block) {
        to.copy_from_slice(&self[at as usize * BLOCK..][..BLOCK]);
    }

    fn write(&mut self, at: u64, from: &Block) {
        self[at as usize * BLOCK..][..BLOCK].copy_from_slice(from);
    }
}

/// What it does wrong with one command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trick {
    StallCommand,
    /// So many bytes come, then the endpoint stalls.
    StallData(usize),
    StallStatus,
    /// So many bytes come and nobody says why.
    Short(usize),
    WrongTag,
    WrongSignature,
    ShortStatus,
    Phase,
    /// The status says that so many bytes were left, though all went over the line.
    Residue(u32),
    /// No answer at all, and to a reset only this many later.
    Silent(u32),
    /// It takes so many blocks of what is to be written, and then says nothing any more, whatever it is asked, until its port is reset.
    Hang(usize),
    /// Key and codes, for a command that it doesn't do.
    Refuse(u8, u8, u8),
    /// It was reset by itself: its cache is empty.
    Forget,
}

/// One slot with or without a medium.
pub struct Unit<M> {
    pub medium: Option<M>,
    pub kind: u8,
    pub removable: bool,
    pub protected: bool,
    pub block: u32,
    /// What it says of its size, if that isn't the truth.
    pub claims: Option<u64>,
    /// It says that its cache is stored, and stores it only when it is told to stop.
    pub lies: bool,
    /// Until it is told to start.
    pub stopped: bool,
    /// While it is stopped it says that it has no medium.
    pub hides: bool,
    /// Blocks that can't be read.
    pub bad: Vec<u64>,
    /// What was written, but isn't on the medium for good: in the order it came.
    cache: Vec<(u64, Box<Block>)>,
    newest: BTreeMap<u64, usize>,
    sense: (u8, u8, u8),
    /// To be told with the next command.
    attention: Option<(u8, u8, u8)>,
    pub synced: u32,
}

pub struct Device<M> {
    pub units: Vec<Unit<M>>,
    /// Taken from the front, one for each command.
    pub tricks: VecDeque<Option<Trick>>,
    /// It doesn't know how to empty its cache, and has none.
    pub no_sync: bool,
    /// It can't do more bytes in one command.
    pub most: usize,
    /// Nothing but a reset of its port helps.
    pub hung: bool,
    /// Jobs that are ignored.
    deaf: u32,
    status: Option<[u8; STATUS]>,
    /// The commands and their lengths, for tests.
    pub seen: Vec<(u8, u32)>,
}

impl<M: Medium> Unit<M> {
    pub fn new(medium: Option<M>) -> Self {
        Self { medium, kind: 0, removable: true, protected: false, block: 512, claims: None, lies: false, stopped: false, hides: false, bad: Vec::new(), cache: Vec::new(), newest: BTreeMap::new(), sense: (0, 0, 0), attention: Some((6, 0x29, 0)), synced: 0 }
    }

    fn read(&self, at: u64, to: &mut Block) {
        match (self.newest.get(&at), &self.medium) {
            (Some(i), _) => *to = *self.cache[*i].1,
            (None, Some(m)) => m.read(at, to),
            _ => {}
        }
    }

    fn take(&mut self, at: u64, block: &Block) {
        self.newest.insert(at, self.cache.len());
        self.cache.push((at, Box::new(*block)));
    }

    pub fn sync(&mut self) {
        self.synced += 1;
        self.keep(|_| true);
    }

    /// The power goes. Of what was in the cache only some is kept: `keep` says it for the first, the second ...
    pub fn cut(&mut self, keep: impl FnMut(usize) -> bool) {
        self.keep(keep);
        self.attention = Some((6, 0x29, 0));
    }

    fn keep(&mut self, mut keep: impl FnMut(usize) -> bool) {
        self.newest.clear();
        for (i, (at, block)) in core::mem::take(&mut self.cache).into_iter().enumerate() {
            if let Some(medium) = self.medium.as_mut().filter(|_| keep(i)) {
                medium.write(at, &block);
            }
        }
    }

    /// Another medium, or none.
    pub fn change(&mut self, medium: Option<M>) -> Option<M> {
        self.sync();
        self.attention = Some((6, 0x28, 0));
        core::mem::replace(&mut self.medium, medium)
    }

    pub fn cached(&self) -> usize {
        self.cache.len()
    }

    /// The answer, or a sense.
    fn command(&mut self, c: &[u8], len: usize, data: &Data, no_sync: bool, most: usize) -> Result<Vec<u8>, (u8, u8, u8)> {
        let long = |at: usize| u32::from_be_bytes([c[at], c[at + 1], c[at + 2], c[at + 3]]);
        const ILLEGAL: (u8, u8, u8) = (5, 0x20, 0);
        const RANGE: (u8, u8, u8) = (5, 0x21, 0);
        const EMPTY: (u8, u8, u8) = (2, 0x3A, 0);
        match c[0] {
            0x12 => {
                let mut b = vec![0; 36];
                (b[0], b[1], b[4]) = (self.kind, if self.removable { 0x80 } else { 0 }, 31);
                b[8..32].copy_from_slice(b"Made up Stick\x07of nothing\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0".first_chunk::<24>().ok_or(ILLEGAL)?);
                return Ok(b);
            }
            0x03 => {
                let mut b = vec![0; 18];
                (b[0], b[2], b[7], b[12], b[13]) = (0x70, self.sense.0, 10, self.sense.1, self.sense.2);
                return Ok(b);
            }
            _ => {}
        }
        if let Some(attention) = self.attention.take() {
            return Err(attention);
        }
        let medium = self.medium.as_ref().ok_or(EMPTY)?;
        let blocks = medium.blocks();
        match c[0] {
            0x1B => {
                self.stopped = c[4] & 1 == 0;
                self.sync();
                Ok(Vec::new())
            }
            _ if self.stopped && self.hides => Err(EMPTY),
            _ if self.stopped => Err((2, 4, 2)),
            0x00 => Ok(Vec::new()),
            0x1A => Ok(vec![3, 0, if self.protected { 0x80 } else { 0 }, 0]),
            0x25 => {
                let last = self.claims.unwrap_or(blocks).wrapping_sub(1);
                let mut b = Vec::from((last.min(u32::MAX as u64) as u32).to_be_bytes());
                b.extend(self.block.to_be_bytes());
                Ok(b)
            }
            0x9E if c[1] == 0x10 => {
                let mut b = Vec::from(self.claims.unwrap_or(blocks).wrapping_sub(1).to_be_bytes());
                b.extend(self.block.to_be_bytes());
                b.resize(32, 0);
                Ok(b)
            }
            0x35 if no_sync => Err(ILLEGAL),
            0x35 => {
                if !self.lies {
                    self.sync();
                }
                Ok(Vec::new())
            }
            0x28 | 0x2A | 0x88 | 0x8A => {
                let (at, count) = if c[0] < 0x80 { (long(2) as u64, u16::from_be_bytes([c[7], c[8]]) as usize) } else { ((long(2) as u64) << 32 | long(6) as u64, long(10) as usize) };
                if at.checked_add(count as u64).is_none_or(|end| end > blocks) {
                    return Err(RANGE);
                }
                if count * BLOCK != len || len > most {
                    return Err((5, 0x24, 0));
                }
                if c[0] & 2 == 0 {
                    if let Some(bad) = self.bad.iter().find(|b| (at..at + count as u64).contains(b)) {
                        return Err((3, 0x11, *bad as u8));
                    }
                    let mut out = vec![0; len];
                    for (i, block) in out.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate() {
                        self.read(at + i as u64, block);
                    }
                    return Ok(out);
                }
                if self.protected {
                    return Err((7, 0x27, 0));
                }
                let Data::Out(pages, _) = data else { return Err(ILLEGAL) };
                for i in 0..count {
                    let block = pages[i / (PAGE / BLOCK)].0.as_chunks::<BLOCK>().0[i % (PAGE / BLOCK)];
                    self.take(at + i as u64, &block);
                }
                if no_sync {
                    self.sync();
                }
                Ok(Vec::new())
            }
            _ => Err(ILLEGAL),
        }
    }
}

impl<M: Medium> Device<M> {
    pub fn new(units: Vec<Unit<M>>) -> Self {
        Self { units, tricks: VecDeque::new(), no_sync: false, most: usize::MAX, hung: false, deaf: 0, status: None, seen: Vec::new() }
    }

    /// Does what a USB driver would do with this device at its other end, at once.
    pub fn run(&mut self, job: Job) -> Answer {
        let broken = |stage, why| Err(Broken { stage, why });
        if matches!(job, Job::Restart) {
            (self.hung, self.deaf) = (false, 0);
            self.units.iter_mut().for_each(|u| u.attention = Some((6, 0x29, 0)));
        }
        if self.hung {
            return match job {
                Job::Exchange { data, .. } => Answer::Outcome(Outcome { data, got: 0, status: broken(Stage::Command, Why::Timeout) }),
                Job::Status { .. } => Answer::Outcome(Outcome { data: Data::None, got: 0, status: broken(Stage::Status, Why::Timeout) }),
                Job::Units => Answer::Units(None),
                _ => Answer::Done(false),
            };
        }
        if let Some(less) = self.deaf.checked_sub(1) {
            self.deaf = less;
            return match job {
                Job::Exchange { data, .. } => Answer::Outcome(Outcome { data, got: 0, status: broken(Stage::Command, Why::Timeout) }),
                Job::Status { .. } => Answer::Outcome(Outcome { data: Data::None, got: 0, status: broken(Stage::Status, Why::Timeout) }),
                Job::Units => Answer::Units(None),
                _ => Answer::Done(true),
            };
        }
        match job {
            Job::Units => Answer::Units(Some(self.units.len() as u8 - 1)),
            Job::Clear(_) => Answer::Done(true),
            Job::Reset | Job::Restart => {
                self.status = None;
                Answer::Done(true)
            }
            Job::Status { .. } => Answer::Outcome(Outcome {
                data: Data::None, got: 0,
                status: self.status.take().map_or(broken(Stage::Status, Why::Timeout), |s| Ok((s, STATUS))),
            }),
            Job::Exchange { command, data, .. } => Answer::Outcome(self.exchange(&command, data)),
        }
    }

    fn exchange(&mut self, command: &[u8; 31], mut data: Data) -> Outcome {
        let trick = self.tricks.pop_front().flatten();
        let broken = |stage, why| Err(Broken { stage, why });
        self.status = None;
        let len = data.len();
        self.seen.push((command[15], len as u32));
        if trick == Some(Trick::StallCommand) || command[..4] != *b"USBC" {
            return Outcome { data, got: 0, status: broken(Stage::Command, Why::Stall) };
        }
        if let Some(Trick::Silent(n)) = trick {
            self.deaf = n;
            return Outcome { data, got: 0, status: broken(Stage::Data, Why::Timeout) };
        }
        if let Some(Trick::Hang(n)) = trick {
            self.hung = true;
            let n = n.min(len / BLOCK);
            if let (0x2A | 0x8A, Some(unit), Data::Out(pages, _)) = (command[15], self.units.get_mut(command[13] as usize), &data) {
                let at = if command[15] == 0x2A { u32::from_be_bytes([command[17], command[18], command[19], command[20]]) } else { u32::from_be_bytes([command[21], command[22], command[23], command[24]]) };
                for i in 0..n {
                    unit.take(at as u64 + i as u64, &pages[i / (PAGE / BLOCK)].0.as_chunks::<BLOCK>().0[i % (PAGE / BLOCK)]);
                }
            }
            return Outcome { data, got: n * BLOCK, status: broken(Stage::Data, Why::Timeout) };
        }
        let mut status = [0; STATUS];
        status[..4].copy_from_slice(b"USBS");
        status[4..8].copy_from_slice(&command[4..8]);
        let (no_sync, most) = (self.no_sync, self.most);
        let Some(unit) = self.units.get_mut(command[13] as usize) else { return Outcome { data, got: 0, status: broken(Stage::Command, Why::Stall) } };
        let done = match trick {
            Some(Trick::Refuse(a, b, c)) => Err((a, b, c)),
            Some(Trick::Forget) => {
                unit.cut(|_| false);
                Err((6, 0x29, 0))
            }
            _ => unit.command(&command[15..], len, &data, no_sync, most),
        };
        if matches!(trick, Some(Trick::Forget)) {
            unit.attention = None;
        }
        let mut got = if done.is_ok() { len } else { 0 };
        match done {
            Ok(answer) => {
                if let Data::In(pages, len) = &mut data {
                    got = answer.len().min(*len);
                    for (page, piece) in pages.iter_mut().zip(answer[..got].chunks(PAGE)) {
                        page.0[..piece.len()].copy_from_slice(piece);
                    }
                }
            }
            Err(sense) => (unit.sense, status[12]) = (sense, 1),
        }
        if let Some(Trick::StallData(n) | Trick::Short(n)) = trick {
            got = got.min(n);
        }
        status[8..12].copy_from_slice(&((len - got) as u32).to_le_bytes());
        // A device that has less than it was asked for either stops the endpoint or just sends less.
        if matches!(trick, Some(Trick::StallData(_))) && len > 0 {
            self.status = Some(status);
            return Outcome { data, got, status: broken(Stage::Data, Why::Stall) };
        }
        let mut n = STATUS;
        match trick {
            Some(Trick::StallStatus) => {
                self.status = Some(status);
                return Outcome { data, got, status: broken(Stage::Status, Why::Stall) };
            }
            Some(Trick::WrongTag) => status[4] ^= 1,
            Some(Trick::WrongSignature) => status[0] = b'X',
            Some(Trick::ShortStatus) => n = 5,
            Some(Trick::Phase) => status[12] = 2,
            Some(Trick::Residue(r)) => status[8..12].copy_from_slice(&r.to_le_bytes()),
            _ => {}
        }
        Outcome { data, got, status: Ok((status, n)) }
    }
}
