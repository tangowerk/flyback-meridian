//! Bulk-Only Transport and the few SCSI commands that a medium with blocks needs.

use crate::port::{Broken, Data, Job, Port, STATUS, Stage, Way, Why, pages};
use alloc::rc::Rc;
use core::cell::Cell;

/// The longest answer of those that aren't blocks of the medium.
const SHORT: usize = 36;

const ASK_US: u64 = 5_000_000;
/// A stick may tidy up for seconds, a disk may have to start its motor.
const READ_US: u64 = 15_000_000;
const WRITE_US: u64 = 25_000_000;
/// After this time without an answer a device is taken for one that hangs. If it doesn't, it gets twice as much the next time.
const HANG_US: u64 = 8_000_000;

/// What a device says about a command that it didn't do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sense {
    pub key: u8,
    pub code: u8,
    pub more: u8,
}

impl Sense {
    pub const NOT_READY: u8 = 2;
    pub const ILLEGAL: u8 = 5;
    pub const ATTENTION: u8 = 6;
    pub const PROTECTED: u8 = 7;

    pub fn is_empty(&self) -> bool {
        self.code == 0x3A
    }

    /// It waits to be told to start.
    pub fn is_stopped(&self) -> bool {
        self.key == Self::NOT_READY && self.code == 4 && self.more == 2
    }

    /// Another medium may be in there.
    pub fn is_changed(&self) -> bool {
        self.key == Self::ATTENTION && self.code == 0x28
    }

