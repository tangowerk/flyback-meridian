//! What a drive wants from the USB driver, one thing at a time.

use crate::pause;
use alloc::{vec, vec::Vec};
use core::cell::{Cell, RefCell};

pub const BLOCK: usize = 512;
pub const PAGE: usize = 4096;
/// Of a command's status.
pub const STATUS: usize = 13;
/// Bytes in one command: what Linux asks of devices with USB 2, too. Some can't do more.
pub const MOST: usize = 240 * BLOCK;
/// The same at 5 Gbit/s, where Linux asks for twice as much.
pub const MOST_FAST: usize = 1024 * BLOCK;

/// The controller writes here past the caches, so whole lines of them must belong to it.
#[derive(Clone)]
#[repr(align(4096))]
pub struct Page(pub [u8; PAGE]);

pub type Buffer = Vec<Page>;

pub fn pages(bytes: usize) -> Buffer {
    vec![Page([0; PAGE]); bytes.div_ceil(PAGE)]
}

/// The direction as seen from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    In,
    Out,
}

/// And how many bytes.
pub enum Data {
    None,
    In(Buffer, usize),
    Out(Buffer, usize),
}

impl Data {
    pub fn len(&self) -> usize {
        match self {
            Data::None => 0,
            Data::In(_, len) | Data::Out(_, len) => *len,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn into_buffer(self) -> Buffer {
        match self {
            Data::None => Vec::new(),
            Data::In(buffer, _) | Data::Out(buffer, _) => buffer,
        }
    }
}

pub enum Job {
    /// A command, its data, and the status.
    Exchange { command: [u8; 31], data: Data, us: u64 },
    /// The status alone, again. If the one of the exchange is still under way, that one.
    Status { us: u64 },
    /// An endpoint has stalled: it is to go on, with nothing of what was under way.
    Clear(Way),
    /// The reset of the class, and both endpoints begin anew.
    Reset,
    /// The number of the last unit.
    Units,
    /// Nothing helps: the device begins anew from the reset of its port. No answer; the drive is over.
    Restart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Command,
    Data,
    Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Stall,
    /// Too much came, or nothing that could be understood.
    Failed,
    Timeout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken {
    pub stage: Stage,
    pub why: Why,
}

/// Of an exchange or a status.
pub struct Outcome {
    /// The buffer comes back, whatever happened.
    pub data: Data,
    /// Bytes of the data that went over the line.
    pub got: usize,
    /// The status and its length.
    pub status: Result<([u8; STATUS], usize), Broken>,
}

pub enum Answer {
    Outcome(Outcome),
    /// Of `Clear` and `Reset`: whether the device agreed.
    Done(bool),
    /// None: it doesn't know the question, so there is one.
    Units(Option<u8>),
}

/// Between a drive's flow and whoever does its jobs.
#[derive(Default)]
pub(crate) struct Port {
    pub job: RefCell<Option<Job>>,
    pub answer: RefCell<Option<Answer>>,
    /// Microseconds, of any clock.
    pub now: Cell<u64>,
    /// How long the last command waited until it was its turn: not the device's fault.
    pub waited: Cell<u64>,
}

impl Port {
    pub async fn ask(&self, job: Job) -> Answer {
        *self.job.borrow_mut() = Some(job);
        loop {
            pause().await;
            if let Some(answer) = self.answer.borrow_mut().take() {
                return answer;
            }
        }
    }

    /// None: the answer doesn't fit to the question.
    pub async fn exchange(&self, job: Job) -> Option<Outcome> {
        match self.ask(job).await {
            Answer::Outcome(outcome) => Some(outcome),
            _ => None,
        }
    }

    pub async fn done(&self, job: Job) -> bool {
        matches!(self.ask(job).await, Answer::Done(true))
    }

    pub async fn wait(&self, us: u64) {
        let end = self.now.get() + us;
        while self.now.get() < end {
            pause().await;
        }
    }
}