    /// It begins to work, or it was reset: once more.
    pub fn is_passing(&self) -> bool {
        self.key == Self::ATTENTION && !self.is_changed() && !self.is_empty() || self.key == Self::NOT_READY && self.code == 4 && self.more != 2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Refused(Sense),
    /// The command got lost, and everything was reset: what the device had in its cache may be lost, too.
    Lost,
    /// Not even a reset helps.
    Dead,
}

pub type Result<T> = core::result::Result<T, Fault>;

pub struct Capacity {
    pub blocks: u64,
    pub block: u32,
}

pub struct Inquiry {
    pub kind: u8,
    pub removable: bool,
    pub name: [u8; 24],
}

/// How long blocks may take, once for reading and once for writing: with the next command, and with those after one that worked.
#[derive(Clone, Copy)]
pub struct Patience {
    next: u64,
    usual: u64,
}

impl Default for Patience {
    fn default() -> Self {
        Self { next: HANG_US, usual: HANG_US }
    }
}

/// The commands. One device has one, whatever number of units it has.
pub struct Scsi {
    pub port: Rc<Port>,
    patience: Rc<Cell<[Patience; 2]>>,
    tag: u32,
    /// Resets in a row that didn't help.
    resets: u32,
    pub lost: Option<Lost>,
}

/// What was wrong with the last command that was lost.
#[derive(Debug)]
#[allow(dead_code)] // read by Debug
pub struct Lost {
    /// Where it broke, or its status.
    how: core::result::Result<([u8; STATUS], usize), Broken>,
    ms: u64,
    /// Bytes of its data that went over the line, and how many it has.
    got: usize,
    of: usize,
}

/// The device's status byte, or that everything had to be reset.
struct Ended {
    data: Data,
    got: usize,
    good: bool,
}

fn block(lun: u8, tag: u32, command: &[u8], data: &Data) -> [u8; 31] {
    let mut b = [0; 31];
    b[..4].copy_from_slice(b"USBC");
    b[4..8].copy_from_slice(&tag.to_le_bytes());
    b[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
    b[12] = if matches!(data, Data::In(..)) { 0x80 } else { 0 };
    (b[13], b[14]) = (lun, command.len() as u8);
    b[15..15 + command.len()].copy_from_slice(command);
    b
}

impl Scsi {
    pub fn new(port: Rc<Port>, patience: Rc<Cell<[Patience; 2]>>) -> Self {
        Self { port, patience, tag: 0, resets: 0, lost: None }
    }

    async fn reset(&mut self) -> Fault {
        self.resets += 1;
        // One that agreed and still doesn't answer is no better.
        if self.resets > 3 || !self.port.done(Job::Reset).await {
            return Fault::Dead;
        }
        self.port.wait(100_000 * self.resets as u64).await;
        Fault::Lost
    }

    async fn once(&mut self, lun: u8, command: &[u8], data: Data, us: u64) -> core::result::Result<Ended, (Fault, Data)> {
        self.tag = self.tag.wrapping_add(1);
        let (wanted, way) = (data.len(), if matches!(data, Data::Out(..)) { Way::Out } else { Way::In });
        let begun = self.port.now.get();
        self.port.waited.set(0);
        let job = Job::Exchange { command: block(lun, self.tag, command, &data), data, us };
        let Some(mut outcome) = self.port.exchange(job).await else { return Err((Fault::Dead, Data::None)) };
        let (data, got) = (core::mem::replace(&mut outcome.data, Data::None), outcome.got.min(wanted));
        let mut status = outcome.status;
        // A device may stop the data early, and the status once; it has a status all the same.
        for _ in 0..2 {
            let way = match status {
                Err(Broken { stage: Stage::Data, why: Why::Stall }) => way,
                Err(Broken { stage: Stage::Status, why: Why::Stall }) => Way::In,
                _ => break,
            };
            if !self.port.done(Job::Clear(way)).await {
                break;
            }
            match self.port.exchange(Job::Status { us }).await {
                Some(outcome) => status = outcome.status,
                None => return Err((Fault::Dead, data)),
            }
        }
        let long = |b: &[u8], at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        if let Ok((b, STATUS)) = status
            && b[..4] == *b"USBS"
            && long(&b, 4) == self.tag
            && b[12] <= 1
            && let Some(done) = wanted.checked_sub(long(&b, 8) as usize)
        {
            self.resets = 0;
            // Many are wrong about how much there was of a short answer. For blocks it has to be right.
            let got = if matches!(command[0], 0x28 | 0x2A | 0x88 | 0x8A) { got.min(done) } else { got };
            return Ok(Ended { data, got, good: b[12] == 0 });
        }
        self.lost = Some(Lost { how: status, ms: ((self.port.now.get() - begun).saturating_sub(self.port.waited.get())) / 1000, got, of: wanted });
        // A device that hangs in the middle of blocks still answers what is asked beside them. But some that are told to reset themselves then
        // hang altogether, and not even the reset of their port helps any more: so that comes at once.
        if us > ASK_US && matches!(status, Err(Broken { why: Why::Timeout, .. })) {
            return Err((Fault::Dead, data));
        }
        // Whatever it is, both sides no longer agree where they are.
        Err((self.reset().await, data))
    }

    /// Returns the buffer with what came of it, also after a fault.
    async fn run(&mut self, lun: u8, command: &[u8], data: Data, us: u64) -> (Data, Result<usize>) {
        let ended = match self.once(lun, command, data, us).await {
            Ok(ended) => ended,
            Err((fault, data)) => return (data, Err(fault)),
        };
        if ended.good {
            return (ended.data, Ok(ended.got));
        }
        let sense = match self.once(lun, &[3, 0, 0, 0, 18, 0], Data::In(pages(18), 18), ASK_US).await {
            Err((fault, _)) => return (ended.data, Err(fault)),
            Ok(Ended { data: Data::In(b, _), got, .. }) if got >= 14 && b[0].0[0] & 0x7E == 0x70 => Sense { key: b[0].0[2] & 15, code: b[0].0[12], more: b[0].0[13] },
            Ok(_) => Sense { key: 0, code: 0, more: 0 },
        };
        (ended.data, Err(Fault::Refused(sense)))
    }

    /// At most `SHORT` bytes, and how many there were.
    async fn ask(&mut self, lun: u8, command: &[u8], len: usize) -> Result<([u8; SHORT], usize)> {
        let (data, got) = self.run(lun, command, Data::In(pages(len), len), ASK_US).await;
        let (mut out, got) = ([0; SHORT], got?.min(len));
        if let Some(page) = data.into_buffer().first() {
            out[..got].copy_from_slice(&page.0[..got]);
        }
        Ok((out, got))
    }

    pub async fn inquiry(&mut self, lun: u8) -> Result<Option<Inquiry>> {
        let (b, got) = self.ask(lun, &[0x12, 0, 0, 0, SHORT as u8, 0], SHORT).await?;
        let mut name = [0; 24];
        name.copy_from_slice(&b[8..32]);
        Ok((got >= 5).then_some(Inquiry { kind: b[0], removable: b[1] & 0x80 != 0, name }))
    }

    pub async fn is_ready(&mut self, lun: u8) -> Result<()> {
        self.run(lun, &[0; 6], Data::None, ASK_US).await.1.map(|_| ())
    }

    pub async fn capacity(&mut self, lun: u8) -> Result<Option<Capacity>> {
        let long = |b: &[u8], at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let (b, got) = self.ask(lun, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0], 8).await?;
        if got < 8 {
            return Ok(None);
        }
        if long(&b, 0) != u32::MAX {
            return Ok(Some(Capacity { blocks: long(&b, 0) as u64 + 1, block: long(&b, 4) }));
        }
        let (b, got) = self.ask(lun, &[0x9E, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 32, 0, 0], 32).await?;
        let last = (long(&b, 0) as u64) << 32 | long(&b, 4) as u64;
        Ok(last.checked_add(1).filter(|_| got >= 12).map(|blocks| Capacity { blocks, block: long(&b, 8) }))
    }

    /// Whether the medium is locked. One that doesn't tell isn't.
    pub async fn is_protected(&mut self, lun: u8) -> Result<bool> {
        match self.ask(lun, &[0x1A, 0, 0x3F, 0, 4, 0], 4).await {
            Ok((b, got)) => Ok(got >= 3 && b[2] & 0x80 != 0),
            Err(Fault::Refused(_)) => Ok(false),
            Err(fault) => Err(fault),
        }
    }

    /// Reads or writes blocks, as the data say.
    pub async fn blocks(&mut self, lun: u8, at: u64, data: Data) -> (Data, Result<()>) {
        let count = (data.len() / crate::BLOCK) as u32;
        let (writes, wanted) = (matches!(data, Data::Out(..)), data.len());
        let mut command = [0; 16];
        let len = match u32::try_from(at + count as u64) {
            Ok(_) => {
                command[0] = if writes { 0x2A } else { 0x28 };
                command[2..6].copy_from_slice(&(at as u32).to_be_bytes());
                command[7..9].copy_from_slice(&(count as u16).to_be_bytes());
                10
            }
            Err(_) => {
                command[0] = if writes { 0x8A } else { 0x88 };
                command[2..10].copy_from_slice(&at.to_be_bytes());
                command[10..14].copy_from_slice(&count.to_be_bytes());
                16
            }
        };
        let (mut both, begun) = (self.patience.get(), self.port.now.get());
        let patience = &mut both[writes as usize];
        let us = patience.next.min(if writes { WRITE_US } else { READ_US });
        let (data, done) = self.run(lun, &command[..len], data, us).await;
        let took = (self.port.now.get() - begun).saturating_sub(self.port.waited.get());
        if took >= us {
            patience.next *= 2;
        } else if done.is_ok() {
            patience.usual = patience.usual.max(took * 2).min(WRITE_US);
            patience.next = patience.usual;
        }
        self.patience.set(both);
        // Good, but not all of it: as if it were lost.
        (data, done.and_then(|got| if got == wanted { Ok(()) } else { Err(Fault::Lost) }))
    }

    /// Everything that was written goes from the cache to the medium.
    pub async fn sync(&mut self, lun: u8) -> Result<()> {
        self.run(lun, &[0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0], Data::None, WRITE_US).await.1.map(|_| ())
    }

    /// The opposite of `stop`.
    pub async fn start(&mut self, lun: u8) -> Result<()> {
        self.run(lun, &[0x1B, 0, 0, 0, 1, 0], Data::None, WRITE_US).await.1.map(|_| ())
    }

    /// A disk stores its cache and parks its heads.
    pub async fn stop(&mut self, lun: u8) -> Result<()> {
        self.run(lun, &[0x1B, 0, 0, 0, 0, 0], Data::None, WRITE_US).await.1.map(|_| ())
    }
}
